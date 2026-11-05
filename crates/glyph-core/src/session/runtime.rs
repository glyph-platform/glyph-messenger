//! Runtime application adapter for the headless session.

use super::*;

pub(super) struct RunState {
    pub(super) identity: IdentityContext,
    pub(super) messaging: MessagingContext,
    pub(super) delivery: DeliveryContext,
    pub(super) calls: CallsContext,
    pub(super) attachments: AttachmentContext,
    pub(super) store: Store,
    pub(super) app_tx: async_channel::Sender<AppEvent>,
    pub(super) cmd_rx: mpsc::Receiver<AppCommand>,
}

pub(super) async fn run(mut state: RunState) {
    if let Err(err) = recover_mls_journal(&mut state).await {
        warn!(%err, "failed to recover applied MLS journal");
    }
    emit_snapshot(&state).await;
    if let Err(err) = flush_mls_outgoing(&mut state).await {
        warn!(%err, "retry durable MLS sends");
    }
    let mut retry_interval = tokio::time::interval(std::time::Duration::from_secs(10));
    retry_interval.tick().await;

    loop {
        tokio::select! {
            _ = retry_interval.tick() => {
                if let Err(err) = flush_mls_outgoing(&mut state).await { warn!(%err, "retry durable MLS sends"); }
                flush_outbox(&state).await;
                if let Err(err) = recover_mls_journal(&mut state).await {
                    warn!(%err, "failed to retry applied MLS journal");
                }
            }
            event = state.delivery.node.events.recv() => {
                match event {
                    Ok(ev) => handle_net(&mut state, ev).await,
                    Err(_) => break,
                }
            }
            sync_event = state.delivery.sync_rx.recv() => {
                if let Ok(ev) = sync_event { handle_sync(&mut state, ev).await }
            }
            cmd = state.cmd_rx.recv() => {
                match cmd {
                    Some(AppCommand::Shutdown) => {
                        let _ = state.delivery.node.shutdown().await;
                        break;
                    }
                    Some(cmd) => handle_cmd(&mut state, cmd).await,
                    None => break,
                }
            }
        }
    }
}

