use thiserror::Error;

#[derive(Debug, Error)]
pub enum ProtocolError {
    #[error("capnp encode/decode: {0}")]
    Capnp(#[from] capnp::Error),
    #[error("capnp schema: {0}")]
    Schema(#[from] capnp::NotInSchema),
    #[error("invalid field `{0}`")]
    InvalidField(&'static str),
    #[error("unsupported protocol version {0}")]
    Version(u16),
    #[error("malformed ticket")]
    Ticket,
    #[error("utf-8: {0}")]
    Utf8(#[from] std::str::Utf8Error),
}

pub type Result<T> = std::result::Result<T, ProtocolError>;
