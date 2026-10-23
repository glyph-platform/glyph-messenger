//! Media subsystem for Glyph: audio processing, video, codecs, and devices.

pub mod audio;
pub mod device;
pub mod error;
pub mod jitter;
pub mod screen;
pub mod shared_playback;
pub mod video;

pub use audio::{
    AudioDecoder, AudioEncoder, AudioFilterProcessor, Channels, FfmpegAudioGraph,
    OPUS_FRAME_SAMPLES, OPUS_SAMPLE_RATE, VoiceHighPassFilter, calculate_rms_level,
    decode_audio_bytes, decode_audio_file,
};
pub use device::{
    AudioDeviceInfo, AudioRingBuffer, CALL_FRAME_SAMPLES, CALL_SAMPLE_RATE, CallAudioBuffers,
    CallAudioBuffersWithSystem, Consumer, HeapCons, HeapProd, MicCaptureDiagnostics, Producer,
    check_mic_capture, create_call_audio_buffers, create_call_audio_buffers_with_system_audio,
    find_input_device, find_output_device, format_audio_stream_error, generate_test_chime,
    list_input_devices, list_output_devices, play_audio_bytes, play_audio_file,
    play_decoded_samples, play_test_sound, run_audio_session, run_audio_session_with_system_audio,
    start_mic_test,
};
pub use error::{MediaError, Result};
pub use jitter::{JitterBuffer, JitterOutput};
pub use rusty_opus;
pub use screen::ScreenCaptureSource;
pub use shared_playback::SharedMediaPlayer;
pub use video::{
    Av1Decoder, Av1Encoder, CameraSource, DecodedVideoFrame, EncodedVideoPacket, H264Decoder,
    H264Encoder, ScreenCameraPosition, VideoDecoder, VideoEncoder, VideoSourceType,
    composite_camera_overlay, detect_hardware_encoder_name, ensure_ffmpeg_init,
    spawn_video_pipeline,
};
