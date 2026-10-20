//! Voice media over a dedicated iroh ALPN.
//!
//! Signaling (invite/accept/reject/hangup) stays on `glyph/dm/1`. After
//! accept, the caller dials `glyph/call/1` and both sides exchange 20 ms
//! frames of 16 kHz mono PCM16. NAT traversal is iroh's job.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use std::collections::HashMap;

use bytes::{BufMut, BytesMut};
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
    AudioDecoder, AudioEncoder, AudioFilterProcessor, Consumer, JitterBuffer, JitterOutput,
    Producer, VideoDecoder, VideoSourceType, detect_hardware_encoder_name, spawn_video_pipeline,
};

pub const SAMPLE_RATE: u32 = 48_000;
pub const FRAME_SAMPLES: usize = 960; // 20 ms at 48 kHz
const TAG_MEDIA_HELLO: u8 = 0x00;
const TAG_AUDIO_OPUS: u8 = 0x01;
const TAG_VIDEO_FRAME: u8 = 0x02;
const TAG_VIDEO_PLI: u8 = 0x03;
const TAG_SCREEN_SHARE_STATE: u8 = 0x04;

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
    fallback_relays: Vec<iroh::RelayUrl>,
}

struct LiveCall {
    peer: EndpointId,
    stop: Arc<AtomicBool>,
    source_type: Arc<parking_lot::RwLock<VideoSourceType>>,
    video_active: Arc<AtomicBool>,
    screen_share_tx: tokio::sync::mpsc::Sender<bool>,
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
        fallback_relays: Vec<iroh::RelayUrl>,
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
                fallback_relays,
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

