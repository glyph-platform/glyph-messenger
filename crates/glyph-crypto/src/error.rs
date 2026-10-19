use thiserror::Error;

#[derive(Debug, Error)]
pub enum CryptoError {
    #[error("protocol: {0}")]
    Protocol(#[from] glyph_protocol::ProtocolError),
    #[error("invalid public key")]
    PublicKey,
    #[error("signature verification failed")]
    Signature,
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
    #[error("mls: {0}")]
    Mls(String),
    #[error("timestamp skew exceeded tolerance: envelope {0} ms, current {1} ms")]
    TimestampSkew(u64, u64),
    #[error("replay detected: nonce {0:?} already processed")]
    ReplayDetected([u8; 16]),
    #[error("p2p: {0}")]
    P2p(iroh_p2p_core::P2pError),
}

impl From<iroh_p2p_core::P2pError> for CryptoError {
    fn from(err: iroh_p2p_core::P2pError) -> Self {
        match err {
            iroh_p2p_core::P2pError::PublicKey(_) => CryptoError::PublicKey,
            iroh_p2p_core::P2pError::Signature(_) => CryptoError::Signature,
            iroh_p2p_core::P2pError::ReplayDetected(nonce) => CryptoError::ReplayDetected(nonce),
            iroh_p2p_core::P2pError::TimestampSkew { timestamp_ms, now_ms } => {
                CryptoError::TimestampSkew(timestamp_ms, now_ms)
            }
            iroh_p2p_core::P2pError::Io(e) => CryptoError::Io(e),
            other => CryptoError::P2p(other),
        }
    }
}

pub type Result<T> = std::result::Result<T, CryptoError>;
