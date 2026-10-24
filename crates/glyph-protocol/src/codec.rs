//! Packed Cap'n Proto encode/decode plus the canonical bytes that get signed.

use std::io::Cursor;

use capnp::message::{Builder, HeapAllocator, ReaderOptions};
use capnp::serialize_packed;

use crate::error::{ProtocolError, Result};
use crate::glyph_capnp::{
    self, attachment, envelope as envelope_capnp, invite_ticket as invite_ticket_capnp,
    payload as payload_capnp,
};
use crate::ids::{BlobHash, CallId, ChatId, EndpointId, MessageId};
use crate::types::{
    Attachment, BlobQuery, BlobResponse, BlobUpload, CallMedia, CallMediaAction, CallMediaSync,
    ChatCursor, Envelope, InviteTicket, KeyPackageQuery, KeyPackageResponse, KeyPackageUpload,
    PROTOCOL_VERSION, Payload, PresenceStatus, ReceiptKind, ServerEnvelope, ServerEnvelopeAck,
    SharedMediaTrack, SyncRequest, SyncResponse,
};

const SIGN_DOMAIN: &[u8] = b"glyph-envelope-v1";
const TICKET_DOMAIN: &[u8] = b"glyph-ticket-v1";

pub fn encode_envelope(env: &Envelope) -> Result<Vec<u8>> {
    let payload = encode_payload(&env.payload)?;
    let mut message = Builder::new_default();
    {
        let mut root = message.init_root::<envelope_capnp::Builder>();
        root.set_version(env.version);
        root.set_timestamp_ms(env.timestamp_ms);
        root.set_nonce(&env.nonce);
        root.set_sender(&env.sender.0);
        root.set_signature(&env.signature);
        root.set_payload(&payload);
    }
    packed_bytes(&message)
}

pub fn decode_envelope(bytes: &[u8]) -> Result<(Envelope, Vec<u8>)> {
    let reader = serialize_packed::read_message(Cursor::new(bytes), ReaderOptions::new())?;
    let root = reader.get_root::<envelope_capnp::Reader>()?;
    let version = root.get_version();
    if version != PROTOCOL_VERSION {
        return Err(ProtocolError::Version(version));
    }
    let payload_bytes = root.get_payload()?.to_vec();
    let env = Envelope {
        version,
        timestamp_ms: root.get_timestamp_ms(),
        nonce: fixed16(root.get_nonce()?, "nonce")?,
        sender: EndpointId::from_slice(root.get_sender()?)?,
        signature: fixed64(root.get_signature()?, "signature")?,
        payload: decode_payload(&payload_bytes)?,
    };
    Ok((env, payload_bytes))
}

pub fn encode_payload(payload: &Payload) -> Result<Vec<u8>> {
    let mut message = Builder::new_default();
    fill_payload(message.init_root::<payload_capnp::Builder>(), payload)?;
    packed_bytes(&message)
}

pub fn decode_payload(bytes: &[u8]) -> Result<Payload> {
    let reader = serialize_packed::read_message(Cursor::new(bytes), ReaderOptions::new())?;
    read_payload(reader.get_root::<payload_capnp::Reader>()?)
}

/// Canonical bytes signed by the sender. The signature field itself is excluded.
pub fn envelope_sign_bytes(
    version: u16,
    timestamp_ms: u64,
    nonce: &[u8; 16],
    sender: &EndpointId,
    payload_bytes: &[u8],
) -> Vec<u8> {
    let mut out = Vec::with_capacity(SIGN_DOMAIN.len() + 2 + 8 + 16 + 32 + payload_bytes.len());
    out.extend_from_slice(SIGN_DOMAIN);
    out.extend_from_slice(&version.to_le_bytes());
    out.extend_from_slice(&timestamp_ms.to_le_bytes());
    out.extend_from_slice(nonce);
    out.extend_from_slice(&sender.0);
    out.extend_from_slice(payload_bytes);
    out
}

pub fn ticket_sign_bytes(ticket: &InviteTicket) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(TICKET_DOMAIN);
    out.extend_from_slice(&ticket.version.to_le_bytes());
    out.extend_from_slice(&ticket.endpoint_id.0);
    out.extend_from_slice(ticket.relay_url.as_deref().unwrap_or("").as_bytes());
    out.push(0);
    for addr in &ticket.addrs {
        out.extend_from_slice(addr.as_bytes());
        out.push(0);
    }
    out.extend_from_slice(ticket.display_name.as_bytes());
    out.push(0);
    out.extend_from_slice(&ticket.issued_ms.to_le_bytes());
    out
}

