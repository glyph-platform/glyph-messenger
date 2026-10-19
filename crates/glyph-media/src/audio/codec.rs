use audiopus::coder::{Decoder, Encoder};
use audiopus::packet::Packet;
use audiopus::{Application, Error as OpusError, MutSignals, SampleRate};
pub use audiopus::Channels;

pub const OPUS_SAMPLE_RATE: u32 = 48_000;
pub const OPUS_FRAME_SAMPLES: usize = 960; // 20ms at 48kHz

/// High-performance Opus Audio Encoder for voice and audio calls.
/// Compresses 48 kHz raw PCM16 samples down to configurable bitrates (16k..128k bps).
pub struct AudioEncoder {
    encoder: Encoder,
    channels: Channels,
    bitrate_bps: i32,
    out_buf: [u8; 1275],
}

impl AudioEncoder {
    pub fn new() -> Result<Self, OpusError> {
        Self::with_config(Channels::Mono, 24_000)
    }

    pub fn with_config(channels: Channels, bitrate_bps: i32) -> Result<Self, OpusError> {
        let app = if channels == Channels::Stereo { Application::Audio } else { Application::Voip };
        let mut encoder = Encoder::new(SampleRate::Hz48000, channels, app)?;
        encoder.set_bitrate(audiopus::Bitrate::BitsPerSecond(bitrate_bps))?;
        encoder.set_vbr(true)?;
        encoder.set_inband_fec(true)?;
        encoder.set_packet_loss_perc(10)?;
        let _ = encoder.enable_dtx();
        Ok(Self { encoder, channels, bitrate_bps, out_buf: [0u8; 1275] })
    }

    pub fn set_bitrate(&mut self, bitrate_bps: i32) -> Result<(), OpusError> {
        self.encoder.set_bitrate(audiopus::Bitrate::BitsPerSecond(bitrate_bps))?;
        self.bitrate_bps = bitrate_bps;
        Ok(())
    }

    pub fn set_inband_fec(&mut self, enabled: bool) -> Result<(), OpusError> {
        self.encoder.set_inband_fec(enabled)
    }

    pub fn set_packet_loss_perc(&mut self, perc: u8) -> Result<(), OpusError> {
        self.encoder.set_packet_loss_perc(perc)
    }

    pub fn channels(&self) -> Channels {
        self.channels
    }

    pub fn bitrate_bps(&self) -> i32 {
        self.bitrate_bps
    }

    /// Zero-alloc encoding into a caller-supplied slice.
    #[inline]
    pub fn encode_to_slice(&mut self, pcm: &[i16], out: &mut [u8]) -> Result<usize, OpusError> {
        self.encoder.encode(pcm, out)
    }

    /// Encode a 20 ms frame of PCM16 samples (960 samples for mono, 1920 for stereo).
    pub fn encode(&mut self, pcm: &[i16]) -> Result<Vec<u8>, OpusError> {
        let len = self.encoder.encode(pcm, &mut self.out_buf)?;
        Ok(self.out_buf[..len].to_vec())
    }
}