pub(super) async fn handle_net(state: &mut RunState, event: NetEvent) {
    match event {
        NetEvent::Listening { ticket, endpoint_id, .. } => {
            let _ = state
                .app_tx
                .send(AppEvent::Ready {
                    ticket,
                    profile: state.identity.profile.clone(),
                    endpoint_id,
                    data_dir: state.attachments.data_dir.clone(),
                })
                .await;
            emit_snapshot(state).await;
        }
        NetEvent::Incoming { envelope, packed, via_gossip } => {
            let _ = packed;
            match envelope.payload {
                Payload::Chat { chat_id, message_id, body, attachments, .. } => {
                    handle_incoming_chat(
                        state,
                        envelope.sender,
                        chat_id,
                        message_id,
                        body,
                        attachments,
                        envelope.timestamp_ms,
                        via_gossip,
                        None,
                    )
                    .await
                    .unwrap_or_else(|err| warn!(%err, "store incoming message"));
                }
                Payload::Receipt { message_id, kind } => {
                    if let Err(err) =
                        handle_receipt_or_ack(state, envelope.sender, message_id, kind).await
                    {
                        warn!(%err, "persist delivery receipt");
                    }
                }
                Payload::Ack { message_id } => {
                    if let Err(err) = handle_receipt_or_ack(
                        state,
                        envelope.sender,
                        message_id,
                        ReceiptKind::Delivered,
                    )
                    .await
                    {
                        warn!(%err, "persist delivery ACK");
                    }
                }
                Payload::Handshake { display_name, avatar_hash, .. } => {
                    upsert_online(state, envelope.sender, display_name.clone());
                    if let Ok(Some(mut c)) = state.store.get_contact(envelope.sender) {
                        c.avatar_hash = avatar_hash;
                        let _ = state.store.upsert_contact(&c);
                    }
                    let _ = state
                        .app_tx
                        .send(AppEvent::PeerOnline { endpoint_id: envelope.sender, display_name })
                        .await;
                    emit_contacts(state).await;
                    let _ = send_own_profile(state, Some(envelope.sender)).await;
                    let _ = send_initial_key_packages(state, envelope.sender).await;
                    let _ = maybe_bootstrap_dm_mls(state, envelope.sender).await;
                }
                Payload::HandshakeAck { display_name, .. } => {
                    upsert_online(state, envelope.sender, display_name.clone());
                    let _ = state
                        .app_tx
                        .send(AppEvent::PeerOnline { endpoint_id: envelope.sender, display_name })
                        .await;
                    emit_contacts(state).await;
                    let _ = send_own_profile(state, Some(envelope.sender)).await;
                    let _ = send_initial_key_packages(state, envelope.sender).await;
                    let _ = maybe_bootstrap_dm_mls(state, envelope.sender).await;
                }
                Payload::Presence { status, .. } => {
                    if let Ok(Some(mut c)) = state.store.get_contact(envelope.sender) {
                        c.presence = status;
                        c.last_seen_ms = unix_now_ms();
                        let _ = state.store.upsert_contact(&c);
                        emit_contacts(state).await;
                    }
                }
                Payload::Typing { chat_id, is_typing } => {
                    let _ = state
                        .app_tx
                        .send(AppEvent::Typing { chat_id, endpoint_id: envelope.sender, is_typing })
                        .await;
                }
                Payload::Invite { chat_id, title, bootstrap } => {
                    let me = state.identity.signer.endpoint_id();
                    if !matches!(state.store.is_deleted_chat(chat_id), Ok(false)) {
                        return;
                    }
                    let mut members = bootstrap.clone();
                    if !members.contains(&me) {
                        members.push(me);
                    }
                    let chat = ChatRecord::group(chat_id, title, members);
                    let _ = state.store.upsert_chat(&chat);
                    let peers = bootstrap.into_iter().filter(|peer| *peer != me).collect();
                    let _ = state.delivery.node.join_group(chat_id, peers).await;
                    emit_chats(state).await;
                }
                Payload::Profile { display_name, avatar_hash, bio, status } => {
                    upsert_online(state, envelope.sender, display_name.clone());
                    if let Ok(Some(mut c)) = state.store.get_contact(envelope.sender) {
                        c.display_name = display_name.clone();
                        c.bio = bio;
                        c.status = status;
                        c.avatar_hash = avatar_hash;
                        let _ = state.store.upsert_contact(&c);
                    }
                    if let Ok(chats) = state.store.chats() {
                        for mut chat in chats {
                            if chat.kind == ChatKind::Direct && chat.peer == Some(envelope.sender) {
                                chat.title = display_name.clone();
                                let _ = state.store.upsert_chat(&chat);
                            }
                        }
                    }
                    if let Some(hash) = avatar_hash {
                        fetch_media_to(
                            state,
                            hash,
                            envelope.sender,
                            media_path(&state.attachments.data_dir, hash.0),
                        )
                        .await;
                    }
                    emit_snapshot(state).await;
                }
                Payload::FileOffer { chat_id, attachment } => {
                    fetch_media(
                        state,
                        attachment.blob_hash,
                        envelope.sender,
                        Some(&attachment.name),
                        Some(&attachment.mime),
                    )
                    .await;
                    let msg = MessageRecord {
                        id: glyph_protocol::MessageId::new(),
                        chat_id,
                        sender: envelope.sender,
                        body: String::new(),
                        timestamp_ms: envelope.timestamp_ms,
                        status: MessageStatus::Delivered,
                        outgoing: false,
                        attachments: vec![attachment],
                    };
                    let _ = state.store.insert_message(&msg);
                    let _ = state
                        .app_tx
                        .send(AppEvent::IncomingMessage { chat_id, message: msg })
                        .await;
                    emit_chats(state).await;
                }
                Payload::CallInvite { call_id, chat_id, media } => {
                    receive_call_invite(state, envelope.sender, call_id, chat_id, media).await;
                }
                Payload::CallAccept { call_id } => {
                    receive_call_accept(state, envelope.sender, call_id).await;
                }
                Payload::CallReject { call_id, reason } => {
                    receive_call_reject(state, envelope.sender, call_id, reason).await;
                }
                Payload::CallHangup { call_id } => {
                    receive_call_hangup(state, envelope.sender, call_id).await;
                }
                Payload::CallMediaSync(sync) => {
                    receive_call_media_sync(state, envelope.sender, sync).await;
                }
                Payload::SharedMediaInvite { session_id, chat_id, playlist, playlist_index } => {
                    receive_shared_media_invite(
                        state,
                        envelope.sender,
                        session_id,
                        chat_id,
                        playlist,
                        playlist_index,
                    )
                    .await;
                }
                Payload::SharedMediaInviteResponse { session_id, accepted } => {
                    receive_shared_media_invite_response(
                        state,
                        envelope.sender,
                        session_id,
                        accepted,
                    )
                    .await;
                }
                Payload::SharedMediaEnd { session_id } => {
                    receive_shared_media_end(state, envelope.sender, session_id).await;
                }
                Payload::KeyQuery(query) => {
                    if query.endpoint_id == state.identity.signer.endpoint_id() {
                        let _ = send_key_package(state, envelope.sender).await;
                    }
                }
                Payload::MlsKeyPackage { package } => {
                    state.messaging.key_packages.entry(envelope.sender).or_default().push(package);
                    let _ = maybe_bootstrap_dm_mls(state, envelope.sender).await;
                    let _ = add_pending_group_members(state, envelope.sender).await;
                }
                Payload::Mls { chat_id, wire, ratchet_tree } => {
                    if let Err(err) =
                        ingest_mls(state, envelope.sender, chat_id, wire, ratchet_tree, None).await
                    {
                        warn!(%err, "mls ingest");
                    }
                }
                _ => {}
            }
        }
        NetEvent::PeerOnline { endpoint_id, display_name } => {
            state.delivery.connected_peers.insert(endpoint_id);
            upsert_online(state, endpoint_id, display_name.clone());
            if let Err(err) = send_own_profile(state, Some(endpoint_id)).await {
                warn!(peer = %endpoint_id, %err, "Failed to send current profile on connection");
            }
            let _ = send_initial_key_packages(state, endpoint_id).await;
            flush_peer_outbox(state, endpoint_id).await;
            let _ = state.app_tx.send(AppEvent::PeerOnline { endpoint_id, display_name }).await;
            emit_contacts(state).await;
        }
        NetEvent::PeerOffline { endpoint_id } => {
            state.delivery.connected_peers.remove(&endpoint_id);
            if let Ok(Some(mut c)) = state.store.get_contact(endpoint_id) {
                c.presence = PresenceStatus::Offline;
                let _ = state.store.upsert_contact(&c);
            }
            let _ = state.app_tx.send(AppEvent::PeerOffline { endpoint_id }).await;
            emit_contacts(state).await;
        }
        NetEvent::GossipJoined { chat_id } => {
            info!(?chat_id, "joined group");
        }
        NetEvent::FileStored { .. } => {}
        NetEvent::BlobReady { hash, path } => {
            let _ = state.app_tx.send(AppEvent::MediaReady { hash, path }).await;
        }
        NetEvent::CallConnected { peer } => {
            if state.calls.phase.connect_incoming(peer) {
                if let CallPhase::Active { muted, .. } = &mut state.calls.phase {
                    *muted = state.calls.initially_muted;
                }
                let _ = state.app_tx.send(AppEvent::Call(state.calls.phase.clone())).await;
            }
        }
        NetEvent::CallEnded { peer } => {
            state.calls.participants.retain(|participant| *participant != peer);
            if matches!(state.calls.phase, CallPhase::Active { .. })
                && state.calls.phase.participant_left(peer)
            {
                if state.calls.phase.is_idle() {
                    state.calls.participants.clear();
                    state.calls.current_media = None;
                }
                let _ = state.app_tx.send(AppEvent::Call(state.calls.phase.clone())).await;
            }
        }
        NetEvent::CallStats { peer, stats } => {
            let _ = state.app_tx.send(AppEvent::CallStats { peer, stats }).await;
        }
        NetEvent::ScreenShareChanged { peer, active } => {
            let _ = state.app_tx.send(AppEvent::ScreenShareChanged { peer, active }).await;
        }
        NetEvent::Error { message } => {
            let _ = state.app_tx.send(AppEvent::Error(message)).await;
        }
    }
}