pub fn encode_ticket(ticket: &InviteTicket) -> Result<Vec<u8>> {
    let mut message = Builder::new_default();
    {
        let mut root = message.init_root::<invite_ticket_capnp::Builder>();
        root.set_version(ticket.version);
        root.set_endpoint_id(&ticket.endpoint_id.0);
        root.set_relay_url(ticket.relay_url.as_deref().unwrap_or(""));
        {
            let mut addrs = root.reborrow().init_addrs(ticket.addrs.len() as u32);
            for (i, addr) in ticket.addrs.iter().enumerate() {
                addrs.set(i as u32, addr);
            }
        }
        root.set_display_name(&ticket.display_name);
        root.set_issued_ms(ticket.issued_ms);
        root.set_signature(&ticket.signature);
    }
    packed_bytes(&message)
}

pub fn decode_ticket(bytes: &[u8]) -> Result<InviteTicket> {
    let reader = serialize_packed::read_message(Cursor::new(bytes), ReaderOptions::new())?;
    let root = reader.get_root::<invite_ticket_capnp::Reader>()?;
    let version = root.get_version();
    if version != PROTOCOL_VERSION {
        return Err(ProtocolError::Version(version));
    }
    let relay = root.get_relay_url()?.to_str()?;
    Ok(InviteTicket {
        version,
        endpoint_id: EndpointId::from_slice(root.get_endpoint_id()?)?,
        relay_url: if relay.is_empty() { None } else { Some(relay.to_string()) },
        addrs: {
            let mut addrs = Vec::new();
            for addr in root.get_addrs()?.iter() {
                addrs.push(addr?.to_str()?.to_string());
            }
            addrs
        },
        display_name: root.get_display_name()?.to_str()?.to_string(),
        issued_ms: root.get_issued_ms(),
        signature: fixed64(root.get_signature()?, "signature")?,
    })
}

