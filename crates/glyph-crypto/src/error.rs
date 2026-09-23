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
}

pub type Result<T> = std::result::Result<T, CryptoError>;
