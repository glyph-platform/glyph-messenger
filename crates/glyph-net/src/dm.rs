//! Direct-message protocol over a long-lived QUIC bi-stream.
//!
//! ALPN: `glyph/dm/1`. Packed Cap'n Proto envelopes, length-prefixed.

use std::collections::HashMap;
use std::sync::Arc;

use glyph_crypto::{Identity, verify_envelope};
use glyph_protocol::{ALPN, EndpointId, Payload};
use iroh::Endpoint;
use iroh::endpoint::{Connection, RecvStream, SendStream};
use iroh::protocol::{AcceptError, ProtocolHandler};
use tokio::sync::{Mutex, mpsc};
use tracing::{debug, info, warn};

use crate::addr::{glyph_id, iroh_id};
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
}

impl DirectProtocol {
    pub fn new(
        identity: Identity,
        display_name: String,
        endpoint: Endpoint,
        events: async_channel::Sender<NetEvent>,
    ) -> Self {
        Self {
            inner: Arc::new(DirectInner {
                identity,
                display_name,
                endpoint,
                events,
                sessions: Mutex::new(HashMap::new()),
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
        if self.inner.sessions.lock().await.contains_key(&peer) {
            return Ok(());
        }
        self.dial_addr(addr, None).await
    }

    async fn dial(&self, peer: EndpointId, first: Vec<u8>) -> Result<()> {
        let addr = iroh::EndpointAddr::new(iroh_id(peer)?);
        self.dial_addr(addr, Some(first)).await
    }

    async fn dial_addr(&self, addr: iroh::EndpointAddr, first: Option<Vec<u8>>) -> Result<()> {
        let peer = glyph_id(addr.id);
        info!(peer = %peer, "dialing");
        let conn = self
            .inner
            .endpoint
            .connect(addr, ALPN)
            .await
            .map_err(|e| NetError::Connect(e.to_string()))?;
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
        let (tx, mut rx) = mpsc::channel::<Vec<u8>>(64);
        {
            let mut sessions = self.inner.sessions.lock().await;
            if let Some(existing) = sessions.get(&peer) {
                if !existing.is_closed() {
                    if let Some(first) = first {
                        let _ = existing.send(first).await;
                    }
                    return Ok(());
                }
            }
            sessions.insert(peer, tx);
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
        } else {
            let (_, packed) = self.inner.identity.sign_envelope(Payload::HandshakeAck {
                display_name: self.inner.display_name.clone(),
                protocol_version: glyph_protocol::PROTOCOL_VERSION,
                accepted: true,
            })?;
            write_frame(&mut send, &packed).await?;
        }

        let events = self.inner.events.clone();
        let identity = self.inner.identity.clone();
        let display_name = self.inner.display_name.clone();
        let sessions = self.inner.clone();

        tokio::spawn(async move {
            if let Err(err) = writer_loop(&mut send, &mut rx).await {
                debug!(%peer, %err, "dm writer ended");
            }
        });

        let events_clone = events.clone();
        tokio::spawn(async move {
            let result =
                reader_loop(&mut recv, peer, &identity, &display_name, we_opened, &events_clone)
                    .await;
            if let Err(err) = result {
                debug!(%peer, %err, "dm reader ended");
            }
            sessions.sessions.lock().await.remove(&peer);
            let _ = events.send(NetEvent::PeerOffline { endpoint_id: peer }).await;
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

async fn writer_loop(send: &mut SendStream, rx: &mut mpsc::Receiver<Vec<u8>>) -> Result<()> {
    while let Some(frame) = rx.recv().await {
        write_frame(send, &frame).await?;
    }
    Ok(())
}

async fn reader_loop(
    recv: &mut RecvStream,
    peer: EndpointId,
    identity: &Identity,
    display_name: &str,
    we_opened: bool,
    events: &async_channel::Sender<NetEvent>,
) -> Result<()> {
    loop {
        let packed = match read_frame(recv).await {
            Ok(p) => p,
            Err(NetError::Io(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(err) => return Err(err),
        };
        let env = match verify_envelope(&packed) {
            Ok(env) => env,
            Err(err) => {
                warn!(%peer, %err, "dropping unsigned/invalid envelope");
                continue;
            }
        };
        if env.sender != peer {
            warn!(%peer, sender = %env.sender, "sender mismatch");
            continue;
        }
        match &env.payload {
            Payload::Handshake { display_name: name, .. } => {
                let _ = events
                    .send(NetEvent::PeerOnline { endpoint_id: peer, display_name: name.clone() })
                    .await;
                if !we_opened {
                    let (_, packed) = identity.sign_envelope(Payload::HandshakeAck {
                        display_name: display_name.to_string(),
                        protocol_version: glyph_protocol::PROTOCOL_VERSION,
                        accepted: true,
                    })?;
                    // handshake ack is sent by the accept-side writer via... we don't have
                    // the writer here. Emit as Incoming so core can reply, and also send
                    // via a one-off on this recv's paired send — handled in spawn_session
                    // by treating Handshake specially below through events.
                    let _ = packed;
                }
            }
            Payload::HandshakeAck { display_name: name, .. } => {
                let _ = events
                    .send(NetEvent::PeerOnline { endpoint_id: peer, display_name: name.clone() })
                    .await;
            }
            _ => {}
        }
        let _ = events.send(NetEvent::Incoming { envelope: env, packed, via_gossip: false }).await;
    }
    Ok(())
}
