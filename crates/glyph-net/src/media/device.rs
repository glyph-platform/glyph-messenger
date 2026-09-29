use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use parking_lot::Mutex;
use tracing::{debug, warn};

use crate::error::{NetError, Result};

/// List all available audio input devices (microphones).
pub fn list_input_devices() -> Vec<String> {
    let host = cpal::default_host();
    let mut names = Vec::new();
    if let Ok(devices) = host.input_devices() {
        for d in devices {
            if let Ok(name) = d.name()
                && !names.contains(&name)
            {
                names.push(name);
            }
        }
    }
    names
}

/// List all available audio output devices (speakers / headphones).
pub fn list_output_devices() -> Vec<String> {
    let host = cpal::default_host();
    let mut names = Vec::new();
    if let Ok(devices) = host.output_devices() {
        for d in devices {
            if let Ok(name) = d.name()
                && !names.contains(&name)
            {
                names.push(name);
            }
        }
    }
    names
}

/// Find an input device by name, or fall back to default input device.
pub fn find_input_device(host: &cpal::Host, name: Option<&str>) -> Option<cpal::Device> {
    if let Some(target) = name
        && target != "default"
        && !target.is_empty()
        && let Ok(devices) = host.input_devices()
    {
        for dev in devices {
            if dev.name().map(|n| n == target).unwrap_or(false) {
                return Some(dev);
            }
        }
    }
    host.default_input_device()
}

/// Find an output device by name, or fall back to default output device.
pub fn find_output_device(host: &cpal::Host, name: Option<&str>) -> Option<cpal::Device> {
    if let Some(target) = name
        && target != "default"
        && !target.is_empty()
        && let Ok(devices) = host.output_devices()
    {
        for dev in devices {
            if dev.name().map(|n| n == target).unwrap_or(false) {
                return Some(dev);
            }
        }
    }
    host.default_output_device()
}

/// Synthesize a pleasant two-tone melodic chime (C5 523.25 Hz + E5 659.25 Hz)
/// with smooth attack and decay.
pub fn generate_test_chime(sample_rate: u32) -> Vec<f32> {
    let duration_secs = 0.9;
    let total_samples = (sample_rate as f32 * duration_secs) as usize;
    let mut samples = Vec::with_capacity(total_samples);

    let f1 = 523.25_f32; // C5
    let f2 = 659.25_f32; // E5
    let pi2 = 2.0 * std::f32::consts::PI;

    for i in 0..total_samples {
        let t = i as f32 / sample_rate as f32;

        // Tone 1: 0.0s to 0.45s
        let tone1 = if t < 0.45 {
            let env = (t / 0.05).min(1.0) * (1.0 - t / 0.45).powf(1.5);
            (pi2 * f1 * t).sin() * env * 0.22
        } else {
            0.0
        };

        // Tone 2: 0.20s to 0.85s
        let tone2 = if (0.20..0.85).contains(&t) {
            let t_rel = t - 0.20;
            let env = (t_rel / 0.05).min(1.0) * (1.0 - t_rel / 0.65).powf(1.8);
            (pi2 * f2 * t_rel).sin() * env * 0.25
        } else {
            0.0
        };

        samples.push((tone1 + tone2).clamp(-1.0, 1.0));
    }

    samples
}

/// Calculate normalized volume level (0.0 .. 1.0) from raw PCM samples.
pub fn calculate_rms_level(samples: &[f32]) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }
    let sum_sq: f32 = samples.iter().map(|&s| s * s).sum();
    let rms = (sum_sq / samples.len() as f32).sqrt();
    // Scale RMS so normal speaking voice is around 0.3 - 0.7
    (rms * 4.5).clamp(0.0, 1.0)
}

