//! Voice media over a dedicated iroh ALPN.
//!
//! Signaling (invite/accept/reject/hangup) stays on `glyph/dm/1`. After
//! accept, the caller dials `glyph/call/1` and both sides exchange 20 ms
//! frames of 16 kHz mono PCM16. NAT traversal is iroh's job.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use std::collections::HashMap;

use glyph_protocol::{
    AudioChannelsMode, CALL_ALPN, CallMedia, CallMediaStats, EndpointId, MediaConfig,
};
use iroh::Endpoint;
use iroh::endpoint::{Connection, RecvStream, SendStream};
use iroh::protocol::{AcceptError, ProtocolHandler};
use tokio::sync::Mutex;
use tokio::time::interval;
use tracing::{debug, info, warn};

use crate::addr::{PeerBook, glyph_id};
use crate::error::{NetError, Result};
use crate::events::NetEvent;
use crate::framing::{read_frame, write_frame};
use crate::media::{
    AudioDecoder, AudioEncoder, AudioFilterProcessor, JitterBuffer, JitterOutput, VideoDecoder,
    detect_hardware_encoder_name, spawn_video_pipeline,
};

pub const SAMPLE_RATE: u32 = 16_000;
pub const FRAME_SAMPLES: usize = 320; // 20 ms
const TAG_AUDIO_OPUS: u8 = 0x01;
const TAG_VIDEO_FRAME: u8 = 0x02;
const TAG_VIDEO_PLI: u8 = 0x03;

#[derive(Clone)]
pub struct CallProtocol {
    inner: Arc<CallInner>,
}

struct CallInner {
    endpoint: Endpoint,
    events: async_channel::Sender<NetEvent>,
    video_tx: async_channel::Sender<crate::events::VideoFrame>,
    session: Mutex<Option<LiveCall>>,
    muted: Arc<AtomicBool>,
    audio_devices: Arc<parking_lot::RwLock<(Option<String>, Option<String>)>>,
    media_config: Arc<parking_lot::RwLock<MediaConfig>>,
    peer_book: PeerBook,
    active_media: Arc<parking_lot::RwLock<HashMap<EndpointId, CallMedia>>>,
}

struct LiveCall {
    peer: EndpointId,
    stop: Arc<AtomicBool>,
}

impl std::fmt::Debug for CallProtocol {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CallProtocol").finish_non_exhaustive()
    }
}

impl CallProtocol {
    pub fn new(
        endpoint: Endpoint,
        events: async_channel::Sender<NetEvent>,
        video_tx: async_channel::Sender<crate::events::VideoFrame>,
        peer_book: PeerBook,
    ) -> Self {
        Self {
            inner: Arc::new(CallInner {
                endpoint,
                events,
                video_tx,
                session: Mutex::new(None),
                muted: Arc::new(AtomicBool::new(false)),
                audio_devices: Arc::new(parking_lot::RwLock::new((None, None))),
                media_config: Arc::new(parking_lot::RwLock::new(MediaConfig::default())),
                peer_book,
                active_media: Arc::new(parking_lot::RwLock::new(HashMap::new())),
            }),
        }
    }

    pub fn set_call_media(&self, peer: EndpointId, media: CallMedia) {
        self.inner.active_media.write().insert(peer, media);
    }

    pub fn set_audio_devices(&self, input: Option<String>, output: Option<String>) {
        *self.inner.audio_devices.write() = (input, output);
    }

    pub fn set_media_config(&self, config: MediaConfig) {
        *self.inner.media_config.write() = config;
    }

    #[allow(dead_code)]
    pub fn media_config(&self) -> MediaConfig {
        self.inner.media_config.read().clone()
    }

    pub async fn set_muted(&self, muted: bool) {
        self.inner.muted.store(muted, Ordering::Relaxed);
    }

    pub async fn hangup(&self) {
        self.inner.active_media.write().clear();
        if let Some(live) = self.inner.session.lock().await.take() {
            live.stop.store(true, Ordering::Relaxed);
        }
    }

    /// Caller side: dial the callee after they accepted.
    pub async fn dial(&self, peer: EndpointId) -> Result<()> {
        let addr = self.inner.peer_book.get_or_create(peer)?;
        info!(%peer, ?addr, "dialing call media");
        let conn = self
            .inner
            .endpoint
            .connect(addr, CALL_ALPN)
            .await
            .map_err(|e| NetError::Connect(e.to_string()))?;
        let (send, recv) = conn.open_bi().await.map_err(|e| NetError::Connect(e.to_string()))?;
        self.spawn_media(peer, conn, send, recv).await
    }

    async fn spawn_media(
        &self,
        peer: EndpointId,
        conn: Connection,
        send: SendStream,
        recv: RecvStream,
    ) -> Result<()> {
        for path in conn.paths().iter() {
            match path.remote_addr() {
                iroh::TransportAddr::Ip(ip) => {
                    self.inner.peer_book.add_ip(peer, *ip);
                }
                iroh::TransportAddr::Relay(relay) => {
                    self.inner.peer_book.add_relay(peer, relay.clone());
                }
                _ => {}
            }
        }
        let stop = Arc::new(AtomicBool::new(false));
        {
            let mut slot = self.inner.session.lock().await;
            if let Some(existing) = slot.take() {
                existing.stop.store(true, Ordering::Relaxed);
            }
            *slot = Some(LiveCall { peer, stop: stop.clone() });
        }
        let muted = self.inner.muted.clone();
        muted.store(false, Ordering::Relaxed);
        let events = self.inner.events.clone();
        let session = self.inner.clone();
        let (in_dev, out_dev) = self.inner.audio_devices.read().clone();
        let media_config = self.inner.media_config.clone();

        let media = self.inner.active_media.read().get(&peer).copied().unwrap_or(CallMedia::Audio);
        let video_enabled = matches!(media, CallMedia::AudioVideo);

        let video_tx = self.inner.video_tx.clone();

        tokio::spawn(async move {
            let _ = events.send(NetEvent::CallConnected { peer }).await;
            if let Err(err) = pump_media(
                peer,
                send,
                recv,
                stop.clone(),
                muted,
                events.clone(),
                video_tx,
                in_dev,
                out_dev,
                media_config,
                video_enabled,
            )
            .await
            {
                debug!(%peer, %err, "call media ended");
            }
            stop.store(true, Ordering::Relaxed);
            let mut slot = session.session.lock().await;
            if slot.as_ref().map(|s| s.peer) == Some(peer) {
                *slot = None;
            }
            conn.close(0u32.into(), b"hangup");
            let _ = events.send(NetEvent::CallEnded { peer }).await;
        });
        Ok(())
    }
}