pub(super) async fn handle_cmd(state: &mut RunState, cmd: AppCommand) {
    match cmd {
        AppCommand::UpdateProfile { display_name, bio, status, avatar_path } => {
            if let Err(err) = update_profile(state, display_name, bio, status, avatar_path).await {
                let _ = state.app_tx.send(AppEvent::Error(err.to_string())).await;
            } else {
                let _ = state.app_tx.send(AppEvent::Profile(state.identity.profile.clone())).await;
            }
        }
        AppCommand::AddContact(ticket) => match add_contact(state, ticket).await {
            Ok(chat_id) => {
                state.messaging.active_chat = Some(chat_id);
                let _ = state.store.mark_chat_read(chat_id);
                let _ = state.app_tx.send(AppEvent::ChatOpened(chat_id)).await;
                emit_snapshot(state).await;
                emit_messages(state, chat_id).await;
            }
            Err(err) => {
                let _ = state.app_tx.send(AppEvent::Error(err.to_string())).await;
            }
        },
        AppCommand::StartDirectChat { peer } => match start_direct_chat(state, peer).await {
            Ok(chat_id) => {
                state.messaging.active_chat = Some(chat_id);
                let _ = state.store.mark_chat_read(chat_id);
                let _ = state.app_tx.send(AppEvent::ChatOpened(chat_id)).await;
                emit_snapshot(state).await;
                emit_messages(state, chat_id).await;
            }
            Err(err) => {
                let _ = state.app_tx.send(AppEvent::Error(err.to_string())).await;
            }
        },
        AppCommand::StartSecretChat { peer } => match start_secret_chat(state, peer).await {
            Ok(chat_id) => {
                state.messaging.active_chat = Some(chat_id);
                let _ = state.store.mark_chat_read(chat_id);
                let _ = state.app_tx.send(AppEvent::ChatOpened(chat_id)).await;
                emit_snapshot(state).await;
                emit_messages(state, chat_id).await;
            }
            Err(err) => {
                let _ = state.app_tx.send(AppEvent::Error(err.to_string())).await;
            }
        },
        AppCommand::SendText { chat_id, body } => {
            if let Err(err) = send_text(state, chat_id, body).await {
                let _ = state.app_tx.send(AppEvent::Error(err.to_string())).await;
            }
            emit_messages(state, chat_id).await;
            emit_chats(state).await;
        }
        AppCommand::SendMedia { chat_id, path } => {
            if let Err(err) = send_media(state, chat_id, path).await {
                let _ = state.app_tx.send(AppEvent::Error(err.to_string())).await;
            }
            emit_messages(state, chat_id).await;
            emit_chats(state).await;
        }
        AppCommand::FetchAttachment { hash, sender } => {
            fetch_media(state, hash, sender, None, None).await;
        }
        AppCommand::RetryMessage { chat_id, message_id } => {
            if let Err(err) = retry_message(state, chat_id, message_id).await {
                let _ = state.app_tx.send(AppEvent::Error(err.to_string())).await;
            }
            emit_messages(state, chat_id).await;
            emit_chats(state).await;
        }
        AppCommand::OpenChat(chat_id) => {
            state.messaging.active_chat = Some(chat_id);
            let _ = state.store.mark_chat_read(chat_id);
            send_read_receipts_for_chat(state, chat_id).await;
            emit_messages(state, chat_id).await;
            emit_chats(state).await;
        }
        AppCommand::DeleteChat(chat_id) => {
            if let Err(err) = state.store.delete_chat(chat_id) {
                let _ = state.app_tx.send(AppEvent::Error(err.to_string())).await;
            } else {
                if state.messaging.active_chat == Some(chat_id) {
                    state.messaging.active_chat = None;
                }
                emit_chats(state).await;
            }
        }
        AppCommand::DeleteContact(endpoint_id) => {
            if let Err(err) = state.store.delete_contact(endpoint_id) {
                let _ = state.app_tx.send(AppEvent::Error(err.to_string())).await;
            } else {
                emit_contacts(state).await;
            }
        }
        AppCommand::SetPresence(presence) => {
            let status_str = match presence {
                PresenceStatus::Online => "Онлайн",
                PresenceStatus::Busy => "Занят",
                PresenceStatus::Offline => "Не в сети",
                PresenceStatus::Away => "Отошёл",
            };
            state.identity.profile.status = status_str.to_string();
            if let Err(err) = state.store.set_profile(&state.identity.profile) {
                let _ = state.app_tx.send(AppEvent::Error(err.to_string())).await;
            } else {
                let _ = state.app_tx.send(AppEvent::Profile(state.identity.profile.clone())).await;
                broadcast_own_profile(state).await;
            }
        }
        AppCommand::CreateGroup { title, members } => {
            match create_group(state, title, members).await {
                Ok(chat_id) => {
                    state.messaging.active_chat = Some(chat_id);
                    let _ = state.store.mark_chat_read(chat_id);
                    let _ = state.app_tx.send(AppEvent::ChatOpened(chat_id)).await;
                    emit_chats(state).await;
                    emit_messages(state, chat_id).await;
                }
                Err(err) => {
                    let _ = state.app_tx.send(AppEvent::Error(err.to_string())).await;
                }
            }
        }
        AppCommand::InviteToGroup { chat_id, members } => {
            if let Err(err) = invite_to_group(state, chat_id, members).await {
                let _ = state.app_tx.send(AppEvent::Error(err.to_string())).await;
            } else {
                emit_chats(state).await;
            }
        }
        AppCommand::MarkRead(chat_id) => {
            let _ = state.store.mark_chat_read(chat_id);
            send_read_receipts_for_chat(state, chat_id).await;
            emit_chats(state).await;
        }
        AppCommand::StartCall { chat_id, video } => {
            if let Err(err) = start_call(state, chat_id, video).await {
                let _ = state.app_tx.send(AppEvent::Error(err.to_string())).await;
            }
        }
        AppCommand::AcceptCall => {
            if let Err(err) = accept_call(state).await {
                let _ = state.app_tx.send(AppEvent::Error(err.to_string())).await;
            }
        }
        AppCommand::RejectCall => {
            if let Err(err) = reject_call(state).await {
                let _ = state.app_tx.send(AppEvent::Error(err.to_string())).await;
            }
        }
        AppCommand::HangupCall => {
            if let Err(err) = hangup_call(state).await {
                let _ = state.app_tx.send(AppEvent::Error(err.to_string())).await;
            }
        }
        AppCommand::MuteCall { muted } => {
            if let CallPhase::Active { call_id, chat_id, peer, participants, media, .. } =
                state.calls.phase.clone()
            {
                state.calls.phase =
                    CallPhase::Active { call_id, chat_id, peer, participants, media, muted };
                let _ = state.delivery.mute_call(muted).await;
                let _ = state.app_tx.send(AppEvent::Call(state.calls.phase.clone())).await;
            }
        }
        AppCommand::SetScreenShare { enabled } => {
            let _ = state.delivery.node.set_screen_share(enabled).await;
        }
        AppCommand::SetSystemAudioShare { enabled } => {
            let _ = state.delivery.node.set_system_audio_share(enabled).await;
        }
        AppCommand::ControlCallMedia {
            action,
            blob_hash,
            name,
            position_ms,
            playlist,
            playlist_index,
        } => {
            if let Err(err) = control_call_media(
                state,
                action,
                blob_hash,
                name,
                position_ms,
                playlist,
                playlist_index,
            )
            .await
            {
                let _ = state.app_tx.send(AppEvent::Error(err.to_string())).await;
            }
        }
        AppCommand::InviteSharedMedia { chat_id, playlist, playlist_index } => {
            if let Err(err) = invite_shared_media(state, chat_id, playlist, playlist_index).await {
                let _ = state.app_tx.send(AppEvent::Error(err.to_string())).await;
            }
        }
        AppCommand::RespondSharedMediaInvite { accepted } => {
            if let Err(err) = respond_shared_media_invite(state, accepted).await {
                let _ = state.app_tx.send(AppEvent::Error(err.to_string())).await;
            }
        }
        AppCommand::EndSharedMediaSession => {
            if let Err(err) = end_shared_media_session(state).await {
                let _ = state.app_tx.send(AppEvent::Error(err.to_string())).await;
            }
        }
        AppCommand::SetCameraEnabled { enabled } => {
            let _ = state.delivery.node.set_camera_enabled(enabled).await;
        }
        AppCommand::SetScreenShareCameraOverlay { enabled, position } => {
            let _ = state.delivery.node.set_screen_share_camera_overlay(enabled, position).await;
        }
        AppCommand::SetAudioDevices { input, output } => {
            let _ = state.delivery.node.set_audio_devices(input, output).await;
        }
        AppCommand::SetMediaConfig(config) => {
            state.calls.default_muted = config.start_call_muted;
            state.calls.default_camera_off = config.start_call_camera_off;
            let _ = state.delivery.node.set_media_config(config).await;
        }
        AppCommand::ExportStoreBackup { include_profile, include_chats, reply } => {
            let result = export_store_backup(state, include_profile, include_chats);
            let _ = reply.send(result);
        }
        AppCommand::ImportStoreBackup { data, reply } => {
            let result = import_store_backup(state, data).await;
            let _ = reply.send(result);
        }
        AppCommand::Shutdown => {}
    }
}

