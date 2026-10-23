//! Synchronized local playback for media shared during a call.
//!
//! Audio and video use the same Unix-millisecond start time carried by call
//! control messages. Both streams are decoded incrementally and stay outside
//! the network call transport.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use ffmpeg_next::codec::context::Context as CodecContext;
use ffmpeg_next::format::Pixel;
use ffmpeg_next::frame::Audio as AudioFrame;
use ffmpeg_next::frame::Video as VideoFrame;
use ffmpeg_next::software::resampling::Context as Resampler;
use ffmpeg_next::software::scaling::{Context as SwsContext, Flags as SwsFlags};
use ffmpeg_next::{Error as FfmpegError, Packet};
use ringbuf::HeapRb;
use ringbuf::traits::{Consumer, Observer, Producer, Split};
use tracing::{debug, warn};

use crate::device::AudioStream;
use crate::device::backends::default_backend;
use crate::device::session::{CALL_SAMPLE_RATE, HeapProd};
use crate::device::traits::StreamConfig;
use crate::error::{MediaError, Result};
use crate::video::{DecodedVideoFrame, ensure_ffmpeg_init};

const AUDIO_CHANNELS: u16 = 2;
/// A local player controlled by the synchronized state received in a call.
pub struct SharedMediaPlayer {
    audio: Option<AudioOutput>,
    video: Option<VideoDecoderWorker>,
    frames: tokio::sync::broadcast::Sender<DecodedVideoFrame>,
}

impl SharedMediaPlayer {
    /// Opens a shared media file. Audio and video streams are optional, but at
    /// least one supported stream must be present.
    pub fn open(path: impl AsRef<Path>, output_device: Option<String>) -> Result<Self> {
        ensure_ffmpeg_init();
        let path = path.as_ref().to_path_buf();
        let audio = if has_stream(&path, ffmpeg_next::media::Type::Audio) {
            Some(AudioOutput::new(path.clone(), output_device)?)
        } else {
            None
        };

        let (frames, _) = tokio::sync::broadcast::channel(2);
        let video = if has_stream(&path, ffmpeg_next::media::Type::Video) {
            Some(VideoDecoderWorker::new(path, frames.clone())?)
        } else {
            None
        };

        if audio.is_none() && video.is_none() {
            return Err(MediaError::Other(
                "В файле нет поддерживаемых аудио- или видеодорожек".into(),
            ));
        }

        Ok(Self { audio, video, frames })
    }

    /// Subscribe to decoded video frames for displaying in the call window.
    pub fn subscribe_video_frames(&self) -> tokio::sync::broadcast::Receiver<DecodedVideoFrame> {
        self.frames.subscribe()
    }

    /// Apply an authoritative synchronized playback state.
    pub fn apply(
        &self,
        action: glyph_protocol::CallMediaAction,
        starts_at_ms: u64,
        position_ms: u64,
    ) {
        match action {
            glyph_protocol::CallMediaAction::Play | glyph_protocol::CallMediaAction::Seek => {
                if let Some(audio) = &self.audio {
                    audio.play(starts_at_ms, position_ms);
                }
                if let Some(video) = &self.video {
                    video.play(starts_at_ms, position_ms);
                }
            }
            glyph_protocol::CallMediaAction::Pause => {
                if let Some(audio) = &self.audio {
                    audio.pause(position_ms);
                }
                if let Some(video) = &self.video {
                    video.pause(position_ms);
                }
            }
            glyph_protocol::CallMediaAction::Stop => {
                if let Some(audio) = &self.audio {
                    audio.pause(0);
                }
                if let Some(video) = &self.video {
                    video.pause(0);
                }
            }
            glyph_protocol::CallMediaAction::Load => {}
        }
    }
}

fn has_stream(path: &Path, media_type: ffmpeg_next::media::Type) -> bool {
    ffmpeg_next::format::input(path)
        .ok()
        .is_some_and(|input| input.streams().best(media_type).is_some())
}

struct AudioOutput {
    playing: Arc<AtomicBool>,
    starts_at_ms: Arc<AtomicU64>,
    generation: Arc<AtomicU64>,
    stopped: Arc<AtomicBool>,
    stream: Box<dyn AudioStream>,
    commands: Sender<AudioCommand>,
    worker: Option<JoinHandle<()>>,
}

