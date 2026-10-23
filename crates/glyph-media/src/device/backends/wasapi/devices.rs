use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::*;

use crate::device::backends::wasapi::com::ComGuard;
use crate::device::types::AudioDeviceInfo;
use crate::error::{MediaError, Result};
use tracing::{debug, warn};

pub fn get_device_volume_info(device: &IMMDevice) -> (bool, f32) {
    unsafe {
        if let Ok(vol) = device.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None) {
            let muted = vol.GetMute().map(|b| b.as_bool()).unwrap_or(false);
            let level = vol.GetMasterVolumeLevelScalar().unwrap_or(1.0);
            (muted, level)
        } else {
            (false, 1.0)
        }
    }
}

pub fn get_device_friendly_name(device: &IMMDevice) -> String {
    unsafe {
        if let Ok(store) = device.OpenPropertyStore(STGM_READ) {
            if let Ok(prop) = store.GetValue(&PKEY_Device_FriendlyName) {
                let name = prop.to_string();
                if !name.is_empty() {
                    return name;
                }
            }
        }
    }
    "Неизвестное аудиоустройство".to_string()
}

pub fn get_device_id(device: &IMMDevice) -> String {
    unsafe {
        if let Ok(pwstr) = device.GetId() {
            let s = pwstr.to_string().unwrap_or_default();
            CoTaskMemFree(Some(pwstr.as_ptr() as _));
            s
        } else {
            String::new()
        }
    }
}

/// Enumerate endpoints for the specified data flow (`eCapture` for mic, `eRender` for speaker).
pub fn list_wasapi_devices(data_flow: EDataFlow) -> Result<Vec<AudioDeviceInfo>> {
    let _com = ComGuard::new()?;
    unsafe {
        let enumerator: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).map_err(|e| {
                MediaError::Other(format!("Failed to create MMDeviceEnumerator: {e}"))
            })?;

        // Find default device using eCommunications first (headset priority), then fallback to eConsole
        let default_dev = enumerator
            .GetDefaultAudioEndpoint(data_flow, eCommunications)
            .or_else(|_| enumerator.GetDefaultAudioEndpoint(data_flow, eConsole))
            .ok();

        let default_name = default_dev.as_ref().map(get_device_friendly_name);

        let collection = enumerator
            .EnumAudioEndpoints(data_flow, DEVICE_STATE_ACTIVE)
            .map_err(|e| MediaError::Other(format!("Failed to enumerate WASAPI endpoints: {e}")))?;

        let count = collection.GetCount().unwrap_or(0);
        let mut devices = Vec::new();

        for i in 0..count {
            if let Ok(device) = collection.Item(i) {
                let name = get_device_friendly_name(&device);
                let id = get_device_id(&device);
                let stable_id = if id.is_empty() { name.clone() } else { id };
                if !devices.iter().any(|d: &AudioDeviceInfo| d.id.eq_ignore_ascii_case(&stable_id))
                {
                    devices.push(AudioDeviceInfo { id: stable_id, name });
                }
            }
        }

        let default_label = match default_name {
            Some(def) if !def.is_empty() => format!("По умолчанию ({def})"),
            _ => "По умолчанию (системное)".to_string(),
        };

        let mut result = vec![AudioDeviceInfo { id: "default".to_string(), name: default_label }];
        result.extend(devices);
        Ok(result)
    }
}

/// Find an `IMMDevice` matching the given name or default.
/// If `device_name` is None or "default", prioritizes `eCommunications` role, with fallback to `eConsole`.
pub fn find_wasapi_device(data_flow: EDataFlow, device_name: Option<&str>) -> Result<IMMDevice> {
    unsafe {
        let enumerator: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).map_err(|e| {
                MediaError::Other(format!("Failed to create MMDeviceEnumerator: {e}"))
            })?;

        let target = device_name.map(|s| s.trim()).filter(|s| !s.is_empty() && *s != "default");

        if let Some(target_name) = target {
            if let Ok(collection) = enumerator.EnumAudioEndpoints(data_flow, DEVICE_STATE_ACTIVE) {
                let count = collection.GetCount().unwrap_or(0);
                // Prefer the stable endpoint ID. Keep friendly-name matching as a
                // compatibility path for settings saved by older versions.
                for i in 0..count {
                    if let Ok(device) = collection.Item(i) {
                        if get_device_id(&device).eq_ignore_ascii_case(target_name) {
                            debug!(target = %target_name, "found matching WASAPI endpoint ID");
                            return Ok(device);
                        }
                    }
                }
                for i in 0..count {
                    if let Ok(device) = collection.Item(i) {
                        let name = get_device_friendly_name(&device);
                        if name.eq_ignore_ascii_case(target_name) {
                            debug!(target = %target_name, "found legacy friendly-name WASAPI audio device");
                            return Ok(device);
                        }
                    }
                }
            }
            warn!(requested = %target_name, "Audio endpoint not found, falling back to eCommunications default");
        }

        // Default: try eCommunications first (voip headset), then eConsole (multimedia)
        enumerator
            .GetDefaultAudioEndpoint(data_flow, eCommunications)
            .or_else(|_| enumerator.GetDefaultAudioEndpoint(data_flow, eConsole))
            .map_err(|e| {
                MediaError::Other(format!("No active default WASAPI audio device found: {e}"))
            })
    }
}