pub(super) async fn emit_snapshot(state: &RunState) {
    if let Some(hash) = state.identity.profile.avatar_hash {
        let path = media_path(&state.attachments.data_dir, hash.0);
        if path.exists() {
            let _ = state.app_tx.send(AppEvent::MediaReady { hash: hash.0, path }).await;
        }
    }
    emit_chats(state).await;
    emit_contacts(state).await;
}

pub(super) async fn emit_chats(state: &RunState) {
    if let Ok(chats) = state.store.chats() {
        let _ = state.app_tx.send(AppEvent::Chats(chats)).await;
    }
}

pub(super) async fn emit_contacts(state: &RunState) {
    if let Ok(contacts) = state.store.contacts() {
        for hash in contacts.iter().filter_map(|c| c.avatar_hash) {
            let path = media_path(&state.attachments.data_dir, hash.0);
            if path.exists() {
                let _ = state.app_tx.send(AppEvent::MediaReady { hash: hash.0, path }).await;
            }
        }
        let _ = state.app_tx.send(AppEvent::Contacts(contacts)).await;
    }
}

pub(super) async fn emit_messages(state: &RunState, chat_id: ChatId) {
    if let Ok(messages) = state.store.messages(chat_id, 500) {
        for msg in &messages {
            for att in &msg.attachments {
                if is_image_attachment(Some(&att.name), Some(&att.mime)) {
                    let dest = image_dest_path(att.blob_hash.0, Some(&att.name), Some(&att.mime));
                    if dest.exists() {
                        let _ = state
                            .app_tx
                            .send(AppEvent::MediaReady { hash: att.blob_hash.0, path: dest })
                            .await;
                    }
                } else {
                    let dest = media_path(&state.attachments.data_dir, att.blob_hash.0);
                    if dest.exists() {
                        let _ = state
                            .app_tx
                            .send(AppEvent::MediaReady { hash: att.blob_hash.0, path: dest })
                            .await;
                    }
                }
            }
        }
        let _ = state.app_tx.send(AppEvent::Messages { chat_id, messages }).await;
    }
}
