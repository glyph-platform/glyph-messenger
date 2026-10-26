use glyph_core::{AppCommand, ChatId, EndpointId};
use tokio::sync::mpsc;

/// Reserve both FIFO commands before enqueueing either. The target is independent
/// of the active conversation and is created before the call command is handled.
pub(crate) fn enqueue_contact_call(
    commands: &mpsc::Sender<AppCommand>,
    me: EndpointId,
    peer: EndpointId,
    video: bool,
) -> Result<(), mpsc::error::TrySendError<()>> {
    let mut permits = commands.try_reserve_many(2)?;
    permits.next().expect("two reserved permits").send(AppCommand::StartDirectChat { peer });
    permits
        .next()
        .expect("second reserved permit")
        .send(AppCommand::StartCall { chat_id: ChatId::direct(me, peer), video });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn chosen_peer_is_the_call_target_and_creation_precedes_call() {
        let (tx, mut rx) = mpsc::channel(2);
        let me = EndpointId([1; 32]);
        let peer = EndpointId([2; 32]);
        enqueue_contact_call(&tx, me, peer, true).unwrap();
        assert!(
            matches!(rx.try_recv().unwrap(), AppCommand::StartDirectChat { peer: p } if p == peer)
        );
        assert!(
            matches!(rx.try_recv().unwrap(), AppCommand::StartCall { chat_id, video: true } if chat_id == ChatId::direct(me, peer))
        );
    }
    #[test]
    fn full_queue_enqueues_neither_command() {
        let (tx, mut rx) = mpsc::channel(1);
        assert!(
            enqueue_contact_call(&tx, EndpointId([1; 32]), EndpointId([2; 32]), false).is_err()
        );
        assert!(matches!(rx.try_recv(), Err(mpsc::error::TryRecvError::Empty)));
    }
}
