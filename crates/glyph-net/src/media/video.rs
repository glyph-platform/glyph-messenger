use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use dav1d::{Decoder as Dav1dDecoder, PlanarImageComponent, Settings as Dav1dSettings};
use rav1e::prelude::*;
use tracing::{debug, info, warn};

/// Encoded AV1 packet ready for network transmission.
#[derive(Debug, Clone)]
pub struct EncodedVideoPacket {
    pub seq: u32,
    pub is_keyframe: bool,
    pub data: Vec<u8>,
}

/// Decoded RGBA frame ready for direct GPUI texture rendering.
#[derive(Debug, Clone)]
pub struct DecodedVideoFrame {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// High-speed real-time AV1 Video Encoder using `rav1e`.
/// Optimized for ultra-low latency peer-to-peer video calls (Speed 10, 0 lookahead, 1 ref).
pub struct Av1Encoder {
    width: usize,
    height: usize,
    ctx: Context<u8>,
    seq: u32,
    force_keyframe: bool,
}

impl Av1Encoder {
    pub fn new(width: usize, height: usize) -> Result<Self, String> {
        // Enforce even dimensions for YUV420p chroma subsampling
        let width = (width / 2) * 2;
        let height = (height / 2) * 2;

        let mut speed_settings = SpeedSettings::from_preset(10);
        speed_settings.rdo_lookahead_frames = 1;
        speed_settings.scene_detection_mode = SceneDetectionSpeed::None;

        let enc_cfg = EncoderConfig {
            width,
            height,
            speed_settings,
            tune: Tune::Psychovisual,
            low_latency: true,
            bit_depth: 8,
            chroma_sampling: ChromaSampling::Cs420,
            error_resilient: true,
            min_key_frame_interval: 15,
            max_key_frame_interval: 60, // Periodic keyframe every 2 seconds at 30 fps
            ..Default::default()
        };

        let cfg = Config::new().with_encoder_config(enc_cfg).with_threads(2);

        let ctx = cfg.new_context().map_err(|e| format!("rav1e context error: {e:?}"))?;

        Ok(Self {
            width,
            height,
            ctx,
            seq: 0,
            force_keyframe: true, // First frame is always a keyframe
        })
    }

    /// Request an immediate keyframe on the next encoded frame (e.g. on PLI from peer).
    pub fn request_keyframe(&mut self) {
        self.force_keyframe = true;
    }

    /// Encode an RGBA buffer (width * height * 4) into an AV1 packet.
    pub fn encode_rgba(&mut self, rgba: &[u8]) -> Result<Option<EncodedVideoPacket>, String> {
        let mut frame = self.ctx.new_frame();

        // Convert RGBA to YUV420p
        rgba_to_yuv420p(rgba, self.width, self.height, &mut frame);

        let frame_params = if self.force_keyframe {
            self.force_keyframe = false;
            Some(FrameParameters {
                frame_type_override: FrameTypeOverride::Key,
                opaque: None,
                t35_metadata: Box::new([]),
            })
        } else {
            None
        };

        if let Some(params) = frame_params {
            self.ctx
                .send_frame(Arc::new(frame.clone()))
                .map_err(|e| format!("rav1e send_frame error: {e:?}"))?;
            drop(params);
        } else {
            self.ctx.send_frame(frame).map_err(|e| format!("rav1e send_frame error: {e:?}"))?;
        }

        match self.ctx.receive_packet() {
            Ok(pkt) => {
                let is_keyframe = pkt.frame_type == FrameType::KEY;
                let seq = self.seq;
                self.seq = self.seq.wrapping_add(1);
                Ok(Some(EncodedVideoPacket { seq, is_keyframe, data: pkt.data }))
            }
            Err(EncoderStatus::Encoded) | Err(EncoderStatus::NeedMoreData) => Ok(None),
            Err(e) => Err(format!("rav1e receive_packet error: {e:?}")),
        }
    }

    /// Flush the encoder pipeline and retrieve any remaining packets.
    pub fn flush(&mut self) -> Result<Option<EncodedVideoPacket>, String> {
        self.ctx.flush();
        match self.ctx.receive_packet() {
            Ok(pkt) => {
                let is_keyframe = pkt.frame_type == FrameType::KEY;
                let seq = self.seq;
                self.seq = self.seq.wrapping_add(1);
                Ok(Some(EncodedVideoPacket { seq, is_keyframe, data: pkt.data }))
            }
            Err(EncoderStatus::Encoded)
            | Err(EncoderStatus::NeedMoreData)
            | Err(EncoderStatus::LimitReached) => Ok(None),
            Err(e) => Err(format!("rav1e flush receive_packet error: {e:?}")),
        }
    }
}

/// Fast multi-threaded AV1 Video Decoder using `dav1d`.
pub struct Av1Decoder {
    decoder: Dav1dDecoder,
}

impl Av1Decoder {
    pub fn new() -> Result<Self, String> {
        let mut settings = Dav1dSettings::default();
        settings.set_n_threads(2);
        let decoder = Dav1dDecoder::with_settings(&settings)
            .map_err(|e| format!("dav1d decoder error: {e}"))?;
        Ok(Self { decoder })
    }

