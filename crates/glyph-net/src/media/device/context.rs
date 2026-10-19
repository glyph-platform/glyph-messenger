use maudio::context::{Context, ContextBuilder, ContextOps, EnumerateControl};
use maudio::device::device_id::DeviceId;
use maudio::device::device_type::DeviceType;
use tracing::warn;

use crate::media::device::types::AudioDeviceInfo;

/// Create a new maudio context.
pub fn get_audio_context() -> Option<Context> {
    ContextBuilder::new().build().ok()
}

/// List all available audio input devices (microphones) with user-friendly names.
pub fn list_input_devices() -> Vec<AudioDeviceInfo> {
    let mut default_name: Option<String> = None;
    let mut devices = Vec::new();

    if let Some(ctx) = get_audio_context() {
        let _ = ctx.enumerate_devices(|dev_type, info| {
            if dev_type == DeviceType::Capture {
                let name = info.name().to_string();
                if info.is_default() && default_name.is_none() {
                    default_name = Some(name.clone());
                }
                // Avoid duplicate device entries
                if !devices.iter().any(|d: &AudioDeviceInfo| d.id == name) {
                    devices.push(AudioDeviceInfo { id: name.clone(), name });
                }
            }
            EnumerateControl::Continue
        });
    }

    let default_label = match default_name {
        Some(def) => format!("По умолчанию ({def})"),
        None => "По умолчанию (системное)".to_string(),
    };

    let mut result = vec![AudioDeviceInfo { id: "default".to_string(), name: default_label }];
    result.extend(devices);
    result
}

/// List all available audio output devices (speakers / headphones) with user-friendly names.
pub fn list_output_devices() -> Vec<AudioDeviceInfo> {
    let mut default_name: Option<String> = None;
    let mut devices = Vec::new();

    if let Some(ctx) = get_audio_context() {
        let _ = ctx.enumerate_devices(|dev_type, info| {
            if dev_type == DeviceType::Playback {
                let name = info.name().to_string();
                if info.is_default() && default_name.is_none() {
                    default_name = Some(name.clone());
                }
                // Avoid duplicate device entries
                if !devices.iter().any(|d: &AudioDeviceInfo| d.id == name) {
                    devices.push(AudioDeviceInfo { id: name.clone(), name });
                }
            }
            EnumerateControl::Continue
        });
    }

    let default_label = match default_name {
        Some(def) => format!("По умолчанию ({def})"),
        None => "По умолчанию (системное)".to_string(),
    };

    let mut result = vec![AudioDeviceInfo { id: "default".to_string(), name: default_label }];
    result.extend(devices);
    result
}

/// Find a capture device ID matching the given display name.
/// Returns None if the device name is None, "default", or not found.
pub fn find_input_device(name: Option<&str>) -> Option<DeviceId> {
    let target = match name {
        Some(n) if n != "default" && !n.is_empty() => n,
        _ => return None,
    };
    let ctx = get_audio_context()?;
    let mut found_id = None;
    let _ = ctx.enumerate_devices(|dev_type, info| {
        if dev_type == DeviceType::Capture && info.name() == target {
            found_id = Some(info.id());
            return EnumerateControl::Stop;
        }
        EnumerateControl::Continue
    });
    if found_id.is_none() {
        warn!(target_device = %target, "Audio capture device not found by name");
    }
    found_id
}

/// Find a playback device ID matching the given display name.
/// Returns None if the device name is None, "default", or not found.
pub fn find_output_device(name: Option<&str>) -> Option<DeviceId> {
    let target = match name {
        Some(n) if n != "default" && !n.is_empty() => n,
        _ => return None,
    };
    let ctx = get_audio_context()?;
    let mut found_id = None;
    let _ = ctx.enumerate_devices(|dev_type, info| {
        if dev_type == DeviceType::Playback && info.name() == target {
            found_id = Some(info.id());
            return EnumerateControl::Stop;
        }
        EnumerateControl::Continue
    });
    if found_id.is_none() {
        warn!(target_device = %target, "Audio playback device not found by name");
    }
    found_id
}
