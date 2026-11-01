//! Calls application adapter for the headless session.

use super::*;

pub(super) struct CallsContext {
    pub(super) default_muted: bool,
    pub(super) default_camera_off: bool,
    pub(super) initially_muted: bool,
    pub(super) phase: CallPhase,
    pub(super) participants: Vec<EndpointId>,
    pub(super) shared_media: SharedMediaPhase,
    pub(super) current_media: Option<glyph_protocol::CallMediaSync>,
}

async fn initialize_call_devices(state: &mut RunState, media: CallMedia) -> Result<()> {
    state.calls.initially_muted = state.calls.default_muted;
    state.delivery.mute_call(state.calls.initially_muted).await?;
    state
        .delivery
        .node
        .set_camera_enabled(media == CallMedia::AudioVideo && !state.calls.default_camera_off)
        .await?;
    Ok(())
}

pub(super) async fn start_call(state: &mut RunState, chat_id: ChatId, video: bool) -> Result<()> {
    if !matches!(state.calls.phase, CallPhase::Idle) {
        return Err(CoreError::Other("already in a call".into()));
    }
    let chat =
        state.store.get_chat(chat_id)?.ok_or_else(|| CoreError::Other("unknown chat".into()))?;
    let me = state.identity.signer.endpoint_id();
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
    initialize_call_devices(state, media).await?;
    for member in peers {
        let _ = state.delivery.prepare_call(member, media).await;
    }
    send_call_control(state, &chat, Payload::CallInvite { call_id, chat_id, media }).await?;
    state.calls.participants = vec![me];
    state
        .calls
        .phase
        .ring(call_id, chat_id, peer, media, false)
        .map_err(|_| CoreError::Other("already in a call".into()))?;
    let _ = state.app_tx.send(AppEvent::Call(state.calls.phase.clone())).await;
    Ok(())
}

