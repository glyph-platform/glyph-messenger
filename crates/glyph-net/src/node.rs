use std::path::Path;
use std::sync::Arc;

use glyph_crypto::Identity;
use glyph_protocol::{ALPN, CALL_ALPN, ChatId, EndpointId, InviteTicket, SECRET_ALPN};
use iroh::Endpoint;
use iroh::endpoint::presets;
use iroh::protocol::Router;
use tokio::sync::{Semaphore, mpsc};
use tracing::info;

use crate::addr::{PeerBook, ticket_from_endpoint};
use crate::blobs::BlobStore;
use crate::call::CallProtocol;
use crate::dm::DirectProtocol;
use crate::error::{NetError, Result};
use crate::events::{NetCommand, NetEvent};
use crate::gossip::GossipRooms;

pub struct Node {
    pub events: async_channel::Receiver<NetEvent>,
    pub video_frames: async_channel::Receiver<crate::events::VideoFrame>,
    cmd_tx: mpsc::Sender<NetCommand>,
    pub endpoint_id: EndpointId,
    pub endpoint: Endpoint,
    pub peer_book: PeerBook,
}

pub struct NodeConfig {
    pub identity: Identity,
    pub display_name: String,
    pub data_dir: std::path::PathBuf,
    pub relay_urls: Vec<String>,
}

impl NodeConfig {
    pub fn new(identity: Identity, display_name: String, data_dir: std::path::PathBuf) -> Self {
        Self { identity, display_name, data_dir, relay_urls: Vec::new() }
    }
}

impl Node {
    pub async fn start(config: NodeConfig) -> Result<Self> {
        let (event_tx, event_rx) = async_channel::bounded(256);
        let (video_tx, video_rx) = async_channel::bounded(2);
        let (cmd_tx, cmd_rx) = mpsc::channel(64);

        let candidates = crate::relay::build_relay_candidates(&config.relay_urls);
        let Some(primary_relay) = candidates.first() else {
            return Err(NetError::Other("no valid relay candidates configured".into()));
        };
        let relay_map = crate::relay::create_relay_map(std::slice::from_ref(primary_relay));

        info!(relay = %primary_relay, "starting with primary relay only");

        let endpoint = Endpoint::builder(presets::N0)
            .secret_key(config.identity.secret().clone())
            .relay_mode(iroh::RelayMode::Custom(relay_map.clone()))
            .clear_address_lookup()
            .alpns(vec![
                ALPN.to_vec(),
                CALL_ALPN.to_vec(),
                SECRET_ALPN.to_vec(),
                iroh_gossip::ALPN.to_vec(),
                iroh_blobs::ALPN.to_vec(),
            ])
            .bind()
            .await?;

        let primary_online =
            tokio::time::timeout(std::time::Duration::from_secs(4), endpoint.online())
                .await
                .is_ok();
        if !primary_online {
            let added = crate::relay::enable_fallback_relays(&relay_map, &candidates);
            tracing::warn!(
                relay = %primary_relay,
                fallback_count = added,
                "primary relay did not connect within startup timeout; enabling fallbacks"
            );
            endpoint.network_change().await;
        }

        let endpoint_id = config.identity.endpoint_id();
        info!(%endpoint_id, "endpoint bound");

        let _relay_supervisor = crate::relay::spawn_relay_supervisor(
            endpoint.clone(),
            relay_map,
            candidates.clone(),
            config.identity.clone(),
            config.display_name.clone(),
            event_tx.clone(),
        );

        let gossip = iroh_gossip::Gossip::builder().spawn(endpoint.clone());
        let blobs = BlobStore::open(&config.data_dir.join("blobs")).await?;
        let blobs_proto = blobs.protocol();

        let replay_filter = Arc::new(glyph_crypto::ReplayFilter::default());
        let peer_book = PeerBook::new();

        let dm = DirectProtocol::new(
            config.identity.clone(),
            config.display_name.clone(),
            endpoint.clone(),
            event_tx.clone(),
            replay_filter.clone(),
            peer_book.clone(),
            candidates.clone(),
        );
        let rooms = GossipRooms::new(gossip.clone(), event_tx.clone(), replay_filter);
        let calls = CallProtocol::new(
            endpoint.clone(),
            event_tx.clone(),
            video_tx,
            peer_book.clone(),
            candidates.clone(),
        );

        let router = Router::builder(endpoint.clone())
            .accept(ALPN, dm.clone())
            .accept(SECRET_ALPN, dm.clone())
            .accept(CALL_ALPN, calls.clone())
            .accept(iroh_gossip::ALPN, gossip)
            .accept(iroh_blobs::ALPN, blobs_proto)
            .spawn();

        let ticket =
            ticket_from_endpoint(&config.identity, &endpoint.addr(), config.display_name.clone())?;
        let _ = event_tx.send(NetEvent::Listening { endpoint_id, ticket: ticket.clone() }).await;

        tokio::spawn(command_loop(
            cmd_rx,
            dm,
            rooms,
            blobs,
            calls,
            endpoint.clone(),
            router,
            event_tx,
        ));

        Ok(Self {
            events: event_rx,
            video_frames: video_rx,
            cmd_tx,
            endpoint_id,
            endpoint,
            peer_book,
        })
    }

