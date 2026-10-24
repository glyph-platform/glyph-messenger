use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use glyph_crypto::{Identity, IdentityExt, MlsEngine, MlsPlaintext};
use glyph_net::{NetEvent, Node, NodeConfig};
use glyph_protocol::{
    Attachment, BlobHash, CallId, CallMedia, ChatId, EndpointId, InviteTicket, MessageId, Payload,
    PresenceStatus, ReceiptKind, SharedMediaTrack, unix_now_ms,
};
use glyph_store::{
    ChatKind, ChatRecord, ContactRecord, MessageRecord, MessageStatus, Profile, Store,
};
use glyph_sync::{SyncClient, SyncConfig, SyncEvent, SyncState};
use tokio::sync::mpsc;
use tracing::{info, warn};

use crate::error::{CoreError, Result};
use crate::events::{
    AppCommand, AppEvent, CallPhase, ImportReport, SharedMediaPhase, StoreBackupData,
};

pub struct Session {
    pub events: async_channel::Receiver<AppEvent>,
    pub video_frames: async_channel::Receiver<glyph_net::VideoFrame>,
    cmd_tx: mpsc::Sender<AppCommand>,
    pub endpoint_id: EndpointId,
    pub data_dir: PathBuf,
    pub store: Store,
}

impl Session {
    pub async fn start(display_name: Option<String>) -> Result<Self> {
        Self::start_with_dir(data_dir(), display_name).await
    }

    pub async fn start_with_dir(data_dir: PathBuf, display_name: Option<String>) -> Result<Self> {
        std::fs::create_dir_all(&data_dir).map_err(|e| CoreError::Other(e.to_string()))?;

        // Open database first to acquire exclusive lock and detect another running instance
        let store = Store::open(&data_dir.join("glyph.redb"))?;
        let identity = Identity::load_or_create(&data_dir.join("identity.key"))?;
        let mls = MlsEngine::open(&data_dir.join("mls"), identity.endpoint_id())?;
        let _ = store.reset_all_contacts_presence();
        if let Some(name) = display_name {
            store.set_display_name(&name)?;
        }
        let profile = store.profile()?;

        let custom_relays = {
            let mut list = Vec::new();
            if let Ok(raw) = std::fs::read_to_string(data_dir.join("settings.json")) {
                if let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw) {
                    if let Some(r_arr) = val
                        .get("fallback_relays")
                        .or_else(|| val.get("relay_servers"))
                        .and_then(|v| v.as_array())
                    {
                        for item in r_arr {
                            if let Some(s) = item.as_str() {
                                let trimmed = s.trim();
                                if !trimmed.is_empty() {
                                    list.push(trimmed.to_string());
                                }
                            }
                        }
                    } else if let Some(r_str) = val.get("custom_relays").and_then(|v| v.as_str()) {
                        for part in r_str.split(|c| c == ',' || c == ';' || c == '\n' || c == ' ') {
                            let trimmed = part.trim();
                            if !trimmed.is_empty() {
                                list.push(trimmed.to_string());
                            }
                        }
                    }
                }
            }
            if list.is_empty() {
                list = glyph_net::relay::DEFAULT_RELAYS.iter().map(|s| s.to_string()).collect();
            }
            list
        };

        let node = Node::start(NodeConfig {
            identity: identity.clone(),
            display_name: profile.display_name.clone(),
            data_dir: data_dir.clone(),
            relay_urls: custom_relays,
        })
        .await?;

        if let Ok(contacts) = store.contacts() {
            for c in contacts {
                node.update_peer_addr(c.endpoint_id, c.relay_url.clone(), c.addrs.clone());
                if !c.addrs.is_empty() || c.relay_url.is_some() {
                    let ticket = glyph_protocol::InviteTicket::unsigned(
                        c.endpoint_id,
                        c.relay_url,
                        c.addrs,
                        c.display_name,
                    );
                    let _ = node.connect_ticket(ticket).await;
                }
            }
        }

        let (app_tx, app_rx) = async_channel::bounded(256);
        let (cmd_tx, cmd_rx) = mpsc::channel(64);
        let endpoint_id = node.endpoint_id;

        let server_target = std::env::var("GLYPH_SERVER_TICKET")
            .or_else(|_| std::env::var("GLYPH_SERVER_URL"))
            .unwrap_or_default();
        let sync_client = Arc::new(SyncClient::new(
            node.endpoint.clone(),
            identity.clone(),
            profile.display_name.clone(),
            SyncConfig {
                server_target,
                device_id: node.endpoint_id,
                poll_interval: std::time::Duration::from_millis(1500),
            },
        ));
        let (sync_tx, sync_rx) = async_channel::bounded(128);
        let _sync_handle = sync_client.clone().spawn_worker(store.clone(), sync_tx);

        let video_frames = node.video_frames.clone();

        let mut store_sub = store.subscribe();
        let store_app_tx = app_tx.clone();
        let lag_store = store.clone();
        tokio::spawn(async move {
            loop {
                match store_sub.recv().await {
                    Ok(event) => {
                        if store_app_tx.send(AppEvent::Store(event)).await.is_err() { break; }
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(missed)) => {
                        warn!(missed, "store subscriber lagged; invalidating all projections");
                        if store_app_tx.send(AppEvent::Store(glyph_store::StoreEvent::ChatsChanged)).await.is_err() { break; }
                        if let Ok(chats) = lag_store.chats() {
                            for chat in chats {
                                if store_app_tx.send(AppEvent::Store(glyph_store::StoreEvent::MessagesChanged { chat_id: chat.id })).await.is_err() { return; }
                            }
                        }
                        if let Ok(contacts) = lag_store.contacts() {
                            let _ = store_app_tx.send(AppEvent::Contacts(contacts)).await;
                        }
                        if let Ok(profile) = lag_store.profile() {
                            let _ = store_app_tx.send(AppEvent::Profile(profile)).await;
                        }
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                }
            }
        });

        tokio::spawn(run(RunState {
            identity,
            store: store.clone(),
            node,
            mls,
            key_packages: HashMap::new(),
            connected_peers: HashSet::new(),
            app_tx,
            cmd_rx,
            profile,
            data_dir: data_dir.clone(),
            call: CallPhase::Idle,
            call_participants: Vec::new(),
            shared_media_session: SharedMediaPhase::Idle,
            current_shared_media: None,
            active_chat: None,
            sync_client,
            sync_rx,
        }));

        Ok(Self { events: app_rx, video_frames, cmd_tx, endpoint_id, data_dir, store })
    }

    pub fn commands(&self) -> mpsc::Sender<AppCommand> {
        self.cmd_tx.clone()
    }

    pub fn store(&self) -> &Store {
        &self.store
    }
}

struct RunState {
    identity: Identity,
    store: Store,
    node: Node,
    mls: MlsEngine,
    key_packages: HashMap<EndpointId, Vec<Vec<u8>>>,
    connected_peers: HashSet<EndpointId>,
    app_tx: async_channel::Sender<AppEvent>,
    cmd_rx: mpsc::Receiver<AppCommand>,
    profile: Profile,
    data_dir: PathBuf,
    call: CallPhase,
    call_participants: Vec<EndpointId>,
    shared_media_session: SharedMediaPhase,
    current_shared_media: Option<glyph_protocol::CallMediaSync>,
    active_chat: Option<ChatId>,
    sync_client: Arc<SyncClient>,
    sync_rx: async_channel::Receiver<SyncEvent>,
}

async fn run(mut state: RunState) {
    emit_snapshot(&state).await;
    let mut retry_interval = tokio::time::interval(std::time::Duration::from_secs(10));
    retry_interval.tick().await;

    loop {
        tokio::select! {
            _ = retry_interval.tick() => {
                flush_outbox(&state).await;
            }
            event = state.node.events.recv() => {
                match event {
                    Ok(ev) => handle_net(&mut state, ev).await,
                    Err(_) => break,
                }
            }
            sync_event = state.sync_rx.recv() => {
                if let Ok(ev) = sync_event { handle_sync(&mut state, ev).await }
            }
            cmd = state.cmd_rx.recv() => {
                match cmd {
                    Some(AppCommand::Shutdown) => {
                        let _ = state.node.shutdown().await;
                        break;
                    }
                    Some(cmd) => handle_cmd(&mut state, cmd).await,
                    None => break,
                }
            }
        }
    }
}

