//! Application envelopes can only be constructed by successful MLS encryption.
use crate::{MlsEngine, Result};
use glyph_protocol::{ChatId, EndpointId, ServerEnvelope};

/// No raw-byte constructor or deserializer is provided.
///
/// ```compile_fail
/// use glyph_crypto::EncryptedApplicationEnvelope;
/// let envelope = EncryptedApplicationEnvelope { chat_id: todo!(), ciphertext: vec![] };
/// ```
#[derive(Debug, Clone)]
pub struct EncryptedApplicationEnvelope {
    pub(crate) chat_id: ChatId,
    pub(crate) ciphertext: Vec<u8>,
}

impl MlsEngine {
    pub fn encrypt_application(
        &mut self,
        chat_id: ChatId,
        plaintext: &[u8],
    ) -> Result<EncryptedApplicationEnvelope> {
        let ciphertext = self.encrypt(chat_id, plaintext)?;
        Ok(EncryptedApplicationEnvelope { chat_id, ciphertext })
    }
}

impl EncryptedApplicationEnvelope {
    pub fn into_server_envelope(self, sender: EndpointId, timestamp_ms: u64) -> ServerEnvelope {
        ServerEnvelope {
            seq_id: 0,
            chat_id: self.chat_id,
            sender,
            timestamp_ms,
            ciphertext: self.ciphertext,
        }
    }
}
