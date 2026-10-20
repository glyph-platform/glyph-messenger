use windows::Win32::Media::Audio::{WAVEFORMATEX, WAVEFORMATEXTENSIBLE, WAVEFORMATEXTENSIBLE_0};
use windows::Win32::Media::Multimedia::KSDATAFORMAT_SUBTYPE_IEEE_FLOAT;

/// Create standard 32-bit IEEE float PCM WAVEFORMATEXTENSIBLE for WASAPI audio streams.
pub fn create_float_wave_format(sample_rate: u32, channels: u16) -> WAVEFORMATEXTENSIBLE {
    let bits_per_sample = 32u16;
    let block_align = channels * (bits_per_sample / 8);
    let avg_bytes_per_sec = sample_rate * (block_align as u32);
    let channel_mask = if channels == 1 {
        0x04 // SPEAKER_FRONT_CENTER
    } else {
        0x01 | 0x02 // SPEAKER_FRONT_LEFT | SPEAKER_FRONT_RIGHT
    };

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
        Samples: WAVEFORMATEXTENSIBLE_0 {
            wValidBitsPerSample: bits_per_sample,
        },
        dwChannelMask: channel_mask,
        SubFormat: KSDATAFORMAT_SUBTYPE_IEEE_FLOAT,
    }
}
