use std::f32::consts::PI;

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

/// Calculate normalized volume level (0.0 .. 1.0) from raw PCM samples.
pub fn calculate_rms_level(samples: &[f32]) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }
    let sum_sq: f32 = samples.iter().map(|&s| s * s).sum();
    let rms = (sum_sq / samples.len() as f32).sqrt();
    (rms * 4.5).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_rms_level() {
        let silence = vec![0.0f32; 480];
        assert_eq!(calculate_rms_level(&silence), 0.0);

        let signal = vec![0.5f32; 480];
        assert!(calculate_rms_level(&signal) > 0.0);
    }

    #[test]
    fn test_high_pass_filter() {
        let mut hp = VoiceHighPassFilter::new(48000.0, 80.0);
        let mut dc_signal = vec![1.0f32; 1000];
        hp.process_in_place(&mut dc_signal);
        assert!(dc_signal.last().unwrap().abs() < 0.1);
    }
}
