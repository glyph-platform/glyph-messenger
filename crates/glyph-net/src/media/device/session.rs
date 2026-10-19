use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender};
use std::time::Duration;

use maudio::audio::sample_rate::SampleRate;
use maudio::device::DeviceOps;
use maudio::device::device_builder::{DeviceBuilder, DeviceBuilderOps};
use parking_lot::Mutex;
use ringbuf::HeapRb;
use ringbuf::traits::{Consumer, Producer, Split};
use tracing::{debug, warn};

use crate::error::{NetError, Result};
use crate::media::device::context::{find_input_device, find_output_device};

const CALL_FRAME_SAMPLES: usize = 320; // 20ms at 16000 Hz

/// Runs real-time microphone capture and speaker playback for an active voice call.
pub fn run_audio_session(
    stop: Arc<AtomicBool>,
    muted: Arc<AtomicBool>,
    in_device: Option<String>,
    out_device: Option<String>,
    channels: u16,
    cap_tx: SyncSender<Vec<i16>>,
    play_rx: Receiver<Vec<i16>>,
) -> Result<()> {
    let channels = channels.clamp(1, 2);
    let frame_samples = CALL_FRAME_SAMPLES * (channels as usize);

    // 1. Setup Input (Microphone) Stream
    let mut in_builder = DeviceBuilder::capture();
    let mut in_builder = in_builder.i16();
    in_builder
        .sample_rate(SampleRate::Sr16000)
        .capture_channels(channels as u32)
        .period_size_frames(CALL_FRAME_SAMPLES as u32);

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
    let cap_tx_in = cap_tx.clone();
    let mut in_acc: Vec<i16> = Vec::with_capacity(frame_samples * 2);

    let capture_device = in_builder.with_callback(move |_cb_dev, input: &[i16]| {
        if stop_in.load(Ordering::Relaxed) || muted_in.load(Ordering::Relaxed) {
            return;
        }

        in_acc.extend_from_slice(input);
        while in_acc.len() >= frame_samples {
            let frame: Vec<i16> = in_acc.drain(..frame_samples).collect();
            let _ = cap_tx_in.try_send(frame);
        }
    });

    let mut capture_dev = match capture_device {
        Ok(mut dev) => {
            if let Err(err) = dev.device_start() {
                warn!(%err, "failed to start audio input device");
                None
            } else {
                debug!("audio input stream started at 16000 Hz");
                Some(dev)
            }
        }
        Err(err) => {
            warn!(%err, "failed to initialize audio input stream");
            None
        }
    };

    // 2. Setup Output (Speaker) Stream
    let mut out_builder = DeviceBuilder::playback();
    let mut out_builder = out_builder.i16();
    out_builder
        .sample_rate(SampleRate::Sr16000)
        .playback_channels(channels as u32)
        .period_size_frames(CALL_FRAME_SAMPLES as u32);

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

    // Playback lock-free ring buffer: 16000 * 0.5s * channels
    let rb = HeapRb::<i16>::new(8000 * (channels as usize));
    let (prod, cons) = rb.split();
    let prod = Arc::new(Mutex::new(prod));
    let cons = Arc::new(Mutex::new(cons));

    let stop_out = stop.clone();
    let cons_out = cons.clone();

    let playback_device = out_builder.with_callback(move |_cb_dev, output: &mut [i16]| {
        if stop_out.load(Ordering::Relaxed) {
            output.fill(0);
            return;
        }

        let mut c = cons_out.lock();
        let read = c.pop_slice(output);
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
                debug!("audio output stream started at 16000 Hz");
                Some(dev)
            }
        }
        Err(err) => {
            warn!(%err, "failed to initialize audio output stream");
            None
        }
    };

    if capture_dev.is_none() && playback_dev.is_none() {
        return Err(NetError::Other(
            "both audio input and output streams failed to initialize".into(),
        ));
    }

    // 3. Audio pump loop
    let mut check_counter = 0usize;
    while !stop.load(Ordering::Relaxed) {
        check_counter = check_counter.wrapping_add(1);
        if check_counter % 25 == 0 {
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

        match play_rx.recv_timeout(Duration::from_millis(20)) {
            Ok(pcm_frame) => {
                let mut p = prod.lock();
                let _ = p.push_slice(&pcm_frame);
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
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
