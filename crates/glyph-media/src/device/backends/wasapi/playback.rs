use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;

use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0};
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::{CLSCTX_ALL, CoTaskMemFree};
use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};

use crate::device::backends::wasapi::com::ComGuard;
use crate::device::backends::wasapi::devices::find_wasapi_device;
use crate::device::backends::wasapi::format::{
    LinearResampler, WasapiSampleType, WasapiStreamFormat, create_float_wave_format_with_mask,
    create_standard_float_wave_format, parse_waveformatex,
};
use crate::device::traits::{AudioStream, StreamConfig};
use crate::error::{MediaError, Result};
use tracing::{debug, warn};

pub struct WasapiPlaybackStream {
    stop: Arc<AtomicBool>,
    active: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl AudioStream for WasapiPlaybackStream {
    fn is_active(&self) -> bool {
        self.active.load(Ordering::Relaxed)
    }

    fn stop(&mut self) -> Result<()> {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
        self.active.store(false, Ordering::Relaxed);
        Ok(())
    }
}

impl Drop for WasapiPlaybackStream {
    fn drop(&mut self) {
        let _ = self.stop();
    }
}

enum CandFormat {
    Std(WAVEFORMATEX),
    Ext(WAVEFORMATEXTENSIBLE),
    Raw(*mut WAVEFORMATEX),
}

impl WasapiPlaybackStream {
    pub fn new(
        config: StreamConfig,
        mut callback: Box<dyn FnMut(&mut [f32]) + Send + 'static>,
    ) -> Result<Self> {
        let stop = Arc::new(AtomicBool::new(false));
        let active = Arc::new(AtomicBool::new(false));

        let stop_thread = stop.clone();
        let active_thread = active.clone();

        let (init_tx, init_rx) = tokio::sync::oneshot::channel::<Result<()>>();

        let thread = std::thread::Builder::new()
            .name("glyph-wasapi-play".into())
            .spawn(move || {
                let _com = match ComGuard::new() {
                    Ok(g) => g,
                    Err(err) => {
                        let _ = init_tx.send(Err(err));
                        return;
                    }
                };

                let device = match find_wasapi_device(eRender, config.device_name.as_deref()) {
                    Ok(d) => d,
                    Err(err) => {
                        let _ = init_tx.send(Err(err));
                        return;
                    }
                };

                let initial_client: IAudioClient = match unsafe { device.Activate(CLSCTX_ALL, None) } {
                    Ok(c) => c,
                    Err(err) => {
                        let _ = init_tx.send(Err(MediaError::Other(format!(
                            "Failed to activate WASAPI playback IAudioClient: {err}"
                        ))));
                        return;
                    }
                };

                let mix_format = match unsafe { initial_client.GetMixFormat() } {
                    Ok(p) => p,
                    Err(err) => {
                        let _ = init_tx.send(Err(MediaError::Other(format!(
                            "Failed to get WASAPI playback mix format: {err}"
                        ))));
                        return;
                    }
                };

                let native_parsed = unsafe { parse_waveformatex(mix_format) };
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
                    "WASAPI playback native device mix format"
                );

                let target_channels = native_channels.max(config.channels);

                let auto_flags = AUDCLNT_STREAMFLAGS_EVENTCALLBACK
                    | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM
                    | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;

                let mut candidates: Vec<(&'static str, CandFormat, u32, i64, WasapiStreamFormat)> = Vec::new();

                // 1. Standard IEEE float at 48kHz (buf 0)
                candidates.push((
                    "Standard IEEE float (auto-convert, 48kHz, buf 0)",
                    CandFormat::Std(create_standard_float_wave_format(config.sample_rate, target_channels)),
                    auto_flags,
                    0,
                    WasapiStreamFormat {
                        channels: target_channels,
                        sample_rate: config.sample_rate,
                        sample_type: WasapiSampleType::F32,
                    },
                ));

                // 2. Extensible IEEE float with native channel mask
                let ext_mask = if native_mask > 0 {
                    native_mask
                } else if target_channels == 1 {
                    0x04
                } else {
                    0x03
                };
                candidates.push((
                    "Extensible IEEE float (native/standard mask, 48kHz, buf 0)",
                    CandFormat::Ext(create_float_wave_format_with_mask(
                        config.sample_rate,
                        target_channels,
                        Some(ext_mask),
                    )),
                    auto_flags,
                    0,
                    WasapiStreamFormat {
                        channels: target_channels,
                        sample_rate: config.sample_rate,
                        sample_type: WasapiSampleType::F32,
                    },
                ));

                // 3. Standard float without SRC_DEFAULT_QUALITY
                candidates.push((
                    "Standard IEEE float (basic auto-convert, buf 0)",
                    CandFormat::Std(create_standard_float_wave_format(config.sample_rate, target_channels)),
                    AUDCLNT_STREAMFLAGS_EVENTCALLBACK | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM,
                    0,
                    WasapiStreamFormat {
                        channels: target_channels,
                        sample_rate: config.sample_rate,
                        sample_type: WasapiSampleType::F32,
                    },
                ));

                // 4. Standard float with 20ms buffer duration
                candidates.push((
                    "Standard IEEE float (20ms buffer)",
                    CandFormat::Std(create_standard_float_wave_format(config.sample_rate, target_channels)),
                    auto_flags,
                    200_000,
                    WasapiStreamFormat {
                        channels: target_channels,
                        sample_rate: config.sample_rate,
                        sample_type: WasapiSampleType::F32,
                    },
                ));

                // 5. Device native mix format (buf 0)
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
                }

                let mut chosen: Option<(IAudioClient, WasapiStreamFormat)> = None;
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
                                debug!(err = %e, "Failed to re-activate playback IAudioClient for candidate");
                                continue;
                            }
                        }
                    };

