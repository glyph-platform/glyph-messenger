pub mod backends;
pub mod context;
pub mod diagnostics;
pub mod session;
pub mod sound;
pub mod traits;
pub mod types;

pub use backends::default_backend;
pub use context::{find_input_device, find_output_device, list_input_devices, list_output_devices};
pub use diagnostics::{check_mic_capture, start_mic_test};
pub use session::{
    AudioRingBuffer, CALL_FRAME_SAMPLES, CALL_SAMPLE_RATE, CallAudioBuffers,
    CallAudioBuffersWithSystem, Consumer, HeapCons, HeapProd, Producer, create_call_audio_buffers,
    create_call_audio_buffers_with_system_audio, run_audio_session,
    run_audio_session_with_system_audio,
};
pub use sound::{play_audio_bytes, play_audio_file, play_decoded_samples, play_test_sound};
pub use traits::{AudioBackend, AudioStream, StreamConfig};
pub use types::{
    AudioDeviceInfo, MicCaptureDiagnostics, VoiceHighPassFilter, calculate_rms_level,
    format_audio_stream_error, generate_test_chime,
};

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn test_list_devices() {
        let inputs = list_input_devices();
        assert!(!inputs.is_empty(), "input list should contain at least default");
        assert_eq!(inputs[0].id, "default");
        assert!(!inputs[0].name.is_empty());

        let outputs = list_output_devices();
        assert!(!outputs.is_empty(), "output list should contain at least default");
        assert_eq!(outputs[0].id, "default");
        assert!(!outputs[0].name.is_empty());
    }

    #[test]
    fn test_chime_generation() {
        let chime = generate_test_chime(48000);
        assert_eq!(chime.len(), (48000.0 * 1.6) as usize);
        let max_amp = chime.iter().fold(0.0f32, |acc, &s| acc.max(s.abs()));
        assert!(max_amp > 0.1 && max_amp <= 1.0);
    }

    #[test]
    fn test_rms_level() {
        let silence = vec![0.0f32; 480];
        assert_eq!(calculate_rms_level(&silence), 0.0);

        let signal = vec![0.5f32; 480];
        assert!(calculate_rms_level(&signal) > 0.0);
    }

    #[test]
    fn test_high_pass_filter() {
        let mut hp = VoiceHighPassFilter::new(48000.0, 80.0);
        let mut dc_signal = vec![1.0f32; 1000];
        hp.process_in_place(&mut dc_signal);
        assert!(dc_signal.last().unwrap().abs() < 0.1);
    }

    #[test]
    fn test_format_audio_stream_error() {
        let err1 = "0x80070005: Access is denied";
        assert!(format_audio_stream_error(err1).contains("Конфиденциальность"));

        let err2 = "0x8889000A: AUDCLNT_E_DEVICE_IN_USE";
        assert!(format_audio_stream_error(err2).contains("монопольном режиме"));

        let err3 = "DeviceNotAvailable";
        assert!(format_audio_stream_error(err3).contains("недоступно"));

        let err4 = "0x80070057: Invalid argument";
        assert!(format_audio_stream_error(err4).contains("0x80070057"));

        let err5 = "StreamConfigNotSupported";
        assert!(format_audio_stream_error(err5).contains("не поддерживается"));
    }

    #[test]
    fn test_backend_device_enumeration() {
        let backend = default_backend();
        let inputs = backend.list_input_devices().expect("list_input_devices");
        println!("Input devices: {:?}", inputs);
        let outputs = backend.list_output_devices().expect("list_output_devices");
        println!("Output devices: {:?}", outputs);
        assert!(!inputs.is_empty());
        assert!(!outputs.is_empty());
    }

    #[cfg(not(target_os = "windows"))]
    #[test]
    fn test_maudio_device_enumeration() {
        use maudio::context::{ContextBuilder, ContextOps, EnumerateControl};
        let ctx = ContextBuilder::new().build().expect("context build");
        ctx.enumerate_devices(|dev_type, info| {
            println!("  {:?}: {} (default={})", dev_type, info.name(), info.is_default());
            EnumerateControl::Continue
        })
        .expect("enumerate_devices");
    }

    #[test]
    fn test_ringbuf_latency_methods() {
        use ringbuf::HeapRb;
        use ringbuf::traits::{Consumer, Observer, Producer, Split};

        let rb = HeapRb::<f32>::new(1024);
        let (mut prod, mut cons) = rb.split();

        let input = vec![1.0f32; 500];
        assert_eq!(prod.push_slice(&input), 500);
        assert_eq!(cons.occupied_len(), 500);

        // test skip
        let skipped = cons.skip(300);
        assert_eq!(skipped, 300);
        assert_eq!(cons.occupied_len(), 200);

        // test clear
        cons.clear();
        assert_eq!(cons.occupied_len(), 0);
    }

    #[test]
    fn test_loopback_latency_cushion_drop() {
        use super::diagnostics::{
            LOOPBACK_BUFFER_CAPACITY, LOW_LATENCY_PERIOD_FRAMES, MAX_LOOPBACK_LATENCY_SAMPLES,
        };
        use ringbuf::HeapRb;
        use ringbuf::traits::{Consumer, Observer, Producer, Split};

        let rb = HeapRb::<f32>::new(LOOPBACK_BUFFER_CAPACITY);
        let (mut prod, mut cons) = rb.split();

        // Simulate startup accumulation of 3000 samples (~62 ms)
        let chunk = vec![0.5f32; 3000];
        assert_eq!(prod.push_slice(&chunk), 3000);
        assert_eq!(cons.occupied_len(), 3000);

        // First playback callback arrives asking for 480 samples
        let output_len = LOW_LATENCY_PERIOD_FRAMES as usize; // 480
        let target_max_backlog = output_len + MAX_LOOPBACK_LATENCY_SAMPLES; // 480 + 960 = 1440
        let occupied = cons.occupied_len();
        if occupied > target_max_backlog {
            let excess = occupied - target_max_backlog;
            cons.skip(excess);
        }

        assert_eq!(cons.occupied_len(), target_max_backlog);

        let mut output = vec![0.0f32; output_len];
        let read = cons.pop_slice(&mut output);
        assert_eq!(read, 480);
        // Leftover cushion is exactly MAX_LOOPBACK_LATENCY_SAMPLES (960 = 20 ms)
        assert_eq!(cons.occupied_len(), MAX_LOOPBACK_LATENCY_SAMPLES);
    }

    #[test]
    fn test_check_mic_capture_live() {
        let diag = check_mic_capture(None, Duration::from_millis(150));
        println!("check_mic_capture result: {:?}", diag);
        if let Ok(info) = diag {
            assert!(info.frames_captured > 0);
            assert_eq!(info.sample_rate, 48000);
        }
    }

    #[test]
    fn test_play_test_sound_live() {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicBool, Ordering};
        let stop = Arc::new(AtomicBool::new(false));
        let stop_clone = stop.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(200));
            stop_clone.store(true, Ordering::Relaxed);
        });
        let res = play_test_sound(None, stop, None);
        assert!(res.is_ok(), "play_test_sound failed: {:?}", res);
    }

    #[test]
    fn test_start_mic_test_live() {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
        let stop = Arc::new(AtomicBool::new(false));
        let stop_clone = stop.clone();
        let loopback = Arc::new(AtomicBool::new(true));
        let count = Arc::new(AtomicUsize::new(0));
        let count_stopper = count.clone();
        std::thread::spawn(move || {
            let start = std::time::Instant::now();
            while start.elapsed() < Duration::from_secs(10) {
                if count_stopper.load(Ordering::Relaxed) >= 5 {
                    break;
                }
                std::thread::sleep(Duration::from_millis(30));
            }
            stop_clone.store(true, Ordering::Relaxed);
        });
        let count_cb = count.clone();
        let pipeline =
            Arc::new(parking_lot::RwLock::new(glyph_protocol::FfmpegFilterPipeline::default()));
        let res =
            start_mic_test(None, None, loopback, stop, Some(pipeline), move |lvl, _silence| {
                let c = count_cb.fetch_add(1, Ordering::Relaxed) + 1;
                assert!(lvl >= 0.0 && lvl <= 1.0, "Invalid audio level: {}", lvl);
                if c > 5 {
                    // After warmup DC settling, quiet room level must not be pegged to 1.0
                    assert!(lvl < 0.8, "Audio level pegged to clipping ({}) in quiet room", lvl);
                }
            });
        println!("start_mic_test returned: {:?}", res);
        assert!(res.is_ok(), "start_mic_test failed: {:?}", res);
        assert!(count.load(Ordering::Relaxed) > 0, "No callbacks received during mic test");
    }
}
