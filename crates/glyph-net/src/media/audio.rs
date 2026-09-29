use audiopus::coder::{Decoder, Encoder};
use audiopus::packet::Packet;
use audiopus::{Application, Channels, Error as OpusError, MutSignals, SampleRate};

pub const OPUS_SAMPLE_RATE: u32 = 16_000;
pub const OPUS_FRAME_SAMPLES: usize = 320; // 20ms at 16kHz

/// High-performance Opus Audio Encoder for voice calls.
/// Compresses 16 kHz raw PCM16 samples (640 bytes) down to ~24-32 kbps (~60-80 bytes).
pub struct AudioEncoder {
    encoder: Encoder,
    out_buf: [u8; 1024],
}

impl AudioEncoder {
    pub fn new() -> Result<Self, OpusError> {
        let mut encoder = Encoder::new(SampleRate::Hz16000, Channels::Mono, Application::Voip)?;
        // Set bit rate to 24 kbps for crisp voice compression
        encoder.set_bitrate(audiopus::Bitrate::BitsPerSecond(24_000))?;
        Ok(Self { encoder, out_buf: [0u8; 1024] })
    }

    /// Encode a 20 ms frame of 320 PCM16 samples into an Opus packet.
    pub fn encode(&mut self, pcm: &[i16]) -> Result<Vec<u8>, OpusError> {
        let len = self.encoder.encode(pcm, &mut self.out_buf)?;
        Ok(self.out_buf[..len].to_vec())
    }
}

/// Opus Audio Decoder with Packet Loss Concealment (PLC).
pub struct AudioDecoder {
    decoder: Decoder,
    out_pcm: [i16; OPUS_FRAME_SAMPLES],
}

impl AudioDecoder {
    pub fn new() -> Result<Self, OpusError> {
        let decoder = Decoder::new(SampleRate::Hz16000, Channels::Mono)?;
        Ok(Self { decoder, out_pcm: [0i16; OPUS_FRAME_SAMPLES] })
    }

    /// Decode an Opus packet into 20 ms of PCM16 samples.
    pub fn decode(&mut self, packet: &[u8]) -> Result<Vec<i16>, OpusError> {
        let pkt = Packet::try_from(packet)?;
        let out = MutSignals::try_from(&mut self.out_pcm[..])?;
        let count = self.decoder.decode(Some(pkt), out, false)?;
        Ok(self.out_pcm[..count].to_vec())
    }

    /// Generate Packet Loss Concealment (PLC) audio when a packet was dropped in the network.
    pub fn decode_loss(&mut self) -> Result<Vec<i16>, OpusError> {
        let out = MutSignals::try_from(&mut self.out_pcm[..])?;
        let count = self.decoder.decode(None, out, false)?;
        Ok(self.out_pcm[..count].to_vec())
    }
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
        // 640 bytes raw PCM compressed down to tiny Opus payload
        assert!(encoded.len() < 200, "encoded size: {} bytes", encoded.len());

        let decoded = decoder.decode(&encoded).expect("opus decode");
        assert_eq!(decoded.len(), OPUS_FRAME_SAMPLES);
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
}
