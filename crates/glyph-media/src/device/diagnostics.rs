use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::time::Duration;

use glyph_protocol::FfmpegFilterPipeline;
use parking_lot::{Mutex, RwLock};
use ringbuf::HeapRb;
use ringbuf::traits::{Consumer, Observer, Producer, Split};

use crate::audio::{AudioFilterProcessor, VoiceHighPassFilter, calculate_rms_level};
use crate::device::backends::default_backend;
use crate::device::traits::StreamConfig;
use crate::device::types::MicCaptureDiagnostics;
use crate::error::{MediaError, Result};

/// Low-latency period size: 10 ms at 48 kHz (480 frames).
pub const LOW_LATENCY_PERIOD_FRAMES: u32 = 480;
/// Maximum target lag in loopback ring buffer: ~20 ms at 48 kHz.
pub const MAX_LOOPBACK_LATENCY_SAMPLES: usize = 960;
/// Total capacity of the loopback ring buffer: ~80 ms at 48 kHz (3840 samples).
pub const LOOPBACK_BUFFER_CAPACITY: usize = 3840;

/// Check and verify microphone capture for a short duration, returning diagnostics.
pub fn check_mic_capture(
    input_device_name: Option<&str>,
    duration: Duration,
) -> Result<MicCaptureDiagnostics> {
    let backend = default_backend();

    let frames_count = Arc::new(AtomicUsize::new(0));
    let peak_amp = Arc::new(Mutex::new(0.0f32));
    let rms_accum = Arc::new(Mutex::new(Vec::new()));
    let stop = Arc::new(AtomicBool::new(false));

    let frames_cb = frames_count.clone();
    let peak_cb = peak_amp.clone();
    let rms_cb = rms_accum.clone();
    let stop_cb = stop.clone();

    let config = StreamConfig {
        device_name: input_device_name.map(|s| s.to_string()),
        sample_rate: 48_000,
        channels: 1,
        period_frames: Some(LOW_LATENCY_PERIOD_FRAMES),
    };

    let mut capture_stream = backend.create_capture_stream(
        config,
        Box::new(move |input: &[f32]| {
            if stop_cb.load(Ordering::Relaxed) {
                return;
            }
            frames_cb.fetch_add(input.len(), Ordering::Relaxed);
            let mut p = 0.0f32;
            for &s in input {
                p = p.max(s.abs());
            }
            let mut peak = peak_cb.lock();
            *peak = (*peak).max(p);
            let rms = calculate_rms_level(input);
            rms_cb.lock().push(rms);
        }),
    )?;

    let start = std::time::Instant::now();
    while start.elapsed() < duration {
        if !capture_stream.is_active() {
            let _ = capture_stream.stop();
            return Err(MediaError::Other(
                "Устройство захвата неожиданно остановилось во время проверки".into(),
            ));
        }
        std::thread::sleep(Duration::from_millis(20));
    }

    stop.store(true, Ordering::Relaxed);
    let _ = capture_stream.stop();

    let total_frames = frames_count.load(Ordering::Relaxed);
    if total_frames == 0 {
        return Err(MediaError::Other(
            "Микрофон открыт, но звуковой поток не поступает от драйвера (0 кадров). Проверьте переключатель Mute на микрофоне и доступ в Windows.".into(),
        ));
    }

    let peak = *peak_amp.lock();
    if peak == 0.0 {
        return Err(MediaError::Other(
            "Микрофон открыт и передаёт кадры, но сигнал строго равен 0.0 (цифровая тишина). Проверьте настройки микрофона или переподключите устройство.".into(),
        ));
    }

    let r_samples = rms_accum.lock();
    let avg_rms = if !r_samples.is_empty() {
        r_samples.iter().sum::<f32>() / r_samples.len() as f32
    } else {
        0.0
    };

    let dev_label = input_device_name.unwrap_or("По умолчанию (системное)").to_string();

    Ok(MicCaptureDiagnostics {
        device_name: dev_label,
        sample_rate: 48000,
        channels: 1,
        sample_format: "F32/PCM (negotiated)".to_string(),
        frames_captured: total_frames,
        peak_amplitude: peak,
        rms_level: avg_rms,
    })
}

