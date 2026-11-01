use glyph_core::{CallPhase, EndpointId};
use glyph_protocol::ChatId;
use sha2::{Digest, Sha256};

// Ordering is part of the verification format and must agree across clients.
const SYMBOLS: [char; 64] = [
    '🐶', '🐱', '🐭', '🐰', '🦊', '🐻', '🐼', '🐨', '🐯', '🦁', '🐮', '🐷', '🐸', '🐵', '🐧', '🐢',
    '🐙', '🐳', '🦋', '🐝', '🌵', '🌲', '🌻', '🍄', '🍎', '🍋', '🍉', '🍇', '🍓', '🍒', '🍍', '🥕',
    '🍕', '🍔', '🍟', '🍿', '🍩', '🍪', '🎂', '🍦', '🚗', '🚲', '🚀', '🚁', '🚜', '🚂', '🚢', '🎈',
    '🎁', '🔔', '🔑', '💎', '🔨', '🎸', '🎺', '🎻', '⚽', '🏀', '🎾', '🎳', '🎲', '🏆', '🌙', '🌈',
];

pub(super) fn call_emoji(phase: &CallPhase, local: Option<EndpointId>) -> Option<String> {
    let CallPhase::Active { chat_id, peer, call_id, .. } = phase else { return None };
    let local = local?;
    let pair = ChatId::direct(local, *peer);
    if *chat_id != pair && *chat_id != ChatId::secret(local, *peer) {
        return None;
    }
    // The direct chat ID commits to both full public keys in canonical order.
    let digest = Sha256::new()
        .chain_update(b"glyph-call-sas-v1")
        .chain_update(pair.as_bytes())
        .chain_update(call_id.as_bytes())
        .finalize();
    let bits = u32::from_be_bytes([0, digest[0], digest[1], digest[2]]);
    Some([18, 12, 6, 0].map(|shift| SYMBOLS[((bits >> shift) & 63) as usize].to_string()).join(" "))
}

#[cfg(test)]
mod tests {
    use super::*;
    use glyph_protocol::{CallId, CallMedia};

    #[test]
    fn both_ends_show_the_same_call_specific_code() {
        let a = EndpointId([1; 32]);
        let b = EndpointId([2; 32]);
        let phase = |peer, chat_id, id| CallPhase::Active {
            call_id: CallId([id; 16]),
            chat_id,
            peer,
            participants: vec![a, b],
            media: CallMedia::Audio,
            muted: false,
        };
        for chat in [ChatId::direct(a, b), ChatId::secret(a, b)] {
            let code = call_emoji(&phase(b, chat, 1), Some(a)).unwrap();
            assert_eq!(code.split_whitespace().count(), 4);
            assert_eq!(Some(code.clone()), call_emoji(&phase(a, chat, 1), Some(b)));
            assert_ne!(Some(code), call_emoji(&phase(b, chat, 2), Some(a)));
        }
        assert_eq!(None, call_emoji(&phase(b, ChatId([0; 32]), 1), Some(a)));
        assert_eq!(None, call_emoji(&CallPhase::Idle, Some(a)));
    }
}
