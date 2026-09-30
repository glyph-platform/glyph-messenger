use glyph_protocol::{
    Attachment, BlobHash, ChatId, EndpointId, MessageId, Payload, PresenceStatus, unix_now_ms,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChatKind {
    Direct,
    Group,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MessageStatus {
    Pending,
    Sent,
    Delivered,
    Read,
    Failed,
}

#[derive(Debug, Clone)]
pub struct Profile {
    pub display_name: String,
    pub bio: String,
    pub status: String,
    pub avatar_hash: Option<BlobHash>,
}

impl Default for Profile {
    fn default() -> Self {
        Self {
            display_name: "anon".into(),
            bio: String::new(),
            status: String::new(),
            avatar_hash: None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct ContactRecord {
    pub endpoint_id: EndpointId,
    pub display_name: String,
    pub bio: String,
    pub status: String,
    pub avatar_hash: Option<BlobHash>,
    pub relay_url: Option<String>,
    pub addrs: Vec<String>,
    pub presence: PresenceStatus,
    pub added_ms: u64,
    pub last_seen_ms: u64,
}

impl ContactRecord {
    pub fn new(endpoint_id: EndpointId, display_name: String) -> Self {
        let now = unix_now_ms();
        Self {
            endpoint_id,
            display_name,
            bio: String::new(),
            status: String::new(),
            avatar_hash: None,
            relay_url: None,
            addrs: Vec::new(),
            presence: PresenceStatus::Offline,
            added_ms: now,
            last_seen_ms: 0,
        }
    }
}

#[derive(Debug, Clone)]
pub struct ChatRecord {
    pub id: ChatId,
    pub kind: ChatKind,
    pub chat_type: glyph_protocol::ChatType,
    pub title: String,
    pub peer: Option<EndpointId>,
    pub members: Vec<EndpointId>,
    pub created_ms: u64,
    pub last_message_ms: u64,
    pub last_preview: String,
    pub unread: u32,
    pub last_seq_id: u64,
}

impl ChatRecord {
    pub fn direct(me: EndpointId, peer: EndpointId, title: String) -> Self {
        Self {
            id: ChatId::direct(me, peer),
            kind: ChatKind::Direct,
            chat_type: glyph_protocol::ChatType::CloudDirect,
            title,
            peer: Some(peer),
            members: vec![me, peer],
            created_ms: unix_now_ms(),
            last_message_ms: 0,
            last_preview: String::new(),
            unread: 0,
            last_seq_id: 0,
        }
    }

    pub fn secret(me: EndpointId, peer: EndpointId, title: String) -> Self {
        Self {
            id: ChatId::secret(me, peer),
            kind: ChatKind::Direct,
            chat_type: glyph_protocol::ChatType::P2PSecret,
            title,
            peer: Some(peer),
            members: vec![me, peer],
            created_ms: unix_now_ms(),
            last_message_ms: 0,
            last_preview: String::new(),
            unread: 0,
            last_seq_id: 0,
        }
    }

    pub fn group(id: ChatId, title: String, members: Vec<EndpointId>) -> Self {
        Self {
            id,
            kind: ChatKind::Group,
            chat_type: glyph_protocol::ChatType::CloudGroup,
            title,
            peer: None,
            members,
            created_ms: unix_now_ms(),
            last_message_ms: 0,
            last_preview: String::new(),
            unread: 0,
            last_seq_id: 0,
        }
    }
}

#[derive(Debug, Clone)]
pub struct MessageRecord {
    pub id: MessageId,
    pub chat_id: ChatId,
    pub sender: EndpointId,
    pub body: String,
    pub timestamp_ms: u64,
    pub status: MessageStatus,
    pub outgoing: bool,
    pub attachments: Vec<Attachment>,
}

impl MessageRecord {
    pub fn from_payload(sender: EndpointId, outgoing: bool, payload: &Payload) -> Option<Self> {
        match payload {
            Payload::Chat { chat_id, message_id, body, attachments, .. } => Some(Self {
                id: *message_id,
                chat_id: *chat_id,
                sender,
                body: body.clone(),
                timestamp_ms: unix_now_ms(),
                status: if outgoing { MessageStatus::Pending } else { MessageStatus::Delivered },
                outgoing,
                attachments: attachments.clone(),
            }),
            _ => None,
        }
    }

    pub fn preview(&self) -> String {
        if !self.body.is_empty() {
            return self.body.clone();
        }
        match self.attachments.first() {
            Some(att) if att.mime.starts_with("image/") => format!("image · {}", att.name),
            Some(att) if att.mime.starts_with("video/") => format!("video · {}", att.name),
            Some(att) if att.mime.starts_with("audio/") => format!("audio · {}", att.name),
            Some(att) => format!("file · {}", att.name),
            None => String::new(),
        }
    }
}
