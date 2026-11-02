use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use parking_lot::Mutex;
use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::{CLSCTX_ALL, CoTaskMemFree};
use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};

use crate::device::backends::wasapi::com::ComGuard;
use crate::device::backends::wasapi::devices::find_wasapi_device;
use crate::device::backends::wasapi::format::{
    InterleavedLinearResampler, WasapiCaptureFormat, create_float_wave_format_with_mask,
    create_standard_float_wave_format, parse_capture_waveformatex,
};
use crate::device::traits::{AudioStream, StreamConfig};
use crate::error::{MediaError, Result};
use tracing::debug;

pub struct WasapiCaptureStream {
    stop: Arc<AtomicBool>,
    active: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl AudioStream for WasapiCaptureStream {
    fn is_active(&self) -> bool {
        self.active.load(Ordering::Acquire)
    }

    fn stop(&mut self) -> Result<()> {
        self.stop.store(true, Ordering::Release);
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
        self.active.store(false, Ordering::Relaxed);
        Ok(())
    }
}

impl Drop for WasapiCaptureStream {
    fn drop(&mut self) {
        let _ = self.stop();
    }
}

enum CandFormat {
    Std(WAVEFORMATEX),
    Ext(WAVEFORMATEXTENSIBLE),
    Raw(*mut WAVEFORMATEX),
}

struct CaptureEvent(HANDLE);

impl Drop for CaptureEvent {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

struct ActiveGuard(Arc<AtomicBool>);

impl Drop for ActiveGuard {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

fn downmix_frame(frame: &[f32], channel_mask: u32, output_channels: usize, output: &mut Vec<f32>) {
    match output_channels {
        1 => {
            let mono =
                if frame.is_empty() { 0.0 } else { frame.iter().sum::<f32>() / frame.len() as f32 };
            output.push(mono);
        }
        _ if frame.len() == 1 => {
            output.push(frame[0]);
            output.push(frame[0]);
        }
        _ if frame.len() == 2 => output.extend_from_slice(&frame[..2]),
        _ => {
            // A speaker mask gives a stable channel order. Use a conventional
            // stereo downmix when available; unknown microphone-array layouts
            // preserve the first two channels instead of inventing a mapping.
            let mut left = 0.0f32;
            let mut right = 0.0f32;
            let mut left_gain = 0.0f32;
            let mut right_gain = 0.0f32;
            if channel_mask.count_ones() as usize == frame.len() && channel_mask != 0 {
                let mut channel = 0usize;
                for bit in 0..32 {
                    let flag = 1u32 << bit;
                    if channel_mask & flag == 0 {
                        continue;
                    }
                    let (lg, rg) = match flag {
                        0x0001 => (1.0, 0.0),       // front left
                        0x0002 => (0.0, 1.0),       // front right
                        0x0004 => (0.7071, 0.7071), // front center
                        0x0008 => (0.5, 0.5),       // LFE
                        0x0010 | 0x0040 | 0x0200 | 0x1000 | 0x8000 => (0.7071, 0.0),
                        0x0020 | 0x0080 | 0x0400 | 0x4000 | 0x20000 => (0.0, 0.7071),
                        0x0100 | 0x0800 | 0x2000 | 0x10000 => (0.5, 0.5),
                        _ => (0.0, 0.0),
                    };
                    left += frame[channel] * lg;
                    right += frame[channel] * rg;
                    left_gain += lg;
                    right_gain += rg;
                    channel += 1;
                }
                if left_gain == 0.0 || right_gain == 0.0 {
                    left = frame[0];
                    right = frame[1];
                    left_gain = 1.0;
                    right_gain = 1.0;
                }
            } else {
                left = frame[0];
                right = frame[1];
                left_gain = 1.0;
                right_gain = 1.0;
            }
            output.push(left / left_gain.max(1.0));
            output.push(right / right_gain.max(1.0));
        }
    }
}

unsafe fn decode_capture_packet(
    data: *const u8,
    frame_count: usize,
    format: &WasapiCaptureFormat,
    output_channels: usize,
    channel_scratch: &mut [f32],
    output: &mut Vec<f32>,
) -> bool {
    let Some(byte_count) = frame_count.checked_mul(format.block_align) else {
        return false;
    };
    if data.is_null() || channel_scratch.len() != format.channels as usize {
        return false;
    }
    let bytes = unsafe { std::slice::from_raw_parts(data, byte_count) };
    let channels = format.channels as usize;
    for frame_index in 0..frame_count {
        let frame_start = frame_index * format.block_align;
        for channel in 0..channels {
            let sample_start = frame_start + channel * format.bytes_per_sample;
            let sample_end = sample_start + format.bytes_per_sample;
            let Some(sample) = format.decode_sample(&bytes[sample_start..sample_end]) else {
                return false;
            };
            channel_scratch[channel] = sample;
        }
        downmix_frame(channel_scratch, format.channel_mask, output_channels, output);
    }
    true
}

fn wait_before_retry(stop: &AtomicBool, duration: Duration) -> bool {
    let deadline = Instant::now() + duration;
    while !stop.load(Ordering::Acquire) {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return true;
        }
        std::thread::sleep(remaining.min(Duration::from_millis(50)));
    }
    false
}

impl WasapiCaptureStream {
    pub fn new(
        config: StreamConfig,
        callback: Box<dyn FnMut(&[f32]) + Send + 'static>,
    ) -> Result<Self> {
        Self::new_with_data_flow(config, callback, eCapture, false)
    }