    pub fn commands(&self) -> mpsc::Sender<NetCommand> {
        self.cmd_tx.clone()
    }

    pub fn update_peer_addr(
        &self,
        peer: EndpointId,
        relay_url: Option<String>,
        addrs: Vec<String>,
    ) {
        let _ = self.peer_book.update_raw_strings(peer, relay_url.as_deref(), &addrs);
    }

    pub fn add_peer_addr(&self, addr: iroh::EndpointAddr) {
        self.peer_book.update(addr);
    }

    pub fn peer_book(&self) -> &PeerBook {
        &self.peer_book
    }

    pub async fn send_direct(&self, peer: EndpointId, packed: Vec<u8>) -> Result<()> {
        let (reply, rx) = tokio::sync::oneshot::channel();
        self.cmd_tx
            .send(NetCommand::SendDirect { peer, packed, reply: Some(reply) })
            .await
            .map_err(|_| NetError::Closed)?;
        rx.await.map_err(|_| NetError::Closed)?
    }

    pub async fn connect_ticket(&self, ticket: InviteTicket) -> Result<()> {
        if let Ok(addr) = crate::addr::endpoint_addr_from_ticket(&ticket) {
            self.peer_book.update(addr);
        }
        self.cmd_tx.send(NetCommand::Connect { ticket }).await.map_err(|_| NetError::Closed)
    }

    pub async fn join_group(&self, chat_id: ChatId, bootstrap: Vec<EndpointId>) -> Result<()> {
        self.cmd_tx
            .send(NetCommand::JoinGroup { chat_id, bootstrap })
            .await
            .map_err(|_| NetError::Closed)
    }

    pub async fn broadcast(&self, chat_id: ChatId, packed: Vec<u8>) -> Result<()> {
        self.cmd_tx
            .send(NetCommand::Broadcast { chat_id, packed })
            .await
            .map_err(|_| NetError::Closed)
    }

    pub async fn put_blob(&self, bytes: Vec<u8>) -> Result<[u8; 32]> {
        let (reply, rx) = tokio::sync::oneshot::channel();
        self.cmd_tx
            .send(NetCommand::PutBlob { bytes, reply })
            .await
            .map_err(|_| NetError::Closed)?;
        rx.await.map_err(|_| NetError::Closed)?.map_err(NetError::Other)
    }

    pub async fn put_blob_file(&self, path: std::path::PathBuf) -> Result<[u8; 32]> {
        let (reply, rx) = tokio::sync::oneshot::channel();
        self.cmd_tx
            .send(NetCommand::PutBlobFile { path, reply })
            .await
            .map_err(|_| NetError::Closed)?;
        rx.await.map_err(|_| NetError::Closed)?.map_err(NetError::Other)
    }

    pub async fn fetch_blob(
        &self,
        hash: [u8; 32],
        from: EndpointId,
        fallback: Option<EndpointId>,
        dest: std::path::PathBuf,
    ) -> Result<()> {
        self.cmd_tx
            .send(NetCommand::FetchBlob { hash, from, fallback, dest })
            .await
            .map_err(|_| NetError::Closed)
    }

    pub async fn dial_call(
        &self,
        peer: EndpointId,
        media: glyph_protocol::CallMedia,
    ) -> Result<()> {
        self.cmd_tx.send(NetCommand::DialCall { peer, media }).await.map_err(|_| NetError::Closed)
    }

