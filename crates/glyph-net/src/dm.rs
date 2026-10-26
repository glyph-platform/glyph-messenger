//! Direct-message protocol over a long-lived QUIC bi-stream.
//!
//! ALPN: `glyph/dm/1`. Packed Cap'n Proto envelopes, length-prefixed.

use std::collections::HashMap;
use std::sync::Arc;

use crate::delivery_verification::verify_delivery;
use glyph_crypto::{Identity, IdentityExt, ReplayFilter};
use glyph_protocol::{ALPN, EndpointId, Payload};
use iroh::Endpoint;
use iroh::endpoint::{Connection, RecvStream, SendStream};
use iroh::protocol::{AcceptError, ProtocolHandler};
use tokio::sync::{Mutex, mpsc};
use tracing::{debug, info, warn};

use crate::addr::{PeerBook, glyph_id};
use crate::error::{NetError, Result};
use crate::events::NetEvent;
use crate::framing::{read_frame, write_frame};

#[derive(Clone)]
pub struct DirectProtocol {
    inner: Arc<DirectInner>,
}

impl std::fmt::Debug for DirectProtocol {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DirectProtocol").finish_non_exhaustive()
    }
}

struct DirectInner {
    identity: Identity,
    display_name: String,
    endpoint: Endpoint,
    events: async_channel::Sender<NetEvent>,
    sessions: Mutex<HashMap<EndpointId, mpsc::Sender<Vec<u8>>>>,
    replay_filter: Arc<ReplayFilter>,
    peer_book: PeerBook,
    fallback_relays: Vec<iroh::RelayUrl>,
}

impl DirectProtocol {
    pub fn new(
        identity: Identity,
        display_name: String,
        endpoint: Endpoint,
        events: async_channel::Sender<NetEvent>,
        replay_filter: Arc<ReplayFilter>,
        peer_book: PeerBook,
        fallback_relays: Vec<iroh::RelayUrl>,
    ) -> Self {
        Self {
            inner: Arc::new(DirectInner {
                identity,
                display_name,
                endpoint,
                events,
                sessions: Mutex::new(HashMap::new()),
                replay_filter,
                peer_book,
                fallback_relays,
            }),
        }
    }

    pub async fn send(&self, peer: EndpointId, packed: Vec<u8>) -> Result<()> {
        if let Some(tx) = self.inner.sessions.lock().await.get(&peer).cloned() {
            tx.send(packed).await.map_err(|_| NetError::Closed)?;
            return Ok(());
        }
        self.dial(peer, packed).await
    }

    pub async fn connect_peer(&self, addr: iroh::EndpointAddr) -> Result<()> {
        let peer = glyph_id(addr.id);
        self.inner.peer_book.update(addr.clone());
        if self.inner.sessions.lock().await.contains_key(&peer) {
            return Ok(());
        }
        self.dial_addr(addr, None).await
    }

    async fn dial(&self, peer: EndpointId, first: Vec<u8>) -> Result<()> {
        let addr = self.inner.peer_book.get_or_create(peer)?;
        self.dial_addr(addr, Some(first)).await
    }

    async fn dial_addr(&self, addr: iroh::EndpointAddr, first: Option<Vec<u8>>) -> Result<()> {
        let peer = glyph_id(addr.id);
        info!(peer = %peer, "dialing");
        let conn = match self.inner.endpoint.connect(addr.clone(), ALPN).await {
            Ok(c) => c,
            Err(initial_err) => {
                warn!(
                    peer = %peer,
                    error = %initial_err,
                    "Direct connect to peer failed; attempting fallback candidate relays..."
                );
                let mut fallback_conn = None;
                for relay_url in &self.inner.fallback_relays {
                    if addr.relay_urls().any(|u| u == relay_url) {
                        continue;
                    }
                    let alt_addr = addr.clone().with_relay_url(relay_url.clone());
                    match tokio::time::timeout(
                        std::time::Duration::from_secs(3),
                        self.inner.endpoint.connect(alt_addr, ALPN),
                    )
                    .await
                    {
                        Ok(Ok(c)) => {
                            info!(peer = %peer, relay = %relay_url, "Connected to peer via fallback relay!");
                            self.inner.peer_book.add_relay(peer, relay_url.clone());
                            fallback_conn = Some(c);
                            break;
                        }
                        _ => {}
                    }
                }
                fallback_conn.ok_or_else(|| NetError::Connect(initial_err.to_string()))?
            }
        };
        let (send, recv) = conn.open_bi().await.map_err(|e| NetError::Connect(e.to_string()))?;
        self.spawn_session(peer, conn, send, recv, true, first).await
    }

