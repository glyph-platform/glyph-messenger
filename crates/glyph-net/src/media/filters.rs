use glyph_protocol::{FfmpegFilterPipeline, FilterKind};

/// Real-time audio DSP filter processor executing the FFmpeg filter pipeline.
#[derive(Debug, Clone)]
pub struct AudioFilterProcessor {
    pipeline: FfmpegFilterPipeline,
    sample_rate: f32,
    // High-pass filter state (biquad direct form II transposed)
    hp_x1: f32,
    hp_x2: f32,
    hp_y1: f32,
    hp_y2: f32,
    // Compressor state
    comp_envelope: f32,
    // Noise gate / spectral state
    _noise_floor: f32,
    gate_gain: f32,
}

impl Default for AudioFilterProcessor {
    fn default() -> Self {
        Self::new(FfmpegFilterPipeline::default(), 16_000.0)
    }
}

impl AudioFilterProcessor {
    pub fn new(pipeline: FfmpegFilterPipeline, sample_rate: f32) -> Self {
        Self {
            pipeline,
            sample_rate,
            hp_x1: 0.0,
            hp_x2: 0.0,
            hp_y1: 0.0,
            hp_y2: 0.0,
            comp_envelope: 0.0,
            _noise_floor: 200.0,
            gate_gain: 1.0,
        }
    }

    pub fn update_pipeline(&mut self, pipeline: FfmpegFilterPipeline) {
        self.pipeline = pipeline;
    }

    pub fn pipeline(&self) -> &FfmpegFilterPipeline {
        &self.pipeline
    }

    /// Process a buffer of PCM16 samples in-place or returning processed samples.
    pub fn process(&mut self, pcm: &[i16]) -> Vec<i16> {
        if !self.pipeline.enabled || self.pipeline.filters.is_empty() {
            return pcm.to_vec();
        }

        // Convert PCM16 to normalized float [-1.0, 1.0]
        let mut float_buf: Vec<f32> = pcm.iter().map(|&s| s as f32 / 32768.0).collect();

        // Process through each active filter in the configured order
        let filters = self.pipeline.filters.clone();
        for filter in &filters {
            if !filter.enabled {
                continue;
            }

            match filter.kind {
                FilterKind::HighPass => {
                    self.apply_highpass(&mut float_buf, filter.intensity);
                }
                FilterKind::NoiseReduction => {
                    self.apply_noise_reduction(&mut float_buf, filter.intensity);
                }
                FilterKind::Compressor => {
                    self.apply_compressor(&mut float_buf, filter.intensity);
                }
                FilterKind::Limiter => {
                    self.apply_limiter(&mut float_buf, filter.intensity);
                }
            }
        }

        // Convert back to PCM16 with clamping
        float_buf.into_iter().map(|s| (s.clamp(-1.0, 1.0) * 32767.0).round() as i16).collect()
    }

    /// High-pass filter (biquad 2nd-order IIR, cutoff ~ 80 Hz)
    fn apply_highpass(&mut self, samples: &mut [f32], intensity: f32) {
        let cutoff = 40.0 + (intensity * 80.0); // 40 Hz .. 120 Hz, default ~80 Hz
        let w0 = 2.0 * std::f32::consts::PI * cutoff / self.sample_rate;
        let cos_w0 = w0.cos();
        let sin_w0 = w0.sin();
        let alpha = sin_w0 / (2.0 * std::f32::consts::FRAC_1_SQRT_2); // Q = 1/sqrt(2) (Butterworth)

        let b0 = (1.0 + cos_w0) * 0.5;
        let b1 = -(1.0 + cos_w0);
        let b2 = (1.0 + cos_w0) * 0.5;
        let a0 = 1.0 + alpha;
        let a1 = -2.0 * cos_w0;
        let a2 = 1.0 - alpha;

        let nb0 = b0 / a0;
        let nb1 = b1 / a0;
        let nb2 = b2 / a0;
        let na1 = a1 / a0;
        let na2 = a2 / a0;

        for s in samples.iter_mut() {
            let x0 = *s;
            let y0 = nb0 * x0 + nb1 * self.hp_x1 + nb2 * self.hp_x2
                - na1 * self.hp_y1
                - na2 * self.hp_y2;
            self.hp_x2 = self.hp_x1;
            self.hp_x1 = x0;
            self.hp_y2 = self.hp_y1;
            self.hp_y1 = y0;
            *s = y0;
        }
    }