fn fill_payload(mut root: payload_capnp::Builder<'_>, payload: &Payload) -> Result<()> {
    match payload {
        Payload::Handshake { display_name, protocol_version, avatar_hash } => {
            let mut hs = root.init_handshake();
            hs.set_display_name(display_name);
            hs.set_protocol_version(*protocol_version);
            let avatar = avatar_hash.map(|h| h.0);
            hs.set_avatar_hash(avatar.as_ref().map(|h| h.as_slice()).unwrap_or(&[]));
        }
        Payload::HandshakeAck { display_name, protocol_version, accepted } => {
            let mut ack = root.init_handshake_ack();
            ack.set_display_name(display_name);
            ack.set_protocol_version(*protocol_version);
            ack.set_accepted(*accepted);
        }
        Payload::Chat { chat_id, message_id, body, reply_to, attachments } => {
            let mut chat = root.init_chat();
            chat.set_chat_id(&chat_id.0);
            chat.set_message_id(&message_id.0);
            chat.set_body(body);
            let reply = reply_to.map(|id| id.0);
            chat.set_reply_to(reply.as_ref().map(|id| id.as_slice()).unwrap_or(&[]));
            fill_attachments(chat.init_attachments(attachments.len() as u32), attachments);
        }
        Payload::Ack { message_id } => {
            root.init_ack().set_message_id(&message_id.0);
        }
        Payload::Presence { status, chat_id } => {
            let mut p = root.init_presence();
            p.set_status(match status {
                PresenceStatus::Online => glyph_capnp::PresenceStatus::Online,
                PresenceStatus::Away => glyph_capnp::PresenceStatus::Away,
                PresenceStatus::Offline => glyph_capnp::PresenceStatus::Offline,
                PresenceStatus::Busy => glyph_capnp::PresenceStatus::Busy,
            });
            let cid = chat_id.map(|id| id.0);
            p.set_chat_id(cid.as_ref().map(|id| id.as_slice()).unwrap_or(&[]));
        }
        Payload::Typing { chat_id, is_typing } => {
            let mut t = root.init_typing();
            t.set_chat_id(&chat_id.0);
            t.set_is_typing(*is_typing);
        }
        Payload::Receipt { message_id, kind } => {
            let mut r = root.init_receipt();
            r.set_message_id(&message_id.0);
            r.set_kind(match kind {
                ReceiptKind::Delivered => glyph_capnp::ReceiptKind::Delivered,
                ReceiptKind::Read => glyph_capnp::ReceiptKind::Read,
            });
        }
        Payload::Invite { chat_id, title, bootstrap } => {
            let mut inv = root.init_invite();
            inv.set_chat_id(&chat_id.0);
            inv.set_title(title);
            let mut list = inv.init_bootstrap(bootstrap.len() as u32);
            for (i, id) in bootstrap.iter().enumerate() {
                list.set(i as u32, &id.0);
            }
        }
        Payload::Profile { display_name, avatar_hash, bio, status } => {
            let mut p = root.init_profile();
            p.set_display_name(display_name);
            let avatar = avatar_hash.map(|h| h.0);
            p.set_avatar_hash(avatar.as_ref().map(|h| h.as_slice()).unwrap_or(&[]));
            p.set_bio(bio);
            p.set_status(status);
        }
        Payload::FileOffer { chat_id, attachment } => {
            let mut f = root.init_file_offer();
            f.set_chat_id(&chat_id.0);
            fill_attachment(f.init_attachment(), attachment);
        }
        Payload::Ping { seq } => {
            root.init_ping().set_seq(*seq);
        }
        Payload::Pong { seq } => {
            root.init_pong().set_seq(*seq);
        }
        Payload::CallInvite { call_id, chat_id, media } => {
            let mut c = root.init_call_invite();
            c.set_call_id(&call_id.0);
            c.set_chat_id(&chat_id.0);
            c.set_media(match media {
                CallMedia::Audio => glyph_capnp::CallMedia::Audio,
                CallMedia::AudioVideo => glyph_capnp::CallMedia::AudioVideo,
            });
        }
        Payload::CallAccept { call_id } => {
            root.init_call_accept().set_call_id(&call_id.0);
        }
        Payload::CallReject { call_id, reason } => {
            let mut c = root.init_call_reject();
            c.set_call_id(&call_id.0);
            c.set_reason(reason);
        }
        Payload::CallHangup { call_id } => {
            root.init_call_hangup().set_call_id(&call_id.0);
        }
        Payload::CallMediaSync(sync) => {
            let mut c = root.init_call_media_sync();
            c.set_call_id(&sync.call_id.0);
            c.set_blob_hash(&sync.blob_hash.0);
            c.set_name(&sync.name);
            c.set_action(match sync.action {
                CallMediaAction::Load => glyph_capnp::CallMediaAction::Load,
                CallMediaAction::Play => glyph_capnp::CallMediaAction::Play,
                CallMediaAction::Pause => glyph_capnp::CallMediaAction::Pause,
                CallMediaAction::Seek => glyph_capnp::CallMediaAction::Seek,
                CallMediaAction::Stop => glyph_capnp::CallMediaAction::Stop,
            });
            c.set_position_ms(sync.position_ms);
            c.set_starts_at_ms(sync.starts_at_ms);
            fill_shared_media_tracks(
                c.reborrow().init_playlist(sync.playlist.len() as u32),
                &sync.playlist,
            );
            c.set_playlist_index(sync.playlist_index);
        }
        Payload::SharedMediaInvite { session_id, chat_id, playlist, playlist_index } => {
            let mut invite = root.init_shared_media_invite();
            invite.set_session_id(&session_id.0);
            invite.set_chat_id(&chat_id.0);
            fill_shared_media_tracks(
                invite.reborrow().init_playlist(playlist.len() as u32),
                playlist,
            );
            invite.set_playlist_index(*playlist_index);
        }
        Payload::SharedMediaInviteResponse { session_id, accepted } => {
            let mut response = root.init_shared_media_invite_response();
            response.set_session_id(&session_id.0);
            response.set_accepted(*accepted);
        }
        Payload::SharedMediaEnd { session_id } => {
            root.init_shared_media_end().set_session_id(&session_id.0);
        }
        Payload::MlsKeyPackage { package } => {
            root.init_mls_key_package().set_package(package);
        }
        Payload::Mls { chat_id, wire, ratchet_tree } => {
            let mut m = root.init_mls();
            m.set_chat_id(&chat_id.0);
            m.set_wire(wire);
            m.set_ratchet_tree(ratchet_tree);
        }
        Payload::SyncRequest(req) => {
            let mut r = root.init_sync_request();
            r.set_device_id(&req.device_id.0);
            r.set_limit(req.limit);
            let mut list = r.init_cursors(req.cursors.len() as u32);
            for (i, c) in req.cursors.iter().enumerate() {
                let mut cur = list.reborrow().get(i as u32);
                cur.set_chat_id(&c.chat_id.0);
                cur.set_last_seq_id(c.last_seq_id);
            }
        }
        Payload::SyncResponse(resp) => {
            let mut r = root.init_sync_response();
            r.set_has_more(resp.has_more);
            let mut list = r.init_envelopes(resp.envelopes.len() as u32);
            for (i, env) in resp.envelopes.iter().enumerate() {
                let mut e = list.reborrow().get(i as u32);
                e.set_seq_id(env.seq_id);
                e.set_chat_id(&env.chat_id.0);
                e.set_sender(&env.sender.0);
                e.set_timestamp_ms(env.timestamp_ms);
                e.set_ciphertext(&env.ciphertext);
            }
        }
        Payload::KeyUpload(upload) => {
            let mut k = root.init_key_upload();
            k.set_endpoint_id(&upload.endpoint_id.0);
            let mut list = k.init_key_packages(upload.key_packages.len() as u32);
            for (i, pkg) in upload.key_packages.iter().enumerate() {
                list.set(i as u32, pkg);
            }
        }
        Payload::KeyQuery(q) => {
            let mut k = root.init_key_query();
            k.set_endpoint_id(&q.endpoint_id.0);
        }
        Payload::KeyResponse(res) => {
            let mut k = root.init_key_response();
            k.set_endpoint_id(&res.endpoint_id.0);
            k.set_key_package(res.key_package.as_deref().unwrap_or(&[]));
        }
        Payload::ServerEnvelope(env) => {
            let mut e = root.init_server_envelope();
            e.set_seq_id(env.seq_id);
            e.set_chat_id(&env.chat_id.0);
            e.set_sender(&env.sender.0);
            e.set_timestamp_ms(env.timestamp_ms);
            e.set_ciphertext(&env.ciphertext);
        }
        Payload::ServerEnvelopeAck(ack) => {
            let mut a = root.init_server_envelope_ack();
            a.set_chat_id(&ack.chat_id.0);
            a.set_seq_id(ack.seq_id);
        }
        Payload::BlobUpload(upload) => {
            let mut u = root.init_blob_upload();
            u.set_hash(&upload.hash.0);
            u.set_data(&upload.data);
        }
        Payload::BlobUploadAck(hash) => {
            root.set_blob_upload_ack(&hash.0);
        }
        Payload::BlobQuery(q) => {
            let mut b = root.init_blob_query();
            b.set_hash(&q.hash.0);
        }
        Payload::BlobResponse(res) => {
            let mut b = root.init_blob_response();
            b.set_hash(&res.hash.0);
            b.set_data(res.data.as_deref().unwrap_or(&[]));
        }
    }
    Ok(())
}

