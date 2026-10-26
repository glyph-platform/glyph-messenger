//! Attachments application adapter for the headless session.

use super::*;

pub(super) struct AttachmentContext {
    pub(super) data_dir: PathBuf,
}

pub(super) async fn send_media(state: &mut RunState, chat_id: ChatId, path: PathBuf) -> Result<()> {
    let chat =
        state.store.get_chat(chat_id)?.ok_or_else(|| CoreError::Other("unknown chat".into()))?;
    let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
    let hash = state.delivery.put_blob_file(path.clone()).await?;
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
    let (env, _) = state.identity.signer.sign_envelope(payload)?;
    let msg = MessageRecord {
        id: message_id,
        chat_id,
        sender: state.identity.signer.endpoint_id(),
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

pub fn downloads_glyph_dir() -> PathBuf {
    dirs::download_dir()
        .or_else(|| dirs::home_dir().map(|h| h.join("Downloads")))
        .unwrap_or_else(|| PathBuf::from("Downloads"))
        .join("Glyph")
}

pub fn is_image_attachment(name: Option<&str>, mime: Option<&str>) -> bool {
    glyph_domain::attachments::is_image_attachment(name, mime)
}

pub fn image_dest_path(hash: [u8; 32], name: Option<&str>, mime: Option<&str>) -> PathBuf {
    let dir = downloads_glyph_dir();
    let _ = std::fs::create_dir_all(&dir);
    image_dest_path_in(&dir, hash, name, mime)
}

pub(super) fn image_dest_path_in(
    dir: &Path,
    hash: [u8; 32],
    name: Option<&str>,
    mime: Option<&str>,
) -> PathBuf {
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

pub(super) async fn fetch_media(
    state: &RunState,
    hash: BlobHash,
    from: EndpointId,
    name: Option<&str>,
    mime: Option<&str>,
) {
    let dest = if is_image_attachment(name, mime) {
        image_dest_path(hash.0, name, mime)
    } else {
        media_path(&state.attachments.data_dir, hash.0)
    };
    fetch_media_to(state, hash, from, dest).await;
}

pub(super) async fn fetch_media_to(
    state: &RunState,
    hash: BlobHash,
    from: EndpointId,
    dest: PathBuf,
) {
    if dest.exists() {
        let _ = state.app_tx.send(AppEvent::MediaReady { hash: hash.0, path: dest }).await;
        return;
    }
    let fallback = state.delivery.sync_client.server_endpoint_id();
    let _ = state.delivery.fetch_blob(hash.0, from, fallback, dest.clone()).await;

    let sync = state.delivery.sync_client.clone();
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

pub(super) fn media_path(data_dir: &Path, hash: [u8; 32]) -> PathBuf {
    let hex: String = hash.iter().map(|b| format!("{b:02x}")).collect();
    data_dir.join("media").join(hex)
}

pub(super) fn mime_from_path(path: &Path) -> String {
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