    pub async fn prepare_call(
        &self,
        peer: EndpointId,
        media: glyph_protocol::CallMedia,
    ) -> Result<()> {
        self.cmd_tx
            .send(NetCommand::PrepareCall { peer, media })
            .await
            .map_err(|_| NetError::Closed)
    }

    pub async fn hangup_call(&self) -> Result<()> {
        self.cmd_tx.send(NetCommand::HangupCall).await.map_err(|_| NetError::Closed)
    }

    pub async fn hangup_peer(&self, peer: EndpointId) -> Result<()> {
        self.cmd_tx.send(NetCommand::HangupPeer { peer }).await.map_err(|_| NetError::Closed)
    }

    pub async fn mute_call(&self, muted: bool) -> Result<()> {
        self.cmd_tx.send(NetCommand::MuteCall { muted }).await.map_err(|_| NetError::Closed)
    }

    pub async fn set_screen_share(&self, enabled: bool) -> Result<()> {
        self.cmd_tx.send(NetCommand::SetScreenShare { enabled }).await.map_err(|_| NetError::Closed)
    }

    pub async fn set_system_audio_share(&self, enabled: bool) -> Result<()> {
        self.cmd_tx
            .send(NetCommand::SetSystemAudioShare { enabled })
            .await
            .map_err(|_| NetError::Closed)
    }

    pub async fn set_camera_enabled(&self, enabled: bool) -> Result<()> {
        self.cmd_tx
            .send(NetCommand::SetCameraEnabled { enabled })
            .await
            .map_err(|_| NetError::Closed)
    }

    pub async fn set_screen_share_camera_overlay(
        &self,
        enabled: bool,
        position: glyph_media::ScreenCameraPosition,
    ) -> Result<()> {
        self.cmd_tx
            .send(NetCommand::SetScreenShareCameraOverlay { enabled, position })
            .await
            .map_err(|_| NetError::Closed)
    }

    pub async fn set_audio_devices(
        &self,
        input: Option<String>,
        output: Option<String>,
    ) -> Result<()> {
        self.cmd_tx
            .send(NetCommand::SetAudioDevices { input, output })
            .await
            .map_err(|_| NetError::Closed)
    }

    pub async fn set_media_config(&self, config: glyph_protocol::MediaConfig) -> Result<()> {
        self.cmd_tx.send(NetCommand::SetMediaConfig { config }).await.map_err(|_| NetError::Closed)
    }

    pub async fn shutdown(&self) -> Result<()> {
        self.cmd_tx.send(NetCommand::Shutdown).await.map_err(|_| NetError::Closed)
    }
}

