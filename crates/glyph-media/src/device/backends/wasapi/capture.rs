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
use tracing::debug;

pub struct WasapiCaptureStream {
    stop: Arc<AtomicBool>,
    active: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl AudioStream for WasapiCaptureStream {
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

impl WasapiCaptureStream {
    pub fn new(
        config: StreamConfig,
        mut callback: Box<dyn FnMut(&[f32]) + Send + 'static>,
    ) -> Result<Self> {
        let stop = Arc::new(AtomicBool::new(false));
        let active = Arc::new(AtomicBool::new(false));

        let stop_thread = stop.clone();
        let active_thread = active.clone();

        // Thread rendezvous channel to ensure hardware initialization succeeds before returning
        let (init_tx, init_rx) = tokio::sync::oneshot::channel::<Result<()>>();

        let thread = std::thread::Builder::new()
            .name("glyph-wasapi-cap".into())
            .spawn(move || {
                let _com = match ComGuard::new() {
                    Ok(g) => g,
                    Err(err) => {
                        let _ = init_tx.send(Err(err));
                        return;
                    }
                };

                let device = match find_wasapi_device(eCapture, config.device_name.as_deref()) {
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
                    "WASAPI capture native device mix format"
                );

                let target_channels = native_channels.max(config.channels);

                // Build candidate format attempts in order of preference
                let mut candidates: Vec<(&'static str, CandFormat, u32, i64, WasapiStreamFormat)> = Vec::new();

                // 1. Standard IEEE float at 48kHz (no extensible header, works on legacy USB class 1 mic endpoints)
                let auto_flags = AUDCLNT_STREAMFLAGS_EVENTCALLBACK
                    | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM
                    | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;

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

                // 2. Extensible IEEE float at 48kHz with native channel mask or direct
                let ext_mask = if native_mask > 0 {
                    native_mask
                } else if target_channels == 1 {
                    0
                } else {
                    0x03
                };
                candidates.push((
                    "Extensible IEEE float (native/direct mask, 48kHz, buf 0)",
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

                // 3. Extensible IEEE float with standard speaker mask (0x04 mono / 0x03 stereo)
                candidates.push((
                    "Extensible IEEE float (standard speaker mask, 48kHz, buf 0)",
                    CandFormat::Ext(create_float_wave_format_with_mask(
                        config.sample_rate,
                        target_channels,
                        None,
                    )),
                    auto_flags,
                    0,
                    WasapiStreamFormat {
                        channels: target_channels,
                        sample_rate: config.sample_rate,
                        sample_type: WasapiSampleType::F32,
                    },
                ));

                // 4. Standard float without SRC_DEFAULT_QUALITY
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

                // 5. Standard float with 20ms buffer duration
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

                // 6. Device native mix format (buf 0) - guaranteed to succeed on all endpoints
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
                            debug!(candidate = desc, ?stream_fmt, "WASAPI capture initialized successfully");
                            chosen = Some((client, stream_fmt));
                            break;
                        }
                        Err(e) => {
                            debug!(candidate = desc, err = %e, "WASAPI capture candidate failed, trying next");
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
                            .unwrap_or_else(|| "All WASAPI capture format candidates rejected".to_string());
                        let _ = init_tx.send(Err(MediaError::Other(format!(
                            "WASAPI IAudioClient::Initialize failed: {err_msg}"
                        ))));
                        return;
                    }
                };

                let event: HANDLE = match unsafe { CreateEventW(None, false, false, None) } {
                    Ok(h) => h,
                    Err(err) => {
                        let _ = init_tx.send(Err(MediaError::Other(format!(
                            "Failed to create WASAPI event handle: {err}"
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

                let capture: IAudioCaptureClient = match unsafe { client.GetService() } {
                    Ok(c) => c,
                    Err(err) => {
                        unsafe {
                            let _ = CloseHandle(event);
                        }
                        let _ = init_tx.send(Err(MediaError::Other(format!(
                            "Failed to get IAudioCaptureClient service: {err}"
                        ))));
                        return;
                    }
                };

                if let Err(err) = unsafe { client.Start() } {
                    unsafe {
                        let _ = CloseHandle(event);
                    }
                    let _ = init_tx.send(Err(MediaError::Other(format!(
                        "Failed to start WASAPI capture stream: {err}"
                    ))));
                    return;
                }

                active_thread.store(true, Ordering::Relaxed);
                let _ = init_tx.send(Ok(()));
                debug!(
                    sample_rate = actual_format.sample_rate,
                    channels = actual_format.channels,
                    sample_type = ?actual_format.sample_type,
                    "WASAPI capture stream started"
                );

                let is_resampling_needed = actual_format.sample_rate != config.sample_rate;
                let mut resampler = if is_resampling_needed {
                    Some(LinearResampler::new())
                } else {
                    None
                };

                let mut mono_scratch = Vec::with_capacity(960);
                let mut resample_scratch = Vec::with_capacity(960);

                // Real-time event-driven capture loop
                while !stop_thread.load(Ordering::Relaxed) {
                    let wait_res = unsafe { WaitForSingleObject(event, 200) };
                    if wait_res == WAIT_OBJECT_0 {
                        unsafe {
                            let mut p_data = std::ptr::null_mut();
                            let mut num_frames = 0u32;
                            let mut flags = 0u32;

                            while let Ok(()) = capture.GetBuffer(
                                &mut p_data,
                                &mut num_frames,
                                &mut flags,
                                None,
                                None,
                            ) {
                                if num_frames == 0 {
                                    break;
                                }

                                let is_silent_flag =
                                    (flags & (AUDCLNT_BUFFERFLAGS_SILENT.0 as u32)) != 0;

                                if is_silent_flag || p_data.is_null() {
                                    let out_samples = if is_resampling_needed {
                                        ((num_frames as u64 * config.sample_rate as u64)
                                            / actual_format.sample_rate as u64)
                                            as usize
                                    } else {
                                        (num_frames * (config.channels as u32)) as usize
                                    };
                                    let silence = vec![0.0f32; out_samples];
                                    callback(&silence);
                                } else {
                                    mono_scratch.clear();
                                    let num_ch = actual_format.channels as usize;
                                    let total_raw = num_frames as usize * num_ch;

                                    match actual_format.sample_type {
                                        WasapiSampleType::F32 => {
                                            let slice = std::slice::from_raw_parts(
                                                p_data as *const f32,
                                                total_raw,
                                            );
                                            if config.channels == 1 && num_ch == 2 {
                                                for c in slice.chunks_exact(2) {
                                                    mono_scratch.push((c[0] + c[1]) * 0.5);
                                                }
                                            } else if config.channels == 1 && num_ch > 2 {
                                                for c in slice.chunks_exact(num_ch) {
                                                    let sum: f32 = c.iter().sum();
                                                    mono_scratch.push(sum / num_ch as f32);
                                                }
                                            } else {
                                                mono_scratch.extend_from_slice(slice);
                                            }
                                        }
                                        WasapiSampleType::I16 => {
                                            let slice = std::slice::from_raw_parts(
                                                p_data as *const i16,
                                                total_raw,
                                            );
                                            if config.channels == 1 && num_ch == 2 {
                                                for c in slice.chunks_exact(2) {
                                                    let s0 = c[0] as f32 / 32768.0;
                                                    let s1 = c[1] as f32 / 32768.0;
                                                    mono_scratch.push((s0 + s1) * 0.5);
                                                }
                                            } else if config.channels == 1 && num_ch > 2 {
                                                for c in slice.chunks_exact(num_ch) {
                                                    let sum: f32 = c
                                                        .iter()
                                                        .map(|&s| s as f32 / 32768.0)
                                                        .sum();
                                                    mono_scratch.push(sum / num_ch as f32);
                                                }
                                            } else {
                                                for &s in slice {
                                                    mono_scratch.push(s as f32 / 32768.0);
                                                }
                                            }
                                        }
                                        WasapiSampleType::I32 => {
                                            let slice = std::slice::from_raw_parts(
                                                p_data as *const i32,
                                                total_raw,
                                            );
                                            if config.channels == 1 && num_ch == 2 {
                                                for c in slice.chunks_exact(2) {
                                                    let s0 = c[0] as f32 / 2147483648.0;
                                                    let s1 = c[1] as f32 / 2147483648.0;
                                                    mono_scratch.push((s0 + s1) * 0.5);
                                                }
                                            } else if config.channels == 1 && num_ch > 2 {
                                                for c in slice.chunks_exact(num_ch) {
                                                    let sum: f32 = c
                                                        .iter()
                                                        .map(|&s| s as f32 / 2147483648.0)
                                                        .sum();
                                                    mono_scratch.push(sum / num_ch as f32);
                                                }
                                            } else {
                                                for &s in slice {
                                                    mono_scratch.push(s as f32 / 2147483648.0);
                                                }
                                            }
                                        }
                                        WasapiSampleType::I24In32 => {
                                            let slice = std::slice::from_raw_parts(
                                                p_data as *const i32,
                                                total_raw,
                                            );
                                            if config.channels == 1 && num_ch == 2 {
                                                for c in slice.chunks_exact(2) {
                                                    let s0 = (c[0] >> 8) as f32 / 8388608.0;
                                                    let s1 = (c[1] >> 8) as f32 / 8388608.0;
                                                    mono_scratch.push((s0 + s1) * 0.5);
                                                }
                                            } else if config.channels == 1 && num_ch > 2 {
                                                for c in slice.chunks_exact(num_ch) {
                                                    let sum: f32 = c
                                                        .iter()
                                                        .map(|&s| (s >> 8) as f32 / 8388608.0)
                                                        .sum();
                                                    mono_scratch.push(sum / num_ch as f32);
                                                }
                                            } else {
                                                for &s in slice {
                                                    mono_scratch.push((s >> 8) as f32 / 8388608.0);
                                                }
                                            }
                                        }
                                    }

                                    if let Some(ref mut rs) = resampler {
                                        resample_scratch.clear();
                                        rs.resample_mono(
                                            &mono_scratch,
                                            actual_format.sample_rate,
                                            config.sample_rate,
                                            &mut resample_scratch,
                                        );
                                        callback(&resample_scratch);
                                    } else {
                                        callback(&mono_scratch);
                                    }
                                }

                                let _ = capture.ReleaseBuffer(num_frames);
                            }
                        }
                    }
                }

                unsafe {
                    let _ = client.Stop();
                    let _ = CloseHandle(event);
                }
                active_thread.store(false, Ordering::Relaxed);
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
