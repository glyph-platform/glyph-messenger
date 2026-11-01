use std::sync::Arc;
use std::sync::Once;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use ffmpeg_next::codec::{Context as CodecContext, Id as CodecId, packet::Borrow as PacketBorrow};
use ffmpeg_next::ffi::*;
use ffmpeg_next::format::Pixel;
use ffmpeg_next::frame::Video as VideoFrame;
use ffmpeg_next::software::scaling::{Context as SwsContext, Flags as SwsFlags};
use ffmpeg_next::{Dictionary, Error as FfmpegError, Packet, Rational};
use tracing::{debug, info, warn};

static INIT_FFMPEG: Once = Once::new();

pub fn ensure_ffmpeg_init() {
    INIT_FFMPEG.call_once(|| {
        let _ = ffmpeg_next::init();
        ffmpeg_next::device::register_all();
    });
}

/// Encoded video packet ready for network transmission.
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

#[cfg(target_os = "windows")]
fn is_nvenc_available() -> bool {
    let system_root = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".to_string());
    std::path::Path::new(&system_root).join("System32").join("nvcuda.dll").exists()
}

/// Returns prioritized list of H.264 video encoders available on this hardware.
pub fn get_encoder_candidates() -> Vec<&'static str> {
    #[cfg(target_os = "windows")]
    {
        if is_nvenc_available() {
            vec!["h264_nvenc", "h264_mf", "h264_amf", "h264_qsv", "libx264", "libopenh264"]
        } else {
            vec!["h264_mf", "h264_amf", "h264_qsv", "libx264", "libopenh264"]
        }
    }

    #[cfg(target_os = "macos")]
    {
        vec!["h264_videotoolbox", "libx264", "libopenh264"]
    }

    #[cfg(target_os = "linux")]
    {
        vec!["h264_vaapi", "h264_nvenc", "libx264", "libopenh264"]
    }

    #[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
    {
        vec!["libx264", "libopenh264"]
    }
}

pub fn encoder_label(name: &str) -> &'static str {
    match name {
        "h264_nvenc" => "NVIDIA NVENC (Hardware)",
        "h264_mf" => "Windows Media Foundation (Hardware)",
        "h264_amf" => "AMD AMF (Hardware)",
        "h264_qsv" => "Intel QuickSync (Hardware)",
        "h264_videotoolbox" => "Apple VideoToolbox (Hardware)",
        "h264_vaapi" => "Linux VAAPI (Hardware)",
        "libx264" => "x264 (Software CPU)",
        "libopenh264" => "Cisco OpenH264 (Software CPU)",
        _ => "H.264",
    }
}

/// Detect the active hardware or software H.264 video encoder on this system.
pub fn detect_hardware_encoder_name() -> String {
    ensure_ffmpeg_init();
    for name in get_encoder_candidates() {
        if ffmpeg_next::encoder::find_by_name(name).is_some() {
            return encoder_label(name).to_string();
        }
    }
    "H.264 (Default)".to_string()
}

/// Hardware-accelerated real-time H.264 video encoder with automatic GPU detection
/// and CPU software fallback (`libx264`/`libopenh264`).
pub struct VideoEncoder {
    width: usize,
    height: usize,
    encoder_name: String,
    encoder: ffmpeg_next::codec::encoder::video::Encoder,
    input_scaler: SwsContext,
    seq: u32,
    pts: i64,
    force_keyframe: bool,
}

unsafe impl Send for VideoEncoder {}
unsafe impl Sync for VideoEncoder {}

impl VideoEncoder {
    pub fn encoder_name(&self) -> &str {
        &self.encoder_name
    }

