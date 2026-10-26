use anyhow::Result;
use glyph_crypto::{Identity, IdentityExt, ReplayFilter, verify_envelope_with_replay};
use glyph_protocol::{
    BlobResponse, EndpointId, KeyPackageResponse, PROTOCOL_VERSION, Payload, ServerEnvelope,
    ServerEnvelopeAck,
};
use iroh::endpoint::{Connection, RecvStream, SendStream};
use iroh::protocol::{AcceptError, ProtocolHandler};
use iroh_blobs::store::fs::FsStore;
use std::sync::Arc;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::sync::broadcast;
use tracing::{debug, info, warn};

use crate::db::ServerDb;

pub const MAX_FRAME: usize = iroh_p2p_core::DEFAULT_MAX_FRAME_SIZE;

pub async fn write_frame<W: AsyncWrite + Unpin>(writer: &mut W, bytes: &[u8]) -> Result<()> {
    iroh_p2p_core::framing::write_frame(writer, bytes).await.map_err(Into::into)
}

pub async fn read_frame<R: AsyncRead + Unpin>(reader: &mut R) -> Result<Vec<u8>> {
    iroh_p2p_core::framing::read_frame(reader, MAX_FRAME).await.map_err(Into::into)
}

#[derive(Clone)]
pub struct ServerProtocol {
    identity: Identity,
    db: ServerDb,
    replay_filter: Arc<ReplayFilter>,
    envelope_tx: broadcast::Sender<ServerEnvelope>,
    blobs: Option<FsStore>,
}

impl std::fmt::Debug for ServerProtocol {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ServerProtocol").finish_non_exhaustive()
    }
}

impl ServerProtocol {
    pub fn new(identity: Identity, db: ServerDb, blobs: Option<FsStore>) -> Self {
        let (envelope_tx, _) = broadcast::channel(1024);
        Self { identity, db, replay_filter: Arc::new(ReplayFilter::default()), envelope_tx, blobs }
    }

