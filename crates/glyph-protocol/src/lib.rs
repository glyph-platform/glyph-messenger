//! Glyph wire protocol: Cap'n Proto schemas, identifiers, and codecs.
//!
//! The crate has no networking dependency. Higher layers sign envelopes with
//! [`glyph_crypto`] and send the packed bytes over iroh QUIC streams or gossip.

capnp::generated_code!(pub mod glyph_capnp);

pub use glyph_capnp::{
    envelope as envelope_capnp, invite_ticket as invite_ticket_capnp, payload as payload_capnp,
};

mod codec;
mod error;
mod ids;
mod ticket;
mod types;

pub use ticket::TICKET_PREFIX;

pub const MAX_FRAME: usize = 16_777_216; // 16MB max frame/batch

pub use codec::{
    decode_envelope, decode_payload, decode_ticket, encode_envelope, encode_payload, encode_ticket,
    envelope_sign_bytes, ticket_sign_bytes,
};
pub use error::{ProtocolError, Result};
pub use ids::{
    BlobHash, CHAT_ID_LEN, CallId, ChatId, ENDPOINT_ID_LEN, EndpointId, HASH_LEN, MESSAGE_ID_LEN,
    MessageId, NONCE_LEN, SIGNATURE_LEN,
};
pub use types::{
    ALPN, Attachment, AudioChannelsMode, AudioFilterItem, AudioQualityMode, BlobQuery,
    BlobResponse, BlobUpload, CALL_ALPN, CallMedia, CallMediaAction, CallMediaStats, CallMediaSync,
    ChatCursor, ChatType, Envelope, FfmpegFilterPipeline, FilterKind, InviteTicket,
    KeyPackageQuery, KeyPackageResponse, KeyPackageUpload, MediaConfig, PROTOCOL_VERSION, Payload,
    PresenceStatus, ReceiptKind, SECRET_ALPN, SYNC_ALPN, ServerEnvelope, ServerEnvelopeAck,
    SharedMediaTrack, SyncRequest, SyncResponse, VideoQualityMode, unix_now_ms,
};