    pub fn new(width: usize, height: usize) -> Result<Self, String> {
        ensure_ffmpeg_init();

        let width = (width / 2) * 2;
        let height = (height / 2) * 2;

        let mut opened_encoder = None;

        for name in get_encoder_candidates() {
            if let Some(codec) = ffmpeg_next::encoder::find_by_name(name) {
                match try_open_encoder(codec, name, width, height) {
                    Ok(pair) => {
                        opened_encoder = Some((pair.0, pair.1, name.to_string()));
                        break;
                    }
                    Err(e) => {
                        debug!(encoder = %name, error = %e, "Failed to initialize candidate encoder");
                    }
                }
            }
        }

        let (encoder, enc_pixel_fmt, encoder_name) = match opened_encoder {
            Some(t) => t,
            None => {
                let codec = ffmpeg_next::encoder::find(CodecId::H264)
                    .ok_or_else(|| "No H.264 encoder found in FFmpeg".to_string())?;
                let (enc, fmt) = try_open_encoder(codec, "h264", width, height)?;
                (enc, fmt, "h264".to_string())
            }
        };

        let input_scaler = SwsContext::get(
            Pixel::RGBA,
            width as u32,
            height as u32,
            enc_pixel_fmt,
            width as u32,
            height as u32,
            SwsFlags::BILINEAR,
        )
        .map_err(|e| format!("Failed to create RGBA-to-encoder scaler: {e:?}"))?;

        Ok(Self {
            width,
            height,
            encoder_name,
            encoder,
            input_scaler,
            seq: 0,
            pts: 0,
            force_keyframe: true,
        })
    }

    /// Request an immediate keyframe on the next encoded frame (e.g. on PLI from peer).
    pub fn request_keyframe(&mut self) {
        self.force_keyframe = true;
    }

    /// Encode an RGBA buffer (width * height * 4) into an H.264 packet.
    pub fn encode_rgba(&mut self, rgba: &[u8]) -> Result<Option<EncodedVideoPacket>, String> {
        self.encode_pixels(rgba, Pixel::RGBA)
    }

    fn encode_pixels(
        &mut self,
        pixels: &[u8],
        format: Pixel,
    ) -> Result<Option<EncodedVideoPacket>, String> {
        if self.input_scaler.input().format != format {
            let output = *self.input_scaler.output();
            self.input_scaler = SwsContext::get(
                format,
                self.width as u32,
                self.height as u32,
                output.format,
                output.width,
                output.height,
                SwsFlags::BILINEAR,
            )
            .map_err(|e| format!("Failed to switch encoder input format: {e:?}"))?;
        }
        let mut input_frame = VideoFrame::new(format, self.width as u32, self.height as u32);
        let stride = input_frame.stride(0);
        let row_bytes = self.width * 4;
        let data = input_frame.data_mut(0);
        let copy_len = pixels.len().min(data.len());
        if stride == row_bytes {
            data[..copy_len].copy_from_slice(&pixels[..copy_len]);
        } else {
            for y in 0..self.height {
                let src_start = y * row_bytes;
                let src_end = src_start + row_bytes;
                if src_end <= pixels.len() {
                    let src = &pixels[src_start..src_end];
                    let dst = &mut data[y * stride..y * stride + row_bytes];
                    dst.copy_from_slice(src);
                }
            }
        }

        let mut enc_frame = VideoFrame::empty();
        self.input_scaler
            .run(&input_frame, &mut enc_frame)
            .map_err(|e| format!("scaler run error: {e:?}"))?;

        enc_frame.set_pts(Some(self.pts));
        self.pts = self.pts.wrapping_add(1);

        if self.force_keyframe {
            self.force_keyframe = false;
            enc_frame.set_kind(ffmpeg_next::picture::Type::I);
            unsafe {
                (*enc_frame.as_mut_ptr()).pict_type = AVPictureType::AV_PICTURE_TYPE_I;
            }
        }

        if let Err(e) = self.encoder.send_frame(&enc_frame) {
            return Err(format!("encoder send_frame error: {e}"));
        }

        let mut pkt = Packet::empty();
        match self.encoder.receive_packet(&mut pkt) {
            Ok(()) => {
                let is_keyframe = pkt.is_key();
                let seq = self.seq;
                self.seq = self.seq.wrapping_add(1);
                let data = pkt.data().map(|d| d.to_vec()).unwrap_or_default();
                Ok(Some(EncodedVideoPacket { seq, is_keyframe, data }))
            }
            Err(e) => match e {
                FfmpegError::Other { errno } if errno == ffmpeg_next::util::error::EAGAIN => {
                    Ok(None)
                }
                _ => Err(format!("encoder receive_packet error: {e}")),
            },
        }
    }

    /// Flush the encoder pipeline and retrieve any remaining packets.
    pub fn flush(&mut self) -> Result<Option<EncodedVideoPacket>, String> {
        let _ = self.encoder.send_eof();
        let mut pkt = Packet::empty();
        match self.encoder.receive_packet(&mut pkt) {
            Ok(()) => {
                let is_keyframe = pkt.is_key();
                let seq = self.seq;
                self.seq = self.seq.wrapping_add(1);
                let data = pkt.data().map(|d| d.to_vec()).unwrap_or_default();
                Ok(Some(EncodedVideoPacket { seq, is_keyframe, data }))
            }
            Err(_) => Ok(None),
        }
    }
}

