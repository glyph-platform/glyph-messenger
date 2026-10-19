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
    #[error("Сервер синхронизации недоступен. Сообщение не может быть доставлено.")]
    ServerUnavailable,
    #[error("{0}")]
    Other(String),
}

impl From<iroh_p2p_core::P2pError> for CoreError {
    fn from(err: iroh_p2p_core::P2pError) -> Self {
        Self::Crypto(glyph_crypto::CryptoError::from(err))
    }
}

impl CoreError {
    pub fn is_already_running(&self) -> bool {
        match self {
            Self::Store(e) => e.is_already_open(),
            _ => false,
        }
    }

    pub fn is_server_unavailable(&self) -> bool {
        matches!(self, Self::ServerUnavailable)
    }
}

pub type Result<T> = std::result::Result<T, CoreError>;
