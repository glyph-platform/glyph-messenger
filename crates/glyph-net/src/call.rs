//! Voice media over a dedicated iroh ALPN.
//!
//! Signaling (invite/accept/reject/hangup) stays on `glyph/dm/1`. After
//! accept, the caller dials `glyph/call/1` and both sides exchange 20 ms
//! frames of 16 kHz mono PCM16. NAT traversal is iroh's job.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use std::collections::HashMap;

use glyph_protocol::{CALL_ALPN, CallMedia, EndpointId, MediaConfig};
use iroh::Endpoint;
use iroh::endpoint::{Connection, RecvStream, SendStream};
use iroh::protocol::{AcceptError, ProtocolHandler};
use tokio::sync::Mutex;
use tracing::{info, warn};

use crate::addr::{PeerBook, glyph_id};
use crate::error::{NetError, Result};
use crate::events::NetEvent;
use crate::framing::write_frame;
use crate::media::{ScreenCameraPosition, VideoSourceType, spawn_video_pipeline};

mod media;
use self::media::pump_media;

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
    sessions: Mutex<HashMap<EndpointId, LiveCall>>,
    source_type: Arc<parking_lot::RwLock<VideoSourceType>>,
    video_active: Arc<AtomicBool>,
    video_capable: Arc<AtomicBool>,
    camera_enabled: Arc<AtomicBool>,
    camera_overlay: Arc<AtomicBool>,
    camera_position: Arc<parking_lot::RwLock<ScreenCameraPosition>>,
    system_audio_enabled: Arc<AtomicBool>,
    video_pipeline: Mutex<Option<VideoPipeline>>,
    muted: Arc<AtomicBool>,
    audio_devices: Arc<parking_lot::RwLock<(Option<String>, Option<String>)>>,
    media_config: Arc<parking_lot::RwLock<MediaConfig>>,
    peer_book: PeerBook,
    active_media: Arc<parking_lot::RwLock<HashMap<EndpointId, CallMedia>>>,
    fallback_relays: Vec<iroh::RelayUrl>,
}

struct LiveCall {
    stop: Arc<AtomicBool>,
    screen_share_tx: tokio::sync::mpsc::Sender<bool>,
}

