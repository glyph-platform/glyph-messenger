//! Iroh-backed networking for Glyph.
//!
//! ALPNs on one [`iroh::Endpoint`]:
//! - `glyph/dm/1` — signed 1:1 streams
//! - `glyph/call/1` — voice media
//! - iroh-gossip — group rooms
//! - iroh-blobs — BLAKE3 file transfer

mod addr;
mod blobs;
mod call;
mod delivery_verification;
mod dm;
mod error;
mod events;
pub mod framing;
mod gossip;
pub use glyph_media as media;
mod node;
pub mod relay;

pub use addr::{
    addrs_equal_enough, describe_addr, endpoint_addr_from_ticket, glyph_id, iroh_id,
    ticket_from_endpoint,
};
pub use error::{NetError, Result};
pub use events::{NetCommand, NetEvent, VideoFrame};
pub use media::{
    AudioDecoder, AudioEncoder, Av1Decoder, Av1Encoder, DecodedVideoFrame, EncodedVideoPacket,
    H264Decoder, H264Encoder, JitterBuffer, JitterOutput, VideoDecoder, VideoEncoder,
};
pub use node::default_data_dir;
pub use node::{Node, NodeConfig};