impl AudioOutput {
    fn new(path: PathBuf, output_device: Option<String>) -> Result<Self> {
        let ring = HeapRb::<f32>::new(CALL_SAMPLE_RATE as usize * AUDIO_CHANNELS as usize * 2);
        let (producer, mut consumer) = ring.split();
        let playing = Arc::new(AtomicBool::new(false));
        let starts_at_ms = Arc::new(AtomicU64::new(0));
        let generation = Arc::new(AtomicU64::new(0));
        let acknowledged_generation = Arc::new(AtomicU64::new(0));
        let stopped = Arc::new(AtomicBool::new(false));
        let playing_cb = playing.clone();
        let starts_at_cb = starts_at_ms.clone();
        let generation_cb = generation.clone();
        let acknowledged_cb = acknowledged_generation.clone();
        let stopped_cb = stopped.clone();
        let stream = default_backend().create_playback_stream(
            StreamConfig {
                device_name: output_device,
                sample_rate: CALL_SAMPLE_RATE,
                channels: AUDIO_CHANNELS,
                period_frames: Some(960),
            },
            Box::new(move |output| {
                if stopped_cb.load(Ordering::Relaxed) {
                    output.fill(0.0);
                    return;
                }
                let current_generation = generation_cb.load(Ordering::Acquire);
                if acknowledged_cb.load(Ordering::Relaxed) != current_generation {
                    consumer.clear();
                    acknowledged_cb.store(current_generation, Ordering::Release);
                }
                if !playing_cb.load(Ordering::Relaxed)
                    || glyph_protocol::unix_now_ms() < starts_at_cb.load(Ordering::Relaxed)
                {
                    output.fill(0.0);
                    return;
                }

                let read = consumer.pop_slice(output);
                if read < output.len() {
                    output[read..].fill(0.0);
                }
            }),
        )?;

        let (commands, receiver) = mpsc::channel();
        let playing_worker = playing.clone();
        let starts_worker = starts_at_ms.clone();
        let generation_worker = generation.clone();
        let acknowledged_worker = acknowledged_generation.clone();
        let stopped_worker = stopped.clone();
        let worker = thread::Builder::new().name("glyph-shared-audio".into()).spawn(move || {
            decode_audio_worker(
                path,
                receiver,
                producer,
                playing_worker,
                starts_worker,
                generation_worker,
                acknowledged_worker,
                stopped_worker,
            )
        })?;

        Ok(Self {
            playing,
            starts_at_ms,
            generation,
            stopped,
            stream,
            commands,
            worker: Some(worker),
        })
    }

    fn play(&self, starts_at_ms: u64, position_ms: u64) {
        self.starts_at_ms.store(starts_at_ms, Ordering::Relaxed);
        let generation = self.generation.fetch_add(1, Ordering::AcqRel).wrapping_add(1);
        self.playing.store(false, Ordering::Relaxed);
        let _ = self.commands.send(AudioCommand::Play { starts_at_ms, position_ms, generation });
    }

    fn pause(&self, position_ms: u64) {
        self.playing.store(false, Ordering::Relaxed);
        let generation = self.generation.fetch_add(1, Ordering::AcqRel).wrapping_add(1);
        let _ = self.commands.send(AudioCommand::Pause { position_ms, generation });
    }
}