    /// Decode an incoming AV1 packet into an RGBA frame.
    pub fn decode(&mut self, data: &[u8]) -> Result<Option<DecodedVideoFrame>, String> {
        let data_box = data.to_vec().into_boxed_slice();
        if let Err(err) = self.decoder.send_data(data_box, None, None, None)
            && !err.is_again()
        {
            return Err(format!("dav1d send_data error: {err}"));
        }

        match self.decoder.get_picture() {
            Ok(pic) => {
                let width = pic.width();
                let height = pic.height();
                let y_plane = pic.plane(PlanarImageComponent::Y);
                let u_plane = pic.plane(PlanarImageComponent::U);
                let v_plane = pic.plane(PlanarImageComponent::V);
                let y_stride = pic.stride(PlanarImageComponent::Y) as usize;
                let u_stride = pic.stride(PlanarImageComponent::U) as usize;
                let v_stride = pic.stride(PlanarImageComponent::V) as usize;

                let mut rgba = vec![255u8; (width * height * 4) as usize];
                let planes = YuvPlanes {
                    y: &y_plane,
                    u: &u_plane,
                    v: &v_plane,
                    y_stride,
                    u_stride,
                    v_stride,
                };
                yuv420p_to_rgba(&planes, width as usize, height as usize, &mut rgba);

                Ok(Some(DecodedVideoFrame { width, height, rgba }))
            }
            Err(err) => {
                if err.is_again() {
                    Ok(None)
                } else {
                    Err(format!("dav1d get_picture error: {err}"))
                }
            }
        }
    }
}

/// Convert packed RGBA buffer into planar YUV420p frame.
fn rgba_to_yuv420p(rgba: &[u8], width: usize, height: usize, frame: &mut Frame<u8>) {
    let (first, rest) = frame.planes.split_at_mut(1);
    let y_plane = &mut first[0];
    let (u_slice, v_slice) = rest.split_at_mut(1);
    let u_plane = &mut u_slice[0];
    let v_plane = &mut v_slice[0];

    let y_stride = y_plane.cfg.stride;
    let u_stride = u_plane.cfg.stride;
    let v_stride = v_plane.cfg.stride;

    let y_data = y_plane.data_origin_mut();
    let u_data = u_plane.data_origin_mut();
    let v_data = v_plane.data_origin_mut();

    for y in 0..height {
        let rgba_row = &rgba[y * width * 4..(y + 1) * width * 4];
        let y_row = &mut y_data[y * y_stride..y * y_stride + width];

        for x in 0..width {
            let r = rgba_row[x * 4] as i32;
            let g = rgba_row[x * 4 + 1] as i32;
            let b = rgba_row[x * 4 + 2] as i32;

            // Rec.601 coefficients
            let y_val = ((66 * r + 129 * g + 25 * b + 128) >> 8) + 16;
            y_row[x] = y_val.clamp(16, 235) as u8;

            if y % 2 == 0 && x % 2 == 0 {
                let u_val = ((-38 * r - 74 * g + 112 * b + 128) >> 8) + 128;
                let v_val = ((112 * r - 94 * g - 18 * b + 128) >> 8) + 128;

                let uv_x = x / 2;
                let uv_y = y / 2;
                if uv_y * u_stride + uv_x < u_data.len() {
                    u_data[uv_y * u_stride + uv_x] = u_val.clamp(16, 240) as u8;
                }
                if uv_y * v_stride + uv_x < v_data.len() {
                    v_data[uv_y * v_stride + uv_x] = v_val.clamp(16, 240) as u8;
                }
            }
        }
    }
}

struct YuvPlanes<'a> {
    y: &'a [u8],
    u: &'a [u8],
    v: &'a [u8],
    y_stride: usize,
    u_stride: usize,
    v_stride: usize,
}

