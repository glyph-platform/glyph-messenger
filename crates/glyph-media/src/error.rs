use thiserror::Error;

#[derive(Debug, Error)]
pub enum MediaError {
    #[error("audio codec: {0}")]
    Opus(#[from] rusty_opus::Error),

    #[error("io: {0}")]
    Io(#[from] std::io::Error),

    #[error("{0}")]
    Other(String),
}

pub type Result<T> = std::result::Result<T, MediaError>;
