use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;

use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0};
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::CLSCTX_ALL;
use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};

use crate::device::backends::wasapi::com::ComGuard;
use crate::device::backends::wasapi::devices::find_wasapi_device;
use crate::device::backends::wasapi::format::create_float_wave_format;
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

impl WasapiCaptureStream {
    pub fn new(
        config: StreamConfig,
        mut callback: Box<dyn FnMut(&[f32]) + Send + 'static>,
    ) -> Result<Self> {
        let stop = Arc::new(AtomicBool::new(false));
        let active = Arc::new(AtomicBool::new(false));

        let stop_thread = stop.clone();
        let active_thread = active.clone();

        // 1. Thread rendezvous channel to ensure hardware initialization succeeds before returning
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

                let client: IAudioClient = match unsafe { device.Activate(CLSCTX_ALL, None) } {
                    Ok(c) => c,
                    Err(err) => {
                        let _ = init_tx.send(Err(MediaError::Other(format!(
                            "Failed to activate WASAPI capture IAudioClient: {err}"
                        ))));
                        return;
                    }
                };

                let mut dev_channels = config.channels;
                if let Ok(mix_format) = unsafe { client.GetMixFormat() } {
                    let pwfx = unsafe { &*mix_format };
                    let mix_channels = pwfx.nChannels;
                    let mix_rate = pwfx.nSamplesPerSec;
                    let mix_bits = pwfx.wBitsPerSample;
                    let mix_tag = pwfx.wFormatTag;
                    debug!(
                        mix_channels,
                        mix_rate, mix_bits, mix_tag, "WASAPI engine native mix format"
                    );
                    if mix_channels > 0 {
                        dev_channels = mix_channels;
                    }
                    unsafe {
                        windows::Win32::System::Com::CoTaskMemFree(Some(
                            mix_format as *const _ as *const std::ffi::c_void,
                        ));
                    }
                }

                let wave_format = create_float_wave_format(config.sample_rate, dev_channels);
                let buffer_duration_100ns = 200_000i64; // 20 ms
                let stream_flags = AUDCLNT_STREAMFLAGS_EVENTCALLBACK
                    | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM
                    | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;

                let init_res = unsafe {
                    client.Initialize(
                        AUDCLNT_SHAREMODE_SHARED,
                        stream_flags,
                        buffer_duration_100ns,
                        0,
                        &wave_format as *const _ as *const WAVEFORMATEX,
                        None,
                    )
                };

                if let Err(err) = init_res {
                    let _ = init_tx.send(Err(MediaError::Other(format!(
                        "WASAPI IAudioClient::Initialize failed: {err}"
                    ))));
                    return;
                }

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
                    sample_rate = config.sample_rate,
                    channels = config.channels,
                    "WASAPI capture stream started"
                );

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
                                let out_samples = (num_frames * (config.channels as u32)) as usize;
                                if is_silent_flag || p_data.is_null() {
                                    let silence = vec![0.0f32; out_samples];
                                    callback(&silence);
                                } else {
                                    let raw_samples = (num_frames * (dev_channels as u32)) as usize;
                                    let raw_slice = std::slice::from_raw_parts(
                                        p_data as *const f32,
                                        raw_samples,
                                    );
                                    if config.channels == 1 && dev_channels == 2 {
                                        let mut mono = Vec::with_capacity(num_frames as usize);
                                        for c in raw_slice.chunks_exact(2) {
                                            mono.push((c[0] + c[1]) * 0.5);
                                        }
                                        callback(&mono);
                                    } else if config.channels == dev_channels {
                                        callback(raw_slice);
                                    } else {
                                        let ch = dev_channels as usize;
                                        let mut mono = Vec::with_capacity(num_frames as usize);
                                        for c in raw_slice.chunks_exact(ch) {
                                            let sum: f32 = c.iter().sum();
                                            mono.push(sum / ch as f32);
                                        }
                                        callback(&mono);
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