fn try_open_encoder(
    codec: ffmpeg_next::Codec,
    name: &str,
    width: usize,
    height: usize,
) -> Result<(ffmpeg_next::codec::encoder::video::Encoder, Pixel), String> {
    let supported: Vec<Pixel> =
        codec.video().ok().and_then(|v| v.formats()).map(|f| f.collect()).unwrap_or_default();

    let enc_pixel_fmt = if supported.contains(&Pixel::NV12) {
        Pixel::NV12
    } else if supported.contains(&Pixel::YUV420P) {
        Pixel::YUV420P
    } else if !supported.is_empty() {
        supported[0]
    } else {
        Pixel::YUV420P
    };

    let mut ctx = CodecContext::new_with_codec(codec)
        .encoder()
        .video()
        .map_err(|e| format!("encoder video context error: {e:?}"))?;

    ctx.set_width(width as u32);
    ctx.set_height(height as u32);
    ctx.set_format(enc_pixel_fmt);
    ctx.set_time_base(Rational::new(1, 30));
    ctx.set_frame_rate(Some(Rational::new(30, 1)));
    ctx.set_bit_rate(1_500_000);
    ctx.set_gop(60);
    ctx.set_max_b_frames(0);

    let mut opts = Dictionary::new();
    if name.contains("nvenc") {
        opts.set("preset", "p1");
        opts.set("tune", "ull");
        opts.set("zerolatency", "1");
        opts.set("delay", "0");
    } else if name.contains("mf") {
        opts.set("scenario", "video_conference");
        opts.set("rate_control", "ld_vbr");
    } else if name.contains("amf") {
        opts.set("usage", "ultralowlatency");
    } else if name.contains("qsv") {
        opts.set("preset", "veryfast");
    } else if name.contains("videotoolbox") {
        opts.set("realtime", "1");
    } else {
        opts.set("preset", "ultrafast");
        opts.set("tune", "zerolatency");
    }

    let opened = ctx.open_with(opts).map_err(|e| format!("open_with error: {e:?}"))?;
    info!(encoder = %name, format = ?enc_pixel_fmt, "Video encoder initialized");
    Ok((opened, enc_pixel_fmt))
}

struct HwDevice {
    ctx: *mut AVBufferRef,
    pix_fmt: Pixel,
}

unsafe impl Send for HwDevice {}
unsafe impl Sync for HwDevice {}

impl Drop for HwDevice {
    fn drop(&mut self) {
        if !self.ctx.is_null() {
            unsafe {
                av_buffer_unref(&mut self.ctx);
            }
        }
    }
}

#[cfg(target_os = "windows")]
const HW_DECODER_CANDIDATES: &[(&str, Pixel)] =
    &[("d3d11va", Pixel::D3D11), ("dxva2", Pixel::DXVA2_VLD), ("cuda", Pixel::CUDA)];

#[cfg(target_os = "macos")]
const HW_DECODER_CANDIDATES: &[(&str, Pixel)] = &[("videotoolbox", Pixel::VIDEOTOOLBOX)];

#[cfg(target_os = "linux")]
const HW_DECODER_CANDIDATES: &[(&str, Pixel)] = &[("vaapi", Pixel::VAAPI), ("cuda", Pixel::CUDA)];

#[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
const HW_DECODER_CANDIDATES: &[(&str, Pixel)] = &[];

#[allow(unsafe_op_in_unsafe_fn)]
unsafe extern "C" fn get_hw_format_callback(
    ctx: *mut AVCodecContext,
    pix_fmts: *const AVPixelFormat,
) -> AVPixelFormat {
    if ctx.is_null() || pix_fmts.is_null() {
        return Pixel::None.into();
    }
    let target = (*ctx).opaque as isize as i32;
    let none_fmt: AVPixelFormat = Pixel::None.into();
    let mut p = pix_fmts;
    while *p != none_fmt {
        if *p as i32 == target {
            return *p;
        }
        p = p.add(1);
    }
    *pix_fmts
}

