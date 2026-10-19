use glyph_protocol::{FfmpegFilterPipeline, FilterKind};
use std::collections::VecDeque;
use tracing::warn;

/// Real-time audio DSP filter processor executing the FFmpeg filter pipeline.
pub struct AudioFilterProcessor {
    pipeline: FfmpegFilterPipeline,
    sample_rate: f32,
    channels: u16,
    ffmpeg_graph: Option<FfmpegAudioGraph>,
    output_fifo: VecDeque<i16>,
    // Fallback Rust DSP state (biquad direct form II transposed)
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

impl std::fmt::Debug for AudioFilterProcessor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AudioFilterProcessor")
            .field("pipeline", &self.pipeline)
            .field("sample_rate", &self.sample_rate)
            .field("channels", &self.channels)
            .field("ffmpeg_active", &self.ffmpeg_graph.is_some())
            .finish()
    }
}

impl Clone for AudioFilterProcessor {
    fn clone(&self) -> Self {
        Self::with_channels(self.pipeline.clone(), self.sample_rate, self.channels)
    }
}

impl Default for AudioFilterProcessor {
    fn default() -> Self {
        Self::new(FfmpegFilterPipeline::default(), 16_000.0)
    }
}

impl AudioFilterProcessor {
    pub fn new(pipeline: FfmpegFilterPipeline, sample_rate: f32) -> Self {
        Self::with_channels(pipeline, sample_rate, 1)
    }

