//! Messaging application adapter for the headless session.

use super::*;

pub(super) struct MessagingContext {
    pub(super) mls: MlsEngine,
    pub(super) key_packages: HashMap<EndpointId, Vec<Vec<u8>>>,
    pub(super) active_chat: Option<ChatId>,
}

pub(super) async fn start_direct_chat(state: &mut RunState, peer: EndpointId) -> Result<ChatId> {
    let direct_id = ChatId::direct(state.identity.signer.endpoint_id(), peer);
    if state.store.get_chat(direct_id)?.is_none() {
        let name = state
            .store
            .get_contact(peer)?
            .map(|c| c.display_name)
            .unwrap_or_else(|| peer.fmt_short());
        let chat = ChatRecord::direct(state.identity.signer.endpoint_id(), peer, name);
        state.store.upsert_chat(&chat)?;
    }
    Ok(direct_id)
}

pub(super) async fn start_secret_chat(state: &mut RunState, peer: EndpointId) -> Result<ChatId> {
    let secret_id = ChatId::secret(state.identity.signer.endpoint_id(), peer);
    if state.store.get_chat(secret_id)?.is_none() {
        let name = state
            .store
            .get_contact(peer)?
            .map(|c| c.display_name)
            .unwrap_or_else(|| peer.fmt_short());
        let title = name;
        let chat = ChatRecord::secret(state.identity.signer.endpoint_id(), peer, title);
        state.store.upsert_chat(&chat)?;
    }
    if !state.messaging.mls.has_group(secret_id) {
        let _ = maybe_bootstrap_dm_mls(state, peer).await;
    }
    Ok(secret_id)
}

pub(super) async fn send_text(state: &mut RunState, chat_id: ChatId, body: String) -> Result<()> {
    let chat =
        state.store.get_chat(chat_id)?.ok_or_else(|| CoreError::Other("unknown chat".into()))?;
    let message_id = glyph_protocol::MessageId::new();
    let payload = Payload::Chat {
        chat_id,
        message_id,
        body: body.clone(),
        reply_to: None,
        attachments: vec![],
    };
    let (env, _) = state.identity.signer.sign_envelope(payload)?;
    let msg = MessageRecord {
        id: message_id,
        chat_id,
        sender: state.identity.signer.endpoint_id(),
        body,
        timestamp_ms: env.timestamp_ms,
        status: MessageStatus::Pending,
        outgoing: true,
        attachments: vec![],
    };
    state.store.insert_message(&msg)?;
    let sent_via_cloud = match seal_and_send(state, &chat, env.payload.clone()).await {
        Ok(cloud) => cloud,
        Err(err) => {
            warn!(%err, "send_text seal_and_send failed");
            let _ = state.store.set_message_status(chat_id, msg.id, MessageStatus::Failed);
            let _ =
                state.app_tx.send(AppEvent::MessageDeliveryFailed { chat_id, message_id }).await;
            return Err(err);
        }
    };
    let _ = state.store.set_message_status(chat_id, msg.id, MessageStatus::Sent);
    if !sent_via_cloud {
        spawn_delivery_timeout(state.store.clone(), state.app_tx.clone(), chat_id, msg.id);
    }
    Ok(())
}

