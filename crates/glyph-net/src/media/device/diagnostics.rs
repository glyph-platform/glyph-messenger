use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

use glyph_protocol::FfmpegFilterPipeline;
use maudio::audio::sample_rate::SampleRate;
use maudio::device::device_builder::{DeviceBuilder, DeviceBuilderOps};
use parking_lot::{Mutex, RwLock};
use ringbuf::HeapRb;
use ringbuf::traits::{Consumer, Producer, Split};
use tracing::warn;

use crate::error::{NetError, Result};
use crate::media::device::context::{find_input_device, find_output_device};
use crate::media::device::types::{
    MicCaptureDiagnostics, VoiceHighPassFilter, calculate_rms_level, format_audio_stream_error,
};
use crate::media::filters::AudioFilterProcessor;

/// Check and verify microphone capture for a short duration, returning diagnostics.
pub fn check_mic_capture(
    input_device_name: Option<&str>,
    duration: Duration,
) -> Result<MicCaptureDiagnostics> {
    let mut builder = DeviceBuilder::capture();
    let mut builder = builder.f32();
    builder.sample_rate(SampleRate::Sr48000).capture_channels(1);

    if let Some(dev_id) = find_input_device(input_device_name) {
        builder.capture_device_id(&dev_id);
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
    let r_samples = rms_accum.lock();
    let avg_rms = if !r_samples.is_empty() {
        r_samples.iter().sum::<f32>() / r_samples.len() as f32
    } else {
        0.0
    };

    let dev_name = input_device_name.unwrap_or("По умолчанию (системное)").to_string();

    Ok(MicCaptureDiagnostics {
        device_name: dev_name,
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
    F: Fn(f32) + Send + Sync + 'static,
{
    // Ring buffer for loopback: 48000 * 0.4s = 19200 samples capacity
    let rb = HeapRb::<f32>::new(19200);
    let (prod, cons) = rb.split();
    let prod = Arc::new(Mutex::new(prod));
    let cons = Arc::new(Mutex::new(cons));

    let mut filter_proc = filters.as_ref().map(|f| {
        let pipeline = f.read().clone();
        AudioFilterProcessor::with_channels(pipeline, 48000.0, 1)
    });

    let mut hp_filter = VoiceHighPassFilter::new(48000.0, 80.0);
    let on_level = Arc::new(on_level);

    // 1. Build capture device
    let mut in_builder = DeviceBuilder::capture();
    let mut in_builder = in_builder.f32();
    in_builder.sample_rate(SampleRate::Sr48000).capture_channels(1);

    if let Some(dev_id) = find_input_device(input_device_name) {
        in_builder.capture_device_id(&dev_id);
    }

    let stop_in = stop.clone();
    let loopback_in = loopback.clone();
    let prod_in = prod.clone();
    let on_level_in = on_level.clone();
    let filters_in = filters.clone();

    let mut capture_device = in_builder
        .with_callback(move |_cb_dev, input: &[f32]| {
            if stop_in.load(Ordering::Relaxed) {
                return;
            }

            let mut filtered = input.to_vec();
            hp_filter.process_in_place(&mut filtered);

            if let Some(ref mut proc) = filter_proc {
                if let Some(ref live_pipeline) = filters_in {
                    proc.update_pipeline(live_pipeline.read().clone());
                }
                filtered = proc.process_f32(&filtered);
            }

            let level = calculate_rms_level(&filtered);
            on_level_in(level);

            if loopback_in.load(Ordering::Relaxed) {
                let mut p = prod_in.lock();
                let _ = p.push_slice(&filtered);
            }
        })
        .map_err(|e| NetError::Other(format_audio_stream_error(&e.to_string())))?;

    // 2. Build playback device for hearing yourself
    let mut out_builder = DeviceBuilder::playback();
    let mut out_builder = out_builder.f32();
    out_builder.sample_rate(SampleRate::Sr48000).playback_channels(1);

    if let Some(dev_id) = find_output_device(output_device_name) {
        out_builder.playback_device_id(&dev_id);
    }

    let stop_out = stop.clone();
    let loopback_out = loopback.clone();
    let cons_out = cons.clone();

    let playback_device = out_builder.with_callback(move |_cb_dev, output: &mut [f32]| {
        if stop_out.load(Ordering::Relaxed) || !loopback_out.load(Ordering::Relaxed) {
            output.fill(0.0);
            return;
        }

        let mut c = cons_out.lock();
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

    while !stop.load(Ordering::Relaxed) {
        std::thread::sleep(Duration::from_millis(30));
    }

    let _ = capture_device.device_stop();
    if let Some(ref mut dev) = play_dev {
        let _ = dev.device_stop();
    }

    Ok(())
}
