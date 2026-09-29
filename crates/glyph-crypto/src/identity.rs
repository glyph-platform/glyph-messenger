use std::path::Path;

use glyph_protocol::{
    EndpointId, Envelope, InviteTicket, Payload, encode_envelope, encode_payload,
    envelope_sign_bytes, ticket_sign_bytes,
};
use iroh_base::{PublicKey, SecretKey, Signature};

use crate::error::{CryptoError, Result};

/// Persistent node identity. The public key is the iroh `EndpointId`.
#[derive(Clone)]
pub struct Identity {
    secret: SecretKey,
}

impl Identity {
    pub fn generate() -> Self {
        Self { secret: SecretKey::generate() }
    }

    pub fn from_secret(secret: SecretKey) -> Self {
        Self { secret }
    }

    pub fn load_or_create(path: &Path) -> Result<Self> {
        if path.exists() {
            Self::load(path)
        } else {
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            let id = Self::generate();
            id.save(path)?;
            Ok(id)
        }
    }

    pub fn load(path: &Path) -> Result<Self> {
        let bytes = std::fs::read(path)?;
        if bytes.len() != 32 {
            return Err(CryptoError::PublicKey);
        }
        let mut key = [0u8; 32];
        key.copy_from_slice(&bytes);
        Ok(Self { secret: SecretKey::from_bytes(&key) })
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(path, self.secret.to_bytes())?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mut perms = std::fs::metadata(path)?.permissions();
            perms.set_mode(0o600);
            std::fs::set_permissions(path, perms)?;
        }
        Ok(())
    }

    pub fn secret(&self) -> &SecretKey {
        &self.secret
    }

    pub fn public(&self) -> PublicKey {
        self.secret.public()
    }

    pub fn endpoint_id(&self) -> EndpointId {
        EndpointId(*self.public().as_bytes())
    }

    pub fn sign(&self, msg: &[u8]) -> [u8; 64] {
        let sig = self.secret.sign(msg);
        sig.to_bytes()
    }

    pub fn sign_envelope(&self, payload: Payload) -> Result<(Envelope, Vec<u8>)> {
        let mut env = Envelope::unsigned(self.endpoint_id(), payload);
        let payload_bytes = encode_payload(&env.payload)?;
        let to_sign = envelope_sign_bytes(
            env.version,
            env.timestamp_ms,
            &env.nonce,
            &env.sender,
            &payload_bytes,
        );
        env.signature = self.sign(&to_sign);
        let packed = encode_envelope(&env)?;
        Ok((env, packed))
    }

    pub fn sign_ticket(&self, mut ticket: InviteTicket) -> Result<InviteTicket> {
        ticket.endpoint_id = self.endpoint_id();
        ticket.signature = self.sign(&ticket_sign_bytes(&ticket));
        Ok(ticket)
    }
}

pub fn verify_envelope(packed: &[u8]) -> Result<Envelope> {
    let (env, payload_bytes) = glyph_protocol::decode_envelope(packed)?;
    let to_sign =
        envelope_sign_bytes(env.version, env.timestamp_ms, &env.nonce, &env.sender, &payload_bytes);
    verify(&env.sender, &to_sign, &env.signature)?;
    Ok(env)
}

pub fn verify_envelope_with_replay(
    packed: &[u8],
    filter: &crate::replay::ReplayFilter,
) -> Result<Envelope> {
    let env = verify_envelope(packed)?;
    filter.check_and_record(env.timestamp_ms, &env.nonce)?;
    Ok(env)
}

pub fn verify_ticket(ticket: &InviteTicket) -> Result<()> {
    verify(&ticket.endpoint_id, &ticket_sign_bytes(ticket), &ticket.signature)
}

pub fn verify(sender: &EndpointId, msg: &[u8], signature: &[u8; 64]) -> Result<()> {
    let pk = PublicKey::from_bytes(sender.as_bytes()).map_err(|_| CryptoError::PublicKey)?;
    let sig = Signature::from_bytes(signature);
    pk.verify(msg, &sig).map_err(|_| CryptoError::Signature)
}

#[cfg(test)]
mod tests {
    use super::*;
    use glyph_protocol::Payload;

    #[test]
    fn sign_and_verify_envelope() {
        let id = Identity::generate();
        let (_, packed) = id.sign_envelope(Payload::Ping { seq: 7 }).unwrap();
        let env = verify_envelope(&packed).unwrap();
        assert_eq!(env.sender, id.endpoint_id());
        assert_eq!(env.payload, Payload::Ping { seq: 7 });
    }

    #[test]
    fn tampered_envelope_fails() {
        let id = Identity::generate();
        let (_, mut packed) = id.sign_envelope(Payload::Pong { seq: 1 }).unwrap();
        let last = packed.len() - 1;
        packed[last] ^= 0xff;
        assert!(verify_envelope(&packed).is_err());
    }

    #[test]
    fn persist_roundtrip() {
        let dir = std::env::temp_dir().join(format!("glyph-id-{}", uuid_like()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("identity.key");
        let id = Identity::generate();
        id.save(&path).unwrap();
        let loaded = Identity::load(&path).unwrap();
        assert_eq!(id.endpoint_id(), loaded.endpoint_id());
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn uuid_like() -> String {
        format!("{:?}", std::time::SystemTime::now())
            .chars()
            .filter(|c| c.is_ascii_alphanumeric())
            .collect()
    }
}
