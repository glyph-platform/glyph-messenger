//! Delivery application adapter for the headless session.

use super::*;

pub(super) struct DeliveryContext {
    #[cfg(test)]
    pub(super) cloud_capture: Option<async_channel::Sender<glyph_protocol::ServerEnvelope>>,
    #[cfg(test)]
    pub(super) direct_capture: Option<async_channel::Sender<(EndpointId, Vec<u8>)>>,
    pub(super) node: Node,
    pub(super) connected_peers: HashSet<EndpointId>,
    pub(super) sync_client: Arc<SyncClient>,
    pub(super) sync_rx: async_channel::Receiver<SyncEvent>,
}

pub(super) async fn flush_peer_outbox(state: &RunState, peer: EndpointId) {
    if let Ok(pending) = state.store.peek_outbox(peer) {
        if pending.is_empty() {
            return;
        }
        for (_key, packed) in pending {
            if state.delivery.send_direct(peer, packed).await.is_ok() {
                // send_direct only queues bytes on the local transport. Keep
                // the durable outbox entry until an application delivery
                // receipt is available; queue acceptance is not delivery.
            } else {
                break;
            }
        }
    }
}

pub(super) async fn flush_outbox(state: &RunState) {
    if let Ok(peers) = state.store.outbox_peers() {
        for peer in peers {
            flush_peer_outbox(state, peer).await;
        }
    }
}

pub(super) async fn dispatch_pending_send(
    state: &mut RunState,
    pending: glyph_crypto::PendingMlsSend,
) -> Result<()> {
    let id = pending.id;
    if pending.cloud {
        let saved = state.delivery.send_cloud(pending.envelope).await?;
        state.store.set_chat_seq_id(saved.chat_id, saved.seq_id)?;
        // Server acceptance transfers retry responsibility to its durable log.
        // Only a recipient receipt can mark the local message Delivered.
        state.messaging.mls.clear_pending_send(id)?;
    } else {
        let envelope =
            pending.envelope.into_server_envelope(state.identity.signer.endpoint_id(), 0);
        let chat = state
            .store
            .get_chat(envelope.chat_id)?
            .ok_or_else(|| CoreError::Other("missing outbound chat".into()))?;
        let (_, packed) = state.identity.signer.sign_envelope(Payload::Mls {
            chat_id: chat.id,
            wire: envelope.ciphertext,
            ratchet_tree: Vec::new(),
        })?;
        let peers: Vec<_> = match chat.kind {
            ChatKind::Direct => chat.peer.into_iter().collect(),
            ChatKind::Group => chat
                .members
                .iter()
                .copied()
                .filter(|p| *p != state.identity.signer.endpoint_id())
                .collect(),
        };
        for peer in &peers {
            state.store.enqueue_outbox_for_message(&packed, *peer, pending.message_id)?;
        }
        // The retry bytes are now durably owned by glyph.redb. A crash before
        // clearing this journal may copy them again; inbound application is idempotent.
        state.messaging.mls.clear_pending_send(id)?;
        for peer in peers {
            state.delivery.send_direct(peer, packed.clone()).await?;
        }
    }
    Ok(())
}

pub(super) async fn flush_mls_outgoing(state: &mut RunState) -> Result<()> {
    for pending in state.messaging.mls.pending_sends()? {
        dispatch_pending_send(state, pending).await?;
    }
    Ok(())
}

pub(super) async fn handle_sync(state: &mut RunState, event: SyncEvent) {
    if let Err(err) = recover_mls_journal(state).await {
        warn!(%err, "failed to recover applied MLS journal before sync batch");
        return;
    }
    match event {
        SyncEvent::StatusChanged(status) => {
            let _ = state.app_tx.send(AppEvent::SyncStatus(status)).await;
            if status == SyncState::Connected
                && let Ok(pkg) = state.messaging.mls.key_package()
            {
                let _ = state.delivery.sync_client.upload_key_packages(vec![pkg]).await;
            }
        }
        SyncEvent::EnvelopesReceived(envelopes) => {
            let my_id = state.identity.signer.endpoint_id();
            let mut envelopes = envelopes;
            envelopes.sort_by_key(|env| (env.chat_id, env.seq_id));
            for env in envelopes {
                let cursor = match state.store.get_sync_cursor(env.chat_id) {
                    Ok(cursor) => cursor,
                    Err(err) => {
                        warn!(%err, "failed to read applied cloud cursor");
                        break;
                    }
                };
                if env.seq_id <= cursor {
                    if let Ok(Some(message_id)) =
                        state.store.cloud_message_for_sequence(env.chat_id, env.seq_id)
                        && let Ok(Some(message)) = state.store.get_message(env.chat_id, message_id)
                        && !message.outgoing
                    {
                        if let Err(err) =
                            send_delivery_receipts(state, env.chat_id, message_id).await
                        {
                            warn!(%err, "failed to retry cloud delivery receipt");
                        }
                    }
                    continue;
                }
                if env.seq_id != cursor.saturating_add(1) {
                    // Leave the cursor at the gap. A later poll will request
                    // the missing sequence again before this envelope.
                    warn!(chat_id = ?env.chat_id, seq_id = env.seq_id, cursor, "cloud sequence gap");
                    break;
                }
                if env.sender == my_id {
                    let result = (|| -> Result<()> {
                        let bytes = state
                            .messaging
                            .mls
                            .sent_plaintext(env.chat_id, my_id, &env.ciphertext)?
                            .ok_or_else(|| {
                                CoreError::Other(
                                    "own cloud envelope has no durable send record".into(),
                                )
                            })?;
                        let message_id = match glyph_protocol::decode_payload(&bytes)? {
                            Payload::Chat { message_id, .. } => Some(message_id),
                            _ => None,
                        };
                        state.store.advance_sync_cursor_with_message(
                            env.chat_id,
                            env.seq_id,
                            message_id,
                        )?;
                        Ok(())
                    })();
                    if let Err(err) = result {
                        warn!(%err, "failed to persist own cloud sequence");
                        break;
                    }
                    continue;
                }
                // Never decode generic payloads from cloud ciphertext. MLS also
                // handles legitimate Welcome/commit messages here.
                if let Err(err) = ingest_mls(
                    state,
                    env.sender,
                    env.chat_id,
                    env.ciphertext,
                    Vec::new(),
                    Some(env.seq_id),
                )
                .await
                {
                    warn!(%err, "rejected cloud MLS envelope");
                    break;
                }
            }
            emit_chats(state).await;
        }
        SyncEvent::Error(err) => {
            warn!(%err, "Sync error");
        }
    }
}

