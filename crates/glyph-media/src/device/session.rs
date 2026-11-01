use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

pub use ringbuf::traits::{Consumer, Producer, Split};
pub use ringbuf::{HeapCons, HeapProd, HeapRb};
use tracing::{debug, warn};

use crate::device::backends::default_backend;
use crate::device::traits::StreamConfig;
use crate::error::{MediaError, Result};

static RADIO_MIC_BLOCKED: AtomicBool = AtomicBool::new(false);

pub fn set_radio_mic_blocked(blocked: bool) {
    RADIO_MIC_BLOCKED.store(blocked, Ordering::Relaxed);
}

pub const CALL_SAMPLE_RATE: u32 = 48_000;
pub const CALL_FRAME_SAMPLES: usize = 960; // 20ms at 48000 Hz

pub type AudioRingBuffer = (HeapProd<f32>, HeapCons<f32>);
pub type CallAudioBuffers = (AudioRingBuffer, AudioRingBuffer);
pub type CallAudioBuffersWithSystem = (AudioRingBuffer, AudioRingBuffer, AudioRingBuffer);

/// Creates pre-allocated SPSC lock-free ring buffers for microphone capture and speaker playback.
pub fn create_call_audio_buffers(channels: u16) -> CallAudioBuffers {
    let channels = channels.clamp(1, 2) as usize;
    // Bounded capacity: 8 frames (~160ms) to ensure low latency and prevent memory bloat
    let capacity = CALL_FRAME_SAMPLES * channels * 8;
    let cap_rb = HeapRb::<f32>::new(capacity);
    let play_rb = HeapRb::<f32>::new(capacity);
    (cap_rb.split(), play_rb.split())
}

/// Creates separate capture rings for the microphone and system output mix.
pub fn create_call_audio_buffers_with_system_audio(channels: u16) -> CallAudioBuffersWithSystem {
    let channels = channels.clamp(1, 2) as usize;
    let capacity = CALL_FRAME_SAMPLES * channels * 8;
    (
        HeapRb::<f32>::new(capacity).split(),
        HeapRb::<f32>::new(capacity).split(),
        HeapRb::<f32>::new(capacity).split(),
    )
}

/// Runs real-time microphone capture and speaker playback for an active voice call.
/// Guarantees lock-free and zero-allocation execution inside hardware callbacks.
pub fn run_audio_session(
    stop: Arc<AtomicBool>,
    muted: Arc<AtomicBool>,
    in_device: Option<String>,
    out_device: Option<String>,
    channels: u16,
    cap_prod: HeapProd<f32>,
    play_cons: HeapCons<f32>,
) -> Result<()> {
    run_audio_session_with_system_audio(
        stop,
        muted,
        Arc::new(AtomicBool::new(false)),
        in_device,
        out_device,
        channels,
        cap_prod,
        None,
        play_cons,
    )
}

/// Runs microphone, optional system-loopback capture, and speaker playback for a call.
pub fn run_audio_session_with_system_audio(
    stop: Arc<AtomicBool>,
    muted: Arc<AtomicBool>,
    system_audio_enabled: Arc<AtomicBool>,
    in_device: Option<String>,
    out_device: Option<String>,
    channels: u16,
    mut cap_prod: HeapProd<f32>,
    system_audio_prod: Option<HeapProd<f32>>,
    mut play_cons: HeapCons<f32>,
) -> Result<()> {
    let channels = channels.clamp(1, 2);
    let backend = default_backend();

    debug!(backend = backend.name(), "initializing audio session");

    let stop_in = stop.clone();
    let muted_in = muted.clone();
    let cap_config = StreamConfig {
        device_name: in_device,
        sample_rate: CALL_SAMPLE_RATE,
        channels,
        period_frames: Some(CALL_FRAME_SAMPLES as u32),
    };

    let capture_stream = match backend.create_capture_stream(
        cap_config,
        Box::new(move |input: &[f32]| {
            if stop_in.load(Ordering::Relaxed)
                || muted_in.load(Ordering::Relaxed)
                || RADIO_MIC_BLOCKED.load(Ordering::Relaxed)
            {
                return;
            }
            let _ = cap_prod.push_slice(input);
        }),
    ) {
        Ok(s) => {
            debug!("audio input stream started at 48000 Hz");
            Some(s)
        }
        Err(err) => {
            warn!(%err, "failed to initialize audio input stream");
            None
        }
    };

    let system_capture_stream = if let Some(mut system_prod) = system_audio_prod {
        let system_enabled = system_audio_enabled.clone();
        let system_config = StreamConfig {
            device_name: out_device.clone(),
            sample_rate: CALL_SAMPLE_RATE,
            channels,
            period_frames: Some(CALL_FRAME_SAMPLES as u32),
        };
        match backend.create_system_audio_capture_stream(
            system_config,
            Box::new(move |input: &[f32]| {
                if system_enabled.load(Ordering::Relaxed) {
                    let _ = system_prod.push_slice(input);
                }
            }),
        ) {
            Ok(stream) => {
                debug!("system audio loopback stream started");
                Some(stream)
            }
            Err(err) => {
                warn!(%err, "system audio loopback is unavailable");
                None
            }
        }
    } else {
        None
    };

    let stop_out = stop.clone();
    let play_config = StreamConfig {
        device_name: out_device,
        sample_rate: CALL_SAMPLE_RATE,
        channels,
        period_frames: Some(CALL_FRAME_SAMPLES as u32),
    };

    let playback_stream = match backend.create_playback_stream(
        play_config,
        Box::new(move |output: &mut [f32]| {
            if stop_out.load(Ordering::Relaxed) {
                output.fill(0.0);
                return;
            }
            let read = play_cons.pop_slice(output);
            if read < output.len() {
                output[read..].fill(0.0);
            }
        }),
    ) {
        Ok(s) => {
            debug!("audio output stream started at 48000 Hz");
            Some(s)
        }
        Err(err) => {
            warn!(%err, "failed to initialize audio output stream");
            None
        }
    };

    if capture_stream.is_none() && playback_stream.is_none() {
        return Err(MediaError::Other(
            "both audio input and output streams failed to initialize".into(),
        ));
    }

    // Monitor stream health while call is active
    let mut check_counter = 0usize;
    while !stop.load(Ordering::Relaxed) {
        std::thread::sleep(Duration::from_millis(50));
        check_counter = check_counter.wrapping_add(1);
        if check_counter % 20 == 0 {
            if let Some(ref cap) = capture_stream {
                if !cap.is_active() {
                    warn!("Audio capture stream stopped unexpectedly");
                    break;
                }
            }
            if let Some(ref cap) = system_capture_stream {
                if !cap.is_active() {
                    warn!("System audio capture stream stopped unexpectedly");
                    break;
                }
            }
            if let Some(ref play) = playback_stream {
                if !play.is_active() {
                    warn!("Audio playback stream stopped unexpectedly");
                    break;
                }
            }
        }
    }

    if let Some(mut cap) = capture_stream {
        let _ = cap.stop();
    }
    if let Some(mut cap) = system_capture_stream {
        let _ = cap.stop();
    }
    if let Some(mut play) = playback_stream {
        let _ = play.stop();
    }

    Ok(())
}