#[allow(clippy::too_many_arguments)]
async fn command_loop(
    mut cmds: mpsc::Receiver<NetCommand>,
    dm: DirectProtocol,
    rooms: GossipRooms,
    blobs: BlobStore,
    calls: CallProtocol,
    endpoint: Endpoint,
    router: Router,
    events: async_channel::Sender<NetEvent>,
) {
    let blob_semaphore = Arc::new(Semaphore::new(4));

    while let Some(cmd) = cmds.recv().await {
        match cmd {
            NetCommand::SendDirect { peer, packed, reply } => {
                let res =
                    tokio::time::timeout(std::time::Duration::from_secs(15), dm.send(peer, packed))
                        .await
                        .unwrap_or_else(|_| {
                            Err(NetError::Connect("send deadline exceeded".into()))
                        });
                if let Err(ref err) = res {
                    tracing::warn!(error = %err, "direct send failed");
                    let _ = events.try_send(NetEvent::Error { message: err.to_string() });
                }
                if let Some(reply) = reply {
                    let _ = reply.send(res);
                }
            }
            NetCommand::Connect { ticket } => {
                let dm_cloned = dm.clone();
                let events_cloned = events.clone();
                tokio::spawn(async move {
                    match crate::addr::endpoint_addr_from_ticket(&ticket) {
                        Ok(addr) => {
                            if let Err(err) = dm_cloned.connect_peer(addr).await {
                                let _ = events_cloned
                                    .send(NetEvent::Error { message: err.to_string() })
                                    .await;
                            }
                        }
                        Err(err) => {
                            let _ = events_cloned
                                .send(NetEvent::Error { message: err.to_string() })
                                .await;
                        }
                    }
                });
            }
            NetCommand::JoinGroup { chat_id, bootstrap } => {
                if let Err(err) = rooms.join(chat_id, bootstrap).await {
                    let _ = events.send(NetEvent::Error { message: err.to_string() }).await;
                }
            }
            NetCommand::Broadcast { chat_id, packed } => {
                if let Err(err) = rooms.broadcast(chat_id, packed).await {
                    let _ = events.send(NetEvent::Error { message: err.to_string() }).await;
                }
            }
            NetCommand::PutBlob { bytes, reply } => {
                let blobs_cloned = blobs.clone();
                let events_cloned = events.clone();
                let sem = blob_semaphore.clone();
                tokio::spawn(async move {
                    let _permit = sem.acquire().await;
                    let result = blobs_cloned.put(&bytes).await.map_err(|e| e.to_string());
                    if let Ok(hash) = result {
                        let _ = events_cloned
                            .send(NetEvent::FileStored { hash, size: bytes.len() as u64 })
                            .await;
                        let _ = reply.send(Ok(hash));
                    } else if let Err(err) = result {
                        let _ = events_cloned.send(NetEvent::Error { message: err.clone() }).await;
                        let _ = reply.send(Err(err));
                    }
                });
            }
            NetCommand::PutBlobFile { path, reply } => {
                let blobs_cloned = blobs.clone();
                let events_cloned = events.clone();
                let sem = blob_semaphore.clone();
                tokio::spawn(async move {
                    let _permit = sem.acquire().await;
                    let size = tokio::fs::metadata(&path).await.map(|m| m.len()).unwrap_or(0);
                    let result = blobs_cloned.put_file(&path).await.map_err(|e| e.to_string());
                    if let Ok(hash) = result {
                        let _ = events_cloned.send(NetEvent::FileStored { hash, size }).await;
                        let _ = reply.send(Ok(hash));
                    } else if let Err(err) = result {
                        let _ = events_cloned.send(NetEvent::Error { message: err.clone() }).await;
                        let _ = reply.send(Err(err));
                    }
                });
            }
            NetCommand::FetchBlob { hash, from, fallback, dest } => {
                let blobs_cloned = blobs.clone();
                let events_cloned = events.clone();
                let endpoint_cloned = endpoint.clone();
                let sem = blob_semaphore.clone();
                tokio::spawn(async move {
                    let _permit = sem.acquire().await;
                    if let Some(parent) = dest.parent() {
                        let _ = tokio::fs::create_dir_all(parent).await;
                    }
                    match blobs_cloned
                        .fetch_to_file(hash, from, fallback, &endpoint_cloned, &dest)
                        .await
                    {
                        Ok(_) => {
                            let _ =
                                events_cloned.send(NetEvent::BlobReady { hash, path: dest }).await;
                        }
                        Err(err) => {
                            let _ = events_cloned
                                .send(NetEvent::Error { message: err.to_string() })
                                .await;
                        }
                    }
                });
            }
            NetCommand::DialCall { peer, media } => {
                calls.set_call_media(peer, media);
                let calls_cloned = calls.clone();
                let events_cloned = events.clone();
                tokio::spawn(async move {
                    if let Err(err) = calls_cloned.dial(peer).await {
                        let _ =
                            events_cloned.send(NetEvent::Error { message: err.to_string() }).await;
                    }
                });
            }
            NetCommand::PrepareCall { peer, media } => {
                calls.set_call_media(peer, media);
            }
            NetCommand::HangupCall => {
                calls.hangup().await;
            }
            NetCommand::HangupPeer { peer } => {
                calls.hangup_peer(peer).await;
            }
            NetCommand::MuteCall { muted } => {
                calls.set_muted(muted).await;
            }
            NetCommand::SetScreenShare { enabled } => {
                calls.set_screen_sharing(enabled).await;
            }
            NetCommand::SetSystemAudioShare { enabled } => {
                calls.set_system_audio_enabled(enabled).await;
            }
            NetCommand::SetCameraEnabled { enabled } => {
                calls.set_camera_enabled(enabled).await;
            }
            NetCommand::SetScreenShareCameraOverlay { enabled, position } => {
                calls.set_screen_share_camera_overlay(enabled, position).await;
            }
            NetCommand::SetAudioDevices { input, output } => {
                calls.set_audio_devices(input, output);
            }
            NetCommand::SetMediaConfig { config } => {
                calls.set_media_config(config);
            }
            NetCommand::Shutdown => {
                let _ = router.shutdown().await;
                break;
            }
        }
    }
}