                    let p_fmt: *const WAVEFORMATEX = match &cand_fmt {
                        CandFormat::Std(wf) => wf as *const _,
                        CandFormat::Ext(ext) => ext as *const _ as *const _,
                        CandFormat::Raw(raw) => *raw,
                    };

                    let res = unsafe {
                        client.Initialize(
                            AUDCLNT_SHAREMODE_SHARED,
                            flags,
                            buf_duration,
                            0,
                            p_fmt,
                            None,
                        )
                    };

                    match res {
                        Ok(()) => {
                            debug!(candidate = desc, ?stream_fmt, "WASAPI playback initialized successfully");
                            chosen = Some((client, stream_fmt));
                            break;
                        }
                        Err(e) => {
                            debug!(candidate = desc, err = %e, "WASAPI playback candidate failed, trying next");
                            last_error = Some(e);
                        }
                    }
                }

                unsafe {
                    CoTaskMemFree(Some(mix_format as *const _ as *const std::ffi::c_void));
                }

                let (client, actual_format) = match chosen {
                    Some(pair) => pair,
                    None => {
                        let err_msg = last_error
                            .map(|e| e.to_string())
                            .unwrap_or_else(|| "All WASAPI playback format candidates rejected".to_string());
                        let _ = init_tx.send(Err(MediaError::Other(format!(
                            "WASAPI playback IAudioClient::Initialize failed: {err_msg}"
                        ))));
                        return;
                    }
                };

                let event: HANDLE = match unsafe { CreateEventW(None, false, false, None) } {
                    Ok(h) => h,
                    Err(err) => {
                        let _ = init_tx.send(Err(MediaError::Other(format!(
                            "Failed to create WASAPI playback event: {err}"
                        ))));
                        return;
                    }
                };

                if let Err(err) = unsafe { client.SetEventHandle(event) } {
                    unsafe {
                        let _ = CloseHandle(event);
                    }
                    let _ = init_tx.send(Err(MediaError::Other(format!(
                        "WASAPI IAudioClient::SetEventHandle failed: {err}"
                    ))));
                    return;
                }

                let buffer_frame_count = match unsafe { client.GetBufferSize() } {
                    Ok(frames) => frames,
                    Err(err) => {
                        unsafe {
                            let _ = CloseHandle(event);
                        }
                        let _ = init_tx.send(Err(MediaError::Other(format!(
                            "Failed to get WASAPI buffer size: {err}"
                        ))));
                        return;
                    }
                };

                let render: IAudioRenderClient = match unsafe { client.GetService() } {
                    Ok(r) => r,
                    Err(err) => {
                        unsafe {
                            let _ = CloseHandle(event);
                        }
                        let _ = init_tx.send(Err(MediaError::Other(format!(
                            "Failed to get IAudioRenderClient service: {err}"
                        ))));
                        return;
                    }
                };

                // Pre-fill playback buffer with initial silence to avoid immediate underflow
                let bytes_per_frame = (actual_format.channels as usize)
                    * match actual_format.sample_type {
                        WasapiSampleType::F32
                        | WasapiSampleType::I32
                        | WasapiSampleType::I24In32 => 4,
                        WasapiSampleType::I16 => 2,
                    };

                unsafe {
                    if let Ok(p_data) = render.GetBuffer(buffer_frame_count) {
                        let total_bytes = buffer_frame_count as usize * bytes_per_frame;
                        std::ptr::write_bytes(p_data, 0, total_bytes);
                        let _ = render.ReleaseBuffer(buffer_frame_count, 0);
                    }
                }

                if let Err(err) = unsafe { client.Start() } {
                    unsafe {
                        let _ = CloseHandle(event);
                    }
                    let _ = init_tx.send(Err(MediaError::Other(format!(
                        "Failed to start WASAPI playback stream: {err}"
                    ))));
                    return;
                }

                active_thread.store(true, Ordering::Relaxed);
                let _ = init_tx.send(Ok(()));
                debug!(
                    sample_rate = actual_format.sample_rate,
                    channels = actual_format.channels,
                    sample_type = ?actual_format.sample_type,
                    "WASAPI playback stream started"
                );

                let is_resampling_needed = actual_format.sample_rate != config.sample_rate;
                let mut resampler = if is_resampling_needed {
                    Some(LinearResampler::new())
                } else {
                    None
                };

                let mut mono_scratch = Vec::with_capacity(960);
                let mut resample_scratch = Vec::with_capacity(960);

                // Real-time event-driven playback loop
                while !stop_thread.load(Ordering::Relaxed) {
                    let wait_res = unsafe { WaitForSingleObject(event, 200) };
                    if wait_res == WAIT_OBJECT_0 {
                        unsafe {
                            let padding = match client.GetCurrentPadding() {
                                Ok(p) => p,
                                Err(_) => break,
                            };

                            let frames_needed = buffer_frame_count.saturating_sub(padding);
                            if frames_needed > 0 {
                                match render.GetBuffer(frames_needed) {
                                    Ok(p_data) => {
                                        let num_ch = actual_format.channels as usize;

                                        // Obtain requested mono samples from callback
                                        let source_mono: &[f32] = if is_resampling_needed {
                                            let needed_source_frames = ((frames_needed as u64
                                                * config.sample_rate as u64)
                                                / actual_format.sample_rate as u64)
                                                .max(1)
                                                as usize;
                                            mono_scratch.resize(needed_source_frames, 0.0);
                                            callback(&mut mono_scratch);

                                            if let Some(ref mut rs) = resampler {
                                                resample_scratch.clear();
                                                rs.resample_mono(
                                                    &mono_scratch,
                                                    config.sample_rate,
                                                    actual_format.sample_rate,
                                                    &mut resample_scratch,
                                                );
                                                resample_scratch.resize(frames_needed as usize, 0.0);
                                                &resample_scratch
                                            } else {
                                                &mono_scratch
                                            }
                                        } else {
                                            mono_scratch.resize(frames_needed as usize, 0.0);
                                            callback(&mut mono_scratch);
                                            &mono_scratch
                                        };

                                        match actual_format.sample_type {
                                            WasapiSampleType::F32 => {
                                                let raw_slice = std::slice::from_raw_parts_mut(
                                                    p_data as *mut f32,
                                                    frames_needed as usize * num_ch,
                                                );
                                                if num_ch == 2 {
                                                    for (frame_idx, &m) in source_mono.iter().enumerate() {
                                                        raw_slice[frame_idx * 2] = m;
                                                        raw_slice[frame_idx * 2 + 1] = m;
                                                    }
                                                } else if num_ch == 1 {
                                                    raw_slice.copy_from_slice(source_mono);
                                                } else {
                                                    for (frame_idx, &m) in source_mono.iter().enumerate() {
                                                        for c in 0..num_ch {
                                                            raw_slice[frame_idx * num_ch + c] = m;
                                                        }
                                                    }
                                                }
                                            }
                                            WasapiSampleType::I16 => {
                                                let raw_slice = std::slice::from_raw_parts_mut(
                                                    p_data as *mut i16,
                                                    frames_needed as usize * num_ch,
                                                );
                                                if num_ch == 2 {
                                                    for (frame_idx, &m) in source_mono.iter().enumerate() {
                                                        let s = (m.clamp(-1.0, 1.0) * 32767.0) as i16;
                                                        raw_slice[frame_idx * 2] = s;
                                                        raw_slice[frame_idx * 2 + 1] = s;
                                                    }
                                                } else if num_ch == 1 {
                                                    for (frame_idx, &m) in source_mono.iter().enumerate() {
                                                        raw_slice[frame_idx] =
                                                            (m.clamp(-1.0, 1.0) * 32767.0) as i16;
                                                    }
                                                } else {
                                                    for (frame_idx, &m) in source_mono.iter().enumerate() {
                                                        let s = (m.clamp(-1.0, 1.0) * 32767.0) as i16;
                                                        for c in 0..num_ch {
                                                            raw_slice[frame_idx * num_ch + c] = s;
                                                        }
                                                    }
                                                }
                                            }
                                            WasapiSampleType::I32 => {
                                                let raw_slice = std::slice::from_raw_parts_mut(
                                                    p_data as *mut i32,
                                                    frames_needed as usize * num_ch,
                                                );
                                                if num_ch == 2 {
                                                    for (frame_idx, &m) in source_mono.iter().enumerate() {
                                                        let s = (m.clamp(-1.0, 1.0) * 2147483647.0) as i32;
                                                        raw_slice[frame_idx * 2] = s;
                                                        raw_slice[frame_idx * 2 + 1] = s;
                                                    }
                                                } else if num_ch == 1 {
                                                    for (frame_idx, &m) in source_mono.iter().enumerate() {
                                                        raw_slice[frame_idx] =
                                                            (m.clamp(-1.0, 1.0) * 2147483647.0) as i32;
                                                    }
                                                } else {
                                                    for (frame_idx, &m) in source_mono.iter().enumerate() {
                                                        let s = (m.clamp(-1.0, 1.0) * 2147483647.0) as i32;
                                                        for c in 0..num_ch {
                                                            raw_slice[frame_idx * num_ch + c] = s;
                                                        }
                                                    }
                                                }
                                            }
                                            WasapiSampleType::I24In32 => {
                                                let raw_slice = std::slice::from_raw_parts_mut(
                                                    p_data as *mut i32,
                                                    frames_needed as usize * num_ch,
                                                );
                                                if num_ch == 2 {
                                                    for (frame_idx, &m) in source_mono.iter().enumerate() {
                                                        let s = ((m.clamp(-1.0, 1.0) * 8388607.0) as i32) << 8;
                                                        raw_slice[frame_idx * 2] = s;
                                                        raw_slice[frame_idx * 2 + 1] = s;
                                                    }
                                                } else if num_ch == 1 {
                                                    for (frame_idx, &m) in source_mono.iter().enumerate() {
                                                        raw_slice[frame_idx] =
                                                            ((m.clamp(-1.0, 1.0) * 8388607.0) as i32) << 8;
                                                    }
                                                } else {
                                                    for (frame_idx, &m) in source_mono.iter().enumerate() {
                                                        let s = ((m.clamp(-1.0, 1.0) * 8388607.0) as i32) << 8;
                                                        for c in 0..num_ch {
                                                            raw_slice[frame_idx * num_ch + c] = s;
                                                        }
                                                    }
                                                }
                                            }
                                        }

                                        let _ = render.ReleaseBuffer(frames_needed, 0);
                                    }
                                    Err(err) => {
                                        warn!(%err, "WASAPI render GetBuffer failed");
                                        break;
                                    }
                                }
                            }
                        }
                    }
                }

                unsafe {
                    let _ = client.Stop();
                    let _ = CloseHandle(event);
                }
                active_thread.store(false, Ordering::Relaxed);
                debug!("WASAPI playback stream ended");
            })
            .map_err(|e| {
                MediaError::Other(format!("Failed to spawn WASAPI playback thread: {e}"))
            })?;

        match init_rx.blocking_recv() {
            Ok(Ok(())) => Ok(Self { stop, active, thread: Some(thread) }),
            Ok(Err(err)) => Err(err),
            Err(_) => {
                Err(MediaError::Other("WASAPI playback thread crashed during startup".into()))
            }
        }
    }
}
