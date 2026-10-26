//! MLS delivery retries are deduplicated by the durable application journal.

use glyph_crypto::{ReplayFilter, verify_envelope};
use glyph_protocol::{Envelope, Payload};

pub(crate) fn verify_delivery(
    packed: &[u8],
    replay_filter: &ReplayFilter,
) -> glyph_crypto::Result<Envelope> {
    let envelope = verify_envelope(packed)?;
    // A volatile nonce filter must not hide a retry after a failed disk commit
    // or prevent a persisted recipient from repeating a lost receipt. MLS
    // authentication and its durable delivery journal run in glyph-core.
    if !matches!(envelope.payload, Payload::Mls { .. }) {
        replay_filter.check_and_record(envelope.timestamp_ms, &envelope.nonce)?;
    }
    Ok(envelope)
}

#[cfg(test)]
mod tests {
    use super::*;
    use glyph_crypto::{Identity, IdentityExt};
    use glyph_protocol::ChatId;

    #[test]
    fn signed_mls_retries_reach_durable_receiver_but_other_replays_do_not() {
        let identity = Identity::generate();
        let filter = ReplayFilter::default();
        let (_, mut packed) = identity
            .sign_envelope(Payload::Mls {
                chat_id: ChatId([7; 32]),
                wire: vec![1, 2, 3],
                ratchet_tree: vec![],
            })
            .unwrap();
        assert!(verify_delivery(&packed, &filter).is_ok());
        assert!(verify_delivery(&packed, &filter).is_ok());
        let last = packed.len() - 1;
        packed[last] ^= 1;
        assert!(verify_delivery(&packed, &filter).is_err());
        let (_, ping) = identity.sign_envelope(Payload::Ping { seq: 1 }).unwrap();
        assert!(verify_delivery(&ping, &filter).is_ok());
        assert!(verify_delivery(&ping, &filter).is_err());
    }
}
