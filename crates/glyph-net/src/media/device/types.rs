use std::f32::consts::PI;

/// Representation of an audio device with an internal identifier and user-facing friendly name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioDeviceInfo {
    pub id: String,
    pub name: String,
}

/// Diagnostic results from capturing audio from a microphone.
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

/// Calculate normalized volume level (0.0 .. 1.0) from raw PCM samples.
pub fn calculate_rms_level(samples: &[f32]) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }
    let sum_sq: f32 = samples.iter().map(|&s| s * s).sum();
    let rms = (sum_sq / samples.len() as f32).sqrt();
    (rms * 4.5).clamp(0.0, 1.0)
}

/// Single-pole IIR high-pass filter (80 Hz cutoff by default).
/// Removes DC offset, laptop fan rumble, and 50/60 Hz electrical mains hum.
#[derive(Clone, Debug)]
pub struct VoiceHighPassFilter {
    alpha: f32,
    prev_in: f32,
    prev_out: f32,
}

impl VoiceHighPassFilter {
    pub fn new(sample_rate: f32, cutoff_hz: f32) -> Self {
        let rc = 1.0 / (2.0 * PI * cutoff_hz);
        let dt = 1.0 / sample_rate.max(1.0);
        let alpha = rc / (rc + dt);
        Self { alpha, prev_in: 0.0, prev_out: 0.0 }
    }

    #[inline]
    pub fn process_sample(&mut self, input: f32) -> f32 {
        let out = self.alpha * (self.prev_out + input - self.prev_in);
        self.prev_in = input;
        self.prev_out = out;
        out
    }

    pub fn process_in_place(&mut self, buffer: &mut [f32]) {
        for sample in buffer.iter_mut() {
            *sample = self.process_sample(*sample);
        }
    }
}

/// Generates a pleasant test chime sound (C5 -> E5 -> G5) in F32 format.
pub fn generate_test_chime(sample_rate: u32) -> Vec<f32> {
    let duration_secs = 1.6;
    let total_samples = (sample_rate as f32 * duration_secs) as usize;
    let mut samples = Vec::with_capacity(total_samples);

    let f1 = 523.25_f32; // C5
    let f2 = 659.25_f32; // E5
    let f3 = 783.99_f32; // G5
    let pi2 = 2.0 * PI;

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

/// Translates low-level driver error strings and HRESULT codes into friendly localized Russian messages.
pub fn format_audio_stream_error(err: &str) -> String {
    if err.contains("0x80070005") || err.contains("80070005") || err.contains("Access is denied") {
        "Доступ к микрофону заблокирован Windows (0x80070005: Отказано в доступе). Откройте <Параметры -> Конфиденциальность и безопасность -> Микрофон> и разрешите доступ приложениям.".to_string()
    } else if err.contains("0x8889000A") || err.contains("8889000A") || err.contains("DeviceInUse")
    {
        "Микрофон занят другим приложением в монопольном режиме (0x8889000A). Закройте другие программы, использующие микрофон (DAW, Discord, Skype) или отключите монопольный режим в свойствах звука Windows.".to_string()
    } else if err.contains("DeviceNotAvailable") || err.contains("AUDCLNT_E_DEVICE_INVALIDATED") {
        "Устройство микрофона недоступно или отключено. Проверьте подключение микрофона или выберите другое устройство в настройках.".to_string()
    } else if err.contains("0x80070057") || err.contains("80070057") {
        "Не удалось настроить аудиопоток микрофона (0x80070057: Неверный параметр). Формат не поддерживается аудиодрайвером или ограничен в настройках конфиденциальности Windows (рекомендуется 48000 Гц или 16000 Гц, 1-2 канала).".to_string()
    } else if err.contains("The requested stream configuration is not supported")
        || err.contains("StreamConfigNotSupported")
    {
        "Формат микрофона не поддерживается устройством в текущем режиме. Проверьте настройки частоты дискретизации в <Свойствах устройства -> Дополнительно> Windows (например, выберите 16000 Гц или 48000 Гц, 1-2 канала).".to_string()
    } else if err.is_empty() {
        "Не удалось инициализировать микрофон. Проверьте настройки аудиоустройств в Windows."
            .to_string()
    } else {
        format!("Не удалось настроить аудиопоток микрофона: {err}")
    }
}
