use crate::ids::{BlobHash, CallId, ChatId, EndpointId, MessageId};

pub const PROTOCOL_VERSION: u16 = 1;
pub const ALPN: &[u8] = b"glyph/dm/1";
pub const CALL_ALPN: &[u8] = b"glyph/call/1";
pub const SECRET_ALPN: &[u8] = b"glyph/secret/1";
pub const SYNC_ALPN: &[u8] = b"glyph/sync/1";

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize, Default,
)]
pub enum ChatType {
    #[default]
    CloudDirect,
    CloudGroup,
    P2PSecret,
    P2PGroup,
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
            Self::P2PGroup => "p2p_group",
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
pub struct ServerEnvelopeAck {
    pub chat_id: ChatId,
    pub seq_id: u64,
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

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct KeyPackageQuery {
    pub endpoint_id: EndpointId,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct KeyPackageResponse {
    pub endpoint_id: EndpointId,
    pub key_package: Option<Vec<u8>>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct BlobUpload {
    pub hash: BlobHash,
    pub data: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct BlobQuery {
    pub hash: BlobHash,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct BlobResponse {
    pub hash: BlobHash,
    pub data: Option<Vec<u8>>,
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum CallMedia {
    Audio,
    AudioVideo,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum CallMediaAction {
    Load,
    Play,
    Pause,
    Seek,
    Stop,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SharedMediaTrack {
    pub blob_hash: BlobHash,
    pub name: String,
}

impl SharedMediaTrack {
    pub fn new(blob_hash: BlobHash, name: String) -> Self {
        Self { blob_hash, name }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[non_exhaustive]
pub struct CallMediaSync {
    pub call_id: CallId,
    pub blob_hash: BlobHash,
    pub name: String,
    pub action: CallMediaAction,
    pub position_ms: u64,
    pub starts_at_ms: u64,
    pub playlist: Vec<SharedMediaTrack>,
    pub playlist_index: u32,
}

impl CallMediaSync {
    pub fn new(
        call_id: CallId,
        blob_hash: BlobHash,
        name: String,
        action: CallMediaAction,
        position_ms: u64,
        starts_at_ms: u64,
        playlist: Vec<SharedMediaTrack>,
        playlist_index: u32,
    ) -> Self {
        Self {
            call_id,
            blob_hash,
            name,
            action,
            position_ms,
            starts_at_ms,
            playlist,
            playlist_index,
        }
    }
}

#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    Default,
    serde::Serialize,
    serde::Deserialize,
    strum::IntoStaticStr,
    strum::EnumString,
    strum::VariantArray,
)]
#[strum(serialize_all = "snake_case")]
#[serde(rename_all = "snake_case")]
pub enum AudioChannelsMode {
    #[default]
    Auto,
    Mono,
    Stereo,
}

impl AudioChannelsMode {
    pub fn channels(self) -> u16 {
        match self {
            Self::Auto | Self::Mono => 1,
            Self::Stereo => 2,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "Авто (1 канал · оптимизировано)",
            Self::Mono => "Моно (1 канал · чистая речь)",
            Self::Stereo => "Стерео (2 канала · музыка/студия)",
        }
    }

    pub fn as_key(self) -> &'static str {
        self.into()
    }

    pub fn from_key(key: &str) -> Self {
        key.parse().unwrap_or_default()
    }
}

#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    Default,
    serde::Serialize,
    serde::Deserialize,
    strum::IntoStaticStr,
    strum::EnumString,
    strum::VariantArray,
)]
#[strum(serialize_all = "snake_case")]
#[serde(rename_all = "snake_case")]
pub enum AudioQualityMode {
    #[default]
    Auto,
    Low,
    Standard,
    High,
    Studio,
    Ultra,
}

impl AudioQualityMode {
    pub fn bitrate_bps(self, channels: u16) -> i32 {
        match self {
            Self::Auto => {
                if channels >= 2 {
                    64_000
                } else {
                    24_000
                }
            }
            Self::Low => 16_000,
            Self::Standard => 24_000,
            Self::High => 32_000,
            Self::Studio => 64_000,
            Self::Ultra => 128_000,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "Авто (24–32 кбит/с VoIP)",
            Self::Low => "Экономное (16 кбит/с · слабый интернет)",
            Self::Standard => "Стандартное (24 кбит/с · чистая речь)",
            Self::High => "Высокое (32 кбит/с · насыщенный голос)",
            Self::Studio => "Студийное (64 кбит/с · Fullband 20 кГц)",
            Self::Ultra => "Максимальное (128 кбит/с · Hi-Fi Стерео)",
        }
    }

    pub fn as_key(self) -> &'static str {
        self.into()
    }

    pub fn from_key(key: &str) -> Self {
        key.parse().unwrap_or_default()
    }
}

#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    Default,
    serde::Serialize,
    serde::Deserialize,
    strum::IntoStaticStr,
    strum::EnumString,
    strum::VariantArray,
)]
#[strum(serialize_all = "snake_case")]
#[serde(rename_all = "snake_case")]
pub enum VideoQualityMode {
    #[default]
    Auto,
    Sd480p,
    Hd720p,
    Fhd1080p,
}

impl VideoQualityMode {
    pub fn dimensions(self) -> (usize, usize) {
        match self {
            Self::Auto | Self::Sd480p => (640, 480),
            Self::Hd720p => (1280, 720),
            Self::Fhd1080p => (1920, 1080),
        }
    }

    pub fn target_bitrate_kbps(self) -> u32 {
        match self {
            Self::Auto => 800,
            Self::Sd480p => 600,
            Self::Hd720p => 1500,
            Self::Fhd1080p => 3000,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "Авто (640x480 @ 30 FPS)",
            Self::Sd480p => "SD 480p (640x480 · 30 FPS)",
            Self::Hd720p => "HD 720p (1280x720 · 30 FPS)",
            Self::Fhd1080p => "Full HD 1080p (1920x1080 · 30 FPS)",
        }
    }

    pub fn as_key(self) -> &'static str {
        self.into()
    }

    pub fn from_key(key: &str) -> Self {
        key.parse().unwrap_or_default()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FilterKind {
    NoiseReduction,
    HighPass,
    Compressor,
    Limiter,
}

impl FilterKind {
    pub fn default_ffmpeg_name(self) -> &'static str {
        match self {
            Self::NoiseReduction => "afftdn",
            Self::HighPass => "highpass",
            Self::Compressor => "acompressor",
            Self::Limiter => "alimiter",
        }
    }

    pub fn default_title(self) -> &'static str {
        match self {
            Self::NoiseReduction => "FFT Шумоподавление",
            Self::HighPass => "Срез низких частот (Highpass)",
            Self::Compressor => "Динамический компрессор",
            Self::Limiter => "Авто-нормализация и Лимитер",
        }
    }

    pub fn default_description(self) -> &'static str {
        match self {
            Self::NoiseReduction => "Устраняет фоновый шум кулеров, статику и гул помещения",
            Self::HighPass => "Срезает паразитный гул ниже 80 Гц и задувание микрофона",
            Self::Compressor => "Выравнивает громкость тихой и громкой речи (атака 20 мс)",
            Self::Limiter => "Предотвращает клиппинг и перегрузку на громких пиках",
        }
    }