impl ProtocolHandler for CallProtocol {
    async fn accept(&self, connection: Connection) -> std::result::Result<(), AcceptError> {
        let peer = glyph_id(connection.remote_id());
        info!(%peer, "accepted call media");
        let (send, recv) = connection.accept_bi().await?;
        self.spawn_media(peer, connection, send, recv)
            .await
            .map_err(|e| AcceptError::from(std::io::Error::other(e.to_string())))?;
        Ok(())
    }
}

#[allow(clippy::too_many_arguments)]
async fn pump_media(
    peer: EndpointId,
    mut send: SendStream,
    mut recv: RecvStream,
    stop: Arc<AtomicBool>,
    muted: Arc<AtomicBool>,
    events: async_channel::Sender<NetEvent>,
    video_tx: async_channel::Sender<crate::events::VideoFrame>,
    in_device: Option<String>,
    out_device: Option<String>,
    media_config: Arc<parking_lot::RwLock<MediaConfig>>,
    video_enabled: bool,
) -> Result<()> {
    let media_cfg = media_config.read().clone();
    let is_stereo = matches!(media_cfg.audio_channels, AudioChannelsMode::Stereo);
    let opus_channels =
        if is_stereo { audiopus::Channels::Stereo } else { audiopus::Channels::Mono };
    let channels_u16: u16 = if is_stereo { 2 } else { 1 };
    let frame_samples = FRAME_SAMPLES * (channels_u16 as usize);
    let target_bitrate = media_cfg.audio_quality.bitrate_bps(channels_u16);

    let (capture_rx, playback_tx, _audio) = spawn_audio(stop.clone(), muted, in_device, out_device);
    let mut audio_enc = AudioEncoder::with_config(opus_channels, target_bitrate).ok();
    let mut audio_dec = AudioDecoder::with_channels(opus_channels).ok();
    let mut video_dec = if video_enabled { VideoDecoder::new().ok() } else { None };
    let mut filter_proc =
        AudioFilterProcessor::with_channels(media_cfg.ffmpeg_filters.clone(), SAMPLE_RATE as f32, channels_u16);

    let mut audio_jitter: JitterBuffer<Vec<u8>> = JitterBuffer::new(Duration::from_millis(40), 50);

    let (video_w, video_h) = media_cfg.video_quality.dimensions();
    let (mut video_rx, pli_signal, active_encoder_label) = if video_enabled {
        let (rx, pli, label) = spawn_video_pipeline(stop.clone(), video_w, video_h);
        (Some(rx), pli, label)
    } else {
        (None, Arc::new(AtomicBool::new(false)), Arc::new(parking_lot::RwLock::new(String::new())))
    };

    let mut audio_ticker = interval(Duration::from_millis(20));
    let mut stats_ticker = interval(Duration::from_millis(1000));
    let mut audio_seq = 0u32;

    let mut sec_audio_tx_bytes: u32 = 0;
    let mut sec_audio_tx_packets: u32 = 0;
    let mut sec_audio_rx_bytes: u32 = 0;
    let mut sec_audio_rx_packets: u32 = 0;
    let mut sec_audio_rx_loss: u32 = 0;
    let mut sec_video_tx_bytes: u32 = 0;
    let mut sec_video_tx_frames: u32 = 0;
    let mut sec_video_rx_bytes: u32 = 0;
    let mut sec_video_rx_frames: u32 = 0;
    let mut last_rx_w: u32 = 0;
    let mut last_rx_h: u32 = 0;

    loop {
        if stop.load(Ordering::Relaxed) {
            break;
        }

        tokio::select! {
            // Periodic 1-second call statistics emission
            _ = stats_ticker.tick() => {
                let total_rx = sec_audio_rx_packets + sec_audio_rx_loss;
                let loss_pct = if total_rx > 0 {
                    (sec_audio_rx_loss as f32 / total_rx as f32) * 100.0
                } else {
                    0.0
                };

                let enc_name = if video_enabled {
                    let name = active_encoder_label.read().clone();
                    if name.is_empty() {
                        detect_hardware_encoder_name()
                    } else {
                        name
                    }
                } else {
                    "Disabled".to_string()
                };

                let stats = CallMediaStats {
                    audio_tx_bitrate_kbps: (sec_audio_tx_bytes * 8) / 1000,
                    audio_tx_channels: channels_u16 as u8,
                    audio_tx_sample_rate: SAMPLE_RATE,
                    audio_tx_packets_per_sec: sec_audio_tx_packets,
                    audio_rx_bitrate_kbps: (sec_audio_rx_bytes * 8) / 1000,
                    audio_rx_channels: channels_u16 as u8,
                    audio_rx_packets_per_sec: sec_audio_rx_packets,
                    audio_rx_loss_percent: loss_pct,
                    audio_jitter_ms: 40,
                    video_tx_enabled: video_enabled && sec_video_tx_frames > 0,
                    video_tx_width: if video_enabled { video_w as u32 } else { 0 },
                    video_tx_height: if video_enabled { video_h as u32 } else { 0 },
                    video_tx_fps: sec_video_tx_frames,
                    video_tx_bitrate_kbps: (sec_video_tx_bytes * 8) / 1000,
                    video_tx_encoder: enc_name,
                    video_rx_enabled: video_enabled && sec_video_rx_frames > 0,
                    video_rx_width: last_rx_w,
                    video_rx_height: last_rx_h,
                    video_rx_fps: sec_video_rx_frames,
                    video_rx_bitrate_kbps: (sec_video_rx_bytes * 8) / 1000,
                };
                let _ = events.send(NetEvent::CallStats { peer, stats }).await;

                sec_audio_tx_bytes = 0;
                sec_audio_tx_packets = 0;
                sec_audio_rx_bytes = 0;
                sec_audio_rx_packets = 0;
                sec_audio_rx_loss = 0;
                sec_video_tx_bytes = 0;
                sec_video_tx_frames = 0;
                sec_video_rx_bytes = 0;
                sec_video_rx_frames = 0;

                // Sync dynamic audio bitrate and ffmpeg filters if modified during call
                let live_cfg = media_config.read().clone();
                let live_bitrate = live_cfg.audio_quality.bitrate_bps(channels_u16);
                if let Some(enc) = audio_enc.as_mut()
                    && enc.bitrate_bps() != live_bitrate
                {
                    let _ = enc.set_bitrate(live_bitrate);
                }
                filter_proc.update_pipeline(live_cfg.ffmpeg_filters);
            }

            // Audio transmit tick (every 20ms)
            _ = audio_ticker.tick() => {
                let raw_pcm = match capture_rx.try_recv() {
                    Ok(frame) => frame,
                    Err(_) => vec![0i16; frame_samples],
                };
                let pcm = filter_proc.process(&raw_pcm);

                if let Some(enc) = audio_enc.as_mut() {
                    if let Ok(opus_bytes) = enc.encode(&pcm) {
                        let mut packet = Vec::with_capacity(1 + 4 + opus_bytes.len());
                        packet.push(TAG_AUDIO_OPUS);
                        packet.extend_from_slice(&audio_seq.to_le_bytes());
                        packet.extend_from_slice(&opus_bytes);
                        audio_seq = audio_seq.wrapping_add(1);
                        sec_audio_tx_bytes = sec_audio_tx_bytes.saturating_add(packet.len() as u32);
                        sec_audio_tx_packets = sec_audio_tx_packets.saturating_add(1);
                        if let Err(err) = write_frame(&mut send, &packet).await {
                            debug!(%err, "audio send error");
                            break;
                        }
                    }
                } else {
                    // Fallback to raw PCM
                    let mut packet = Vec::with_capacity(4 + pcm.len() * 2);
                    packet.extend_from_slice(&audio_seq.to_le_bytes());
                    for s in pcm {
                        packet.extend_from_slice(&s.to_le_bytes());
                    }
                    audio_seq = audio_seq.wrapping_add(1);
                    sec_audio_tx_bytes = sec_audio_tx_bytes.saturating_add(packet.len() as u32);
                    sec_audio_tx_packets = sec_audio_tx_packets.saturating_add(1);
                    if let Err(err) = write_frame(&mut send, &packet).await {
                        debug!(%err, "audio send error");
                        break;
                    }
                }

                // Audio playout from JitterBuffer
                match audio_jitter.pop() {
                    JitterOutput::Frame(packet) => {
                        if let Some(dec) = audio_dec.as_mut()
                            && let Ok(decoded_pcm) = dec.decode(&packet)
                        {
                            let _ = playback_tx.send(decoded_pcm);
                        }
                    }
                    JitterOutput::Loss => {
                        sec_audio_rx_loss = sec_audio_rx_loss.saturating_add(1);
                        if let Some(dec) = audio_dec.as_mut()
                            && let Ok(plc_pcm) = dec.decode_loss()
                        {
                            let _ = playback_tx.send(plc_pcm);
                        }
                    }
                    JitterOutput::Empty => {}
                }
            }

            // Video transmit (as soon as video encoder finishes a frame)
            video_pkt = async {
                if let Some(ref mut rx) = video_rx {
                    rx.recv().await
                } else {
                    std::future::pending().await
                }
            } => {
                if let Some(pkt) = video_pkt {
                    let mut packet = Vec::with_capacity(1 + 4 + 1 + pkt.data.len());
                    packet.push(TAG_VIDEO_FRAME);
                    packet.extend_from_slice(&pkt.seq.to_le_bytes());
                    packet.push(if pkt.is_keyframe { 1 } else { 0 });
                    packet.extend_from_slice(&pkt.data);
                    sec_video_tx_bytes = sec_video_tx_bytes.saturating_add(packet.len() as u32);
                    sec_video_tx_frames = sec_video_tx_frames.saturating_add(1);
                    if let Err(err) = write_frame(&mut send, &packet).await {
                        debug!(%err, "video send error");
                        break;
                    }
                }
            }

            // Inbound frame from peer
            frame = read_frame(&mut recv) => {
                match frame {
                    Ok(bytes) => {
                        if bytes.is_empty() {
                            continue;
                        }
                        match bytes[0] {
                            TAG_AUDIO_OPUS if bytes.len() >= 5 => {
                                let seq = u32::from_le_bytes([bytes[1], bytes[2], bytes[3], bytes[4]]);
                                let payload = bytes[5..].to_vec();
                                sec_audio_rx_bytes = sec_audio_rx_bytes.saturating_add(bytes.len() as u32);
                                sec_audio_rx_packets = sec_audio_rx_packets.saturating_add(1);
                                audio_jitter.push(seq, payload);
                            }
                            TAG_VIDEO_FRAME if bytes.len() >= 6 => {
                                let _seq = u32::from_le_bytes([bytes[1], bytes[2], bytes[3], bytes[4]]);
                                let _is_keyframe = bytes[5] == 1;
                                let video_data = &bytes[6..];
                                sec_video_rx_bytes = sec_video_rx_bytes.saturating_add(bytes.len() as u32);
                                sec_video_rx_frames = sec_video_rx_frames.saturating_add(1);
                                if let Some(dec) = video_dec.as_mut() {
                                    match dec.decode(video_data) {
                                        Ok(Some(video_frame)) => {
                                            last_rx_w = video_frame.width;
                                            last_rx_h = video_frame.height;
                                            let _ = video_tx.try_send(crate::events::VideoFrame {
                                                peer,
                                                width: video_frame.width,
                                                height: video_frame.height,
                                                rgba: video_frame.rgba,
                                            });
                                        }
                                        Ok(None) => {}
                                        Err(err) => {
                                            debug!(%err, "video decode error, requesting keyframe");
                                            let pli_packet = vec![TAG_VIDEO_PLI];
                                            let _ = write_frame(&mut send, &pli_packet).await;
                                        }
                                    }
                                }
                            }
                            TAG_VIDEO_PLI => {
                                debug!(%peer, "received PLI keyframe request");
                                pli_signal.store(true, Ordering::Relaxed);
                            }
                            _ => {
                                // Legacy raw PCM compatibility
                                if bytes.len() >= 4 {
                                    sec_audio_rx_bytes = sec_audio_rx_bytes.saturating_add(bytes.len() as u32);
                                    sec_audio_rx_packets = sec_audio_rx_packets.saturating_add(1);
                                    let mut pcm = Vec::with_capacity((bytes.len() - 4) / 2);
                                    let mut i = 4;
                                    while i + 1 < bytes.len() {
                                        pcm.push(i16::from_le_bytes([bytes[i], bytes[i + 1]]));
                                        i += 2;
                                    }
                                    let _ = playback_tx.send(pcm);
                                }
                            }
                        }
                    }
                    Err(_) => break,
                }
            }
        }
    }

    stop.store(true, Ordering::Relaxed);
    Ok(())
}

