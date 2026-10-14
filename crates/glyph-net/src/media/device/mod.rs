pub mod context;
pub mod diagnostics;
pub mod session;
pub mod sound;
pub mod types;

pub use context::{
    find_input_device, find_output_device, get_audio_context, list_input_devices,
    list_output_devices,
};
pub use diagnostics::{check_mic_capture, start_mic_test};
pub use session::run_audio_session;
pub use sound::{play_audio_bytes, play_audio_file, play_decoded_samples, play_test_sound};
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
    fn test_check_mic_capture_live() {
        let diag = check_mic_capture(None, Duration::from_millis(150));
        println!("check_mic_capture result: {:?}", diag);
        if let Ok(info) = diag {
            assert!(info.frames_captured > 0);
            assert_eq!(info.sample_rate, 48000);
        }
    }
}
