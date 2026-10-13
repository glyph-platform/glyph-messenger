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
    VideoFrameReceived { peer: EndpointId, width: u32, height: u32, rgba: Vec<u8> },
    Error { message: String },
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
    MuteCall {
        muted: bool,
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