struct VideoPipeline {
    stop: Arc<AtomicBool>,
    sender: tokio::sync::broadcast::Sender<crate::media::EncodedVideoPacket>,
    pli_signal: Arc<AtomicBool>,
    active_encoder_label: Arc<parking_lot::RwLock<String>>,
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
                sessions: Mutex::new(HashMap::new()),
                source_type: Arc::new(parking_lot::RwLock::new(VideoSourceType::Camera)),
                video_active: Arc::new(AtomicBool::new(false)),
                video_capable: Arc::new(AtomicBool::new(false)),
                camera_enabled: Arc::new(AtomicBool::new(false)),
                camera_overlay: Arc::new(AtomicBool::new(false)),
                camera_position: Arc::new(
                    parking_lot::RwLock::new(ScreenCameraPosition::default()),
                ),
                system_audio_enabled: Arc::new(AtomicBool::new(false)),
                video_pipeline: Mutex::new(None),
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
        // Serialize the desired source with session registration so a new peer
        // cannot miss a toggle made while its media connection is opening.
        let sessions = self.inner.sessions.lock().await;
        if enabled {
            *self.inner.source_type.write() = VideoSourceType::Screen;
            self.inner.video_active.store(true, Ordering::Relaxed);
        } else {
            *self.inner.source_type.write() = VideoSourceType::Camera;
            self.inner.system_audio_enabled.store(false, Ordering::Relaxed);
            self.inner.video_active.store(
                self.inner.video_capable.load(Ordering::Relaxed)
                    && self.inner.camera_enabled.load(Ordering::Relaxed),
                Ordering::Relaxed,
            );
        }
        let screen_share_txs =
            sessions.values().map(|live| live.screen_share_tx.clone()).collect::<Vec<_>>();
        drop(sessions);
        for tx in screen_share_txs {
            let _ = tx.send(enabled).await;
        }
    }

    pub async fn set_system_audio_enabled(&self, enabled: bool) {
        self.inner
            .system_audio_enabled
            .store(enabled && self.inner.source_type.read().is_screen(), Ordering::Relaxed);
    }

    pub async fn set_camera_enabled(&self, enabled: bool) {
        self.inner.camera_enabled.store(enabled, Ordering::Relaxed);
        if !self.inner.source_type.read().is_screen() {
            self.inner.video_active.store(
                enabled && self.inner.video_capable.load(Ordering::Relaxed),
                Ordering::Relaxed,
            );
        }
    }

    pub async fn set_screen_share_camera_overlay(
        &self,
        enabled: bool,
        position: ScreenCameraPosition,
    ) {
        if enabled {
            self.inner.camera_enabled.store(true, Ordering::Relaxed);
        }
        self.inner.camera_overlay.store(enabled, Ordering::Relaxed);
        *self.inner.camera_position.write() = position;
    }

    pub async fn hangup(&self) {
        self.inner.active_media.write().clear();
        let sessions = std::mem::take(&mut *self.inner.sessions.lock().await);
        for live in sessions.into_values() {
            live.stop.store(true, Ordering::Relaxed);
        }
        self.stop_video_pipeline().await;
    }

    pub async fn hangup_peer(&self, peer: EndpointId) {
        self.inner.active_media.write().remove(&peer);
        let is_idle = {
            let mut sessions = self.inner.sessions.lock().await;
            if let Some(live) = sessions.remove(&peer) {
                live.stop.store(true, Ordering::Relaxed);
            }
            sessions.is_empty()
        };
        if is_idle {
            self.stop_video_pipeline().await;
        }
    }

    async fn stop_video_pipeline(&self) {
        *self.inner.source_type.write() = VideoSourceType::Camera;
        self.inner.video_active.store(false, Ordering::Relaxed);
        self.inner.video_capable.store(false, Ordering::Relaxed);
        self.inner.camera_enabled.store(false, Ordering::Relaxed);
        self.inner.system_audio_enabled.store(false, Ordering::Relaxed);
        if let Some(pipeline) = self.inner.video_pipeline.lock().await.take() {
            pipeline.stop.store(true, Ordering::Relaxed);
        }
    }

    async fn ensure_video_pipeline(
        &self,
        video_config: &MediaConfig,
    ) -> (
        tokio::sync::broadcast::Receiver<crate::media::EncodedVideoPacket>,
        Arc<AtomicBool>,
        Arc<parking_lot::RwLock<String>>,
    ) {
        let mut slot = self.inner.video_pipeline.lock().await;
        if slot.is_none() {
            let (width, height) = video_config.video_quality.dimensions();
            let stop = Arc::new(AtomicBool::new(false));
            let (sender, pli_signal, active_encoder_label) = spawn_video_pipeline(
                stop.clone(),
                width,
                height,
                self.inner.source_type.clone(),
                self.inner.video_active.clone(),
                self.inner.camera_enabled.clone(),
                self.inner.camera_overlay.clone(),
                self.inner.camera_position.clone(),
            );
            *slot = Some(VideoPipeline { stop, sender, pli_signal, active_encoder_label });
        }
        let pipeline = slot.as_ref().expect("video pipeline initialized");
        (
            pipeline.sender.subscribe(),
            pipeline.pli_signal.clone(),
            pipeline.active_encoder_label.clone(),
        )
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
        let mut sessions = self.inner.sessions.lock().await;
        let is_sharing = self.inner.source_type.read().is_screen();
        let is_first_session = sessions.is_empty();
        if is_first_session {
            self.inner.video_capable.store(video_enabled, Ordering::Relaxed);
            self.inner.camera_enabled.store(video_enabled, Ordering::Relaxed);
            self.inner.camera_overlay.store(false, Ordering::Relaxed);
            self.inner.video_active.store(is_sharing || video_enabled, Ordering::Relaxed);
        }
        let media_config = self.inner.media_config.read().clone();
        let (video_rx, pli_signal, active_encoder_label) =
            self.ensure_video_pipeline(&media_config).await;
        {
            // Replay current state even if sharing began before this session.
            let _ = screen_share_tx.try_send(is_sharing);
            if let Some(existing) = sessions.remove(&peer) {
                existing.stop.store(true, Ordering::Relaxed);
            }
            sessions.insert(peer, LiveCall { stop: stop.clone(), screen_share_tx });
        }
        drop(sessions);
        let muted = self.inner.muted.clone();
        muted.store(false, Ordering::Relaxed);
        let events = self.inner.events.clone();
        let session = self.inner.clone();
        let live_media_config = self.inner.media_config.clone();
        let source_type = self.inner.source_type.clone();
        let video_active = self.inner.video_active.clone();
        let system_audio_enabled = self.inner.system_audio_enabled.clone();
        let (in_dev, out_dev) = self.inner.audio_devices.read().clone();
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
                live_media_config,
                source_type,
                video_active,
                system_audio_enabled,
                video_rx,
                pli_signal,
                active_encoder_label,
                screen_share_rx,
            )
            .await
            {
                warn!(%peer, %err, "call media ended with error");
            } else {
                info!(%peer, "call media ended cleanly");
            }
            stop.store(true, Ordering::Relaxed);
            let should_stop_video = {
                let mut sessions = session.sessions.lock().await;
                sessions.remove(&peer);
                sessions.is_empty()
            };
            if should_stop_video {
                *session.source_type.write() = VideoSourceType::Camera;
                session.video_active.store(false, Ordering::Relaxed);
                session.video_capable.store(false, Ordering::Relaxed);
                session.camera_enabled.store(false, Ordering::Relaxed);
                session.system_audio_enabled.store(false, Ordering::Relaxed);
                if let Some(pipeline) = session.video_pipeline.lock().await.take() {
                    pipeline.stop.store(true, Ordering::Relaxed);
                }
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