/// Start microphone test with live volume meter and optional audio loopback
/// (hearing yourself through the output device).
/// Runs synchronously in the calling thread until `stop` is set to true.
pub fn start_mic_test<F>(
    input_device_name: Option<&str>,
    output_device_name: Option<&str>,
    loopback: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
    filters: Option<Arc<RwLock<FfmpegFilterPipeline>>>,
    on_level: F,
) -> Result<()>
where
    F: Fn(f32, bool) + Send + Sync + 'static,
{
    let backend = default_backend();

    // Ring buffer for loopback: low-latency bounded queue (3840 samples = 80ms capacity)
    let rb = HeapRb::<f32>::new(LOOPBACK_BUFFER_CAPACITY);
    let (prod, cons) = rb.split();
    let prod = Arc::new(Mutex::new(prod));
    let cons = Arc::new(Mutex::new(cons));

    let mut filter_proc = filters.as_ref().map(|f| {
        let pipeline = f.read().clone();
        AudioFilterProcessor::with_channels(pipeline, 48000.0, 1)
    });

    let mut hp_filter = VoiceHighPassFilter::new(48000.0, 80.0);
    let on_level = Arc::new(on_level);

    let stop_in = stop.clone();
    let loopback_in = loopback.clone();
    let prod_in = prod.clone();
    let on_level_in = on_level.clone();
    let filters_in = filters.clone();

    let total_callbacks = Arc::new(AtomicUsize::new(0));
    let total_callbacks_in = total_callbacks.clone();
    let last_signal_ms = Arc::new(AtomicU64::new(0));
    let last_signal_ms_in = last_signal_ms.clone();
    let start_instant = std::time::Instant::now();

    let cap_config = StreamConfig {
        device_name: input_device_name.map(|s| s.to_string()),
        sample_rate: 48_000,
        channels: 1,
        period_frames: Some(LOW_LATENCY_PERIOD_FRAMES),
    };

    let mut capture_stream = backend.create_capture_stream(
        cap_config,
        Box::new(move |input: &[f32]| {
            if stop_in.load(Ordering::Relaxed) {
                return;
            }

            let mut raw_peak = 0.0f32;
            for &s in input {
                let abs = s.abs();
                if abs > raw_peak {
                    raw_peak = abs;
                }
            }

            let elapsed_ms = start_instant.elapsed().as_millis() as u64;
            if raw_peak > 0.000001 {
                last_signal_ms_in.store(elapsed_ms, Ordering::Relaxed);
            }

            let total_cb = total_callbacks_in.fetch_add(1, Ordering::Relaxed) + 1;
            let last_sig = last_signal_ms_in.load(Ordering::Relaxed);
            // Flag as digital silence only if at least 50 callbacks arrived (~0.5 sec)
            // and NOT A SINGLE non-zero sample was ever received (last_sig == 0).
            let is_digital_silence = total_cb >= 50 && last_sig == 0;

            let mut filtered = input.to_vec();
            hp_filter.process_in_place(&mut filtered);

            if let Some(ref mut proc) = filter_proc {
                if let Some(ref live_pipeline) = filters_in {
                    let guard = live_pipeline.read();
                    if proc.pipeline() != &*guard {
                        proc.update_pipeline(guard.clone());
                    }
                }
                filtered = proc.process_f32(&filtered);
            }

            let level = calculate_rms_level(&filtered);
            on_level_in(level, is_digital_silence);

            if loopback_in.load(Ordering::Relaxed) {
                let mut p = prod_in.lock();
                let _ = p.push_slice(&filtered);
            }
        }),
    )?;

    let stop_out = stop.clone();
    let cons_out = cons.clone();
    let loopback_out = loopback.clone();

    let play_config = StreamConfig {
        device_name: output_device_name.map(|s| s.to_string()),
        sample_rate: 48_000,
        channels: 1,
        period_frames: Some(LOW_LATENCY_PERIOD_FRAMES),
    };

    let playback_stream = backend
        .create_playback_stream(
            play_config,
            Box::new(move |output: &mut [f32]| {
                if stop_out.load(Ordering::Relaxed) || !loopback_out.load(Ordering::Relaxed) {
                    output.fill(0.0);
                    return;
                }

                let mut c = cons_out.lock();
                let available = c.occupied_len();

                // Prevent loopback lag buildup: if buffer accumulated > ~20ms, drop older frames
                if available > MAX_LOOPBACK_LATENCY_SAMPLES {
                    let excess = available - MAX_LOOPBACK_LATENCY_SAMPLES;
                    let mut discard = [0.0f32; 128];
                    let mut dropped = 0;
                    while dropped < excess {
                        let to_drop = (excess - dropped).min(discard.len());
                        let n = c.pop_slice(&mut discard[..to_drop]);
                        if n == 0 {
                            break;
                        }
                        dropped += n;
                    }
                }

                let read = c.pop_slice(output);
                if read < output.len() {
                    output[read..].fill(0.0);
                }
            }),
        )
        .ok();

    while !stop.load(Ordering::Relaxed) {
        if !capture_stream.is_active() {
            break;
        }
        std::thread::sleep(Duration::from_millis(30));
    }

    let _ = capture_stream.stop();
    if let Some(mut play) = playback_stream {
        let _ = play.stop();
    }

    Ok(())
}
