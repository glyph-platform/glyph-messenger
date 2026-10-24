use std::path::PathBuf;

use glyph_protocol::{
    CallId, CallMedia, CallMediaSync, ChatId, EndpointId, InviteTicket, MessageId, PresenceStatus,
    SharedMediaTrack,
};
use glyph_store::{ChatRecord, ContactRecord, MessageRecord, Profile, StoreEvent};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CallPhase {
    Idle,
    Outgoing {
        call_id: CallId,
        chat_id: ChatId,
        peer: EndpointId,
        media: CallMedia,
    },
    Incoming {
        call_id: CallId,
        chat_id: ChatId,
        peer: EndpointId,
        media: CallMedia,
    },
    Active {
        call_id: CallId,
        chat_id: ChatId,
        peer: EndpointId,
        participants: Vec<EndpointId>,
        media: CallMedia,
        muted: bool,
    },
}

impl CallPhase {
    pub fn is_idle(&self) -> bool {
        matches!(self, CallPhase::Idle)
    }

    pub fn is_video(&self) -> bool {
        matches!(self.media(), Some(CallMedia::AudioVideo))
    }

    pub fn media(&self) -> Option<CallMedia> {
        match self {
            CallPhase::Idle => None,
            CallPhase::Outgoing { media, .. }
            | CallPhase::Incoming { media, .. }
            | CallPhase::Active { media, .. } => Some(*media),
        }
    }

    pub fn peer(&self) -> Option<EndpointId> {
        match self {
            CallPhase::Idle => None,
            CallPhase::Outgoing { peer, .. }
            | CallPhase::Incoming { peer, .. }
            | CallPhase::Active { peer, .. } => Some(*peer),
        }
    }

    pub fn chat_id(&self) -> Option<ChatId> {
        match self {
            CallPhase::Idle => None,
            CallPhase::Outgoing { chat_id, .. }
            | CallPhase::Incoming { chat_id, .. }
            | CallPhase::Active { chat_id, .. } => Some(*chat_id),
        }
    }

    pub fn call_id(&self) -> Option<CallId> {
        match self {
            CallPhase::Idle => None,
            CallPhase::Outgoing { call_id, .. }
            | CallPhase::Incoming { call_id, .. }
            | CallPhase::Active { call_id, .. } => Some(*call_id),
        }
    }