/// Play a test sound through the designated output device.
/// Runs synchronously in the calling thread until finished or `stop` is set.
pub fn play_test_sound(output_device_name: Option<&str>, stop: Arc<AtomicBool>) -> Result<()> {
    let host = cpal::default_host();
    let device = find_output_device(&host, output_device_name)
        .ok_or_else(|| NetError::Other("no output device found".into()))?;

    let config = device
        .default_output_config()
        .map_err(|e| NetError::Other(format!("failed to get default output config: {e}")))?;

    let sample_rate = config.sample_rate().0;
    let channels = config.channels() as usize;
    let mono_samples = generate_test_chime(sample_rate);
    let total_frames = mono_samples.len();

    let play_pos = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let stop_cb = stop.clone();
    let stream_config: cpal::StreamConfig = config.clone().into();

    let stream = match config.sample_format() {
        cpal::SampleFormat::F32 => {
            let pos = play_pos.clone();
            let mono = mono_samples.clone();
            device.build_output_stream(
                &stream_config,
                move |data: &mut [f32], _| {
                    if stop_cb.load(Ordering::Relaxed) {
                        data.fill(0.0);
                        return;
                    }
                    let mut current = pos.load(Ordering::Relaxed);
                    for frame in data.chunks_mut(channels) {
                        let val = if current < total_frames {
                            let s = mono[current];
                            current += 1;
                            s
                        } else {
                            0.0
                        };
                        for ch in frame.iter_mut() {
                            *ch = val;
                        }
                    }
                    pos.store(current, Ordering::Relaxed);
                },
                |err| warn!(%err, "test sound output error"),
                None,
            )
        }
        cpal::SampleFormat::I16 => {
            let pos = play_pos.clone();
            let mono = mono_samples.clone();
            device.build_output_stream(
                &stream_config,
                move |data: &mut [i16], _| {
                    if stop_cb.load(Ordering::Relaxed) {
                        data.fill(0);
                        return;
                    }
                    let mut current = pos.load(Ordering::Relaxed);
                    for frame in data.chunks_mut(channels) {
                        let val = if current < total_frames {
                            let s = mono[current];
                            current += 1;
                            (s * 32767.0) as i16
                        } else {
                            0
                        };
                        for ch in frame.iter_mut() {
                            *ch = val;
                        }
                    }
                    pos.store(current, Ordering::Relaxed);
                },
                |err| warn!(%err, "test sound output error"),
                None,
            )
        }
        cpal::SampleFormat::U16 => {
            let pos = play_pos.clone();
            let mono = mono_samples.clone();
            device.build_output_stream(
                &stream_config,
                move |data: &mut [u16], _| {
                    if stop_cb.load(Ordering::Relaxed) {
                        data.fill(32768);
                        return;
                    }
                    let mut current = pos.load(Ordering::Relaxed);
                    for frame in data.chunks_mut(channels) {
                        let val = if current < total_frames {
                            let s = mono[current];
                            current += 1;
                            ((s * 32767.0) as i32 + 32768) as u16
                        } else {
                            32768
                        };
                        for ch in frame.iter_mut() {
                            *ch = val;
                        }
                    }
                    pos.store(current, Ordering::Relaxed);
                },
                |err| warn!(%err, "test sound output error"),
                None,
            )
        }
        fmt => {
            return Err(NetError::Other(format!("unsupported output sample format: {fmt:?}")));
        }
    }
    .map_err(|e| NetError::Other(format!("failed to build output stream: {e}")))?;

    stream
        .play()
        .map_err(|e| NetError::Other(format!("failed to start playback: {e}")))?;

    while !stop.load(Ordering::Relaxed) && play_pos.load(Ordering::Relaxed) < total_frames {
        std::thread::sleep(Duration::from_millis(30));
    }
    // Allow slight tail to drain
    std::thread::sleep(Duration::from_millis(50));
    stop.store(true, Ordering::Relaxed);
    Ok(())
}

/// Simple linear resampler for loopback audio.
fn resample_linear(input: &[f32], in_rate: u32, out_rate: u32) -> Vec<f32> {
    if in_rate == out_rate || input.is_empty() {
        return input.to_vec();
    }
    let ratio = out_rate as f32 / in_rate as f32;
    let out_len = ((input.len() as f32) * ratio).round() as usize;
    let mut out = Vec::with_capacity(out_len.max(1));
    for i in 0..out_len {
        let src = ((i as f32) / ratio) as usize;
        out.push(*input.get(src.min(input.len() - 1)).unwrap_or(&0.0));
    }
    out
}

