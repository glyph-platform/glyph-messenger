pub use iroh_p2p_core::Identity;

use glyph_protocol::{
    EndpointId, Envelope, InviteTicket, Payload, encode_envelope, encode_payload,
    envelope_sign_bytes, ticket_sign_bytes,
};

use crate::error::Result;

pub trait IdentityExt {
    fn sign_envelope(&self, payload: Payload) -> Result<(Envelope, Vec<u8>)>;
    fn sign_ticket(&self, ticket: InviteTicket) -> Result<InviteTicket>;
}

impl IdentityExt for Identity {
    fn sign_envelope(&self, payload: Payload) -> Result<(Envelope, Vec<u8>)> {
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

    fn sign_ticket(&self, mut ticket: InviteTicket) -> Result<InviteTicket> {
        ticket.endpoint_id = self.endpoint_id();
        ticket.signature = self.sign(&ticket_sign_bytes(&ticket));
        Ok(ticket)
    }
}

pub fn sign_envelope(identity: &Identity, payload: Payload) -> Result<(Envelope, Vec<u8>)> {
    identity.sign_envelope(payload)
}

pub fn sign_ticket(identity: &Identity, ticket: InviteTicket) -> Result<InviteTicket> {
    identity.sign_ticket(ticket)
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
    iroh_p2p_core::verify(sender, msg, signature).map_err(Into::into)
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