    /// Remote participants currently known to this call. Empty for ringing calls.
    pub fn participants(&self) -> &[EndpointId] {
        match self {
            CallPhase::Active { participants, .. } => participants,
            _ => &[],
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum SharedMediaPhase {
    #[default]
    Idle,
    Outgoing {
        session_id: CallId,
        chat_id: ChatId,
        peer: EndpointId,
        playlist: Vec<SharedMediaTrack>,
        playlist_index: u32,
    },
    Incoming {
        session_id: CallId,
        chat_id: ChatId,
        peer: EndpointId,
        playlist: Vec<SharedMediaTrack>,
        playlist_index: u32,
    },
    Active {
        session_id: CallId,
        chat_id: ChatId,
        peer: EndpointId,
        playlist: Vec<SharedMediaTrack>,
        playlist_index: u32,
    },
}

impl SharedMediaPhase {
    pub fn is_idle(&self) -> bool {
        matches!(self, Self::Idle)
    }

    pub fn peer(&self) -> Option<EndpointId> {
        match self {
            Self::Idle => None,
            Self::Outgoing { peer, .. }
            | Self::Incoming { peer, .. }
            | Self::Active { peer, .. } => Some(*peer),
        }
    }

    pub fn chat_id(&self) -> Option<ChatId> {
        match self {
            Self::Idle => None,
            Self::Outgoing { chat_id, .. }
            | Self::Incoming { chat_id, .. }
            | Self::Active { chat_id, .. } => Some(*chat_id),
        }
    }

    pub fn session_id(&self) -> Option<CallId> {
        match self {
            Self::Idle => None,
            Self::Outgoing { session_id, .. }
            | Self::Incoming { session_id, .. }
            | Self::Active { session_id, .. } => Some(*session_id),
        }
    }

    pub fn playlist(&self) -> &[SharedMediaTrack] {
        match self {
            Self::Idle => &[],
            Self::Outgoing { playlist, .. }
            | Self::Incoming { playlist, .. }
            | Self::Active { playlist, .. } => playlist,
        }
    }

    pub fn playlist_index(&self) -> Option<u32> {
        match self {
            Self::Idle => None,
            Self::Outgoing { playlist_index, .. }
            | Self::Incoming { playlist_index, .. }
            | Self::Active { playlist_index, .. } => Some(*playlist_index),
        }
    }
}

#[derive(Debug, Clone)]
pub enum AppEvent {
    Ready { ticket: InviteTicket, profile: Profile, endpoint_id: EndpointId, data_dir: PathBuf },
    Chats(Vec<ChatRecord>),
    Contacts(Vec<ContactRecord>),
    Messages { chat_id: ChatId, messages: Vec<MessageRecord> },
    IncomingMessage { chat_id: ChatId, message: MessageRecord },
    MessageDeliveryFailed { chat_id: ChatId, message_id: MessageId },
    PeerOnline { endpoint_id: EndpointId, display_name: String },
    PeerOffline { endpoint_id: EndpointId },
    Typing { chat_id: ChatId, endpoint_id: EndpointId, is_typing: bool },
    Profile(Profile),
    MediaReady { hash: [u8; 32], path: PathBuf },
    Call(CallPhase),
    CallStats { peer: EndpointId, stats: glyph_protocol::CallMediaStats },
    CallMediaSync { sender: EndpointId, sync: CallMediaSync },
    SharedMedia(SharedMediaPhase),
    ScreenShareChanged { peer: EndpointId, active: bool },
    VideoFrame { peer: EndpointId, width: u32, height: u32, rgba: Vec<u8> },
    ChatOpened(ChatId),
    SyncStatus(glyph_sync::SyncState),
    Store(StoreEvent),
    Error(String),
}

#[derive(Debug, Clone, Default)]
pub struct StoreBackupData {
    pub profile: Option<Profile>,
    pub chats: Option<Vec<ChatRecord>>,
    pub messages: Option<Vec<MessageRecord>>,
    pub contacts: Option<Vec<ContactRecord>>,
}

#[derive(Debug, Clone, Default)]
pub struct ImportReport {
    pub profile_imported: bool,
    pub chats_imported: usize,
    pub messages_imported: usize,
    pub contacts_imported: usize,
}

#[derive(Debug)]
pub enum AppCommand {
    UpdateProfile {
        display_name: String,
        bio: String,
        status: String,
        avatar_path: Option<PathBuf>,
    },
    AddContact(InviteTicket),
    StartDirectChat {
        peer: EndpointId,
    },
    StartSecretChat {
        peer: EndpointId,
    },
    SendText {
        chat_id: ChatId,
        body: String,
    },
    SendMedia {
        chat_id: ChatId,
        path: PathBuf,
    },
    RetryMessage {
        chat_id: ChatId,
        message_id: MessageId,
    },
    OpenChat(ChatId),
    DeleteChat(ChatId),
    DeleteContact(EndpointId),
    SetPresence(PresenceStatus),
    CreateGroup {
        title: String,
        members: Vec<EndpointId>,
    },
    InviteToGroup {
        chat_id: ChatId,
        members: Vec<EndpointId>,
    },
    MarkRead(ChatId),
    StartCall {
        chat_id: ChatId,
        video: bool,
    },
    AcceptCall,
    RejectCall,
    HangupCall,
    MuteCall {
        muted: bool,
    },
    SetScreenShare {
        enabled: bool,
    },
    SetSystemAudioShare {
        enabled: bool,
    },
    ControlCallMedia {
        action: glyph_protocol::CallMediaAction,
        blob_hash: [u8; 32],
        name: String,
        position_ms: u64,
        playlist: Vec<SharedMediaTrack>,
        playlist_index: u32,
    },
    InviteSharedMedia {
        chat_id: ChatId,
        playlist: Vec<SharedMediaTrack>,
        playlist_index: u32,
    },
    RespondSharedMediaInvite {
        accepted: bool,
    },
    EndSharedMediaSession,
    SetCameraEnabled {
        enabled: bool,
    },
    SetScreenShareCameraOverlay {
        enabled: bool,
        position: glyph_net::media::ScreenCameraPosition,
    },
    SetAudioDevices {
        input: Option<String>,
        output: Option<String>,
    },
    SetMediaConfig(glyph_protocol::MediaConfig),
    ExportStoreBackup {
        include_profile: bool,
        include_chats: bool,
        reply: tokio::sync::oneshot::Sender<crate::error::Result<StoreBackupData>>,
    },
    ImportStoreBackup {
        data: StoreBackupData,
        reply: tokio::sync::oneshot::Sender<crate::error::Result<ImportReport>>,
    },
    Shutdown,
}

#[cfg(test)]
mod tests {
    use super::*;
    use glyph_protocol::{CallId, CallMedia, ChatId, EndpointId};

    #[test]
    fn test_call_phase_helpers() {
        let peer = EndpointId([1u8; 32]);
        let chat_id = ChatId::random();
        let call_id = CallId::new();

        let idle = CallPhase::Idle;
        assert!(idle.is_idle());
        assert!(!idle.is_video());
        assert_eq!(idle.media(), None);
        assert_eq!(idle.peer(), None);
        assert_eq!(idle.chat_id(), None);
        assert_eq!(idle.call_id(), None);

        let audio_outgoing =
            CallPhase::Outgoing { call_id, chat_id, peer, media: CallMedia::Audio };
        assert!(!audio_outgoing.is_idle());
        assert!(!audio_outgoing.is_video());
        assert_eq!(audio_outgoing.media(), Some(CallMedia::Audio));
        assert_eq!(audio_outgoing.peer(), Some(peer));
        assert_eq!(audio_outgoing.chat_id(), Some(chat_id));
        assert_eq!(audio_outgoing.call_id(), Some(call_id));

        let video_active = CallPhase::Active {
            call_id,
            chat_id,
            peer,
            participants: vec![peer],
            media: CallMedia::AudioVideo,
            muted: true,
        };
        assert!(!video_active.is_idle());
        assert!(video_active.is_video());
        assert_eq!(video_active.media(), Some(CallMedia::AudioVideo));
        assert_eq!(video_active.peer(), Some(peer));
    }
}