/// Opus Audio Decoder with Packet Loss Concealment (PLC) and In-band Forward Error Correction (FEC).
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
        let decoder = Decoder::new(SampleRate::Hz48000, channels)?;
        let count = match channels {
            Channels::Stereo => OPUS_FRAME_SAMPLES * 2,
            _ => OPUS_FRAME_SAMPLES,
        };
        Ok(Self { decoder, channels, out_pcm: vec![0i16; count] })
    }

    pub fn channels(&self) -> Channels {
        self.channels
    }

    /// Decode an Opus packet into 20 ms of PCM16 samples without allocation.
    pub fn decode(&mut self, packet: &[u8]) -> Result<&[i16], OpusError> {
        let pkt = Packet::try_from(packet)?;
        let out = MutSignals::try_from(&mut self.out_pcm[..])?;
        let count = self.decoder.decode(Some(pkt), out, false)?;
        let ch_count = match self.channels {
            Channels::Stereo => 2,
            _ => 1,
        };
        Ok(&self.out_pcm[..count * ch_count])
    }

    /// Decode In-band Forward Error Correction (FEC) redundant data from the NEXT packet
    /// to recover a lost previous frame.
    pub fn decode_fec(&mut self, next_packet: &[u8]) -> Result<&[i16], OpusError> {
        let pkt = Packet::try_from(next_packet)?;
        let out = MutSignals::try_from(&mut self.out_pcm[..])?;
        let count = self.decoder.decode(Some(pkt), out, true)?;
        let ch_count = match self.channels {
            Channels::Stereo => 2,
            _ => 1,
        };
        Ok(&self.out_pcm[..count * ch_count])
    }

    /// Generate Packet Loss Concealment (PLC) audio when a packet was dropped in the network.
    pub fn decode_loss(&mut self) -> Result<&[i16], OpusError> {
        let out = MutSignals::try_from(&mut self.out_pcm[..])?;
        let count = self.decoder.decode(None, out, false)?;
        let ch_count = match self.channels {
            Channels::Stereo => 2,
            _ => 1,
        };
        Ok(&self.out_pcm[..count * ch_count])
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
            *sample = (t * 440.0 * 2.0 * std::f32::consts::PI).sin() as i16 * 10000;
        }

        let encoded = encoder.encode(&pcm).expect("encode");
        assert!(!encoded.is_empty(), "Opus payload should not be empty");
        assert!(
            encoded.len() < pcm.len() * 2,
            "Opus should compress PCM16 data"
        );

        let decoded = decoder.decode(&encoded).expect("decode");
        assert_eq!(
            decoded.len(),
            OPUS_FRAME_SAMPLES,
            "Decoded sample count must match frame size"
        );

        // Correlate decoded with original (Opus is lossy, so not identical)
        let energy: i64 = decoded.iter().map(|&s| (s as i64) * (s as i64)).sum();
        assert!(energy > 0, "Decoded audio must have non-zero energy");
    }

    #[test]
    fn test_opus_stereo_roundtrip_and_bitrate() {
        let mut encoder = AudioEncoder::with_config(Channels::Stereo, 64_000).expect("encoder init");
        assert_eq!(encoder.channels(), Channels::Stereo);
        assert_eq!(encoder.bitrate_bps(), 64_000);

        encoder.set_bitrate(96_000).expect("change bitrate");
        assert_eq!(encoder.bitrate_bps(), 96_000);

        let mut decoder = AudioDecoder::with_channels(Channels::Stereo).expect("decoder init");
        assert_eq!(decoder.channels(), Channels::Stereo);

        // Stereo frame: 640 samples (320 L, 320 R)
        let mut stereo_pcm = vec![0i16; OPUS_FRAME_SAMPLES * 2];
        for i in 0..OPUS_FRAME_SAMPLES {
            stereo_pcm[i * 2] = 5000; // Left
            stereo_pcm[i * 2 + 1] = -5000; // Right
        }

        let encoded = encoder.encode(&stereo_pcm).expect("encode stereo");
        let decoded = decoder.decode(&encoded).expect("decode stereo");
        assert_eq!(
            decoded.len(),
            OPUS_FRAME_SAMPLES * 2,
            "Decoded stereo frame must have 640 samples"
        );
    }

    #[test]
    fn test_opus_packet_loss_concealment() {
        let mut decoder = AudioDecoder::new().expect("decoder init");

        // First feed a valid packet to warm up the decoder state
        let mut encoder = AudioEncoder::new().expect("encoder init");
        let pcm = vec![3000i16; OPUS_FRAME_SAMPLES];
        let encoded = encoder.encode(&pcm).expect("encode");
        let _ = decoder.decode(&encoded).expect("decode");

        // Now simulate packet loss
        let plc_frame = decoder.decode_loss().expect("plc decode");
        assert_eq!(
            plc_frame.len(),
            OPUS_FRAME_SAMPLES,
            "PLC must synthesize exactly one frame duration"
        );
    }

    #[test]
    fn test_opus_encode_to_slice_and_fec_recovery() {
        let mut encoder = AudioEncoder::new().expect("encoder init");
        let mut decoder = AudioDecoder::new().expect("decoder init");

        let pcm = vec![1200i16; OPUS_FRAME_SAMPLES];
        let mut slice_buf = [0u8; 1275];
        let len = encoder.encode_to_slice(&pcm, &mut slice_buf).expect("encode slice");
        assert!(len > 0);

        // Feed packet 1
        let _ = decoder.decode(&slice_buf[..len]).expect("decode frame 1");

        // Encode frame 2 (with in-band FEC enabled by default)
        let pcm2 = vec![1500i16; OPUS_FRAME_SAMPLES];
        let len2 = encoder.encode_to_slice(&pcm2, &mut slice_buf).expect("encode slice 2");

        // Recover frame 1/concealment using packet 2's FEC
        let fec_frame = decoder.decode_fec(&slice_buf[..len2]).expect("decode fec");
        assert_eq!(fec_frame.len(), OPUS_FRAME_SAMPLES);
    }
}
