use audiopus::coder::{Decoder, Encoder};
use audiopus::packet::Packet;
use audiopus::{Application, Channels, Error as OpusError, MutSignals, SampleRate};

pub const OPUS_SAMPLE_RATE: u32 = 16_000;
pub const OPUS_FRAME_SAMPLES: usize = 320; // 20ms at 16kHz

/// High-performance Opus Audio Encoder for voice and audio calls.
/// Compresses 16 kHz raw PCM16 samples down to configurable bitrates (16k..128k bps).
pub struct AudioEncoder {
    encoder: Encoder,
    channels: Channels,
    bitrate_bps: i32,
    out_buf: [u8; 1024],
}

impl AudioEncoder {
    pub fn new() -> Result<Self, OpusError> {
        Self::with_config(Channels::Mono, 24_000)
    }

    pub fn with_config(channels: Channels, bitrate_bps: i32) -> Result<Self, OpusError> {
        let app = if channels == Channels::Stereo { Application::Audio } else { Application::Voip };
        let mut encoder = Encoder::new(SampleRate::Hz16000, channels, app)?;
        encoder.set_bitrate(audiopus::Bitrate::BitsPerSecond(bitrate_bps))?;
        Ok(Self { encoder, channels, bitrate_bps, out_buf: [0u8; 1024] })
    }

    pub fn set_bitrate(&mut self, bitrate_bps: i32) -> Result<(), OpusError> {
        self.encoder.set_bitrate(audiopus::Bitrate::BitsPerSecond(bitrate_bps))?;
        self.bitrate_bps = bitrate_bps;
        Ok(())
    }

    pub fn channels(&self) -> Channels {
        self.channels
    }

    pub fn bitrate_bps(&self) -> i32 {
        self.bitrate_bps
    }

    /// Encode a 20 ms frame of PCM16 samples (320 samples for mono, 640 for stereo).
    pub fn encode(&mut self, pcm: &[i16]) -> Result<Vec<u8>, OpusError> {
        let len = self.encoder.encode(pcm, &mut self.out_buf)?;
        Ok(self.out_buf[..len].to_vec())
    }
}

/// Opus Audio Decoder with Packet Loss Concealment (PLC).
pub struct AudioDecoder {
    decoder: Decoder,
    channels: Channels,
    out_pcm: Vec<i16>,
}

impl AudioDecoder {
    pub fn new() -> Result<Self, OpusError> {
        Self::with_channels(Channels::Mono)
    }

    pub fn with_channels(channels: Channels) -> Result<Self, OpusError> {
        let decoder = Decoder::new(SampleRate::Hz16000, channels)?;
        let count = match channels {
            Channels::Stereo => OPUS_FRAME_SAMPLES * 2,
            _ => OPUS_FRAME_SAMPLES,
        };
        Ok(Self { decoder, channels, out_pcm: vec![0i16; count] })
    }

    pub fn channels(&self) -> Channels {
        self.channels
    }

    /// Decode an Opus packet into 20 ms of PCM16 samples.
    pub fn decode(&mut self, packet: &[u8]) -> Result<Vec<i16>, OpusError> {
        let pkt = Packet::try_from(packet)?;
        let out = MutSignals::try_from(&mut self.out_pcm[..])?;
        let count = self.decoder.decode(Some(pkt), out, false)?;
        let ch_count = match self.channels {
            Channels::Stereo => 2,
            _ => 1,
        };
        Ok(self.out_pcm[..count * ch_count].to_vec())
    }

    /// Generate Packet Loss Concealment (PLC) audio when a packet was dropped in the network.
    pub fn decode_loss(&mut self) -> Result<Vec<i16>, OpusError> {
        let out = MutSignals::try_from(&mut self.out_pcm[..])?;
        let count = self.decoder.decode(None, out, false)?;
        let ch_count = match self.channels {
            Channels::Stereo => 2,
            _ => 1,
        };
        Ok(self.out_pcm[..count * ch_count].to_vec())
    }
}