fn read_payload(root: payload_capnp::Reader<'_>) -> Result<Payload> {
    use payload_capnp::Which;
    Ok(match root.which()? {
        Which::Handshake(hs) => {
            let hs = hs?;
            Payload::Handshake {
                display_name: hs.get_display_name()?.to_str()?.to_string(),
                protocol_version: hs.get_protocol_version(),
                avatar_hash: optional_hash(hs.get_avatar_hash()?)?,
            }
        }
        Which::HandshakeAck(ack) => {
            let ack = ack?;
            Payload::HandshakeAck {
                display_name: ack.get_display_name()?.to_str()?.to_string(),
                protocol_version: ack.get_protocol_version(),
                accepted: ack.get_accepted(),
            }
        }
        Which::Chat(chat) => {
            let chat = chat?;
            Payload::Chat {
                chat_id: ChatId::from_slice(chat.get_chat_id()?)?,
                message_id: MessageId::from_slice(chat.get_message_id()?)?,
                body: chat.get_body()?.to_str()?.to_string(),
                reply_to: optional_message_id(chat.get_reply_to()?)?,
                attachments: read_attachments(chat.get_attachments()?)?,
            }
        }
        Which::Ack(ack) => {
            Payload::Ack { message_id: MessageId::from_slice(ack?.get_message_id()?)? }
        }
        Which::Presence(p) => {
            let p = p?;
            Payload::Presence {
                status: match p.get_status()? {
                    glyph_capnp::PresenceStatus::Online => PresenceStatus::Online,
                    glyph_capnp::PresenceStatus::Away => PresenceStatus::Away,
                    glyph_capnp::PresenceStatus::Offline => PresenceStatus::Offline,
                    glyph_capnp::PresenceStatus::Busy => PresenceStatus::Busy,
                },
                chat_id: optional_chat_id(p.get_chat_id()?)?,
            }
        }
        Which::Typing(t) => {
            let t = t?;
            Payload::Typing {
                chat_id: ChatId::from_slice(t.get_chat_id()?)?,
                is_typing: t.get_is_typing(),
            }
        }
        Which::Receipt(r) => {
            let r = r?;
            Payload::Receipt {
                message_id: MessageId::from_slice(r.get_message_id()?)?,
                kind: match r.get_kind()? {
                    glyph_capnp::ReceiptKind::Delivered => ReceiptKind::Delivered,
                    glyph_capnp::ReceiptKind::Read => ReceiptKind::Read,
                },
            }
        }
        Which::Invite(inv) => {
            let inv = inv?;
            let mut bootstrap = Vec::new();
            for id in inv.get_bootstrap()?.iter() {
                bootstrap.push(EndpointId::from_slice(id?)?);
            }
            Payload::Invite {
                chat_id: ChatId::from_slice(inv.get_chat_id()?)?,
                title: inv.get_title()?.to_str()?.to_string(),
                bootstrap,
            }
        }
        Which::Profile(p) => {
            let p = p?;
            Payload::Profile {
                display_name: p.get_display_name()?.to_str()?.to_string(),
                avatar_hash: optional_hash(p.get_avatar_hash()?)?,
                bio: p.get_bio()?.to_str()?.to_string(),
                status: p.get_status()?.to_str()?.to_string(),
            }
        }
        Which::FileOffer(f) => {
            let f = f?;
            Payload::FileOffer {
                chat_id: ChatId::from_slice(f.get_chat_id()?)?,
                attachment: read_attachment(f.get_attachment()?)?,
            }
        }
        Which::Ping(p) => Payload::Ping { seq: p?.get_seq() },
        Which::Pong(p) => Payload::Pong { seq: p?.get_seq() },
        Which::CallInvite(c) => {
            let c = c?;
            Payload::CallInvite {
                call_id: CallId::from_slice(c.get_call_id()?)?,
                chat_id: ChatId::from_slice(c.get_chat_id()?)?,
                media: match c.get_media()? {
                    glyph_capnp::CallMedia::Audio => CallMedia::Audio,
                    glyph_capnp::CallMedia::AudioVideo => CallMedia::AudioVideo,
                },
            }
        }
        Which::CallAccept(c) => {
            Payload::CallAccept { call_id: CallId::from_slice(c?.get_call_id()?)? }
        }
        Which::CallReject(c) => {
            let c = c?;
            Payload::CallReject {
                call_id: CallId::from_slice(c.get_call_id()?)?,
                reason: c.get_reason()?.to_str()?.to_string(),
            }
        }
        Which::CallHangup(c) => {
            Payload::CallHangup { call_id: CallId::from_slice(c?.get_call_id()?)? }
        }
        Which::CallMediaSync(c) => {
            let c = c?;
            Payload::CallMediaSync(CallMediaSync::new(
                CallId::from_slice(c.get_call_id()?)?,
                BlobHash::from_slice(c.get_blob_hash()?)?,
                c.get_name()?.to_str()?.to_string(),
                match c.get_action()? {
                    glyph_capnp::CallMediaAction::Load => CallMediaAction::Load,
                    glyph_capnp::CallMediaAction::Play => CallMediaAction::Play,
                    glyph_capnp::CallMediaAction::Pause => CallMediaAction::Pause,
                    glyph_capnp::CallMediaAction::Seek => CallMediaAction::Seek,
                    glyph_capnp::CallMediaAction::Stop => CallMediaAction::Stop,
                },
                c.get_position_ms(),
                c.get_starts_at_ms(),
                read_shared_media_tracks(c.get_playlist()?)?,
                c.get_playlist_index(),
            ))
        }
        Which::SharedMediaInvite(i) => {
            let i = i?;
            Payload::SharedMediaInvite {
                session_id: CallId::from_slice(i.get_session_id()?)?,
                chat_id: ChatId::from_slice(i.get_chat_id()?)?,
                playlist: read_shared_media_tracks(i.get_playlist()?)?,
                playlist_index: i.get_playlist_index(),
            }
        }
        Which::SharedMediaInviteResponse(r) => {
            let r = r?;
            Payload::SharedMediaInviteResponse {
                session_id: CallId::from_slice(r.get_session_id()?)?,
                accepted: r.get_accepted(),
            }
        }
        Which::SharedMediaEnd(e) => {
            Payload::SharedMediaEnd { session_id: CallId::from_slice(e?.get_session_id()?)? }
        }
        Which::MlsKeyPackage(p) => Payload::MlsKeyPackage { package: p?.get_package()?.to_vec() },
        Which::Mls(m) => {
            let m = m?;
            Payload::Mls {
                chat_id: ChatId::from_slice(m.get_chat_id()?)?,
                wire: m.get_wire()?.to_vec(),
                ratchet_tree: m.get_ratchet_tree()?.to_vec(),
            }
        }
        Which::SyncRequest(r) => {
            let r = r?;
            let mut cursors = Vec::new();
            for c in r.get_cursors()?.iter() {
                cursors.push(ChatCursor {
                    chat_id: ChatId::from_slice(c.get_chat_id()?)?,
                    last_seq_id: c.get_last_seq_id(),
                });
            }
            Payload::SyncRequest(SyncRequest {
                device_id: EndpointId::from_slice(r.get_device_id()?)?,
                cursors,
                limit: r.get_limit(),
            })
        }
        Which::SyncResponse(r) => {
            let r = r?;
            let mut envelopes = Vec::new();
            for e in r.get_envelopes()?.iter() {
                envelopes.push(ServerEnvelope {
                    seq_id: e.get_seq_id(),
                    chat_id: ChatId::from_slice(e.get_chat_id()?)?,
                    sender: EndpointId::from_slice(e.get_sender()?)?,
                    timestamp_ms: e.get_timestamp_ms(),
                    ciphertext: e.get_ciphertext()?.to_vec(),
                });
            }
            Payload::SyncResponse(SyncResponse { envelopes, has_more: r.get_has_more() })
        }
        Which::KeyUpload(k) => {
            let k = k?;
            let mut key_packages = Vec::new();
            for p in k.get_key_packages()?.iter() {
                key_packages.push(p?.to_vec());
            }
            Payload::KeyUpload(KeyPackageUpload {
                endpoint_id: EndpointId::from_slice(k.get_endpoint_id()?)?,
                key_packages,
            })
        }
        Which::KeyQuery(k) => {
            let k = k?;
            Payload::KeyQuery(KeyPackageQuery {
                endpoint_id: EndpointId::from_slice(k.get_endpoint_id()?)?,
            })
        }
        Which::KeyResponse(k) => {
            let k = k?;
            let pkg = k.get_key_package()?;
            Payload::KeyResponse(KeyPackageResponse {
                endpoint_id: EndpointId::from_slice(k.get_endpoint_id()?)?,
                key_package: if pkg.is_empty() { None } else { Some(pkg.to_vec()) },
            })
        }
        Which::ServerEnvelope(e) => {
            let e = e?;
            Payload::ServerEnvelope(ServerEnvelope {
                seq_id: e.get_seq_id(),
                chat_id: ChatId::from_slice(e.get_chat_id()?)?,
                sender: EndpointId::from_slice(e.get_sender()?)?,
                timestamp_ms: e.get_timestamp_ms(),
                ciphertext: e.get_ciphertext()?.to_vec(),
            })
        }
        Which::ServerEnvelopeAck(a) => {
            let a = a?;
            Payload::ServerEnvelopeAck(ServerEnvelopeAck {
                chat_id: ChatId::from_slice(a.get_chat_id()?)?,
                seq_id: a.get_seq_id(),
            })
        }
        Which::BlobUpload(u) => {
            let u = u?;
            Payload::BlobUpload(BlobUpload {
                hash: BlobHash::from_slice(u.get_hash()?)?,
                data: u.get_data()?.to_vec(),
            })
        }
        Which::BlobUploadAck(h) => Payload::BlobUploadAck(BlobHash::from_slice(h?)?),
        Which::BlobQuery(q) => {
            let q = q?;
            Payload::BlobQuery(BlobQuery { hash: BlobHash::from_slice(q.get_hash()?)? })
        }
        Which::BlobResponse(r) => {
            let r = r?;
            let data = r.get_data()?;
            Payload::BlobResponse(BlobResponse {
                hash: BlobHash::from_slice(r.get_hash()?)?,
                data: if data.is_empty() { None } else { Some(data.to_vec()) },
            })
        }
    })
}

