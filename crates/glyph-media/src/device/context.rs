use crate::device::backends::default_backend;
use crate::device::types::AudioDeviceInfo;

/// List all available audio input devices (microphones) with user-friendly names.
pub fn list_input_devices() -> Vec<AudioDeviceInfo> {
    default_backend()
        .list_input_devices()
        .unwrap_or_else(|_| vec![AudioDeviceInfo {
            id: "default".to_string(),
            name: "По умолчанию (системное)".to_string(),
        }])
}

/// List all available audio output devices (speakers / headphones) with user-friendly names.
pub fn list_output_devices() -> Vec<AudioDeviceInfo> {
    default_backend()
        .list_output_devices()
        .unwrap_or_else(|_| vec![AudioDeviceInfo {
            id: "default".to_string(),
            name: "По умолчанию (системное)".to_string(),
        }])
}

/// Find an input device by id.
pub fn find_input_device(id: &str) -> Option<AudioDeviceInfo> {
    list_input_devices().into_iter().find(|d| d.id == id)
}

/// Find an output device by id.
pub fn find_output_device(id: &str) -> Option<AudioDeviceInfo> {
    list_output_devices().into_iter().find(|d| d.id == id)
}