pub(super) async fn retry_message(
    state: &mut RunState,
    chat_id: ChatId,
    message_id: MessageId,
) -> Result<()> {
    let chat =
        state.store.get_chat(chat_id)?.ok_or_else(|| CoreError::Other("unknown chat".into()))?;
    let msg = state
        .store
        .get_message(chat_id, message_id)?
        .ok_or_else(|| CoreError::Other("unknown message".into()))?;

    let _ = state.store.set_message_status(chat_id, message_id, MessageStatus::Pending);
    emit_messages(state, chat_id).await;

    let payload = Payload::Chat {
        chat_id,
        message_id,
        body: msg.body.clone(),
        reply_to: None,
        attachments: msg.attachments.clone(),
    };
    let (env, _) = state.identity.signer.sign_envelope(payload)?;
    let sent_via_cloud = match seal_and_send(state, &chat, env.payload).await {
        Ok(cloud) => cloud,
        Err(err) => {
            let _ = state.store.set_message_status(chat_id, message_id, MessageStatus::Failed);
            let _ =
                state.app_tx.send(AppEvent::MessageDeliveryFailed { chat_id, message_id }).await;
            return Err(err);
        }
    };
    let _ = state.store.set_message_status(chat_id, message_id, MessageStatus::Sent);
    if !sent_via_cloud {
        spawn_delivery_timeout(state.store.clone(), state.app_tx.clone(), chat_id, message_id);
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn handle_incoming_chat(
    state: &mut RunState,
    sender: EndpointId,
    chat_id: ChatId,
    message_id: MessageId,
    body: String,
    attachments: Vec<Attachment>,
    timestamp_ms: u64,
    via_gossip: bool,
    cloud_seq: Option<u64>,
) -> Result<()> {
    let me = state.identity.signer.endpoint_id();
    if state.store.was_message_deleted_with_chat(message_id)?
        || (chat_id != ChatId::direct(me, sender)
            && chat_id != ChatId::secret(me, sender)
            && state.store.is_deleted_chat(chat_id)?)
    {
        if let Some(seq) = cloud_seq {
            state.store.advance_sync_cursor(chat_id, seq)?;
        }
        return Ok(());
    }
    if let Some(existing) = state.store.find_message(message_id)? {
        if existing.chat_id != chat_id
            || existing.sender != sender
            || existing.body != body
            || existing.attachments != attachments
            || existing.outgoing
        {
            return Err(CoreError::Other("conflicting message identity".into()));
        }
        // A prior attempt may have committed the message but failed while
        // sending its receipt. A duplicate is safe to ignore as content, but
        // it must still be allowed to retry the durable-delivery receipt.
        if !existing.outgoing {
            if let Some(seq_id) = cloud_seq {
                state.store.advance_sync_cursor_with_message(chat_id, seq_id, Some(message_id))?;
            }
            send_delivery_receipts(state, chat_id, message_id).await?;
        }
        return Ok(());
    }
    let msg = MessageRecord {
        id: message_id,
        chat_id,
        sender,
        body,
        timestamp_ms,
        status: MessageStatus::Delivered,
        outgoing: false,
        attachments: attachments.clone(),
    };
    ensure_incoming_chat(state, sender, chat_id, via_gossip)?;
    if let Some(seq_id) = cloud_seq {
        if !state.store.insert_cloud_message(&msg, seq_id)? {
            send_delivery_receipts(state, chat_id, message_id).await?;
            return Ok(());
        }
    } else {
        state.store.insert_message(&msg)?;
    }
    for att in &attachments {
        fetch_media(state, att.blob_hash, sender, Some(&att.name), Some(&att.mime)).await;
    }
    let _ = state.app_tx.send(AppEvent::IncomingMessage { chat_id, message: msg }).await;
    emit_chats(state).await;

    send_delivery_receipts(state, chat_id, message_id).await?;
    Ok(())
}

pub(super) async fn send_delivery_receipts(
    state: &mut RunState,
    chat_id: ChatId,
    message_id: MessageId,
) -> Result<()> {
    if let Some(chat) = state.store.get_chat(chat_id)? {
        seal_and_send(state, &chat, Payload::Receipt { message_id, kind: ReceiptKind::Delivered })
            .await?;

        if state.messaging.active_chat == Some(chat_id) {
            let _ = seal_and_send(
                state,
                &chat,
                Payload::Receipt { message_id, kind: ReceiptKind::Read },
            )
            .await;
        }
    }
    Ok(())
}

pub(super) async fn handle_receipt_or_ack(
    state: &RunState,
    sender: EndpointId,
    message_id: MessageId,
    kind: ReceiptKind,
) -> Result<()> {
    let Some(msg) = state.store.find_message(message_id)? else {
        return Ok(());
    };
    let Some(chat) = state.store.get_chat(msg.chat_id)? else {
        return Ok(());
    };
    if !msg.outgoing
        || !(chat.peer == Some(sender)
            || (chat.kind == ChatKind::Group && chat.members.contains(&sender)))
    {
        return Err(CoreError::Other("receipt sender does not own delivery".into()));
    }
    state.store.commit_receipt_from(message_id, kind, Some(sender))?;
    emit_messages(state, msg.chat_id).await;
    Ok(())
}

#[cfg(test)]
pub(super) async fn process_receipt(
    store: &Store,
    app_tx: &async_channel::Sender<AppEvent>,
    message_id: MessageId,
    kind: ReceiptKind,
) -> Result<()> {
    store.commit_receipt(message_id, kind)?;
    if let Some(msg) = store.find_message(message_id)? {
        if let Ok(messages) = store.messages(msg.chat_id, 500) {
            let _ = app_tx.send(AppEvent::Messages { chat_id: msg.chat_id, messages }).await;
        }
    }
    Ok(())
}

pub(super) async fn send_read_receipts_for_chat(state: &mut RunState, chat_id: ChatId) {
    if let Ok(Some(chat)) = state.store.get_chat(chat_id)
        && let Ok(msgs) = state.store.messages(chat_id, 200)
    {
        for m in msgs {
            if !m.outgoing {
                let _ = seal_and_send(
                    state,
                    &chat,
                    Payload::Receipt { message_id: m.id, kind: ReceiptKind::Read },
                )
                .await;
            }
        }
    }
}

pub(super) fn ensure_incoming_chat(
    state: &RunState,
    sender: EndpointId,
    chat_id: ChatId,
    via_gossip: bool,
) -> Result<()> {
    if state.store.get_chat(chat_id)?.is_some() {
        return Ok(());
    }
    if via_gossip {
        let chat = ChatRecord::group(
            chat_id,
            "group".into(),
            vec![state.identity.signer.endpoint_id(), sender],
        );
        state.store.upsert_chat(&chat)?;
    } else {
        let name = state
            .store
            .get_contact(sender)
            .ok()
            .flatten()
            .map(|c| c.display_name)
            .unwrap_or_else(|| sender.fmt_short());
        let is_secret = chat_id == ChatId::secret(state.identity.signer.endpoint_id(), sender);
        let chat = if is_secret {
            ChatRecord::secret(state.identity.signer.endpoint_id(), sender, name)
        } else {
            ChatRecord::direct(state.identity.signer.endpoint_id(), sender, name)
        };
        state.store.upsert_chat(&chat)?;
    }
    Ok(())
}

#[allow(dead_code)]
pub(super) fn find_chat_for_message(
    state: &RunState,
    id: glyph_protocol::MessageId,
) -> Option<ChatId> {
    state.store.find_message(id).ok().flatten().map(|m| m.chat_id)
}

pub(super) async fn seal_and_send(
    state: &mut RunState,
    chat: &ChatRecord,
    payload: Payload,
) -> Result<bool> {
    if chat.chat_type.is_cloud() && state.delivery.sync_client.server_endpoint_id().is_none() {
        return Err(CoreError::ServerUnavailable);
    }
    if !state.messaging.mls.has_group(chat.id)
        && let Some(peer) = chat.peer
    {
        let _ = maybe_bootstrap_dm_mls(state, peer).await;
    }
    let delivery_message_id = match &payload {
        Payload::Chat { message_id, .. } => Some(*message_id),
        _ => None,
    };
    if chat.chat_type.is_cloud() || delivery_message_id.is_some() {
        if !state.messaging.mls.has_group(chat.id) {
            return Err(CoreError::MlsNotReady(chat.id));
        }
        let inner = glyph_protocol::encode_payload(&payload)?;
        let pending = state.messaging.mls.prepare_send(
            chat.id,
            &inner,
            chat.chat_type.is_cloud(),
            delivery_message_id,
        )?;
        dispatch_pending_send(state, pending).await?;
        return Ok(chat.chat_type.is_cloud());
    }
    let to_send = if state.messaging.mls.has_group(chat.id) {
        let inner = glyph_protocol::encode_payload(&payload)?;
        let wire = state.messaging.mls.encrypt(chat.id, &inner)?;
        Payload::Mls { chat_id: chat.id, wire, ratchet_tree: Vec::new() }
    } else {
        if matches!(payload, Payload::Chat { .. }) || chat.kind == ChatKind::Group {
            return Err(CoreError::MlsNotReady(chat.id));
        }
        payload
    };
    send_payload_correlated(state, chat, to_send, delivery_message_id).await?;
    Ok(false)
}

pub(super) async fn send_key_package(state: &mut RunState, peer: EndpointId) -> Result<()> {
    let package = state.messaging.mls.key_package()?;
    let (_, packed) = state.identity.signer.sign_envelope(Payload::MlsKeyPackage { package })?;
    state.delivery.send_direct(peer, packed).await?;
    Ok(())
}

pub(super) async fn send_initial_key_packages(
    state: &mut RunState,
    peer: EndpointId,
) -> Result<()> {
    for _ in 0..3 {
        let _ = send_key_package(state, peer).await;
    }
    Ok(())
}

pub(super) async fn maybe_bootstrap_dm_mls(state: &mut RunState, peer: EndpointId) -> Result<()> {
    let me = state.identity.signer.endpoint_id();
    let direct_id = ChatId::direct(me, peer);
    let secret_id = ChatId::secret(me, peer);

    for (chat_id, is_secret) in [(secret_id, true), (direct_id, false)] {
        if state.store.get_chat(chat_id)?.is_none() {
            continue;
        }
        if state.messaging.mls.has_group(chat_id) {
            continue;
        }
        if !is_secret && me.0 >= peer.0 {
            continue;
        }
        let kp = match state.messaging.key_packages.get_mut(&peer) {
            Some(list) if !list.is_empty() => list.remove(0),
            _ => {
                // Request fresh key package from peer
                if let Ok((_, packed)) = state.identity.signer.sign_envelope(Payload::KeyQuery(
                    glyph_protocol::KeyPackageQuery { endpoint_id: peer },
                )) {
                    let _ = state.delivery.send_direct(peer, packed).await;
                }
                break;
            }
        };
        if state.messaging.mls.create_group(chat_id).is_ok()
            && let Ok(added) = state.messaging.mls.add_member(chat_id, &kp)
        {
            let chat = state.store.get_chat(chat_id)?.unwrap_or_else(|| {
                if is_secret {
                    ChatRecord::secret(me, peer, peer.fmt_short())
                } else {
                    ChatRecord::direct(me, peer, peer.fmt_short())
                }
            });
            let _ = send_payload(
                state,
                &chat,
                Payload::Mls { chat_id, wire: added.welcome, ratchet_tree: added.ratchet_tree },
            )
            .await;
        }
    }
    Ok(())
}

pub(super) async fn add_pending_group_members(
    state: &mut RunState,
    peer: EndpointId,
) -> Result<()> {
    let kp = match state.messaging.key_packages.get_mut(&peer) {
        Some(list) if !list.is_empty() => list.remove(0),
        _ => return Ok(()),
    };
    let chats = state.store.chats().unwrap_or_default();
    let mut used = false;
    for chat in chats {
        if chat.kind != ChatKind::Group || !chat.members.contains(&peer) {
            continue;
        }
        if !state.messaging.mls.has_group(chat.id) {
            continue;
        }
        if let Ok(added) = state.messaging.mls.add_member(chat.id, &kp) {
            let _ = send_payload(
                state,
                &chat,
                Payload::Mls { chat_id: chat.id, wire: added.commit, ratchet_tree: Vec::new() },
            )
            .await;
            let (_, packed) = state.identity.signer.sign_envelope(Payload::Mls {
                chat_id: chat.id,
                wire: added.welcome,
                ratchet_tree: added.ratchet_tree,
            })?;
            let _ = state.delivery.send_direct(peer, packed).await;
            used = true;
            break;
        }
    }
    if !used {
        state.messaging.key_packages.entry(peer).or_default().push(kp);
    }
    Ok(())
}

pub(super) async fn ingest_mls(
    state: &mut RunState,
    sender: EndpointId,
    chat_id: ChatId,
    wire: Vec<u8>,
    ratchet_tree: Vec<u8>,
    cloud_seq: Option<u64>,
) -> Result<()> {
    let direct_key =
        cloud_seq.is_none().then(|| MlsEngine::direct_delivery_key(chat_id, sender, &wire));
    let plaintext =
        state.messaging.mls.receive_durable(chat_id, sender, &wire, &ratchet_tree, cloud_seq)?;
    if let Some(key) = &direct_key {
        if state.messaging.mls.direct_is_applied(key)? {
            if let MlsPlaintext::Application { bytes, .. } = plaintext {
                if let Payload::Chat { message_id, .. } = glyph_protocol::decode_payload(&bytes)? {
                    if let Some(message) = state.store.get_message(chat_id, message_id)? {
                        if !message.outgoing {
                            send_delivery_receipts(state, chat_id, message_id).await?;
                        }
                    }
                }
            }
            return Ok(());
        }
    }
    apply_mls_plaintext(state, sender, chat_id, cloud_seq, plaintext).await?;
    if let Some(key) = direct_key {
        state.messaging.mls.mark_direct_applied(&key)?;
    } else if let Some(seq) = cloud_seq {
        state.messaging.mls.clear_applied(chat_id, seq)?;
    }
    Ok(())
}
pub(super) async fn apply_mls_plaintext(
    state: &mut RunState,
    sender: EndpointId,
    chat_id: ChatId,
    cloud_seq: Option<u64>,
    plaintext: glyph_crypto::MlsPlaintext,
) -> Result<()> {
    match plaintext {
        MlsPlaintext::Application { sender: authenticated_sender, bytes } => {
            if authenticated_sender != sender {
                return Err(CoreError::Other("MLS author does not match envelope sender".into()));
            }
            let inner = glyph_protocol::decode_payload(&bytes)?;
            match inner {
                Payload::Chat { message_id, body, attachments, .. } => {
                    handle_incoming_chat(
                        state,
                        sender,
                        chat_id,
                        message_id,
                        body,
                        attachments,
                        unix_now_ms(),
                        false,
                        cloud_seq,
                    )
                    .await?;
                }
                Payload::Receipt { message_id, kind } => {
                    handle_receipt_or_ack(state, sender, message_id, kind).await?;
                }
                Payload::Ack { message_id } => {
                    handle_receipt_or_ack(state, sender, message_id, ReceiptKind::Delivered)
                        .await?;
                }
                Payload::CallInvite { call_id, chat_id, media } => {
                    receive_call_invite(state, sender, call_id, chat_id, media).await;
                }
                Payload::CallAccept { call_id } => {
                    receive_call_accept(state, sender, call_id).await;
                }
                Payload::CallReject { call_id, reason } => {
                    receive_call_reject(state, sender, call_id, reason).await;
                }
                Payload::CallHangup { call_id } => {
                    receive_call_hangup(state, sender, call_id).await;
                }
                Payload::CallMediaSync(sync) => {
                    receive_call_media_sync(state, sender, sync).await;
                }
                Payload::SharedMediaInvite { session_id, playlist, playlist_index, .. } => {
                    receive_shared_media_invite(
                        state,
                        sender,
                        session_id,
                        chat_id,
                        playlist,
                        playlist_index,
                    )
                    .await;
                }
                Payload::SharedMediaInviteResponse { session_id, accepted } => {
                    receive_shared_media_invite_response(state, sender, session_id, accepted).await;
                }
                Payload::SharedMediaEnd { session_id } => {
                    receive_shared_media_end(state, sender, session_id).await;
                }
                _ => {}
            }
        }
        MlsPlaintext::Welcome if state.store.is_deleted_chat(chat_id)? => {}
        MlsPlaintext::Welcome => {
            let group = chat_id != ChatId::direct(state.identity.signer.endpoint_id(), sender)
                && chat_id != ChatId::secret(state.identity.signer.endpoint_id(), sender);
            ensure_incoming_chat(state, sender, chat_id, group)?;
            if group {
                let _ = state.delivery.node.join_group(chat_id, vec![sender]).await;
            }
            emit_chats(state).await;
            let _ = send_key_package(state, sender).await;
        }
        MlsPlaintext::Handshake => {}
    }
    if let Some(seq_id) = cloud_seq {
        state.store.advance_sync_cursor(chat_id, seq_id)?;
    }
    Ok(())
}

pub(super) async fn recover_mls_journal(state: &mut RunState) -> Result<()> {
    for pending in state.messaging.mls.pending_applied()? {
        if let Some(key) = pending.direct_key {
            apply_mls_plaintext(state, pending.sender, pending.chat_id, None, pending.plaintext)
                .await?;
            state.messaging.mls.mark_direct_applied(&key)?;
            continue;
        }
        let cursor = state.store.get_sync_cursor(pending.chat_id)?;
        if pending.seq_id <= cursor {
            if let Some(message_id) =
                state.store.cloud_message_for_sequence(pending.chat_id, pending.seq_id)?
            {
                send_delivery_receipts(state, pending.chat_id, message_id).await?;
            }
            state.messaging.mls.clear_applied(pending.chat_id, pending.seq_id)?;
            continue;
        }
        if pending.seq_id != cursor.saturating_add(1) {
            // Keep the journal intact. A lower sequence is still outstanding.
            continue;
        }
        let sender = pending.sender;
        apply_mls_plaintext(
            state,
            sender,
            pending.chat_id,
            Some(pending.seq_id),
            pending.plaintext,
        )
        .await?;
        state.messaging.mls.clear_applied(pending.chat_id, pending.seq_id)?;
    }
    Ok(())
}

pub(super) async fn create_group(
    state: &mut RunState,
    title: String,
    members: Vec<EndpointId>,
) -> Result<ChatId> {
    let chat_id = ChatId::random();
    let mut all = vec![state.identity.signer.endpoint_id()];
    all.extend(members.iter().copied());
    let chat = ChatRecord::group(chat_id, title, all);
    state.store.upsert_chat(&chat)?;
    state.messaging.mls.create_group(chat_id)?;
    state.delivery.node.join_group(chat_id, Vec::new()).await?;
    invite_to_group(state, chat_id, members).await?;
    Ok(chat_id)
}

pub(super) async fn invite_to_group(
    state: &mut RunState,
    chat_id: ChatId,
    members: Vec<EndpointId>,
) -> Result<()> {
    let mut chat =
        state.store.get_chat(chat_id)?.ok_or_else(|| CoreError::Other("unknown chat".into()))?;
    if !state.messaging.mls.has_group(chat_id) {
        state.messaging.mls.create_group(chat_id)?;
    }
    for peer in members {
        if !chat.members.contains(&peer) {
            chat.members.push(peer);
        }
        let (_, packed) = state.identity.signer.sign_envelope(Payload::Invite {
            chat_id,
            title: chat.title.clone(),
            bootstrap: chat.members.clone(),
        })?;
        if let Err(_err) = state.delivery.send_direct(peer, packed.clone()).await {
            let _ = state.store.enqueue_outbox(&packed, peer);
        }
        let kp = match state.messaging.key_packages.get_mut(&peer) {
            Some(list) if !list.is_empty() => Some(list.remove(0)),
            _ => None,
        };
        if let Some(kp) = kp {
            match state.messaging.mls.add_member(chat_id, &kp) {
                Ok(added) => {
                    let _ = send_payload(
                        state,
                        &chat,
                        Payload::Mls { chat_id, wire: added.commit, ratchet_tree: Vec::new() },
                    )
                    .await;
                    let (_, packed) = state.identity.signer.sign_envelope(Payload::Mls {
                        chat_id,
                        wire: added.welcome,
                        ratchet_tree: added.ratchet_tree,
                    })?;
                    if let Err(_err) = state.delivery.send_direct(peer, packed.clone()).await {
                        let _ = state.store.enqueue_outbox(&packed, peer);
                    }
                }
                Err(err) => warn!(%err, "mls add member"),
            }
        }
    }
    state.store.upsert_chat(&chat)?;
    if let Ok((_, packed)) = state.identity.signer.sign_envelope(Payload::Invite {
        chat_id,
        title: chat.title.clone(),
        bootstrap: chat.members.clone(),
    }) {
        let _ = state.delivery.broadcast(chat_id, packed).await;
    }
    Ok(())
}