    pub fn with_channels(pipeline: FfmpegFilterPipeline, sample_rate: f32, channels: u16) -> Self {
        let graph = FfmpegAudioGraph::new(&pipeline, sample_rate as u32, channels);
        Self {
            pipeline,
            sample_rate,
            channels,
            ffmpeg_graph: graph,
            output_fifo: VecDeque::new(),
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
        if self.pipeline == pipeline {
            return;
        }
        self.pipeline = pipeline;
        self.output_fifo.clear();
        self.ffmpeg_graph =
            FfmpegAudioGraph::new(&self.pipeline, self.sample_rate as u32, self.channels);
    }

    pub fn pipeline(&self) -> &FfmpegFilterPipeline {
        &self.pipeline
    }

    pub fn is_ffmpeg_active(&self) -> bool {
        self.ffmpeg_graph.is_some()
    }

    /// Process a buffer of PCM16 samples in-place or returning processed samples.
    pub fn process(&mut self, pcm: &[i16]) -> Vec<i16> {
        if !self.pipeline.enabled || self.pipeline.filters.is_empty() {
            return pcm.to_vec();
        }

        // Try processing through real FFmpeg libavfilter pipeline first
        if let Some(ref mut graph) = self.ffmpeg_graph {
            graph.process_chunk(pcm, &mut self.output_fifo);
            if self.output_fifo.len() >= pcm.len() {
                if self.output_fifo.len() > pcm.len() * 4 {
                    let excess = self.output_fifo.len() - (pcm.len() * 2);
                    self.output_fifo.drain(0..excess);
                }
                return self.output_fifo.drain(0..pcm.len()).collect();
            }
        }

        // Seamless fallback to pure Rust DSP
        self.process_rust_fallback(pcm)
    }

    /// Process normalized float samples [-1.0, 1.0] and return filtered float samples.
    pub fn process_f32(&mut self, samples: &[f32]) -> Vec<f32> {
        if !self.pipeline.enabled || self.pipeline.filters.is_empty() {
            return samples.to_vec();
        }

        let pcm: Vec<i16> =
            samples.iter().map(|&s| (s.clamp(-1.0, 1.0) * 32767.0).round() as i16).collect();
        let processed = self.process(&pcm);
        processed.into_iter().map(|s| s as f32 / 32768.0).collect()
    }

    /// Process normalized float samples in-place.
    pub fn process_f32_in_place(&mut self, samples: &mut [f32]) {
        if !self.pipeline.enabled || self.pipeline.filters.is_empty() {
            return;
        }

        let pcm: Vec<i16> =
            samples.iter().map(|&s| (s.clamp(-1.0, 1.0) * 32767.0).round() as i16).collect();
        let processed = self.process(&pcm);
        for (dst, src) in samples.iter_mut().zip(processed) {
            *dst = src as f32 / 32768.0;
        }
    }

    fn process_rust_fallback(&mut self, pcm: &[i16]) -> Vec<i16> {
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

/// Real-time audio filter graph executing native FFmpeg libavfilter chains.
pub struct FfmpegAudioGraph {
    graph: ffmpeg_next::filter::Graph,
    sample_rate: u32,
    channels: u16,
    pts: i64,
}

impl FfmpegAudioGraph {
    pub fn new(pipeline: &FfmpegFilterPipeline, sample_rate: u32, channels: u16) -> Option<Self> {
        crate::media::ensure_ffmpeg_init();
        if !pipeline.enabled || pipeline.filters.is_empty() {
            return None;
        }

        let mut graph = ffmpeg_next::filter::Graph::new();
        let abuffer = ffmpeg_next::filter::find("abuffer")?;
        let abuffersink = ffmpeg_next::filter::find("abuffersink")?;

        let layout_str = if channels >= 2 { "stereo" } else { "mono" };
        let buffer_args = format!(
            "time_base=1/{}:sample_rate={}:sample_fmt=s16:channel_layout={}",
            sample_rate, sample_rate, layout_str
        );

        let in_ctx = graph.add(&abuffer, "in", &buffer_args).ok()?;
        let mut out_ctx = graph.add(&abuffersink, "out", "").ok()?;

        let mut current_ctx = in_ctx;
        let mut active_count = 0;

        for (idx, item) in pipeline.filters.iter().enumerate() {
            if !item.enabled {
                continue;
            }

            let filter_name = &item.ffmpeg_name;
            let filter_def = match ffmpeg_next::filter::find(filter_name) {
                Some(f) => f,
                None => {
                    warn!(%filter_name, "FFmpeg filter not found in build, skipping in chain");
                    continue;
                }
            };

            let args = match item.kind {
                FilterKind::NoiseReduction => {
                    let nr_db = (8.0 + item.intensity * 24.0).clamp(1.0, 50.0);
                    format!("nr={:.1}:nf=-25", nr_db)
                }
                FilterKind::HighPass => {
                    let cutoff = (40.0 + item.intensity * 80.0).clamp(20.0, 500.0);
                    format!("f={:.1}", cutoff)
                }
                FilterKind::Compressor => {
                    let thresh_db = (-24.0 + (1.0 - item.intensity) * 12.0).clamp(-40.0, -6.0);
                    let ratio = (2.0 + item.intensity * 4.0).clamp(1.5, 10.0);
                    format!("threshold={:.1}dB:ratio={:.1}:attack=20:release=250", thresh_db, ratio)
                }
                FilterKind::Limiter => {
                    let limit_db = (-0.5 - item.intensity * 2.5).clamp(-6.0, -0.1);
                    format!("limit={:.1}dB", limit_db)
                }
            };

            let node_name = format!("flt_{}_{}", idx, filter_name);
            let mut next_ctx = match graph.add(&filter_def, &node_name, &args) {
                Ok(ctx) => ctx,
                Err(e) => {
                    warn!(%filter_name, %e, "Failed to instantiate filter in graph");
                    continue;
                }
            };

            current_ctx.link(0, &mut next_ctx, 0);
            current_ctx = next_ctx;
            active_count += 1;
        }

        if active_count == 0 {
            return None;
        }

        let aformat = ffmpeg_next::filter::find("aformat")?;
        let aformat_args = format!(
            "sample_fmts=s16:sample_rates={}:channel_layouts={}",
            sample_rate, layout_str
        );
        let mut fmt_ctx = match graph.add(&aformat, "out_aformat", &aformat_args) {
            Ok(ctx) => ctx,
            Err(e) => {
                warn!(%e, "Failed to instantiate aformat in graph");
                return None;
            }
        };

        current_ctx.link(0, &mut fmt_ctx, 0);
        fmt_ctx.link(0, &mut out_ctx, 0);

        if let Err(e) = graph.validate() {
            warn!(%e, "FFmpeg audio filtergraph validation failed, falling back to Rust DSP");
            return None;
        }

        // Prime the graph with one frame of silence to warm up FFT / filter internal lookahead
        let channel_layout = if channels >= 2 {
            ffmpeg_next::channel_layout::ChannelLayout::STEREO
        } else {
            ffmpeg_next::channel_layout::ChannelLayout::MONO
        };
        let prime_samples = (sample_rate as usize / 50).max(320);
        if let Some(mut source) = graph.get("in") {
            let mut prime_frame = ffmpeg_next::frame::Audio::new(
                ffmpeg_next::format::Sample::I16(ffmpeg_next::format::sample::Type::Packed),
                prime_samples,
                channel_layout,
            );
            prime_frame.set_rate(sample_rate);
            prime_frame.set_pts(Some(0));
            prime_frame.data_mut(0).fill(0);
            let _ = source.source().add(&prime_frame);

            if let Some(mut sink) = graph.get("out") {
                let mut dummy = ffmpeg_next::frame::Audio::empty();
                while sink.sink().samples(&mut dummy, prime_samples).is_ok() {}
            }
        }

        Some(Self { graph, sample_rate, channels, pts: prime_samples as i64 })
    }

    pub fn process_chunk(&mut self, pcm: &[i16], out_fifo: &mut VecDeque<i16>) {
        let channel_layout = if self.channels >= 2 {
            ffmpeg_next::channel_layout::ChannelLayout::STEREO
        } else {
            ffmpeg_next::channel_layout::ChannelLayout::MONO
        };

        let num_samples = pcm.len() / (self.channels as usize);
        if num_samples == 0 {
            return;
        }

        let mut frame = ffmpeg_next::frame::Audio::new(
            ffmpeg_next::format::Sample::I16(ffmpeg_next::format::sample::Type::Packed),
            num_samples,
            channel_layout,
        );
        frame.set_rate(self.sample_rate);
        frame.set_pts(Some(self.pts));
        self.pts = self.pts.wrapping_add(num_samples as i64);

        let bytes = frame.data_mut(0);
        let byte_len = pcm.len() * 2;
        if bytes.len() >= byte_len {
            for (i, &s) in pcm.iter().enumerate() {
                let chunk = &mut bytes[i * 2..(i + 1) * 2];
                chunk.copy_from_slice(&s.to_ne_bytes());
            }
        }

        if let Some(mut source) = self.graph.get("in") {
            let _ = source.source().add(&frame);
        }

        if let Some(mut sink) = self.graph.get("out") {
            let mut out_frame = ffmpeg_next::frame::Audio::empty();
            while sink.sink().samples(&mut out_frame, num_samples).is_ok() {
                let count = out_frame.samples() * (self.channels as usize);
                let valid_bytes = count * 2;
                if out_frame.data(0).len() >= valid_bytes {
                    let slice = &out_frame.data(0)[..valid_bytes];
                    for chunk in slice.as_chunks::<2>().0 {
                        let sample = i16::from_ne_bytes(*chunk);
                        out_fifo.push_back(sample);
                    }
                }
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

    #[test]
    fn test_ffmpeg_audio_filter_graph_active() {
        let pipeline = FfmpegFilterPipeline::default();
        let mut proc = AudioFilterProcessor::new(pipeline, 16_000.0);
        assert!(
            proc.is_ffmpeg_active(),
            "FFmpeg filter graph should be active for default pipeline"
        );

        // Feed multiple 320-sample chunks and verify output length matches
        for _ in 0..5 {
            let input = vec![1500i16; 320];
            let output = proc.process(&input);
            assert_eq!(output.len(), 320, "Output length must match input chunk length");
        }
    }

    #[test]
    fn test_audio_filter_processor_f32_and_rates() {
        let pipeline = FfmpegFilterPipeline::default();
        for filter_item in &pipeline.filters {
            let single_pipe = FfmpegFilterPipeline {
                enabled: true,
                filters: vec![filter_item.clone()],
            };
            let mut single_proc = AudioFilterProcessor::with_channels(single_pipe, 48_000.0, 1);
            for _ in 0..6 {
                let float_input = vec![0.05f32; 480];
                let float_output = single_proc.process_f32(&float_input);
                assert_eq!(float_output.len(), 480);
                let max = float_output.iter().fold(0.0f32, |a, &b| a.max(b.abs()));
                assert!(
                    max <= 0.15,
                    "Filter {} amplified quiet input (0.05) to unexpected level {}",
                    filter_item.ffmpeg_name,
                    max
                );
            }
        }

        // Test in-place processing
        let mut in_place_buf = vec![0.08f32; 480];
        let mut proc = AudioFilterProcessor::with_channels(pipeline, 48_000.0, 1);
        proc.process_f32_in_place(&mut in_place_buf);
        assert_eq!(in_place_buf.len(), 480);
    }
}
