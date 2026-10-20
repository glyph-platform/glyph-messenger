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

impl WasapiPlaybackStream {
    pub fn new(
        config: StreamConfig,
        mut callback: Box<dyn FnMut(&mut [f32]) + Send + 'static>,
    ) -> Result<Self> {
        let stop = Arc::new(AtomicBool::new(false));
        let active = Arc::new(AtomicBool::new(false));

        let stop_thread = stop.clone();
        let active_thread = active.clone();

        // Rendezvous channel for deterministic stream startup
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

                let client: IAudioClient = match unsafe { device.Activate(CLSCTX_ALL, None) } {
                    Ok(c) => c,
                    Err(err) => {
                        let _ = init_tx.send(Err(MediaError::Other(format!(
                            "Failed to activate WASAPI playback IAudioClient: {err}"
                        ))));
                        return;
                    }
                };

                let mut dev_channels = config.channels;
                if let Ok(mix_format) = unsafe { client.GetMixFormat() } {
                    let pwfx = unsafe { &*mix_format };
                    let mix_channels = pwfx.nChannels;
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
                        "WASAPI playback IAudioClient::Initialize failed: {err}"
                    ))));
                    return;
                }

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
                unsafe {
                    if let Ok(p_data) = render.GetBuffer(buffer_frame_count) {
                        let total_samples =
                            (buffer_frame_count * (config.channels as u32)) as usize;
                        let slice =
                            std::slice::from_raw_parts_mut(p_data as *mut f32, total_samples);
                        slice.fill(0.0);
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
                    sample_rate = config.sample_rate,
                    channels = config.channels,
                    "WASAPI playback stream started"
                );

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
                                        let raw_samples =
                                            (frames_needed * (dev_channels as u32)) as usize;
                                        let raw_slice = std::slice::from_raw_parts_mut(
                                            p_data as *mut f32,
                                            raw_samples,
                                        );
                                        if config.channels == 1 && dev_channels == 2 {
                                            // Duplicate mono to stereo Left and Right channels
                                            let mut mono_buf = vec![0.0f32; frames_needed as usize];
                                            callback(&mut mono_buf);
                                            for (frame_idx, &m) in mono_buf.iter().enumerate() {
                                                raw_slice[frame_idx * 2] = m;
                                                raw_slice[frame_idx * 2 + 1] = m;
                                            }
                                        } else if config.channels == dev_channels {
                                            callback(raw_slice);
                                        } else {
                                            let mut mono_buf = vec![0.0f32; frames_needed as usize];
                                            callback(&mut mono_buf);
                                            let ch = dev_channels as usize;
                                            for (frame_idx, &m) in mono_buf.iter().enumerate() {
                                                for c in 0..ch {
                                                    raw_slice[frame_idx * ch + c] = m;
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
