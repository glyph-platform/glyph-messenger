use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use maudio::audio::performance::PerformanceProfile;
use maudio::audio::sample_rate::SampleRate;
use maudio::device::DeviceOps;
use maudio::device::device_builder::{DeviceBuilder, DeviceBuilderOps};
pub use ringbuf::traits::{Consumer, Producer, Split};
pub use ringbuf::{HeapCons, HeapProd, HeapRb};
use tracing::{debug, warn};

use crate::device::context::{find_input_device, find_output_device};
use crate::error::{MediaError, Result};

pub const CALL_SAMPLE_RATE: u32 = 48_000;
pub const CALL_FRAME_SAMPLES: usize = 960; // 20ms at 48000 Hz

pub type AudioRingBuffer = (HeapProd<i16>, HeapCons<i16>);
pub type CallAudioBuffers = (AudioRingBuffer, AudioRingBuffer);

/// Creates pre-allocated SPSC lock-free ring buffers for microphone capture and speaker playback.
pub fn create_call_audio_buffers(
    channels: u16,
) -> CallAudioBuffers {
    let channels = channels.clamp(1, 2) as usize;
    // Bounded capacity: 8 frames (~160ms) to ensure low latency and prevent memory bloat
    let capacity = CALL_FRAME_SAMPLES * channels * 8;
    let cap_rb = HeapRb::<i16>::new(capacity);
    let play_rb = HeapRb::<i16>::new(capacity);
    (cap_rb.split(), play_rb.split())
}

/// Runs real-time microphone capture and speaker playback for an active voice call.
/// Guarantees lock-free and zero-allocation execution inside hardware callbacks.
pub fn run_audio_session(
    stop: Arc<AtomicBool>,
    muted: Arc<AtomicBool>,
    in_device: Option<String>,
    out_device: Option<String>,
    channels: u16,
    mut cap_prod: HeapProd<i16>,
    mut play_cons: HeapCons<i16>,
) -> Result<()> {
    let channels = channels.clamp(1, 2);

    // 1. Setup Input (Microphone) Stream with low-latency profile
    let mut in_builder = DeviceBuilder::capture();
    let mut in_builder = in_builder.i16();
    in_builder
        .sample_rate(SampleRate::Sr48000)
        .capture_channels(channels as u32)
        .period_size_frames(CALL_FRAME_SAMPLES as u32)
        .performance_profile(PerformanceProfile::LowLatency);

    if let Some(ref dev_name) = in_device
        && dev_name != "default"
        && !dev_name.is_empty()
    {
        if let Some(dev_id) = find_input_device(Some(dev_name)) {
            in_builder.capture_device_id(&dev_id);
        } else {
            warn!(requested_device = %dev_name, "Audio input device not found, falling back to system default");
        }
    }

    let stop_in = stop.clone();
    let muted_in = muted.clone();

    // Lock-free, zero-allocation capture callback
    let capture_device = in_builder.with_callback(move |_cb_dev, input: &[i16]| {
        if stop_in.load(Ordering::Relaxed) || muted_in.load(Ordering::Relaxed) {
            return;
        }
        let _ = cap_prod.push_slice(input);
    });

    let mut capture_dev = match capture_device {
        Ok(mut dev) => {
            if let Err(err) = dev.device_start() {
                warn!(%err, "failed to start audio input device");
                None
            } else {
                debug!("audio input stream started at 48000 Hz");
                Some(dev)
            }
        }
        Err(err) => {
            warn!(%err, "failed to initialize audio input stream");
            None
        }
    };

    // 2. Setup Output (Speaker) Stream with low-latency profile
    let mut out_builder = DeviceBuilder::playback();
    let mut out_builder = out_builder.i16();
    out_builder
        .sample_rate(SampleRate::Sr48000)
        .playback_channels(channels as u32)
        .period_size_frames(CALL_FRAME_SAMPLES as u32)
        .performance_profile(PerformanceProfile::LowLatency);

    if let Some(ref dev_name) = out_device
        && dev_name != "default"
        && !dev_name.is_empty()
    {
        if let Some(dev_id) = find_output_device(Some(dev_name)) {
            out_builder.playback_device_id(&dev_id);
        } else {
            warn!(requested_device = %dev_name, "Audio output device not found, falling back to system default");
        }
    }

    let stop_out = stop.clone();

    // Lock-free, zero-allocation playback callback
    let playback_device = out_builder.with_callback(move |_cb_dev, output: &mut [i16]| {
        if stop_out.load(Ordering::Relaxed) {
            output.fill(0);
            return;
        }

        let read = play_cons.pop_slice(output);
        if read < output.len() {
            output[read..].fill(0);
        }
    });

    let mut playback_dev = match playback_device {
        Ok(mut dev) => {
            if let Err(err) = dev.device_start() {
                warn!(%err, "failed to start audio output device");
                None
            } else {
                debug!("audio output stream started at 48000 Hz");
                Some(dev)
            }
        }
        Err(err) => {
            warn!(%err, "failed to initialize audio output stream");
            None
        }
    };

    if capture_dev.is_none() && playback_dev.is_none() {
        return Err(MediaError::Other(
            "both audio input and output streams failed to initialize".into(),
        ));
    }

    // 3. Monitor stream health while active
    let mut check_counter = 0usize;
    while !stop.load(Ordering::Relaxed) {
        std::thread::sleep(Duration::from_millis(50));
        check_counter = check_counter.wrapping_add(1);
        if check_counter.is_multiple_of(10) {
            // Check stream health every ~500ms
            if let Some(ref dev) = capture_dev {
                if dev.data_callback_panicked() {
                    warn!("Audio capture callback panicked during call session");
                    break;
                }
                if !dev.is_started() {
                    warn!("Audio capture device stopped unexpectedly (is_started = false)");
                    break;
                }
            }
            if let Some(ref dev) = playback_dev {
                if dev.data_callback_panicked() {
                    warn!("Audio playback callback panicked during call session");
                    break;
                }
                if !dev.is_started() {
                    warn!("Audio playback device stopped unexpectedly (is_started = false)");
                    break;
                }
            }
        }
    }

    if let Some(ref mut dev) = capture_dev {
        let _ = dev.device_stop();
    }
    if let Some(ref mut dev) = playback_dev {
        let _ = dev.device_stop();
    }

    Ok(())
}