    pub fn default_details(self) -> &'static str {
        match self {
            Self::NoiseReduction => "Подавление шума: -25 dB",
            Self::HighPass => "Частота среза: 80 Гц",
            Self::Compressor => "Порог: -18 dB, Сжатие: 4:1",
            Self::Limiter => "Целевой уровень: -1.5 dBFS",
        }
    }
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct AudioFilterItem {
    pub id: String,
    pub kind: FilterKind,
    pub name: String,
    pub ffmpeg_name: String,
    pub description: String,
    pub enabled: bool,
    pub intensity: f32,
    pub details: String,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct FfmpegFilterPipeline {
    pub enabled: bool,
    pub filters: Vec<AudioFilterItem>,
}

impl Default for FfmpegFilterPipeline {
    fn default() -> Self {
        Self::reference_preset()
    }
}

impl FfmpegFilterPipeline {
    /// Reference benchmark pipeline (эталонная реализация обработки).
    pub fn reference_preset() -> Self {
        Self {
            enabled: true,
            filters: vec![
                AudioFilterItem {
                    id: "filter-noise".into(),
                    kind: FilterKind::NoiseReduction,
                    name: FilterKind::NoiseReduction.default_title().into(),
                    ffmpeg_name: FilterKind::NoiseReduction.default_ffmpeg_name().into(),
                    description: FilterKind::NoiseReduction.default_description().into(),
                    enabled: true,
                    intensity: 0.75,
                    details: FilterKind::NoiseReduction.default_details().into(),
                },
                AudioFilterItem {
                    id: "filter-highpass".into(),
                    kind: FilterKind::HighPass,
                    name: FilterKind::HighPass.default_title().into(),
                    ffmpeg_name: FilterKind::HighPass.default_ffmpeg_name().into(),
                    description: FilterKind::HighPass.default_description().into(),
                    enabled: true,
                    intensity: 0.50,
                    details: FilterKind::HighPass.default_details().into(),
                },
                AudioFilterItem {
                    id: "filter-compressor".into(),
                    kind: FilterKind::Compressor,
                    name: FilterKind::Compressor.default_title().into(),
                    ffmpeg_name: FilterKind::Compressor.default_ffmpeg_name().into(),
                    description: FilterKind::Compressor.default_description().into(),
                    enabled: true,
                    intensity: 0.60,
                    details: FilterKind::Compressor.default_details().into(),
                },
                AudioFilterItem {
                    id: "filter-limiter".into(),
                    kind: FilterKind::Limiter,
                    name: FilterKind::Limiter.default_title().into(),
                    ffmpeg_name: FilterKind::Limiter.default_ffmpeg_name().into(),
                    description: FilterKind::Limiter.default_description().into(),
                    enabled: true,
                    intensity: 0.80,
                    details: FilterKind::Limiter.default_details().into(),
                },
            ],
        }
    }

    pub fn reset_to_reference(&mut self) {
        *self = Self::reference_preset();
    }

    pub fn move_up(&mut self, index: usize) -> bool {
        if index > 0 && index < self.filters.len() {
            self.filters.swap(index, index - 1);
            true
        } else {
            false
        }
    }

    pub fn is_reference(&self) -> bool {
        *self == Self::reference_preset()
    }

    pub fn reorder(&mut self, from: usize, to: usize) -> bool {
        if from < self.filters.len() && to < self.filters.len() && from != to {
            let item = self.filters.remove(from);
            self.filters.insert(to, item);
            true
        } else {
            false
        }
    }

    pub fn move_down(&mut self, index: usize) -> bool {
        if index + 1 < self.filters.len() {
            self.filters.swap(index, index + 1);
            true
        } else {
            false
        }
    }

    pub fn to_filtergraph_desc(&self) -> String {
        if !self.enabled {
            return "Bypass (фильтры выключены)".to_string();
        }
        let active: Vec<String> =
            self.filters.iter().filter(|f| f.enabled).map(|f| f.ffmpeg_name.clone()).collect();
        if active.is_empty() {
            "Bypass (все выключены)".to_string()
        } else {
            active.join(" -> ")
        }
    }
}

#[derive(Debug, Clone, PartialEq, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct MediaConfig {
    pub audio_channels: AudioChannelsMode,
    pub audio_quality: AudioQualityMode,
    pub video_quality: VideoQualityMode,
    pub ffmpeg_filters: FfmpegFilterPipeline,
}

#[derive(Debug, Clone, PartialEq, Default, serde::Serialize, serde::Deserialize)]
pub struct CallMediaStats {
    pub audio_tx_bitrate_kbps: u32,
    pub audio_tx_channels: u8,
    pub audio_tx_sample_rate: u32,
    pub audio_tx_packets_per_sec: u32,