/// Decodes any audio file (MP3, OGG, FLAC, WAV, AAC, Opus, etc.) using FFmpeg
/// and resamples it to the requested sample rate and channel count.
/// Returns normalized `f32` PCM audio samples.
pub fn decode_audio_file<P: AsRef<std::path::Path>>(
    path: P,
    target_sample_rate: u32,
    target_channels: u16,
) -> crate::error::Result<Vec<f32>> {
    use crate::error::NetError;
    use crate::media::ensure_ffmpeg_init;

    ensure_ffmpeg_init();
    let mut ictx = ffmpeg_next::format::input(&path).map_err(|e| {
        NetError::Other(format!("failed to open audio file {:?}: {e}", path.as_ref()))
    })?;

    let input_stream = ictx
        .streams()
        .best(ffmpeg_next::media::Type::Audio)
        .ok_or_else(|| NetError::Other("no audio stream found in file".into()))?;

    let stream_index = input_stream.index();

    let context_decoder =
        ffmpeg_next::codec::context::Context::from_parameters(input_stream.parameters())
            .map_err(|e| NetError::Other(format!("failed to create decoder context: {e}")))?;
    let mut decoder = context_decoder
        .decoder()
        .audio()
        .map_err(|e| NetError::Other(format!("failed to open audio decoder: {e}")))?;

    let target_layout = if target_channels >= 2 {
        ffmpeg_next::channel_layout::ChannelLayout::STEREO
    } else {
        ffmpeg_next::channel_layout::ChannelLayout::MONO
    };

    let mut resampler: Option<ffmpeg_next::software::resampling::Context> = None;
    let mut samples: Vec<f32> = Vec::new();
    let mut decoded_frame = ffmpeg_next::frame::Audio::empty();
    let mut resampled_frame = ffmpeg_next::frame::Audio::empty();

    let extract_samples = |resampled: &ffmpeg_next::frame::Audio, out: &mut Vec<f32>| {
        let num_samples = resampled.samples() * (target_channels as usize);
        if num_samples > 0 {
            let bytes = &resampled.data(0)[..num_samples * 4];
            for chunk in bytes.as_chunks::<4>().0 {
                let val = f32::from_ne_bytes(*chunk);
                out.push(val);
            }
        }
    };

    let process_frame = |frame: &mut ffmpeg_next::frame::Audio,
                         resampler: &mut Option<ffmpeg_next::software::resampling::Context>,
                         out: &mut Vec<f32>,
                         resampled_frame: &mut ffmpeg_next::frame::Audio|
     -> crate::error::Result<()> {
        let in_layout = if frame.channels() >= 2 {
            ffmpeg_next::channel_layout::ChannelLayout::STEREO
        } else {
            ffmpeg_next::channel_layout::ChannelLayout::MONO
        };
        if frame.channel_layout().is_empty() {
            frame.set_channel_layout(in_layout);
        }

        if resampler.is_none() {
            let r = ffmpeg_next::software::resampling::Context::get(
                frame.format(),
                in_layout,
                frame.rate(),
                ffmpeg_next::format::Sample::F32(ffmpeg_next::format::sample::Type::Packed),
                target_layout,
                target_sample_rate,
            )
            .map_err(|e| NetError::Other(format!("failed to create audio resampler: {e}")))?;
            *resampler = Some(r);
        }

        if let Some(r) = resampler.as_mut() {
            match r.run(frame, resampled_frame) {
                Ok(_) => {
                    extract_samples(resampled_frame, out);
                }
                Err(e) => eprintln!("resampler error: {e}"),
            }
        }
        Ok(())
    };

    for (stream, packet) in ictx.packets() {
        if stream.index() == stream_index {
            let _ = decoder.send_packet(&packet);
            while decoder.receive_frame(&mut decoded_frame).is_ok() {
                let _ = process_frame(
                    &mut decoded_frame,
                    &mut resampler,
                    &mut samples,
                    &mut resampled_frame,
                );
            }
        }
    }

    let _ = decoder.send_eof();
    while decoder.receive_frame(&mut decoded_frame).is_ok() {
        let _ =
            process_frame(&mut decoded_frame, &mut resampler, &mut samples, &mut resampled_frame);
    }

    if let Some(mut r) = resampler
        && let Ok(Some(_)) = r.flush(&mut resampled_frame)
    {
        extract_samples(&resampled_frame, &mut samples);
    }

    Ok(samples)
}

