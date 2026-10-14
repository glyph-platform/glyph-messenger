use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use glyph_protocol::FfmpegFilterPipeline;
use parking_lot::{Mutex, RwLock};
use tracing::{debug, warn};

use crate::error::{NetError, Result};
use crate::media::filters::AudioFilterProcessor;

/// Representation of an audio device with an internal identifier and user-facing friendly name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioDeviceInfo {
    pub id: String,
    pub name: String,
}

#[cfg(target_os = "linux")]
fn get_pactl_default_description(is_input: bool) -> Option<String> {
    let kind = if is_input { "source" } else { "sink" };
    let def_out =
        std::process::Command::new("pactl").arg(format!("get-default-{}", kind)).output().ok()?;
    if !def_out.status.success() {
        return None;
    }
    let target = String::from_utf8_lossy(&def_out.stdout).trim().to_string();
    if target.is_empty() {
        return None;
    }

    let list_out =
        std::process::Command::new("pactl").args(["list", &format!("{kind}s")]).output().ok()?;
    if !list_out.status.success() {
        return Some(target);
    }

    let text = String::from_utf8_lossy(&list_out.stdout);
    parse_pactl_desc(&text, &target).or(Some(target))
}

#[cfg(target_os = "linux")]
fn parse_pactl_desc(text: &str, target_name: &str) -> Option<String> {
    let mut in_target_block = false;
    for line in text.lines() {
        let trimmed = line.trim();
        if let Some(name) = trimmed.strip_prefix("Name: ") {
            in_target_block = name.trim() == target_name;
        } else if in_target_block && trimmed.starts_with("Description: ") {
            let desc = trimmed.trim_start_matches("Description: ").trim();
            if desc != "(null)" && !desc.is_empty() {
                return Some(desc.to_string());
            }
        }
    }
    None
}

#[cfg(target_os = "linux")]
fn get_alsa_card_info()
-> (std::collections::HashMap<String, usize>, std::collections::HashMap<usize, String>) {
    use std::collections::HashMap;
    let mut card_ids = HashMap::new();
    let mut card_names = HashMap::new();

    if let Ok(content) = std::fs::read_to_string("/proc/asound/cards") {
        for line in content.lines() {
            let trimmed = line.trim();
            if trimmed.starts_with(|c: char| c.is_ascii_digit()) {
                let num_str = trimmed.split_whitespace().next().unwrap_or("");
                if let Ok(num) = num_str.parse::<usize>()
                    && let Some(start_bracket) = trimmed.find('[')
                    && let Some(end_bracket) = trimmed.find(']')
                {
                    let card_id = trimmed[start_bracket + 1..end_bracket].trim().to_string();
                    card_ids.insert(card_id, num);
                }
            }
        }
    }

    if let Ok(content) = std::fs::read_to_string("/proc/asound/pcm") {
        for line in content.lines() {
            let parts: Vec<&str> = line.split(':').collect();
            if parts.len() >= 3 {
                let id_part = parts[0].trim();
                if let Some(dash) = id_part.find('-')
                    && let Ok(card_num) = id_part[..dash].parse::<usize>()
                {
                    let name = parts[1].trim();
                    if !name.is_empty()
                        && (!card_names.contains_key(&card_num) || name.contains("Analog"))
                    {
                        card_names.insert(card_num, name.to_string());
                    }
                }
            }
        }
    }

    (card_ids, card_names)
}

#[cfg(target_os = "linux")]
fn format_alsa_device_name(
    raw: &str,
    is_input: bool,
    card_ids: &std::collections::HashMap<String, usize>,
    card_names: &std::collections::HashMap<usize, String>,
) -> Option<String> {
    if raw.starts_with("hdmi:") {
        if is_input || !raw.contains("DEV=0") {
            return None;
        }
        return Some("HDMI / DisplayPort аудиовыход".to_string());
    }

    if raw.starts_with("sysdefault:CARD=") || raw.starts_with("front:CARD=") {
        let card_id = raw
            .trim_start_matches("sysdefault:CARD=")
            .trim_start_matches("front:CARD=")
            .split(',')
            .next()
            .unwrap_or("")
            .trim();

        let desc = card_ids
            .get(card_id)
            .and_then(|idx| card_names.get(idx))
            .cloned()
            .unwrap_or_else(|| card_id.to_string());

        return if is_input {
            Some(format!("Встроенный микрофон ({desc})"))
        } else {
            Some(format!("Встроенные динамики ({desc})"))
        };
    }

    None
}

#[cfg(target_os = "linux")]
pub fn silence_alsa_logging() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| unsafe {
        type Handler = Option<unsafe extern "C" fn()>;
        unsafe extern "C" {
            fn snd_lib_error_set_handler(handler: Handler) -> std::os::raw::c_int;
        }
        let _ = snd_lib_error_set_handler(None);
    });
}

/// List all available audio input devices (microphones) with user-friendly names.
pub fn list_input_devices() -> Vec<AudioDeviceInfo> {
    #[cfg(target_os = "linux")]
    silence_alsa_logging();

    let host = cpal::default_host();
    let mut results = Vec::new();

    #[cfg(target_os = "linux")]
    let def_label = if let Some(desc) = get_pactl_default_description(true) {
        format!("По умолчанию ({desc})")
    } else {
        "По умолчанию (системное)".to_string()
    };
    #[cfg(not(target_os = "linux"))]
    let def_label = if let Some(dev) = host.default_input_device().and_then(|d| d.name().ok()) {
        format!("По умолчанию ({dev})")
    } else {
        "По умолчанию (системное)".to_string()
    };

    results.push(AudioDeviceInfo { id: "default".to_string(), name: def_label });

    #[cfg(target_os = "linux")]
    let (card_ids, card_names) = get_alsa_card_info();

    if let Ok(devices) = host.input_devices() {
        for d in devices {
            if let Ok(raw_name) = d.name() {
                if raw_name == "default" || raw_name == "pulse" || raw_name == "pipewire" {
                    continue;
                }
                if raw_name.starts_with("surround")
                    || raw_name.starts_with("iec958")
                    || raw_name.starts_with("spdif")
                    || raw_name.starts_with("dmix")
                    || raw_name.starts_with("dsnoop")
                    || raw_name.starts_with("hw:")
                    || raw_name.starts_with("front:CARD=")
                {
                    continue;
                }

                #[cfg(target_os = "linux")]
                if d.default_input_config().is_err() {
                    continue;
                }

                #[cfg(target_os = "linux")]
                let friendly_name =
                    format_alsa_device_name(&raw_name, true, &card_ids, &card_names)
                        .unwrap_or_else(|| raw_name.clone());
                #[cfg(not(target_os = "linux"))]
                let friendly_name = raw_name.clone();

                if !results.iter().any(|r| r.id == raw_name) {
                    results.push(AudioDeviceInfo { id: raw_name, name: friendly_name });
                }
            }
        }
    }

    results
}

/// List all available audio output devices (speakers / headphones) with user-friendly names.
pub fn list_output_devices() -> Vec<AudioDeviceInfo> {
    #[cfg(target_os = "linux")]
    silence_alsa_logging();

    let host = cpal::default_host();
    let mut results = Vec::new();

    #[cfg(target_os = "linux")]
    let def_label = if let Some(desc) = get_pactl_default_description(false) {
        format!("По умолчанию ({desc})")
    } else {
        "По умолчанию (системное)".to_string()
    };
    #[cfg(not(target_os = "linux"))]
    let def_label = if let Some(dev) = host.default_output_device().and_then(|d| d.name().ok()) {
        format!("По умолчанию ({dev})")
    } else {
        "По умолчанию (системное)".to_string()
    };

    results.push(AudioDeviceInfo { id: "default".to_string(), name: def_label });

    #[cfg(target_os = "linux")]
    let (card_ids, card_names) = get_alsa_card_info();

    if let Ok(devices) = host.output_devices() {
        for d in devices {
            if let Ok(raw_name) = d.name() {
                if raw_name == "default" || raw_name == "pulse" || raw_name == "pipewire" {
                    continue;
                }
                if raw_name.starts_with("surround")
                    || raw_name.starts_with("iec958")
                    || raw_name.starts_with("spdif")
                    || raw_name.starts_with("dmix")
                    || raw_name.starts_with("dsnoop")
                    || raw_name.starts_with("hw:")
                    || raw_name.starts_with("front:CARD=")
                {
                    continue;
                }
                if raw_name.starts_with("hdmi:") && !raw_name.contains("DEV=0") {
                    continue;
                }

                #[cfg(target_os = "linux")]
                if d.default_output_config().is_err() {
                    continue;
                }

                #[cfg(target_os = "linux")]
                let friendly_name =
                    match format_alsa_device_name(&raw_name, false, &card_ids, &card_names) {
                        Some(name) => name,
                        None => continue,
                    };
                #[cfg(not(target_os = "linux"))]
                let friendly_name = raw_name.clone();

                if !results.iter().any(|r| r.id == raw_name) {
                    results.push(AudioDeviceInfo { id: raw_name, name: friendly_name });
                }
            }
        }
    }

    results
}