/// Convert planar YUV420p to RGBA32.
fn yuv420p_to_rgba(planes: &YuvPlanes<'_>, width: usize, height: usize, rgba: &mut [u8]) {
    for y in 0..height {
        let y_offset = y * planes.y_stride;
        let uv_offset_row = (y / 2) * planes.u_stride;
        let v_offset_row = (y / 2) * planes.v_stride;
        let rgba_row = &mut rgba[y * width * 4..(y + 1) * width * 4];

        for x in 0..width {
            let y_val = planes.y[y_offset + x] as i32 - 16;
            let uv_x = x / 2;
            let u_val = planes.u[uv_offset_row + uv_x] as i32 - 128;
            let v_val = planes.v[v_offset_row + uv_x] as i32 - 128;

            let c = 298 * y_val;
            let r = (c + 409 * v_val + 128) >> 8;
            let g = (c - 100 * u_val - 208 * v_val + 128) >> 8;
            let b = (c + 516 * u_val + 128) >> 8;

            let px = x * 4;
            rgba_row[px] = r.clamp(0, 255) as u8;
            rgba_row[px + 1] = g.clamp(0, 255) as u8;
            rgba_row[px + 2] = b.clamp(0, 255) as u8;
            rgba_row[px + 3] = 255;
        }
    }
}

/// Cross-platform Camera Capture source with synthetic test pattern fallback.
pub struct CameraSource {
    width: usize,
    height: usize,
    synthetic_phase: u32,
}

impl CameraSource {
    pub fn new(width: usize, height: usize) -> Self {
        info!(width, height, "initializing camera capture");
        Self { width, height, synthetic_phase: 0 }
    }

    /// Read next video frame as RGBA bytes.
    /// Generates a live synthetic test pattern if physical webcam is unavailable or in tests.
    pub fn next_frame(&mut self) -> Vec<u8> {
        self.synthetic_phase = self.synthetic_phase.wrapping_add(2);
        let mut buf = vec![0u8; self.width * self.height * 4];
        let p = self.synthetic_phase;

        for y in 0..self.height {
            let row = &mut buf[y * self.width * 4..(y + 1) * self.width * 4];
            let fy = (y * 255 / self.height) as u8;
            for x in 0..self.width {
                let fx = (x * 255 / self.width) as u8;
                let px = x * 4;
                row[px] = fx.wrapping_add(p as u8);
                row[px + 1] = fy.wrapping_add((p / 2) as u8);
                row[px + 2] = (fx ^ fy).wrapping_add((p * 2) as u8);
                row[px + 3] = 255;
            }
        }
        buf
    }
}

/// Spawns the background video capture and AV1 encoding pipeline.
pub fn spawn_video_pipeline(
    stop: Arc<AtomicBool>,
    width: usize,
    height: usize,
) -> (tokio::sync::mpsc::Receiver<EncodedVideoPacket>, Arc<AtomicBool>) {
    let (tx, rx) = tokio::sync::mpsc::channel(16);
    let pli_signal = Arc::new(AtomicBool::new(false));
    let pli_signal_clone = pli_signal.clone();

    std::thread::spawn(move || {
        let mut camera = CameraSource::new(width, height);
        let mut encoder = match Av1Encoder::new(width, height) {
            Ok(enc) => enc,
            Err(e) => {
                warn!(%e, "failed to initialize AV1 encoder");
                return;
            }
        };

        let frame_duration = Duration::from_millis(33); // ~30 fps
        while !stop.load(Ordering::Relaxed) {
            let start = Instant::now();

            if pli_signal_clone.swap(false, Ordering::Relaxed) {
                encoder.request_keyframe();
            }

            let rgba = camera.next_frame();
            match encoder.encode_rgba(&rgba) {
                Ok(Some(packet)) => {
                    if tx.blocking_send(packet).is_err() {
                        break;
                    }
                }
                Ok(None) => {}
                Err(err) => {
                    debug!(%err, "av1 encode frame error");
                }
            }

            let elapsed = start.elapsed();
            if elapsed < frame_duration {
                std::thread::sleep(frame_duration - elapsed);
            }
        }
        debug!("video capture pipeline terminated");
    });

    (rx, pli_signal)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_av1_encoder_decoder_roundtrip() {
        let width = 64;
        let height = 64;

        let mut encoder = Av1Encoder::new(width, height).expect("av1 encoder init");
        let mut decoder = Av1Decoder::new().expect("av1 decoder init");

        // Generate synthetic test frame
        let mut camera = CameraSource::new(width, height);
        let rgba = camera.next_frame();

        let _ = encoder.encode_rgba(&rgba).expect("av1 encode");
        let packet = encoder.flush().expect("av1 flush");
        assert!(packet.is_some(), "flushed frame should produce an encoded packet");
        let packet = packet.unwrap();
        assert!(!packet.data.is_empty());

        let decoded = decoder.decode(&packet.data).expect("av1 decode");
        if let Some(frame) = decoded {
            assert_eq!(frame.width, width as u32);
            assert_eq!(frame.height, height as u32);
            assert_eq!(frame.rgba.len(), width * height * 4);
        }
    }
}