impl Drop for AudioOutput {
    fn drop(&mut self) {
        self.stopped.store(true, Ordering::Relaxed);
        self.playing.store(false, Ordering::Relaxed);
        let _ = self.commands.send(AudioCommand::Stop);
        let _ = self.stream.stop();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

enum AudioCommand {
    Play { starts_at_ms: u64, position_ms: u64, generation: u64 },
    Pause { position_ms: u64, generation: u64 },
    Stop,
}

#[allow(clippy::too_many_arguments)]
fn decode_audio_worker(
    path: PathBuf,
    commands: Receiver<AudioCommand>,
    mut producer: HeapProd<f32>,
    playing: Arc<AtomicBool>,
    starts_at_ms: Arc<AtomicU64>,
    generation: Arc<AtomicU64>,
    acknowledged_generation: Arc<AtomicU64>,
    stopped: Arc<AtomicBool>,
) {
    let mut input = match ffmpeg_next::format::input(&path) {
        Ok(input) => input,
        Err(err) => {
            warn!(%err, path = %path.display(), "could not open shared audio");
            return;
        }
    };
    let (stream_index, parameters) = match input.streams().best(ffmpeg_next::media::Type::Audio) {
        Some(stream) => (stream.index(), stream.parameters().clone()),
        None => return,
    };
    let mut decoder = match CodecContext::from_parameters(parameters)
        .and_then(|context| context.decoder().audio())
    {
        Ok(decoder) => decoder,
        Err(err) => {
            warn!(%err, "could not initialize shared audio decoder");
            return;
        }
    };
    let target_layout = ffmpeg_next::channel_layout::ChannelLayout::STEREO;
    let mut input_layout = decoder.channel_layout();
    if input_layout.is_empty() {
        input_layout =
            ffmpeg_next::channel_layout::ChannelLayout::default(decoder.channels() as i32);
    }
    let mut resampler = match Resampler::get(
        decoder.format(),
        input_layout,
        decoder.rate(),
        ffmpeg_next::format::Sample::F32(ffmpeg_next::format::sample::Type::Packed),
        target_layout,
        CALL_SAMPLE_RATE,
    ) {
        Ok(resampler) => resampler,
        Err(err) => {
            warn!(%err, "could not initialize shared audio resampler");
            return;
        }
    };

    let mut decoded = AudioFrame::empty();
    let mut resampled = AudioFrame::empty();
    let mut packet = Packet::empty();
    let mut active_generation = 0;
    loop {
        if stopped.load(Ordering::Relaxed) {
            return;
        }
        if !playing.load(Ordering::Relaxed) {
            match commands.recv_timeout(Duration::from_millis(100)) {
                Ok(AudioCommand::Play { starts_at_ms: start, position_ms, generation: next }) => {
                    starts_at_ms.store(start, Ordering::Relaxed);
                    active_generation = next;
                    seek_audio(&mut input, &mut decoder, playback_position(start, position_ms));
                    acknowledge_reset(
                        active_generation,
                        &generation,
                        &acknowledged_generation,
                        &stopped,
                    );
                    playing.store(true, Ordering::Relaxed);
                }
                Ok(AudioCommand::Pause { position_ms, generation: next }) => {
                    let _ = position_ms;
                    active_generation = next;
                    acknowledge_reset(
                        active_generation,
                        &generation,
                        &acknowledged_generation,
                        &stopped,
                    );
                }
                Ok(AudioCommand::Stop) | Err(RecvTimeoutError::Disconnected) => return,
                Err(RecvTimeoutError::Timeout) => {}
            }
            continue;
        }

        if generation.load(Ordering::Acquire) != active_generation {
            playing.store(false, Ordering::Relaxed);
            continue;
        }
        if let Ok(command) = commands.try_recv() {
            match command {
                AudioCommand::Play { starts_at_ms: start, position_ms, generation: next } => {
                    playing.store(false, Ordering::Relaxed);
                    starts_at_ms.store(start, Ordering::Relaxed);
                    active_generation = next;
                    seek_audio(&mut input, &mut decoder, playback_position(start, position_ms));
                    acknowledge_reset(
                        active_generation,
                        &generation,
                        &acknowledged_generation,
                        &stopped,
                    );
                    playing.store(true, Ordering::Relaxed);
                }
                AudioCommand::Pause { position_ms, generation: next } => {
                    let _ = position_ms;
                    playing.store(false, Ordering::Relaxed);
                    active_generation = next;
                    acknowledge_reset(
                        active_generation,
                        &generation,
                        &acknowledged_generation,
                        &stopped,
                    );
                }
                AudioCommand::Stop => return,
            }
            continue;
        }

        let mut decoded_audio = false;
        match packet.read(&mut input) {
            Ok(()) if packet.stream() == stream_index => {
                let _ = decoder.send_packet(&packet);
                while decoder.receive_frame(&mut decoded).is_ok() {
                    if decoded.channel_layout().is_empty() {
                        decoded.set_channel_layout(input_layout);
                    }
                    if let Err(err) = resampler.run(&decoded, &mut resampled) {
                        debug!(%err, "shared audio resample failed");
                        continue;
                    }
                    let count = resampled.samples().saturating_mul(AUDIO_CHANNELS as usize);
                    let bytes = resampled.data(0);
                    if bytes.len() < count.saturating_mul(4) {
                        continue;
                    }
                    let pcm = bytes[..count * 4]
                        .chunks_exact(4)
                        .map(|chunk| f32::from_ne_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]))
                        .collect::<Vec<_>>();
                    while producer.vacant_len() < pcm.len() {
                        if stopped.load(Ordering::Relaxed) || !playing.load(Ordering::Relaxed) {
                            break;
                        }
                        if generation.load(Ordering::Acquire) != active_generation {
                            break;
                        }
                        thread::sleep(Duration::from_millis(5));
                    }
                    if stopped.load(Ordering::Relaxed) {
                        return;
                    }
                    if playing.load(Ordering::Relaxed)
                        && generation.load(Ordering::Acquire) == active_generation
                    {
                        let _ = producer.push_slice(&pcm);
                    }
                    decoded_audio = true;
                }
            }
            Ok(()) => {}
            Err(FfmpegError::Eof) => {
                while producer.occupied_len() > 0
                    && playing.load(Ordering::Relaxed)
                    && !stopped.load(Ordering::Relaxed)
                {
                    thread::sleep(Duration::from_millis(10));
                }
                playing.store(false, Ordering::Relaxed);
                continue;
            }
            Err(err) => {
                debug!(%err, "shared audio packet read ended");
                playing.store(false, Ordering::Relaxed);
                continue;
            }
        }
        if !decoded_audio {
            thread::yield_now();
        }
    }
}

