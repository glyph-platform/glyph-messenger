use glyph_protocol::{ChatId, EndpointId, Envelope, InviteTicket};

#[derive(Debug, Clone)]
pub enum NetEvent {
    Listening { endpoint_id: EndpointId, ticket: InviteTicket },
    Incoming { envelope: Envelope, packed: Vec<u8>, via_gossip: bool },
    PeerOnline { endpoint_id: EndpointId, display_name: String },
    PeerOffline { endpoint_id: EndpointId },
    GossipJoined { chat_id: ChatId },
    FileStored { hash: [u8; 32], size: u64 },
    BlobReady { hash: [u8; 32], path: std::path::PathBuf },
    CallConnected { peer: EndpointId },
    CallEnded { peer: EndpointId },
    CallStats { peer: EndpointId, stats: glyph_protocol::CallMediaStats },
    ScreenShareChanged { peer: EndpointId, active: bool },
    Error { message: String },
}

#[derive(Debug, Clone)]
pub struct VideoFrame {
    pub peer: EndpointId,
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

pub enum NetCommand {
    SendDirect {
        peer: EndpointId,
        packed: Vec<u8>,
        reply: Option<tokio::sync::oneshot::Sender<crate::error::Result<()>>>,
    },
    Connect {
        ticket: InviteTicket,
    },
    JoinGroup {
        chat_id: ChatId,
        bootstrap: Vec<EndpointId>,
    },
    Broadcast {
        chat_id: ChatId,
        packed: Vec<u8>,
    },
    PutBlob {
        bytes: Vec<u8>,
        reply: tokio::sync::oneshot::Sender<std::result::Result<[u8; 32], String>>,
    },
    PutBlobFile {
        path: std::path::PathBuf,
        reply: tokio::sync::oneshot::Sender<std::result::Result<[u8; 32], String>>,
    },
    FetchBlob {
        hash: [u8; 32],
        from: EndpointId,
        fallback: Option<EndpointId>,
        dest: std::path::PathBuf,
    },
    DialCall {
        peer: EndpointId,
        media: glyph_protocol::CallMedia,
    },
    PrepareCall {
        peer: EndpointId,
        media: glyph_protocol::CallMedia,
    },
    HangupCall,
    HangupPeer {
        peer: EndpointId,
    },
    MuteCall {
        muted: bool,
    },
    SetScreenShare {
        enabled: bool,
    },
    SetSystemAudioShare {
        enabled: bool,
    },
    SetCameraEnabled {
        enabled: bool,
    },
    SetScreenShareCameraOverlay {
        enabled: bool,
        position: glyph_media::ScreenCameraPosition,
    },
    SetAudioDevices {
        input: Option<String>,
        output: Option<String>,
    },
    SetMediaConfig {
        config: glyph_protocol::MediaConfig,
    },
    Shutdown,
}
