pub mod maudio;
#[cfg(target_os = "windows")]
pub mod wasapi;

#[cfg(target_os = "windows")]
pub use wasapi::WasapiBackend as DefaultAudioBackend;

#[cfg(not(target_os = "windows"))]
pub use maudio::MaudioBackend as DefaultAudioBackend;

use std::sync::Arc;
use crate::device::traits::AudioBackend;

/// Returns an instance of the current platform's default audio backend.
pub fn default_backend() -> Arc<dyn AudioBackend> {
    Arc::new(DefaultAudioBackend::new())
}