fn playback_position(starts_at_ms: u64, position_ms: u64) -> u64 {
    if starts_at_ms == 0 {
        position_ms
    } else {
        position_ms.saturating_add(glyph_protocol::unix_now_ms().saturating_sub(starts_at_ms))
    }
}

fn seek_audio(
    input: &mut ffmpeg_next::format::context::Input,
    decoder: &mut ffmpeg_next::codec::decoder::Audio,
    position_ms: u64,
) {
    let timestamp = position_ms.saturating_mul(1_000) as i64;
    if let Err(err) = input.seek(timestamp, ..) {
        debug!(%err, position_ms, "shared audio seek failed; decoding from current position");
    }
    decoder.flush();
}

fn acknowledge_reset(
    next: u64,
    generation: &AtomicU64,
    acknowledged: &AtomicU64,
    stopped: &AtomicBool,
) {
    let mut waited_ms = 0;
    while acknowledged.load(Ordering::Acquire) != next
        && generation.load(Ordering::Acquire) == next
        && !stopped.load(Ordering::Relaxed)
        && waited_ms < 500
    {
        thread::sleep(Duration::from_millis(5));
        waited_ms += 5;
    }
}

enum VideoCommand {
    Play { starts_at_ms: u64, position_ms: u64 },
    Pause { position_ms: u64 },
    Stop,
}

struct VideoDecoderWorker {
    commands: Sender<VideoCommand>,
    thread: Option<JoinHandle<()>>,
}

impl VideoDecoderWorker {
    fn new(
        path: PathBuf,
        frames: tokio::sync::broadcast::Sender<DecodedVideoFrame>,
    ) -> Result<Self> {
        let (commands, receiver) = mpsc::channel();
        let thread = thread::Builder::new()
            .name("glyph-shared-video".into())
            .spawn(move || decode_video_worker(path, receiver, frames))?;
        Ok(Self { commands, thread: Some(thread) })
    }

    fn play(&self, starts_at_ms: u64, position_ms: u64) {
        let _ = self.commands.send(VideoCommand::Play { starts_at_ms, position_ms });
    }

    fn pause(&self, position_ms: u64) {
        let _ = self.commands.send(VideoCommand::Pause { position_ms });
    }
}

