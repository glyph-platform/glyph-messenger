use crate::device::types::AudioDeviceInfo;
use crate::error::{MediaError, Result};

/// Configuration for creating an audio capture or playback stream.
#[derive(Clone, Debug)]
pub struct StreamConfig {
    /// Friendly name or unique ID of the target device.
    /// If `None` or `"default"`, the backend automatically selects the system's default communication device.
    pub device_name: Option<String>,
    /// Sample rate in Hertz (standard: 48,000 Hz).
    pub sample_rate: u32,
    /// Number of audio channels (1 for Mono, 2 for Stereo).
    pub channels: u16,
    /// Target period buffer size in frames (e.g. 480 or 960 frames).
    pub period_frames: Option<u32>,
}

impl Default for StreamConfig {
    fn default() -> Self {
        Self { device_name: None, sample_rate: 48_000, channels: 1, period_frames: None }
    }
}

/// A running hardware audio stream (either capture or playback).
pub trait AudioStream: Send + 'static {
    /// Returns `true` if the stream is running without hardware errors.
    fn is_active(&self) -> bool;
    /// Explicitly request the stream to stop and release hardware resources.
    fn stop(&mut self) -> Result<()>;
}

/// Pluggable audio backend contract for device enumeration and streaming.
pub trait AudioBackend: Send + Sync + 'static {
    /// Display name of the backend engine (e.g., "WASAPI (Native)", "miniaudio", "PipeWire").
    fn name(&self) -> &'static str;

    /// List all available audio input endpoints (microphones).
    fn list_input_devices(&self) -> Result<Vec<AudioDeviceInfo>>;

    /// List all available audio output endpoints (speakers, headphones).
    fn list_output_devices(&self) -> Result<Vec<AudioDeviceInfo>>;

    /// Create and start an asynchronous low-latency audio capture stream.
    /// The callback receives contiguous slices of interleaved f32 PCM audio.
    fn create_capture_stream(
        &self,
        config: StreamConfig,
        callback: Box<dyn FnMut(&[f32]) + Send + 'static>,
    ) -> Result<Box<dyn AudioStream>>;

    /// Captures the output mix through a platform loopback source, when the backend supports it.
    fn create_system_audio_capture_stream(
        &self,
        _config: StreamConfig,
        _callback: Box<dyn FnMut(&[f32]) + Send + 'static>,
    ) -> Result<Box<dyn AudioStream>> {
        Err(MediaError::Other("system audio capture is not supported by this backend".into()))
    }

    /// Create and start an asynchronous low-latency audio playback stream.
    /// The callback must fill the provided buffer with interleaved f32 PCM audio.
    fn create_playback_stream(
        &self,
        config: StreamConfig,
        callback: Box<dyn FnMut(&mut [f32]) + Send + 'static>,
    ) -> Result<Box<dyn AudioStream>>;
}
