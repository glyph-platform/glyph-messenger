use thiserror::Error;

#[derive(Debug, Error)]
pub enum NetError {
    #[error("protocol: {0}")]
    Protocol(#[from] glyph_protocol::ProtocolError),
    #[error("crypto: {0}")]
    Crypto(#[from] glyph_crypto::CryptoError),
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
    #[error("connect: {0}")]
    Connect(String),
    #[error("closed")]
    Closed,
    #[error("peer not connected")]
    NotConnected,
    #[error("p2p: {0}")]
    P2p(#[from] iroh_p2p_core::P2pError),
    #[error("media: {0}")]
    Media(#[from] glyph_media::MediaError),
    #[error("{0}")]
    Other(String),
}

pub type Result<T> = std::result::Result<T, NetError>;

impl From<iroh::endpoint::BindError> for NetError {
    fn from(err: iroh::endpoint::BindError) -> Self {
        Self::Connect(err.to_string())
    }
}