    pub fn new_loopback(
        config: StreamConfig,
        callback: Box<dyn FnMut(&[f32]) + Send + 'static>,
    ) -> Result<Self> {
        Self::new_with_data_flow(config, callback, eRender, true)
    }

    fn new_with_data_flow(
        config: StreamConfig,
        callback: Box<dyn FnMut(&[f32]) + Send + 'static>,
        data_flow: EDataFlow,
        loopback: bool,
    ) -> Result<Self> {
        if config.sample_rate == 0 {
            return Err(MediaError::Other("WASAPI capture sample rate must be non-zero".into()));
        }

        let stop = Arc::new(AtomicBool::new(false));
        let active = Arc::new(AtomicBool::new(false));
        let stop_thread = stop.clone();
        let active_thread = active.clone();
        let callback = Arc::new(Mutex::new(callback));
        let callback_panicked = Arc::new(AtomicBool::new(false));
        let (init_tx, init_rx) = tokio::sync::oneshot::channel::<Result<()>>();
        let retry_deadline = Instant::now() + Duration::from_secs(3);

        let thread = std::thread::Builder::new()
            .name("glyph-wasapi-reconnect".into())
            .spawn(move || {
                let _active_guard = ActiveGuard(active_thread.clone());
                let mut init_tx = Some(init_tx);
                let mut initialized = false;
                let mut retry_delay = Duration::from_millis(100);

                while !stop_thread.load(Ordering::Acquire) {
                    let callback_for_attempt = callback.clone();
                    let callback_panicked_for_attempt = callback_panicked.clone();
                    let attempt_callback = Box::new(move |samples: &[f32]| {
                        let result = catch_unwind(AssertUnwindSafe(|| {
                            let mut callback = callback_for_attempt.lock();
                            callback(samples);
                        }));
                        if let Err(panic) = result {
                            callback_panicked_for_attempt.store(true, Ordering::Release);
                            std::panic::resume_unwind(panic);
                        }
                    });

                    match Self::new_single_attempt(
                        config.clone(),
                        attempt_callback,
                        data_flow,
                        loopback,
                    ) {
                        Ok(mut stream) => {
                            if let Some(tx) = init_tx.take() {
                                let _ = tx.send(Ok(()));
                                initialized = true;
                                active_thread.store(true, Ordering::Release);
                            }

                            retry_delay = Duration::from_millis(100);
                            while !stop_thread.load(Ordering::Acquire) && stream.is_active() {
                                std::thread::sleep(Duration::from_millis(50));
                            }
                            let _ = stream.stop();
                            if stop_thread.load(Ordering::Acquire) {
                                break;
                            }
                            if callback_panicked.load(Ordering::Acquire) {
                                tracing::error!(
                                    "WASAPI capture callback panicked; reconnect stopped"
                                );
                                break;
                            }
                            tracing::warn!(
                                "WASAPI capture stream ended; retrying device initialization"
                            );
                        }
                        Err(err) => {
                            if !initialized && Instant::now() >= retry_deadline {
                                if let Some(tx) = init_tx.take() {
                                    let _ = tx.send(Err(err));
                                }
                                return;
                            }
                            tracing::warn!(%err, "WASAPI capture initialization failed; retrying");
                        }
                    }

                    if !wait_before_retry(&stop_thread, retry_delay) {
                        break;
                    }
                    retry_delay = (retry_delay * 2).min(Duration::from_secs(2));
                }
            })
            .map_err(|e| {
                MediaError::Other(format!("Failed to spawn WASAPI capture coordinator: {e}"))
            })?;

        match init_rx.blocking_recv() {
            Ok(Ok(())) => Ok(Self { stop, active, thread: Some(thread) }),
            Ok(Err(err)) => Err(err),
            Err(_) => {
                Err(MediaError::Other("WASAPI capture coordinator stopped during startup".into()))
            }
        }
    }

