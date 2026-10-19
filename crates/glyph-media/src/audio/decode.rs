use crate::error::{MediaError, Result};
use crate::video::ensure_ffmpeg_init;

/// Decodes an open FFmpeg audio input context to normalized `f32` PCM audio samples.
fn decode_audio_context(
    mut ictx: ffmpeg_next::format::context::Input,
    target_sample_rate: u32,
    target_channels: u16,
) -> Result<Vec<f32>> {
    let input_stream = ictx
        .streams()
        .best(ffmpeg_next::media::Type::Audio)
        .ok_or_else(|| MediaError::Other("no audio stream found in file".into()))?;

    let stream_index = input_stream.index();

    let context_decoder =
        ffmpeg_next::codec::context::Context::from_parameters(input_stream.parameters())
            .map_err(|e| MediaError::Other(format!("failed to create decoder context: {e}")))?;
    let mut decoder = context_decoder
        .decoder()
        .audio()
        .map_err(|e| MediaError::Other(format!("failed to open audio decoder: {e}")))?;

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
     -> Result<()> {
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
            .map_err(|e| MediaError::Other(format!("failed to create audio resampler: {e}")))?;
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

/// Decodes any audio file (MP3, OGG, FLAC, WAV, AAC, Opus, etc.) using FFmpeg
/// and resamples it to the requested sample rate and channel count.
/// Returns normalized `f32` PCM audio samples.
pub fn decode_audio_file<P: AsRef<std::path::Path>>(
    path: P,
    target_sample_rate: u32,
    target_channels: u16,
) -> Result<Vec<f32>> {
    ensure_ffmpeg_init();
    let ictx = ffmpeg_next::format::input(&path).map_err(|e| {
        MediaError::Other(format!("failed to open audio file {:?}: {e}", path.as_ref()))
    })?;
    decode_audio_context(ictx, target_sample_rate, target_channels)
}

/// Decodes in-memory audio bytes (MP3, OGG, WAV, etc.) in RAM using FFmpeg StreamIo without disk I/O.
pub fn decode_audio_bytes(
    bytes: &[u8],
    target_sample_rate: u32,
    target_channels: u16,
) -> Result<Vec<f32>> {
    ensure_ffmpeg_init();
    let cursor = std::io::Cursor::new(bytes.to_vec());
    let stream_io = ffmpeg_next::format::context::StreamIo::from_read_seek(cursor)
        .map_err(|e| MediaError::Other(format!("failed to create in-memory StreamIo: {e}")))?;
    let ictx = ffmpeg_next::format::input_from_stream(stream_io, None, None)
        .map_err(|e| MediaError::Other(format!("failed to open in-memory audio stream: {e}")))?;
    decode_audio_context(ictx, target_sample_rate, target_channels)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_ffmpeg_decode_audio_bytes() {
        // Minimal valid 44-byte WAV header + small PCM silence
        let mut wav = Vec::new();
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&(36u32 + 1600).to_le_bytes());
        wav.extend_from_slice(b"WAVEfmt ");
        wav.extend_from_slice(&16u32.to_le_bytes()); // subchunk size
        wav.extend_from_slice(&1u16.to_le_bytes());  // PCM
        wav.extend_from_slice(&1u16.to_le_bytes());  // 1 channel
        wav.extend_from_slice(&16000u32.to_le_bytes()); // 16kHz
        wav.extend_from_slice(&32000u32.to_le_bytes()); // byte rate
        wav.extend_from_slice(&2u16.to_le_bytes());  // block align
        wav.extend_from_slice(&16u16.to_le_bytes()); // bits per sample
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&1600u32.to_le_bytes()); // 800 samples = 50ms
        wav.extend(vec![0u8; 1600]);

        let decoded = decode_audio_bytes(&wav, 48000, 1).expect("decode wav bytes");
        assert!(!decoded.is_empty(), "Decoded samples should not be empty");
    }
}
