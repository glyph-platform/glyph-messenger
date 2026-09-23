//! Identity and application-layer signatures.
//!
//! Transport confidentiality for 1:1 traffic is provided by iroh's QUIC/TLS
//! (the public n0 relays forward ciphertext they cannot decrypt). Gossip
//! payloads are visible to every member of a topic by design, so every
//! envelope is still signed with the sender's identity key to prevent
//! impersonation.

mod error;
mod identity;
mod mls;

pub use error::{CryptoError, Result};
pub use identity::{Identity, verify, verify_envelope, verify_ticket};
pub use iroh_base::{PublicKey, SecretKey, Signature};
pub use mls::{MlsAdd, MlsEngine, MlsPlaintext};
