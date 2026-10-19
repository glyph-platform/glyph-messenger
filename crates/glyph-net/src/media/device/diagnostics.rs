use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::time::Duration;

use glyph_protocol::FfmpegFilterPipeline;
use maudio::audio::sample_rate::SampleRate;
use maudio::device::DeviceOps;
use maudio::device::device_builder::{DeviceBuilder, DeviceBuilderOps};
use parking_lot::{Mutex, RwLock};
use ringbuf::HeapRb;
use ringbuf::traits::{Consumer, Observer, Producer, Split};
use tracing::warn;

use crate::error::{NetError, Result};
use crate::media::device::context::{find_input_device, find_output_device};
use crate::media::device::types::{
    MicCaptureDiagnostics, VoiceHighPassFilter, calculate_rms_level, format_audio_stream_error,
};
use crate::media::filters::AudioFilterProcessor;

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
    let mut builder = DeviceBuilder::capture();
    let mut builder = builder.f32();
    builder.sample_rate(SampleRate::Sr48000).capture_channels(1);

    let (dev_id_opt, actual_dev_name) = if let Some(target) = input_device_name
        && target != "default"
        && !target.is_empty()
    {
        if let Some(dev_id) = find_input_device(Some(target)) {
            (Some(dev_id), target.to_string())
        } else {
            warn!(requested_device = %target, "Requested input device not found, falling back to system default");
            (None, format!("{target} (не найдено, используется по умолчанию)"))
        }
    } else {
        (None, "По умолчанию (системное)".to_string())
    };

    if let Some(ref dev_id) = dev_id_opt {
        builder.capture_device_id(dev_id);
    }

    let frames_count = Arc::new(AtomicUsize::new(0));
    let peak_amp = Arc::new(Mutex::new(0.0f32));
    let rms_accum = Arc::new(Mutex::new(Vec::new()));
    let stop = Arc::new(AtomicBool::new(false));

    let frames_cb = frames_count.clone();
    let peak_cb = peak_amp.clone();
    let rms_cb = rms_accum.clone();
    let stop_cb = stop.clone();

    let mut device = builder
        .with_callback(move |_cb_dev, input: &[f32]| {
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
        })
        .map_err(|e| NetError::Other(format_audio_stream_error(&e.to_string())))?;

    device
        .device_start()
        .map_err(|e| NetError::Other(format_audio_stream_error(&e.to_string())))?;

    let start = std::time::Instant::now();
    while start.elapsed() < duration {
        if device.data_callback_panicked() {
            let _ = device.device_stop();
            return Err(NetError::Other("Сбой аудиопотока микрофона (callback panic)".into()));
        }
        if !device.is_started() {
            let _ = device.device_stop();
            return Err(NetError::Other(
                "Устройство захвата неожиданно остановилось (is_started = false)".into(),
            ));
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    stop.store(true, Ordering::Relaxed);
    let _ = device.device_stop();

    let total_frames = frames_count.load(Ordering::Relaxed);
    if total_frames == 0 {
        return Err(NetError::Other(
            "Микрофон открыт, но звуковой поток не поступает от драйвера (0 кадров). Проверьте переключатель Mute на микрофоне и доступ в Windows.".into(),
        ));
    }

    let peak = *peak_amp.lock();
    if peak <= 0.0000001 {
        return Err(NetError::Other(
            "Микрофон открыт и передаёт кадры, но сигнал строго равен 0.0 (цифровая тишина). Проверьте настройки микрофона или переподключите устройство.".into(),
        ));
    }

    let r_samples = rms_accum.lock();
    let avg_rms = if !r_samples.is_empty() {
        r_samples.iter().sum::<f32>() / r_samples.len() as f32
    } else {
        0.0
    };

    Ok(MicCaptureDiagnostics {
        device_name: actual_dev_name,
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

    // 1. Build capture device (native WASAPI shared mode period, ~10ms)
    let mut in_builder = DeviceBuilder::capture();
    let mut in_builder = in_builder.f32();
    in_builder.sample_rate(SampleRate::Sr48000).capture_channels(1);

    if let Some(target) = input_device_name
        && target != "default"
        && !target.is_empty()
    {
        if let Some(dev_id) = find_input_device(Some(target)) {
            in_builder.capture_device_id(&dev_id);
        } else {
            warn!(requested_device = %target, "Requested input device not found, falling back to system default");
        }
    }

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

    let mut capture_device = in_builder
        .with_callback(move |_cb_dev, input: &[f32]| {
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
            // Flag as digital silence only if at least 100 callbacks arrived (~1 sec)
            // and NOT A SINGLE non-zero sample was ever received (last_sig == 0).
            // Normal speech pauses after sound has been detected must NOT be flagged as digital silence.
            let is_digital_silence = total_cb >= 100 && last_sig == 0;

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
        })
        .map_err(|e| NetError::Other(format_audio_stream_error(&e.to_string())))?;

    // 2. Build playback device for hearing yourself (native WASAPI shared mode period, ~10ms)
    let mut out_builder = DeviceBuilder::playback();
    let mut out_builder = out_builder.f32();
    out_builder.sample_rate(SampleRate::Sr48000).playback_channels(1);

    if let Some(target) = output_device_name
        && target != "default"
        && !target.is_empty()
    {
        if let Some(dev_id) = find_output_device(Some(target)) {
            out_builder.playback_device_id(&dev_id);
        } else {
            warn!(requested_device = %target, "Requested loopback output device not found, falling back to system default");
        }
    }

    let stop_out = stop.clone();
    let loopback_out = loopback.clone();
    let cons_out = cons.clone();
    let mut was_loopback_active = false;

    let playback_device = out_builder.with_callback(move |_cb_dev, output: &mut [f32]| {
        let is_loopback = loopback_out.load(Ordering::Relaxed);
        if stop_out.load(Ordering::Relaxed) || !is_loopback {
            if was_loopback_active {
                // Toggled off: clear buffer to avoid hearing stale audio if re-enabled later
                cons_out.lock().clear();
                was_loopback_active = false;
            }
            output.fill(0.0);
            return;
        }

        let mut c = cons_out.lock();
        if !was_loopback_active {
            was_loopback_active = true;
        }

        let occupied = c.occupied_len();
        // Allow a small pre-roll before starting playback so minor scheduling jitter doesn't underflow
        if occupied < output.len() {
            output.fill(0.0);
            return;
        }

        // Latency control: keep queue backlog under target limit (output requested + max margin)
        let target_max_backlog = output.len() + MAX_LOOPBACK_LATENCY_SAMPLES;
        if occupied > target_max_backlog {
            let excess = occupied - target_max_backlog;
            c.skip(excess);
        }

        let read = c.pop_slice(output);
        if read < output.len() {
            output[read..].fill(0.0);
        }
    });

    capture_device
        .device_start()
        .map_err(|e| NetError::Other(format_audio_stream_error(&e.to_string())))?;

    let mut play_dev = match playback_device {
        Ok(mut dev) => {
            if let Err(e) = dev.device_start() {
                warn!(%e, "Failed to start loopback playback device");
                None
            } else {
                Some(dev)
            }
        }
        Err(e) => {
            warn!(%e, "Failed to build loopback playback device");
            None
        }
    };

    let start_time = std::time::Instant::now();
    let mut checked_initial_frames = false;
    let mut last_cb_count = 0;
    let mut last_progress_time = std::time::Instant::now();

    while !stop.load(Ordering::Relaxed) {
        if capture_device.data_callback_panicked() {
            let _ = capture_device.device_stop();
            return Err(NetError::Other("Сбой аудиопотока микрофона (callback panic)".into()));
        }

        if !capture_device.is_started() {
            let _ = capture_device.device_stop();
            return Err(NetError::Other(
                "Устройство захвата звука неожиданно остановилось (is_started = false). Проверьте подключение микрофона.".into(),
            ));
        }

        let cur_cb_count = total_callbacks.load(Ordering::Relaxed);
        if cur_cb_count != last_cb_count {
            last_cb_count = cur_cb_count;
            last_progress_time = std::time::Instant::now();
        }

        let elapsed = start_time.elapsed();
        if !checked_initial_frames && elapsed >= Duration::from_millis(600) {
            checked_initial_frames = true;
            if cur_cb_count == 0 {
                let _ = capture_device.device_stop();
                return Err(NetError::Other(
                    "Аудиопоток не поступает с микрофона (0 кадров за 600 мс). Проверьте переключатель Mute и разрешения Windows.".into(),
                ));
            }
        }

        if checked_initial_frames && last_progress_time.elapsed() >= Duration::from_millis(800) {
            let _ = capture_device.device_stop();
            return Err(NetError::Other(
                "Поток аудиоданных с микрофона прервался (нет кадров > 800 мс)".into(),
            ));
        }

        std::thread::sleep(Duration::from_millis(30));
    }

    let _ = capture_device.device_stop();
    if let Some(ref mut dev) = play_dev {
        let _ = dev.device_stop();
    }

    Ok(())
}