fn fill_attachments(
    mut list: capnp::struct_list::Builder<'_, attachment::Owned>,
    attachments: &[Attachment],
) {
    for (i, att) in attachments.iter().enumerate() {
        fill_attachment(list.reborrow().get(i as u32), att);
    }
}

fn fill_attachment(mut b: attachment::Builder<'_>, att: &Attachment) {
    b.set_blob_hash(&att.blob_hash.0);
    b.set_name(&att.name);
    b.set_mime(&att.mime);
    b.set_size(att.size);
}

fn fill_shared_media_tracks(
    mut list: capnp::struct_list::Builder<'_, glyph_capnp::shared_media_track::Owned>,
    tracks: &[SharedMediaTrack],
) {
    for (i, track) in tracks.iter().enumerate() {
        let mut item = list.reborrow().get(i as u32);
        item.set_blob_hash(&track.blob_hash.0);
        item.set_name(&track.name);
    }
}

fn read_shared_media_tracks(
    list: capnp::struct_list::Reader<'_, glyph_capnp::shared_media_track::Owned>,
) -> Result<Vec<SharedMediaTrack>> {
    list.iter()
        .map(|track| {
            Ok(SharedMediaTrack {
                blob_hash: BlobHash::from_slice(track.get_blob_hash()?)?,
                name: track.get_name()?.to_str()?.to_string(),
            })
        })
        .collect()
}

