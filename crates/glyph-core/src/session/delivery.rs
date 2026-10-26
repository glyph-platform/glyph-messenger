//! Delivery application adapter for the headless session.

use super::*;

pub(super) struct DeliveryContext {
    #[cfg(test)]
    pub(super) cloud_capture: Option<async_channel::Sender<glyph_protocol::ServerEnvelope>>,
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
        let mut sent_keys = Vec::new();
        for (key, packed) in pending {
            if state.delivery.send_direct(peer, packed).await.is_ok() {
                sent_keys.push(key);
            } else {
                break;
            }
        }
        if !sent_keys.is_empty() {
            let _ = state.store.ack_outbox(&sent_keys);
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

pub(super) async fn handle_sync(state: &mut RunState, event: SyncEvent) {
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
            for env in envelopes {
                if env.sender == my_id {
                    continue;
                }
                // Never decode generic payloads from cloud ciphertext. MLS also
                // handles legitimate Welcome/commit messages here.
                if let Err(err) =
                    ingest_mls(state, env.sender, env.chat_id, env.ciphertext, Vec::new()).await
                {
                    warn!(%err, "rejected cloud MLS envelope");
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
            if let Some(peer) = chat.peer
                && let Err(err) = state.delivery.send_direct(peer, packed.clone()).await
            {
                if !is_ephemeral_call_signal {
                    state.store.enqueue_outbox(&packed, peer)?;
                }
                return Err(err.into());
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
            tx.send(env.clone()).await.unwrap();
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