    pub audio_rx_bitrate_kbps: u32,
    pub audio_rx_channels: u8,
    pub audio_rx_packets_per_sec: u32,
    pub audio_rx_loss_percent: f32,
    pub audio_jitter_ms: u32,

    pub video_tx_enabled: bool,
    pub video_tx_width: u32,
    pub video_tx_height: u32,
    pub video_tx_fps: u32,
    pub video_tx_bitrate_kbps: u32,
    pub video_tx_encoder: String,

    pub video_rx_enabled: bool,
    pub video_rx_width: u32,
    pub video_rx_height: u32,
    pub video_rx_fps: u32,
    pub video_rx_bitrate_kbps: u32,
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
    CallMediaSync(CallMediaSync),
    SharedMediaInvite {
        session_id: CallId,
        chat_id: ChatId,
        playlist: Vec<SharedMediaTrack>,
        playlist_index: u32,
    },
    SharedMediaInviteResponse {
        session_id: CallId,
        accepted: bool,
    },
    SharedMediaEnd {
        session_id: CallId,
    },
    MlsKeyPackage {
        package: Vec<u8>,
    },
    Mls {
        chat_id: ChatId,
        wire: Vec<u8>,
        ratchet_tree: Vec<u8>,
    },
    SyncRequest(SyncRequest),
    SyncResponse(SyncResponse),
    KeyUpload(KeyPackageUpload),
    KeyQuery(KeyPackageQuery),
    KeyResponse(KeyPackageResponse),
    ServerEnvelope(ServerEnvelope),
    ServerEnvelopeAck(ServerEnvelopeAck),
    BlobUpload(BlobUpload),
    BlobUploadAck(BlobHash),
    BlobQuery(BlobQuery),
    BlobResponse(BlobResponse),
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
            Self::CallMediaSync(_) => "call_media_sync",
            Self::SharedMediaInvite { .. } => "shared_media_invite",
            Self::SharedMediaInviteResponse { .. } => "shared_media_invite_response",
            Self::SharedMediaEnd { .. } => "shared_media_end",
            Self::MlsKeyPackage { .. } => "mls_key_package",
            Self::Mls { .. } => "mls",
            Self::SyncRequest(_) => "sync_request",
            Self::SyncResponse(_) => "sync_response",
            Self::KeyUpload(_) => "key_upload",
            Self::KeyQuery(_) => "key_query",
            Self::KeyResponse(_) => "key_response",
            Self::ServerEnvelope(_) => "server_envelope",
            Self::ServerEnvelopeAck(_) => "server_envelope_ack",
            Self::BlobUpload(_) => "blob_upload",
            Self::BlobUploadAck(_) => "blob_upload_ack",
            Self::BlobQuery(_) => "blob_query",
            Self::BlobResponse(_) => "blob_response",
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_audio_channels_mode() {
        assert_eq!(AudioChannelsMode::Auto.channels(), 1);
        assert_eq!(AudioChannelsMode::Mono.channels(), 1);
        assert_eq!(AudioChannelsMode::Stereo.channels(), 2);
        assert_eq!(AudioChannelsMode::from_key("stereo"), AudioChannelsMode::Stereo);
        assert_eq!(AudioChannelsMode::from_key("mono"), AudioChannelsMode::Mono);
        assert_eq!(AudioChannelsMode::from_key("auto"), AudioChannelsMode::Auto);
    }

