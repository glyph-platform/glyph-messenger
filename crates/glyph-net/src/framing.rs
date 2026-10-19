use tokio::io::{AsyncRead, AsyncWrite};

use crate::error::Result;

pub use iroh_p2p_core::framing::{DEFAULT_MAX_FRAME_SIZE, read_bincode_msg, write_bincode_msg};

pub const MAX_FRAME: usize = 1_048_576;

pub async fn write_frame<W: AsyncWrite + Unpin>(writer: &mut W, bytes: &[u8]) -> Result<()> {
    iroh_p2p_core::framing::write_frame(writer, bytes).await.map_err(Into::into)
}

pub async fn read_frame<R: AsyncRead + Unpin>(reader: &mut R) -> Result<Vec<u8>> {
    iroh_p2p_core::framing::read_frame(reader, MAX_FRAME).await.map_err(Into::into)
}