fn try_create_hw_device() -> Option<HwDevice> {
    for (name, pix_fmt) in HW_DECODER_CANDIDATES {
        if let Ok(c_name) = std::ffi::CString::new(*name) {
            unsafe {
                let hw_type = av_hwdevice_find_type_by_name(c_name.as_ptr());
                if hw_type == AVHWDeviceType::AV_HWDEVICE_TYPE_NONE {
                    continue;
                }

                let mut ctx: *mut AVBufferRef = std::ptr::null_mut();
                let ret = av_hwdevice_ctx_create(
                    &mut ctx,
                    hw_type,
                    std::ptr::null(),
                    std::ptr::null_mut(),
                    0,
                );
                if ret == 0 && !ctx.is_null() {
                    info!(backend = %name, "Hardware video decoding acceleration initialized");
                    return Some(HwDevice { ctx, pix_fmt: *pix_fmt });
                }
            }
        }
    }
    info!("No hardware decoding backend found, using CPU software decoder");
    None
}

/// Hardware-accelerated real-time H.264 video decoder with automatic GPU detection
/// and CPU software fallback.
pub struct VideoDecoder {
    decoder: ffmpeg_next::codec::decoder::Video,
    hw_device: Option<HwDevice>,
    scaler: Option<SwsContext>,
}

unsafe impl Send for VideoDecoder {}
unsafe impl Sync for VideoDecoder {}

impl VideoDecoder {
    pub fn new() -> Result<Self, String> {
        ensure_ffmpeg_init();

        let codec = ffmpeg_next::decoder::find(CodecId::H264)
            .ok_or_else(|| "FFmpeg H.264 decoder not found".to_string())?;

        let mut ctx = CodecContext::new_with_codec(codec).decoder();

        let hw_device = try_create_hw_device();
        if let Some(ref hw) = hw_device {
            unsafe {
                let av_pix: AVPixelFormat = hw.pix_fmt.into();
                (*ctx.as_mut_ptr()).hw_device_ctx = av_buffer_ref(hw.ctx);
                (*ctx.as_mut_ptr()).opaque = (av_pix as i32) as isize as *mut std::ffi::c_void;
                (*ctx.as_mut_ptr()).get_format = Some(get_hw_format_callback);
            }
        }

        let opened = ctx.open().map_err(|e| format!("decoder open error: {e:?}"))?;
        let decoder = opened.video().map_err(|e| format!("video decoder error: {e:?}"))?;

        Ok(Self { decoder, hw_device, scaler: None })
    }

    /// Decode an incoming H.264 packet into an RGBA frame.
    pub fn decode(&mut self, data: &[u8]) -> Result<Option<DecodedVideoFrame>, String> {
        let packet = PacketBorrow::new(data);
        if let Err(e) = self.decoder.send_packet(&packet) {
            match e {
                FfmpegError::Other { errno } if errno == ffmpeg_next::util::error::EAGAIN => {}
                _ => return Err(format!("decoder send_packet error: {e}")),
            }
        }

        let mut frame = VideoFrame::empty();
        match self.decoder.receive_frame(&mut frame) {
            Ok(()) => {
                let mut sw_frame = VideoFrame::empty();
                let frame_to_scale = unsafe {
                    let raw = frame.as_ptr();
                    let is_hw = !(*raw).hw_frames_ctx.is_null()
                        || self.hw_device.as_ref().is_some_and(|hw| {
                            let av_pix: AVPixelFormat = hw.pix_fmt.into();
                            (*raw).format == av_pix as i32
                        });
                    if is_hw {
                        let ret = av_hwframe_transfer_data(sw_frame.as_mut_ptr(), raw, 0);
                        if ret == 0 { &sw_frame } else { &frame }
                    } else {
                        &frame
                    }
                };

                let width = frame_to_scale.width();
                let height = frame_to_scale.height();
                let src_fmt = frame_to_scale.format();

                if width == 0 || height == 0 {
                    return Ok(None);
                }

                let need_new_scaler = match self.scaler.as_ref() {
                    Some(s) => {
                        s.input().width != width
                            || s.input().height != height
                            || s.input().format != src_fmt
                    }
                    None => true,
                };

                if need_new_scaler {
                    self.scaler = SwsContext::get(
                        src_fmt,
                        width,
                        height,
                        Pixel::RGBA,
                        width,
                        height,
                        SwsFlags::BILINEAR,
                    )
                    .ok();
                }

                let scaler = self.scaler.as_mut().ok_or("failed to create RGBA scaler")?;
                let mut rgba_frame = VideoFrame::empty();
                scaler
                    .run(frame_to_scale, &mut rgba_frame)
                    .map_err(|e| format!("scaler run error: {e:?}"))?;

                let w = width as usize;
                let h = height as usize;
                let stride = rgba_frame.stride(0);
                let row_bytes = w * 4;
                let mut rgba = vec![0u8; w * h * 4];
                let data = rgba_frame.data(0);

                if stride == row_bytes {
                    rgba.copy_from_slice(&data[..w * h * 4]);
                } else {
                    for y in 0..h {
                        let src = &data[y * stride..y * stride + row_bytes];
                        let dst = &mut rgba[y * row_bytes..(y + 1) * row_bytes];
                        dst.copy_from_slice(src);
                    }
                }

                Ok(Some(DecodedVideoFrame { width, height, rgba }))
            }
            Err(e) => match e {
                FfmpegError::Other { errno } if errno == ffmpeg_next::util::error::EAGAIN => {
                    Ok(None)
                }
                _ => Err(format!("decoder receive_frame error: {e}")),
            },
        }
    }
}

