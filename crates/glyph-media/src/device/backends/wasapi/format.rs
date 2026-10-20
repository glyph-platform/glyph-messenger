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