    #[test]
    fn test_audio_quality_bitrate() {
        assert_eq!(AudioQualityMode::Low.bitrate_bps(1), 16_000);
        assert_eq!(AudioQualityMode::Standard.bitrate_bps(1), 24_000);
        assert_eq!(AudioQualityMode::High.bitrate_bps(1), 32_000);
        assert_eq!(AudioQualityMode::Studio.bitrate_bps(1), 64_000);
        assert_eq!(AudioQualityMode::Ultra.bitrate_bps(2), 128_000);
        assert_eq!(AudioQualityMode::Auto.bitrate_bps(1), 24_000);
        assert_eq!(AudioQualityMode::Auto.bitrate_bps(2), 64_000);
    }

    #[test]
    fn test_video_quality_modes() {
        assert_eq!(VideoQualityMode::Sd480p.dimensions(), (640, 480));
        assert_eq!(VideoQualityMode::Hd720p.dimensions(), (1280, 720));
        assert_eq!(VideoQualityMode::Fhd1080p.dimensions(), (1920, 1080));
        assert_eq!(VideoQualityMode::Hd720p.target_bitrate_kbps(), 1500);
    }

    #[test]
    fn test_ffmpeg_filter_pipeline_reference() {
        let mut pipeline = FfmpegFilterPipeline::default();
        assert!(pipeline.enabled);
        assert!(pipeline.is_reference());
        assert_eq!(pipeline.filters.len(), 4);

        // Move first down
        assert!(pipeline.move_down(0));
        assert!(!pipeline.is_reference());
        assert_eq!(pipeline.filters[0].kind, FilterKind::HighPass);
        assert_eq!(pipeline.filters[1].kind, FilterKind::NoiseReduction);

        // Move back up
        assert!(pipeline.move_up(1));
        assert!(pipeline.is_reference());

        // Reorder
        assert!(pipeline.reorder(0, 3));
        assert!(!pipeline.is_reference());

        // Reset to reference implementation
        pipeline.reset_to_reference();
        assert!(pipeline.is_reference());
        assert_eq!(pipeline.filters[0].kind, FilterKind::NoiseReduction);
        assert_eq!(pipeline.filters[1].kind, FilterKind::HighPass);
        assert_eq!(pipeline.filters[2].kind, FilterKind::Compressor);
        assert_eq!(pipeline.filters[3].kind, FilterKind::Limiter);
        assert_eq!(pipeline.to_filtergraph_desc(), "afftdn -> highpass -> acompressor -> alimiter");

        // Disable pipeline (bypass)
        pipeline.enabled = false;
        assert_eq!(pipeline.to_filtergraph_desc(), "Bypass (фильтры выключены)");
    }
}