/// Find an input device by name, or fall back to default input device.
pub fn find_input_device(host: &cpal::Host, name: Option<&str>) -> Option<cpal::Device> {
    if let Some(target) = name
        && target != "default"
        && !target.is_empty()
        && let Ok(devices) = host.input_devices()
    {
        for dev in devices {
            if let Ok(n) = dev.name()
                && (n == target || n.contains(target) || target.contains(&n))
            {
                return Some(dev);
            }
        }
    }
    if let Some(dev) = host.default_input_device() {
        return Some(dev);
    }
    if let Ok(devices) = host.input_devices() {
        for dev in devices {
            if dev.default_input_config().is_ok() {
                return Some(dev);
            }
        }
    }
    None
}

/// Find an output device by name, or fall back to default output device.
pub fn find_output_device(host: &cpal::Host, name: Option<&str>) -> Option<cpal::Device> {
    if let Some(target) = name
        && target != "default"
        && !target.is_empty()
        && let Ok(devices) = host.output_devices()
    {
        for dev in devices {
            if let Ok(n) = dev.name()
                && (n == target || n.contains(target) || target.contains(&n))
            {
                return Some(dev);
            }
        }
    }
    if let Some(dev) = host.default_output_device() {
        return Some(dev);
    }
    if let Ok(devices) = host.output_devices() {
        for dev in devices {
            if dev.default_output_config().is_ok() {
                return Some(dev);
            }
        }
    }
    None
}

