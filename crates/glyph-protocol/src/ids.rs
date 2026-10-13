//! Strong identifiers used on the wire and in storage.

use std::fmt;
use std::str::FromStr;

use crate::error::{ProtocolError, Result};

pub const ENDPOINT_ID_LEN: usize = 32;
pub const CHAT_ID_LEN: usize = 32;
pub const MESSAGE_ID_LEN: usize = 16;
pub const NONCE_LEN: usize = 16;
pub const HASH_LEN: usize = 32;
pub const SIGNATURE_LEN: usize = 64;

/// 32-byte iroh endpoint id / ed25519 public key.
#[derive(
    Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
pub struct EndpointId(pub [u8; ENDPOINT_ID_LEN]);

/// Deterministic 1:1 chat id, or random gossip topic for groups.
#[derive(
    Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
pub struct ChatId(pub [u8; CHAT_ID_LEN]);

/// Time-ordered UUID v7 stored as 16 raw bytes.
#[derive(
    Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
pub struct MessageId(pub [u8; MESSAGE_ID_LEN]);

/// Random 16-byte call identifier, unique per ringing session.
#[derive(
    Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
pub struct CallId(pub [u8; MESSAGE_ID_LEN]);

#[derive(Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct BlobHash(pub [u8; HASH_LEN]);

impl EndpointId {
    pub fn from_slice(bytes: &[u8]) -> Result<Self> {
        parse_fixed(bytes, "endpoint id").map(Self)
    }

    pub fn as_bytes(&self) -> &[u8; ENDPOINT_ID_LEN] {
        &self.0
    }

    pub fn fmt_short(&self) -> String {
        hex_prefix(&self.0, 4)
    }
}

impl ChatId {
    pub fn from_slice(bytes: &[u8]) -> Result<Self> {
        parse_fixed(bytes, "chat id").map(Self)
    }

    /// Direct-message chat id: `blake3("glyph-dm-v1" || min(a,b) || max(a,b))`.
    pub fn direct(a: EndpointId, b: EndpointId) -> Self {
        let (lo, hi) = if a.0 <= b.0 { (a.0, b.0) } else { (b.0, a.0) };
        let mut hasher = blake3::Hasher::new();
        hasher.update(b"glyph-dm-v1");
        hasher.update(&lo);
        hasher.update(&hi);
        Self(*hasher.finalize().as_bytes())
    }

    /// Secret P2P chat id: `blake3("glyph-secret-v1" || min(a,b) || max(a,b))`.
    pub fn secret(a: EndpointId, b: EndpointId) -> Self {
        let (lo, hi) = if a.0 <= b.0 { (a.0, b.0) } else { (b.0, a.0) };
        let mut hasher = blake3::Hasher::new();
        hasher.update(b"glyph-secret-v1");
        hasher.update(&lo);
        hasher.update(&hi);
        Self(*hasher.finalize().as_bytes())
    }

    pub fn random() -> Self {
        Self(random_array())
    }

    pub fn as_bytes(&self) -> &[u8; CHAT_ID_LEN] {
        &self.0
    }

    pub fn fmt_short(&self) -> String {
        hex_prefix(&self.0, 4)
    }
}

impl MessageId {
    pub fn new() -> Self {
        let uuid = uuid::Uuid::now_v7();
        Self(*uuid.as_bytes())
    }

    pub fn from_slice(bytes: &[u8]) -> Result<Self> {
        parse_fixed(bytes, "message id").map(Self)
    }

    pub fn as_bytes(&self) -> &[u8; MESSAGE_ID_LEN] {
        &self.0
    }
}

impl Default for MessageId {
    fn default() -> Self {
        Self::new()
    }
}

impl CallId {
    pub fn new() -> Self {
        Self(MessageId::new().0)
    }

    pub fn from_slice(bytes: &[u8]) -> Result<Self> {
        parse_fixed(bytes, "call id").map(Self)
    }

    pub fn as_bytes(&self) -> &[u8; MESSAGE_ID_LEN] {
        &self.0
    }
}

impl Default for CallId {
    fn default() -> Self {
        Self::new()
    }
}

impl BlobHash {
    pub fn from_slice(bytes: &[u8]) -> Result<Self> {
        parse_fixed(bytes, "blob hash").map(Self)
    }

