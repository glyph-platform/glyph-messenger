//! Identity application adapter for the headless session.

use super::*;

pub(super) struct IdentityContext {
    pub(super) signer: Identity,
    pub(super) profile: Profile,
}

pub(super) async fn add_contact(state: &mut RunState, ticket: InviteTicket) -> Result<ChatId> {
    glyph_crypto::verify_ticket(&ticket)?;
    let mut contact = ContactRecord::new(ticket.endpoint_id, ticket.display_name.clone());
    contact.relay_url = ticket.relay_url.clone();
    contact.addrs = ticket.addrs.clone();
    state.store.upsert_contact(&contact)?;
    let chat = ChatRecord::direct(
        state.identity.signer.endpoint_id(),
        ticket.endpoint_id,
        ticket.display_name.clone(),
    );
    state.store.upsert_chat(&chat)?;
    state.delivery.node.update_peer_addr(
        ticket.endpoint_id,
        ticket.relay_url.clone(),
        ticket.addrs.clone(),
    );
    let _ = state.delivery.node.connect_ticket(ticket).await;
    Ok(chat.id)
}

pub(super) fn upsert_online(state: &RunState, id: EndpointId, name: String) {
    if !matches!(state.store.is_deleted_contact(id), Ok(false)) {
        return;
    }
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

pub(super) async fn send_own_profile(state: &mut RunState, peer: Option<EndpointId>) -> Result<()> {
    let payload = Payload::Profile {
        display_name: state.identity.profile.display_name.clone(),
        avatar_hash: state.identity.profile.avatar_hash,
        bio: state.identity.profile.bio.clone(),
        status: state.identity.profile.status.clone(),
    };
    let (_, packed) = state.identity.signer.sign_envelope(payload)?;
    if let Some(peer) = peer {
        state.delivery.send_direct(peer, packed).await?;
        let presence = match state.identity.profile.status.trim().to_lowercase().as_str() {
            "занят" | "busy" => PresenceStatus::Busy,
            "не в сети" | "offline" => PresenceStatus::Offline,
            "отошёл" | "отошел" | "away" => PresenceStatus::Away,
            _ => PresenceStatus::Online,
        };
        let (_, packed) = state
            .identity
            .signer
            .sign_envelope(Payload::Presence { status: presence, chat_id: None })?;
        state.delivery.send_direct(peer, packed).await?;
    }
    Ok(())
}

pub(super) async fn broadcast_own_profile(state: &mut RunState) {
    // Offline contacts receive the latest persisted profile when they reconnect.
    // Do not block the session on dialing each unavailable contact during an edit.
    let peers: Vec<_> = state
        .store
        .contacts()
        .unwrap_or_default()
        .into_iter()
        .map(|c| c.endpoint_id)
        .filter(|peer| state.delivery.connected_peers.contains(peer))
        .collect();
    for peer in peers {
        if let Err(err) = send_own_profile(state, Some(peer)).await {
            warn!(%peer, %err, "Failed to send updated profile");
        }
    }
}

pub(super) async fn update_profile(
    state: &mut RunState,
    display_name: String,
    bio: String,
    status: String,
    avatar_path: Option<PathBuf>,
) -> Result<()> {
    let mut avatar_hash = state.identity.profile.avatar_hash;
    if let Some(path) = avatar_path {
        let hash = state.delivery.put_blob_file(path.clone()).await?;
        avatar_hash = Some(BlobHash(hash));
        let dest = media_path(&state.attachments.data_dir, hash);
        if let Some(parent) = dest.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if dest != path {
            let _ = std::fs::copy(&path, &dest);
        }
        let _ = state.app_tx.send(AppEvent::MediaReady { hash, path: dest.clone() }).await;
        if state.delivery.sync_client.server_endpoint_id().is_some() {
            let sync = state.delivery.sync_client.clone();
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
    state.identity.profile.display_name = display_name;
    state.identity.profile.bio = bio;
    state.identity.profile.status = status;
    state.identity.profile.avatar_hash = avatar_hash;
    state.store.set_profile(&state.identity.profile)?;
    broadcast_own_profile(state).await;
    Ok(())
}
