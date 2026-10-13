use thiserror::Error;

#[derive(Debug, Error)]
pub enum CoreError {
    #[error("protocol: {0}")]
    Protocol(#[from] glyph_protocol::ProtocolError),
    #[error("crypto: {0}")]
    Crypto(#[from] glyph_crypto::CryptoError),
    #[error("store: {0}")]
    Store(#[from] glyph_store::StoreError),
    #[error("net: {0}")]
    Net(#[from] glyph_net::NetError),
    #[error("encryption is not ready for chat {0}")]
    MlsNotReady(glyph_protocol::ChatId),
    #[error("{0}")]
    Other(String),
}

impl CoreError {
    pub fn is_already_running(&self) -> bool {
        match self {
            Self::Store(e) => e.is_already_open(),
            _ => false,
        }
    }
}

pub type Result<T> = std::result::Result<T, CoreError>;