    pub async fn set_screen_sharing(&self, enabled: bool) {
        if let Some(live) = self.inner.session.lock().await.as_ref() {
            if enabled {
                *live.source_type.write() = VideoSourceType::Screen;
                live.video_active.store(true, Ordering::Relaxed);
            } else {
                *live.source_type.write() = VideoSourceType::Camera;
                let is_video = self.inner.active_media.read().get(&live.peer).copied()
                    == Some(CallMedia::AudioVideo);
                if !is_video {
                    live.video_active.store(false, Ordering::Relaxed);
                }
            }
            let _ = live.screen_share_tx.send(enabled).await;
        }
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
        let conn = match self.inner.endpoint.connect(addr.clone(), CALL_ALPN).await {
            Ok(c) => c,
            Err(initial_err) => {
                warn!(
                    %peer,
                    error = %initial_err,
                    "Direct call connect failed; trying candidate fallback relays..."
                );
                let mut fallback_conn = None;
                for relay_url in &self.inner.fallback_relays {
                    if addr.relay_urls().any(|u| u == relay_url) {
                        continue;
                    }
                    let alt_addr = addr.clone().with_relay_url(relay_url.clone());
                    if let Ok(Ok(c)) = tokio::time::timeout(
                        std::time::Duration::from_secs(3),
                        self.inner.endpoint.connect(alt_addr, CALL_ALPN),
                    )
                    .await
                    {
                        info!(%peer, relay = %relay_url, "Call media connected via fallback relay!");
                        self.inner.peer_book.add_relay(peer, relay_url.clone());
                        fallback_conn = Some(c);
                        break;
                    }
                }
                fallback_conn.ok_or_else(|| NetError::Connect(initial_err.to_string()))?
            }
        };
        let (mut send, recv) =
            conn.open_bi().await.map_err(|e| NetError::Connect(e.to_string()))?;
        // Immediately transmit a stream hello frame so the callee's `accept_bi()` unblocks
        // without waiting for the first video frame (which fixes audio-only calls and camera delay).
        write_frame(&mut send, &[TAG_MEDIA_HELLO]).await?;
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
        let (screen_share_tx, screen_share_rx) = tokio::sync::mpsc::channel(8);
        let media = self.inner.active_media.read().get(&peer).copied().unwrap_or(CallMedia::Audio);
        let video_enabled = matches!(media, CallMedia::AudioVideo);
        let source_type = Arc::new(parking_lot::RwLock::new(VideoSourceType::Camera));
        let video_active = Arc::new(AtomicBool::new(video_enabled));

        {
            let mut slot = self.inner.session.lock().await;
            if let Some(existing) = slot.take() {
                existing.stop.store(true, Ordering::Relaxed);
            }
            *slot = Some(LiveCall {
                peer,
                stop: stop.clone(),
                source_type: source_type.clone(),
                video_active: video_active.clone(),
                screen_share_tx,
            });
        }
        let muted = self.inner.muted.clone();
        muted.store(false, Ordering::Relaxed);
        let events = self.inner.events.clone();
        let session = self.inner.clone();
        let (in_dev, out_dev) = self.inner.audio_devices.read().clone();
        let media_config = self.inner.media_config.clone();

        let video_tx = self.inner.video_tx.clone();

        let conn_pump = conn.clone();
        tokio::spawn(async move {
            info!(%peer, "call media pump started");
            let _ = events.send(NetEvent::CallConnected { peer }).await;
            if let Err(err) = pump_media(
                peer,
                conn_pump,
                send,
                recv,
                stop.clone(),
                muted,
                events.clone(),
                video_tx,
                in_dev,
                out_dev,
                media_config,
                source_type,
                video_active,
                screen_share_rx,
            )
            .await
            {
                warn!(%peer, %err, "call media ended with error");
            } else {
                info!(%peer, "call media ended cleanly");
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
        let (mut send, recv) = connection.accept_bi().await?;
        // Callee sends hello back to complete the bi-directional stream handshake
        let _ = write_frame(&mut send, &[TAG_MEDIA_HELLO]).await;
        self.spawn_media(peer, connection, send, recv)
            .await
            .map_err(|e| AcceptError::from(std::io::Error::other(e.to_string())))?;
        Ok(())
    }
}

#[allow(clippy::too_many_arguments)]
async fn pump_media(
    peer: EndpointId,
    conn: Connection,
    mut send: SendStream,
    mut recv: RecvStream,
    stop: Arc<AtomicBool>,
    muted: Arc<AtomicBool>,
    events: async_channel::Sender<NetEvent>,
    video_tx: async_channel::Sender<crate::events::VideoFrame>,
    in_device: Option<String>,
    out_device: Option<String>,
    media_config: Arc<parking_lot::RwLock<MediaConfig>>,
    source_type: Arc<parking_lot::RwLock<VideoSourceType>>,
    video_active: Arc<AtomicBool>,
    mut screen_share_rx: tokio::sync::mpsc::Receiver<bool>,
) -> Result<()> {
    let media_cfg = media_config.read().clone();
    let is_stereo = matches!(media_cfg.audio_channels, AudioChannelsMode::Stereo);
    let opus_channels =
        if is_stereo { glyph_media::Channels::Stereo } else { glyph_media::Channels::Mono };
    let channels_u16: u16 = if is_stereo { 2 } else { 1 };
    let frame_samples = FRAME_SAMPLES * (channels_u16 as usize);
    let target_bitrate = media_cfg.audio_quality.bitrate_bps(channels_u16);

    let (mut capture_cons, mut playback_prod, _audio) =
        spawn_audio(stop.clone(), muted, in_device, out_device, channels_u16);
    let mut audio_enc = AudioEncoder::with_config(opus_channels, target_bitrate).ok();
    let mut audio_dec = AudioDecoder::with_channels(opus_channels).ok();
    let mut video_dec =
        if video_active.load(Ordering::Relaxed) { VideoDecoder::new().ok() } else { None };
    let mut filter_proc = AudioFilterProcessor::with_channels(
        media_cfg.ffmpeg_filters.clone(),
        SAMPLE_RATE as f32,
        channels_u16,
    );

    let mut audio_jitter: JitterBuffer<Vec<u8>> = JitterBuffer::new(Duration::from_millis(40), 50);

    let (video_w, video_h) = media_cfg.video_quality.dimensions();
    let (video_rx_stream, pli_signal, active_encoder_label) = spawn_video_pipeline(
        stop.clone(),
        video_w,
        video_h,
        source_type.clone(),
        video_active.clone(),
    );
    let mut video_rx = Some(video_rx_stream);

    let mut audio_ticker = interval(Duration::from_millis(20));
    audio_ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut stats_ticker = interval(Duration::from_millis(1000));
    stats_ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut audio_seq = 0u16;
    let mut audio_timestamp = 0u32;
    let mut has_started_audio = false;
    let mut consecutive_empty = 0usize;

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

                let is_sharing_screen = source_type.read().is_screen();
                let is_vid_active = video_active.load(Ordering::Relaxed);
                let enc_name = if is_vid_active {
                    let name = active_encoder_label.read().clone();
                    let base = if name.is_empty() {
                        detect_hardware_encoder_name()
                    } else {
                        name
                    };
                    if is_sharing_screen {
                        format!("{base} (Экран)")
                    } else {
                        base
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
                    audio_jitter_ms: audio_jitter.jitter_ms(),
                    video_tx_enabled: is_vid_active && sec_video_tx_frames > 0,
                    video_tx_width: if is_vid_active { video_w as u32 } else { 0 },
                    video_tx_height: if is_vid_active { video_h as u32 } else { 0 },
                    video_tx_fps: sec_video_tx_frames,
                    video_tx_bitrate_kbps: (sec_video_tx_bytes * 8) / 1000,
                    video_tx_encoder: enc_name,
                    video_rx_enabled: sec_video_rx_frames > 0,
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
                if let Some(enc) = audio_enc.as_mut() {
                    if enc.bitrate_bps() != live_bitrate {
                        let _ = enc.set_bitrate(live_bitrate);
                    }
                    // Adapt In-Band FEC budget to observed network packet loss
                    let loss_int = loss_pct.round().clamp(0.0, 100.0) as u8;
                    let _ = enc.set_packet_loss_perc(loss_int.max(10));
                }
                if filter_proc.pipeline() != &live_cfg.ffmpeg_filters {
                    filter_proc.update_pipeline(live_cfg.ffmpeg_filters);
                }
            }

            // Screen share toggle signal from local UI
            Some(is_sharing) = screen_share_rx.recv() => {
                let state_pkt = vec![TAG_SCREEN_SHARE_STATE, if is_sharing { 1 } else { 0 }];
                let _ = write_frame(&mut send, &state_pkt).await;
                pli_signal.store(true, Ordering::Relaxed);
            }

            // Audio transmit tick (every 20ms)
            _ = audio_ticker.tick() => {
                let target_samples = frame_samples;
                let mut raw_pcm = vec![0.0f32; target_samples];
                let read = capture_cons.pop_slice(&mut raw_pcm);
                if read < target_samples {
                    raw_pcm[read..].fill(0.0);
                }

                let pcm = filter_proc.process(&raw_pcm);

                if let Some(enc) = audio_enc.as_mut() {
                    let mut opus_buf = [0u8; 1275];
                    if let Ok(encoded_len) = enc.encode_to_slice(&pcm, &mut opus_buf) {
                        let mut dgram = BytesMut::with_capacity(7 + encoded_len);
                        dgram.put_u8(TAG_AUDIO_OPUS);
                        dgram.put_u16_le(audio_seq);
                        dgram.put_u32_le(audio_timestamp);
                        dgram.put_slice(&opus_buf[..encoded_len]);
                        let dgram = dgram.freeze();

                        audio_seq = audio_seq.wrapping_add(1);
                        audio_timestamp = audio_timestamp.wrapping_add(FRAME_SAMPLES as u32);
                        sec_audio_tx_bytes = sec_audio_tx_bytes.saturating_add(dgram.len() as u32);
                        sec_audio_tx_packets = sec_audio_tx_packets.saturating_add(1);

                        // QUIC Unreliable Datagram: zero Head-of-Line blocking!
                        if conn.send_datagram(dgram).is_err() {
                            // Fallback to reliable bi-stream if datagrams are unsupported or buffer is full
                            let mut stream_pkt = Vec::with_capacity(5 + encoded_len);
                            stream_pkt.push(TAG_AUDIO_OPUS);
                            stream_pkt.extend_from_slice(&(audio_seq as u32).to_le_bytes());
                            stream_pkt.extend_from_slice(&opus_buf[..encoded_len]);
                            let _ = write_frame(&mut send, &stream_pkt).await;
                        }
                    }
                }

                // Audio playout from JitterBuffer
                match audio_jitter.pop() {
                    JitterOutput::Frame(packet) => {
                        has_started_audio = true;
                        consecutive_empty = 0;
                        if let Some(dec) = audio_dec.as_mut()
                            && let Ok(decoded_pcm) = dec.decode(&packet)
                        {
                            let _ = playback_prod.push_slice(decoded_pcm);
                        }
                    }
                    JitterOutput::Fec(next_packet) => {
                        consecutive_empty = 0;
                        sec_audio_rx_loss = sec_audio_rx_loss.saturating_add(1);
                        if let Some(dec) = audio_dec.as_mut()
                            && let Ok(fec_pcm) = dec.decode_fec(&next_packet)
                        {
                            let _ = playback_prod.push_slice(fec_pcm);
                        }
                    }
                    JitterOutput::Loss => {
                        consecutive_empty = 0;
                        sec_audio_rx_loss = sec_audio_rx_loss.saturating_add(1);
                        if let Some(dec) = audio_dec.as_mut()
                            && let Ok(plc_pcm) = dec.decode_loss()
                        {
                            let _ = playback_prod.push_slice(plc_pcm);
                        }
                    }
                    JitterOutput::Empty => {
                        if has_started_audio {
                            consecutive_empty += 1;
                            // For up to 3 consecutive missed frames (60ms), conceal loss with Opus PLC
                            // so the playback buffer doesn't starve to silence
                            if consecutive_empty <= 3 {
                                sec_audio_rx_loss = sec_audio_rx_loss.saturating_add(1);
                                if let Some(dec) = audio_dec.as_mut()
                                    && let Ok(plc_pcm) = dec.decode_loss()
                                {
                                    let _ = playback_prod.push_slice(plc_pcm);
                                }
                            }
                        }
                    }
                }
            }

            // Inbound Unreliable Datagram from peer (Audio VoIP - Zero Head-of-Line blocking)
            dgram = conn.read_datagram() => {
                match dgram {
                    Ok(bytes) => {
                        if bytes.len() >= 7 && bytes[0] == TAG_AUDIO_OPUS {
                            let seq = u16::from_le_bytes([bytes[1], bytes[2]]) as u32;
                            let _ts = u32::from_le_bytes([bytes[3], bytes[4], bytes[5], bytes[6]]);
                            let payload = bytes.slice(7..).to_vec();
                            sec_audio_rx_bytes = sec_audio_rx_bytes.saturating_add(bytes.len() as u32);
                            sec_audio_rx_packets = sec_audio_rx_packets.saturating_add(1);
                            audio_jitter.push(seq, payload);
                        }
                    }
                    Err(_) => {
                        // Connection closed or datagram error
                    }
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
                match video_pkt {
                    Some(pkt) => {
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
                    None => {
                        // Channel closed (encoder stopped/failed). Disarm branch to avoid 100% CPU spin.
                        video_rx = None;
                    }
                }
            }

            // Inbound frame from peer on reliable bi-stream (Video & control signaling)
            frame = read_frame(&mut recv) => {
                match frame {
                    Ok(bytes) => {
                        if bytes.is_empty() {
                            continue;
                        }
                        match bytes[0] {
                            TAG_MEDIA_HELLO => {
                                debug!(%peer, "received media hello handshake");
                            }
                            TAG_SCREEN_SHARE_STATE if bytes.len() >= 2 => {
                                let active = bytes[1] == 1;
                                let _ = events.send(NetEvent::ScreenShareChanged { peer, active }).await;
                            }
                            TAG_AUDIO_OPUS if bytes.len() >= 5 => {
                                // Fallback stream-based audio support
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
                                if video_dec.is_none() {
                                    video_dec = VideoDecoder::new().ok();
                                }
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
                                        let sample = i16::from_le_bytes([bytes[i], bytes[i + 1]]);
                                        pcm.push(sample as f32 / 32768.0);
                                        i += 2;
                                    }
                                    let _ = playback_prod.push_slice(&pcm);
                                }
                            }
                        }
                    }
                    Err(err) => {
                        debug!(%peer, %err, "call media recv stream ended");
                        break;
                    }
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
    channels: u16,
) -> (glyph_media::HeapCons<f32>, glyph_media::HeapProd<f32>, AudioGuard) {
    let ((cap_prod, cap_cons), (play_prod, play_cons)) =
        glyph_media::create_call_audio_buffers(channels);
    let stop_thread = stop.clone();

    std::thread::Builder::new()
        .name("glyph-audio".into())
        .spawn(move || {
            if let Err(err) = crate::media::device::run_audio_session(
                stop_thread.clone(),
                muted,
                in_device,
                out_device,
                channels,
                cap_prod,
                play_cons,
            ) {
                warn!(%err, "audio devices unavailable, call is silent");
                while !stop_thread.load(Ordering::Relaxed) {
                    std::thread::sleep(Duration::from_millis(50));
                }
            }
        })
        .ok();

    (cap_cons, play_prod, AudioGuard { stop })
}
