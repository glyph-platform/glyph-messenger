pub mod capture;
pub mod com;
pub mod devices;
pub mod format;
pub mod playback;

use crate::device::traits::{AudioBackend, AudioStream, StreamConfig};
use crate::device::types::AudioDeviceInfo;
use crate::error::Result;
use windows::Win32::Media::Audio::{eCapture, eRender};

pub use capture::WasapiCaptureStream;
pub use playback::WasapiPlaybackStream;

#[derive(Default, Clone)]
pub struct WasapiBackend;

impl WasapiBackend {
    pub fn new() -> Self {
        Self
    }
}

impl AudioBackend for WasapiBackend {
    fn name(&self) -> &'static str {
        "WASAPI (Windows Audio Session API)"
    }

    fn list_input_devices(&self) -> Result<Vec<AudioDeviceInfo>> {
        devices::list_wasapi_devices(eCapture)
    }

    fn list_output_devices(&self) -> Result<Vec<AudioDeviceInfo>> {
        devices::list_wasapi_devices(eRender)
    }

    fn create_capture_stream(
        &self,
        config: StreamConfig,
        callback: Box<dyn FnMut(&[f32]) + Send + 'static>,
    ) -> Result<Box<dyn AudioStream>> {
        let stream = WasapiCaptureStream::new(config, callback)?;
        Ok(Box::new(stream))
    }

    fn create_system_audio_capture_stream(
        &self,
        config: StreamConfig,
        callback: Box<dyn FnMut(&[f32]) + Send + 'static>,
    ) -> Result<Box<dyn AudioStream>> {
        let stream = WasapiCaptureStream::new_loopback(config, callback)?;
        Ok(Box::new(stream))
    }

    fn create_playback_stream(
        &self,
        config: StreamConfig,
        callback: Box<dyn FnMut(&mut [f32]) + Send + 'static>,
    ) -> Result<Box<dyn AudioStream>> {
        let stream = WasapiPlaybackStream::new(config, callback)?;
        Ok(Box::new(stream))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_wasapi_backend_basics() {
        let backend = WasapiBackend::new();
        let inputs = backend.list_input_devices();
        assert!(inputs.is_ok());
        let outputs = backend.list_output_devices();
        assert!(outputs.is_ok());
    }
}