    pub fn of(bytes: &[u8]) -> Self {
        Self(*blake3::hash(bytes).as_bytes())
    }
}

impl fmt::Debug for EndpointId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "EndpointId({})", self.fmt_short())
    }
}

impl fmt::Display for EndpointId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&hex_encode(&self.0))
    }
}

impl FromStr for EndpointId {
    type Err = ProtocolError;

    fn from_str(s: &str) -> Result<Self> {
        let bytes = hex_decode(s).ok_or(ProtocolError::InvalidField("endpoint id"))?;
        Self::from_slice(&bytes)
    }
}

impl fmt::Debug for ChatId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "ChatId({})", self.fmt_short())
    }
}

impl fmt::Display for ChatId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&hex_encode(&self.0))
    }
}

impl FromStr for ChatId {
    type Err = ProtocolError;

    fn from_str(s: &str) -> Result<Self> {
        let bytes = hex_decode(s).ok_or(ProtocolError::InvalidField("chat id"))?;
        Self::from_slice(&bytes)
    }
}

impl fmt::Debug for MessageId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "MessageId({})", hex_prefix(&self.0, 4))
    }
}

impl fmt::Display for MessageId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&hex_encode(&self.0))
    }
}

impl FromStr for MessageId {
    type Err = ProtocolError;

    fn from_str(s: &str) -> Result<Self> {
        let bytes = hex_decode(s).ok_or(ProtocolError::InvalidField("message id"))?;
        Self::from_slice(&bytes)
    }
}

impl fmt::Debug for CallId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "CallId({})", hex_prefix(&self.0, 4))
    }
}

impl fmt::Debug for BlobHash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "BlobHash({})", hex_prefix(&self.0, 4))
    }
}

impl fmt::Display for BlobHash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&hex_encode(&self.0))
    }
}

impl FromStr for BlobHash {
    type Err = ProtocolError;

    fn from_str(s: &str) -> Result<Self> {
        let bytes = hex_decode(s).ok_or(ProtocolError::InvalidField("blob hash"))?;
        Self::from_slice(&bytes)
    }
}

pub fn random_array<const N: usize>() -> [u8; N] {
    let mut buf = [0u8; N];
    getrandom(&mut buf);
    buf
}

fn getrandom(buf: &mut [u8]) {
    // uuid v7 / blake3 already pull in getrandom transitively; keep this
    // crate free of extra RNG deps by using uuid's rng via a fresh v4.
    // For nonces we prefer OS entropy: fill from successive UUIDs.
    let mut offset = 0;
    while offset < buf.len() {
        let bytes = *uuid::Uuid::new_v4().as_bytes();
        let n = (buf.len() - offset).min(16);
        buf[offset..offset + n].copy_from_slice(&bytes[..n]);
        offset += n;
    }
}

fn parse_fixed<const N: usize>(bytes: &[u8], field: &'static str) -> Result<[u8; N]> {
    bytes.try_into().map_err(|_| ProtocolError::InvalidField(field))
}

fn hex_encode(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn hex_prefix(bytes: &[u8], n: usize) -> String {
    hex_encode(&bytes[..n.min(bytes.len())])
}

fn hex_decode(s: &str) -> Option<Vec<u8>> {
    let s = s.trim();
    if !s.len().is_multiple_of(2) {
        return None;
    }
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).ok()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn direct_chat_id_is_commutative() {
        let a = EndpointId([1u8; 32]);
        let b = EndpointId([2u8; 32]);
        assert_eq!(ChatId::direct(a, b), ChatId::direct(b, a));
        assert_ne!(ChatId::direct(a, b), ChatId::direct(a, a));
    }

    #[test]
    fn id_hex_display_and_from_str() {
        let chat_id = ChatId::random();
        let s = chat_id.to_string();
        assert_eq!(s.parse::<ChatId>().unwrap(), chat_id);

        let msg_id = MessageId::new();
        let ms = msg_id.to_string();
        assert_eq!(ms.parse::<MessageId>().unwrap(), msg_id);

        let blob = BlobHash([42u8; 32]);
        let bs = blob.to_string();
        assert_eq!(bs.parse::<BlobHash>().unwrap(), blob);
    }
}