fn read_attachments(
    list: capnp::struct_list::Reader<'_, attachment::Owned>,
) -> Result<Vec<Attachment>> {
    list.iter().map(read_attachment).collect()
}

fn read_attachment(att: attachment::Reader<'_>) -> Result<Attachment> {
    Ok(Attachment {
        blob_hash: BlobHash::from_slice(att.get_blob_hash()?)?,
        name: att.get_name()?.to_str()?.to_string(),
        mime: att.get_mime()?.to_str()?.to_string(),
        size: att.get_size(),
    })
}

fn packed_bytes(message: &Builder<HeapAllocator>) -> Result<Vec<u8>> {
    let mut buf = Vec::new();
    serialize_packed::write_message(&mut buf, message)?;
    Ok(buf)
}

fn optional_hash(bytes: &[u8]) -> Result<Option<BlobHash>> {
    if bytes.is_empty() { Ok(None) } else { BlobHash::from_slice(bytes).map(Some) }
}

fn optional_message_id(bytes: &[u8]) -> Result<Option<MessageId>> {
    if bytes.is_empty() { Ok(None) } else { MessageId::from_slice(bytes).map(Some) }
}

fn optional_chat_id(bytes: &[u8]) -> Result<Option<ChatId>> {
    if bytes.is_empty() { Ok(None) } else { ChatId::from_slice(bytes).map(Some) }
}