struct AudioGuard {
    stop: Arc<AtomicBool>,
}

impl Drop for AudioGuard {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

fn spawn_audio(
    stop: Arc<AtomicBool>,
    muted: Arc<AtomicBool>,
    in_device: Option<String>,
    out_device: Option<String>,
) -> (std::sync::mpsc::Receiver<Vec<i16>>, std::sync::mpsc::SyncSender<Vec<i16>>, AudioGuard) {
    let (cap_tx, cap_rx) = std::sync::mpsc::sync_channel::<Vec<i16>>(8);
    let (play_tx, play_rx) = std::sync::mpsc::sync_channel::<Vec<i16>>(8);
    let stop_thread = stop.clone();

    std::thread::Builder::new()
        .name("glyph-audio".into())
        .spawn(move || {
            if let Err(err) =
                run_cpal(stop_thread.clone(), muted, in_device, out_device, cap_tx, play_rx)
            {
                warn!(%err, "audio devices unavailable, call is silent");
                while !stop_thread.load(Ordering::Relaxed) {
                    std::thread::sleep(Duration::from_millis(50));
                }
            }
        })
        .ok();

    (cap_rx, play_tx, AudioGuard { stop })
}

fn try_build_input_stream(
    device: &cpal::Device,
    stream_cfg: &cpal::StreamConfig,
    format: cpal::SampleFormat,
    stop: Arc<AtomicBool>,
    muted: Arc<AtomicBool>,
    cap_tx: std::sync::mpsc::SyncSender<Vec<i16>>,
) -> std::result::Result<cpal::Stream, cpal::BuildStreamError> {
    use crate::media::device::build_input_stream_with_buffer_fallbacks;

    let in_ch = stream_cfg.channels;
    let in_rate = stream_cfg.sample_rate.0;

    match format {
        cpal::SampleFormat::F32 => {
            let stop = stop.clone();
            let muted = muted.clone();
            let cap_tx = cap_tx.clone();
            let cb_factory = move || {
                let stop = stop.clone();
                let muted = muted.clone();
                let cap_tx = cap_tx.clone();
                let mut in_acc: Vec<i16> = Vec::new();
                Box::new(move |data: &[f32], _: &cpal::InputCallbackInfo| {
                    if stop.load(Ordering::Relaxed) || muted.load(Ordering::Relaxed) {
                        return;
                    }
                    let mono = downsample_mono(data, in_ch, in_rate, SAMPLE_RATE);
                    in_acc.extend_from_slice(&mono);
                    while in_acc.len() >= FRAME_SAMPLES {
                        let frame: Vec<i16> = in_acc.drain(..FRAME_SAMPLES).collect();
                        let _ = cap_tx.try_send(frame);
                    }
                }) as Box<dyn FnMut(&[f32], &cpal::InputCallbackInfo) + Send>
            };
            build_input_stream_with_buffer_fallbacks(
                device,
                stream_cfg,
                cb_factory,
                |err| warn!(%err, "input stream error"),
            )
        }
        cpal::SampleFormat::I16 => {
            let stop = stop.clone();
            let muted = muted.clone();
            let cap_tx = cap_tx.clone();
            let cb_factory = move || {
                let stop = stop.clone();
                let muted = muted.clone();
                let cap_tx = cap_tx.clone();
                let mut in_acc: Vec<i16> = Vec::new();
                Box::new(move |data: &[i16], _: &cpal::InputCallbackInfo| {
                    if stop.load(Ordering::Relaxed) || muted.load(Ordering::Relaxed) {
                        return;
                    }
                    let f32_data: Vec<f32> = data.iter().map(|&s| s as f32 / 32768.0).collect();
                    let mono = downsample_mono(&f32_data, in_ch, in_rate, SAMPLE_RATE);
                    in_acc.extend_from_slice(&mono);
                    while in_acc.len() >= FRAME_SAMPLES {
                        let frame: Vec<i16> = in_acc.drain(..FRAME_SAMPLES).collect();
                        let _ = cap_tx.try_send(frame);
                    }
                }) as Box<dyn FnMut(&[i16], &cpal::InputCallbackInfo) + Send>
            };
            build_input_stream_with_buffer_fallbacks(
                device,
                stream_cfg,
                cb_factory,
                |err| warn!(%err, "input stream error"),
            )
        }
        cpal::SampleFormat::I32 => {
            let stop = stop.clone();
            let muted = muted.clone();
            let cap_tx = cap_tx.clone();
            let cb_factory = move || {
                let stop = stop.clone();
                let muted = muted.clone();
                let cap_tx = cap_tx.clone();
                let mut in_acc: Vec<i16> = Vec::new();
                Box::new(move |data: &[i32], _: &cpal::InputCallbackInfo| {
                    if stop.load(Ordering::Relaxed) || muted.load(Ordering::Relaxed) {
                        return;
                    }
                    let f32_data: Vec<f32> =
                        data.iter().map(|&s| s as f32 / 2_147_483_648.0).collect();
                    let mono = downsample_mono(&f32_data, in_ch, in_rate, SAMPLE_RATE);
                    in_acc.extend_from_slice(&mono);
                    while in_acc.len() >= FRAME_SAMPLES {
                        let frame: Vec<i16> = in_acc.drain(..FRAME_SAMPLES).collect();
                        let _ = cap_tx.try_send(frame);
                    }
                }) as Box<dyn FnMut(&[i32], &cpal::InputCallbackInfo) + Send>
            };
            build_input_stream_with_buffer_fallbacks(
                device,
                stream_cfg,
                cb_factory,
                |err| warn!(%err, "input stream error"),
            )
        }
        cpal::SampleFormat::U16 => {
            let stop = stop.clone();
            let muted = muted.clone();
            let cap_tx = cap_tx.clone();
            let cb_factory = move || {
                let stop = stop.clone();
                let muted = muted.clone();
                let cap_tx = cap_tx.clone();
                let mut in_acc: Vec<i16> = Vec::new();
                Box::new(move |data: &[u16], _: &cpal::InputCallbackInfo| {
                    if stop.load(Ordering::Relaxed) || muted.load(Ordering::Relaxed) {
                        return;
                    }
                    let f32_data: Vec<f32> =
                        data.iter().map(|&s| (s as f32 - 32768.0) / 32768.0).collect();
                    let mono = downsample_mono(&f32_data, in_ch, in_rate, SAMPLE_RATE);
                    in_acc.extend_from_slice(&mono);
                    while in_acc.len() >= FRAME_SAMPLES {
                        let frame: Vec<i16> = in_acc.drain(..FRAME_SAMPLES).collect();
                        let _ = cap_tx.try_send(frame);
                    }
                }) as Box<dyn FnMut(&[u16], &cpal::InputCallbackInfo) + Send>
            };
            build_input_stream_with_buffer_fallbacks(
                device,
                stream_cfg,
                cb_factory,
                |err| warn!(%err, "input stream error"),
            )
        }
        cpal::SampleFormat::U8 => {
            let stop = stop.clone();
            let muted = muted.clone();
            let cap_tx = cap_tx.clone();
            let cb_factory = move || {
                let stop = stop.clone();
                let muted = muted.clone();
                let cap_tx = cap_tx.clone();
                let mut in_acc: Vec<i16> = Vec::new();
                Box::new(move |data: &[u8], _: &cpal::InputCallbackInfo| {
                    if stop.load(Ordering::Relaxed) || muted.load(Ordering::Relaxed) {
                        return;
                    }
                    let f32_data: Vec<f32> =
                        data.iter().map(|&s| (s as f32 - 128.0) / 128.0).collect();
                    let mono = downsample_mono(&f32_data, in_ch, in_rate, SAMPLE_RATE);
                    in_acc.extend_from_slice(&mono);
                    while in_acc.len() >= FRAME_SAMPLES {
                        let frame: Vec<i16> = in_acc.drain(..FRAME_SAMPLES).collect();
                        let _ = cap_tx.try_send(frame);
                    }
                }) as Box<dyn FnMut(&[u8], &cpal::InputCallbackInfo) + Send>
            };
            build_input_stream_with_buffer_fallbacks(
                device,
                stream_cfg,
                cb_factory,
                |err| warn!(%err, "input stream error"),
            )
        }
        cpal::SampleFormat::I8 => {
            let stop = stop.clone();
            let muted = muted.clone();
            let cap_tx = cap_tx.clone();
            let cb_factory = move || {
                let stop = stop.clone();
                let muted = muted.clone();
                let cap_tx = cap_tx.clone();
                let mut in_acc: Vec<i16> = Vec::new();
                Box::new(move |data: &[i8], _: &cpal::InputCallbackInfo| {
                    if stop.load(Ordering::Relaxed) || muted.load(Ordering::Relaxed) {
                        return;
                    }
                    let f32_data: Vec<f32> = data.iter().map(|&s| s as f32 / 128.0).collect();
                    let mono = downsample_mono(&f32_data, in_ch, in_rate, SAMPLE_RATE);
                    in_acc.extend_from_slice(&mono);
                    while in_acc.len() >= FRAME_SAMPLES {
                        let frame: Vec<i16> = in_acc.drain(..FRAME_SAMPLES).collect();
                        let _ = cap_tx.try_send(frame);
                    }
                }) as Box<dyn FnMut(&[i8], &cpal::InputCallbackInfo) + Send>
            };
            build_input_stream_with_buffer_fallbacks(
                device,
                stream_cfg,
                cb_factory,
                |err| warn!(%err, "input stream error"),
            )
        }
        cpal::SampleFormat::F64 => {
            let stop = stop.clone();
            let muted = muted.clone();
            let cap_tx = cap_tx.clone();
            let cb_factory = move || {
                let stop = stop.clone();
                let muted = muted.clone();
                let cap_tx = cap_tx.clone();
                let mut in_acc: Vec<i16> = Vec::new();
                Box::new(move |data: &[f64], _: &cpal::InputCallbackInfo| {
                    if stop.load(Ordering::Relaxed) || muted.load(Ordering::Relaxed) {
                        return;
                    }
                    let f32_data: Vec<f32> = data.iter().map(|&s| s as f32).collect();
                    let mono = downsample_mono(&f32_data, in_ch, in_rate, SAMPLE_RATE);
                    in_acc.extend_from_slice(&mono);
                    while in_acc.len() >= FRAME_SAMPLES {
                        let frame: Vec<i16> = in_acc.drain(..FRAME_SAMPLES).collect();
                        let _ = cap_tx.try_send(frame);
                    }
                }) as Box<dyn FnMut(&[f64], &cpal::InputCallbackInfo) + Send>
            };
            build_input_stream_with_buffer_fallbacks(
                device,
                stream_cfg,
                cb_factory,
                |err| warn!(%err, "input stream error"),
            )
        }
        cpal::SampleFormat::I64 => {
            let stop = stop.clone();
            let muted = muted.clone();
            let cap_tx = cap_tx.clone();
            let cb_factory = move || {
                let stop = stop.clone();
                let muted = muted.clone();
                let cap_tx = cap_tx.clone();
                let mut in_acc: Vec<i16> = Vec::new();
                Box::new(move |data: &[i64], _: &cpal::InputCallbackInfo| {
                    if stop.load(Ordering::Relaxed) || muted.load(Ordering::Relaxed) {
                        return;
                    }
                    let f32_data: Vec<f32> = data
                        .iter()
                        .map(|&s| (s as f64 / 9_223_372_036_854_775_808.0) as f32)
                        .collect();
                    let mono = downsample_mono(&f32_data, in_ch, in_rate, SAMPLE_RATE);
                    in_acc.extend_from_slice(&mono);
                    while in_acc.len() >= FRAME_SAMPLES {
                        let frame: Vec<i16> = in_acc.drain(..FRAME_SAMPLES).collect();
                        let _ = cap_tx.try_send(frame);
                    }
                }) as Box<dyn FnMut(&[i64], &cpal::InputCallbackInfo) + Send>
            };
            build_input_stream_with_buffer_fallbacks(
                device,
                stream_cfg,
                cb_factory,
                |err| warn!(%err, "input stream error"),
            )
        }
        cpal::SampleFormat::U32 => {
            let stop = stop.clone();
            let muted = muted.clone();
            let cap_tx = cap_tx.clone();
            let cb_factory = move || {
                let stop = stop.clone();
                let muted = muted.clone();
                let cap_tx = cap_tx.clone();
                let mut in_acc: Vec<i16> = Vec::new();
                Box::new(move |data: &[u32], _: &cpal::InputCallbackInfo| {
                    if stop.load(Ordering::Relaxed) || muted.load(Ordering::Relaxed) {
                        return;
                    }
                    let f32_data: Vec<f32> = data
                        .iter()
                        .map(|&s| ((s as f64 - 2_147_483_648.0) / 2_147_483_648.0) as f32)
                        .collect();
                    let mono = downsample_mono(&f32_data, in_ch, in_rate, SAMPLE_RATE);
                    in_acc.extend_from_slice(&mono);
                    while in_acc.len() >= FRAME_SAMPLES {
                        let frame: Vec<i16> = in_acc.drain(..FRAME_SAMPLES).collect();
                        let _ = cap_tx.try_send(frame);
                    }
                }) as Box<dyn FnMut(&[u32], &cpal::InputCallbackInfo) + Send>
            };
            build_input_stream_with_buffer_fallbacks(
                device,
                stream_cfg,
                cb_factory,
                |err| warn!(%err, "input stream error"),
            )
        }
        cpal::SampleFormat::U64 => {
            let stop = stop.clone();
            let muted = muted.clone();
            let cap_tx = cap_tx.clone();
            let cb_factory = move || {
                let stop = stop.clone();
                let muted = muted.clone();
                let cap_tx = cap_tx.clone();
                let mut in_acc: Vec<i16> = Vec::new();
                Box::new(move |data: &[u64], _: &cpal::InputCallbackInfo| {
                    if stop.load(Ordering::Relaxed) || muted.load(Ordering::Relaxed) {
                        return;
                    }
                    let f32_data: Vec<f32> = data
                        .iter()
                        .map(|&s| {
                            ((s as f64 - 9_223_372_036_854_775_808.0)
                                / 9_223_372_036_854_775_808.0) as f32
                        })
                        .collect();
                    let mono = downsample_mono(&f32_data, in_ch, in_rate, SAMPLE_RATE);
                    in_acc.extend_from_slice(&mono);
                    while in_acc.len() >= FRAME_SAMPLES {
                        let frame: Vec<i16> = in_acc.drain(..FRAME_SAMPLES).collect();
                        let _ = cap_tx.try_send(frame);
                    }
                }) as Box<dyn FnMut(&[u64], &cpal::InputCallbackInfo) + Send>
            };
            build_input_stream_with_buffer_fallbacks(
                device,
                stream_cfg,
                cb_factory,
                |err| warn!(%err, "input stream error"),
            )
        }
        _ => Err(cpal::BuildStreamError::StreamConfigNotSupported),
    }
}

fn setup_input_stream(
    device: &cpal::Device,
    stop: Arc<AtomicBool>,
    muted: Arc<AtomicBool>,
    cap_tx: std::sync::mpsc::SyncSender<Vec<i16>>,
) -> Option<cpal::Stream> {
    use cpal::traits::DeviceTrait;

    let mut candidate_cfgs: Vec<cpal::SupportedStreamConfig> = Vec::new();
    if let Ok(cfg) = device.default_input_config() {
        candidate_cfgs.push(cfg);
    }
    if let Ok(configs) = device.supported_input_configs() {
        for range in configs {
            for rate in [
                48000, 44100, 96000, 192000, 32000, 24000, 16000, 88200, 176400, 8000, 11025,
                12000, 22050, 384000,
            ] {
                if range.min_sample_rate().0 <= rate && range.max_sample_rate().0 >= rate {
                    let cand = range.with_sample_rate(cpal::SampleRate(rate));
                    if !candidate_cfgs.iter().any(|c| {
                        c.sample_rate() == cand.sample_rate()
                            && c.channels() == cand.channels()
                            && c.sample_format() == cand.sample_format()
                    }) {
                        candidate_cfgs.push(cand);
                    }
                }
            }
            let max_cand = range.with_max_sample_rate();
            if !candidate_cfgs.iter().any(|c| {
                c.sample_rate() == max_cand.sample_rate()
                    && c.channels() == max_cand.channels()
                    && c.sample_format() == max_cand.sample_format()
            }) {
                candidate_cfgs.push(max_cand);
            }
            let min_cand = range.with_sample_rate(range.min_sample_rate());
            if !candidate_cfgs.iter().any(|c| {
                c.sample_rate() == min_cand.sample_rate()
                    && c.channels() == min_cand.channels()
                    && c.sample_format() == min_cand.sample_format()
            }) {
                candidate_cfgs.push(min_cand);
            }
        }
    }

    // First pass: try every candidate config with the preferred format order.
    for cfg in &candidate_cfgs {
        let stream_cfg: cpal::StreamConfig = cfg.clone().into();
        let formats = match cfg.sample_format() {
            cpal::SampleFormat::F32 => [
                cpal::SampleFormat::F32,
                cpal::SampleFormat::I16,
                cpal::SampleFormat::I32,
                cpal::SampleFormat::U16,
            ],
            cpal::SampleFormat::I16 => [
                cpal::SampleFormat::I16,
                cpal::SampleFormat::F32,
                cpal::SampleFormat::I32,
                cpal::SampleFormat::U16,
            ],
            cpal::SampleFormat::I32 => [
                cpal::SampleFormat::I32,
                cpal::SampleFormat::F32,
                cpal::SampleFormat::I16,
                cpal::SampleFormat::U16,
            ],
            _ => [
                cfg.sample_format(),
                cpal::SampleFormat::F32,
                cpal::SampleFormat::I16,
                cpal::SampleFormat::I32,
            ],
        };

        for &fmt in &formats {
            match try_build_input_stream(
                device,
                &stream_cfg,
                fmt,
                stop.clone(),
                muted.clone(),
                cap_tx.clone(),
            ) {
                Ok(stream) => {
                    debug!(
                        rate = stream_cfg.sample_rate.0,
                        ch = stream_cfg.channels,
                        ?fmt,
                        "input audio stream built successfully"
                    );
                    return Some(stream);
                }
                Err(err) => {
                    warn!(
                        %err,
                        rate = stream_cfg.sample_rate.0,
                        ch = stream_cfg.channels,
                        ?fmt,
                        "input stream candidate failed"
                    );
                }
            }
        }
    }

    // Second pass (Windows WASAPI fallback): WASAPI shared-mode rejects format substitution and
    // only accepts the exact native format reported by the device.  Re-try every candidate using
    // strictly its native sample_format so that WASAPI has no reason to return
    // StreamConfigNotSupported.
    for cfg in &candidate_cfgs {
        let stream_cfg: cpal::StreamConfig = cfg.clone().into();
        let native_fmt = cfg.sample_format();
        match try_build_input_stream(
            device,
            &stream_cfg,
            native_fmt,
            stop.clone(),
            muted.clone(),
            cap_tx.clone(),
        ) {
            Ok(stream) => {
                debug!(
                    rate = stream_cfg.sample_rate.0,
                    ch = stream_cfg.channels,
                    ?native_fmt,
                    "input audio stream built via native-format fallback"
                );
                return Some(stream);
            }
            Err(err) => {
                warn!(
                    %err,
                    rate = stream_cfg.sample_rate.0,
                    ch = stream_cfg.channels,
                    ?native_fmt,
                    "input stream native-format fallback also failed"
                );
            }
        }
    }

    // Third pass: Fallback stream configs for headsets / strict WASAPI devices
    // (e.g. Yealink UH34 16kHz/32kHz stereo, or when candidate_cfgs was empty)
    let channels_to_try = [1, 2, 4, 3, 6, 8];
    let rates_to_try = [
        48000, 44100, 16000, 32000, 24000, 96000, 192000, 88200, 176400, 8000, 11025, 22050,
    ];
    let formats_to_try = [
        cpal::SampleFormat::F32,
        cpal::SampleFormat::I16,
        cpal::SampleFormat::I32,
        cpal::SampleFormat::U16,
        cpal::SampleFormat::U8,
        cpal::SampleFormat::I8,
    ];

    for &rate in &rates_to_try {
        for &ch in &channels_to_try {
            let stream_cfg = cpal::StreamConfig {
                channels: ch,
                sample_rate: cpal::SampleRate(rate),
                buffer_size: cpal::BufferSize::Default,
            };
            for &fmt in &formats_to_try {
                match try_build_input_stream(
                    device,
                    &stream_cfg,
                    fmt,
                    stop.clone(),
                    muted.clone(),
                    cap_tx.clone(),
                ) {
                    Ok(stream) => {
                        debug!(
                            rate = stream_cfg.sample_rate.0,
                            ch = stream_cfg.channels,
                            ?fmt,
                            "input audio stream built via fallback configuration"
                        );
                        return Some(stream);
                    }
                    Err(err) => {
                        debug!(
                            %err,
                            rate = stream_cfg.sample_rate.0,
                            ch = stream_cfg.channels,
                            ?fmt,
                            "fallback input stream candidate failed"
                        );
                    }
                }
            }
        }
    }

    warn!("failed to build input stream with any supported format/configuration");
    None
}

fn try_build_output_stream(
    device: &cpal::Device,
    cfg: &cpal::SupportedStreamConfig,
    format: cpal::SampleFormat,
    play_rx: Arc<std::sync::Mutex<std::sync::mpsc::Receiver<Vec<i16>>>>,
) -> std::result::Result<cpal::Stream, cpal::BuildStreamError> {
    use cpal::traits::DeviceTrait;

    let out_ch = cfg.channels().max(1) as usize;
    let out_rate = cfg.sample_rate().0;
    let stream_cfg: cpal::StreamConfig = cfg.clone().into();

    match format {
        cpal::SampleFormat::F32 => {
            let mut leftover: Vec<i16> = Vec::new();
            let play_rx = play_rx.clone();
            device.build_output_stream(
                &stream_cfg,
                move |data: &mut [f32], _| {
                    let needed = data.len() / out_ch;
                    let mut pcm16 = Vec::with_capacity(needed);
                    pcm16.append(&mut leftover);
                    if let Ok(rx) = play_rx.lock() {
                        while pcm16.len() < needed {
                            match rx.try_recv() {
                                Ok(frame) => pcm16.extend_from_slice(&upsample(
                                    &frame,
                                    SAMPLE_RATE,
                                    out_rate,
                                )),
                                Err(_) => break,
                            }
                        }
                    }
                    leftover =
                        if pcm16.len() > needed { pcm16.split_off(needed) } else { Vec::new() };
                    while pcm16.len() < needed {
                        pcm16.push(0);
                    }
                    for (i, frame) in data.chunks_mut(out_ch).enumerate() {
                        let s = pcm16[i] as f32 / 32768.0;
                        for ch in frame.iter_mut() {
                            *ch = s;
                        }
                    }
                },
                |err| warn!(%err, "output stream error"),
                None,
            )
        }
        cpal::SampleFormat::I16 => {
            let mut leftover: Vec<i16> = Vec::new();
            let play_rx = play_rx.clone();
            device.build_output_stream(
                &stream_cfg,
                move |data: &mut [i16], _| {
                    let needed = data.len() / out_ch;
                    let mut pcm16 = Vec::with_capacity(needed);
                    pcm16.append(&mut leftover);
                    if let Ok(rx) = play_rx.lock() {
                        while pcm16.len() < needed {
                            match rx.try_recv() {
                                Ok(frame) => pcm16.extend_from_slice(&upsample(
                                    &frame,
                                    SAMPLE_RATE,
                                    out_rate,
                                )),
                                Err(_) => break,
                            }
                        }
                    }
                    leftover =
                        if pcm16.len() > needed { pcm16.split_off(needed) } else { Vec::new() };
                    while pcm16.len() < needed {
                        pcm16.push(0);
                    }
                    for (i, frame) in data.chunks_mut(out_ch).enumerate() {
                        let s = pcm16[i];
                        for ch in frame.iter_mut() {
                            *ch = s;
                        }
                    }
                },
                |err| warn!(%err, "output stream error"),
                None,
            )
        }
        cpal::SampleFormat::U16 => {
            let mut leftover: Vec<i16> = Vec::new();
            let play_rx = play_rx.clone();
            device.build_output_stream(
                &stream_cfg,
                move |data: &mut [u16], _| {
                    let needed = data.len() / out_ch;
                    let mut pcm16 = Vec::with_capacity(needed);
                    pcm16.append(&mut leftover);
                    if let Ok(rx) = play_rx.lock() {
                        while pcm16.len() < needed {
                            match rx.try_recv() {
                                Ok(frame) => pcm16.extend_from_slice(&upsample(
                                    &frame,
                                    SAMPLE_RATE,
                                    out_rate,
                                )),
                                Err(_) => break,
                            }
                        }
                    }
                    leftover =
                        if pcm16.len() > needed { pcm16.split_off(needed) } else { Vec::new() };
                    while pcm16.len() < needed {
                        pcm16.push(0);
                    }
                    for (i, frame) in data.chunks_mut(out_ch).enumerate() {
                        let s = ((pcm16[i] as i32) + 32768) as u16;
                        for ch in frame.iter_mut() {
                            *ch = s;
                        }
                    }
                },
                |err| warn!(%err, "output stream error"),
                None,
            )
        }
        _ => Err(cpal::BuildStreamError::StreamConfigNotSupported),
    }
}

fn setup_output_stream(
    device: &cpal::Device,
    play_rx: Arc<std::sync::Mutex<std::sync::mpsc::Receiver<Vec<i16>>>>,
) -> Option<cpal::Stream> {
    use cpal::traits::DeviceTrait;

    let mut candidate_cfgs: Vec<cpal::SupportedStreamConfig> = Vec::new();
    if let Ok(cfg) = device.default_output_config() {
        candidate_cfgs.push(cfg);
    }
    if let Ok(configs) = device.supported_output_configs() {
        for range in configs {
            let rate = if range.min_sample_rate().0 <= 48000 && range.max_sample_rate().0 >= 48000 {
                cpal::SampleRate(48000)
            } else if range.min_sample_rate().0 <= 44100 && range.max_sample_rate().0 >= 44100 {
                cpal::SampleRate(44100)
            } else {
                range.max_sample_rate()
            };
            let cand = range.with_sample_rate(rate);
            if !candidate_cfgs.iter().any(|c| {
                c.sample_rate() == cand.sample_rate()
                    && c.channels() == cand.channels()
                    && c.sample_format() == cand.sample_format()
            }) {
                candidate_cfgs.push(cand);
            }
        }
    }

    if candidate_cfgs.is_empty() {
        warn!("no output configs found for device");
        return None;
    }

    for cfg in &candidate_cfgs {
        let formats = match cfg.sample_format() {
            cpal::SampleFormat::F32 => {
                [cpal::SampleFormat::F32, cpal::SampleFormat::I16, cpal::SampleFormat::U16]
            }
            cpal::SampleFormat::I16 => {
                [cpal::SampleFormat::I16, cpal::SampleFormat::F32, cpal::SampleFormat::U16]
            }
            _ => [cfg.sample_format(), cpal::SampleFormat::F32, cpal::SampleFormat::I16],
        };

        for &fmt in &formats {
            match try_build_output_stream(device, cfg, fmt, play_rx.clone()) {
                Ok(stream) => {
                    debug!(
                        rate = cfg.sample_rate().0,
                        ch = cfg.channels(),
                        ?fmt,
                        "output audio stream built successfully"
                    );
                    return Some(stream);
                }
                Err(err) => {
                    debug!(
                        %err,
                        rate = cfg.sample_rate().0,
                        ch = cfg.channels(),
                        ?fmt,
                        "output stream candidate failed"
                    );
                }
            }
        }
    }

    warn!("failed to build output stream with any supported format/configuration");
    None
}

fn run_cpal(
    stop: Arc<AtomicBool>,
    muted: Arc<AtomicBool>,
    in_device: Option<String>,
    out_device: Option<String>,
    cap_tx: std::sync::mpsc::SyncSender<Vec<i16>>,
    play_rx: std::sync::mpsc::Receiver<Vec<i16>>,
) -> Result<()> {
    use crate::media::{find_input_device, find_output_device};
    use cpal::traits::{HostTrait, StreamTrait};

    let host = cpal::default_host();
    let play_rx = Arc::new(std::sync::Mutex::new(play_rx));

    // Try selected input device, fall back to default input device, then any working input device
    let input = find_input_device(&host, in_device.as_deref());
    let mut stream_in = input
        .as_ref()
        .and_then(|dev| setup_input_stream(dev, stop.clone(), muted.clone(), cap_tx.clone()));
    if stream_in.is_none()
        && in_device.is_some()
        && let Some(default_dev) = host.default_input_device()
    {
        debug!("custom input device failed, falling back to system default input device");
        stream_in = setup_input_stream(&default_dev, stop.clone(), muted.clone(), cap_tx.clone());
    }
    if stream_in.is_none()
        && let Ok(devices) = host.input_devices()
    {
        for dev in devices {
            debug!("trying alternative input device candidate");
            if let Some(stream) =
                setup_input_stream(&dev, stop.clone(), muted.clone(), cap_tx.clone())
            {
                stream_in = Some(stream);
                break;
            }
        }
    }

    // Try selected output device, fall back to default output device, then any working output device
    let output = find_output_device(&host, out_device.as_deref());
    let mut stream_out = output.as_ref().and_then(|dev| setup_output_stream(dev, play_rx.clone()));
    if stream_out.is_none()
        && out_device.is_some()
        && let Some(default_dev) = host.default_output_device()
    {
        debug!("custom output device failed, falling back to system default output device");
        stream_out = setup_output_stream(&default_dev, play_rx.clone());
    }
    if stream_out.is_none()
        && let Ok(devices) = host.output_devices()
    {
        for dev in devices {
            debug!("trying alternative output device candidate");
            if let Some(stream) = setup_output_stream(&dev, play_rx.clone()) {
                stream_out = Some(stream);
                break;
            }
        }
    }

    if stream_in.is_none() && stream_out.is_none() {
        return Err(NetError::Other(
            "both audio input and output streams failed to initialize".into(),
        ));
    }

    if let Some(ref stream) = stream_in {
        if let Err(err) = stream.play() {
            warn!(%err, "failed to start audio input stream");
        }
    } else {
        warn!("audio input device unavailable, microphone is disabled for this call");
    }

    if let Some(ref stream) = stream_out {
        if let Err(err) = stream.play() {
            warn!(%err, "failed to start audio output stream");
        }
    } else {
        warn!("audio output device unavailable, incoming audio is muted for this call");
    }

    while !stop.load(Ordering::Relaxed) {
        std::thread::sleep(Duration::from_millis(40));
    }
    Ok(())
}

fn downsample_mono(input: &[f32], channels: u16, in_rate: u32, out_rate: u32) -> Vec<i16> {
    let ch = channels.max(1) as usize;
    let frames = input.len() / ch;
    if frames == 0 {
        return Vec::new();
    }
    let ratio = in_rate as f32 / out_rate as f32;
    let out_len = ((frames as f32) / ratio).floor() as usize;
    let mut out = Vec::with_capacity(out_len);
    for i in 0..out_len {
        let src = ((i as f32) * ratio) as usize;
        if src >= frames {
            break;
        }
        let base = src * ch;
        // For mono: take ch 0.
        // For stereo or multi-channel arrays (e.g. 4-channel Realtek arrays on Windows),
        // take the average of the primary front stereo pair (channels 0 & 1).
        // Avoid summing additional channels (channels 2, 3...) which often carry
        // inverted-polarity ambient/noise-cancellation signals that cancel voice to zero!
        let acc = if ch == 1 {
            input.get(base).copied().unwrap_or(0.0)
        } else {
            let left = input.get(base).copied().unwrap_or(0.0);
            let right = input.get(base + 1).copied().unwrap_or(left);
            (left + right) * 0.5
        };
        out.push((acc.clamp(-1.0, 1.0) * 32767.0) as i16);
    }
    out
}

fn upsample(input: &[i16], in_rate: u32, out_rate: u32) -> Vec<i16> {
    if input.is_empty() {
        return Vec::new();
    }
    let ratio = out_rate as f32 / in_rate as f32;
    let out_len = ((input.len() as f32) * ratio).round() as usize;
    let mut out = Vec::with_capacity(out_len.max(1));
    for i in 0..out_len {
        let src = ((i as f32) / ratio) as usize;
        out.push(*input.get(src.min(input.len() - 1)).unwrap_or(&0));
    }
    out
}