async fn flush_peer_outbox(state: &RunState, peer: EndpointId) {
    if let Ok(pending) = state.store.peek_outbox(peer) {
        if pending.is_empty() {
            return;
        }
        let mut sent_keys = Vec::new();
        for (key, packed) in pending {
            if state.node.send_direct(peer, packed).await.is_ok() {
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

async fn flush_outbox(state: &RunState) {
    if let Ok(peers) = state.store.outbox_peers() {
        for peer in peers {
            flush_peer_outbox(state, peer).await;
        }
    }
}

async fn handle_sync(state: &mut RunState, event: SyncEvent) {
    match event {
        SyncEvent::StatusChanged(status) => {
            let _ = state.app_tx.send(AppEvent::SyncStatus(status)).await;
            if status == SyncState::Connected
                && let Ok(pkg) = state.mls.key_package()
            {
                let _ = state.sync_client.upload_key_packages(vec![pkg]).await;
            }
        }
        SyncEvent::EnvelopesReceived(envelopes) => {
            let my_id = state.identity.endpoint_id();
            for env in envelopes {
                if env.sender == my_id {
                    continue;
                }
                if state.mls.has_group(env.chat_id) {
                    let _ = ingest_mls(state, env.sender, env.chat_id, env.ciphertext, Vec::new())
                        .await;
                } else if let Ok(payload) = glyph_protocol::decode_payload(&env.ciphertext) {
                    match payload {
                        Payload::Chat { chat_id, message_id, body, attachments, .. } => {
                            handle_incoming_chat(
                                state,
                                env.sender,
                                chat_id,
                                message_id,
                                body,
                                attachments,
                                env.timestamp_ms,
                                false,
                            )
                            .await;
                        }
                        Payload::Receipt { message_id, kind } => {
                            handle_receipt_or_ack(state, message_id, kind).await;
                        }
                        Payload::Ack { message_id } => {
                            handle_receipt_or_ack(state, message_id, ReceiptKind::Delivered).await;
                        }
                        _ => {}
                    }
                }
            }
            emit_chats(state).await;
        }
        SyncEvent::Error(err) => {
            warn!(%err, "Sync error");
        }
    }
}

async fn handle_net(state: &mut RunState, event: NetEvent) {
    match event {
        NetEvent::Listening { ticket, endpoint_id, .. } => {
            let _ = state
                .app_tx
                .send(AppEvent::Ready {
                    ticket,
                    profile: state.profile.clone(),
                    endpoint_id,
                    data_dir: state.data_dir.clone(),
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
                    )
                    .await;
                }
                Payload::Receipt { message_id, kind } => {
                    handle_receipt_or_ack(state, message_id, kind).await;
                }
                Payload::Ack { message_id } => {
                    handle_receipt_or_ack(state, message_id, ReceiptKind::Delivered).await;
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
                    let me = state.identity.endpoint_id();
                    let mut members = bootstrap.clone();
                    if !members.contains(&me) {
                        members.push(me);
                    }
                    let chat = ChatRecord::group(chat_id, title, members);
                    let _ = state.store.upsert_chat(&chat);
                    let peers = bootstrap.into_iter().filter(|peer| *peer != me).collect();
                    let _ = state.node.join_group(chat_id, peers).await;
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
                            media_path(&state.data_dir, hash.0),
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
                    if query.endpoint_id == state.identity.endpoint_id() {
                        let _ = send_key_package(state, envelope.sender).await;
                    }
                }
                Payload::MlsKeyPackage { package } => {
                    state.key_packages.entry(envelope.sender).or_default().push(package);
                    let _ = maybe_bootstrap_dm_mls(state, envelope.sender).await;
                    let _ = add_pending_group_members(state, envelope.sender).await;
                }
                Payload::Mls { chat_id, wire, ratchet_tree } => {
                    if let Err(err) =
                        ingest_mls(state, envelope.sender, chat_id, wire, ratchet_tree).await
                    {
                        warn!(%err, "mls ingest");
                    }
                }
                _ => {}
            }
        }
        NetEvent::PeerOnline { endpoint_id, display_name } => {
            state.connected_peers.insert(endpoint_id);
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
            state.connected_peers.remove(&endpoint_id);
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
            if let CallPhase::Incoming { call_id, chat_id, peer: p, media } = state.call
                && p == peer
            {
                state.call = CallPhase::Active {
                    call_id,
                    chat_id,
                    peer,
                    participants: vec![peer],
                    media,
                    muted: false,
                };
                let _ = state.app_tx.send(AppEvent::Call(state.call.clone())).await;
            }
        }
        NetEvent::CallEnded { peer } => {
            state.call_participants.retain(|participant| *participant != peer);
            if let CallPhase::Active {
                call_id,
                chat_id,
                peer: primary_peer,
                participants,
                media,
                muted,
            } = state.call.clone()
            {
                let participants = participants
                    .into_iter()
                    .filter(|participant| *participant != peer)
                    .collect::<Vec<_>>();
                if participants.is_empty() {
                    state.call = CallPhase::Idle;
                    state.call_participants.clear();
                    state.current_shared_media = None;
                } else {
                    state.call = CallPhase::Active {
                        call_id,
                        chat_id,
                        peer: if primary_peer == peer { participants[0] } else { primary_peer },
                        participants,
                        media,
                        muted,
                    };
                }
                let _ = state.app_tx.send(AppEvent::Call(state.call.clone())).await;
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

async fn handle_cmd(state: &mut RunState, cmd: AppCommand) {
    match cmd {
        AppCommand::UpdateProfile { display_name, bio, status, avatar_path } => {
            if let Err(err) = update_profile(state, display_name, bio, status, avatar_path).await {
                let _ = state.app_tx.send(AppEvent::Error(err.to_string())).await;
            } else {
                let _ = state.app_tx.send(AppEvent::Profile(state.profile.clone())).await;
            }
        }
        AppCommand::AddContact(ticket) => match add_contact(state, ticket).await {
            Ok(chat_id) => {
                state.active_chat = Some(chat_id);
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
                state.active_chat = Some(chat_id);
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
                state.active_chat = Some(chat_id);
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
        AppCommand::RetryMessage { chat_id, message_id } => {
            if let Err(err) = retry_message(state, chat_id, message_id).await {
                let _ = state.app_tx.send(AppEvent::Error(err.to_string())).await;
            }
            emit_messages(state, chat_id).await;
            emit_chats(state).await;
        }
        AppCommand::OpenChat(chat_id) => {
            state.active_chat = Some(chat_id);
            let _ = state.store.mark_chat_read(chat_id);
            send_read_receipts_for_chat(state, chat_id).await;
            emit_messages(state, chat_id).await;
            emit_chats(state).await;
        }
        AppCommand::DeleteChat(chat_id) => {
            if let Err(err) = state.store.delete_chat(chat_id) {
                let _ = state.app_tx.send(AppEvent::Error(err.to_string())).await;
            } else {
                if state.active_chat == Some(chat_id) {
                    state.active_chat = None;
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
            state.profile.status = status_str.to_string();
            if let Err(err) = state.store.set_profile(&state.profile) {
                let _ = state.app_tx.send(AppEvent::Error(err.to_string())).await;
            } else {
                let _ = state.app_tx.send(AppEvent::Profile(state.profile.clone())).await;
                broadcast_own_profile(state).await;
            }
        }
        AppCommand::CreateGroup { title, members } => {
            match create_group(state, title, members).await {
                Ok(chat_id) => {
                    state.active_chat = Some(chat_id);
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
                state.call.clone()
            {
                state.call =
                    CallPhase::Active { call_id, chat_id, peer, participants, media, muted };
                let _ = state.node.mute_call(muted).await;
                let _ = state.app_tx.send(AppEvent::Call(state.call.clone())).await;
            }
        }
        AppCommand::SetScreenShare { enabled } => {
            let _ = state.node.set_screen_share(enabled).await;
        }
        AppCommand::SetSystemAudioShare { enabled } => {
            let _ = state.node.set_system_audio_share(enabled).await;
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
            let _ = state.node.set_camera_enabled(enabled).await;
        }
        AppCommand::SetScreenShareCameraOverlay { enabled, position } => {
            let _ = state.node.set_screen_share_camera_overlay(enabled, position).await;
        }
        AppCommand::SetAudioDevices { input, output } => {
            let _ = state.node.set_audio_devices(input, output).await;
        }
        AppCommand::SetMediaConfig(config) => {
            let _ = state.node.set_media_config(config).await;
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

async fn add_contact(state: &mut RunState, ticket: InviteTicket) -> Result<ChatId> {
    glyph_crypto::verify_ticket(&ticket)?;
    let mut contact = ContactRecord::new(ticket.endpoint_id, ticket.display_name.clone());
    contact.relay_url = ticket.relay_url.clone();
    contact.addrs = ticket.addrs.clone();
    state.store.upsert_contact(&contact)?;
    let chat = ChatRecord::direct(
        state.identity.endpoint_id(),
        ticket.endpoint_id,
        ticket.display_name.clone(),
    );
    state.store.upsert_chat(&chat)?;
    state.node.update_peer_addr(ticket.endpoint_id, ticket.relay_url.clone(), ticket.addrs.clone());
    let _ = state.node.connect_ticket(ticket).await;
    Ok(chat.id)
}

async fn start_direct_chat(state: &mut RunState, peer: EndpointId) -> Result<ChatId> {
    let direct_id = ChatId::direct(state.identity.endpoint_id(), peer);
    if state.store.get_chat(direct_id)?.is_none() {
        let name = state
            .store
            .get_contact(peer)?
            .map(|c| c.display_name)
            .unwrap_or_else(|| peer.fmt_short());
        let chat = ChatRecord::direct(state.identity.endpoint_id(), peer, name);
        state.store.upsert_chat(&chat)?;
    }
    Ok(direct_id)
}

async fn start_secret_chat(state: &mut RunState, peer: EndpointId) -> Result<ChatId> {
    let secret_id = ChatId::secret(state.identity.endpoint_id(), peer);
    if state.store.get_chat(secret_id)?.is_none() {
        let name = state
            .store
            .get_contact(peer)?
            .map(|c| c.display_name)
            .unwrap_or_else(|| peer.fmt_short());
        let title = name;
        let chat = ChatRecord::secret(state.identity.endpoint_id(), peer, title);
        state.store.upsert_chat(&chat)?;
    }
    if !state.mls.has_group(secret_id) {
        let _ = maybe_bootstrap_dm_mls(state, peer).await;
    }
    Ok(secret_id)
}

async fn send_text(state: &mut RunState, chat_id: ChatId, body: String) -> Result<()> {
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
    let (env, _) = state.identity.sign_envelope(payload)?;
    let msg = MessageRecord {
        id: message_id,
        chat_id,
        sender: state.identity.endpoint_id(),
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

async fn retry_message(state: &mut RunState, chat_id: ChatId, message_id: MessageId) -> Result<()> {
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
    let (env, _) = state.identity.sign_envelope(payload)?;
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

fn spawn_delivery_timeout(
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

pub(crate) fn spawn_delivery_timeout_with_duration(
    store: Store,
    app_tx: async_channel::Sender<AppEvent>,
    chat_id: ChatId,
    message_id: MessageId,
    duration: std::time::Duration,
) {
    tokio::spawn(async move {
        tokio::time::sleep(duration).await;
        if let Ok(Some(msg)) = store.get_message(chat_id, message_id)
            && (msg.status == MessageStatus::Sent || msg.status == MessageStatus::Pending)
        {
            let _ = store.set_message_status(chat_id, message_id, MessageStatus::Failed);
            if let Ok(messages) = store.messages(chat_id, 500) {
                let _ = app_tx.send(AppEvent::Messages { chat_id, messages }).await;
            }
            let _ = app_tx.send(AppEvent::MessageDeliveryFailed { chat_id, message_id }).await;
        }
    });
}

#[allow(clippy::too_many_arguments)]
async fn handle_incoming_chat(
    state: &mut RunState,
    sender: EndpointId,
    chat_id: ChatId,
    message_id: MessageId,
    body: String,
    attachments: Vec<Attachment>,
    timestamp_ms: u64,
    via_gossip: bool,
) {
    if let Ok(Some(_)) = state.store.find_message(message_id) {
        return;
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
    if let Err(err) = state.store.insert_message(&msg) {
        warn!(%err, "store incoming");
        return;
    }
    ensure_incoming_chat(state, sender, chat_id, via_gossip);
    for att in &attachments {
        fetch_media(state, att.blob_hash, sender, Some(&att.name), Some(&att.mime)).await;
    }
    let _ = state.app_tx.send(AppEvent::IncomingMessage { chat_id, message: msg }).await;
    emit_chats(state).await;

    // Send delivery receipt back
    if let Ok(Some(chat)) = state.store.get_chat(chat_id) {
        let _ = seal_and_send(
            state,
            &chat,
            Payload::Receipt { message_id, kind: ReceiptKind::Delivered },
        )
        .await;

        if state.active_chat == Some(chat_id) {
            let _ = seal_and_send(
                state,
                &chat,
                Payload::Receipt { message_id, kind: ReceiptKind::Read },
            )
            .await;
        }
    }
}

async fn handle_receipt_or_ack(state: &RunState, message_id: MessageId, kind: ReceiptKind) {
    process_receipt(&state.store, &state.app_tx, message_id, kind).await;
}

pub(crate) async fn process_receipt(
    store: &Store,
    app_tx: &async_channel::Sender<AppEvent>,
    message_id: MessageId,
    kind: ReceiptKind,
) {
    if let Ok(Some(msg)) = store.find_message(message_id) {
        let new_status = match kind {
            ReceiptKind::Delivered => {
                if msg.status == MessageStatus::Read {
                    MessageStatus::Read
                } else {
                    MessageStatus::Delivered
                }
            }
            ReceiptKind::Read => MessageStatus::Read,
        };
        let _ = store.set_message_status(msg.chat_id, message_id, new_status);
        if let Ok(messages) = store.messages(msg.chat_id, 500) {
            let _ = app_tx.send(AppEvent::Messages { chat_id: msg.chat_id, messages }).await;
        }
    }
}

async fn send_read_receipts_for_chat(state: &mut RunState, chat_id: ChatId) {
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

fn upsert_online(state: &RunState, id: EndpointId, name: String) {
    let mut contact = state
        .store
        .get_contact(id)
        .ok()
        .flatten()
        .unwrap_or_else(|| ContactRecord::new(id, name.clone()));
    if !name.is_empty() {
        contact.display_name = name;
    }
    contact.presence = PresenceStatus::Online;
    contact.last_seen_ms = unix_now_ms();
    let _ = state.store.upsert_contact(&contact);
}

fn ensure_incoming_chat(state: &RunState, sender: EndpointId, chat_id: ChatId, via_gossip: bool) {
    if state.store.get_chat(chat_id).ok().flatten().is_some() {
        return;
    }
    if via_gossip {
        let chat =
            ChatRecord::group(chat_id, "group".into(), vec![state.identity.endpoint_id(), sender]);
        let _ = state.store.upsert_chat(&chat);
    } else {
        let name = state
            .store
            .get_contact(sender)
            .ok()
            .flatten()
            .map(|c| c.display_name)
            .unwrap_or_else(|| sender.fmt_short());
        let is_secret = chat_id == ChatId::secret(state.identity.endpoint_id(), sender);
        let chat = if is_secret {
            ChatRecord::secret(state.identity.endpoint_id(), sender, name)
        } else {
            ChatRecord::direct(state.identity.endpoint_id(), sender, name)
        };
        let _ = state.store.upsert_chat(&chat);
    }
}

#[allow(dead_code)]
fn find_chat_for_message(state: &RunState, id: glyph_protocol::MessageId) -> Option<ChatId> {
    state.store.find_message(id).ok().flatten().map(|m| m.chat_id)
}

async fn emit_snapshot(state: &RunState) {
    if let Some(hash) = state.profile.avatar_hash {
        let path = media_path(&state.data_dir, hash.0);
        if path.exists() {
            let _ = state.app_tx.send(AppEvent::MediaReady { hash: hash.0, path }).await;
        }
    }
    emit_chats(state).await;
    emit_contacts(state).await;
}

async fn emit_chats(state: &RunState) {
    if let Ok(chats) = state.store.chats() {
        let _ = state.app_tx.send(AppEvent::Chats(chats)).await;
    }
}

async fn emit_contacts(state: &RunState) {
    if let Ok(contacts) = state.store.contacts() {
        for hash in contacts.iter().filter_map(|c| c.avatar_hash) {
            let path = media_path(&state.data_dir, hash.0);
            if path.exists() {
                let _ = state.app_tx.send(AppEvent::MediaReady { hash: hash.0, path }).await;
            }
        }
        let _ = state.app_tx.send(AppEvent::Contacts(contacts)).await;
    }
}

async fn emit_messages(state: &RunState, chat_id: ChatId) {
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
                    let dest = media_path(&state.data_dir, att.blob_hash.0);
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

async fn seal_and_send(state: &mut RunState, chat: &ChatRecord, payload: Payload) -> Result<bool> {
    if !state.mls.has_group(chat.id)
        && let Some(peer) = chat.peer
    {
        let _ = maybe_bootstrap_dm_mls(state, peer).await;
    }
    let to_send = if state.mls.has_group(chat.id) {
        let inner = glyph_protocol::encode_payload(&payload).map_err(CoreError::from)?;
        let wire = state.mls.encrypt(chat.id, &inner)?;
        Payload::Mls { chat_id: chat.id, wire, ratchet_tree: Vec::new() }
    } else {
        match &payload {
            Payload::Chat { .. } => {
                if chat.chat_type.is_cloud() {
                    payload
                } else {
                    return Err(CoreError::MlsNotReady(chat.id));
                }
            }
            _ => {
                if chat.kind == ChatKind::Group && !chat.chat_type.is_cloud() {
                    return Err(CoreError::MlsNotReady(chat.id));
                }
                payload
            }
        }
    };

    if chat.chat_type.is_cloud() {
        if state.sync_client.server_endpoint_id().is_none() {
            return Err(CoreError::ServerUnavailable);
        }
        let ciphertext = match &to_send {
            Payload::Mls { wire, .. } => wire.clone(),
            other => glyph_protocol::encode_payload(other).map_err(CoreError::from)?,
        };
        let env = glyph_protocol::ServerEnvelope {
            seq_id: 0,
            chat_id: chat.id,
            sender: state.identity.endpoint_id(),
            timestamp_ms: unix_now_ms(),
            ciphertext,
        };
        match state.sync_client.send_envelope(env).await {
            Ok(saved) => {
                let _ = state.store.set_chat_seq_id(chat.id, saved.seq_id);
                Ok(true)
            }
            Err(err) => {
                warn!(%err, "failed to send envelope to sync server");
                Err(CoreError::ServerUnavailable)
            }
        }
    } else {
        send_payload(state, chat, to_send).await?;
        Ok(false)
    }
}

async fn send_key_package(state: &mut RunState, peer: EndpointId) -> Result<()> {
    let package = state.mls.key_package()?;
    let (_, packed) = state.identity.sign_envelope(Payload::MlsKeyPackage { package })?;
    state.node.send_direct(peer, packed).await?;
    Ok(())
}

async fn send_initial_key_packages(state: &mut RunState, peer: EndpointId) -> Result<()> {
    for _ in 0..3 {
        let _ = send_key_package(state, peer).await;
    }
    Ok(())
}

async fn maybe_bootstrap_dm_mls(state: &mut RunState, peer: EndpointId) -> Result<()> {
    let me = state.identity.endpoint_id();
    let direct_id = ChatId::direct(me, peer);
    let secret_id = ChatId::secret(me, peer);

    for (chat_id, is_secret) in [(secret_id, true), (direct_id, false)] {
        if state.store.get_chat(chat_id)?.is_none() {
            continue;
        }
        if state.mls.has_group(chat_id) {
            continue;
        }
        if !is_secret && me.0 >= peer.0 {
            continue;
        }
        let kp = match state.key_packages.get_mut(&peer) {
            Some(list) if !list.is_empty() => list.remove(0),
            _ => {
                // Request fresh key package from peer
                if let Ok((_, packed)) = state.identity.sign_envelope(Payload::KeyQuery(
                    glyph_protocol::KeyPackageQuery { endpoint_id: peer },
                )) {
                    let _ = state.node.send_direct(peer, packed).await;
                }
                break;
            }
        };
        if state.mls.create_group(chat_id).is_ok()
            && let Ok(added) = state.mls.add_member(chat_id, &kp)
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

async fn add_pending_group_members(state: &mut RunState, peer: EndpointId) -> Result<()> {
    let kp = match state.key_packages.get_mut(&peer) {
        Some(list) if !list.is_empty() => list.remove(0),
        _ => return Ok(()),
    };
    let chats = state.store.chats().unwrap_or_default();
    let mut used = false;
    for chat in chats {
        if chat.kind != ChatKind::Group || !chat.members.contains(&peer) {
            continue;
        }
        if !state.mls.has_group(chat.id) {
            continue;
        }
        if let Ok(added) = state.mls.add_member(chat.id, &kp) {
            let _ = send_payload(
                state,
                &chat,
                Payload::Mls { chat_id: chat.id, wire: added.commit, ratchet_tree: Vec::new() },
            )
            .await;
            let (_, packed) = state.identity.sign_envelope(Payload::Mls {
                chat_id: chat.id,
                wire: added.welcome,
                ratchet_tree: added.ratchet_tree,
            })?;
            let _ = state.node.send_direct(peer, packed).await;
            used = true;
            break;
        }
    }
    if !used {
        state.key_packages.entry(peer).or_default().push(kp);
    }
    Ok(())
}

async fn ingest_mls(
    state: &mut RunState,
    sender: EndpointId,
    chat_id: ChatId,
    wire: Vec<u8>,
    ratchet_tree: Vec<u8>,
) -> Result<()> {
    if !state.mls.has_group(chat_id) {
        state.mls.join_welcome(chat_id, &wire, &ratchet_tree)?;
        let me = state.identity.endpoint_id();
        let is_direct = chat_id == ChatId::direct(me, sender);
        let is_secret = chat_id == ChatId::secret(me, sender);
        if is_secret && state.store.get_chat(chat_id)?.is_none() {
            let title = state
                .store
                .get_contact(sender)
                .ok()
                .flatten()
                .map(|c| c.display_name)
                .unwrap_or_else(|| sender.fmt_short());
            let chat = ChatRecord::secret(me, sender, title);
            let _ = state.store.upsert_chat(&chat);
            emit_chats(state).await;
        } else if is_direct && state.store.get_chat(chat_id)?.is_none() {
            let title = state
                .store
                .get_contact(sender)
                .ok()
                .flatten()
                .map(|c| c.display_name)
                .unwrap_or_else(|| sender.fmt_short());
            let chat = ChatRecord::direct(me, sender, title);
            let _ = state.store.upsert_chat(&chat);
            emit_chats(state).await;
        } else if !is_direct && !is_secret && state.store.get_chat(chat_id)?.is_none() {
            let title = state
                .store
                .get_contact(sender)
                .ok()
                .flatten()
                .map(|c| c.display_name)
                .unwrap_or_else(|| "group".into());
            let chat = ChatRecord::group(chat_id, title, vec![me, sender]);
            let _ = state.store.upsert_chat(&chat);
            let _ = state.node.join_group(chat_id, vec![sender]).await;
            emit_chats(state).await;
        }
        let _ = send_key_package(state, sender).await;
        return Ok(());
    }
    match state.mls.decrypt(chat_id, &wire)? {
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
                    )
                    .await;
                }
                Payload::Receipt { message_id, kind } => {
                    handle_receipt_or_ack(state, message_id, kind).await;
                }
                Payload::Ack { message_id } => {
                    handle_receipt_or_ack(state, message_id, ReceiptKind::Delivered).await;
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
        MlsPlaintext::Handshake => {}
    }
    Ok(())
}

async fn create_group(
    state: &mut RunState,
    title: String,
    members: Vec<EndpointId>,
) -> Result<ChatId> {
    let chat_id = ChatId::random();
    let mut all = vec![state.identity.endpoint_id()];
    all.extend(members.iter().copied());
    let chat = ChatRecord::group(chat_id, title, all);
    state.store.upsert_chat(&chat)?;
    state.mls.create_group(chat_id)?;
    state.node.join_group(chat_id, Vec::new()).await?;
    invite_to_group(state, chat_id, members).await?;
    Ok(chat_id)
}

async fn invite_to_group(
    state: &mut RunState,
    chat_id: ChatId,
    members: Vec<EndpointId>,
) -> Result<()> {
    let mut chat =
        state.store.get_chat(chat_id)?.ok_or_else(|| CoreError::Other("unknown chat".into()))?;
    if !state.mls.has_group(chat_id) {
        state.mls.create_group(chat_id)?;
    }
    for peer in members {
        if !chat.members.contains(&peer) {
            chat.members.push(peer);
        }
        let (_, packed) = state.identity.sign_envelope(Payload::Invite {
            chat_id,
            title: chat.title.clone(),
            bootstrap: chat.members.clone(),
        })?;
        if let Err(_err) = state.node.send_direct(peer, packed.clone()).await {
            let _ = state.store.enqueue_outbox(&packed, peer);
        }
        let kp = match state.key_packages.get_mut(&peer) {
            Some(list) if !list.is_empty() => Some(list.remove(0)),
            _ => None,
        };
        if let Some(kp) = kp {
            match state.mls.add_member(chat_id, &kp) {
                Ok(added) => {
                    let _ = send_payload(
                        state,
                        &chat,
                        Payload::Mls { chat_id, wire: added.commit, ratchet_tree: Vec::new() },
                    )
                    .await;
                    let (_, packed) = state.identity.sign_envelope(Payload::Mls {
                        chat_id,
                        wire: added.welcome,
                        ratchet_tree: added.ratchet_tree,
                    })?;
                    if let Err(_err) = state.node.send_direct(peer, packed.clone()).await {
                        let _ = state.store.enqueue_outbox(&packed, peer);
                    }
                }
                Err(err) => warn!(%err, "mls add member"),
            }
        }
    }
    state.store.upsert_chat(&chat)?;
    if let Ok((_, packed)) = state.identity.sign_envelope(Payload::Invite {
        chat_id,
        title: chat.title.clone(),
        bootstrap: chat.members.clone(),
    }) {
        let _ = state.node.broadcast(chat_id, packed).await;
    }
    Ok(())
}

pub(crate) fn do_export_store_backup(
    store: &Store,
    include_profile: bool,
    include_chats: bool,
) -> Result<StoreBackupData> {
    let profile = if include_profile { Some(store.profile()?) } else { None };
    let (chats, messages, contacts) = if include_chats {
        let chats = store.chats()?;
        let messages = store.all_messages()?;
        let contacts = store.contacts()?;
        (Some(chats), Some(messages), Some(contacts))
    } else {
        (None, None, None)
    };
    Ok(StoreBackupData { profile, chats, messages, contacts })
}

pub(crate) fn do_import_store_data(store: &Store, data: StoreBackupData) -> Result<ImportReport> {
    let mut report = ImportReport::default();
    if let Some(profile) = data.profile {
        store.set_profile(&profile)?;
        report.profile_imported = true;
    }
    if let Some(contacts) = data.contacts {
        for c in contacts {
            let _ = store.upsert_contact(&c);
            report.contacts_imported += 1;
        }
    }
    if let Some(chats) = data.chats {
        for c in chats {
            let _ = store.upsert_chat(&c);
            report.chats_imported += 1;
        }
    }
    if let Some(messages) = data.messages {
        for m in messages {
            let _ = store.insert_message(&m);
            report.messages_imported += 1;
        }
    }
    Ok(report)
}

fn export_store_backup(
    state: &RunState,
    include_profile: bool,
    include_chats: bool,
) -> Result<StoreBackupData> {
    do_export_store_backup(&state.store, include_profile, include_chats)
}

async fn import_store_backup(state: &mut RunState, data: StoreBackupData) -> Result<ImportReport> {
    let new_profile = data.profile.clone();
    let report = do_import_store_data(&state.store, data)?;
    if let Some(profile) = new_profile {
        state.profile = profile;
        let _ = state.app_tx.send(AppEvent::Profile(state.profile.clone())).await;
        broadcast_own_profile(state).await;
    }
    emit_snapshot(state).await;
    if let Some(active) = state.active_chat {
        emit_messages(state, active).await;
    }
    Ok(report)
}

async fn send_payload(
    state: &mut RunState,
    chat: &ChatRecord,
    payload: Payload,
) -> Result<Vec<u8>> {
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
    let (_, packed) = state.identity.sign_envelope(payload)?;
    match chat.kind {
        ChatKind::Direct => {
            if let Some(peer) = chat.peer
                && let Err(err) = state.node.send_direct(peer, packed.clone()).await
            {
                if !is_ephemeral_call_signal {
                    state.store.enqueue_outbox(&packed, peer)?;
                }
                return Err(err.into());
            }
        }
        ChatKind::Group => {
            state.node.broadcast(chat.id, packed.clone()).await?;
        }
    }
    Ok(packed)
}

async fn send_own_profile(state: &mut RunState, peer: Option<EndpointId>) -> Result<()> {
    let payload = Payload::Profile {
        display_name: state.profile.display_name.clone(),
        avatar_hash: state.profile.avatar_hash,
        bio: state.profile.bio.clone(),
        status: state.profile.status.clone(),
    };
    let (_, packed) = state.identity.sign_envelope(payload)?;
    if let Some(peer) = peer {
        state.node.send_direct(peer, packed).await?;
        let presence = match state.profile.status.trim().to_lowercase().as_str() {
            "занят" | "busy" => PresenceStatus::Busy,
            "не в сети" | "offline" => PresenceStatus::Offline,
            "отошёл" | "отошел" | "away" => PresenceStatus::Away,
            _ => PresenceStatus::Online,
        };
        let (_, packed) =
            state.identity.sign_envelope(Payload::Presence { status: presence, chat_id: None })?;
        state.node.send_direct(peer, packed).await?;
    }
    Ok(())
}

async fn broadcast_own_profile(state: &mut RunState) {
    // Offline contacts receive the latest persisted profile when they reconnect.
    // Do not block the session on dialing each unavailable contact during an edit.
    let peers: Vec<_> = state
        .store
        .contacts()
        .unwrap_or_default()
        .into_iter()
        .map(|c| c.endpoint_id)
        .filter(|peer| state.connected_peers.contains(peer))
        .collect();
    for peer in peers {
        if let Err(err) = send_own_profile(state, Some(peer)).await {
            warn!(%peer, %err, "Failed to send updated profile");
        }
    }
}

async fn update_profile(
    state: &mut RunState,
    display_name: String,
    bio: String,
    status: String,
    avatar_path: Option<PathBuf>,
) -> Result<()> {
    let mut avatar_hash = state.profile.avatar_hash;
    if let Some(path) = avatar_path {
        let hash = state.node.put_blob_file(path.clone()).await?;
        avatar_hash = Some(BlobHash(hash));
        let dest = media_path(&state.data_dir, hash);
        if let Some(parent) = dest.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if dest != path {
            let _ = std::fs::copy(&path, &dest);
        }
        let _ = state.app_tx.send(AppEvent::MediaReady { hash, path: dest.clone() }).await;
        if state.sync_client.server_endpoint_id().is_some() {
            let sync = state.sync_client.clone();
            let blob_hash = BlobHash(hash);
            let upload_path = dest.clone();
            tokio::spawn(async move {
                if let Ok(data) = tokio::fs::read(&upload_path).await
                    && data.len() <= glyph_protocol::MAX_FRAME
                {
                    let _ = sync.upload_blob(blob_hash, data).await;
                }
            });
        }
    }
    state.profile.display_name = display_name;
    state.profile.bio = bio;
    state.profile.status = status;
    state.profile.avatar_hash = avatar_hash;
    state.store.set_profile(&state.profile)?;
    broadcast_own_profile(state).await;
    Ok(())
}

async fn send_media(state: &mut RunState, chat_id: ChatId, path: PathBuf) -> Result<()> {
    let chat =
        state.store.get_chat(chat_id)?.ok_or_else(|| CoreError::Other("unknown chat".into()))?;
    let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
    let hash = state.node.put_blob_file(path.clone()).await?;
    let dest = media_path(&state.data_dir, hash);
    if let Some(parent) = dest.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if dest != path {
        let _ = std::fs::copy(&path, &dest);
    }
    let _ = state.app_tx.send(AppEvent::MediaReady { hash, path: dest.clone() }).await;
    if state.sync_client.server_endpoint_id().is_some() {
        let sync = state.sync_client.clone();
        let blob_hash = BlobHash(hash);
        let upload_path = dest.clone();
        tokio::spawn(async move {
            if let Ok(data) = tokio::fs::read(&upload_path).await
                && data.len() <= glyph_protocol::MAX_FRAME
            {
                let _ = sync.upload_blob(blob_hash, data).await;
            }
        });
    }
    let att = Attachment {
        blob_hash: BlobHash(hash),
        name: path.file_name().and_then(|s| s.to_str()).unwrap_or("file").to_string(),
        mime: mime_from_path(&path),
        size,
    };
    let message_id = glyph_protocol::MessageId::new();
    let payload = Payload::Chat {
        chat_id,
        message_id,
        body: String::new(),
        reply_to: None,
        attachments: vec![att.clone()],
    };
    let (env, _) = state.identity.sign_envelope(payload)?;
    let msg = MessageRecord {
        id: message_id,
        chat_id,
        sender: state.identity.endpoint_id(),
        body: String::new(),
        timestamp_ms: env.timestamp_ms,
        status: MessageStatus::Pending,
        outgoing: true,
        attachments: vec![att],
    };
    state.store.insert_message(&msg)?;
    let sent_via_cloud = match seal_and_send(state, &chat, env.payload.clone()).await {
        Ok(cloud) => cloud,
        Err(err) => {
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

async fn start_call(state: &mut RunState, chat_id: ChatId, video: bool) -> Result<()> {
    if !matches!(state.call, CallPhase::Idle) {
        return Err(CoreError::Other("already in a call".into()));
    }
    let chat =
        state.store.get_chat(chat_id)?.ok_or_else(|| CoreError::Other("unknown chat".into()))?;
    let me = state.identity.endpoint_id();
    let peers = if chat.kind == ChatKind::Group {
        chat.members.iter().copied().filter(|member| *member != me).collect::<Vec<_>>()
    } else {
        vec![chat.peer.ok_or_else(|| CoreError::Other("chat has no call peer".into()))?]
    };
    let peer = peers
        .first()
        .copied()
        .ok_or_else(|| CoreError::Other("group has no other members".into()))?;
    let call_id = CallId::new();
    let media = if video { CallMedia::AudioVideo } else { CallMedia::Audio };
    for member in peers {
        let _ = state.node.prepare_call(member, media).await;
    }
    send_call_control(state, &chat, Payload::CallInvite { call_id, chat_id, media }).await?;
    state.call_participants = vec![me];
    state.call = CallPhase::Outgoing { call_id, chat_id, peer, media };
    let _ = state.app_tx.send(AppEvent::Call(state.call.clone())).await;
    Ok(())
}

async fn control_call_media(
    state: &mut RunState,
    action: glyph_protocol::CallMediaAction,
    blob_hash: [u8; 32],
    name: String,
    position_ms: u64,
    mut playlist: Vec<SharedMediaTrack>,
    mut playlist_index: u32,
) -> Result<()> {
    if playlist.len() > 500 {
        return Err(CoreError::Other("плейлист слишком большой".into()));
    }
    let (call_id, chat_id, peer_for_session) = match &state.call {
        CallPhase::Active { call_id, chat_id, .. } => (*call_id, *chat_id, None),
        _ => match &state.shared_media_session {
            SharedMediaPhase::Active { session_id, chat_id, peer, .. } => {
                (*session_id, *chat_id, Some(*peer))
            }
            _ => return Err(CoreError::Other("общее воспроизведение ещё не принято".into())),
        },
    };
    let chat = state
        .store
        .get_chat(chat_id)?
        .ok_or_else(|| CoreError::Other("unknown call chat".into()))?;
    let selected_hash = playlist.get(playlist_index as usize).map(|track| track.blob_hash);
    let incoming_playlist = std::mem::take(&mut playlist);
    let existing_playlist = if peer_for_session.is_some() {
        state.shared_media_session.playlist().to_vec()
    } else {
        state
            .current_shared_media
            .as_ref()
            .filter(|sync| sync.call_id == call_id)
            .map(|sync| sync.playlist.clone())
            .unwrap_or_default()
    };
    if existing_playlist.is_empty() {
        playlist = incoming_playlist;
    } else {
        playlist = existing_playlist;
        for track in incoming_playlist {
            if playlist.len() >= 500 {
                break;
            }
            if !playlist.iter().any(|existing| existing.blob_hash == track.blob_hash) {
                playlist.push(track);
            }
        }
        if let Some(selected_hash) = selected_hash
            && let Some(index) = playlist.iter().position(|track| track.blob_hash == selected_hash)
        {
            playlist_index = index as u32;
        }
    }
    if playlist.is_empty() {
        playlist = state.shared_media_session.playlist().to_vec();
    }
    let playlist_index =
        if playlist.is_empty() { 0 } else { playlist_index.min((playlist.len() - 1) as u32) };
    let (blob_hash, name) = playlist
        .get(playlist_index as usize)
        .map(|track| (track.blob_hash.0, track.name.clone()))
        .unwrap_or((blob_hash, name));
    let starts_at_ms = if action == glyph_protocol::CallMediaAction::Play {
        unix_now_ms().saturating_add(2_500)
    } else {
        0
    };
    let sync = glyph_protocol::CallMediaSync::new(
        call_id,
        BlobHash(blob_hash),
        name,
        action,
        position_ms,
        starts_at_ms,
        playlist.clone(),
        playlist_index,
    );
    send_call_control(state, &chat, Payload::CallMediaSync(sync.clone())).await?;
    if let Some(peer) = peer_for_session
        && let SharedMediaPhase::Active { session_id, chat_id, .. } = state.shared_media_session
    {
        state.shared_media_session =
            SharedMediaPhase::Active { session_id, chat_id, peer, playlist, playlist_index };
        let _ = state.app_tx.send(AppEvent::SharedMedia(state.shared_media_session.clone())).await;
    }
    state.current_shared_media = Some(sync.clone());
    let _ = state
        .app_tx
        .send(AppEvent::CallMediaSync { sender: state.identity.endpoint_id(), sync })
        .await;
    Ok(())
}

async fn invite_shared_media(
    state: &mut RunState,
    chat_id: ChatId,
    playlist: Vec<SharedMediaTrack>,
    playlist_index: u32,
) -> Result<()> {
    if !state.call.is_idle() || !state.shared_media_session.is_idle() {
        return Err(CoreError::Other("уже идёт звонок или совместное воспроизведение".into()));
    }
    if playlist.is_empty() || playlist.len() > 500 || playlist_index as usize >= playlist.len() {
        return Err(CoreError::Other("плейлист пуст или выбранная дорожка недоступна".into()));
    }
    let chat =
        state.store.get_chat(chat_id)?.ok_or_else(|| CoreError::Other("чат не найден".into()))?;
    if chat.kind != ChatKind::Direct {
        return Err(CoreError::Other("приглашение слушать доступно в личном чате".into()));
    }
    let peer = chat.peer.ok_or_else(|| CoreError::Other("у чата нет собеседника".into()))?;
    let session_id = CallId::new();
    send_call_control(
        state,
        &chat,
        Payload::SharedMediaInvite {
            session_id,
            chat_id,
            playlist: playlist.clone(),
            playlist_index,
        },
    )
    .await?;
    state.shared_media_session =
        SharedMediaPhase::Outgoing { session_id, chat_id, peer, playlist, playlist_index };
    let _ = state.app_tx.send(AppEvent::SharedMedia(state.shared_media_session.clone())).await;
    Ok(())
}

async fn respond_shared_media_invite(state: &mut RunState, accepted: bool) -> Result<()> {
    let SharedMediaPhase::Incoming { session_id, chat_id, peer, playlist, playlist_index } =
        state.shared_media_session.clone()
    else {
        return Err(CoreError::Other("нет входящего приглашения слушать вместе".into()));
    };
    let chat =
        state.store.get_chat(chat_id)?.ok_or_else(|| CoreError::Other("чат не найден".into()))?;
    send_call_control(state, &chat, Payload::SharedMediaInviteResponse { session_id, accepted })
        .await?;
    if accepted {
        state.shared_media_session =
            SharedMediaPhase::Active { session_id, chat_id, peer, playlist, playlist_index };
    } else {
        state.shared_media_session = SharedMediaPhase::Idle;
    }
    let _ = state.app_tx.send(AppEvent::SharedMedia(state.shared_media_session.clone())).await;
    Ok(())
}

async fn end_shared_media_session(state: &mut RunState) -> Result<()> {
    match state.shared_media_session.clone() {
        SharedMediaPhase::Idle => return Ok(()),
        SharedMediaPhase::Incoming { session_id, .. } => {
            respond_shared_media_invite(state, false).await?;
            let _ = session_id;
        }
        phase => {
            let chat_id = phase.chat_id().unwrap();
            let session_id = phase.session_id().unwrap();
            if let Some(chat) = state.store.get_chat(chat_id)? {
                let _ =
                    send_call_control(state, &chat, Payload::SharedMediaEnd { session_id }).await;
            }
            state.shared_media_session = SharedMediaPhase::Idle;
            state.current_shared_media = None;
            let _ = state.app_tx.send(AppEvent::SharedMedia(SharedMediaPhase::Idle)).await;
        }
    }
    Ok(())
}

async fn receive_shared_media_invite(
    state: &mut RunState,
    sender: EndpointId,
    session_id: CallId,
    chat_id: ChatId,
    playlist: Vec<SharedMediaTrack>,
    playlist_index: u32,
) {
    ensure_incoming_chat(state, sender, chat_id, false);
    let chat = state
        .store
        .get_chat(chat_id)
        .ok()
        .flatten()
        .filter(|chat| chat.kind == ChatKind::Direct && chat.peer == Some(sender));
    let Some(chat) = chat else {
        return;
    };
    if matches!(
        &state.shared_media_session,
        SharedMediaPhase::Incoming { session_id: active_id, peer, .. }
            if *active_id == session_id && *peer == sender
    ) {
        return;
    }
    if !state.call.is_idle()
        || !state.shared_media_session.is_idle()
        || playlist.is_empty()
        || playlist.len() > 500
        || playlist_index as usize >= playlist.len()
    {
        let _ = send_call_control(
            state,
            &chat,
            Payload::SharedMediaInviteResponse { session_id, accepted: false },
        )
        .await;
        return;
    }
    state.shared_media_session =
        SharedMediaPhase::Incoming { session_id, chat_id, peer: sender, playlist, playlist_index };
    let _ = state.app_tx.send(AppEvent::SharedMedia(state.shared_media_session.clone())).await;
}

async fn receive_shared_media_invite_response(
    state: &mut RunState,
    sender: EndpointId,
    session_id: CallId,
    accepted: bool,
) {
    let SharedMediaPhase::Outgoing {
        session_id: expected_id,
        chat_id,
        peer,
        playlist,
        playlist_index,
    } = state.shared_media_session.clone()
    else {
        return;
    };
    if expected_id != session_id || peer != sender {
        return;
    }
    if accepted {
        state.shared_media_session = SharedMediaPhase::Active {
            session_id,
            chat_id,
            peer,
            playlist: playlist.clone(),
            playlist_index,
        };
        let _ = state.app_tx.send(AppEvent::SharedMedia(state.shared_media_session.clone())).await;
        if let Some(track) = playlist.get(playlist_index as usize) {
            let _ = control_call_media(
                state,
                glyph_protocol::CallMediaAction::Play,
                track.blob_hash.0,
                track.name.clone(),
                0,
                playlist,
                playlist_index,
            )
            .await;
        }
    } else {
        state.shared_media_session = SharedMediaPhase::Idle;
        let _ = state.app_tx.send(AppEvent::SharedMedia(SharedMediaPhase::Idle)).await;
    }
}

async fn receive_shared_media_end(state: &mut RunState, sender: EndpointId, session_id: CallId) {
    if state.shared_media_session.session_id() != Some(session_id)
        || state.shared_media_session.peer() != Some(sender)
    {
        return;
    }
    state.shared_media_session = SharedMediaPhase::Idle;
    state.current_shared_media = None;
    let _ = state.app_tx.send(AppEvent::SharedMedia(SharedMediaPhase::Idle)).await;
}

fn shared_playlist(state: &RunState, chat_id: ChatId) -> Vec<SharedMediaTrack> {
    let mut tracks = Vec::new();
    let mut seen = std::collections::HashSet::new();
    if let Ok(messages) = state.store.messages(chat_id, 500) {
        for message in messages {
            for attachment in message.attachments {
                let ext = Path::new(&attachment.name)
                    .extension()
                    .and_then(|extension| extension.to_str())
                    .unwrap_or_default()
                    .to_ascii_lowercase();
                let playable_mime =
                    attachment.mime.starts_with("audio/") || attachment.mime.starts_with("video/");
                let playable_ext = matches!(
                    ext.as_str(),
                    "mp3"
                        | "flac"
                        | "wav"
                        | "ogg"
                        | "m4a"
                        | "aac"
                        | "opus"
                        | "mp4"
                        | "mkv"
                        | "webm"
                        | "mov"
                        | "avi"
                        | "wmv"
                        | "mpeg"
                        | "mpg"
                );
                if (playable_mime || playable_ext)
                    && media_path(&state.data_dir, attachment.blob_hash.0).exists()
                    && seen.insert(attachment.blob_hash.0)
                    && tracks.len() < 500
                {
                    tracks.push(SharedMediaTrack::new(attachment.blob_hash, attachment.name));
                }
            }
        }
    }
    tracks
}

async fn auto_start_call_playlist(state: &mut RunState, chat_id: ChatId) {
    if state
        .current_shared_media
        .as_ref()
        .is_some_and(|sync| sync.action == glyph_protocol::CallMediaAction::Play)
    {
        return;
    }
    let playlist = shared_playlist(state, chat_id);
    if let Some(track) = playlist.first() {
        let _ = control_call_media(
            state,
            glyph_protocol::CallMediaAction::Play,
            track.blob_hash.0,
            track.name.clone(),
            0,
            playlist,
            0,
        )
        .await;
    }
}

async fn send_call_control(
    state: &mut RunState,
    chat: &ChatRecord,
    payload: Payload,
) -> Result<()> {
    if chat.kind == ChatKind::Group {
        seal_and_send(state, chat, payload).await?;
    } else {
        send_payload(state, chat, payload).await?;
    }
    Ok(())
}

async fn receive_call_invite(
    state: &mut RunState,
    sender: EndpointId,
    call_id: CallId,
    chat_id: ChatId,
    media: CallMedia,
) {
    if !matches!(state.call, CallPhase::Idle) {
        return;
    }
    ensure_incoming_chat(state, sender, chat_id, false);
    state.call_participants = vec![sender];
    if let Ok(Some(chat)) = state.store.get_chat(chat_id) {
        let me = state.identity.endpoint_id();
        let peers = if chat.kind == ChatKind::Group {
            chat.members.into_iter().filter(|member| *member != me).collect::<Vec<_>>()
        } else {
            vec![sender]
        };
        for peer in peers {
            let _ = state.node.prepare_call(peer, media).await;
        }
    }
    state.call = CallPhase::Incoming { call_id, chat_id, peer: sender, media };
    let _ = state.app_tx.send(AppEvent::Call(state.call.clone())).await;
}

async fn receive_call_accept(state: &mut RunState, sender: EndpointId, call_id: CallId) {
    if !call_matches(&state.call, call_id) {
        return;
    }
    let was_outgoing = matches!(state.call, CallPhase::Outgoing { .. });
    let me = state.identity.endpoint_id();
    if !state.call_participants.contains(&sender) {
        state.call_participants.push(sender);
    }

    match state.call.clone() {
        CallPhase::Outgoing { call_id, chat_id, peer, media } => {
            let participants = state
                .call_participants
                .iter()
                .copied()
                .filter(|participant| *participant != me)
                .collect::<Vec<_>>();
            state.call =
                CallPhase::Active { call_id, chat_id, peer, participants, media, muted: false };
            let _ = state.app_tx.send(AppEvent::Call(state.call.clone())).await;
        }
        CallPhase::Active { call_id, chat_id, peer, mut participants, media, muted } => {
            if !participants.contains(&sender) {
                participants.push(sender);
            }
            state.call = CallPhase::Active { call_id, chat_id, peer, participants, media, muted };
            let _ = state.app_tx.send(AppEvent::Call(state.call.clone())).await;
        }
        CallPhase::Incoming { .. } | CallPhase::Idle => {}
    }

    let is_accepted = matches!(state.call, CallPhase::Active { .. });
    if is_accepted && me.0 < sender.0 {
        let media = state.call.media().unwrap_or(CallMedia::Audio);
        let _ = state.node.prepare_call(sender, media).await;
        let _ = state.node.dial_call(sender, media).await;
    }
    if was_outgoing && let CallPhase::Active { chat_id, .. } = state.call {
        auto_start_call_playlist(state, chat_id).await;
    }
}

async fn receive_call_media_sync(
    state: &mut RunState,
    sender: EndpointId,
    mut sync: glyph_protocol::CallMediaSync,
) {
    if sync.playlist.len() > 500 {
        return;
    }
    if !sync.playlist.is_empty() {
        sync.playlist_index = sync.playlist_index.min((sync.playlist.len() - 1) as u32);
    } else {
        sync.playlist_index = 0;
    }
    let in_call = call_matches(&state.call, sync.call_id)
        && (state.call.peer() == Some(sender) || state.call.participants().contains(&sender));
    let in_shared_session = matches!(
        &state.shared_media_session,
        SharedMediaPhase::Active { session_id, peer, .. }
            if *session_id == sync.call_id && *peer == sender
    );
    if !in_call && !in_shared_session {
        return;
    }
    if matches!(
        sync.action,
        glyph_protocol::CallMediaAction::Load | glyph_protocol::CallMediaAction::Play
    ) {
        fetch_media(state, sync.blob_hash, sender, Some(&sync.name), None).await;
    }
    if in_shared_session
        && let SharedMediaPhase::Active { session_id, chat_id, peer, .. } =
            state.shared_media_session.clone()
    {
        state.shared_media_session = SharedMediaPhase::Active {
            session_id,
            chat_id,
            peer,
            playlist: sync.playlist.clone(),
            playlist_index: sync.playlist_index,
        };
        let _ = state.app_tx.send(AppEvent::SharedMedia(state.shared_media_session.clone())).await;
    }
    state.current_shared_media = Some(sync.clone());
    let _ = state.app_tx.send(AppEvent::CallMediaSync { sender, sync }).await;
}

async fn receive_call_reject(
    state: &mut RunState,
    sender: EndpointId,
    call_id: CallId,
    reason: String,
) {
    if !call_matches(&state.call, call_id) {
        return;
    }
    let is_group = state
        .call
        .chat_id()
        .and_then(|chat_id| state.store.get_chat(chat_id).ok().flatten())
        .is_some_and(|chat| chat.kind == ChatKind::Group);
    if is_group {
        return;
    }
    if let CallPhase::Outgoing { peer, .. } = state.call
        && peer == sender
    {
        state.call = CallPhase::Idle;
        state.call_participants.clear();
        state.current_shared_media = None;
        let _ = state.node.hangup_call().await;
        let _ = state.app_tx.send(AppEvent::Call(CallPhase::Idle)).await;
        let _ = state.app_tx.send(AppEvent::Error(format!("call declined: {reason}"))).await;
    }
}

async fn receive_call_hangup(state: &mut RunState, sender: EndpointId, call_id: CallId) {
    if !call_matches(&state.call, call_id) {
        return;
    }
    let chat_id = state.call.chat_id().unwrap();
    let is_group = state
        .store
        .get_chat(chat_id)
        .ok()
        .flatten()
        .is_some_and(|chat| chat.kind == ChatKind::Group);
    if is_group {
        state.call_participants.retain(|participant| *participant != sender);
        let _ = state.node.hangup_peer(sender).await;
        if let CallPhase::Active { call_id, chat_id, peer, participants, media, muted } =
            state.call.clone()
        {
            let participants = participants
                .into_iter()
                .filter(|participant| *participant != sender)
                .collect::<Vec<_>>();
            if participants.is_empty() {
                state.call = CallPhase::Idle;
                let _ = state.node.hangup_call().await;
                state.call_participants.clear();
                state.current_shared_media = None;
            } else {
                state.call = CallPhase::Active {
                    call_id,
                    chat_id,
                    peer: if peer == sender { participants[0] } else { peer },
                    participants,
                    media,
                    muted,
                };
            }
        } else if matches!(state.call, CallPhase::Outgoing { peer, .. } if peer == sender) {
            state.call = CallPhase::Idle;
            state.call_participants.clear();
            state.current_shared_media = None;
            let _ = state.node.hangup_call().await;
        } else if matches!(state.call, CallPhase::Incoming { peer, .. } if peer == sender) {
            state.call = CallPhase::Idle;
            state.call_participants.clear();
            state.current_shared_media = None;
            let _ = state.node.hangup_call().await;
        }
    } else {
        state.call = CallPhase::Idle;
        state.call_participants.clear();
        state.current_shared_media = None;
        let _ = state.node.hangup_call().await;
    }
    let _ = state.app_tx.send(AppEvent::Call(state.call.clone())).await;
}

async fn accept_call(state: &mut RunState) -> Result<()> {
    let CallPhase::Incoming { call_id, chat_id, peer, media } = state.call else {
        return Err(CoreError::Other("no incoming call".into()));
    };
    ensure_incoming_chat(state, peer, chat_id, false);
    let chat =
        state.store.get_chat(chat_id)?.ok_or_else(|| CoreError::Other("unknown chat".into()))?;
    let me = state.identity.endpoint_id();
    let mut peers = state.call_participants.clone();
    if !peers.contains(&peer) {
        peers.push(peer);
    }
    for member in chat.members.iter().copied().filter(|member| *member != me) {
        let _ = state.node.prepare_call(member, media).await;
    }
    if !peers.contains(&me) {
        peers.push(me);
    }
    send_call_control(state, &chat, Payload::CallAccept { call_id }).await?;
    for member in peers.iter().copied().filter(|member| *member != me && me.0 < member.0) {
        let _ = state.node.dial_call(member, media).await;
    }
    state.call_participants = peers.clone();
    let participants = peers.into_iter().filter(|member| *member != me).collect();
    state.call = CallPhase::Active { call_id, chat_id, peer, participants, media, muted: false };
    let _ = state.app_tx.send(AppEvent::Call(state.call.clone())).await;
    Ok(())
}

async fn reject_call(state: &mut RunState) -> Result<()> {
    let CallPhase::Incoming { call_id, chat_id, peer, .. } = state.call else {
        return Err(CoreError::Other("no incoming call".into()));
    };
    ensure_incoming_chat(state, peer, chat_id, false);
    if let Ok(Some(chat)) = state.store.get_chat(chat_id) {
        let _ =
            send_call_control(state, &chat, Payload::CallReject { call_id, reason: "busy".into() })
                .await;
    }
    state.call_participants.clear();
    state.call = CallPhase::Idle;
    state.current_shared_media = None;
    let _ = state.app_tx.send(AppEvent::Call(CallPhase::Idle)).await;
    Ok(())
}

async fn hangup_call(state: &mut RunState) -> Result<()> {
    if matches!(state.call, CallPhase::Incoming { .. }) {
        return reject_call(state).await;
    }
    let (call_id, chat_id) = match state.call {
        CallPhase::Outgoing { call_id, chat_id, .. }
        | CallPhase::Active { call_id, chat_id, .. } => (call_id, chat_id),
        _ => {
            state.call = CallPhase::Idle;
            let _ = state.app_tx.send(AppEvent::Call(CallPhase::Idle)).await;
            return Ok(());
        }
    };
    if let Ok(Some(chat)) = state.store.get_chat(chat_id) {
        let _ = send_call_control(state, &chat, Payload::CallHangup { call_id }).await;
    }
    let _ = state.node.hangup_call().await;
    state.call_participants.clear();
    state.current_shared_media = None;
    state.call = CallPhase::Idle;
    let _ = state.app_tx.send(AppEvent::Call(CallPhase::Idle)).await;
    Ok(())
}

pub fn downloads_glyph_dir() -> PathBuf {
    dirs::download_dir()
        .or_else(|| dirs::home_dir().map(|h| h.join("Downloads")))
        .unwrap_or_else(|| PathBuf::from("Downloads"))
        .join("Glyph")
}

pub fn is_image_attachment(name: Option<&str>, mime: Option<&str>) -> bool {
    if let Some(m) = mime
        && m.starts_with("image/")
    {
        return true;
    }
    if let Some(n) = name {
        let p = std::path::Path::new(n);
        if let Some(ext) = p.extension().and_then(|e| e.to_str()).map(|s| s.to_ascii_lowercase())
            && matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "webp" | "gif" | "bmp" | "svg")
        {
            return true;
        }
    }
    false
}

pub fn image_dest_path(hash: [u8; 32], name: Option<&str>, mime: Option<&str>) -> PathBuf {
    let dir = downloads_glyph_dir();
    let _ = std::fs::create_dir_all(&dir);
    let hex: String = hash.iter().map(|b| format!("{b:02x}")).collect();
    let safe_name = name
        .and_then(|n| std::path::Path::new(n).file_name().and_then(|s| s.to_str()))
        .filter(|s| !s.is_empty() && !s.chars().all(|c| c == '.'));

    if let Some(name_str) = safe_name {
        let candidate = dir.join(name_str);
        if !candidate.exists() {
            return candidate;
        }
        let hex_short = &hex[..8];
        let p = std::path::Path::new(name_str);
        let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("image");
        let ext = p.extension().and_then(|s| s.to_str()).unwrap_or("png");
        let disambiguated = dir.join(format!("{stem}_{hex_short}.{ext}"));
        if !disambiguated.exists() {
            return disambiguated;
        }
        dir.join(format!("{stem}_{hex}.{ext}"))
    } else {
        let ext = match mime.unwrap_or("") {
            "image/jpeg" => "jpg",
            "image/webp" => "webp",
            "image/gif" => "gif",
            "image/svg+xml" => "svg",
            _ => "png",
        };
        dir.join(format!("{hex}.{ext}"))
    }
}

async fn fetch_media(
    state: &RunState,
    hash: BlobHash,
    from: EndpointId,
    name: Option<&str>,
    mime: Option<&str>,
) {
    let dest = if is_image_attachment(name, mime) {
        image_dest_path(hash.0, name, mime)
    } else {
        media_path(&state.data_dir, hash.0)
    };
    fetch_media_to(state, hash, from, dest).await;
}

async fn fetch_media_to(state: &RunState, hash: BlobHash, from: EndpointId, dest: PathBuf) {
    if dest.exists() {
        let _ = state.app_tx.send(AppEvent::MediaReady { hash: hash.0, path: dest }).await;
        return;
    }
    let fallback = state.sync_client.server_endpoint_id();
    let _ = state.node.fetch_blob(hash.0, from, fallback, dest.clone()).await;

    let sync = state.sync_client.clone();
    let app_tx = state.app_tx.clone();
    tokio::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(1500)).await;
        if !dest.exists()
            && let Ok(Some(data)) = sync.fetch_blob(hash).await
        {
            if let Some(parent) = dest.parent() {
                let _ = tokio::fs::create_dir_all(parent).await;
            }
            if tokio::fs::write(&dest, &data).await.is_ok() {
                let _ = app_tx.send(AppEvent::MediaReady { hash: hash.0, path: dest }).await;
            }
        }
    });
}

fn media_path(data_dir: &Path, hash: [u8; 32]) -> PathBuf {
    let hex: String = hash.iter().map(|b| format!("{b:02x}")).collect();
    data_dir.join("media").join(hex)
}

fn mime_from_path(path: &Path) -> String {
    match path.extension().and_then(|e| e.to_str()).map(|s| s.to_ascii_lowercase()).as_deref() {
        Some("png") => "image/png",
        Some("jpg") | Some("jpeg") => "image/jpeg",
        Some("gif") => "image/gif",
        Some("webp") => "image/webp",
        Some("mp4") => "video/mp4",
        Some("webm") => "video/webm",
        Some("mov") => "video/quicktime",
        Some("mp3") => "audio/mpeg",
        Some("ogg") => "audio/ogg",
        Some("wav") => "audio/wav",
        Some("pdf") => "application/pdf",
        _ => "application/octet-stream",
    }
    .into()
}

fn call_matches(phase: &CallPhase, call_id: CallId) -> bool {
    match phase {
        CallPhase::Outgoing { call_id: id, .. }
        | CallPhase::Incoming { call_id: id, .. }
        | CallPhase::Active { call_id: id, .. } => *id == call_id,
        CallPhase::Idle => false,
    }
}

pub fn data_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("GLYPH_DATA_DIR") {
        return PathBuf::from(dir);
    }
    dirs::data_dir().unwrap_or_else(|| PathBuf::from(".")).join("glyph")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn test_process_receipt_updates_status() {
        let dir = std::env::temp_dir().join(format!(
            "glyph-core-test-receipt-{}",
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let store = Store::open(&dir.join("glyph.redb")).unwrap();
        let me = EndpointId([1u8; 32]);
        let peer = EndpointId([2u8; 32]);
        let chat = ChatRecord::direct(me, peer, "peer".into());
        store.upsert_chat(&chat).unwrap();

        let msg_id = MessageId::new();
        let msg = MessageRecord {
            id: msg_id,
            chat_id: chat.id,
            sender: me,
            body: "hello world".into(),
            timestamp_ms: unix_now_ms(),
            status: MessageStatus::Sent,
            outgoing: true,
            attachments: vec![],
        };
        store.insert_message(&msg).unwrap();

        let (app_tx, app_rx) = async_channel::bounded(16);

        // Process Delivered receipt
        process_receipt(&store, &app_tx, msg_id, ReceiptKind::Delivered).await;
        let found = store.find_message(msg_id).unwrap().unwrap();
        assert_eq!(found.status, MessageStatus::Delivered);
        assert!(matches!(app_rx.recv().await.unwrap(), AppEvent::Messages { .. }));

        // Process Read receipt
        process_receipt(&store, &app_tx, msg_id, ReceiptKind::Read).await;
        let found = store.find_message(msg_id).unwrap().unwrap();
        assert_eq!(found.status, MessageStatus::Read);
        assert!(matches!(app_rx.recv().await.unwrap(), AppEvent::Messages { .. }));

        // Delivered receipt arriving after Read must NOT downgrade to Delivered
        process_receipt(&store, &app_tx, msg_id, ReceiptKind::Delivered).await;
        let found = store.find_message(msg_id).unwrap().unwrap();
        assert_eq!(found.status, MessageStatus::Read);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn test_delivery_timeout_marks_failed() {
        let dir = std::env::temp_dir().join(format!(
            "glyph-core-test-timeout-{}",
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let store = Store::open(&dir.join("glyph.redb")).unwrap();
        let me = EndpointId([1u8; 32]);
        let peer = EndpointId([2u8; 32]);
        let chat = ChatRecord::direct(me, peer, "peer".into());
        store.upsert_chat(&chat).unwrap();

        let msg_id = MessageId::new();
        let msg = MessageRecord {
            id: msg_id,
            chat_id: chat.id,
            sender: me,
            body: "will fail".into(),
            timestamp_ms: unix_now_ms(),
            status: MessageStatus::Sent,
            outgoing: true,
            attachments: vec![],
        };
        store.insert_message(&msg).unwrap();

        let (app_tx, app_rx) = async_channel::bounded(16);

        // Spawn short delivery timeout
        spawn_delivery_timeout_with_duration(
            store.clone(),
            app_tx,
            chat.id,
            msg_id,
            std::time::Duration::from_millis(50),
        );

        tokio::time::sleep(std::time::Duration::from_millis(150)).await;

        let found = store.find_message(msg_id).unwrap().unwrap();
        assert_eq!(found.status, MessageStatus::Failed);

        let mut got_messages = false;
        let mut got_failed = false;
        while let Ok(ev) = app_rx.try_recv() {
            match ev {
                AppEvent::Messages { .. } => got_messages = true,
                AppEvent::MessageDeliveryFailed { chat_id, message_id } => {
                    assert_eq!(chat_id, chat.id);
                    assert_eq!(message_id, msg_id);
                    got_failed = true;
                }
                _ => {}
            }
        }
        assert!(got_messages);
        assert!(got_failed);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_image_attachment_destination() {
        assert!(is_image_attachment(Some("photo.png"), None));
        assert!(is_image_attachment(None, Some("image/jpeg")));
        assert!(is_image_attachment(Some("screenshot.webp"), Some("application/octet-stream")));
        assert!(!is_image_attachment(Some("doc.pdf"), Some("application/pdf")));

        let dir = downloads_glyph_dir();
        assert!(dir.ends_with("Glyph"));

        let hash = [42u8; 32];
        let dest = image_dest_path(hash, Some("test_pic.jpg"), Some("image/jpeg"));
        assert!(dest.starts_with(&dir));
        assert_eq!(dest.file_name().unwrap(), "test_pic.jpg");

        // Simulate that test_pic.jpg already exists
        let _ = std::fs::write(&dest, b"existing photo");
        let dest_collision = image_dest_path(hash, Some("test_pic.jpg"), Some("image/jpeg"));
        assert_ne!(dest_collision, dest);
        assert!(dest_collision.to_string_lossy().contains("test_pic_2a2a2a2a.jpg"));

        // Clean up test files
        let _ = std::fs::remove_file(dest);
    }

    #[tokio::test]
    async fn test_export_and_import_store_backup() {
        let dir = std::env::temp_dir().join(format!("glyph-backup-test-{}", unix_now_ms()));
        let store = Store::open(&dir).unwrap();
        let me = EndpointId([10u8; 32]);
        let peer = EndpointId([20u8; 32]);

        store
            .set_profile(&Profile {
                display_name: "Original".into(),
                bio: "Original bio".into(),
                status: "Online".into(),
                avatar_hash: None,
            })
            .unwrap();
        let contact = ContactRecord::new(peer, "Bob".into());
        store.upsert_contact(&contact).unwrap();
        let chat = ChatRecord::direct(me, peer, "Bob".into());
        store.upsert_chat(&chat).unwrap();
        let msg = MessageRecord {
            id: MessageId::new(),
            chat_id: chat.id,
            sender: me,
            body: "backup me".into(),
            timestamp_ms: unix_now_ms(),
            status: MessageStatus::Delivered,
            outgoing: true,
            attachments: vec![],
        };
        store.insert_message(&msg).unwrap();

        let backup = do_export_store_backup(&store, true, true).unwrap();
        assert_eq!(backup.profile.as_ref().unwrap().display_name, "Original");
        assert_eq!(backup.chats.as_ref().unwrap().len(), 1);
        assert_eq!(backup.messages.as_ref().unwrap().len(), 1);
        assert_eq!(backup.contacts.as_ref().unwrap().len(), 1);

        let profile_only = do_export_store_backup(&store, true, false).unwrap();
        assert!(profile_only.profile.is_some());
        assert!(profile_only.chats.is_none());
        assert!(profile_only.messages.is_none());
        assert!(profile_only.contacts.is_none());

        let restore_dir =
            std::env::temp_dir().join(format!("glyph-restore-test-{}", unix_now_ms()));
        let restore_store = Store::open(&restore_dir).unwrap();

        let report = do_import_store_data(&restore_store, backup).unwrap();
        assert!(report.profile_imported);
        assert_eq!(report.chats_imported, 1);
        assert_eq!(report.messages_imported, 1);
        assert_eq!(report.contacts_imported, 1);

        let restored_profile = restore_store.profile().unwrap();
        assert_eq!(restored_profile.display_name, "Original");
        let restored_chats = restore_store.chats().unwrap();
        assert_eq!(restored_chats.len(), 1);

        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&restore_dir);
    }

    #[tokio::test]
    async fn test_deleted_chat_stays_deleted_when_peer_online() {
        let dir = std::env::temp_dir().join(format!("glyph-delete-chat-test-{}", unix_now_ms()));
        let store = Store::open(&dir).unwrap();
        let me = EndpointId([10u8; 32]);
        let peer = EndpointId([20u8; 32]);

        let contact = ContactRecord::new(peer, "Bob".into());
        store.upsert_contact(&contact).unwrap();
        let chat = ChatRecord::direct(me, peer, "Bob".into());
        store.upsert_chat(&chat).unwrap();

        assert_eq!(store.chats().unwrap().len(), 1);

        // Delete the chat
        store.delete_chat(chat.id).unwrap();
        assert_eq!(store.chats().unwrap().len(), 0);

        // Contact presence update (as done by upsert_online)
        let mut contact_updated = store.get_contact(peer).unwrap().unwrap();
        contact_updated.presence = PresenceStatus::Online;
        contact_updated.last_seen_ms = unix_now_ms();
        store.upsert_contact(&contact_updated).unwrap();

        // Chat must stay deleted and not be resurrected
        assert_eq!(store.chats().unwrap().len(), 0);
        assert!(store.get_chat(chat.id).unwrap().is_none());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn test_incoming_message_deduplication() {
        let dir = std::env::temp_dir().join(format!("glyph-dedup-test-{}", unix_now_ms()));
        let store = Store::open(&dir).unwrap();
        let me = EndpointId([10u8; 32]);
        let peer = EndpointId([20u8; 32]);
        let chat = ChatRecord::direct(me, peer, "Bob".into());
        store.upsert_chat(&chat).unwrap();

        let msg_id = MessageId::new();
        let msg = MessageRecord {
            id: msg_id,
            chat_id: chat.id,
            sender: peer,
            body: "Direct P2P hello".into(),
            timestamp_ms: unix_now_ms(),
            status: MessageStatus::Delivered,
            outgoing: false,
            attachments: vec![],
        };
        store.insert_message(&msg).unwrap();

        // Check that find_message detects the existing message so duplicate delivery is ignored
        assert!(store.find_message(msg_id).unwrap().is_some());
        assert_eq!(store.messages(chat.id, 10).unwrap().len(), 1);

        let _ = std::fs::remove_dir_all(&dir);
    }

    async fn wait_for_session_event(
        session: &Session,
        predicate: impl Fn(&AppEvent) -> bool,
    ) -> AppEvent {
        tokio::time::timeout(std::time::Duration::from_secs(10), async {
            loop {
                let event = session.events.recv().await.expect("session event stream closed");
                if predicate(&event) {
                    return event;
                }
            }
        })
        .await
        .expect("timed out waiting for session event")
    }

    async fn wait_for_peer_profile(session: &Session, peer: EndpointId, expected: &Profile) {
        let mut contact_updated = false;
        let mut avatar_ready = expected.avatar_hash.is_none();
        tokio::time::timeout(std::time::Duration::from_secs(10), async {
            while !contact_updated || !avatar_ready {
                let event = session.events.recv().await.expect("session event stream closed");
                match event {
                    AppEvent::Contacts(contacts) => {
                        contact_updated = contacts.iter().any(|c| {
                            c.endpoint_id == peer
                                && c.display_name == expected.display_name
                                && c.bio == expected.bio
                                && c.status == expected.status
                                && c.avatar_hash == expected.avatar_hash
                        });
                    }
                    AppEvent::MediaReady { hash, path }
                        if expected.avatar_hash == Some(BlobHash(hash)) =>
                    {
                        assert!(path.starts_with(&session.data_dir));
                        assert!(path.exists());
                        avatar_ready = true;
                    }
                    _ => {}
                }
            }
        })
        .await
        .expect("peer did not receive the current profile and avatar");
    }

    #[tokio::test]
    async fn test_profile_sync_on_connect_and_edit() {
        let dir = std::env::temp_dir()
            .join(format!("glyph-profile-sync-{}", Identity::generate().endpoint_id()));
        let (alice, bob) = tokio::join!(
            Session::start_with_dir(dir.join("alice"), Some("Alice".into())),
            Session::start_with_dir(dir.join("bob"), Some("Bob".into())),
        );
        let alice = alice.unwrap();
        let bob = bob.unwrap();
        let event = wait_for_session_event(&bob, |ev| matches!(ev, AppEvent::Ready { .. })).await;
        let AppEvent::Ready { ticket, .. } = event else { unreachable!() };
        // Use loopback to keep the peer connection independent of relays and LAN routing.
        let port = ticket
            .addrs
            .iter()
            .filter_map(|addr| addr.parse::<std::net::SocketAddr>().ok())
            .find(|addr| addr.is_ipv4())
            .expect("node has no IPv4 address")
            .port();
        let identity = Identity::load_or_create(&bob.data_dir.join("identity.key")).unwrap();
        let ticket = identity
            .sign_ticket(InviteTicket::unsigned(
                bob.endpoint_id,
                None,
                vec![format!("127.0.0.1:{port}")],
                "Bob".into(),
            ))
            .unwrap();

        // An unavailable contact must not stall an edit or the initial profile exchange.
        bob.store
            .upsert_contact(&ContactRecord::new(
                Identity::generate().endpoint_id(),
                "Unavailable".into(),
            ))
            .unwrap();
        let avatar_path = dir.join("avatar.bin");
        let avatar_before = b"avatar before connection";
        std::fs::write(&avatar_path, avatar_before).unwrap();
        bob.commands()
            .send(AppCommand::UpdateProfile {
                display_name: "Bob before connection".into(),
                bio: "Updated while offline".into(),
                status: "busy".into(),
                avatar_path: Some(avatar_path.clone()),
            })
            .await
            .unwrap();
        let event = wait_for_session_event(&bob, |ev| matches!(ev, AppEvent::Profile(_))).await;
        let AppEvent::Profile(before) = event else { unreachable!() };

        alice.commands().send(AppCommand::AddContact(ticket)).await.unwrap();
        wait_for_peer_profile(&alice, bob.endpoint_id, &before).await;
        wait_for_peer_profile(&bob, alice.endpoint_id, &alice.store.profile().unwrap()).await;
        assert_eq!(
            std::fs::read(media_path(&alice.data_dir, before.avatar_hash.unwrap().0)).unwrap(),
            avatar_before
        );

        let secret = ChatRecord::secret(alice.endpoint_id, bob.endpoint_id, before.display_name);
        alice.store.upsert_chat(&secret).unwrap();
        let group = ChatRecord::group(ChatId::random(), "Team".into(), vec![bob.endpoint_id]);
        alice.store.upsert_chat(&group).unwrap();
        let avatar_after = b"avatar after connection";
        std::fs::write(&avatar_path, avatar_after).unwrap();
        bob.commands()
            .send(AppCommand::UpdateProfile {
                display_name: "Bob after connection".into(),
                bio: "Updated while connected".into(),
                // Visibility is not connectivity: an invisible peer still receives edits.
                status: "offline".into(),
                avatar_path: Some(avatar_path),
            })
            .await
            .unwrap();
        let event = wait_for_session_event(&bob, |ev| matches!(ev, AppEvent::Profile(_))).await;
        let AppEvent::Profile(after) = event else { unreachable!() };
        assert_ne!(before.avatar_hash, after.avatar_hash);
        wait_for_peer_profile(&alice, bob.endpoint_id, &after).await;
        assert_eq!(
            std::fs::read(media_path(&alice.data_dir, after.avatar_hash.unwrap().0)).unwrap(),
            avatar_after
        );
        for id in [ChatId::direct(alice.endpoint_id, bob.endpoint_id), secret.id] {
            assert_eq!(alice.store.get_chat(id).unwrap().unwrap().title, after.display_name);
        }
        assert_eq!(alice.store.get_chat(group.id).unwrap().unwrap().title, "Team");

        alice.store.delete_chat(secret.id).unwrap();
        bob.commands().send(AppCommand::SetPresence(PresenceStatus::Away)).await.unwrap();
        let event = wait_for_session_event(&bob, |ev| matches!(ev, AppEvent::Profile(_))).await;
        let AppEvent::Profile(away) = event else { unreachable!() };
        wait_for_peer_profile(&alice, bob.endpoint_id, &away).await;
        assert!(alice.store.get_chat(secret.id).unwrap().is_none());

        bob.commands().send(AppCommand::SetPresence(PresenceStatus::Offline)).await.unwrap();
        let event = wait_for_session_event(&bob, |ev| matches!(ev, AppEvent::Profile(_))).await;
        let AppEvent::Profile(invisible) = event else { unreachable!() };
        wait_for_peer_profile(&alice, bob.endpoint_id, &invisible).await;
        if alice.store.get_contact(bob.endpoint_id).unwrap().unwrap().presence
            != PresenceStatus::Offline
        {
            wait_for_session_event(&alice, |ev| {
                matches!(ev, AppEvent::Contacts(contacts) if contacts.iter().any(|c| {
                    c.endpoint_id == bob.endpoint_id && c.presence == PresenceStatus::Offline
                }))
            })
            .await;
        }
        // A user who appears offline must still get the other side's next profile update.
        alice
            .commands()
            .send(AppCommand::UpdateProfile {
                display_name: "Alice updated".into(),
                bio: "Still connected".into(),
                status: "online".into(),
                avatar_path: None,
            })
            .await
            .unwrap();
        let event = wait_for_session_event(&alice, |ev| matches!(ev, AppEvent::Profile(_))).await;
        let AppEvent::Profile(updated_alice) = event else { unreachable!() };
        wait_for_peer_profile(&bob, alice.endpoint_id, &updated_alice).await;
        assert!(alice.store.get_chat(secret.id).unwrap().is_none());

        alice.commands().send(AppCommand::Shutdown).await.unwrap();
        bob.commands().send(AppCommand::Shutdown).await.unwrap();
    }

    #[tokio::test]
    async fn test_cloud_chat_server_unavailable_without_sync_server() {
        let dir1 = std::env::temp_dir().join(format!("glyph-session-1-{}", unix_now_ms()));
        let dir2 = std::env::temp_dir().join(format!("glyph-session-2-{}", unix_now_ms()));

        let s1 = Session::start_with_dir(dir1.clone(), Some("Alice".into())).await.unwrap();
        let s2 = Session::start_with_dir(dir2.clone(), Some("Bob".into())).await.unwrap();

        let mut ticket2 = None;
        while let Ok(ev) = s2.events.recv().await {
            if let AppEvent::Ready { ticket, .. } = ev {
                ticket2 = Some(ticket);
                break;
            }
        }
        let ticket2 = ticket2.expect("bob ready");

        while let Ok(ev) = s1.events.recv().await {
            if let AppEvent::Ready { .. } = ev {
                break;
            }
        }

        s1.commands().send(AppCommand::AddContact(ticket2)).await.unwrap();

        let timeout = std::time::Duration::from_secs(25);
        let start = std::time::Instant::now();
        let mut s1_saw_s2_online = false;
        let mut s2_saw_s1_online = false;
        let mut chat_id = None;

        while start.elapsed() < timeout
            && (!s1_saw_s2_online || !s2_saw_s1_online || chat_id.is_none())
        {
            tokio::select! {
                ev = s1.events.recv() => {
                    match ev {
                        Ok(AppEvent::PeerOnline { endpoint_id, .. }) if endpoint_id == s2.endpoint_id => {
                            s1_saw_s2_online = true;
                        }
                        Ok(AppEvent::ChatOpened(cid)) => {
                            chat_id = Some(cid);
                        }
                        _ => {}
                    }
                }
                ev = s2.events.recv() => {
                    if let Ok(AppEvent::PeerOnline { endpoint_id, .. }) = ev
                        && endpoint_id == s1.endpoint_id {
                            s2_saw_s1_online = true;
                        }
                }
                _ = tokio::time::sleep(std::time::Duration::from_millis(50)) => {}
            }
        }

        println!("s1 saw s2 online: {s1_saw_s2_online}, s2 saw s1 online: {s2_saw_s1_online}");
        let chat_id = chat_id.expect("chat opened on s1");

        s1.commands()
            .send(AppCommand::SendText { chat_id, body: "Hello Bob".into() })
            .await
            .unwrap();

        let mut s1_got_server_unavailable_error = false;
        let mut s1_got_delivery_failed = false;
        let mut bob_received = false;
        let start = std::time::Instant::now();
        while start.elapsed() < std::time::Duration::from_secs(2) {
            tokio::select! {
                ev = s1.events.recv() => {
                    match ev {
                        Ok(AppEvent::Error(err)) if err.contains("Сервер синхронизации недоступен") => {
                            s1_got_server_unavailable_error = true;
                        }
                        Ok(AppEvent::MessageDeliveryFailed { chat_id: failed_cid, .. }) if failed_cid == chat_id => {
                            s1_got_delivery_failed = true;
                        }
                        _ => {}
                    }
                }
                ev = s2.events.recv() => {
                    if let Ok(AppEvent::IncomingMessage { message, .. }) = ev
                        && message.body == "Hello Bob" {
                            bob_received = true;
                        }
                }
                _ = tokio::time::sleep(std::time::Duration::from_millis(50)) => {}
            }
        }

        assert!(s1_got_server_unavailable_error, "Alice should receive ServerUnavailable error");
        assert!(s1_got_delivery_failed, "Alice should receive MessageDeliveryFailed");
        assert!(!bob_received, "Bob must not receive message when server is unavailable");

        let _ = s1.commands().send(AppCommand::Shutdown).await;
        let _ = s2.commands().send(AppCommand::Shutdown).await;
        let _ = std::fs::remove_dir_all(&dir1);
        let _ = std::fs::remove_dir_all(&dir2);
    }

    #[tokio::test]
    async fn test_p2p_secret_chat_communication() {
        let dir1 = std::env::temp_dir().join(format!("glyph-secret-1-{}", unix_now_ms()));
        let dir2 = std::env::temp_dir().join(format!("glyph-secret-2-{}", unix_now_ms()));

        let (mut id1, mut id2) = (Identity::generate(), Identity::generate());
        // Specifically ensure s1 > s2 to test the tie-breaking bug where initiator ID is greater than peer ID
        if id1.endpoint_id().0 <= id2.endpoint_id().0 {
            std::mem::swap(&mut id1, &mut id2);
        }
        std::fs::create_dir_all(&dir1).unwrap();
        std::fs::create_dir_all(&dir2).unwrap();
        id1.save(&dir1.join("identity.key")).unwrap();
        id2.save(&dir2.join("identity.key")).unwrap();

        let s1 = Session::start_with_dir(dir1.clone(), Some("Alice".into())).await.unwrap();
        let s2 = Session::start_with_dir(dir2.clone(), Some("Bob".into())).await.unwrap();

        assert!(s1.endpoint_id.0 > s2.endpoint_id.0, "s1 must be greater than s2");

        let mut ticket2 = None;
        while let Ok(ev) = s2.events.recv().await {
            if let AppEvent::Ready { ticket, .. } = ev {
                ticket2 = Some(ticket);
                break;
            }
        }
        let ticket2 = ticket2.expect("bob ready");

        while let Ok(ev) = s1.events.recv().await {
            if let AppEvent::Ready { .. } = ev {
                break;
            }
        }

        s1.commands().send(AppCommand::AddContact(ticket2)).await.unwrap();

        let timeout = std::time::Duration::from_secs(15);
        let start = std::time::Instant::now();
        let mut s1_saw_s2_online = false;
        let mut s2_saw_s1_online = false;

        while start.elapsed() < timeout && (!s1_saw_s2_online || !s2_saw_s1_online) {
            tokio::select! {
                ev = s1.events.recv() => {
                    if let Ok(AppEvent::PeerOnline { endpoint_id, .. }) = ev
                        && endpoint_id == s2.endpoint_id {
                            s1_saw_s2_online = true;
                        }
                }
                ev = s2.events.recv() => {
                    if let Ok(AppEvent::PeerOnline { endpoint_id, .. }) = ev
                        && endpoint_id == s1.endpoint_id {
                            s2_saw_s1_online = true;
                        }
                }
                _ = tokio::time::sleep(std::time::Duration::from_millis(50)) => {}
            }
        }

        assert!(s1_saw_s2_online);
        assert!(s2_saw_s1_online);

        // Start secret chat from Alice (who has endpoint_id > Bob's endpoint_id)
        s1.commands().send(AppCommand::StartSecretChat { peer: s2.endpoint_id }).await.unwrap();

        let mut secret_chat_id = None;
        let start = std::time::Instant::now();
        while start.elapsed() < timeout && secret_chat_id.is_none() {
            if let Ok(AppEvent::ChatOpened(cid)) = s1.events.recv().await {
                secret_chat_id = Some(cid);
            }
        }
        let secret_chat_id = secret_chat_id.expect("secret chat opened on s1");

        // Send a message from s1
        s1.commands()
            .send(AppCommand::SendText { chat_id: secret_chat_id, body: "Secret P2P msg".into() })
            .await
            .unwrap();

        let mut received = false;
        let mut delivery_failed = false;
        let start = std::time::Instant::now();
        while start.elapsed() < timeout && !received && !delivery_failed {
            tokio::select! {
                ev = s1.events.recv() => {
                    match ev {
                        Ok(AppEvent::MessageDeliveryFailed { .. }) => {
                            delivery_failed = true;
                        }
                        Ok(AppEvent::Error(err)) => {
                            println!("s1 error: {err}");
                        }
                        _ => {}
                    }
                }
                ev = s2.events.recv() => {
                    match ev {
                        Ok(AppEvent::IncomingMessage { message, .. }) => {
                            if message.body == "Secret P2P msg" {
                                received = true;
                            }
                        }
                        Ok(AppEvent::Error(err)) => {
                            println!("s2 error: {err}");
                        }
                        _ => {}
                    }
                }
                _ = tokio::time::sleep(std::time::Duration::from_millis(50)) => {}
            }
        }

        assert!(!delivery_failed, "Delivery failed!");
        assert!(received, "Bob did not receive secret message!");

        // Now Bob replies back to Alice in the same secret chat
        s2.commands()
            .send(AppCommand::SendText {
                chat_id: secret_chat_id,
                body: "Secret reply from Bob".into(),
            })
            .await
            .unwrap();

        let mut reply_received = false;
        let start = std::time::Instant::now();
        while start.elapsed() < timeout && !reply_received {
            tokio::select! {
                ev = s1.events.recv() => {
                    if let Ok(AppEvent::IncomingMessage { message, .. }) = ev
                        && message.body == "Secret reply from Bob" {
                            reply_received = true;
                        }
                }
                _ = tokio::time::sleep(std::time::Duration::from_millis(50)) => {}
            }
        }

        assert!(reply_received, "Alice did not receive Bob's reply!");

        let _ = s1.commands().send(AppCommand::Shutdown).await;
        let _ = s2.commands().send(AppCommand::Shutdown).await;
        let _ = std::fs::remove_dir_all(&dir1);
        let _ = std::fs::remove_dir_all(&dir2);
    }

    #[tokio::test]
    async fn test_session_concurrent_lock_fails_with_is_already_running() {
        let dir =
            std::env::temp_dir().join(format!("glyph-test-lock-{}", glyph_protocol::unix_now_ms()));
        let s1 = Session::start_with_dir(dir.clone(), Some("User1".into())).await;
        assert!(s1.is_ok(), "First session should start cleanly");

        // Attempting to start a second session in the same directory should fail with is_already_running
        let s2 = Session::start_with_dir(dir.clone(), Some("User2".into())).await;
        assert!(s2.is_err(), "Second session should fail because DB is locked");
        let err = s2.err().unwrap();
        assert!(
            err.is_already_running(),
            "Error should be recognized as already running / database open, got: {err:?}"
        );

        let s1 = s1.unwrap();
        let _ = s1.commands().send(AppCommand::Shutdown).await;
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn test_p2p_voice_call_flow() {
        let dir1 = std::env::temp_dir().join(format!("glyph-call-test-1-{}", unix_now_ms()));
        let dir2 = std::env::temp_dir().join(format!("glyph-call-test-2-{}", unix_now_ms()));

        let s1 = Session::start_with_dir(dir1.clone(), Some("Alice".into())).await.unwrap();
        let s2 = Session::start_with_dir(dir2.clone(), Some("Bob".into())).await.unwrap();

        let mut ticket2 = None;
        while let Ok(ev) = s2.events.recv().await {
            if let AppEvent::Ready { ticket, .. } = ev {
                ticket2 = Some(ticket);
                break;
            }
        }
        let ticket2 = ticket2.expect("bob ready");

        while let Ok(ev) = s1.events.recv().await {
            if let AppEvent::Ready { .. } = ev {
                break;
            }
        }

        s1.commands().send(AppCommand::AddContact(ticket2)).await.unwrap();

        let timeout = std::time::Duration::from_secs(25);
        let start = std::time::Instant::now();
        let mut s1_saw_s2_online = false;
        let mut s2_saw_s1_online = false;
        let mut chat_id = None;

        while start.elapsed() < timeout
            && (!s1_saw_s2_online || !s2_saw_s1_online || chat_id.is_none())
        {
            tokio::select! {
                ev = s1.events.recv() => {
                    match ev {
                        Ok(AppEvent::PeerOnline { endpoint_id, .. }) if endpoint_id == s2.endpoint_id => {
                            s1_saw_s2_online = true;
                        }
                        Ok(AppEvent::ChatOpened(cid)) => {
                            chat_id = Some(cid);
                        }
                        _ => {}
                    }
                }
                ev = s2.events.recv() => {
                    if let Ok(AppEvent::PeerOnline { endpoint_id, .. }) = ev
                        && endpoint_id == s1.endpoint_id {
                            s2_saw_s1_online = true;
                        }
                }
                _ = tokio::time::sleep(std::time::Duration::from_millis(50)) => {}
            }
        }

        assert!(s1_saw_s2_online);
        assert!(s2_saw_s1_online);
        let chat_id = chat_id.expect("chat opened on s1");

        // 1. Alice starts an audio call to Bob
        s1.commands().send(AppCommand::StartCall { chat_id, video: false }).await.unwrap();

        // 2. Wait for Alice to enter Outgoing, and Bob to enter Incoming
        let mut alice_outgoing = false;
        let mut bob_incoming = false;
        let start = std::time::Instant::now();

        while start.elapsed() < timeout && (!alice_outgoing || !bob_incoming) {
            tokio::select! {
                ev = s1.events.recv() => {
                    if let Ok(AppEvent::Call(CallPhase::Outgoing { .. })) = ev {
                        alice_outgoing = true;
                    }
                }
                ev = s2.events.recv() => {
                    if let Ok(AppEvent::Call(CallPhase::Incoming { .. })) = ev {
                        bob_incoming = true;
                    }
                }
                _ = tokio::time::sleep(std::time::Duration::from_millis(50)) => {}
            }
        }

        assert!(alice_outgoing, "Alice must be in Outgoing call phase");
        assert!(bob_incoming, "Bob must receive Incoming call phase");

        // 3. Bob accepts the call
        s2.commands().send(AppCommand::AcceptCall).await.unwrap();

        // 4. Both Alice and Bob must become Active
        let mut alice_active = false;
        let mut bob_active = false;
        let start = std::time::Instant::now();

        while start.elapsed() < timeout && (!alice_active || !bob_active) {
            tokio::select! {
                ev = s1.events.recv() => {
                    if let Ok(AppEvent::Call(CallPhase::Active { .. })) = ev {
                        alice_active = true;
                    }
                }
                ev = s2.events.recv() => {
                    if let Ok(AppEvent::Call(CallPhase::Active { .. })) = ev {
                        bob_active = true;
                    }
                }
                _ = tokio::time::sleep(std::time::Duration::from_millis(50)) => {}
            }
        }

        assert!(alice_active, "Alice must become Active after Bob accepts");
        assert!(bob_active, "Bob must become Active after accepting");

        // 5. Alice mutes her microphone
        s1.commands().send(AppCommand::MuteCall { muted: true }).await.unwrap();
        let mut alice_muted = false;
        let start = std::time::Instant::now();
        while start.elapsed() < timeout && !alice_muted {
            if let Ok(AppEvent::Call(CallPhase::Active { muted: true, .. })) =
                s1.events.recv().await
            {
                alice_muted = true;
            }
        }
        assert!(alice_muted, "Alice's active call must reflect muted state");

        // 6. Bob hangs up the call
        s2.commands().send(AppCommand::HangupCall).await.unwrap();

        // 7. Both must transition to Idle
        let mut alice_idle = false;
        let mut bob_idle = false;
        let start = std::time::Instant::now();

        while start.elapsed() < timeout && (!alice_idle || !bob_idle) {
            tokio::select! {
                ev = s1.events.recv() => {
                    if let Ok(AppEvent::Call(CallPhase::Idle)) = ev {
                        alice_idle = true;
                    }
                }
                ev = s2.events.recv() => {
                    if let Ok(AppEvent::Call(CallPhase::Idle)) = ev {
                        bob_idle = true;
                    }
                }
                _ = tokio::time::sleep(std::time::Duration::from_millis(50)) => {}
            }
        }

        assert!(alice_idle, "Alice must return to Idle after hangup");
        assert!(bob_idle, "Bob must return to Idle after hangup");

        let _ = s1.commands().send(AppCommand::Shutdown).await;
        let _ = s2.commands().send(AppCommand::Shutdown).await;
        let _ = std::fs::remove_dir_all(&dir1);
        let _ = std::fs::remove_dir_all(&dir2);
    }
}
