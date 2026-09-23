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
    Attachment, CallMedia, Envelope, InviteTicket, PROTOCOL_VERSION, Payload, PresenceStatus,
    ReceiptKind,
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

fn fill_payload(root: payload_capnp::Builder<'_>, payload: &Payload) -> Result<()> {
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
        Payload::MlsKeyPackage { package } => {
            root.init_mls_key_package().set_package(package);
        }
        Payload::Mls { chat_id, wire, ratchet_tree } => {
            let mut m = root.init_mls();
            m.set_chat_id(&chat_id.0);
            m.set_wire(wire);
            m.set_ratchet_tree(ratchet_tree);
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
        Which::MlsKeyPackage(p) => Payload::MlsKeyPackage { package: p?.get_package()?.to_vec() },
        Which::Mls(m) => {
            let m = m?;
            Payload::Mls {
                chat_id: ChatId::from_slice(m.get_chat_id()?)?,
                wire: m.get_wire()?.to_vec(),
                ratchet_tree: m.get_ratchet_tree()?.to_vec(),
            }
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
    }
}