// Compatibility aliases
pub type H264Encoder = VideoEncoder;
pub type H264Decoder = VideoDecoder;
pub type Av1Encoder = VideoEncoder;
pub type Av1Decoder = VideoDecoder;

#[cfg(target_os = "windows")]
pub fn list_camera_devices() -> Vec<String> {
    use windows::Win32::Media::DirectShow::*;
    use windows::Win32::System::Com::StructuredStorage::IPropertyBag;
    use windows::Win32::System::Com::*;
    use windows::core::*;

    const CLSID_SYSTEM_DEVICE_ENUM: GUID = GUID::from_u128(0x62be5d10_60eb_11d0_bd3b_00a0c911ce86);
    const CLSID_VIDEO_INPUT_DEVICE_CATEGORY: GUID =
        GUID::from_u128(0x860bb310_5d01_11d0_bd3b_00a0c911ce86);

    let mut devices = Vec::new();
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        if let Ok(dev_enum) = CoCreateInstance::<_, ICreateDevEnum>(
            &CLSID_SYSTEM_DEVICE_ENUM,
            None,
            CLSCTX_INPROC_SERVER,
        ) {
            let mut p_enum = None;
            if dev_enum
                .CreateClassEnumerator(&CLSID_VIDEO_INPUT_DEVICE_CATEGORY, &mut p_enum, 0)
                .is_ok()
            {
                if let Some(enum_moniker) = p_enum {
                    let mut moniker = [None; 1];
                    let mut fetched = 0;
                    while enum_moniker.Next(&mut moniker, Some(&mut fetched)).is_ok() && fetched > 0
                    {
                        if let Some(m) = &moniker[0] {
                            if let Ok(bag) = m.BindToStorage::<_, _, IPropertyBag>(None, None) {
                                let mut var = VARIANT::default();
                                if bag.Read(w!("FriendlyName"), &mut var, None).is_ok() {
                                    let s = var.to_string();
                                    if !s.is_empty() {
                                        devices.push(s);
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    devices
}

#[cfg(not(target_os = "windows"))]
pub fn list_camera_devices() -> Vec<String> {
    #[cfg(target_os = "linux")]
    {
        let mut devices = Vec::new();
        for i in 0..10 {
            let p = format!("/dev/video{i}");
            if std::path::Path::new(&p).exists() {
                devices.push(p);
            }
        }
        devices
    }

    #[cfg(target_os = "macos")]
    {
        vec!["default".to_string()]
    }

    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    {
        Vec::new()
    }
}

struct FfmpegDeviceCapture {
    input_ctx: ffmpeg_next::format::context::Input,
    stream_index: usize,
    decoder: ffmpeg_next::codec::decoder::Video,
    scaler: Option<SwsContext>,
    target_width: usize,
    target_height: usize,
}

impl FfmpegDeviceCapture {
    pub fn open(target_width: usize, target_height: usize) -> Option<Self> {
        ensure_ffmpeg_init();

        let (fmt_name, path) = {
            #[cfg(target_os = "windows")]
            {
                let cameras = list_camera_devices();
                if let Some(first) = cameras.first() {
                    ("dshow", format!("video={first}"))
                } else {
                    return None;
                }
            }
            #[cfg(target_os = "linux")]
            {
                let cameras = list_camera_devices();
                if let Some(first) = cameras.first() {
                    ("v4l2", first.clone())
                } else {
                    return None;
                }
            }
            #[cfg(target_os = "macos")]
            {
                ("avfoundation", "default".to_string())
            }
            #[cfg(not(any(target_os = "windows", target_os = "linux", target_os = "macos")))]
            {
                return None;
            }
        };

        let ifmt = ffmpeg_next::device::input::video().find(|f| f.name() == fmt_name)?;
        let mut opts = ffmpeg_next::Dictionary::new();
        opts.set("framerate", "30");
        opts.set("rtbufsize", "100M");

        let input_ctx = match ffmpeg_next::format::open_with(&path, &ifmt, opts) {
            Ok(ffmpeg_next::format::context::Context::Input(ctx)) => ctx,
            Ok(ffmpeg_next::format::context::Context::Output(_)) => return None,
            Err(e) => {
                debug!(%path, err = %e, "unable to open hardware camera, will use fallback");
                return None;
            }
        };

        let stream_index = input_ctx.streams().best(ffmpeg_next::media::Type::Video)?.index();
        let stream = input_ctx.stream(stream_index)?;
        let context_decoder =
            ffmpeg_next::codec::context::Context::from_parameters(stream.parameters()).ok()?;
        let decoder = context_decoder.decoder().video().ok()?;

        Some(Self { input_ctx, stream_index, decoder, scaler: None, target_width, target_height })
    }

    pub fn read_frame(&mut self) -> Option<Vec<u8>> {
        let stream_idx = self.stream_index;
        let decoder = &mut self.decoder;
        let scaler_opt = &mut self.scaler;
        let target_w = self.target_width;
        let target_h = self.target_height;

        for (stream, packet) in self.input_ctx.packets() {
            if stream.index() == stream_idx {
                if decoder.send_packet(&packet).is_ok() {
                    let mut frame = VideoFrame::empty();
                    if decoder.receive_frame(&mut frame).is_ok() {
                        let src_w = frame.width();
                        let src_h = frame.height();
                        let src_fmt = frame.format();
                        if src_w == 0 || src_h == 0 {
                            continue;
                        }

                        let need_new_scaler = match scaler_opt.as_ref() {
                            Some(s) => {
                                s.input().width != src_w
                                    || s.input().height != src_h
                                    || s.input().format != src_fmt
                            }
                            None => true,
                        };

                        if need_new_scaler {
                            *scaler_opt = SwsContext::get(
                                src_fmt,
                                src_w,
                                src_h,
                                Pixel::RGBA,
                                target_w as u32,
                                target_h as u32,
                                SwsFlags::BILINEAR,
                            )
                            .ok();
                        }

                        if let Some(scaler) = scaler_opt.as_mut() {
                            let mut rgba_frame = VideoFrame::empty();
                            if scaler.run(&frame, &mut rgba_frame).is_ok() {
                                let row_bytes = target_w * 4;
                                let stride = rgba_frame.stride(0);
                                let data = rgba_frame.data(0);
                                let mut rgba = vec![0u8; target_w * target_h * 4];

                                if stride == row_bytes {
                                    rgba.copy_from_slice(&data[..target_w * target_h * 4]);
                                } else {
                                    for y in 0..target_h {
                                        let src = &data[y * stride..y * stride + row_bytes];
                                        let dst = &mut rgba[y * row_bytes..(y + 1) * row_bytes];
                                        dst.copy_from_slice(src);
                                    }
                                }
                                return Some(rgba);
                            }
                        }
                    }
                }
            }
        }
        None
    }
}

/// Cross-platform Camera Capture source powered by FFmpeg avdevice (DirectShow / V4L2 / AVFoundation)
/// with synthetic test pattern fallback when hardware camera is unavailable.
pub struct CameraSource {
    width: usize,
    height: usize,
    synthetic_phase: u32,
    device_capture: Option<FfmpegDeviceCapture>,
}

impl CameraSource {
    pub fn new(width: usize, height: usize) -> Self {
        info!(width, height, "initializing camera capture");
        let device_capture = FfmpegDeviceCapture::open(width, height);
        if device_capture.is_some() {
            info!("hardware camera capture initialized via FFmpeg");
        } else {
            info!("no hardware camera available, using synthetic test pattern fallback");
        }
        Self { width, height, synthetic_phase: 0, device_capture }
    }

    /// Read next video frame as RGBA bytes.
    /// Captures from hardware webcam via FFmpeg, falling back to synthetic pattern if unavailable.
    pub fn next_frame(&mut self) -> Vec<u8> {
        if let Some(ref mut capture) = self.device_capture {
            if let Some(frame) = capture.read_frame() {
                return frame;
            }
        }
        self.synthetic_frame()
    }

    /// Synthetic simulated test pattern when physical webcam is absent.
    pub fn synthetic_frame(&mut self) -> Vec<u8> {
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum VideoSourceType {
    #[default]
    Camera,
    Screen,
}

/// Corner used for the camera picture-in-picture when sharing the screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ScreenCameraPosition {
    TopLeft,
    TopRight,
    BottomLeft,
    #[default]
    BottomRight,
}

impl ScreenCameraPosition {
    pub fn next(self) -> Self {
        match self {
            Self::TopLeft => Self::TopRight,
            Self::TopRight => Self::BottomRight,
            Self::BottomRight => Self::BottomLeft,
            Self::BottomLeft => Self::TopLeft,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::TopLeft => "Сверху слева",
            Self::TopRight => "Сверху справа",
            Self::BottomLeft => "Снизу слева",
            Self::BottomRight => "Снизу справа",
        }
    }
}

/// Composite a quarter-size camera frame over a screen frame, with a small opaque border.
pub fn composite_camera_overlay(
    screen: &mut [u8],
    camera: &[u8],
    width: usize,
    height: usize,
    position: ScreenCameraPosition,
) {
    composite_overlay(screen, camera, width, height, position, Pixel::RGBA);
}

fn composite_overlay(
    screen: &mut [u8],
    camera: &[u8],
    width: usize,
    height: usize,
    position: ScreenCameraPosition,
    format: Pixel,
) {
    if screen.len() < width.saturating_mul(height).saturating_mul(4)
        || camera.len() < width.saturating_mul(height).saturating_mul(4)
        || width < 8
        || height < 8
    {
        return;
    }

    let overlay_w = (width / 4).max(1);
    let overlay_h = (height / 4).max(1);
    let margin_x = (width / 40).max(4);
    let margin_y = (height / 40).max(4);
    let x0 = match position {
        ScreenCameraPosition::TopLeft | ScreenCameraPosition::BottomLeft => margin_x,
        ScreenCameraPosition::TopRight | ScreenCameraPosition::BottomRight => {
            width.saturating_sub(overlay_w + margin_x)
        }
    };
    let y0 = match position {
        ScreenCameraPosition::TopLeft | ScreenCameraPosition::TopRight => margin_y,
        ScreenCameraPosition::BottomLeft | ScreenCameraPosition::BottomRight => {
            height.saturating_sub(overlay_h + margin_y)
        }
    };

    let border = 2usize;
    for y in 0..overlay_h {
        for x in 0..overlay_w {
            let target_x = x0 + x;
            let target_y = y0 + y;
            if target_x >= width || target_y >= height {
                continue;
            }
            let target = (target_y * width + target_x) * 4;
            if x < border || y < border || x + border >= overlay_w || y + border >= overlay_h {
                screen[target..target + 4].copy_from_slice(&[245, 245, 245, 255]);
                continue;
            }
            let source_x = x * width / overlay_w;
            let source_y = y * height / overlay_h;
            let source = (source_y * width + source_x) * 4;
            screen[target..target + 4].copy_from_slice(&camera[source..source + 4]);
            if format == Pixel::BGRZ {
                screen.swap(target, target + 2);
            }
        }
    }
}

impl VideoSourceType {
    pub fn is_screen(self) -> bool {
        matches!(self, Self::Screen)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Camera => "Камера",
            Self::Screen => "Демонстрация экрана",
        }
    }
}

/// Spawns the background video capture and encoding pipeline.
pub fn spawn_video_pipeline(
    stop: Arc<AtomicBool>,
    width: usize,
    height: usize,
    source_type: Arc<parking_lot::RwLock<VideoSourceType>>,
    active: Arc<AtomicBool>,
    camera_enabled: Arc<AtomicBool>,
    camera_overlay: Arc<AtomicBool>,
    camera_position: Arc<parking_lot::RwLock<ScreenCameraPosition>>,
) -> (
    tokio::sync::broadcast::Sender<EncodedVideoPacket>,
    Arc<AtomicBool>,
    Arc<parking_lot::RwLock<String>>,
) {
    let (tx, _) = tokio::sync::broadcast::channel(16);
    let capture_tx = tx.clone();
    let pli_signal = Arc::new(AtomicBool::new(false));
    let pli_signal_clone = pli_signal.clone();
    let active_encoder = Arc::new(parking_lot::RwLock::new(String::new()));
    let active_encoder_clone = active_encoder.clone();

    std::thread::spawn(move || {
        // Audio-only calls and screen sharing without an overlay do not need
        // to open a camera or keep its capture buffer running.
        let mut camera = None;
        let mut screen = super::screen::ScreenCaptureSource::new(width, height);
        let mut current_source = *source_type.read();

        let mut encoder = match VideoEncoder::new(width, height) {
            Ok(enc) => {
                *active_encoder_clone.write() = encoder_label(enc.encoder_name()).to_string();
                enc
            }
            Err(e) => {
                warn!(%e, "failed to initialize video encoder");
                return;
            }
        };

        let frame_duration = Duration::from_millis(33); // ~30 fps
        while !stop.load(Ordering::Relaxed) {
            if !active.load(Ordering::Relaxed) {
                std::thread::sleep(Duration::from_millis(50));
                continue;
            }

            let start = Instant::now();

            let new_source = *source_type.read();
            if new_source != current_source {
                current_source = new_source;
                encoder.request_keyframe();
            }

            if pli_signal_clone.swap(false, Ordering::Relaxed) {
                encoder.request_keyframe();
            }

            let result = match current_source {
                VideoSourceType::Camera => {
                    let frame =
                        camera.get_or_insert_with(|| CameraSource::new(width, height)).next_frame();
                    encoder.encode_rgba(&frame)
                }
                VideoSourceType::Screen => screen.with_frame(|frame, format| {
                    if camera_overlay.load(Ordering::Relaxed)
                        && camera_enabled.load(Ordering::Relaxed)
                    {
                        let camera_frame = camera
                            .get_or_insert_with(|| CameraSource::new(width, height))
                            .next_frame();
                        composite_overlay(
                            frame,
                            &camera_frame,
                            width,
                            height,
                            *camera_position.read(),
                            format,
                        );
                    }
                    encoder.encode_pixels(frame, format)
                }),
            };

            match result {
                Ok(Some(packet)) => {
                    let _ = capture_tx.send(packet);
                }
                Ok(None) => {}
                Err(err) => {
                    debug!(%err, "video encode frame error");
                }
            }

            let elapsed = start.elapsed();
            if elapsed < frame_duration {
                std::thread::sleep(frame_duration - elapsed);
            }
        }
        debug!("video capture pipeline terminated");
    });

    (tx, pli_signal, active_encoder)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn camera_overlay_preserves_colors_in_both_screen_formats() {
        let camera = [231, 45, 12, 255].repeat(32 * 32);
        for (format, expected) in
            [(Pixel::RGBA, [231, 45, 12, 255]), (Pixel::BGRZ, [12, 45, 231, 255])]
        {
            let mut screen = vec![0; camera.len()];
            composite_overlay(&mut screen, &camera, 32, 32, ScreenCameraPosition::TopLeft, format);
            let interior = (6 * 32 + 6) * 4;
            assert_eq!(screen[interior..interior + 4], expected);
        }
    }

    #[test]
    fn test_ffmpeg_devices() {
        ensure_ffmpeg_init();
        let cameras = list_camera_devices();
        println!("Detected cameras: {:?}", cameras);
    }

    #[test]
    fn test_video_encoder_decoder_roundtrip() {
        let width = 64;
        let height = 64;

        let mut encoder = VideoEncoder::new(width, height).expect("encoder init");
        let mut decoder = VideoDecoder::new().expect("decoder init");

        let mut camera = CameraSource::new(width, height);
        let rgba = camera.next_frame();

        let packet = encoder.encode_rgba(&rgba).expect("video encode");
        let packet = match packet {
            Some(pkt) => pkt,
            None => encoder.flush().expect("video flush").expect("packet should be produced"),
        };
        assert!(!packet.data.is_empty(), "packet data should not be empty");

        let decoded = decoder.decode(&packet.data).expect("video decode");
        if let Some(frame) = decoded {
            assert_eq!(frame.width, width as u32);
            assert_eq!(frame.height, height as u32);
            assert_eq!(frame.rgba.len(), width * height * 4);
        }
    }
}
