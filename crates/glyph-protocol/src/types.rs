use crate::ids::{BlobHash, CallId, ChatId, EndpointId, MessageId};

pub const PROTOCOL_VERSION: u16 = 1;
pub const ALPN: &[u8] = b"glyph/dm/1";
pub const CALL_ALPN: &[u8] = b"glyph/call/1";
pub const SECRET_ALPN: &[u8] = b"glyph/secret/1";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum ChatType {
    CloudDirect,
    CloudGroup,
    P2PSecret,
}

impl Default for ChatType {
    fn default() -> Self {
        Self::CloudDirect
    }
}

impl ChatType {
    pub fn is_cloud(&self) -> bool {
        matches!(self, Self::CloudDirect | Self::CloudGroup)
    }

    pub fn is_secret(&self) -> bool {
        matches!(self, Self::P2PSecret)
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Self::CloudDirect => "cloud_direct",
            Self::CloudGroup => "cloud_group",
            Self::P2PSecret => "p2p_secret",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ChatCursor {
    pub chat_id: ChatId,
    pub last_seq_id: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ServerEnvelope {
    pub seq_id: u64,
    pub chat_id: ChatId,
    pub sender: EndpointId,
    pub timestamp_ms: u64,
    pub ciphertext: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SyncRequest {
    pub device_id: EndpointId,
    pub cursors: Vec<ChatCursor>,
    pub limit: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SyncResponse {
    pub envelopes: Vec<ServerEnvelope>,
    pub has_more: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct KeyPackageUpload {
    pub endpoint_id: EndpointId,
    pub key_packages: Vec<Vec<u8>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PresenceStatus {
    Online,
    Away,
    Offline,
    Busy,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReceiptKind {
    Delivered,
    Read,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CallMedia {
    Audio,
    AudioVideo,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Attachment {
    pub blob_hash: BlobHash,
    pub name: String,
    pub mime: String,
    pub size: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Payload {
    Handshake {
        display_name: String,
        protocol_version: u16,
        avatar_hash: Option<BlobHash>,
    },
    HandshakeAck {
        display_name: String,
        protocol_version: u16,
        accepted: bool,
    },
    Chat {
        chat_id: ChatId,
        message_id: MessageId,
        body: String,
        reply_to: Option<MessageId>,
        attachments: Vec<Attachment>,
    },
    Ack {
        message_id: MessageId,
    },
    Presence {
        status: PresenceStatus,
        chat_id: Option<ChatId>,
    },
    Typing {
        chat_id: ChatId,
        is_typing: bool,
    },
    Receipt {
        message_id: MessageId,
        kind: ReceiptKind,
    },
    Invite {
        chat_id: ChatId,
        title: String,
        bootstrap: Vec<EndpointId>,
    },
    Profile {
        display_name: String,
        avatar_hash: Option<BlobHash>,
        bio: String,
        status: String,
    },
    FileOffer {
        chat_id: ChatId,
        attachment: Attachment,
    },
    Ping {
        seq: u64,
    },
    Pong {
        seq: u64,
    },
    CallInvite {
        call_id: CallId,
        chat_id: ChatId,
        media: CallMedia,
    },
    CallAccept {
        call_id: CallId,
    },
    CallReject {
        call_id: CallId,
        reason: String,
    },
    CallHangup {
        call_id: CallId,
    },
    MlsKeyPackage {
        package: Vec<u8>,
    },
    Mls {
        chat_id: ChatId,
        wire: Vec<u8>,
        ratchet_tree: Vec<u8>,
    },
}

impl Payload {
    pub fn kind_name(&self) -> &'static str {
        match self {
            Self::Handshake { .. } => "handshake",
            Self::HandshakeAck { .. } => "handshake_ack",
            Self::Chat { .. } => "chat",
            Self::Ack { .. } => "ack",
            Self::Presence { .. } => "presence",
            Self::Typing { .. } => "typing",
            Self::Receipt { .. } => "receipt",
            Self::Invite { .. } => "invite",
            Self::Profile { .. } => "profile",
            Self::FileOffer { .. } => "file_offer",
            Self::Ping { .. } => "ping",
            Self::Pong { .. } => "pong",
            Self::CallInvite { .. } => "call_invite",
            Self::CallAccept { .. } => "call_accept",
            Self::CallReject { .. } => "call_reject",
            Self::CallHangup { .. } => "call_hangup",
            Self::MlsKeyPackage { .. } => "mls_key_package",
            Self::Mls { .. } => "mls",
        }
    }
}

/// Unsigned envelope prior to signing.
#[derive(Debug, Clone)]
pub struct Envelope {
    pub version: u16,
    pub timestamp_ms: u64,
    pub nonce: [u8; 16],
    pub sender: EndpointId,
    pub signature: [u8; 64],
    pub payload: Payload,
}

impl Envelope {
    pub fn unsigned(sender: EndpointId, payload: Payload) -> Self {
        Self {
            version: PROTOCOL_VERSION,
            timestamp_ms: unix_now_ms(),
            nonce: crate::ids::random_array(),
            sender,
            signature: [0u8; 64],
            payload,
        }
    }
}

pub fn unix_now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InviteTicket {
    pub version: u16,
    pub endpoint_id: EndpointId,
    pub relay_url: Option<String>,
    pub addrs: Vec<String>,
    pub display_name: String,
    pub issued_ms: u64,
    pub signature: [u8; 64],
}

impl InviteTicket {
    pub fn unsigned(
        endpoint_id: EndpointId,
        relay_url: Option<String>,
        addrs: Vec<String>,
        display_name: String,
    ) -> Self {
        Self {
            version: PROTOCOL_VERSION,
            endpoint_id,
            relay_url,
            addrs,
            display_name,
            issued_ms: unix_now_ms(),
            signature: [0u8; 64],
        }
    }
}