impl Drop for VideoDecoderWorker {
    fn drop(&mut self) {
        let _ = self.commands.send(VideoCommand::Stop);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn decode_video_worker(
    path: PathBuf,
    commands: Receiver<VideoCommand>,
    frames: tokio::sync::broadcast::Sender<DecodedVideoFrame>,
) {
    let mut input = match ffmpeg_next::format::input(&path) {
        Ok(input) => input,
        Err(err) => {
            warn!(%err, path = %path.display(), "could not open shared video");
            return;
        }
    };
    let (stream_index, time_base, parameters) =
        match input.streams().best(ffmpeg_next::media::Type::Video) {
            Some(stream) => (stream.index(), stream.time_base(), stream.parameters().clone()),
            None => return,
        };
    let mut decoder =
        match CodecContext::from_parameters(parameters).and_then(|ctx| ctx.decoder().video()) {
            Ok(decoder) => decoder,
            Err(err) => {
                warn!(%err, "could not initialize shared video decoder");
                return;
            }
        };
    let source_width = decoder.width();
    let source_height = decoder.height();
    let scale =
        (1_920.0 / source_width.max(1) as f32).min(1_080.0 / source_height.max(1) as f32).min(1.0);
    let output_width = ((source_width as f32 * scale).round() as u32).max(1);
    let output_height = ((source_height as f32 * scale).round() as u32).max(1);
    let mut scaler = match SwsContext::get(
        decoder.format(),
        source_width,
        source_height,
        Pixel::RGBA,
        output_width,
        output_height,
        SwsFlags::BILINEAR,
    ) {
        Ok(scaler) => scaler,
        Err(err) => {
            warn!(%err, "could not initialize shared video scaler");
            return;
        }
    };

    let mut playing = false;
    let mut starts_at_ms = 0;
    let mut position_ms = 0;
    let mut pending_seek = true;
    let mut packet = Packet::empty();
    loop {
        if let Ok(command) = commands.try_recv() {
            match command {
                VideoCommand::Play { starts_at_ms: start, position_ms: position } => {
                    starts_at_ms = if start == 0 { glyph_protocol::unix_now_ms() } else { start };
                    position_ms = position;
                    playing = true;
                    pending_seek = true;
                }
                VideoCommand::Pause { position_ms: position } => {
                    playing = false;
                    position_ms = position;
                }
                VideoCommand::Stop => return,
            }
        }

        if !playing {
            match commands.recv_timeout(Duration::from_millis(100)) {
                Ok(VideoCommand::Play { starts_at_ms: start, position_ms: position }) => {
                    starts_at_ms = if start == 0 { glyph_protocol::unix_now_ms() } else { start };
                    position_ms = position;
                    playing = true;
                    pending_seek = true;
                }
                Ok(VideoCommand::Pause { position_ms: position }) => position_ms = position,
                Ok(VideoCommand::Stop) | Err(RecvTimeoutError::Disconnected) => return,
                Err(RecvTimeoutError::Timeout) => {}
            }
            continue;
        }

        if pending_seek {
            let target_us = position_ms.saturating_mul(1_000) as i64;
            if let Err(err) = input.seek(target_us, ..) {
                debug!(%err, position_ms, "shared video seek failed; decoding from current position");
            }
            decoder.flush();
            pending_seek = false;
        }

        match packet.read(&mut input) {
            Ok(()) if packet.stream() == stream_index => {
                if let Err(err) = decoder.send_packet(&packet) {
                    if !matches!(err, FfmpegError::Other { errno } if errno == ffmpeg_next::util::error::EAGAIN)
                    {
                        debug!(%err, "shared video packet decode failed");
                    }
                }
                let mut frame = VideoFrame::empty();
                while decoder.receive_frame(&mut frame).is_ok() {
                    let pts = frame.timestamp().or_else(|| frame.pts()).unwrap_or(0);
                    let pts_ms = (pts as i128 * time_base.numerator() as i128 * 1_000
                        / time_base.denominator().max(1) as i128)
                        .max(0) as u64;
                    if pts_ms < position_ms {
                        continue;
                    }
                    let delay = loop {
                        if let Ok(command) = commands.try_recv() {
                            match command {
                                VideoCommand::Play {
                                    starts_at_ms: start,
                                    position_ms: position,
                                } => {
                                    starts_at_ms = start;
                                    position_ms = position;
                                    pending_seek = true;
                                    break None;
                                }
                                VideoCommand::Pause { position_ms: position } => {
                                    playing = false;
                                    position_ms = position;
                                    break None;
                                }
                                VideoCommand::Stop => return,
                            }
                        }
                        let timeline = if starts_at_ms == 0 {
                            glyph_protocol::unix_now_ms()
                        } else {
                            glyph_protocol::unix_now_ms().saturating_sub(starts_at_ms)
                        };
                        let target = position_ms.saturating_add(timeline);
                        if starts_at_ms == 0 || glyph_protocol::unix_now_ms() >= starts_at_ms {
                            if pts_ms <= target {
                                break Some(Duration::ZERO);
                            }
                            break Some(Duration::from_millis((pts_ms - target).min(20)));
                        }
                        break Some(Duration::from_millis(20));
                    };
                    let Some(delay) = delay else { break };
                    if pending_seek || !playing {
                        break;
                    }
                    if !delay.is_zero() {
                        thread::sleep(delay);
                        continue;
                    }

                    let width = output_width;
                    let height = output_height;
                    if width == 0 || height == 0 {
                        continue;
                    }
                    let mut rgba_frame = VideoFrame::empty();
                    if scaler.run(&frame, &mut rgba_frame).is_err() {
                        continue;
                    }
                    let row_bytes = width as usize * 4;
                    let stride = rgba_frame.stride(0);
                    let data = rgba_frame.data(0);
                    let mut rgba = vec![0; row_bytes * height as usize];
                    for y in 0..height as usize {
                        let src_start = y * stride;
                        let dst_start = y * row_bytes;
                        let available = data.len().saturating_sub(src_start).min(row_bytes);
                        if available < row_bytes {
                            break;
                        }
                        rgba[dst_start..dst_start + row_bytes]
                            .copy_from_slice(&data[src_start..src_start + row_bytes]);
                    }
                    let _ = frames.send(DecodedVideoFrame { width, height, rgba });
                }
            }
            Ok(()) => {}
            Err(FfmpegError::Eof) => {
                playing = false;
                position_ms = 0;
                pending_seek = true;
            }
            Err(err) => {
                debug!(%err, "shared video packet read ended");
                playing = false;
            }
        }
    }
}
