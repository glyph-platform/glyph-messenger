//! Identity and application-layer signatures.
//!
//! Transport confidentiality for 1:1 traffic is provided by iroh's QUIC/TLS
//! (the public n0 relays forward ciphertext they cannot decrypt). Gossip
//! payloads are visible to every member of a topic by design, so every
//! envelope is still signed with the sender's identity key to prevent
//! impersonation.

mod application;
mod error;
mod identity;
mod mls;
mod replay;

pub use application::EncryptedApplicationEnvelope;
pub use error::{CryptoError, Result};
pub use identity::{
    Identity, IdentityExt, sign_envelope, sign_ticket, verify, verify_envelope,
    verify_envelope_with_replay, verify_ticket,
};
pub use iroh_base::{PublicKey, SecretKey, Signature};
pub use iroh_p2p_core::{SignedTicket, WireSignature};
pub use mls::{AppliedMlsMessage, MlsAdd, MlsEngine, MlsPlaintext, PendingMlsSend};
pub use replay::{
    DEFAULT_CAPACITY, DEFAULT_MAX_CLOCK_SKEW_MS, DEFAULT_MAX_FUTURE_SKEW_MS,
    DEFAULT_MAX_PAST_AGE_MS, ReplayFilter,
};
