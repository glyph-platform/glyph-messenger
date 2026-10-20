#[cfg(not(target_os = "windows"))]
use std::sync::Arc;
#[cfg(not(target_os = "windows"))]
use std::sync::atomic::{AtomicBool, Ordering};

#[cfg(not(target_os = "windows"))]
use maudio::audio::sample_rate::SampleRate;
#[cfg(not(target_os = "windows"))]
use maudio::context::{ContextBuilder, ContextOps, EnumerateControl};
#[cfg(not(target_os = "windows"))]
use maudio::device::DeviceOps;
#[cfg(not(target_os = "windows"))]
use maudio::device::device_builder::{DeviceBuilder, DeviceBuilderOps};
#[cfg(not(target_os = "windows"))]
use maudio::device::device_id::DeviceId;
#[cfg(not(target_os = "windows"))]
use maudio::device::device_type::DeviceType;

use crate::device::traits::{AudioBackend, AudioStream, StreamConfig};
use crate::device::types::AudioDeviceInfo;
use crate::error::{MediaError, Result};

#[derive(Default, Clone)]
pub struct MaudioBackend;

impl MaudioBackend {
    pub fn new() -> Self {
        Self
    }
}

#[cfg(not(target_os = "windows"))]
struct MaudioStream {
    device: maudio::device::Device<f32>,
    active: Arc<AtomicBool>,
}

#[cfg(not(target_os = "windows"))]
impl AudioStream for MaudioStream {
    fn is_active(&self) -> bool {
        self.active.load(Ordering::Relaxed) && self.device.is_started()
    }

    fn stop(&mut self) -> Result<()> {
        self.active.store(false, Ordering::Relaxed);
        let _ = self.device.device_stop();
        Ok(())
    }
}

#[cfg(not(target_os = "windows"))]
impl Drop for MaudioStream {
    fn drop(&mut self) {
        let _ = self.stop();
    }
}

#[cfg(not(target_os = "windows"))]
fn find_device_id(dev_type: DeviceType, name: Option<&str>) -> Option<DeviceId> {
    let target = match name {
        Some(n) if n != "default" && !n.is_empty() => n,
        _ => return None,
    };
    let ctx = ContextBuilder::new().build().ok()?;
    let mut found = None;
    let _ = ctx.enumerate_devices(|t, info| {
        if t == dev_type && info.name() == target {
            found = Some(info.id());
            return EnumerateControl::Stop;
        }
        EnumerateControl::Continue
    });
    found
}

impl AudioBackend for MaudioBackend {
    fn name(&self) -> &'static str {
        "miniaudio fallback (Cross-Platform)"
    }

    fn list_input_devices(&self) -> Result<Vec<AudioDeviceInfo>> {
        #[cfg(not(target_os = "windows"))]
        {
            let mut default_name: Option<String> = None;
            let mut devices = Vec::new();
            if let Ok(ctx) = ContextBuilder::new().build() {
                let _ = ctx.enumerate_devices(|dev_type, info| {
                    if dev_type == DeviceType::Capture {
                        let name = info.name().to_string();
                        if info.is_default() && default_name.is_none() {
                            default_name = Some(name.clone());
                        }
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
            let mut result =
                vec![AudioDeviceInfo { id: "default".to_string(), name: default_label }];
            result.extend(devices);
            Ok(result)
        }
        #[cfg(target_os = "windows")]
        {
            Ok(Vec::new())
        }
    }

    fn list_output_devices(&self) -> Result<Vec<AudioDeviceInfo>> {
        #[cfg(not(target_os = "windows"))]
        {
            let mut default_name: Option<String> = None;
            let mut devices = Vec::new();
            if let Ok(ctx) = ContextBuilder::new().build() {
                let _ = ctx.enumerate_devices(|dev_type, info| {
                    if dev_type == DeviceType::Playback {
                        let name = info.name().to_string();
                        if info.is_default() && default_name.is_none() {
                            default_name = Some(name.clone());
                        }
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
            let mut result =
                vec![AudioDeviceInfo { id: "default".to_string(), name: default_label }];
            result.extend(devices);
            Ok(result)
        }
        #[cfg(target_os = "windows")]
        {
            Ok(Vec::new())
        }
    }

    fn create_capture_stream(
        &self,
        config: StreamConfig,
        callback: Box<dyn FnMut(&[f32]) + Send + 'static>,
    ) -> Result<Box<dyn AudioStream>> {
        #[cfg(not(target_os = "windows"))]
        {
            let mut callback = callback;
            let mut builder = DeviceBuilder::capture();
            let mut builder = builder.f32();
            builder.sample_rate(SampleRate::Sr48000).capture_channels(config.channels as u32);

            if let Some(dev_id) = find_device_id(DeviceType::Capture, config.device_name.as_deref())
            {
                builder.capture_device_id(&dev_id);
            }

            let active = Arc::new(AtomicBool::new(true));
            let active_cb = active.clone();

            let mut device = builder
                .with_callback(move |_cb_dev, input: &[f32]| {
                    if !active_cb.load(Ordering::Relaxed) {
                        return;
                    }
                    callback(input);
                })
                .map_err(|e| MediaError::Other(e.to_string()))?;

            device.device_start().map_err(|e| MediaError::Other(e.to_string()))?;
            Ok(Box::new(MaudioStream { device, active }))
        }
        #[cfg(target_os = "windows")]
        {
            let _ = (config, callback);
            Err(MediaError::Other("MaudioBackend is disabled on Windows".into()))
        }
    }

    fn create_playback_stream(
        &self,
        config: StreamConfig,
        callback: Box<dyn FnMut(&mut [f32]) + Send + 'static>,
    ) -> Result<Box<dyn AudioStream>> {
        #[cfg(not(target_os = "windows"))]
        {
            let mut callback = callback;
            let mut builder = DeviceBuilder::playback();
            let mut builder = builder.f32();
            builder.sample_rate(SampleRate::Sr48000).playback_channels(config.channels as u32);

            if let Some(dev_id) =
                find_device_id(DeviceType::Playback, config.device_name.as_deref())
            {
                builder.playback_device_id(&dev_id);
            }

            let active = Arc::new(AtomicBool::new(true));
            let active_cb = active.clone();

            let mut device = builder
                .with_callback(move |_cb_dev, output: &mut [f32]| {
                    if !active_cb.load(Ordering::Relaxed) {
                        output.fill(0.0);
                        return;
                    }
                    callback(output);
                })
                .map_err(|e| MediaError::Other(e.to_string()))?;

            device.device_start().map_err(|e| MediaError::Other(e.to_string()))?;
            Ok(Box::new(MaudioStream { device, active }))
        }
        #[cfg(target_os = "windows")]
        {
            let _ = (config, callback);
            Err(MediaError::Other("MaudioBackend is disabled on Windows".into()))
        }
    }
}