pub(super) fn spawn_delivery_timeout(
    store: Store,
    app_tx: async_channel::Sender<AppEvent>,
    chat_id: ChatId,
    message_id: MessageId,
) {
    spawn_delivery_timeout_with_duration(
        store,
        app_tx,
        chat_id,
        message_id,
        std::time::Duration::from_secs(10),
    );
}

pub(super) fn spawn_delivery_timeout_with_duration(
    store: Store,
    app_tx: async_channel::Sender<AppEvent>,
    chat_id: ChatId,
    message_id: MessageId,
    duration: std::time::Duration,
) {
    tokio::spawn(async move {
        tokio::time::sleep(duration).await;
        if let Ok(Some(msg)) = store.get_message(chat_id, message_id)
            && msg.status.delivery_timed_out() != msg.status
        {
            let _ = store.set_message_status(chat_id, message_id, MessageStatus::Failed);
            if let Ok(messages) = store.messages(chat_id, 500) {
                let _ = app_tx.send(AppEvent::Messages { chat_id, messages }).await;
            }
            let _ = app_tx.send(AppEvent::MessageDeliveryFailed { chat_id, message_id }).await;
        }
    });
}

pub(super) async fn send_payload(
    state: &mut RunState,
    chat: &ChatRecord,
    payload: Payload,
) -> Result<Vec<u8>> {
    send_payload_correlated(state, chat, payload, None).await
}

pub(super) async fn send_payload_correlated(
    state: &mut RunState,
    chat: &ChatRecord,
    payload: Payload,
    message_id: Option<MessageId>,
) -> Result<Vec<u8>> {
    if matches!(payload, Payload::Chat { .. } | Payload::ServerEnvelope(_)) {
        return Err(CoreError::Other("application messages must use seal_and_send".into()));
    }
    let is_ephemeral_call_signal = matches!(
        payload,
        Payload::CallInvite { .. }
            | Payload::CallAccept { .. }
            | Payload::CallReject { .. }
            | Payload::CallHangup { .. }
            | Payload::CallMediaSync(_)
            | Payload::SharedMediaInvite { .. }
            | Payload::SharedMediaInviteResponse { .. }
            | Payload::SharedMediaEnd { .. }
    );
    let (_, packed) = state.identity.signer.sign_envelope(payload)?;
    match chat.kind {
        ChatKind::Direct => {
            if let Some(peer) = chat.peer {
                if !is_ephemeral_call_signal && message_id.is_some() {
                    state.store.enqueue_outbox_for_message(&packed, peer, message_id)?;
                }
                if let Err(err) = state.delivery.send_direct(peer, packed.clone()).await {
                    if !is_ephemeral_call_signal && message_id.is_none() {
                        state.store.enqueue_outbox_for_message(&packed, peer, None)?;
                    }
                    return Err(err.into());
                }
            }
        }
        ChatKind::Group => {
            state.delivery.broadcast(chat.id, packed.clone()).await?;
        }
    }
    Ok(packed)
}

impl DeliveryContext {
    pub(super) async fn send_cloud(
        &self,
        encrypted: glyph_crypto::EncryptedApplicationEnvelope,
    ) -> Result<glyph_protocol::ServerEnvelope> {
        #[cfg(test)]
        if let Some(tx) = &self.cloud_capture {
            let env = encrypted.into_server_envelope(self.node.endpoint_id, unix_now_ms());
            tx.send(env.clone()).await.map_err(|err| CoreError::Other(err.to_string()))?;
            return Ok(env);
        }
        if self.sync_client.server_endpoint_id().is_none() {
            return Err(CoreError::ServerUnavailable);
        }
        self.sync_client.send_envelope(encrypted).await.map_err(|err| {
            warn!(%err, "failed to send envelope to sync server");
            CoreError::ServerUnavailable
        })
    }
}