fn fixed16(bytes: &[u8], field: &'static str) -> Result<[u8; 16]> {
    bytes.try_into().map_err(|_| ProtocolError::InvalidField(field))
}

fn fixed64(bytes: &[u8], field: &'static str) -> Result<[u8; 64]> {
    bytes.try_into().map_err(|_| ProtocolError::InvalidField(field))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids::EndpointId;

    #[test]
    fn payload_roundtrip() {
        let payload = Payload::Chat {
            chat_id: ChatId::random(),
            message_id: MessageId::new(),
            body: "hello glyph".into(),
            reply_to: None,
            attachments: vec![],
        };
        let bytes = encode_payload(&payload).unwrap();
        assert_eq!(decode_payload(&bytes).unwrap(), payload);
    }

    #[test]
    fn envelope_roundtrip() {
        let sender = EndpointId([7u8; 32]);
        let mut env = Envelope::unsigned(sender, Payload::Ping { seq: 42 });
        env.signature = [3u8; 64];
        let bytes = encode_envelope(&env).unwrap();
        let (decoded, _) = decode_envelope(&bytes).unwrap();
        assert_eq!(decoded.sender, sender);
        assert_eq!(decoded.payload, Payload::Ping { seq: 42 });
        assert_eq!(decoded.signature, [3u8; 64]);
    }

    #[test]
    fn profile_and_call_roundtrip() {
        let payload = Payload::Profile {
            display_name: "ada".into(),
            avatar_hash: None,
            bio: "builds glyphs".into(),
            status: "online".into(),
        };
        let bytes = encode_payload(&payload).unwrap();
        assert_eq!(decode_payload(&bytes).unwrap(), payload);

        let call = Payload::CallInvite {
            call_id: CallId::new(),
            chat_id: ChatId::random(),
            media: CallMedia::Audio,
        };
        let bytes = encode_payload(&call).unwrap();
        assert_eq!(decode_payload(&bytes).unwrap(), call);

        // Test C2S sync payloads
        let device_id = EndpointId([5u8; 32]);
        let chat_id = ChatId([9u8; 32]);

        let sync_req = Payload::SyncRequest(SyncRequest {
            device_id,
            cursors: vec![ChatCursor { chat_id, last_seq_id: 42 }],
            limit: 50,
        });
        let bytes = encode_payload(&sync_req).unwrap();
        assert_eq!(decode_payload(&bytes).unwrap(), sync_req);

        let sync_resp = Payload::SyncResponse(SyncResponse {
            envelopes: vec![ServerEnvelope {
                seq_id: 1,
                chat_id,
                sender: device_id,
                timestamp_ms: 12345,
                ciphertext: vec![1, 2, 3, 4],
            }],
            has_more: true,
        });
        let bytes = encode_payload(&sync_resp).unwrap();
        assert_eq!(decode_payload(&bytes).unwrap(), sync_resp);

        let key_upload = Payload::KeyUpload(KeyPackageUpload {
            endpoint_id: device_id,
            key_packages: vec![vec![10, 20], vec![30, 40]],
        });
        let bytes = encode_payload(&key_upload).unwrap();
        assert_eq!(decode_payload(&bytes).unwrap(), key_upload);

        let key_query = Payload::KeyQuery(KeyPackageQuery { endpoint_id: device_id });
        let bytes = encode_payload(&key_query).unwrap();
        assert_eq!(decode_payload(&bytes).unwrap(), key_query);

        let key_resp = Payload::KeyResponse(KeyPackageResponse {
            endpoint_id: device_id,
            key_package: Some(vec![10, 20]),
        });
        let bytes = encode_payload(&key_resp).unwrap();
        assert_eq!(decode_payload(&bytes).unwrap(), key_resp);

        let env_ack = Payload::ServerEnvelopeAck(ServerEnvelopeAck { chat_id, seq_id: 100 });
        let bytes = encode_payload(&env_ack).unwrap();
        assert_eq!(decode_payload(&bytes).unwrap(), env_ack);

        let blob_upload = Payload::BlobUpload(crate::types::BlobUpload {
            hash: BlobHash([7u8; 32]),
            data: vec![9, 8, 7, 6],
        });
        let bytes = encode_payload(&blob_upload).unwrap();
        assert_eq!(decode_payload(&bytes).unwrap(), blob_upload);

        let blob_ack = Payload::BlobUploadAck(BlobHash([7u8; 32]));
        let bytes = encode_payload(&blob_ack).unwrap();
        assert_eq!(decode_payload(&bytes).unwrap(), blob_ack);

        let blob_query = Payload::BlobQuery(crate::types::BlobQuery { hash: BlobHash([7u8; 32]) });
        let bytes = encode_payload(&blob_query).unwrap();
        assert_eq!(decode_payload(&bytes).unwrap(), blob_query);

        let blob_resp = Payload::BlobResponse(crate::types::BlobResponse {
            hash: BlobHash([7u8; 32]),
            data: Some(vec![9, 8, 7, 6]),
        });
        let bytes = encode_payload(&blob_resp).unwrap();
        assert_eq!(decode_payload(&bytes).unwrap(), blob_resp);
    }
}