/// Decodes in-memory audio bytes (MP3, OGG, WAV, etc.) using FFmpeg.
pub fn decode_audio_bytes(
    bytes: &[u8],
    target_sample_rate: u32,
    target_channels: u16,
) -> crate::error::Result<Vec<f32>> {
    use crate::error::NetError;
    let temp_dir = std::env::temp_dir();
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let temp_path = temp_dir.join(format!("glyph_audio_{}_{}.tmp", std::process::id(), nanos));
    std::fs::write(&temp_path, bytes)
        .map_err(|e| NetError::Other(format!("failed to write temp audio file: {e}")))?;

    let res = decode_audio_file(&temp_path, target_sample_rate, target_channels);
    let _ = std::fs::remove_file(&temp_path);
    res
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_opus_encode_decode_roundtrip() {
        let mut encoder = AudioEncoder::new().expect("encoder init");
        let mut decoder = AudioDecoder::new().expect("decoder init");

        // Synthetic 440 Hz sine wave PCM16
        let mut pcm = vec![0i16; OPUS_FRAME_SAMPLES];
        for (i, sample) in pcm.iter_mut().enumerate() {
            let t = i as f32 / OPUS_SAMPLE_RATE as f32;
            *sample = (f32::sin(2.0 * std::f32::consts::PI * 440.0 * t) * 16000.0) as i16;
        }

        let encoded = encoder.encode(&pcm).expect("opus encode");
        assert!(!encoded.is_empty());
        assert!(encoded.len() < 200, "encoded size: {} bytes", encoded.len());

        let decoded = decoder.decode(&encoded).expect("opus decode");
        assert_eq!(decoded.len(), OPUS_FRAME_SAMPLES);
    }

    #[test]
    fn test_opus_stereo_roundtrip_and_bitrate() {
        let mut encoder =
            AudioEncoder::with_config(Channels::Stereo, 64_000).expect("stereo encoder init");
        let mut decoder =
            AudioDecoder::with_channels(Channels::Stereo).expect("stereo decoder init");
        assert_eq!(encoder.channels(), Channels::Stereo);
        assert_eq!(encoder.bitrate_bps(), 64_000);

        // Synthetic stereo sine wave (L: 440 Hz, R: 880 Hz)
        let mut pcm = vec![0i16; OPUS_FRAME_SAMPLES * 2];
        for i in 0..OPUS_FRAME_SAMPLES {
            let t = i as f32 / OPUS_SAMPLE_RATE as f32;
            pcm[i * 2] = (f32::sin(2.0 * std::f32::consts::PI * 440.0 * t) * 16000.0) as i16;
            pcm[i * 2 + 1] = (f32::sin(2.0 * std::f32::consts::PI * 880.0 * t) * 16000.0) as i16;
        }

        let encoded = encoder.encode(&pcm).expect("opus stereo encode");
        assert!(!encoded.is_empty());

        let decoded = decoder.decode(&encoded).expect("opus stereo decode");
        assert_eq!(decoded.len(), OPUS_FRAME_SAMPLES * 2);

        // Change bitrate dynamically
        encoder.set_bitrate(96_000).expect("set bitrate");
        assert_eq!(encoder.bitrate_bps(), 96_000);
        let encoded2 = encoder.encode(&pcm).expect("opus stereo encode 96k");
        assert!(!encoded2.is_empty());
    }

    #[test]
    fn test_opus_packet_loss_concealment() {
        let mut encoder = AudioEncoder::new().expect("encoder init");
        let mut decoder = AudioDecoder::new().expect("decoder init");

        let pcm = vec![1000i16; OPUS_FRAME_SAMPLES];
        let encoded = encoder.encode(&pcm).expect("encode");
        let _ = decoder.decode(&encoded).expect("decode");

        // Simulate lost packet -> PLC
        let plc = decoder.decode_loss().expect("plc decode");
        assert_eq!(plc.len(), OPUS_FRAME_SAMPLES);
    }

    #[test]
    fn test_ffmpeg_decode_audio_bytes() {
        // Build a small 44.1 kHz mono WAV file in memory
        let sample_rate = 44100u32;
        let channels = 1u16;
        let num_samples = 4410usize; // 0.1s
        let mut buf = Vec::new();
        let subchunk2_size = (num_samples * channels as usize * 2) as u32;
        let chunk_size = 36 + subchunk2_size;

        buf.extend_from_slice(b"RIFF");
        buf.extend_from_slice(&chunk_size.to_le_bytes());
        buf.extend_from_slice(b"WAVE");
        buf.extend_from_slice(b"fmt ");
        buf.extend_from_slice(&16u32.to_le_bytes());
        buf.extend_from_slice(&1u16.to_le_bytes()); // PCM
        buf.extend_from_slice(&channels.to_le_bytes());
        buf.extend_from_slice(&sample_rate.to_le_bytes());
        buf.extend_from_slice(&(sample_rate * 2).to_le_bytes());
        buf.extend_from_slice(&2u16.to_le_bytes());
        buf.extend_from_slice(&16u16.to_le_bytes());
        buf.extend_from_slice(b"data");
        buf.extend_from_slice(&subchunk2_size.to_le_bytes());

        for i in 0..num_samples {
            let t = i as f32 / sample_rate as f32;
            let val = ((t * 440.0 * 2.0 * std::f32::consts::PI).sin() * 10000.0) as i16;
            buf.extend_from_slice(&val.to_le_bytes());
        }

        // Decode and resample to 16kHz mono using FFmpeg
        let decoded = decode_audio_bytes(&buf, 16000, 1).expect("ffmpeg decode");
        assert!(!decoded.is_empty(), "Decoded samples should not be empty");
        // 0.1s at 16kHz is around 1600 samples
        let diff = (decoded.len() as isize - 1600).abs();
        assert!(diff < 100, "Decoded sample count {} should be close to 1600", decoded.len());
    }
}