pub(super) async fn control_call_media(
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
    let (call_id, chat_id, peer_for_session) = match &state.calls.phase {
        CallPhase::Active { call_id, chat_id, .. } => (*call_id, *chat_id, None),
        _ => match &state.calls.shared_media {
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
        state.calls.shared_media.playlist().to_vec()
    } else {
        state
            .calls
            .current_media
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
        playlist = state.calls.shared_media.playlist().to_vec();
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
        && let SharedMediaPhase::Active { session_id, chat_id, .. } = state.calls.shared_media
    {
        state.calls.shared_media =
            SharedMediaPhase::Active { session_id, chat_id, peer, playlist, playlist_index };
        let _ = state.app_tx.send(AppEvent::SharedMedia(state.calls.shared_media.clone())).await;
    }
    state.calls.current_media = Some(sync.clone());
    let _ = state
        .app_tx
        .send(AppEvent::CallMediaSync { sender: state.identity.signer.endpoint_id(), sync })
        .await;
    Ok(())
}

pub(super) async fn invite_shared_media(
    state: &mut RunState,
    chat_id: ChatId,
    playlist: Vec<SharedMediaTrack>,
    playlist_index: u32,
) -> Result<()> {
    if !state.calls.phase.is_idle() || !state.calls.shared_media.is_idle() {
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
    state.calls.shared_media =
        SharedMediaPhase::Outgoing { session_id, chat_id, peer, playlist, playlist_index };
    let _ = state.app_tx.send(AppEvent::SharedMedia(state.calls.shared_media.clone())).await;
    Ok(())
}

pub(super) async fn respond_shared_media_invite(
    state: &mut RunState,
    accepted: bool,
) -> Result<()> {
    let SharedMediaPhase::Incoming { session_id, chat_id, .. } = state.calls.shared_media.clone()
    else {
        return Err(CoreError::Other("нет входящего приглашения слушать вместе".into()));
    };
    let chat =
        state.store.get_chat(chat_id)?.ok_or_else(|| CoreError::Other("чат не найден".into()))?;
    send_call_control(state, &chat, Payload::SharedMediaInviteResponse { session_id, accepted })
        .await?;
    state
        .calls
        .shared_media
        .respond(accepted)
        .map_err(|_| CoreError::Other("нет входящего приглашения слушать вместе".into()))?;
    let _ = state.app_tx.send(AppEvent::SharedMedia(state.calls.shared_media.clone())).await;
    Ok(())
}

pub(super) async fn end_shared_media_session(state: &mut RunState) -> Result<()> {
    match state.calls.shared_media.clone() {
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
            state.calls.shared_media = SharedMediaPhase::Idle;
            state.calls.current_media = None;
            let _ = state.app_tx.send(AppEvent::SharedMedia(SharedMediaPhase::Idle)).await;
        }
    }
    Ok(())
}

pub(super) async fn receive_shared_media_invite(
    state: &mut RunState,
    sender: EndpointId,
    session_id: CallId,
    chat_id: ChatId,
    playlist: Vec<SharedMediaTrack>,
    playlist_index: u32,
) {
    if let Err(err) = ensure_incoming_chat(state, sender, chat_id, false) {
        warn!(%err, "persist call chat");
        return;
    }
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
        &state.calls.shared_media,
        SharedMediaPhase::Incoming { session_id: active_id, peer, .. }
            if *active_id == session_id && *peer == sender
    ) {
        return;
    }
    if !state.calls.phase.is_idle()
        || !state.calls.shared_media.is_idle()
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
    state.calls.shared_media =
        SharedMediaPhase::Incoming { session_id, chat_id, peer: sender, playlist, playlist_index };
    let _ = state.app_tx.send(AppEvent::SharedMedia(state.calls.shared_media.clone())).await;
}

pub(super) async fn receive_shared_media_invite_response(
    state: &mut RunState,
    sender: EndpointId,
    session_id: CallId,
    accepted: bool,
) {
    if !state.calls.shared_media.receive_response(sender, session_id, accepted) {
        return;
    }
    let _ = state.app_tx.send(AppEvent::SharedMedia(state.calls.shared_media.clone())).await;
    if accepted {
        let playlist = state.calls.shared_media.playlist().to_vec();
        let playlist_index = state.calls.shared_media.playlist_index().unwrap_or_default();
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
    }
}

pub(super) async fn receive_shared_media_end(
    state: &mut RunState,
    sender: EndpointId,
    session_id: CallId,
) {
    if state.calls.shared_media.session_id() != Some(session_id)
        || state.calls.shared_media.peer() != Some(sender)
    {
        return;
    }
    state.calls.shared_media = SharedMediaPhase::Idle;
    state.calls.current_media = None;
    let _ = state.app_tx.send(AppEvent::SharedMedia(SharedMediaPhase::Idle)).await;
}

pub(super) fn shared_playlist(state: &RunState, chat_id: ChatId) -> Vec<SharedMediaTrack> {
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
                    && media_path(&state.attachments.data_dir, attachment.blob_hash.0).exists()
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

pub(super) async fn auto_start_call_playlist(state: &mut RunState, chat_id: ChatId) {
    if state
        .calls
        .current_media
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

pub(super) async fn send_call_control(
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

pub(super) async fn receive_call_invite(
    state: &mut RunState,
    sender: EndpointId,
    call_id: CallId,
    chat_id: ChatId,
    media: CallMedia,
) {
    if !matches!(state.calls.phase, CallPhase::Idle) {
        return;
    }
    if let Err(err) = ensure_incoming_chat(state, sender, chat_id, false) {
        warn!(%err, "persist call chat");
        return;
    }
    if let Err(err) = initialize_call_devices(state, media).await {
        warn!(%err, "initialize incoming call devices");
        return;
    }
    state.calls.participants = vec![sender];
    if let Ok(Some(chat)) = state.store.get_chat(chat_id) {
        let me = state.identity.signer.endpoint_id();
        let peers = if chat.kind == ChatKind::Group {
            chat.members.into_iter().filter(|member| *member != me).collect::<Vec<_>>()
        } else {
            vec![sender]
        };
        for peer in peers {
            let _ = state.delivery.prepare_call(peer, media).await;
        }
    }
    if state.calls.phase.ring(call_id, chat_id, sender, media, true).is_err() {
        return;
    }
    let _ = state.app_tx.send(AppEvent::Call(state.calls.phase.clone())).await;
}

pub(super) async fn receive_call_accept(state: &mut RunState, sender: EndpointId, call_id: CallId) {
    if !call_matches(&state.calls.phase, call_id) {
        return;
    }
    let was_outgoing = matches!(state.calls.phase, CallPhase::Outgoing { .. });
    let me = state.identity.signer.endpoint_id();
    if !state.calls.participants.contains(&sender) {
        state.calls.participants.push(sender);
    }

    match state.calls.phase.clone() {
        CallPhase::Outgoing { .. } => {
            let participants = state
                .calls
                .participants
                .iter()
                .copied()
                .filter(|participant| *participant != me)
                .collect::<Vec<_>>();
            if state
                .calls
                .phase
                .activate_with_mute(participants, state.calls.initially_muted)
                .is_err()
            {
                return;
            }
            let _ = state.app_tx.send(AppEvent::Call(state.calls.phase.clone())).await;
        }
        CallPhase::Active { call_id, chat_id, peer, mut participants, media, muted } => {
            if !participants.contains(&sender) {
                participants.push(sender);
            }
            state.calls.phase =
                CallPhase::Active { call_id, chat_id, peer, participants, media, muted };
            let _ = state.app_tx.send(AppEvent::Call(state.calls.phase.clone())).await;
        }
        CallPhase::Incoming { .. } | CallPhase::Idle => {}
    }

    let is_accepted = matches!(state.calls.phase, CallPhase::Active { .. });
    if is_accepted && me.0 < sender.0 {
        let media = state.calls.phase.media().unwrap_or(CallMedia::Audio);
        let _ = state.delivery.prepare_call(sender, media).await;
        let _ = state.delivery.dial_call(sender, media).await;
    }
    if was_outgoing && let CallPhase::Active { chat_id, .. } = state.calls.phase {
        auto_start_call_playlist(state, chat_id).await;
    }
}

pub(super) async fn receive_call_media_sync(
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
    let in_call = call_matches(&state.calls.phase, sync.call_id)
        && (state.calls.phase.peer() == Some(sender)
            || state.calls.phase.participants().contains(&sender));
    let in_shared_session = matches!(
        &state.calls.shared_media,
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
            state.calls.shared_media.clone()
    {
        state.calls.shared_media = SharedMediaPhase::Active {
            session_id,
            chat_id,
            peer,
            playlist: sync.playlist.clone(),
            playlist_index: sync.playlist_index,
        };
        let _ = state.app_tx.send(AppEvent::SharedMedia(state.calls.shared_media.clone())).await;
    }
    state.calls.current_media = Some(sync.clone());
    let _ = state.app_tx.send(AppEvent::CallMediaSync { sender, sync }).await;
}

pub(super) async fn receive_call_reject(
    state: &mut RunState,
    sender: EndpointId,
    call_id: CallId,
    reason: String,
) {
    if !call_matches(&state.calls.phase, call_id) {
        return;
    }
    let is_group = state
        .calls
        .phase
        .chat_id()
        .and_then(|chat_id| state.store.get_chat(chat_id).ok().flatten())
        .is_some_and(|chat| chat.kind == ChatKind::Group);
    if is_group {
        return;
    }
    if let CallPhase::Outgoing { peer, .. } = state.calls.phase
        && peer == sender
    {
        state.calls.phase = CallPhase::Idle;
        state.calls.participants.clear();
        state.calls.current_media = None;
        let _ = state.delivery.hangup_call().await;
        let _ = state.app_tx.send(AppEvent::Call(CallPhase::Idle)).await;
        let _ = state.app_tx.send(AppEvent::Error(format!("call declined: {reason}"))).await;
    }
}

pub(super) async fn receive_call_hangup(state: &mut RunState, sender: EndpointId, call_id: CallId) {
    if !call_matches(&state.calls.phase, call_id) {
        return;
    }
    let chat_id = state.calls.phase.chat_id().unwrap();
    let is_group = state
        .store
        .get_chat(chat_id)
        .ok()
        .flatten()
        .is_some_and(|chat| chat.kind == ChatKind::Group);
    if is_group {
        state.calls.participants.retain(|participant| *participant != sender);
        let _ = state.delivery.hangup_peer(sender).await;
        if state.calls.phase.participant_left(sender) && state.calls.phase.is_idle() {
            state.calls.participants.clear();
            state.calls.current_media = None;
            let _ = state.delivery.hangup_call().await;
        }
    } else {
        state.calls.phase = CallPhase::Idle;
        state.calls.participants.clear();
        state.calls.current_media = None;
        let _ = state.delivery.hangup_call().await;
    }
    let _ = state.app_tx.send(AppEvent::Call(state.calls.phase.clone())).await;
}

pub(super) async fn accept_call(state: &mut RunState) -> Result<()> {
    let CallPhase::Incoming { call_id, chat_id, peer, media } = state.calls.phase else {
        return Err(CoreError::Other("no incoming call".into()));
    };
    ensure_incoming_chat(state, peer, chat_id, false)?;
    let chat =
        state.store.get_chat(chat_id)?.ok_or_else(|| CoreError::Other("unknown chat".into()))?;
    let me = state.identity.signer.endpoint_id();
    let mut peers = state.calls.participants.clone();
    if !peers.contains(&peer) {
        peers.push(peer);
    }
    for member in chat.members.iter().copied().filter(|member| *member != me) {
        let _ = state.delivery.prepare_call(member, media).await;
    }
    if !peers.contains(&me) {
        peers.push(me);
    }
    send_call_control(state, &chat, Payload::CallAccept { call_id }).await?;
    for member in peers.iter().copied().filter(|member| *member != me && me.0 < member.0) {
        let _ = state.delivery.dial_call(member, media).await;
    }
    state.calls.participants = peers.clone();
    let participants = peers.into_iter().filter(|member| *member != me).collect();
    state
        .calls
        .phase
        .activate_with_mute(participants, state.calls.initially_muted)
        .map_err(|_| CoreError::Other("no incoming call".into()))?;
    let _ = state.app_tx.send(AppEvent::Call(state.calls.phase.clone())).await;
    Ok(())
}

pub(super) async fn reject_call(state: &mut RunState) -> Result<()> {
    let CallPhase::Incoming { call_id, chat_id, peer, .. } = state.calls.phase else {
        return Err(CoreError::Other("no incoming call".into()));
    };
    ensure_incoming_chat(state, peer, chat_id, false)?;
    if let Ok(Some(chat)) = state.store.get_chat(chat_id) {
        let _ =
            send_call_control(state, &chat, Payload::CallReject { call_id, reason: "busy".into() })
                .await;
    }
    state.calls.participants.clear();
    state.calls.phase = CallPhase::Idle;
    state.calls.current_media = None;
    let _ = state.app_tx.send(AppEvent::Call(CallPhase::Idle)).await;
    Ok(())
}

pub(super) async fn hangup_call(state: &mut RunState) -> Result<()> {
    if matches!(state.calls.phase, CallPhase::Incoming { .. }) {
        return reject_call(state).await;
    }
    let (call_id, chat_id) = match state.calls.phase {
        CallPhase::Outgoing { call_id, chat_id, .. }
        | CallPhase::Active { call_id, chat_id, .. } => (call_id, chat_id),
        _ => {
            state.calls.phase = CallPhase::Idle;
            let _ = state.app_tx.send(AppEvent::Call(CallPhase::Idle)).await;
            return Ok(());
        }
    };
    if let Ok(Some(chat)) = state.store.get_chat(chat_id) {
        let _ = send_call_control(state, &chat, Payload::CallHangup { call_id }).await;
    }
    let _ = state.delivery.hangup_call().await;
    state.calls.participants.clear();
    state.calls.current_media = None;
    state.calls.phase = CallPhase::Idle;
    let _ = state.app_tx.send(AppEvent::Call(CallPhase::Idle)).await;
    Ok(())
}

pub(super) fn call_matches(phase: &CallPhase, call_id: CallId) -> bool {
    match phase {
        CallPhase::Outgoing { call_id: id, .. }
        | CallPhase::Incoming { call_id: id, .. }
        | CallPhase::Active { call_id: id, .. } => *id == call_id,
        CallPhase::Idle => false,
    }
}