    async fn spawn_session(
        &self,
        peer: EndpointId,
        conn: Connection,
        mut send: SendStream,
        mut recv: RecvStream,
        we_opened: bool,
        first: Option<Vec<u8>>,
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

        let (tx, mut rx) = mpsc::channel::<Vec<u8>>(64);
        {
            let mut sessions = self.inner.sessions.lock().await;
            if let Some(existing) = sessions.get(&peer)
                && !existing.is_closed()
            {
                if let Some(first) = first {
                    let _ = existing.send(first).await;
                }
                return Ok(());
            }
            sessions.insert(peer, tx.clone());
        }

        if we_opened {
            let (_, packed) = self.inner.identity.sign_envelope(Payload::Handshake {
                display_name: self.inner.display_name.clone(),
                protocol_version: glyph_protocol::PROTOCOL_VERSION,
                avatar_hash: None,
            })?;
            write_frame(&mut send, &packed).await?;
            if let Some(first) = first {
                write_frame(&mut send, &first).await?;
            }
        }

        let inner = self.inner.clone();
        let writer_identity = inner.identity.clone();
        tokio::spawn(async move {
            if let Err(err) = writer_loop(&mut send, &mut rx, &writer_identity).await {
                debug!(%peer, %err, "dm writer ended");
            }
        });

        let writer_tx = tx.clone();
        let reader_inner = self.inner.clone();
        tokio::spawn(async move {
            let result = reader_loop(&mut recv, peer, &reader_inner, we_opened, &writer_tx).await;
            if let Err(err) = result {
                debug!(%peer, %err, "dm reader ended");
            }
            reader_inner.sessions.lock().await.remove(&peer);
            let _ = reader_inner.events.send(NetEvent::PeerOffline { endpoint_id: peer }).await;
            conn.close(0u32.into(), b"bye");
        });

        Ok(())
    }
}

impl ProtocolHandler for DirectProtocol {
    async fn accept(&self, connection: Connection) -> std::result::Result<(), AcceptError> {
        let remote = glyph_id(connection.remote_id());
        info!(peer = %remote, "accepted dm");
        let (send, recv) = connection.accept_bi().await?;
        self.spawn_session(remote, connection, send, recv, false, None)
            .await
            .map_err(|e| AcceptError::from(std::io::Error::other(e.to_string())))?;
        Ok(())
    }
}

async fn writer_loop(
    send: &mut SendStream,
    rx: &mut mpsc::Receiver<Vec<u8>>,
    identity: &Identity,
) -> Result<()> {
    let mut ping_seq = 0u64;
    let mut ping_interval = tokio::time::interval(std::time::Duration::from_secs(25));
    // Consume initial immediate tick
    ping_interval.tick().await;

    loop {
        tokio::select! {
            frame = rx.recv() => {
                match frame {
                    Some(f) => write_frame(send, &f).await?,
                    None => break,
                }
            }
            _ = ping_interval.tick() => {
                ping_seq = ping_seq.wrapping_add(1);
                if let Ok((_, ping_packed)) = identity.sign_envelope(Payload::Ping { seq: ping_seq }) {
                    let _ = write_frame(send, &ping_packed).await;
                }
            }
        }
    }
    Ok(())
}

const READ_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(60);

#[derive(Debug, PartialEq, Eq)]
enum DmState {
    AwaitingHandshake,
    AwaitingAck,
    Active,
}

