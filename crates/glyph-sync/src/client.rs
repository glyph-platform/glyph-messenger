use anyhow::{Result, anyhow};
use glyph_crypto::{EncryptedApplicationEnvelope, Identity, IdentityExt};
use glyph_protocol::{
    BlobHash, BlobQuery, BlobUpload, ChatCursor, EndpointId, KeyPackageQuery, KeyPackageUpload,
    PROTOCOL_VERSION, Payload, SYNC_ALPN, ServerEnvelope, SyncRequest, SyncResponse,
    decode_envelope,
};
use glyph_store::Store;
use iroh::Endpoint;
use iroh::endpoint::Connection;
use serde::{Deserialize, Serialize};
use std::str::FromStr;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::sync::{Mutex, RwLock};
use tracing::{debug, info, warn};

pub const MAX_FRAME: usize = iroh_p2p_core::DEFAULT_MAX_FRAME_SIZE;

pub async fn write_frame<W: AsyncWrite + Unpin>(writer: &mut W, bytes: &[u8]) -> Result<()> {
    iroh_p2p_core::framing::write_frame(writer, bytes).await.map_err(Into::into)
}

pub async fn read_frame<R: AsyncRead + Unpin>(reader: &mut R) -> Result<Vec<u8>> {
    iroh_p2p_core::framing::read_frame(reader, MAX_FRAME).await.map_err(Into::into)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SyncState {
    Connected,
    Syncing { progress: u8 },
    Offline,
    Reconnecting,
}

#[derive(Debug, Clone)]
pub enum SyncEvent {
    StatusChanged(SyncState),
    EnvelopesReceived(Vec<ServerEnvelope>),
    Error(String),
}

#[derive(Debug, Clone)]
pub struct SyncConfig {
    pub server_target: String,
    pub device_id: EndpointId,
    pub poll_interval: Duration,
}

impl Default for SyncConfig {
    fn default() -> Self {
        Self {
            server_target: String::new(),
            device_id: EndpointId([0u8; 32]),
            poll_interval: Duration::from_millis(1500),
        }
    }
}

pub fn parse_server_addr(target: &str) -> Result<iroh::EndpointAddr> {
    let target = target.trim();
    if target.is_empty() {
        return Err(anyhow!("Empty server target"));
    }
    if target.starts_with(glyph_protocol::TICKET_PREFIX) || target.starts_with("glyph1:") {
        let ticket = glyph_protocol::InviteTicket::decode_string(target)
            .map_err(|e| anyhow!("Failed to decode ticket: {e}"))?;
        let pubkey = iroh::PublicKey::from_bytes(ticket.endpoint_id.as_bytes())
            .map_err(|_| anyhow!("invalid endpoint id"))?;
        let mut addr = iroh::EndpointAddr::new(pubkey);
        if let Some(url) = ticket.relay_url
            && !url.is_empty()
        {
            let relay: iroh::RelayUrl =
                url.parse().map_err(|e| anyhow!("invalid relay url: {e}"))?;
            addr = addr.with_relay_url(relay);
        }
        for s in ticket.addrs {
            if let Ok(ip) = s.parse() {
                addr = addr.with_ip_addr(ip);
            }
        }
        Ok(addr)
    } else if let Ok(ep) = EndpointId::from_str(target) {
        let pubkey = iroh::PublicKey::from_bytes(ep.as_bytes())
            .map_err(|_| anyhow!("invalid endpoint id"))?;
        Ok(iroh::EndpointAddr::new(pubkey))
    } else {
        Err(anyhow!("Invalid server target: must be ticket (glyph1:...) or EndpointId hex"))
    }
}

#[derive(Clone)]
pub struct SyncClient {
    endpoint: Endpoint,
    identity: Identity,
    display_name: String,
    config: Arc<SyncConfig>,
    state: Arc<RwLock<SyncState>>,
    conn: Arc<Mutex<Option<Connection>>>,
}

impl SyncClient {
    pub fn new(
        endpoint: Endpoint,
        identity: Identity,
        display_name: String,
        config: SyncConfig,
    ) -> Self {
        Self {
            endpoint,
            identity,
            display_name,
            config: Arc::new(config),
            state: Arc::new(RwLock::new(SyncState::Offline)),
            conn: Arc::new(Mutex::new(None)),
        }
    }

    pub fn config(&self) -> &SyncConfig {
        &self.config
    }

    pub async fn current_state(&self) -> SyncState {
        *self.state.read().await
    }

    async fn get_or_connect(&self) -> Result<Connection> {
        let mut guard = self.conn.lock().await;
        if let Some(ref conn) = *guard
            && conn.close_reason().is_none()
        {
            return Ok(conn.clone());
        }

        let addr = parse_server_addr(&self.config.server_target)?;
        let conn = self
            .endpoint
            .connect(addr, SYNC_ALPN)
            .await
            .map_err(|e| anyhow!("Failed to connect to server: {e}"))?;

        // Perform Handshake
        let (mut send, mut recv) = conn.open_bi().await?;
        let (_, hs_bytes) = self.identity.sign_envelope(Payload::Handshake {
            display_name: self.display_name.clone(),
            protocol_version: PROTOCOL_VERSION,
            avatar_hash: None,
        })?;
        write_frame(&mut send, &hs_bytes).await?;
        let frame = read_frame(&mut recv).await?;
        let (resp, _) = decode_envelope(&frame)?;
        match resp.payload {
            Payload::HandshakeAck { accepted: true, .. } => {
                *guard = Some(conn.clone());
                Ok(conn)
            }
            Payload::HandshakeAck { accepted: false, .. } => {
                Err(anyhow!("Server rejected handshake"))
            }
            other => Err(anyhow!("Unexpected handshake response: {}", other.kind_name())),
        }
    }

    async fn rpc(&self, payload: Payload) -> Result<Payload> {
        let conn = self.get_or_connect().await?;
        let (mut send, mut recv) = conn.open_bi().await?;
        let (_, req_bytes) = self.identity.sign_envelope(payload)?;
        write_frame(&mut send, &req_bytes).await?;
        let frame = read_frame(&mut recv).await?;
        let (resp, _) = decode_envelope(&frame)?;
        Ok(resp.payload)
    }

    pub async fn check_health(&self) -> bool {
        matches!(self.rpc(Payload::Ping { seq: 1 }).await, Ok(Payload::Pong { .. }))
    }

    pub async fn upload_key_packages(&self, key_packages: Vec<Vec<u8>>) -> Result<()> {
        self.rpc(Payload::KeyUpload(KeyPackageUpload {
            endpoint_id: self.config.device_id,
            key_packages,
        }))
        .await?;
        Ok(())
    }

    pub async fn fetch_key_package(&self, peer: EndpointId) -> Result<Option<Vec<u8>>> {
        let resp = self.rpc(Payload::KeyQuery(KeyPackageQuery { endpoint_id: peer })).await?;
        match resp {
            Payload::KeyResponse(res) => Ok(res.key_package),
            other => Err(anyhow!("Unexpected key query response: {}", other.kind_name())),
        }
    }

    /// Only an MLS-produced application envelope may be sent to the server.
    ///
    /// ```compile_fail
    /// async fn plaintext(client: &glyph_sync::SyncClient, raw: glyph_protocol::ServerEnvelope) {
    ///     client.send_envelope(raw).await.unwrap();
    /// }
    /// ```
    pub async fn send_envelope(
        &self,
        encrypted: EncryptedApplicationEnvelope,
    ) -> Result<ServerEnvelope> {
        let envelope = encrypted
            .into_server_envelope(self.identity.endpoint_id(), glyph_protocol::unix_now_ms());
        let mut sent = envelope.clone();
        let resp = self.rpc(Payload::ServerEnvelope(envelope)).await?;
        match resp {
            Payload::ServerEnvelopeAck(ack) => {
                sent.seq_id = ack.seq_id;
                Ok(sent)
            }
            other => Err(anyhow!("Unexpected send_envelope response: {}", other.kind_name())),
        }
    }

    pub async fn sync_envelopes(&self, cursors: Vec<ChatCursor>) -> Result<SyncResponse> {
        let resp = self
            .rpc(Payload::SyncRequest(SyncRequest {
                device_id: self.config.device_id,
                cursors,
                limit: 100,
            }))
            .await?;
        match resp {
            Payload::SyncResponse(sync_resp) => Ok(sync_resp),
            other => Err(anyhow!("Unexpected sync response: {}", other.kind_name())),
        }
    }

    pub fn server_endpoint_id(&self) -> Option<EndpointId> {
        parse_server_addr(&self.config.server_target)
            .ok()
            .map(|addr| EndpointId(*addr.id.as_bytes()))
    }

    pub async fn upload_blob(&self, hash: BlobHash, data: Vec<u8>) -> Result<()> {
        let resp = self.rpc(Payload::BlobUpload(BlobUpload { hash, data })).await?;
        match resp {
            Payload::BlobUploadAck(ack_hash) if ack_hash == hash => Ok(()),
            Payload::BlobUploadAck(_) => Err(anyhow!("Hash mismatch in BlobUploadAck")),
            other => Err(anyhow!("Unexpected upload_blob response: {}", other.kind_name())),
        }
    }

    pub async fn fetch_blob(&self, hash: BlobHash) -> Result<Option<Vec<u8>>> {
        let resp = self.rpc(Payload::BlobQuery(BlobQuery { hash })).await?;
        match resp {
            Payload::BlobResponse(res) => Ok(res.data),
            other => Err(anyhow!("Unexpected fetch_blob response: {}", other.kind_name())),
        }
    }

    pub fn spawn_worker(
        self: Arc<Self>,
        store: Store,
        event_tx: async_channel::Sender<SyncEvent>,
    ) -> tokio::task::JoinHandle<()> {
        tokio::spawn(async move {
            let mut is_online = false;
            loop {
                if self.config.server_target.trim().is_empty() {
                    tokio::time::sleep(Duration::from_secs(3)).await;
                    continue;
                }

                // Try to establish connection and open long-lived push subscription stream
                let conn = match self.get_or_connect().await {
                    Ok(c) => c,
                    Err(e) => {
                        if is_online {
                            warn!("Disconnected from Glyph Server: {e}");
                            is_online = false;
                            *self.state.write().await = SyncState::Offline;
                            let _ =
                                event_tx.send(SyncEvent::StatusChanged(SyncState::Offline)).await;
                        }
                        tokio::time::sleep(self.config.poll_interval).await;
                        continue;
                    }
                };

                let push_stream = conn.open_bi().await;
                let (mut push_send, mut push_recv) = match push_stream {
                    Ok(streams) => streams,
                    Err(e) => {
                        debug!("Failed to open push stream: {e}");
                        tokio::time::sleep(self.config.poll_interval).await;
                        continue;
                    }
                };

                // Handshake on push stream
                let (_, hs_bytes) = match self.identity.sign_envelope(Payload::Handshake {
                    display_name: self.display_name.clone(),
                    protocol_version: PROTOCOL_VERSION,
                    avatar_hash: None,
                }) {
                    Ok(b) => b,
                    Err(_) => break,
                };

                if write_frame(&mut push_send, &hs_bytes).await.is_err() {
                    tokio::time::sleep(self.config.poll_interval).await;
                    continue;
                }

                let ack_frame = match read_frame(&mut push_recv).await {
                    Ok(f) => f,
                    Err(_) => {
                        tokio::time::sleep(self.config.poll_interval).await;
                        continue;
                    }
                };

                let accepted = match decode_envelope(&ack_frame) {
                    Ok((env, _)) => {
                        matches!(env.payload, Payload::HandshakeAck { accepted: true, .. })
                    }
                    Err(_) => false,
                };

                if !accepted {
                    warn!("Server rejected handshake on push stream");
                    tokio::time::sleep(self.config.poll_interval).await;
                    continue;
                }

                if !is_online {
                    info!("Connected to Glyph Server via iroh with live push");
                    is_online = true;
                    *self.state.write().await = SyncState::Connected;
                    let _ = event_tx.send(SyncEvent::StatusChanged(SyncState::Connected)).await;
                }

                // Initial catch-up sync right after connecting
                let cursors = store.all_sync_cursors().unwrap_or_default();
                if let Ok(resp) = self.sync_envelopes(cursors).await
                    && !resp.envelopes.is_empty()
                {
                    for env in &resp.envelopes {
                        let _ = store.update_sync_cursor(env.chat_id, env.seq_id);
                        let _ = store.set_chat_seq_id(env.chat_id, env.seq_id);
                    }
                    let _ = event_tx.send(SyncEvent::EnvelopesReceived(resp.envelopes)).await;
                }

                // Concurrent loop: push listener + periodic poll fallback
                let mut poll_interval = tokio::time::interval(self.config.poll_interval);
                poll_interval.tick().await; // Consume first immediate tick

                loop {
                    tokio::select! {
                        // 1. Instant real-time push from server!
                        pushed = read_frame(&mut push_recv) => {
                            match pushed {
                                Ok(frame) => {
                                    if let Ok((env, _)) = decode_envelope(&frame)
                                        && let Payload::ServerEnvelope(server_env) = env.payload {
                                            debug!(chat_id = ?server_env.chat_id, seq_id = server_env.seq_id, "Real-time push envelope received");
                                            let _ = store.update_sync_cursor(server_env.chat_id, server_env.seq_id);
                                            let _ = store.set_chat_seq_id(server_env.chat_id, server_env.seq_id);
                                            let _ = event_tx.send(SyncEvent::EnvelopesReceived(vec![server_env])).await;
                                        }
                                }
                                Err(_) => {
                                    debug!("Live push stream terminated");
                                    break;
                                }
                            }
                        }
                        // 2. Periodic poll / heartbeat fallback
                        _ = poll_interval.tick() => {
                            let cursors = store.all_sync_cursors().unwrap_or_default();
                            match self.sync_envelopes(cursors).await {
                                Ok(resp) => {
                                    if !resp.envelopes.is_empty() {
                                        for env in &resp.envelopes {
                                            let _ = store.update_sync_cursor(env.chat_id, env.seq_id);
                                            let _ = store.set_chat_seq_id(env.chat_id, env.seq_id);
                                        }
                                        let _ = event_tx.send(SyncEvent::EnvelopesReceived(resp.envelopes)).await;
                                    }
                                }
                                Err(_) => {
                                    if !self.check_health().await {
                                        break;
                                    }
                                }
                            }
                        }
                    }
                }

                if is_online {
                    warn!("Disconnected from Glyph Server; reconnecting...");
                    is_online = false;
                    *self.state.write().await = SyncState::Offline;
                    let _ = event_tx.send(SyncEvent::StatusChanged(SyncState::Offline)).await;
                }
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glyph_protocol::{ChatCursor, ChatId, InviteTicket, SYNC_ALPN};
    use glyph_server::{ServerDb, ServerProtocol};
    use iroh::endpoint::presets;
    use iroh::protocol::Router;

    #[tokio::test]
    async fn test_sync_client_integration() {
        let server_dir = std::env::temp_dir()
            .join(format!("glyph-sync-test-srv-{}", glyph_protocol::unix_now_ms()));
        let db = ServerDb::open(&server_dir).unwrap();
        let server_identity = Identity::generate();

        let server_endpoint = Endpoint::builder(presets::N0)
            .secret_key(server_identity.secret().clone())
            .alpns(vec![SYNC_ALPN.to_vec()])
            .bind()
            .await
            .unwrap();

        let server_proto = ServerProtocol::new(server_identity.clone(), db, None);
        let _router =
            Router::builder(server_endpoint.clone()).accept(SYNC_ALPN, server_proto).spawn();

        let addrs: Vec<String> = server_endpoint
            .bound_sockets()
            .into_iter()
            .map(|s| format!("127.0.0.1:{}", s.port()))
            .collect();
        let ticket =
            InviteTicket::unsigned(server_identity.endpoint_id(), None, addrs, "Server".into());
        let signed_ticket = server_identity.sign_ticket(ticket).unwrap();
        let ticket_str = signed_ticket.encode_string().unwrap();

        let client_identity = Identity::generate();
        let client_endpoint = Endpoint::builder(presets::N0)
            .secret_key(client_identity.secret().clone())
            .bind()
            .await
            .unwrap();

        let client = SyncClient::new(
            client_endpoint,
            client_identity.clone(),
            "Client".into(),
            SyncConfig {
                server_target: ticket_str.clone(),
                device_id: client_identity.endpoint_id(),
                poll_interval: Duration::from_millis(50),
            },
        );

        // 1. Health
        assert!(client.check_health().await);

        // 2. Key packages
        let pkg = vec![0xaa, 0xbb, 0xcc];
        client.upload_key_packages(vec![pkg.clone()]).await.unwrap();
        let fetched =
            client.fetch_key_package(client_identity.endpoint_id()).await.unwrap().unwrap();
        assert_eq!(fetched, pkg);

        // 3. Blob upload & query
        let blob_hash = BlobHash([99u8; 32]);
        let blob_data = vec![11, 22, 33, 44];
        client.upload_blob(blob_hash, blob_data.clone()).await.unwrap();
        let fetched_blob = client.fetch_blob(blob_hash).await.unwrap().unwrap();
        assert_eq!(fetched_blob, blob_data);

        // 4. Send Envelope
        let chat_id = ChatId([5u8; 32]);
        let mut mls = glyph_crypto::MlsEngine::open(
            &server_dir.join("client-mls"),
            client_identity.endpoint_id(),
        )
        .unwrap();
        mls.create_group(chat_id).unwrap();
        let encrypted = mls.encrypt_application(chat_id, b"secret chat content").unwrap();
        let sent = client.send_envelope(encrypted).await.unwrap();
        assert!(glyph_protocol::decode_payload(&sent.ciphertext).is_err());
        assert_eq!(sent.seq_id, 1);

        // 5. Sync Envelopes
        let synced =
            client.sync_envelopes(vec![ChatCursor { chat_id, last_seq_id: 0 }]).await.unwrap();
        assert_eq!(synced.envelopes.len(), 1);
        assert_eq!(synced.envelopes[0].seq_id, 1);
        assert_eq!(synced.envelopes[0].ciphertext, sent.ciphertext);

        // 6. Real-time push integration test: Client B subscribes via spawn_worker
        let client_b_identity = Identity::generate();
        let client_b_endpoint = Endpoint::builder(presets::N0)
            .secret_key(client_b_identity.secret().clone())
            .bind()
            .await
            .unwrap();
        let client_b = Arc::new(SyncClient::new(
            client_b_endpoint,
            client_b_identity.clone(),
            "Client B".into(),
            SyncConfig {
                server_target: ticket_str,
                device_id: client_b_identity.endpoint_id(),
                poll_interval: Duration::from_secs(60), // long poll interval to verify instant push!
            },
        ));
        let store_b_dir = std::env::temp_dir()
            .join(format!("glyph-test-store-b-{}", glyph_protocol::unix_now_ms()));
        let store_b = Store::open(&store_b_dir).unwrap();
        let (event_tx, event_rx) = async_channel::bounded(32);
        let worker_handle = client_b.spawn_worker(store_b, event_tx);

        // Wait for Client B to connect and establish push subscription
        let connected_ev =
            tokio::time::timeout(Duration::from_secs(5), event_rx.recv()).await.unwrap().unwrap();
        assert!(matches!(connected_ev, SyncEvent::StatusChanged(SyncState::Connected)));

        // Client A sends an envelope
        let pushed_env = mls.encrypt_application(chat_id, b"another secret").unwrap();
        let pushed = client.send_envelope(pushed_env).await.unwrap();

        // Client B should receive the pushed envelope INSTANTLY (without waiting for poll)
        let push_ev = tokio::time::timeout(Duration::from_millis(500), event_rx.recv())
            .await
            .unwrap()
            .unwrap();
        if let SyncEvent::EnvelopesReceived(envs) = push_ev {
            assert_eq!(envs.len(), 1);
            assert_eq!(envs[0].seq_id, 2);
            assert_eq!(envs[0].ciphertext, pushed.ciphertext);
        } else {
            panic!("Expected EnvelopesReceived event, got {push_ev:?}");
        }

        worker_handle.abort();
        let _ = std::fs::remove_dir_all(&store_b_dir);
        let _ = std::fs::remove_dir_all(&server_dir);
    }
}