    fn new_single_attempt(
        config: StreamConfig,
        mut callback: Box<dyn FnMut(&[f32]) + Send + 'static>,
        data_flow: EDataFlow,
        loopback: bool,
    ) -> Result<Self> {
        if config.sample_rate == 0 {
            return Err(MediaError::Other("WASAPI capture sample rate must be non-zero".into()));
        }

        let stop = Arc::new(AtomicBool::new(false));
        let active = Arc::new(AtomicBool::new(false));

        let stop_thread = stop.clone();
        let active_thread = active.clone();

        // Thread rendezvous channel to ensure hardware initialization succeeds before returning
        let (init_tx, init_rx) = tokio::sync::oneshot::channel::<Result<()>>();

        let thread = std::thread::Builder::new()
            .name("glyph-wasapi-cap".into())
            .spawn(move || {
                let _active_guard = ActiveGuard(active_thread.clone());
                let _com = match ComGuard::new() {
                    Ok(g) => g,
                    Err(err) => {
                        let _ = init_tx.send(Err(err));
                        return;
                    }
                };

                let device = match find_wasapi_device(data_flow, config.device_name.as_deref()) {
                    Ok(d) => d,
                    Err(err) => {
                        let _ = init_tx.send(Err(err));
                        return;
                    }
                };

                let (is_muted, volume) =
                    crate::device::backends::wasapi::devices::get_device_volume_info(&device);
                debug!(muted = is_muted, volume = volume, "WASAPI capture device volume info");

                let initial_client: IAudioClient = match unsafe { device.Activate(CLSCTX_ALL, None) } {
                    Ok(c) => c,
                    Err(err) => {
                        let _ = init_tx.send(Err(MediaError::Other(format!(
                            "Failed to activate WASAPI capture IAudioClient: {err}"
                        ))));
                        return;
                    }
                };

                let mix_format = match unsafe { initial_client.GetMixFormat() } {
                    Ok(p) => p,
                    Err(err) => {
                        let _ = init_tx.send(Err(MediaError::Other(format!(
                            "Failed to get WASAPI mix format: {err}"
                        ))));
                        return;
                    }
                };

                let native_parsed = unsafe { parse_capture_waveformatex(mix_format) };
                let (native_channels, native_rate, native_mask) = unsafe {
                    let p = &*mix_format;
                    let mask = if p.wFormatTag == 0xFFFE {
                        let ext = &*(mix_format as *const WAVEFORMATEXTENSIBLE);
                        ext.dwChannelMask
                    } else {
                        0
                    };
                    (p.nChannels, p.nSamplesPerSec, mask)
                };

                debug!(
                    native_channels,
                    native_rate,
                    native_mask,
                    ?native_parsed,
                    "WASAPI capture native device mix format"
                );

                // The backend contract requires the callback to contain exactly
                // the requested number of interleaved channels. Decode/downmix
                // the native mix format after capture instead of leaking a
                // device's channel count into the call ring buffer.
                let target_channels = config.channels.clamp(1, 2);

                // Build candidate format attempts in order of preference
                let mut candidates: Vec<(&'static str, CandFormat, u32, i64, WasapiCaptureFormat)> = Vec::new();

                // 1. Standard IEEE float at the requested rate (works with many
                // legacy USB class-compliant endpoints through shared-mode conversion).
                let auto_flags = AUDCLNT_STREAMFLAGS_EVENTCALLBACK
                    | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM
                    | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;

                candidates.push((
                    "Standard IEEE float (auto-convert, buf 0)",
                    CandFormat::Std(create_standard_float_wave_format(config.sample_rate, target_channels)),
                    auto_flags,
                    0,
                    WasapiCaptureFormat::float32(config.sample_rate, target_channels),
                ));

                // 2. Extensible IEEE float with an explicit mono/stereo mask.
                // Reuse a native mask only when its channel layout exactly
                // matches the requested mono/stereo stream.
                let standard_mask = if target_channels == 1 { 0x04 } else { 0x03 };
                let ext_mask = if native_channels == target_channels
                    && native_mask != 0
                    && native_mask.count_ones() == target_channels as u32
                {
                    native_mask
                } else {
                    standard_mask
                };
                candidates.push((
                    "Extensible IEEE float (native/direct mask, buf 0)",
                    CandFormat::Ext(create_float_wave_format_with_mask(
                        config.sample_rate,
                        target_channels,
                        Some(ext_mask),
                    )),
                    auto_flags,
                    0,
                    WasapiCaptureFormat::float32(config.sample_rate, target_channels),
                ));

                // 3. Extensible IEEE float with standard speaker mask (0x04 mono / 0x03 stereo)
                candidates.push((
                    "Extensible IEEE float (standard speaker mask, buf 0)",
                    CandFormat::Ext(create_float_wave_format_with_mask(
                        config.sample_rate,
                        target_channels,
                        None,
                    )),
                    auto_flags,
                    0,
                    WasapiCaptureFormat::float32(config.sample_rate, target_channels),
                ));

                // 4. Standard float without SRC_DEFAULT_QUALITY
                candidates.push((
                    "Standard IEEE float (basic auto-convert, buf 0)",
                    CandFormat::Std(create_standard_float_wave_format(config.sample_rate, target_channels)),
                    AUDCLNT_STREAMFLAGS_EVENTCALLBACK | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM,
                    0,
                    WasapiCaptureFormat::float32(config.sample_rate, target_channels),
                ));

                // 5. Standard float with 20ms buffer duration
                candidates.push((
                    "Standard IEEE float (20ms buffer)",
                    CandFormat::Std(create_standard_float_wave_format(config.sample_rate, target_channels)),
                    auto_flags,
                    200_000,
                    WasapiCaptureFormat::float32(config.sample_rate, target_channels),
                ));

                // Last resort: capture the native mix format and convert it below.
                if let Some(ref np) = native_parsed {
                    candidates.push((
                        "Device native mix format (zero buffer)",
                        CandFormat::Raw(mix_format),
                        AUDCLNT_STREAMFLAGS_EVENTCALLBACK,
                        0,
                        np.clone(),
                    ));
                    candidates.push((
                        "Device native mix format (20ms buffer)",
                        CandFormat::Raw(mix_format),
                        AUDCLNT_STREAMFLAGS_EVENTCALLBACK,
                        200_000,
                        np.clone(),
                    ));
                    // Fall back to timer-driven capture if the endpoint rejects event callbacks.
                    candidates.push((
                        "Device native mix format (timer-driven, 20ms buffer)",
                        CandFormat::Raw(mix_format),
                        0,
                        200_000,
                        np.clone(),
                    ));
                }

                let mut chosen: Option<(IAudioClient, WasapiCaptureFormat, bool)> = None;
                let mut last_error = None;

                for (idx, (desc, cand_fmt, flags, buf_duration, stream_fmt)) in
                    candidates.into_iter().enumerate()
                {
                    let client = if idx == 0 {
                        initial_client.clone()
                    } else {
                        match unsafe { device.Activate::<IAudioClient>(CLSCTX_ALL, None) } {
                            Ok(c) => c,
                            Err(e) => {
                                debug!(err = %e, "Failed to re-activate IAudioClient for candidate");
                                continue;
                            }
                        }
                    };

                    let p_fmt: *const WAVEFORMATEX = match &cand_fmt {
                        CandFormat::Std(wf) => wf as *const _,
                        CandFormat::Ext(ext) => ext as *const _ as *const _,
                        CandFormat::Raw(raw) => *raw,
                    };

                    let stream_flags = if loopback {
                        flags | AUDCLNT_STREAMFLAGS_LOOPBACK
                    } else {
                        flags
                    };
                    let res = unsafe {
                        client.Initialize(
                            AUDCLNT_SHAREMODE_SHARED,
                            stream_flags,
                            buf_duration,
                            0,
                            p_fmt,
                            None,
                        )
                    };

                    match res {
                        Ok(()) => {
                            debug!(candidate = desc, ?stream_fmt, "WASAPI capture initialized successfully");
                            chosen = Some((client, stream_fmt, flags & AUDCLNT_STREAMFLAGS_EVENTCALLBACK != 0));
                            break;
                        }
                        Err(e) => {
                            debug!(candidate = desc, err = %e, "WASAPI capture candidate failed, trying next");
                            last_error = Some(format!("{desc}, {} Hz, {} ch, flags {stream_flags:#x}: {e}", stream_fmt.sample_rate, stream_fmt.channels));
                        }
                    }
                }

                unsafe {
                    CoTaskMemFree(Some(mix_format as *const _ as *const std::ffi::c_void));
                }

                let (client, actual_format, event_driven) = match chosen {
                    Some(pair) => pair,
                    None => {
                        let err_msg = last_error
                            .unwrap_or_else(|| "All WASAPI capture format candidates rejected".to_string());
                        let _ = init_tx.send(Err(MediaError::Other(format!(
                            "WASAPI IAudioClient::Initialize failed: {err_msg}"
                        ))));
                        return;
                    }
                };

                let event = if event_driven {
                    let event = match unsafe { CreateEventW(None, false, false, None) } {
                        Ok(h) => CaptureEvent(h),
                        Err(err) => {
                            let _ = init_tx.send(Err(MediaError::Other(format!(
                                "Failed to create WASAPI event handle: {err}"
                            ))));
                            return;
                        }
                    };

                    if let Err(err) = unsafe { client.SetEventHandle(event.0) } {
                        let _ = init_tx.send(Err(MediaError::Other(format!(
                            "WASAPI IAudioClient::SetEventHandle failed: {err}"
                        ))));
                        return;
                    }
                    Some(event)
                } else {
                    None
                };

                let buffer_frame_count = match unsafe { client.GetBufferSize() } {
                    Ok(frames) => frames.max(1) as usize,
                    Err(err) => {
                        let _ = init_tx.send(Err(MediaError::Other(format!(
                            "Failed to get WASAPI capture buffer size: {err}"
                        ))));
                        return;
                    }
                };

                let capture: IAudioCaptureClient = match unsafe { client.GetService() } {
                    Ok(c) => c,
                    Err(err) => {
                        let _ = init_tx.send(Err(MediaError::Other(format!(
                            "Failed to get IAudioCaptureClient service: {err}"
                        ))));
                        return;
                    }
                };

                if let Err(err) = unsafe { client.Start() } {
                    let _ = init_tx.send(Err(MediaError::Other(format!(
                        "Failed to start WASAPI capture stream: {err}"
                    ))));
                    return;
                }

                active_thread.store(true, Ordering::Release);
                let _ = init_tx.send(Ok(()));
                debug!(
                    sample_rate = actual_format.sample_rate,
                    channels = actual_format.channels,
                    sample_type = ?actual_format.encoding,
                    block_align = actual_format.block_align,
                    valid_bits = actual_format.valid_bits,
                    channel_mask = actual_format.channel_mask,
                    event_driven,
                    "WASAPI capture stream started"
                );

                let output_channels = target_channels as usize;
                let source_channels = actual_format.channels as usize;
                let is_resampling_needed = actual_format.sample_rate != config.sample_rate;
                let mut resampler = is_resampling_needed
                    .then(|| InterleavedLinearResampler::new(output_channels));
                let decoded_capacity = buffer_frame_count.saturating_mul(output_channels);
                let resampled_frames = buffer_frame_count
                    .saturating_mul(config.sample_rate as usize)
                    .checked_div(actual_format.sample_rate as usize)
                    .unwrap_or(buffer_frame_count)
                    .saturating_add(2);
                let mut decoded_scratch = Vec::with_capacity(decoded_capacity);
                let mut resample_scratch =
                    Vec::with_capacity(resampled_frames.saturating_mul(output_channels));
                let mut channel_scratch = vec![0.0f32; source_channels];
                let poll_interval = Duration::from_secs_f64(
                    buffer_frame_count as f64 / actual_format.sample_rate as f64 / 2.0,
                ).clamp(Duration::from_millis(1), Duration::from_millis(10));
                while !stop_thread.load(Ordering::Relaxed) {
                    if let Some(event) = &event {
                        let wait_res = unsafe { WaitForSingleObject(event.0, 200) };
                        if wait_res == WAIT_TIMEOUT {
                            continue;
                        }
                        if wait_res != WAIT_OBJECT_0 {
                            tracing::warn!(wait_result = ?wait_res, "WASAPI capture event wait failed");
                            break;
                        }
                    } else {
                        std::thread::sleep(poll_interval);
                    }

                    let mut terminal_error = false;
                    unsafe {
                        loop {
                            match capture.GetNextPacketSize() {
                                Ok(0) => break,
                                Ok(_) => {}
                                Err(err) => {
                                    tracing::warn!(%err, "WASAPI capture packet query failed");
                                    terminal_error = true;
                                    break;
                                }
                            }

                            let mut p_data = std::ptr::null_mut();
                            let mut num_frames = 0u32;
                            let mut flags = 0u32;
                            if let Err(err) = capture.GetBuffer(
                                &mut p_data,
                                &mut num_frames,
                                &mut flags,
                                None,
                                None,
                            ) {
                                tracing::warn!(%err, "WASAPI capture buffer read failed");
                                terminal_error = true;
                                break;
                            }
                            if num_frames == 0 {
                                if let Err(err) = capture.ReleaseBuffer(0) {
                                    tracing::warn!(%err, "WASAPI empty capture packet release failed");
                                    terminal_error = true;
                                }
                                break;
                            }

                            let is_silent =
                                (flags & (AUDCLNT_BUFFERFLAGS_SILENT.0 as u32)) != 0;
                            decoded_scratch.clear();
                            if is_silent || p_data.is_null() {
                                decoded_scratch.resize(num_frames as usize * output_channels, 0.0);
                            } else if !decode_capture_packet(
                                p_data as *const u8,
                                num_frames as usize,
                                &actual_format,
                                output_channels,
                                &mut channel_scratch,
                                &mut decoded_scratch,
                            ) {
                                tracing::warn!(
                                    frames = num_frames,
                                    block_align = actual_format.block_align,
                                    "WASAPI capture packet format could not be decoded"
                                );
                                let _ = capture.ReleaseBuffer(num_frames);
                                terminal_error = true;
                                break;
                            }

                            let output = if let Some(ref mut rs) = resampler {
                                resample_scratch.clear();
                                rs.resample(
                                    &decoded_scratch,
                                    actual_format.sample_rate,
                                    config.sample_rate,
                                    &mut resample_scratch,
                                );
                                &resample_scratch
                            } else {
                                &decoded_scratch
                            };
                            let callback_ok = catch_unwind(AssertUnwindSafe(|| callback(output))).is_ok();
                            if let Err(err) = capture.ReleaseBuffer(num_frames) {
                                tracing::warn!(%err, "WASAPI capture packet release failed");
                                terminal_error = true;
                                break;
                            }
                            if !callback_ok {
                                tracing::error!("WASAPI capture callback panicked; stopping stream");
                                terminal_error = true;
                                break;
                            }
                        }
                    }
                    if terminal_error {
                        break;
                    }
                }

                unsafe {
                    let _ = client.Stop();
                }
                debug!("WASAPI capture stream ended");
            })
            .map_err(|e| {
                MediaError::Other(format!("Failed to spawn WASAPI capture thread: {e}"))
            })?;

        // Wait for thread initialization result
        match init_rx.blocking_recv() {
            Ok(Ok(())) => Ok(Self { stop, active, thread: Some(thread) }),
            Ok(Err(err)) => Err(err),
            Err(_) => Err(MediaError::Other("WASAPI capture thread crashed during startup".into())),
        }
    }
}