    pub async fn handle_stream(
        &self,
        mut send: SendStream,
        mut recv: RecvStream,
        remote_ep: EndpointId,
    ) -> Result<()> {
        let mut first = true;
        loop {
            let frame = match read_frame(&mut recv).await {
                Ok(f) => f,
                Err(_) => break,
            };

            let env = match verify_envelope_with_replay(&frame, &self.replay_filter) {
                Ok(env) => env,
                Err(err) => {
                    warn!(%remote_ep, %err, "dropping invalid or replayed envelope");
                    continue;
                }
            };

            // Handshake stream acts as the long-lived push subscription stream
            if first
                && matches!(env.payload, Payload::Handshake { .. })
                && let Payload::Handshake { display_name, protocol_version, .. } = env.payload
            {
                info!(%remote_ep, %display_name, %protocol_version, "device registered via handshake; entering live push subscription");
                if let Err(err) = self.db.register_device(env.sender).await {
                    warn!(%remote_ep, %err, "failed to register device");
                    return Err(err);
                }
                let ack = Payload::HandshakeAck {
                    display_name: "Glyph Server".to_string(),
                    protocol_version: PROTOCOL_VERSION,
                    accepted: true,
                };
                let (_, ack_bytes) = self.identity.sign_envelope(ack)?;
                write_frame(&mut send, &ack_bytes).await?;

                // Multi-producer writer queue for this stream
                let (tx, mut rx) = tokio::sync::mpsc::channel::<Vec<u8>>(128);
                let mut writer_send = send;
                let writer_task = tokio::spawn(async move {
                    while let Some(bytes) = rx.recv().await {
                        if write_frame(&mut writer_send, &bytes).await.is_err() {
                            break;
                        }
                    }
                });

                // Forward real-time pushed envelopes to this subscriber
                let mut push_sub = self.envelope_tx.subscribe();
                let push_identity = self.identity.clone();
                let subscriber_ep = env.sender;
                let push_tx = tx.clone();
                let push_task = tokio::spawn(async move {
                    loop {
                        match push_sub.recv().await {
                            Ok(saved) => {
                                if saved.sender == subscriber_ep {
                                    continue;
                                }
                                if let Ok((_, bytes)) =
                                    push_identity.sign_envelope(Payload::ServerEnvelope(saved))
                                    && push_tx.send(bytes).await.is_err()
                                {
                                    break;
                                }
                            }
                            Err(broadcast::error::RecvError::Lagged(missed)) => {
                                warn!(
                                    subscriber = %subscriber_ep,
                                    missed,
                                    "push subscriber lagged behind, continuing to receive newer envelopes"
                                );
                            }
                            Err(broadcast::error::RecvError::Closed) => {
                                break;
                            }
                        }
                    }
                });

                // Keep recv open to receive keepalives / pings and detect disconnection
                while let Ok(frame) = read_frame(&mut recv).await {
                    if let Ok(env) = verify_envelope_with_replay(&frame, &self.replay_filter)
                        && let Payload::Ping { seq } = env.payload
                        && let Ok((_, bytes)) = self.identity.sign_envelope(Payload::Pong { seq })
                    {
                        let _ = tx.send(bytes).await;
                    }
                }

                push_task.abort();
                writer_task.abort();
                debug!(%remote_ep, "push subscription stream closed");
                return Ok(());
            }
            first = false;

            let response_payload = match env.payload {
                Payload::Ping { seq } => Some(Payload::Pong { seq }),
                Payload::KeyUpload(upload) => match self.db.upload_key_packages(&upload).await {
                    Ok(()) => Some(Payload::Pong { seq: 0 }),
                    Err(err) => {
                        warn!(%remote_ep, %err, "failed to save key packages");
                        None
                    }
                },
                Payload::KeyQuery(query) => {
                    match self.db.fetch_key_package(query.endpoint_id).await {
                        Ok(pkg) => Some(Payload::KeyResponse(KeyPackageResponse {
                            endpoint_id: query.endpoint_id,
                            key_package: pkg,
                        })),
                        Err(err) => {
                            warn!(%remote_ep, %err, "failed to fetch key package");
                            None
                        }
                    }
                }
                Payload::ServerEnvelope(mut incoming) => {
                    incoming.sender = env.sender;
                    match self.db.save_envelope(incoming).await {
                        Ok(saved) => {
                            let _ = self.envelope_tx.send(saved.clone());
                            Some(Payload::ServerEnvelopeAck(ServerEnvelopeAck {
                                chat_id: saved.chat_id,
                                seq_id: saved.seq_id,
                            }))
                        }
                        Err(e) => {
                            warn!(%remote_ep, %e, "failed to save envelope");
                            None
                        }
                    }
                }
                Payload::SyncRequest(req) => match self.db.sync_envelopes(&req).await {
                    Ok(resp) => Some(Payload::SyncResponse(resp)),
                    Err(e) => {
                        warn!(%remote_ep, %e, "failed to sync envelopes");
                        None
                    }
                },
                Payload::BlobUpload(upload) => {
                    if let Some(ref blobs) = self.blobs {
                        let _ = blobs.add_slice(&upload.data).await;
                    }
                    let _ = self.db.save_blob(&upload.hash, &upload.data);
                    Some(Payload::BlobUploadAck(upload.hash))
                }
                Payload::BlobQuery(query) => {
                    let data = if let Some(ref blobs) = self.blobs {
                        match blobs.get_bytes(iroh_blobs::Hash::from_bytes(query.hash.0)).await {
                            Ok(bytes) => Some(bytes.to_vec()),
                            Err(_) => self.db.read_blob(&query.hash).unwrap_or(None),
                        }
                    } else {
                        self.db.read_blob(&query.hash).unwrap_or(None)
                    };
                    Some(Payload::BlobResponse(BlobResponse { hash: query.hash, data }))
                }
                other => {
                    debug!(%remote_ep, payload = other.kind_name(), "unhandled server payload");
                    None
                }
            };

            if let Some(resp) = response_payload {
                let (_, resp_bytes) = self.identity.sign_envelope(resp)?;
                write_frame(&mut send, &resp_bytes).await?;
            }
        }
        Ok(())
    }
}

impl ProtocolHandler for ServerProtocol {
    async fn accept(&self, connection: Connection) -> std::result::Result<(), AcceptError> {
        let remote_pk = connection.remote_id();
        let remote_ep = EndpointId(*remote_pk.as_bytes());
        debug!(peer = %remote_ep, "accepted sync connection");
        let this = self.clone();
        tokio::spawn(async move {
            while let Ok((send, recv)) = connection.accept_bi().await {
                debug!(peer = %remote_ep, "accepted sync bi-stream");
                let this = this.clone();
                tokio::spawn(async move {
                    if let Err(e) = this.handle_stream(send, recv, remote_ep).await {
                        debug!(peer = %remote_ep, "sync stream ended: {e}");
                    }
                });
            }
        });
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn test_broadcast_lagged_recovers() {
        let (tx, mut rx) = broadcast::channel::<u32>(2);

        // Fill capacity and overflow it
        assert!(tx.send(1).is_ok());
        assert!(tx.send(2).is_ok());
        assert!(tx.send(3).is_ok()); // message 1 is now overwritten

        // First recv will return Lagged(1)
        match rx.recv().await {
            Err(broadcast::error::RecvError::Lagged(missed)) => {
                assert_eq!(missed, 1);
            }
            other => panic!("expected Lagged, got {other:?}"),
        }

        // Subsequent recv should successfully deliver message 2
        assert_eq!(rx.recv().await.unwrap(), 2);
        assert_eq!(rx.recv().await.unwrap(), 3);
    }
}