/// Start microphone test with live volume meter and optional audio loopback
/// (hearing yourself through the output device).
/// Runs synchronously in the calling thread until `stop` is set to true.
pub fn start_mic_test<F>(
    input_device_name: Option<&str>,
    output_device_name: Option<&str>,
    loopback: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
    on_level: F,
) -> Result<()>
where
    F: Fn(f32) + Send + Sync + 'static,
{
    let host = cpal::default_host();
    let in_device = find_input_device(&host, input_device_name)
        .ok_or_else(|| NetError::Other("no input device found".into()))?;

    let in_config = in_device
        .default_input_config()
        .map_err(|e| NetError::Other(format!("failed to get input config: {e}")))?;

    let in_rate = in_config.sample_rate().0;
    let in_channels = in_config.channels() as usize;

    let loopback_buf = Arc::new(Mutex::new(VecDeque::<f32>::with_capacity(16384)));

    // Loopback output stream
    let _out_stream = if let Some(out_device) = find_output_device(&host, output_device_name) {
        match out_device.default_output_config() {
            Ok(out_config) => {
                let out_rate = out_config.sample_rate().0;
                let out_channels = out_config.channels() as usize;
                let out_stream_cfg: cpal::StreamConfig = out_config.clone().into();
                let buf_clone = loopback_buf.clone();
                let stop_out = stop.clone();
                let loopback_out = loopback.clone();

                let res = match out_config.sample_format() {
                    cpal::SampleFormat::F32 => out_device.build_output_stream(
                        &out_stream_cfg,
                        move |data: &mut [f32], _| {
                            if stop_out.load(Ordering::Relaxed) || !loopback_out.load(Ordering::Relaxed) {
                                data.fill(0.0);
                                return;
                            }
                            let mut q = buf_clone.lock();
                            for frame in data.chunks_mut(out_channels) {
                                let s = q.pop_front().unwrap_or(0.0);
                                for ch in frame.iter_mut() {
                                    *ch = s;
                                }
                            }
                        },
                        |err| debug!(%err, "loopback output error"),
                        None,
                    ),
                    cpal::SampleFormat::I16 => {
                        let loopback_out_i16 = loopback.clone();
                        out_device.build_output_stream(
                            &out_stream_cfg,
                            move |data: &mut [i16], _| {
                                if stop_out.load(Ordering::Relaxed) || !loopback_out_i16.load(Ordering::Relaxed) {
                                    data.fill(0);
                                    return;
                                }
                                let mut q = buf_clone.lock();
                                for frame in data.chunks_mut(out_channels) {
                                    let s = q.pop_front().unwrap_or(0.0);
                                    let i16_val = (s * 32767.0) as i16;
                                    for ch in frame.iter_mut() {
                                        *ch = i16_val;
                                    }
                                }
                            },
                            |err| debug!(%err, "loopback output error"),
                            None,
                        )
                    },
                    _ => {
                            warn!("unsupported loopback output format: {:?}", out_config.sample_format());
                            Err(cpal::BuildStreamError::StreamConfigNotSupported)
                        }
                    };

                    match res {
                        Ok(stream) => {
                            let _ = stream.play();
                            Some((stream, out_rate))
                        }
                        Err(e) => {
                            warn!(%e, "could not start loopback output stream");
                            None
                        }
                    }
                }
                Err(e) => {
                    warn!(%e, "could not get output config for loopback");
                    None
                }
            }
        } else {
            None
        };

    let target_out_rate = _out_stream.as_ref().map(|(_, rate)| *rate).unwrap_or(in_rate);
    let buf_for_in = loopback_buf.clone();
    let stop_in = stop.clone();
    let on_level = Arc::new(on_level);
    let in_stream_cfg: cpal::StreamConfig = in_config.clone().into();

    let in_stream = match in_config.sample_format() {
        cpal::SampleFormat::F32 => {
            let on_lvl = on_level.clone();
            let loopback_f32 = loopback.clone();
            let buf_f32 = buf_for_in.clone();
            in_device.build_input_stream(
                &in_stream_cfg,
                move |data: &[f32], _| {
                    if stop_in.load(Ordering::Relaxed) {
                        return;
                    }
                    // Mix multi-channel input to mono
                    let mut mono = Vec::with_capacity(data.len() / in_channels.max(1));
                    for chunk in data.chunks(in_channels.max(1)) {
                        let sum: f32 = chunk.iter().sum();
                        mono.push(sum / in_channels.max(1) as f32);
                    }
                    let level = calculate_rms_level(&mono);
                    on_lvl(level);

                    if loopback_f32.load(Ordering::Relaxed) {
                        let resampled = resample_linear(&mono, in_rate, target_out_rate);
                        let mut q = buf_f32.lock();
                        // Prevent excessive latency by dropping old backlog
                        if q.len() > 16384 {
                            q.drain(..8192);
                        }
                        q.extend(resampled);
                    }
                },
                |err| warn!(%err, "mic test input error"),
                None,
            )
        }
        cpal::SampleFormat::I16 => {
            let on_lvl = on_level.clone();
            let loopback_i16 = loopback.clone();
            let buf_i16 = buf_for_in.clone();
            in_device.build_input_stream(
                &in_stream_cfg,
                move |data: &[i16], _| {
                    if stop_in.load(Ordering::Relaxed) {
                        return;
                    }
                    let mut mono = Vec::with_capacity(data.len() / in_channels.max(1));
                    for chunk in data.chunks(in_channels.max(1)) {
                        let sum: f32 = chunk.iter().map(|&s| s as f32 / 32768.0).sum();
                        mono.push(sum / in_channels.max(1) as f32);
                    }
                    let level = calculate_rms_level(&mono);
                    on_lvl(level);

                    if loopback_i16.load(Ordering::Relaxed) {
                        let resampled = resample_linear(&mono, in_rate, target_out_rate);
                        let mut q = buf_i16.lock();
                        if q.len() > 16384 {
                            q.drain(..8192);
                        }
                        q.extend(resampled);
                    }
                },
                |err| warn!(%err, "mic test input error"),
                None,
            )
        }
        fmt => {
            return Err(NetError::Other(format!("unsupported input sample format: {fmt:?}")));
        }
    }
    .map_err(|e| NetError::Other(format!("failed to build input stream: {e}")))?;

    in_stream
        .play()
        .map_err(|e| NetError::Other(format!("failed to start mic stream: {e}")))?;

    while !stop.load(Ordering::Relaxed) {
        std::thread::sleep(Duration::from_millis(40));
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_chime_generation() {
        let samples = generate_test_chime(44100);
        assert_eq!(samples.len(), (44100.0 * 0.9) as usize);
        // Check peak amplitude is safe
        let max_val = samples.iter().fold(0.0f32, |acc, &s| acc.max(s.abs()));
        assert!(max_val > 0.05, "chime should produce audible signal");
        assert!(max_val <= 1.0, "chime should not clip");
    }

    #[test]
    fn test_rms_level() {
        let silence = vec![0.0f32; 1000];
        assert_eq!(calculate_rms_level(&silence), 0.0);

        let sine: Vec<f32> = (0..1000)
            .map(|i| (i as f32 * 0.1).sin() * 0.5)
            .collect();
        let lvl = calculate_rms_level(&sine);
        assert!(lvl > 0.1 && lvl <= 1.0);
    }

    #[test]
    fn test_resample_linear() {
        let input = vec![0.0, 0.5, 1.0, 0.5, 0.0];
        let upsampled = resample_linear(&input, 1000, 2000);
        assert_eq!(upsampled.len(), 10);
        let downsampled = resample_linear(&input, 2000, 1000);
        assert_eq!(downsampled.len(), 3);
    }
}