    /// Spectral noise reduction / noise gate (afftdn model)
    fn apply_noise_reduction(&mut self, samples: &mut [f32], intensity: f32) {
        let threshold = 0.015 * intensity; // threshold for quiet room noise
        let attack = 0.15;
        let release = 0.02;

        for s in samples.iter_mut() {
            let abs_val = s.abs();
            let target_gain = if abs_val < threshold {
                let diff = (abs_val / threshold).clamp(0.0, 1.0);
                0.05 + 0.95 * diff.powi(2)
            } else {
                1.0
            };

            let coeff = if target_gain > self.gate_gain { attack } else { release };
            self.gate_gain += coeff * (target_gain - self.gate_gain);
            *s *= self.gate_gain;
        }
    }

    /// Dynamic Range Voice Compressor (acompressor model: 4:1 ratio, -18 dB threshold)
    fn apply_compressor(&mut self, samples: &mut [f32], intensity: f32) {
        let thresh_db = -18.0 - (intensity * 6.0); // e.g. -21 dB
        let thresh_lin = 10.0f32.powf(thresh_db / 20.0);
        let ratio = 2.0 + (intensity * 4.0); // 2:1 .. 6:1 (default 4.4:1)
        let attack = 0.08;
        let release = 0.005;

        for s in samples.iter_mut() {
            let level = s.abs();
            let coeff = if level > self.comp_envelope { attack } else { release };
            self.comp_envelope += coeff * (level - self.comp_envelope);

            if self.comp_envelope > thresh_lin {
                let over_db = 20.0 * (self.comp_envelope / thresh_lin).log10();
                let gain_reduction_db = over_db * (1.0 - 1.0 / ratio);
                let gain = 10.0f32.powf(-gain_reduction_db / 20.0);
                *s *= gain;
            }
        }
    }

    /// Peak Limiter & Auto-Gain (alimiter / loudnorm: max -1.5 dBFS)
    fn apply_limiter(&mut self, samples: &mut [f32], _intensity: f32) {
        let ceiling = 0.85; // ~ -1.4 dBFS
        let makeup = 1.15; // gentle makeup gain

        for s in samples.iter_mut() {
            let x = *s * makeup;
            let abs_x = x.abs();
            if abs_x <= ceiling {
                *s = x;
            } else {
                // Soft-knee saturation
                let sign = if x >= 0.0 { 1.0 } else { -1.0 };
                let excess = abs_x - ceiling;
                let soft = ceiling + (1.0 - ceiling) * excess.tanh();
                *s = sign * soft.min(0.98);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_bypass_when_disabled() {
        let pipeline = FfmpegFilterPipeline { enabled: false, ..Default::default() };
        let mut proc = AudioFilterProcessor::new(pipeline, 16_000.0);
        let input = vec![1000i16, 2000, 3000, -1000, -2000];
        let output = proc.process(&input);
        assert_eq!(input, output);
    }

    #[test]
    fn test_highpass_filters_dc_and_low_frequencies() {
        let pipeline = FfmpegFilterPipeline::default();
        let mut proc = AudioFilterProcessor::new(pipeline, 16_000.0);

        // Constant DC offset 5000
        let dc_input = vec![5000i16; 640];
        let output = proc.process(&dc_input);
        // After settling, highpass removes DC offset down near 0
        let last_sample = output.last().copied().unwrap_or(0);
        assert!(last_sample.abs() < 100, "DC should be removed, got {}", last_sample);
    }

    #[test]
    fn test_limiter_clamps_high_peaks() {
        let pipeline = FfmpegFilterPipeline::default();
        let mut proc = AudioFilterProcessor::new(pipeline, 16_000.0);

        let hot_input = vec![32000i16; 320];
        let output = proc.process(&hot_input);
        for &s in &output {
            assert!(s.abs() <= 32150, "Peak should be contained by limiter");
        }
    }

    #[test]
    fn test_pipeline_reset_and_reorder() {
        let mut pipeline = FfmpegFilterPipeline::default();
        let initial_first = pipeline.filters[0].id.clone();
        assert_eq!(initial_first, "filter-noise");

        // Move down
        assert!(pipeline.move_down(0));
        assert_eq!(pipeline.filters[0].id, "filter-highpass");
        assert_eq!(pipeline.filters[1].id, "filter-noise");

        // Move up
        assert!(pipeline.move_up(1));
        assert_eq!(pipeline.filters[0].id, "filter-noise");

        // Reset to reference preset
        pipeline.filters.remove(0);
        assert_eq!(pipeline.filters.len(), 3);
        pipeline.reset_to_reference();
        assert_eq!(pipeline.filters.len(), 4);
        assert_eq!(pipeline.filters[0].id, "filter-noise");
    }
}