pub fn default_data_dir() -> std::path::PathBuf {
    dirs_fallback().join("glyph")
}

fn dirs_fallback() -> std::path::PathBuf {
    std::env::var_os("GLYPH_DATA_DIR")
        .map(std::path::PathBuf::from)
        .or_else(|| {
            #[allow(deprecated)]
            std::env::home_dir().map(|h| h.join(".local/share"))
        })
        .unwrap_or_else(|| Path::new(".").join("data"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use glyph_crypto::IdentityExt;
    use glyph_protocol::Payload;

    #[tokio::test]
    async fn test_p2p_node_connection() {
        let dir1 =
            std::env::temp_dir().join(format!("glyph-node-1-{}", glyph_protocol::unix_now_ms()));
        let dir2 =
            std::env::temp_dir().join(format!("glyph-node-2-{}", glyph_protocol::unix_now_ms()));

        let id1 = Identity::generate();
        let id2 = Identity::generate();

        let node1 = Node::start(NodeConfig {
            identity: id1.clone(),
            display_name: "Alice".into(),
            data_dir: dir1.clone(),
            relay_urls: Vec::new(),
        })
        .await
        .unwrap();

        let node2 = Node::start(NodeConfig {
            identity: id2.clone(),
            display_name: "Bob".into(),
            data_dir: dir2.clone(),
            relay_urls: Vec::new(),
        })
        .await
        .unwrap();

        let ev1 = node1.events.recv().await.unwrap();
        let ticket1 = match ev1 {
            NetEvent::Listening { ticket, .. } => ticket,
            other => panic!("expected listening, got {other:?}"),
        };

        let ev2 = node2.events.recv().await.unwrap();
        let ticket2 = match ev2 {
            NetEvent::Listening { ticket, .. } => ticket,
            other => panic!("expected listening, got {other:?}"),
        };

        println!("Ticket 1 addrs: {:?}, relay: {:?}", ticket1.addrs, ticket1.relay_url);
        println!("Ticket 2 addrs: {:?}, relay: {:?}", ticket2.addrs, ticket2.relay_url);

        node1.connect_ticket(ticket2.clone()).await.unwrap();

        let mut node1_online = false;
        let mut node2_online = false;

        let timeout = std::time::Duration::from_secs(5);
        let start = std::time::Instant::now();

        while start.elapsed() < timeout && (!node1_online || !node2_online) {
            tokio::select! {
                ev = node1.events.recv() => {
                    if let Ok(NetEvent::PeerOnline { endpoint_id, .. }) = ev
                        && endpoint_id == node2.endpoint_id {
                            node1_online = true;
                        }
                }
                ev = node2.events.recv() => {
                    if let Ok(NetEvent::PeerOnline { endpoint_id, .. }) = ev
                        && endpoint_id == node1.endpoint_id {
                            node2_online = true;
                        }
                }
                _ = tokio::time::sleep(std::time::Duration::from_millis(50)) => {}
            }
        }

        assert!(node1_online, "node1 did not see node2 online");
        assert!(node2_online, "node2 did not see node1 online");

        let (_, packed) = id1
            .sign_envelope(Payload::Chat {
                chat_id: glyph_protocol::ChatId::random(),
                message_id: glyph_protocol::MessageId::new(),
                body: "Hello Bob".into(),
                reply_to: None,
                attachments: vec![],
            })
            .unwrap();

        node1.send_direct(node2.endpoint_id, packed).await.unwrap();

        let ev_bob = tokio::time::timeout(std::time::Duration::from_secs(5), node2.events.recv())
            .await
            .expect("timeout waiting for msg")
            .expect("recv error");

        match ev_bob {
            NetEvent::Incoming { envelope, .. } => match envelope.payload {
                Payload::Chat { body, .. } => assert_eq!(body, "Hello Bob"),
                other => panic!("expected chat, got {other:?}"),
            },
            other => panic!("expected incoming, got {other:?}"),
        }

        let _ = node1.shutdown().await;
        let _ = node2.shutdown().await;
        let _ = std::fs::remove_dir_all(&dir1);
        let _ = std::fs::remove_dir_all(&dir2);
    }
}