/// Synthesize a pleasant melodic chime (C5 523.25 Hz -> E5 659.25 Hz -> G5 783.99 Hz)
/// with smooth attack and decay.
pub fn generate_test_chime(sample_rate: u32) -> Vec<f32> {
    let duration_secs = 1.6;
    let total_samples = (sample_rate as f32 * duration_secs) as usize;
    let mut samples = Vec::with_capacity(total_samples);

    let f1 = 523.25_f32; // C5
    let f2 = 659.25_f32; // E5
    let f3 = 783.99_f32; // G5
    let pi2 = 2.0 * std::f32::consts::PI;

    for i in 0..total_samples {
        let t = i as f32 / sample_rate as f32;

        let tone1 = if t < 0.50 {
            let env = (t / 0.02).min(1.0) * (1.0 - t / 0.50).powf(1.6);
            (pi2 * f1 * t).sin() * env * 0.22
        } else {
            0.0
        };

        let tone2 = if (0.22..0.85).contains(&t) {
            let t_rel = t - 0.22;
            let env = (t_rel / 0.02).min(1.0) * (1.0 - t_rel / 0.63).powf(1.6);
            (pi2 * f2 * t_rel).sin() * env * 0.25
        } else {
            0.0
        };

        let tone3 = if (0.44..1.55).contains(&t) {
            let t_rel = t - 0.44;
            let env = (t_rel / 0.03).min(1.0) * (1.0 - t_rel / 1.11).powf(1.8);
            let s_fund = (pi2 * f3 * t_rel).sin() * 0.26;
            let s_shim = (pi2 * (f3 * 2.0) * t_rel).sin() * 0.04;
            (s_fund + s_shim) * env
        } else {
            0.0
        };

        samples.push((tone1 + tone2 + tone3).clamp(-1.0, 1.0));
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
    (rms * 4.5).clamp(0.0, 1.0)
}

/// Single-pole IIR high-pass filter (80 Hz cutoff).
/// Removes DC offset, laptop fan rumble, and 50/60 Hz electrical mains hum.
#[derive(Clone, Debug)]
pub struct VoiceHighPassFilter {
    alpha: f32,
    prev_in: f32,
    prev_out: f32,
}

impl VoiceHighPassFilter {
    pub fn new(cutoff_hz: f32, sample_rate: f32) -> Self {
        let rc = 1.0 / (2.0 * std::f32::consts::PI * cutoff_hz.max(10.0));
        let dt = 1.0 / sample_rate.max(8000.0);
        let alpha = rc / (rc + dt);
        Self { alpha, prev_in: 0.0, prev_out: 0.0 }
    }

    #[inline]
    pub fn process(&mut self, sample: f32) -> f32 {
        let out = self.alpha * (self.prev_out + sample - self.prev_in);
        self.prev_in = sample;
        self.prev_out = out;
        out
    }
}

/// Stateful linear resampler preserving phase and sample history across buffer boundaries.
#[derive(Clone, Debug)]
pub struct AudioResampler {
    in_rate: u32,
    out_rate: u32,
    phase: f64,
    last_sample: f32,
}

impl AudioResampler {
    pub fn new(in_rate: u32, out_rate: u32) -> Self {
        Self { in_rate, out_rate, phase: 0.0, last_sample: 0.0 }
    }

    pub fn update_rates(&mut self, in_rate: u32, out_rate: u32) {
        if self.in_rate != in_rate || self.out_rate != out_rate {
            self.in_rate = in_rate;
            self.out_rate = out_rate;
            self.phase = 0.0;
        }
    }

    pub fn process(&mut self, input: &[f32], output: &mut Vec<f32>) {
        if self.in_rate == self.out_rate {
            output.extend_from_slice(input);
            if let Some(&last) = input.last() {
                self.last_sample = last;
            }
            return;
        }

        let ratio = self.in_rate as f64 / self.out_rate as f64;
        let mut i = 0;
        while i < input.len() {
            while self.phase < 1.0 {
                let frac = self.phase as f32;
                let sample = self.last_sample * (1.0 - frac) + input[i] * frac;
                output.push(sample);
                self.phase += ratio;
            }
            self.last_sample = input[i];
            self.phase -= 1.0;
            i += 1;
        }
    }
}

/// Pre-buffered jitter queue with graceful underflow recovery and bounded latency.
pub struct LoopbackBuffer {
    queue: VecDeque<f32>,
    prebuffer_target: usize,
    prebuffered: bool,
    max_capacity: usize,
    last_sample: f32,
}

impl LoopbackBuffer {
    pub fn new(sample_rate: u32) -> Self {
        // ~60ms initial buffer prevents any periodic underrun stutter
        let prebuffer_target = (sample_rate as f32 * 0.06) as usize;
        // ~120ms max latency cap keeps the echo crisp and near-instant
        let max_capacity = (sample_rate as f32 * 0.12) as usize;
        Self {
            queue: VecDeque::with_capacity(max_capacity * 2),
            prebuffer_target,
            prebuffered: false,
            max_capacity,
            last_sample: 0.0,
        }
    }

    pub fn update_rate(&mut self, sample_rate: u32) {
        self.prebuffer_target = (sample_rate as f32 * 0.06) as usize;
        self.max_capacity = (sample_rate as f32 * 0.12) as usize;
    }

    pub fn push_samples(&mut self, samples: &[f32]) {
        self.queue.extend(samples.iter().copied());
        if !self.prebuffered && self.queue.len() >= self.prebuffer_target {
            self.prebuffered = true;
        }
        if self.queue.len() > self.max_capacity {
            let drop_count = self.queue.len() - self.max_capacity;
            self.queue.drain(..drop_count);
        }
    }

    pub fn read_frame(&mut self) -> f32 {
        if !self.prebuffered {
            return 0.0;
        }
        if let Some(s) = self.queue.pop_front() {
            self.last_sample = s;
            s
        } else {
            // Underflow: drop back to buffering state to avoid periodic square wave buzz
            self.prebuffered = false;
            self.last_sample *= 0.5;
            self.last_sample
        }
    }
}

/// Play decoded audio samples through the designated output device.
pub fn play_decoded_samples(
    device: &cpal::Device,
    config: &cpal::SupportedStreamConfig,
    samples: &[f32],
    is_interleaved: bool,
    stop: Arc<AtomicBool>,
    on_started: Option<Box<dyn FnOnce() + Send>>,
) -> Result<()> {
    let channels = config.channels() as usize;
    let total_frames = if is_interleaved {
        samples.len() / channels
    } else {
        samples.len()
    };

    let play_pos = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let stop_cb = stop.clone();
    let stream_config: cpal::StreamConfig = config.clone().into();
    let samples = samples.to_vec();

    let build_f32 = |device: &cpal::Device| {
        let pos = play_pos.clone();
        let samples = samples.clone();
        let stop_cb = stop_cb.clone();
        device.build_output_stream(
            &stream_config,
            move |data: &mut [f32], _| {
                if stop_cb.load(Ordering::Relaxed) {
                    data.fill(0.0);
                    return;
                }
                let mut current = pos.load(Ordering::Relaxed);
                for frame in data.chunks_mut(channels) {
                    if is_interleaved {
                        for (ch_idx, ch) in frame.iter_mut().enumerate() {
                            let idx = current * channels + ch_idx;
                            *ch = if idx < samples.len() { samples[idx] } else { 0.0 };
                        }
                        current += 1;
                    } else {
                        let val = if current < total_frames { samples[current] } else { 0.0 };
                        current += 1;
                        for ch in frame.iter_mut() {
                            *ch = val;
                        }
                    }
                }
                pos.store(current, Ordering::Relaxed);
            },
            |err| warn!(%err, "audio output error"),
            None,
        )
    };

    let build_i16 = |device: &cpal::Device| {
        let pos = play_pos.clone();
        let samples = samples.clone();
        let stop_cb = stop_cb.clone();
        device.build_output_stream(
            &stream_config,
            move |data: &mut [i16], _| {
                if stop_cb.load(Ordering::Relaxed) {
                    data.fill(0);
                    return;
                }
                let mut current = pos.load(Ordering::Relaxed);
                for frame in data.chunks_mut(channels) {
                    if is_interleaved {
                        for (ch_idx, ch) in frame.iter_mut().enumerate() {
                            let idx = current * channels + ch_idx;
                            let s = if idx < samples.len() { samples[idx] } else { 0.0 };
                            *ch = (s.clamp(-1.0, 1.0) * 32767.0) as i16;
                        }
                        current += 1;
                    } else {
                        let val = if current < total_frames {
                            (samples[current].clamp(-1.0, 1.0) * 32767.0) as i16
                        } else {
                            0
                        };
                        current += 1;
                        for ch in frame.iter_mut() {
                            *ch = val;
                        }
                    }
                }
                pos.store(current, Ordering::Relaxed);
            },
            |err| warn!(%err, "audio output error"),
            None,
        )
    };

    let build_u16 = |device: &cpal::Device| {
        let pos = play_pos.clone();
        let samples = samples.clone();
        let stop_cb = stop_cb.clone();
        device.build_output_stream(
            &stream_config,
            move |data: &mut [u16], _| {
                if stop_cb.load(Ordering::Relaxed) {
                    data.fill(32768);
                    return;
                }
                let mut current = pos.load(Ordering::Relaxed);
                for frame in data.chunks_mut(channels) {
                    if is_interleaved {
                        for (ch_idx, ch) in frame.iter_mut().enumerate() {
                            let idx = current * channels + ch_idx;
                            let s = if idx < samples.len() { samples[idx] } else { 0.0 };
                            *ch = ((s.clamp(-1.0, 1.0) * 32767.0) as i32 + 32768) as u16;
                        }
                        current += 1;
                    } else {
                        let val = if current < total_frames {
                            ((samples[current].clamp(-1.0, 1.0) * 32767.0) as i32 + 32768) as u16
                        } else {
                            32768
                        };
                        current += 1;
                        for ch in frame.iter_mut() {
                            *ch = val;
                        }
                    }
                }
                pos.store(current, Ordering::Relaxed);
            },
            |err| warn!(%err, "audio output error"),
            None,
        )
    };

    let stream = match config.sample_format() {
        cpal::SampleFormat::F32 => build_f32(device).or_else(|_| build_i16(device)),
        cpal::SampleFormat::I16 => build_i16(device).or_else(|_| build_f32(device)),
        cpal::SampleFormat::U16 => build_u16(device).or_else(|_| build_f32(device)),
        _ => build_f32(device).or_else(|_| build_i16(device)),
    }
    .map_err(|e| NetError::Other(format!("failed to build output stream: {e}")))?;

    stream.play().map_err(|e| NetError::Other(format!("failed to start playback: {e}")))?;

    if let Some(cb) = on_started {
        cb();
    }

    while !stop.load(Ordering::Relaxed) && play_pos.load(Ordering::Relaxed) < total_frames {
        std::thread::sleep(Duration::from_millis(25));
    }
    // Give hardware DAC buffer enough time to drain the remaining audio frames
    let drain_until = std::time::Instant::now() + Duration::from_millis(250);
    while !stop.load(Ordering::Relaxed) && std::time::Instant::now() < drain_until {
        std::thread::sleep(Duration::from_millis(25));
    }
    stop.store(true, Ordering::Relaxed);
    Ok(())
}

/// Play a test sound through the designated output device.
/// Runs synchronously in the calling thread until finished or `stop` is set.
pub fn play_test_sound(
    output_device_name: Option<&str>,
    stop: Arc<AtomicBool>,
    on_started: Option<Box<dyn FnOnce() + Send>>,
) -> Result<()> {
    let host = cpal::default_host();
    let device = find_output_device(&host, output_device_name)
        .ok_or_else(|| NetError::Other("no output device found".into()))?;

    let config = device
        .default_output_config()
        .map_err(|e| NetError::Other(format!("failed to get default output config: {e}")))?;

    let sample_rate = config.sample_rate().0;
    let mono_samples = generate_test_chime(sample_rate);
    play_decoded_samples(&device, &config, &mono_samples, false, stop, on_started)
}

/// Play an audio file (MP3, OGG, WAV, FLAC, AAC, etc.) through the designated output device using FFmpeg.
pub fn play_audio_file<P: AsRef<std::path::Path>>(
    path: P,
    output_device_name: Option<&str>,
    stop: Arc<AtomicBool>,
    on_started: Option<Box<dyn FnOnce() + Send>>,
) -> Result<()> {
    let host = cpal::default_host();
    let device = find_output_device(&host, output_device_name)
        .ok_or_else(|| NetError::Other("no output device found".into()))?;

    let config = device
        .default_output_config()
        .map_err(|e| NetError::Other(format!("failed to get default output config: {e}")))?;

    let sample_rate = config.sample_rate().0;
    let channels = config.channels() as u16;

    let samples = crate::media::audio::decode_audio_file(path, sample_rate, channels)?;
    play_decoded_samples(&device, &config, &samples, true, stop, on_started)
}

/// Play in-memory audio bytes (MP3, OGG, WAV, etc.) using FFmpeg decoding.
pub fn play_audio_bytes(
    bytes: &[u8],
    output_device_name: Option<&str>,
    stop: Arc<AtomicBool>,
    on_started: Option<Box<dyn FnOnce() + Send>>,
) -> Result<()> {
    let host = cpal::default_host();
    let device = find_output_device(&host, output_device_name)
        .ok_or_else(|| NetError::Other("no output device found".into()))?;

    let config = device
        .default_output_config()
        .map_err(|e| NetError::Other(format!("failed to get default output config: {e}")))?;

    let sample_rate = config.sample_rate().0;
    let channels = config.channels() as u16;

    let samples = crate::media::audio::decode_audio_bytes(bytes, sample_rate, channels)?;
    play_decoded_samples(&device, &config, &samples, true, stop, on_started)
}

fn create_loopback_stream(
    host: &cpal::Host,
    output_device_name: Option<&str>,
    loopback_buf: Arc<Mutex<LoopbackBuffer>>,
    loopback: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
    out_rate_atomic: &std::sync::atomic::AtomicU32,
) -> Option<cpal::Stream> {
    let out_device = find_output_device(host, output_device_name)?;
    let out_config = match out_device.default_output_config() {
        Ok(cfg) => cfg,
        Err(e) => {
            warn!(%e, "could not get output config for loopback");
            return None;
        }
    };
    let out_rate = out_config.sample_rate().0;
    out_rate_atomic.store(out_rate, Ordering::Relaxed);
    loopback_buf.lock().update_rate(out_rate);

    let out_channels = out_config.channels() as usize;
    let out_stream_cfg: cpal::StreamConfig = out_config.clone().into();

    let build_lb_f32 = |dev: &cpal::Device| {
        let buf_clone = loopback_buf.clone();
        let stop_out = stop.clone();
        let loopback_out = loopback.clone();
        dev.build_output_stream(
            &out_stream_cfg,
            move |data: &mut [f32], _| {
                if stop_out.load(Ordering::Relaxed) || !loopback_out.load(Ordering::Relaxed) {
                    data.fill(0.0);
                    return;
                }
                let mut buf = buf_clone.lock();
                for frame in data.chunks_mut(out_channels) {
                    let raw = buf.read_frame();
                    // Comfort gain and soft limiting to eliminate distortion/screeching
                    let s = (raw * 0.85).tanh();
                    for ch in frame.iter_mut() {
                        *ch = s;
                    }
                }
            },
            |err| debug!(%err, "loopback output error"),
            None,
        )
    };

    let build_lb_i16 = |dev: &cpal::Device| {
        let buf_clone = loopback_buf.clone();
        let stop_out = stop.clone();
        let loopback_out = loopback.clone();
        dev.build_output_stream(
            &out_stream_cfg,
            move |data: &mut [i16], _| {
                if stop_out.load(Ordering::Relaxed) || !loopback_out.load(Ordering::Relaxed) {
                    data.fill(0);
                    return;
                }
                let mut buf = buf_clone.lock();
                for frame in data.chunks_mut(out_channels) {
                    let raw = buf.read_frame();
                    let s = (raw * 0.85).tanh();
                    let i16_val = (s * 32767.0).clamp(-32768.0, 32767.0) as i16;
                    for ch in frame.iter_mut() {
                        *ch = i16_val;
                    }
                }
            },
            |err| debug!(%err, "loopback output error"),
            None,
        )
    };

    let res = match out_config.sample_format() {
        cpal::SampleFormat::F32 => build_lb_f32(&out_device).or_else(|_| build_lb_i16(&out_device)),
        cpal::SampleFormat::I16 => build_lb_i16(&out_device).or_else(|_| build_lb_f32(&out_device)),
        _ => build_lb_f32(&out_device).or_else(|_| build_lb_i16(&out_device)),
    };

    match res {
        Ok(stream) => {
            if stream.play().is_ok() {
                Some(stream)
            } else {
                warn!("failed to play loopback output stream");
                None
            }
        }
        Err(e) => {
            warn!(%e, "could not start loopback output stream");
            None
        }
    }
}

/// Formats an audio stream error with user-friendly diagnostic information.
pub fn format_audio_stream_error(err: &str) -> String {
    if err.contains("0x80070005") || err.contains("80070005") || err.contains("Access is denied") {
        "Доступ к микрофону заблокирован Windows (0x80070005: Отказано в доступе). Откройте «Параметры -> Конфиденциальность и безопасность -> Микрофон» и включите доступ для приложений.".to_string()
    } else if err.contains("0x8889000A") || err.contains("8889000A") || err.contains("DeviceInUse") {
        "Микрофон занят другим приложением в монопольном режиме (0x8889000A). Закройте другие программы, использующие микрофон (DAW, Discord, Skype) или отключите монопольный режим в свойствах звука Windows.".to_string()
    } else if err.contains("DeviceNotAvailable") || err.contains("AUDCLNT_E_DEVICE_INVALIDATED") {
        "Устройство микрофона недоступно или отключено. Проверьте подключение микрофона или выберите другое устройство в настройках.".to_string()
    } else if err.contains("0x80070057") || err.contains("80070057") {
        "Не удалось настроить аудиопоток микрофона (0x80070057: Неверный параметр). Формат не поддерживается аудиодрайвером или доступ ограничен в настройках конфиденциальности Windows (рекомендуется 48000 Гц или 16000 Гц, 1-2 канала).".to_string()
    } else if err.contains("The requested stream configuration is not supported")
        || err.contains("StreamConfigNotSupported")
    {
        "Формат микрофона не поддерживается устройством в текущем режиме. Проверьте частоту дискретизации и каналы в «Свойствах устройства -> Дополнительно» Windows (например, выберите 16000 Гц или 48000 Гц, 1-2 канала).".to_string()
    } else if err.is_empty() {
        "Не удалось инициализировать микрофон. Проверьте настройки аудиоустройств в Windows.".to_string()
    } else {
        format!("Не удалось настроить аудиопоток микрофона: {err}")
    }
}

pub(crate) fn build_input_stream_with_buffer_fallbacks<T, D, E>(
    device: &cpal::Device,
    stream_cfg: &cpal::StreamConfig,
    data_callback_factory: D,
    error_callback: E,
) -> std::result::Result<cpal::Stream, cpal::BuildStreamError>
where
    T: cpal::SizedSample + cpal::FromSample<T> + 'static,
    D: Fn() -> Box<dyn FnMut(&[T], &cpal::InputCallbackInfo) + Send + 'static>,
    E: Fn(cpal::StreamError) + Send + Sync + Clone + 'static,
{
    let err_cb = error_callback.clone();
    let res = device.build_input_stream(stream_cfg, data_callback_factory(), move |e| err_cb(e), None);
    if let Err(ref e) = res {
        let e_str = e.to_string();
        if e_str.contains("0x80070057") || e_str.contains("80070057") || e_str.contains("StreamConfigNotSupported") {
            let rate = stream_cfg.sample_rate.0.max(8000);
            let fallbacks = [
                rate / 100, // 10ms (standard WASAPI shared audio quantum)
                rate / 50,  // 20ms
                rate / 25,  // 40ms
                480,
                512,
                1024,
            ];
            for frames in fallbacks {
                let mut alt_cfg = stream_cfg.clone();
                alt_cfg.buffer_size = cpal::BufferSize::Fixed(frames);
                let err_cb = error_callback.clone();
                if let Ok(stream) = device.build_input_stream(&alt_cfg, data_callback_factory(), move |e| err_cb(e), None) {
                    return Ok(stream);
                }
            }
        }
    }
    res
}

#[allow(clippy::too_many_arguments)]
fn try_build_test_stream(
    device: &cpal::Device,
    stream_cfg: &cpal::StreamConfig,
    sample_format: cpal::SampleFormat,
    on_level: Arc<dyn Fn(f32) + Send + Sync + 'static>,
    loopback: Arc<AtomicBool>,
    loopback_buf: Arc<Mutex<LoopbackBuffer>>,
    stop: Arc<AtomicBool>,
    out_rate_atomic: Arc<std::sync::atomic::AtomicU32>,
    filters: Option<Arc<RwLock<FfmpegFilterPipeline>>>,
) -> std::result::Result<cpal::Stream, cpal::BuildStreamError> {
    let in_channels = stream_cfg.channels as usize;
    let in_rate = stream_cfg.sample_rate.0;

    let initial_pipeline = filters
        .as_ref()
        .map(|f| f.read().clone())
        .unwrap_or_default();
    let mut filter_proc = AudioFilterProcessor::with_channels(initial_pipeline, in_rate as f32, 1);
    let mut last_pipeline_check = std::time::Instant::now();

    let mut resampler = AudioResampler::new(in_rate, in_rate);
    let mut resample_scratch = Vec::with_capacity(1024);

    let process_samples = Arc::new(parking_lot::Mutex::new(move |mono: Vec<f32>| {
        if let Some(ref flt_lock) = filters
            && last_pipeline_check.elapsed() >= Duration::from_millis(50)
        {
            last_pipeline_check = std::time::Instant::now();
            if let Some(guard) = flt_lock.try_read()
                && *guard != *filter_proc.pipeline()
            {
                filter_proc.update_pipeline(guard.clone());
            }
        }

        let processed = filter_proc.process_f32(&mono);

        let level = calculate_rms_level(&processed);
        on_level(level);

        if loopback.load(Ordering::Relaxed) {
            let target_rate = out_rate_atomic.load(Ordering::Relaxed);
            resampler.update_rates(in_rate, target_rate);
            resample_scratch.clear();
            resampler.process(&processed, &mut resample_scratch);
            let mut buf = loopback_buf.lock();
            buf.push_samples(&resample_scratch);
        }
    }));

    match sample_format {
        cpal::SampleFormat::F32 => {
            let stop_in = stop.clone();
            let proc_clone = process_samples.clone();
            let cb_factory = move || {
                let stop_in = stop_in.clone();
                let proc = proc_clone.clone();
                Box::new(move |data: &[f32], _: &cpal::InputCallbackInfo| {
                    if stop_in.load(Ordering::Relaxed) {
                        return;
                    }
                    let mut mono = Vec::with_capacity(data.len() / in_channels.max(1));
                    for chunk in data.chunks(in_channels.max(1)) {
                        let s = if chunk.len() >= 2 {
                            (chunk[0] + chunk[1]) * 0.5
                        } else if !chunk.is_empty() {
                            chunk[0]
                        } else {
                            0.0
                        };
                        mono.push(s);
                    }
                    proc.lock()(mono);
                }) as Box<dyn FnMut(&[f32], &cpal::InputCallbackInfo) + Send>
            };
            build_input_stream_with_buffer_fallbacks(
                device,
                stream_cfg,
                cb_factory,
                |err| warn!(%err, "mic test input error"),
            )
        }
        cpal::SampleFormat::I16 => {
            let stop_in = stop.clone();
            let proc_clone = process_samples.clone();
            let cb_factory = move || {
                let stop_in = stop_in.clone();
                let proc = proc_clone.clone();
                Box::new(move |data: &[i16], _: &cpal::InputCallbackInfo| {
                    if stop_in.load(Ordering::Relaxed) {
                        return;
                    }
                    let mut mono = Vec::with_capacity(data.len() / in_channels.max(1));
                    for chunk in data.chunks(in_channels.max(1)) {
                        let s = if chunk.len() >= 2 {
                            ((chunk[0] as f32 + chunk[1] as f32) * 0.5) / 32768.0
                        } else if !chunk.is_empty() {
                            chunk[0] as f32 / 32768.0
                        } else {
                            0.0
                        };
                        mono.push(s);
                    }
                    proc.lock()(mono);
                }) as Box<dyn FnMut(&[i16], &cpal::InputCallbackInfo) + Send>
            };
            build_input_stream_with_buffer_fallbacks(
                device,
                stream_cfg,
                cb_factory,
                |err| warn!(%err, "mic test input error"),
            )
        }
        cpal::SampleFormat::I32 => {
            let stop_in = stop.clone();
            let proc_clone = process_samples.clone();
            let cb_factory = move || {
                let stop_in = stop_in.clone();
                let proc = proc_clone.clone();
                Box::new(move |data: &[i32], _: &cpal::InputCallbackInfo| {
                    if stop_in.load(Ordering::Relaxed) {
                        return;
                    }
                    let mut mono = Vec::with_capacity(data.len() / in_channels.max(1));
                    for chunk in data.chunks(in_channels.max(1)) {
                        let s = if chunk.len() >= 2 {
                            ((chunk[0] as f64 + chunk[1] as f64) * 0.5) / 2_147_483_648.0
                        } else if !chunk.is_empty() {
                            chunk[0] as f64 / 2_147_483_648.0
                        } else {
                            0.0
                        } as f32;
                        mono.push(s);
                    }
                    proc.lock()(mono);
                }) as Box<dyn FnMut(&[i32], &cpal::InputCallbackInfo) + Send>
            };
            build_input_stream_with_buffer_fallbacks(
                device,
                stream_cfg,
                cb_factory,
                |err| warn!(%err, "mic test input error"),
            )
        }
        cpal::SampleFormat::U16 => {
            let stop_in = stop.clone();
            let proc_clone = process_samples.clone();
            let cb_factory = move || {
                let stop_in = stop_in.clone();
                let proc = proc_clone.clone();
                Box::new(move |data: &[u16], _: &cpal::InputCallbackInfo| {
                    if stop_in.load(Ordering::Relaxed) {
                        return;
                    }
                    let mut mono = Vec::with_capacity(data.len() / in_channels.max(1));
                    for chunk in data.chunks(in_channels.max(1)) {
                        let s = if chunk.len() >= 2 {
                            (((chunk[0] as f32 - 32768.0) + (chunk[1] as f32 - 32768.0)) * 0.5)
                                / 32768.0
                        } else if !chunk.is_empty() {
                            (chunk[0] as f32 - 32768.0) / 32768.0
                        } else {
                            0.0
                        };
                        mono.push(s);
                    }
                    proc.lock()(mono);
                }) as Box<dyn FnMut(&[u16], &cpal::InputCallbackInfo) + Send>
            };
            build_input_stream_with_buffer_fallbacks(
                device,
                stream_cfg,
                cb_factory,
                |err| warn!(%err, "mic test input error"),
            )
        }
        cpal::SampleFormat::U8 => {
            let stop_in = stop.clone();
            let proc_clone = process_samples.clone();
            let cb_factory = move || {
                let stop_in = stop_in.clone();
                let proc = proc_clone.clone();
                Box::new(move |data: &[u8], _: &cpal::InputCallbackInfo| {
                    if stop_in.load(Ordering::Relaxed) {
                        return;
                    }
                    let mut mono = Vec::with_capacity(data.len() / in_channels.max(1));
                    for chunk in data.chunks(in_channels.max(1)) {
                        let s = if chunk.len() >= 2 {
                            (((chunk[0] as f32 - 128.0) + (chunk[1] as f32 - 128.0)) * 0.5)
                                / 128.0
                        } else if !chunk.is_empty() {
                            (chunk[0] as f32 - 128.0) / 128.0
                        } else {
                            0.0
                        };
                        mono.push(s);
                    }
                    proc.lock()(mono);
                }) as Box<dyn FnMut(&[u8], &cpal::InputCallbackInfo) + Send>
            };
            build_input_stream_with_buffer_fallbacks(
                device,
                stream_cfg,
                cb_factory,
                |err| warn!(%err, "mic test input error"),
            )
        }
        cpal::SampleFormat::I8 => {
            let stop_in = stop.clone();
            let proc_clone = process_samples.clone();
            let cb_factory = move || {
                let stop_in = stop_in.clone();
                let proc = proc_clone.clone();
                Box::new(move |data: &[i8], _: &cpal::InputCallbackInfo| {
                    if stop_in.load(Ordering::Relaxed) {
                        return;
                    }
                    let mut mono = Vec::with_capacity(data.len() / in_channels.max(1));
                    for chunk in data.chunks(in_channels.max(1)) {
                        let s = if chunk.len() >= 2 {
                            ((chunk[0] as f32 + chunk[1] as f32) * 0.5) / 128.0
                        } else if !chunk.is_empty() {
                            chunk[0] as f32 / 128.0
                        } else {
                            0.0
                        };
                        mono.push(s);
                    }
                    proc.lock()(mono);
                }) as Box<dyn FnMut(&[i8], &cpal::InputCallbackInfo) + Send>
            };
            build_input_stream_with_buffer_fallbacks(
                device,
                stream_cfg,
                cb_factory,
                |err| warn!(%err, "mic test input error"),
            )
        }
        cpal::SampleFormat::F64 => {
            let stop_in = stop.clone();
            let proc_clone = process_samples.clone();
            let cb_factory = move || {
                let stop_in = stop_in.clone();
                let proc = proc_clone.clone();
                Box::new(move |data: &[f64], _: &cpal::InputCallbackInfo| {
                    if stop_in.load(Ordering::Relaxed) {
                        return;
                    }
                    let mut mono = Vec::with_capacity(data.len() / in_channels.max(1));
                    for chunk in data.chunks(in_channels.max(1)) {
                        let s = if chunk.len() >= 2 {
                            ((chunk[0] + chunk[1]) * 0.5) as f32
                        } else if !chunk.is_empty() {
                            chunk[0] as f32
                        } else {
                            0.0
                        };
                        mono.push(s);
                    }
                    proc.lock()(mono);
                }) as Box<dyn FnMut(&[f64], &cpal::InputCallbackInfo) + Send>
            };
            build_input_stream_with_buffer_fallbacks(
                device,
                stream_cfg,
                cb_factory,
                |err| warn!(%err, "mic test input error"),
            )
        }
        cpal::SampleFormat::I64 => {
            let stop_in = stop.clone();
            let proc_clone = process_samples.clone();
            let cb_factory = move || {
                let stop_in = stop_in.clone();
                let proc = proc_clone.clone();
                Box::new(move |data: &[i64], _: &cpal::InputCallbackInfo| {
                    if stop_in.load(Ordering::Relaxed) {
                        return;
                    }
                    let mut mono = Vec::with_capacity(data.len() / in_channels.max(1));
                    for chunk in data.chunks(in_channels.max(1)) {
                        let s = if chunk.len() >= 2 {
                            ((chunk[0] as f64 + chunk[1] as f64) * 0.5) / 9_223_372_036_854_775_808.0
                        } else if !chunk.is_empty() {
                            chunk[0] as f64 / 9_223_372_036_854_775_808.0
                        } else {
                            0.0
                        } as f32;
                        mono.push(s);
                    }
                    proc.lock()(mono);
                }) as Box<dyn FnMut(&[i64], &cpal::InputCallbackInfo) + Send>
            };
            build_input_stream_with_buffer_fallbacks(
                device,
                stream_cfg,
                cb_factory,
                |err| warn!(%err, "mic test input error"),
            )
        }
        cpal::SampleFormat::U32 => {
            let stop_in = stop.clone();
            let proc_clone = process_samples.clone();
            let cb_factory = move || {
                let stop_in = stop_in.clone();
                let proc = proc_clone.clone();
                Box::new(move |data: &[u32], _: &cpal::InputCallbackInfo| {
                    if stop_in.load(Ordering::Relaxed) {
                        return;
                    }
                    let mut mono = Vec::with_capacity(data.len() / in_channels.max(1));
                    for chunk in data.chunks(in_channels.max(1)) {
                        let s = if chunk.len() >= 2 {
                            (((chunk[0] as f64 - 2_147_483_648.0) + (chunk[1] as f64 - 2_147_483_648.0)) * 0.5)
                                / 2_147_483_648.0
                        } else if !chunk.is_empty() {
                            (chunk[0] as f64 - 2_147_483_648.0) / 2_147_483_648.0
                        } else {
                            0.0
                        } as f32;
                        mono.push(s);
                    }
                    proc.lock()(mono);
                }) as Box<dyn FnMut(&[u32], &cpal::InputCallbackInfo) + Send>
            };
            build_input_stream_with_buffer_fallbacks(
                device,
                stream_cfg,
                cb_factory,
                |err| warn!(%err, "mic test input error"),
            )
        }
        cpal::SampleFormat::U64 => {
            let stop_in = stop.clone();
            let proc_clone = process_samples.clone();
            let cb_factory = move || {
                let stop_in = stop_in.clone();
                let proc = proc_clone.clone();
                Box::new(move |data: &[u64], _: &cpal::InputCallbackInfo| {
                    if stop_in.load(Ordering::Relaxed) {
                        return;
                    }
                    let mut mono = Vec::with_capacity(data.len() / in_channels.max(1));
                    for chunk in data.chunks(in_channels.max(1)) {
                        let s = if chunk.len() >= 2 {
                            (((chunk[0] as f64 - 9_223_372_036_854_775_808.0) + (chunk[1] as f64 - 9_223_372_036_854_775_808.0)) * 0.5)
                                / 9_223_372_036_854_775_808.0
                        } else if !chunk.is_empty() {
                            (chunk[0] as f64 - 9_223_372_036_854_775_808.0) / 9_223_372_036_854_775_808.0
                        } else {
                            0.0
                        } as f32;
                        mono.push(s);
                    }
                    proc.lock()(mono);
                }) as Box<dyn FnMut(&[u64], &cpal::InputCallbackInfo) + Send>
            };
            build_input_stream_with_buffer_fallbacks(
                device,
                stream_cfg,
                cb_factory,
                |err| warn!(%err, "mic test input error"),
            )
        }
        _ => Err(cpal::BuildStreamError::StreamConfigNotSupported),
    }
}

fn setup_test_input_stream(
    device: &cpal::Device,
    on_level: Arc<dyn Fn(f32) + Send + Sync + 'static>,
    loopback: Arc<AtomicBool>,
    loopback_buf: Arc<Mutex<LoopbackBuffer>>,
    stop: Arc<AtomicBool>,
    out_rate_atomic: Arc<std::sync::atomic::AtomicU32>,
    filters: Option<Arc<RwLock<FfmpegFilterPipeline>>>,
) -> std::result::Result<(cpal::Stream, u32), String> {
    let mut candidate_cfgs: Vec<cpal::SupportedStreamConfig> = Vec::new();
    if let Ok(cfg) = device.default_input_config() {
        candidate_cfgs.push(cfg);
    }
    if let Ok(configs) = device.supported_input_configs() {
        for range in configs {
            for rate in [
                48000, 44100, 96000, 192000, 32000, 24000, 16000, 88200, 176400, 8000, 11025,
                12000, 22050, 384000,
            ] {
                if range.min_sample_rate().0 <= rate && range.max_sample_rate().0 >= rate {
                    let cand = range.with_sample_rate(cpal::SampleRate(rate));
                    if !candidate_cfgs.iter().any(|c| {
                        c.sample_rate() == cand.sample_rate()
                            && c.channels() == cand.channels()
                            && c.sample_format() == cand.sample_format()
                    }) {
                        candidate_cfgs.push(cand);
                    }
                }
            }
            let max_cand = range.with_max_sample_rate();
            if !candidate_cfgs.iter().any(|c| {
                c.sample_rate() == max_cand.sample_rate()
                    && c.channels() == max_cand.channels()
                    && c.sample_format() == max_cand.sample_format()
            }) {
                candidate_cfgs.push(max_cand);
            }
            let min_cand = range.with_sample_rate(range.min_sample_rate());
            if !candidate_cfgs.iter().any(|c| {
                c.sample_rate() == min_cand.sample_rate()
                    && c.channels() == min_cand.channels()
                    && c.sample_format() == min_cand.sample_format()
            }) {
                candidate_cfgs.push(min_cand);
            }
        }
    }

    let mut high_priority_error: Option<String> = None;
    let mut last_error = String::new();

    let record_error = |err_str: String, prio: &mut Option<String>, last: &mut String| {
        if (err_str.contains("0x80070005") || err_str.contains("80070005") || err_str.contains("Access is denied"))
            && prio.is_none()
        {
            *prio = Some(err_str.clone());
        } else if (err_str.contains("0x8889000A") || err_str.contains("8889000A") || err_str.contains("DeviceInUse"))
            && prio.is_none()
        {
            *prio = Some(err_str.clone());
        } else if (err_str.contains("DeviceNotAvailable") || err_str.contains("AUDCLNT_E_DEVICE_INVALIDATED"))
            && prio.is_none()
        {
            *prio = Some(err_str.clone());
        } else if (err_str.contains("0x80070057") || err_str.contains("80070057"))
            && prio.is_none()
        {
            *prio = Some(err_str.clone());
        }
        *last = err_str;
    };

    // 1st pass: strictly try native sample format of each candidate config.
    // In WASAPI shared mode, format substitution often fails with E_INVALIDARG (0x80070057)
    // or StreamConfigNotSupported, so the native format reported by the device has highest priority.
    for cfg in &candidate_cfgs {
        let stream_cfg: cpal::StreamConfig = cfg.clone().into();
        let native_fmt = cfg.sample_format();
        match try_build_test_stream(
            device,
            &stream_cfg,
            native_fmt,
            on_level.clone(),
            loopback.clone(),
            loopback_buf.clone(),
            stop.clone(),
            out_rate_atomic.clone(),
            filters.clone(),
        ) {
            Ok(stream) => {
                if let Err(err) = stream.play() {
                    record_error(err.to_string(), &mut high_priority_error, &mut last_error);
                    warn!(%err, "stream.play() failed on native candidate");
                } else {
                    return Ok((stream, stream_cfg.sample_rate.0));
                }
            }
            Err(err) => {
                record_error(err.to_string(), &mut high_priority_error, &mut last_error);
                debug!(%err, ?native_fmt, rate = stream_cfg.sample_rate.0, "native format attempt failed");
            }
        }
    }

    // 2nd pass: try alternative formats for each candidate config
    for cfg in &candidate_cfgs {
        let stream_cfg: cpal::StreamConfig = cfg.clone().into();
        let native_fmt = cfg.sample_format();
        let all_formats = [
            cpal::SampleFormat::F32,
            cpal::SampleFormat::I16,
            cpal::SampleFormat::I32,
            cpal::SampleFormat::U16,
            cpal::SampleFormat::U8,
            cpal::SampleFormat::I8,
            cpal::SampleFormat::F64,
            cpal::SampleFormat::I64,
            cpal::SampleFormat::U32,
            cpal::SampleFormat::U64,
        ];

        for fmt in all_formats {
            if fmt == native_fmt {
                continue;
            }
            match try_build_test_stream(
                device,
                &stream_cfg,
                fmt,
                on_level.clone(),
                loopback.clone(),
                loopback_buf.clone(),
                stop.clone(),
                out_rate_atomic.clone(),
                filters.clone(),
            ) {
                Ok(stream) => {
                    if let Err(err) = stream.play() {
                        record_error(err.to_string(), &mut high_priority_error, &mut last_error);
                    } else {
                        return Ok((stream, stream_cfg.sample_rate.0));
                    }
                }
                Err(err) => {
                    record_error(err.to_string(), &mut high_priority_error, &mut last_error);
                }
            }
        }
    }

    // 3rd pass: Comprehensive Fallback stream configs.
    // Handles headsets with strict WASAPI Shared-Mode requirements (e.g. Yealink UH34: 16kHz/32kHz stereo),
    // high-res studio mics (192kHz/96kHz), as well as standard 48k/44.1k/24k/8k mics in stereo, mono, quad.
    let channels_to_try = [1, 2, 4, 3, 6, 8];
    let rates_to_try = [
        48000, 44100, 16000, 32000, 24000, 96000, 192000, 88200, 176400, 8000, 11025, 22050,
    ];
    let formats_to_try = [
        cpal::SampleFormat::F32,
        cpal::SampleFormat::I16,
        cpal::SampleFormat::I32,
        cpal::SampleFormat::U16,
        cpal::SampleFormat::U8,
        cpal::SampleFormat::I8,
    ];

    for &rate in &rates_to_try {
        for &ch in &channels_to_try {
            let stream_cfg = cpal::StreamConfig {
                channels: ch,
                sample_rate: cpal::SampleRate(rate),
                buffer_size: cpal::BufferSize::Default,
            };
            for fmt in formats_to_try {
                match try_build_test_stream(
                    device,
                    &stream_cfg,
                    fmt,
                    on_level.clone(),
                    loopback.clone(),
                    loopback_buf.clone(),
                    stop.clone(),
                    out_rate_atomic.clone(),
                    filters.clone(),
                ) {
                    Ok(stream) => {
                        if let Err(err) = stream.play() {
                            record_error(err.to_string(), &mut high_priority_error, &mut last_error);
                        } else {
                            return Ok((stream, stream_cfg.sample_rate.0));
                        }
                    }
                    Err(err) => {
                        record_error(err.to_string(), &mut high_priority_error, &mut last_error);
                    }
                }
            }
        }
    }

    Err(high_priority_error.unwrap_or(last_error))
}

/// Diagnostic result of an explicit microphone capture verification.
#[derive(Debug, Clone)]
pub struct MicCaptureDiagnostics {
    pub device_name: String,
    pub sample_rate: u32,
    pub channels: u16,
    pub sample_format: String,
    pub frames_captured: usize,
    pub peak_amplitude: f32,
    pub rms_level: f32,
}

/// Run an explicit, verified capture check of the microphone.
/// Opens the designated input device, captures audio for `duration`,
/// and verifies that live audio samples are actively streaming from the hardware.
pub fn check_mic_capture(
    input_device_name: Option<&str>,
    duration: Duration,
) -> Result<MicCaptureDiagnostics> {
    let host = cpal::default_host();
    let mut candidate_devices: Vec<cpal::Device> = Vec::new();
    if let Some(target) = input_device_name
        && let Some(dev) = find_input_device(&host, Some(target))
    {
        candidate_devices.push(dev);
    }
    if let Some(def_dev) = host.default_input_device()
        && !candidate_devices.iter().any(|d| d.name().ok() == def_dev.name().ok())
    {
        candidate_devices.push(def_dev);
    }
    if let Ok(devs) = host.input_devices() {
        for dev in devs {
            if !candidate_devices.iter().any(|d| d.name().ok() == dev.name().ok()) {
                candidate_devices.push(dev);
            }
        }
    }

    if candidate_devices.is_empty() {
        return Err(NetError::Other(
            "Микрофон не найден. Проверьте подключение и доступ в настройках конфиденциальности системы."
                .into(),
        ));
    }

    let frames_count = Arc::new(AtomicUsize::new(0));
    let peak_amp = Arc::new(Mutex::new(0.0f32));
    let rms_accum = Arc::new(Mutex::new(Vec::new()));

    let frames_cb = frames_count.clone();
    let peak_cb = peak_amp.clone();
    let rms_cb = rms_accum.clone();

    let stop = Arc::new(AtomicBool::new(false));
    let loopback = Arc::new(AtomicBool::new(false));
    let loopback_buf = Arc::new(Mutex::new(LoopbackBuffer::new(48000)));
    let out_rate_atomic = Arc::new(std::sync::atomic::AtomicU32::new(48000));

    let on_level = Arc::new(move |lvl: f32| {
        frames_cb.fetch_add(1, Ordering::Relaxed);
        let mut p = peak_cb.lock();
        if lvl > *p {
            *p = lvl;
        }
        let mut r = rms_cb.lock();
        if r.len() < 500 {
            r.push(lvl);
        }
    });

    let mut chosen_stream_and_rate: Option<(cpal::Stream, u32, String)> = None;
    let mut primary_device_error: Option<String> = None;
    let mut last_err = String::new();

    for (idx, dev) in candidate_devices.iter().enumerate() {
        let dev_name = dev.name().unwrap_or_else(|_| "Unknown".into());
        match setup_test_input_stream(
            dev,
            on_level.clone(),
            loopback.clone(),
            loopback_buf.clone(),
            stop.clone(),
            out_rate_atomic.clone(),
            None,
        ) {
            Ok((stream, rate)) => {
                chosen_stream_and_rate = Some((stream, rate, dev_name));
                break;
            }
            Err(e) => {
                if idx == 0 {
                    primary_device_error = Some(e.clone());
                }
                last_err = e;
            }
        }
    }

    let (_stream, actual_rate, dev_name) = chosen_stream_and_rate.ok_or_else(|| {
        let err_to_format = primary_device_error.as_deref().unwrap_or(&last_err);
        NetError::Other(format_audio_stream_error(err_to_format))
    })?;

    // Wait for the requested duration to verify capture
    let start = std::time::Instant::now();
    while start.elapsed() < duration {
        std::thread::sleep(Duration::from_millis(25));
    }
    stop.store(true, Ordering::Relaxed);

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

    Ok(MicCaptureDiagnostics {
        device_name: dev_name,
        sample_rate: actual_rate,
        channels: 1, // Normalized to mono for level detection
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
    let host = cpal::default_host();

    // Collect candidate devices:
    // 1. Explicitly requested device
    // 2. System default input device
    // 3. Any available input device in host
    let mut candidate_devices: Vec<cpal::Device> = Vec::new();
    if let Some(target) = input_device_name
        && let Some(dev) = find_input_device(&host, Some(target))
    {
        candidate_devices.push(dev);
    }
    if let Some(def_dev) = host.default_input_device()
        && !candidate_devices.iter().any(|d| d.name().ok() == def_dev.name().ok())
    {
        candidate_devices.push(def_dev);
    }
    if let Ok(devs) = host.input_devices() {
        for dev in devs {
            if !candidate_devices.iter().any(|d| d.name().ok() == dev.name().ok()) {
                candidate_devices.push(dev);
            }
        }
    }

    if candidate_devices.is_empty() {
        return Err(NetError::Other(
            "Микрофон не найден. Проверьте подключение и доступ в настройках конфиденциальности системы."
                .into(),
        ));
    }

    let out_rate_atomic = Arc::new(std::sync::atomic::AtomicU32::new(48000));
    let loopback_buf = Arc::new(Mutex::new(LoopbackBuffer::new(48000)));
    let on_level = Arc::new(on_level);

    let mut chosen_stream_and_rate: Option<(cpal::Stream, u32)> = None;
    let mut primary_device_error: Option<String> = None;
    let mut last_err = String::new();

    for (idx, dev) in candidate_devices.iter().enumerate() {
        match setup_test_input_stream(
            dev,
            on_level.clone(),
            loopback.clone(),
            loopback_buf.clone(),
            stop.clone(),
            out_rate_atomic.clone(),
            filters.clone(),
        ) {
            Ok((stream, rate)) => {
                chosen_stream_and_rate = Some((stream, rate));
                break;
            }
            Err(e) => {
                if idx == 0 {
                    primary_device_error = Some(e.clone());
                }
                last_err = e;
            }
        }
    }

    let (_in_stream, actual_in_rate) = chosen_stream_and_rate.ok_or_else(|| {
        let err_to_format = primary_device_error.as_deref().unwrap_or(&last_err);
        NetError::Other(format_audio_stream_error(err_to_format))
    })?;

    loopback_buf.lock().update_rate(actual_in_rate);
    out_rate_atomic.store(actual_in_rate, Ordering::Relaxed);

    // Only initialize output stream if loopback is actively enabled at startup
    let mut active_out_stream = if loopback.load(Ordering::Relaxed) {
        create_loopback_stream(
            &host,
            output_device_name,
            loopback_buf.clone(),
            loopback.clone(),
            stop.clone(),
            &out_rate_atomic,
        )
    } else {
        None
    };

    while !stop.load(Ordering::Relaxed) {
        let should_loopback = loopback.load(Ordering::Relaxed);
        if should_loopback && active_out_stream.is_none() {
            active_out_stream = create_loopback_stream(
                &host,
                output_device_name,
                loopback_buf.clone(),
                loopback.clone(),
                stop.clone(),
                &out_rate_atomic,
            );
        } else if !should_loopback && active_out_stream.is_some() {
            active_out_stream = None;
        }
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
        assert_eq!(samples.len(), (44100.0 * 1.6) as usize);
        // Check peak amplitude is safe
        let max_val = samples.iter().fold(0.0f32, |acc, &s| acc.max(s.abs()));
        assert!(max_val > 0.05, "chime should produce audible signal");
        assert!(max_val <= 1.0, "chime should not clip");
    }

    #[test]
    fn test_rms_level() {
        let silence = vec![0.0f32; 1000];
        assert_eq!(calculate_rms_level(&silence), 0.0);

        let sine: Vec<f32> = (0..1000).map(|i| (i as f32 * 0.1).sin() * 0.5).collect();
        let lvl = calculate_rms_level(&sine);
        assert!(lvl > 0.1 && lvl <= 1.0);
    }

    #[test]
    fn test_audio_resampler() {
        let mut upsampler = AudioResampler::new(1000, 2000);
        let mut up = Vec::new();
        let input = vec![0.0, 0.5, 1.0, 0.5, 0.0];
        upsampler.process(&input, &mut up);
        assert_eq!(up.len(), 10);

        let mut downsampler = AudioResampler::new(2000, 1000);
        let mut down = Vec::new();
        downsampler.process(&up, &mut down);
        assert_eq!(down.len(), 5);
    }

    #[test]
    fn test_loopback_buffer() {
        let mut buf = LoopbackBuffer::new(1000);
        // Prebuffer target is ~60 samples (60ms of 1000Hz)
        assert_eq!(buf.read_frame(), 0.0, "should yield 0 until prebuffered");

        let chunk = vec![0.5f32; 100];
        buf.push_samples(&chunk);

        // Now prebuffered
        let sample = buf.read_frame();
        assert_eq!(sample, 0.5);
    }

    #[test]
    fn test_high_pass_filter() {
        let sample_rate = 48000.0;
        let mut filter = VoiceHighPassFilter::new(80.0, sample_rate);

        // Test DC rejection: constant 0.5 should decay to near 0.0
        let mut dc_out = 0.0;
        for _ in 0..1000 {
            dc_out = filter.process(0.5);
        }
        assert!(dc_out.abs() < 0.01, "DC offset must be eliminated: got {dc_out}");

        // Test 50 Hz hum attenuation vs 500 Hz voice
        let mut f50 = VoiceHighPassFilter::new(80.0, sample_rate);
        let mut f500 = VoiceHighPassFilter::new(80.0, sample_rate);
        let mut amp_50 = 0.0f32;
        let mut amp_500 = 0.0f32;
        for i in 0..4800 {
            let t = i as f32 / sample_rate;
            let s50 = (2.0 * std::f32::consts::PI * 50.0 * t).sin();
            let s500 = (2.0 * std::f32::consts::PI * 500.0 * t).sin();
            let o50 = f50.process(s50);
            let o500 = f500.process(s500);
            if i > 2400 {
                amp_50 = amp_50.max(o50.abs());
                amp_500 = amp_500.max(o500.abs());
            }
        }
        assert!(amp_50 < 0.6, "50 Hz hum must be attenuated: got {amp_50}");
        assert!(amp_500 > 0.95, "500 Hz speech must pass through untouched: got {amp_500}");
    }

    #[test]
    fn test_list_devices() {
        let inputs = list_input_devices();
        assert!(!inputs.is_empty(), "input list should contain at least default");
        assert_eq!(inputs[0].id, "default");
        assert!(!inputs[0].name.is_empty());

        let outputs = list_output_devices();
        assert!(!outputs.is_empty(), "output list should contain at least default");
        assert_eq!(outputs[0].id, "default");
        assert!(!outputs[0].name.is_empty());
    }

    #[test]
    fn test_probe_input_devices() {
        let host = cpal::default_host();
        println!("CPAL default host: {:?}", host.id());
        if let Some(def_dev) = host.default_input_device() {
            println!("Default input device: {:?}", def_dev.name());
            println!("Default input config: {:?}", def_dev.default_input_config());
            if let Ok(configs) = def_dev.supported_input_configs() {
                for c in configs {
                    println!("Supported config range: {:?}", c);
                }
            }
        } else {
            println!("No default input device!");
        }

        if let Ok(devices) = host.input_devices() {
            for (i, dev) in devices.enumerate() {
                println!("Input device #{}: {:?}", i, dev.name());
                println!("  Default config: {:?}", dev.default_input_config());
                if let Ok(configs) = dev.supported_input_configs() {
                    for c in configs {
                        println!("  Supported config range: {:?}", c);
                    }
                }
            }
        }
    }

    #[test]
    fn test_format_audio_stream_error() {
        let err1 = "0x80070005: Access is denied";
        assert!(format_audio_stream_error(err1).contains("Конфиденциальность"));

        let err2 = "0x8889000A: AUDCLNT_E_DEVICE_IN_USE";
        assert!(format_audio_stream_error(err2).contains("монопольном режиме"));

        let err3 = "DeviceNotAvailable";
        assert!(format_audio_stream_error(err3).contains("недоступно"));

        let err4 = "0x80070057: Invalid argument";
        assert!(format_audio_stream_error(err4).contains("0x80070057"));

        let err5 = "StreamConfigNotSupported";
        assert!(format_audio_stream_error(err5).contains("не поддерживается"));
    }

    #[test]
    fn test_check_mic_capture_live() {
        let diag = check_mic_capture(None, Duration::from_millis(300));
        println!("check_mic_capture result: {:?}", diag);
        if let Ok(info) = diag {
            assert!(info.frames_captured > 0, "must have captured audio frames");
            assert!(info.sample_rate >= 8000, "sample rate must be plausible");
            println!(
                "Successfully verified capture on {}: rate={}, frames={}, rms={}, peak={}",
                info.device_name, info.sample_rate, info.frames_captured, info.rms_level, info.peak_amplitude
            );
        }
    }
}
