//! Two real local peers; requires networking and the platform media devices.
use std::time::Duration;

use glyph_core::{AppCommand, AppEvent, CallPhase, Session, SharedMediaPhase};
use glyph_protocol::{BlobHash, CallMediaAction, SharedMediaTrack};

async fn event(session: &Session, label: &str, matches: impl Fn(&AppEvent) -> bool) -> AppEvent {
    tokio::time::timeout(Duration::from_secs(30), async {
        loop {
            let next = session.events.recv().await.expect("session events closed");
            if matches(&next) {
                return next;
            }
        }
    })
    .await
    .unwrap_or_else(|_| panic!("timed out waiting for {label}"))
}

async fn command(session: &Session, command: AppCommand) {
    session.commands().send(command).await.unwrap();
}

async fn connected_peers() -> (Session, Session, glyph_protocol::ChatId) {
    let root = std::env::temp_dir().join(format!(
        "glyph-communication-smoke-{}-{}",
        std::process::id(),
        glyph_protocol::unix_now_ms()
    ));
    let alice = Session::start_with_dir(root.join("alice"), Some("QA Alice".into())).await.unwrap();
    let bob = Session::start_with_dir(root.join("bob"), Some("QA Bob".into())).await.unwrap();
    event(&alice, "Alice ready", |e| matches!(e, AppEvent::Ready { .. })).await;
    let AppEvent::Ready { ticket, .. } =
        event(&bob, "Bob ready", |e| matches!(e, AppEvent::Ready { .. })).await
    else {
        unreachable!()
    };
    command(&alice, AppCommand::AddContact(ticket)).await;
    event(&alice, "peer online", |e| matches!(e, AppEvent::PeerOnline { .. })).await;
    event(&bob, "peer online", |e| matches!(e, AppEvent::PeerOnline { .. })).await;
    command(&alice, AppCommand::StartDirectChat { peer: bob.endpoint_id }).await;
    let AppEvent::ChatOpened(chat_id) =
        event(&alice, "direct chat", |e| matches!(e, AppEvent::ChatOpened(_))).await
    else {
        unreachable!()
    };
    (alice, bob, chat_id)
}

#[tokio::test]
async fn screen_share_between_two_peers() {
    screen_share_flow(false).await;
}

#[tokio::test]
async fn screen_share_after_media_connection_is_ready() {
    screen_share_flow(true).await;
}

async fn screen_share_flow(wait_for_media: bool) {
    let (alice, bob, chat_id) = connected_peers().await;
    command(&alice, AppCommand::StartCall { chat_id, video: false }).await;
    event(&bob, "incoming call", |e| matches!(e, AppEvent::Call(CallPhase::Incoming { .. }))).await;
    command(&bob, AppCommand::AcceptCall).await;
    event(&alice, "active call", |e| matches!(e, AppEvent::Call(CallPhase::Active { .. }))).await;
    event(&bob, "active call", |e| matches!(e, AppEvent::Call(CallPhase::Active { .. }))).await;
    if wait_for_media {
        event(&alice, "media connection ready", |e| matches!(e, AppEvent::CallStats { .. })).await;
        event(&bob, "media connection ready", |e| matches!(e, AppEvent::CallStats { .. })).await;
    }
    command(&alice, AppCommand::SetScreenShare { enabled: true }).await;
    event(&bob, "screen sharing enabled", |e| {
        matches!(e, AppEvent::ScreenShareChanged { peer, active: true } if *peer == alice.endpoint_id)
    })
    .await;
    let frame = tokio::time::timeout(Duration::from_secs(30), bob.video_frames.recv())
        .await
        .expect("remote screen frame timeout")
        .unwrap();
    assert_eq!(frame.peer, alice.endpoint_id);
    assert!(frame.width > 0 && frame.height > 0);
    assert_eq!(frame.rgba.len(), frame.width as usize * frame.height as usize * 4);
    command(&alice, AppCommand::SetScreenShare { enabled: false }).await;
    event(&bob, "screen sharing disabled", |e| {
        matches!(e, AppEvent::ScreenShareChanged { active: false, .. })
    })
    .await;
    command(&bob, AppCommand::HangupCall).await;
    event(&alice, "call ended", |e| matches!(e, AppEvent::Call(CallPhase::Idle))).await;
    event(&bob, "call ended", |e| matches!(e, AppEvent::Call(CallPhase::Idle))).await;
    command(&alice, AppCommand::Shutdown).await;
    command(&bob, AppCommand::Shutdown).await;
}

#[tokio::test]
async fn shared_media_and_chat_lifecycle_between_two_peers() {
    let (alice, bob, chat_id) = connected_peers().await;
    // Metadata-only playlist deliberately tests signaling, not file playback.
    let track = SharedMediaTrack::new(BlobHash([42; 32]), "qa-track.wav".into());
    command(
        &alice,
        AppCommand::InviteSharedMedia { chat_id, playlist: vec![track.clone()], playlist_index: 0 },
    )
    .await;
    event(&bob, "media invitation", |e| {
        matches!(e, AppEvent::SharedMedia(SharedMediaPhase::Incoming { .. }))
    })
    .await;
    command(&bob, AppCommand::RespondSharedMediaInvite { accepted: true }).await;
    event(&alice, "media accepted", |e| {
        matches!(e, AppEvent::SharedMedia(SharedMediaPhase::Active { .. }))
    })
    .await;
    event(&bob, "media accepted", |e| {
        matches!(e, AppEvent::SharedMedia(SharedMediaPhase::Active { .. }))
    })
    .await;
    for action in [
        CallMediaAction::Play,
        CallMediaAction::Pause,
        CallMediaAction::Seek,
        CallMediaAction::Stop,
    ] {
        command(
            &alice,
            AppCommand::ControlCallMedia {
                action,
                blob_hash: track.blob_hash.0,
                name: track.name.clone(),
                position_ms: 1250,
                playlist: vec![track.clone()],
                playlist_index: 0,
            },
        )
        .await;
        let AppEvent::CallMediaSync { sync, .. } = event(
            &bob,
            "remote media control",
            |e| matches!(e, AppEvent::CallMediaSync { sync, .. } if sync.action == action && sync.position_ms == 1250),
        )
        .await
        else {
            unreachable!()
        };
        assert_eq!(sync.blob_hash, track.blob_hash);
        assert_eq!(sync.position_ms, 1250);
        assert_eq!(sync.playlist, vec![track.clone()]);
    }
    command(&alice, AppCommand::EndSharedMediaSession).await;
    event(&bob, "media ended", |e| matches!(e, AppEvent::SharedMedia(SharedMediaPhase::Idle)))
        .await;
    while alice.events.try_recv().is_ok() {}
    command(&alice, AppCommand::DeleteChat(chat_id)).await;
    event(
        &alice,
        "chat deleted",
        |e| matches!(e, AppEvent::Chats(chats) if chats.iter().all(|chat| chat.id != chat_id)),
    )
    .await;
    assert!(alice.queries().chats().unwrap().iter().all(|chat| chat.id != chat_id));
    command(&alice, AppCommand::StartDirectChat { peer: bob.endpoint_id }).await;
    event(&alice, "chat recreated", |e| matches!(e, AppEvent::ChatOpened(id) if *id == chat_id))
        .await;
    assert!(alice.queries().chats().unwrap().iter().any(|chat| chat.id == chat_id));
    command(&alice, AppCommand::Shutdown).await;
    command(&bob, AppCommand::Shutdown).await;
}