async fn reader_loop(
    recv: &mut RecvStream,
    peer: EndpointId,
    inner: &DirectInner,
    we_opened: bool,
    writer_tx: &mpsc::Sender<Vec<u8>>,
) -> Result<()> {
    let mut state = if we_opened { DmState::AwaitingAck } else { DmState::AwaitingHandshake };

    loop {
        let read_future = read_frame(recv);
        let packed = match tokio::time::timeout(READ_TIMEOUT, read_future).await {
            Ok(Ok(p)) => p,
            Ok(Err(NetError::Io(e))) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Ok(Err(err)) => return Err(err),
            Err(_) => {
                warn!(%peer, "dm session timed out (no heartbeat for 60s)");
                return Err(NetError::Other("session heartbeat timeout".into()));
            }
        };

        let env = match verify_delivery(&packed, &inner.replay_filter) {
            Ok(env) => env,
            Err(err) => {
                warn!(%peer, %err, "dropping unsigned/invalid/replayed envelope");
                continue;
            }
        };
        if env.sender != peer {
            warn!(%peer, sender = %env.sender, "sender mismatch");
            continue;
        }

        match (&state, &env.payload) {
            (
                DmState::AwaitingHandshake,
                Payload::Handshake { display_name: name, protocol_version, .. },
            ) => {
                if *protocol_version != glyph_protocol::PROTOCOL_VERSION {
                    warn!(%peer, version = protocol_version, "protocol version mismatch in handshake");
                }
                if let Ok((_, ack_packed)) = inner.identity.sign_envelope(Payload::HandshakeAck {
                    display_name: inner.display_name.to_string(),
                    protocol_version: glyph_protocol::PROTOCOL_VERSION,
                    accepted: true,
                }) {
                    let _ = writer_tx.send(ack_packed).await;
                }
                state = DmState::Active;
                // Queue the ack before announcing the session: the core may immediately
                // send a profile, which the remote side only accepts after its handshake.
                let _ = inner
                    .events
                    .send(NetEvent::PeerOnline { endpoint_id: peer, display_name: name.clone() })
                    .await;
            }
            (DmState::AwaitingAck, Payload::HandshakeAck { display_name: name, accepted, .. }) => {
                if *accepted {
                    let _ = inner
                        .events
                        .send(NetEvent::PeerOnline {
                            endpoint_id: peer,
                            display_name: name.clone(),
                        })
                        .await;
                    state = DmState::Active;
                } else {
                    warn!(%peer, "handshake was rejected by peer");
                    return Err(NetError::Other("handshake rejected".into()));
                }
            }
            (DmState::AwaitingAck, Payload::Handshake { display_name: name, .. }) => {
                // Simultaneous opening: peer also sent Handshake
                if let Ok((_, ack_packed)) = inner.identity.sign_envelope(Payload::HandshakeAck {
                    display_name: inner.display_name.to_string(),
                    protocol_version: glyph_protocol::PROTOCOL_VERSION,
                    accepted: true,
                }) {
                    let _ = writer_tx.send(ack_packed).await;
                }
                state = DmState::Active;
                let _ = inner
                    .events
                    .send(NetEvent::PeerOnline { endpoint_id: peer, display_name: name.clone() })
                    .await;
            }
            (DmState::Active, Payload::Ping { seq }) => {
                if let Ok((_, pong_packed)) =
                    inner.identity.sign_envelope(Payload::Pong { seq: *seq })
                {
                    let _ = writer_tx.send(pong_packed).await;
                }
            }
            (DmState::Active, Payload::Pong { .. }) => {
                debug!(%peer, "heartbeat pong received");
            }
            (DmState::Active, _) => {
                let _ = inner
                    .events
                    .send(NetEvent::Incoming { envelope: env, packed, via_gossip: false })
                    .await;
            }
            (DmState::AwaitingHandshake | DmState::AwaitingAck, other) => {
                warn!(%peer, payload = other.kind_name(), "dropping payload before handshake completed");
            }
        }
    }
    Ok(())
}
