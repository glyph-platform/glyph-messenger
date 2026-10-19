use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

use maudio::audio::sample_rate::SampleRate;
use maudio::device::DeviceOps;
use maudio::device::device_builder::{DeviceBuilder, DeviceBuilderOps};
use tracing::warn;

use crate::error::{NetError, Result};
use crate::media::device::context::find_output_device;
use crate::media::device::types::generate_test_chime;

/// Play a slice of decoded F32 PCM samples on an output device.
pub fn play_decoded_samples(
    device_name: Option<&str>,
    samples: &[f32],
    sample_rate: u32,
    channels: u16,
    stop: Arc<AtomicBool>,
    on_started: Option<Box<dyn FnOnce() + Send>>,
) -> Result<()> {
    if samples.is_empty() {
        return Ok(());
    }

    let channels = channels.max(1);
    let sr = SampleRate::try_from(sample_rate as i32).unwrap_or(SampleRate::Sr48000);

    let mut builder = DeviceBuilder::playback();
    let mut builder = builder.f32();
    builder.sample_rate(sr).playback_channels(channels as u32);

    if let Some(target) = device_name
        && target != "default"
        && !target.is_empty()
    {
        if let Some(dev_id) = find_output_device(Some(target)) {
            builder.playback_device_id(&dev_id);
        } else {
            warn!(target_device = %target, "Requested output device not found, falling back to system default");
        }
    }

    let samples_arc = Arc::new(samples.to_vec());
    let play_pos = Arc::new(AtomicUsize::new(0));

    let samples_cb = samples_arc.clone();
    let play_pos_cb = play_pos.clone();
    let stop_cb = stop.clone();

    let mut device = builder
        .with_callback(move |_cb_dev, output: &mut [f32]| {
            if stop_cb.load(Ordering::Relaxed) {
                output.fill(0.0);
                return;
            }

            let mut pos = play_pos_cb.load(Ordering::Relaxed);
            for sample in output.iter_mut() {
                if pos < samples_cb.len() {
                    *sample = samples_cb[pos];
                    pos += 1;
                } else {
                    *sample = 0.0;
                }
            }
            play_pos_cb.store(pos, Ordering::Relaxed);
        })
        .map_err(|e| NetError::Other(format!("Failed to build playback device: {e}")))?;

    device
        .device_start()
        .map_err(|e| NetError::Other(format!("Failed to start playback device: {e}")))?;

    if let Some(on_started) = on_started {
        on_started();
    }

    let mut last_pos = 0;
    let mut last_progress_time = std::time::Instant::now();

    while !stop.load(Ordering::Relaxed) {
        if device.data_callback_panicked() {
            let _ = device.device_stop();
            return Err(NetError::Other(
                "Аудиоустройство вывода вызвало сбой (callback panic)".into(),
            ));
        }

        if !device.is_started() {
            let _ = device.device_stop();
            return Err(NetError::Other(
                "Устройство вывода неожиданно остановилось (is_started = false). Проверьте подключение наушников/колонок.".into(),
            ));
        }

        let current_pos = play_pos.load(Ordering::Relaxed);
        if current_pos >= samples_arc.len() {
            // Give hardware buffer a short moment to flush out the last frames
            std::thread::sleep(Duration::from_millis(50));
            break;
        }

        if current_pos != last_pos {
            last_pos = current_pos;
            last_progress_time = std::time::Instant::now();
        } else {
            let timeout = if current_pos == 0 {
                Duration::from_millis(600)
            } else {
                Duration::from_millis(350)
            };
            if last_progress_time.elapsed() >= timeout {
                let _ = device.device_stop();
                return Err(NetError::Other(
                    "Устройство вывода перестало воспроизводить звук (stalled). Проверьте аудиоустройство в системе.".into(),
                ));
            }
        }

        std::thread::sleep(Duration::from_millis(15));
    }

    let _ = device.device_stop();
    Ok(())
}

/// Plays a pleasant test chime sound to test the speakers / headphones.
pub fn play_test_sound(
    output_device_name: Option<&str>,
    stop: Arc<AtomicBool>,
    on_started: Option<Box<dyn FnOnce() + Send>>,
) -> Result<()> {
    let chime_samples = generate_test_chime(48000);
    play_decoded_samples(output_device_name, &chime_samples, 48000, 1, stop, on_started)
}

/// Decode and play an audio file (e.g. notification ringtone).
pub fn play_audio_file<P: AsRef<Path>>(
    path: P,
    sample_rate: u32,
    channels: u16,
    device_name: Option<&str>,
    stop: Arc<AtomicBool>,
    on_started: Option<Box<dyn FnOnce() + Send>>,
) -> Result<()> {
    let samples = crate::media::audio::decode_audio_file(path, sample_rate, channels)?;
    play_decoded_samples(device_name, &samples, sample_rate, channels, stop, on_started)
}

/// Decode and play audio from bytes in memory.
pub fn play_audio_bytes(
    bytes: &[u8],
    sample_rate: u32,
    channels: u16,
    device_name: Option<&str>,
    stop: Arc<AtomicBool>,
    on_started: Option<Box<dyn FnOnce() + Send>>,
) -> Result<()> {
    let samples = crate::media::audio::decode_audio_bytes(bytes, sample_rate, channels)?;
    play_decoded_samples(device_name, &samples, sample_rate, channels, stop, on_started)
}
