use windows::Win32::Media::Audio::{WAVEFORMATEX, WAVEFORMATEXTENSIBLE, WAVEFORMATEXTENSIBLE_0};
use windows::Win32::Media::Multimedia::KSDATAFORMAT_SUBTYPE_IEEE_FLOAT;
use windows::core::GUID;

/// `KSDATAFORMAT_SUBTYPE_PCM` (00000001-0000-0010-8000-00aa00389b71)
pub const KSDATAFORMAT_SUBTYPE_PCM: GUID = GUID::from_u128(0x00000001_0000_0010_8000_00aa00389b71);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WasapiSampleType {
    F32,
    I16,
    I24In32,
    I32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WasapiStreamFormat {
    pub channels: u16,
    pub sample_rate: u32,
    pub sample_type: WasapiSampleType,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaptureSampleEncoding {
    Float32,
    Float64,
    PcmUnsigned8,
    PcmSigned,
}

/// Fully described capture format for safely decoding the device mix format.
/// `bytes_per_sample` is the per-channel container size; `valid_bits` describes
/// the significant bits within that container.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WasapiCaptureFormat {
    pub channels: u16,
    pub sample_rate: u32,
    pub block_align: usize,
    pub bytes_per_sample: usize,
    pub valid_bits: u16,
    pub channel_mask: u32,
    pub encoding: CaptureSampleEncoding,
}

impl WasapiCaptureFormat {
    pub fn float32(sample_rate: u32, channels: u16) -> Self {
        Self {
            channels,
            sample_rate,
            block_align: channels as usize * std::mem::size_of::<f32>(),
            bytes_per_sample: std::mem::size_of::<f32>(),
            valid_bits: 32,
            channel_mask: match channels {
                1 => 0x04,
                2 => 0x03,
                _ => 0,
            },
            encoding: CaptureSampleEncoding::Float32,
        }
    }

    /// Decode one little-endian device sample to normalized f32.
    pub fn decode_sample(&self, bytes: &[u8]) -> Option<f32> {
        let sample = match self.encoding {
            CaptureSampleEncoding::Float32 => {
                let raw: [u8; 4] = bytes.get(..4)?.try_into().ok()?;
                f32::from_le_bytes(raw)
            }
            CaptureSampleEncoding::Float64 => {
                let raw: [u8; 8] = bytes.get(..8)?.try_into().ok()?;
                f64::from_le_bytes(raw) as f32
            }
            CaptureSampleEncoding::PcmUnsigned8 => {
                let shift = 8u16.saturating_sub(self.valid_bits);
                let raw = *bytes.first()? as u16;
                let value = (raw >> shift) as i32;
                let midpoint = 1i32.checked_shl(self.valid_bits.saturating_sub(1) as u32)?;
                (value - midpoint) as f32 / midpoint as f32
            }
            CaptureSampleEncoding::PcmSigned => {
                let raw = match self.bytes_per_sample {
                    2 => {
                        let raw: [u8; 2] = bytes.get(..2)?.try_into().ok()?;
                        i16::from_le_bytes(raw) as i32
                    }
                    3 => {
                        let raw = bytes.get(..3)?;
                        let value =
                            (raw[0] as i32) | ((raw[1] as i32) << 8) | ((raw[2] as i32) << 16);
                        if (value & 0x0080_0000) != 0 { value | !0x00ff_ffff } else { value }
                    }
                    4 => {
                        let raw: [u8; 4] = bytes.get(..4)?.try_into().ok()?;
                        i32::from_le_bytes(raw)
                    }
                    _ => return None,
                };
                let container_bits = (self.bytes_per_sample * 8) as u16;
                let shift = container_bits.checked_sub(self.valid_bits)?;
                let value = raw >> shift;
                let scale = (1u64 << self.valid_bits.saturating_sub(1)) as f32;
                value as f32 / scale
            }
        };

        Some(if sample.is_finite() { sample.clamp(-1.0, 1.0) } else { 0.0 })
    }
}

/// Parses PCM or IEEE-float formats used by WASAPI's shared-mode mix format.
/// Unlike the legacy WAVEFORMATEX-only parser, this preserves container size,
/// valid bits, block alignment, and the channel mask for safe capture decoding.
pub unsafe fn parse_capture_waveformatex(ptr: *const WAVEFORMATEX) -> Option<WasapiCaptureFormat> {
    if ptr.is_null() {
        return None;
    }

    let format = unsafe { &*ptr };
    let channels = format.nChannels;
    let sample_rate = format.nSamplesPerSec;
    let block_align = format.nBlockAlign as usize;
    let bits_per_sample = format.wBitsPerSample;
    if channels == 0 || sample_rate == 0 || block_align == 0 || bits_per_sample == 0 {
        return None;
    }

    let mut valid_bits = bits_per_sample;
    let mut channel_mask = 0;
    let is_extensible = format.wFormatTag == 0xFFFE;
    let sub_format = match format.wFormatTag {
        1 => KSDATAFORMAT_SUBTYPE_PCM,
        3 => KSDATAFORMAT_SUBTYPE_IEEE_FLOAT,
        0xFFFE => {
            if format.cbSize < 22 {
                return None;
            }
            let extensible = unsafe { &*(ptr as *const WAVEFORMATEXTENSIBLE) };
            let extensible_valid_bits = unsafe {
                std::ptr::addr_of!(extensible.Samples.wValidBitsPerSample).read_unaligned()
            };
            valid_bits =
                if extensible_valid_bits == 0 { bits_per_sample } else { extensible_valid_bits };
            channel_mask = extensible.dwChannelMask;
            extensible.SubFormat
        }
        _ => return None,
    };

    let bytes_per_sample = block_align.checked_div(channels as usize)?;
    if bytes_per_sample == 0 || bytes_per_sample * channels as usize != block_align {
        return None;
    }
    let container_bits = u16::try_from(bytes_per_sample.checked_mul(8)?).ok()?;
    if bits_per_sample > container_bits
        || (is_extensible && bits_per_sample != container_bits)
        || valid_bits > container_bits
        || valid_bits == 0
    {
        return None;
    }

    let encoding = if sub_format == KSDATAFORMAT_SUBTYPE_IEEE_FLOAT {
        match container_bits {
            32 if valid_bits == 32 => CaptureSampleEncoding::Float32,
            64 if valid_bits == 64 => CaptureSampleEncoding::Float64,
            _ => return None,
        }
    } else if sub_format == KSDATAFORMAT_SUBTYPE_PCM {
        match container_bits {
            8 => CaptureSampleEncoding::PcmUnsigned8,
            16 | 24 | 32 => CaptureSampleEncoding::PcmSigned,
            _ => return None,
        }
    } else {
        return None;
    };

    Some(WasapiCaptureFormat {
        channels,
        sample_rate,
        block_align,
        bytes_per_sample,
        valid_bits,
        channel_mask,
        encoding,
    })
}

/// Create standard 32-bit IEEE float PCM WAVEFORMATEXTENSIBLE for WASAPI audio streams.
pub fn create_float_wave_format(sample_rate: u32, channels: u16) -> WAVEFORMATEXTENSIBLE {
    create_float_wave_format_with_mask(sample_rate, channels, None)
}

/// Create standard 32-bit IEEE float PCM WAVEFORMATEXTENSIBLE with explicit channel mask.
pub fn create_float_wave_format_with_mask(
    sample_rate: u32,
    channels: u16,
    channel_mask: Option<u32>,
) -> WAVEFORMATEXTENSIBLE {
    let bits_per_sample = 32u16;
    let block_align = channels * (bits_per_sample / 8);
    let avg_bytes_per_sec = sample_rate * (block_align as u32);
    let mask = channel_mask.unwrap_or_else(|| {
        if channels == 1 {
            0x04 // SPEAKER_FRONT_CENTER
        } else {
            0x01 | 0x02 // SPEAKER_FRONT_LEFT | SPEAKER_FRONT_RIGHT
        }
    });

    WAVEFORMATEXTENSIBLE {
        Format: WAVEFORMATEX {
            wFormatTag: 0xFFFE, // WAVE_FORMAT_EXTENSIBLE
            nChannels: channels,
            nSamplesPerSec: sample_rate,
            nAvgBytesPerSec: avg_bytes_per_sec,
            nBlockAlign: block_align,
            wBitsPerSample: bits_per_sample,
            cbSize: 22,
        },
        Samples: WAVEFORMATEXTENSIBLE_0 { wValidBitsPerSample: bits_per_sample },
        dwChannelMask: mask,
        SubFormat: KSDATAFORMAT_SUBTYPE_IEEE_FLOAT,
    }
}

/// Create standard WAVEFORMATEX (non-extensible) for 32-bit IEEE float.
pub fn create_standard_float_wave_format(sample_rate: u32, channels: u16) -> WAVEFORMATEX {
    let bits_per_sample = 32u16;
    let block_align = channels * (bits_per_sample / 8);
    let avg_bytes_per_sec = sample_rate * (block_align as u32);
    WAVEFORMATEX {
        wFormatTag: 3, // WAVE_FORMAT_IEEE_FLOAT
        nChannels: channels,
        nSamplesPerSec: sample_rate,
        nAvgBytesPerSec: avg_bytes_per_sec,
        nBlockAlign: block_align,
        wBitsPerSample: bits_per_sample,
        cbSize: 0,
    }
}

/// Parses a raw WAVEFORMATEX pointer (which might be WAVEFORMATEX or WAVEFORMATEXTENSIBLE).
pub unsafe fn parse_waveformatex(ptr: *const WAVEFORMATEX) -> Option<WasapiStreamFormat> {
    if ptr.is_null() {
        return None;
    }
    let (tag, channels, sample_rate, bits_per_sample) = unsafe {
        let p = &*ptr;
        (p.wFormatTag, p.nChannels, p.nSamplesPerSec, p.wBitsPerSample)
    };

    let sample_type = match tag {
        1 => match bits_per_sample {
            16 => WasapiSampleType::I16,
            24 => WasapiSampleType::I24In32,
            32 => WasapiSampleType::I32,
            _ => return None,
        },
        3 => {
            if bits_per_sample == 32 {
                WasapiSampleType::F32
            } else {
                return None;
            }
        }
        0xFFFE => {
            let sub_format = unsafe {
                std::ptr::addr_of!((*(ptr as *const WAVEFORMATEXTENSIBLE)).SubFormat)
                    .read_unaligned()
            };
            if sub_format == KSDATAFORMAT_SUBTYPE_IEEE_FLOAT {
                if bits_per_sample == 32 {
                    WasapiSampleType::F32
                } else {
                    return None;
                }
            } else if sub_format == KSDATAFORMAT_SUBTYPE_PCM {
                match bits_per_sample {
                    16 => WasapiSampleType::I16,
                    24 => WasapiSampleType::I24In32,
                    32 => WasapiSampleType::I32,
                    _ => return None,
                }
            } else {
                return None;
            }
        }
        _ => return None,
    };

    Some(WasapiStreamFormat { channels, sample_rate, sample_type })
}

/// High-performance linear resampler with continuous phase for real-time audio.
#[derive(Debug, Clone)]
pub struct LinearResampler {
    phase: f64,
    last_sample: f32,
}

impl Default for LinearResampler {
    fn default() -> Self {
        Self::new()
    }
}

impl LinearResampler {
    pub fn new() -> Self {
        Self { phase: 0.0, last_sample: 0.0 }
    }

    pub fn resample_mono(
        &mut self,
        input: &[f32],
        in_rate: u32,
        out_rate: u32,
        output: &mut Vec<f32>,
    ) {
        if input.is_empty() {
            return;
        }
        if in_rate == out_rate {
            output.extend_from_slice(input);
            return;
        }

        let ratio = in_rate as f64 / out_rate as f64;
        let mut phase = self.phase;
        let input_len = input.len();

        while phase < input_len as f64 {
            let idx = phase.floor() as usize;
            let frac = (phase - idx as f64) as f32;

            let s0 = if idx == 0 {
                if phase < 1.0 {
                    (1.0 - phase as f32) * self.last_sample + (phase as f32) * input[0]
                } else {
                    input[0]
                }
            } else {
                input[idx]
            };

            let s1 = if idx + 1 < input_len { input[idx + 1] } else { input[input_len - 1] };

            output.push(s0 + frac * (s1 - s0));
            phase += ratio;
        }

        self.phase = phase - input_len as f64;
        self.last_sample = *input.last().unwrap_or(&0.0);
    }
}

/// Linear resampler for interleaved audio. Each channel keeps an independent
/// interpolation history so rate conversion never treats adjacent channels as
/// neighboring time samples.
#[derive(Debug, Clone)]
pub struct InterleavedLinearResampler {
    channels: usize,
    phase: f64,
    last_frame: Vec<f32>,
    has_last_frame: bool,
}

impl InterleavedLinearResampler {
    pub fn new(channels: usize) -> Self {
        let channels = channels.max(1);
        Self { channels, phase: 0.0, last_frame: vec![0.0; channels], has_last_frame: false }
    }

    pub fn resample(&mut self, input: &[f32], in_rate: u32, out_rate: u32, output: &mut Vec<f32>) {
        let frame_count = input.len() / self.channels;
        if frame_count == 0 || in_rate == 0 || out_rate == 0 {
            return;
        }
        if in_rate == out_rate {
            output.extend_from_slice(&input[..frame_count * self.channels]);
            self.last_frame.copy_from_slice(
                &input[(frame_count - 1) * self.channels..frame_count * self.channels],
            );
            self.has_last_frame = true;
            return;
        }

        let ratio = in_rate as f64 / out_rate as f64;
        let mut phase = self.phase;
        while phase < frame_count as f64 {
            let index = phase.floor() as usize;
            let fraction = (phase - index as f64) as f32;
            for channel in 0..self.channels {
                let value = if index == 0 && phase < 1.0 {
                    if self.has_last_frame {
                        self.last_frame[channel]
                            + fraction * (input[channel] - self.last_frame[channel])
                    } else {
                        input[channel]
                    }
                } else {
                    let first = input[index * self.channels + channel];
                    let second_index = (index + 1).min(frame_count - 1);
                    let second = input[second_index * self.channels + channel];
                    first + fraction * (second - first)
                };
                output.push(value);
            }
            phase += ratio;
        }

        self.phase = phase - frame_count as f64;
        self.last_frame.copy_from_slice(
            &input[(frame_count - 1) * self.channels..frame_count * self.channels],
        );
        self.has_last_frame = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_linear_resampler_identity() {
        let mut resampler = LinearResampler::new();
        let input = vec![0.1, 0.2, 0.3, 0.4];
        let mut output = Vec::new();
        resampler.resample_mono(&input, 48000, 48000, &mut output);
        assert_eq!(output, input);
    }

    #[test]
    fn test_linear_resampler_upsample_16k_to_48k() {
        let mut resampler = LinearResampler::new();
        let input = vec![0.0, 1.0, 0.0, -1.0];
        let mut output = Vec::new();
        resampler.resample_mono(&input, 16000, 48000, &mut output);
        // Expect approximately 3x samples
        assert!((output.len() as i32 - 12).abs() <= 1);
    }

    #[test]
    fn test_parse_waveformatex_pcm16() {
        let wf = WAVEFORMATEX {
            wFormatTag: 1,
            nChannels: 1,
            nSamplesPerSec: 16000,
            nAvgBytesPerSec: 32000,
            nBlockAlign: 2,
            wBitsPerSample: 16,
            cbSize: 0,
        };
        let parsed = unsafe { parse_waveformatex(&wf) }.unwrap();
        assert_eq!(parsed.channels, 1);
        assert_eq!(parsed.sample_rate, 16000);
        assert_eq!(parsed.sample_type, WasapiSampleType::I16);
    }

    #[test]
    fn test_parse_waveformatex_extensible_float() {
        let ext = create_float_wave_format_with_mask(48000, 2, None);
        let parsed =
            unsafe { parse_waveformatex(&ext as *const _ as *const WAVEFORMATEX) }.unwrap();
        assert_eq!(parsed.channels, 2);
        assert_eq!(parsed.sample_rate, 48000);
        assert_eq!(parsed.sample_type, WasapiSampleType::F32);
    }
}
