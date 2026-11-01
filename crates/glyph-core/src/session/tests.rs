use super::*;

#[test]
fn startup_server_target_preserves_configuration_precedence() {
    let target = |environment: Option<&str>, saved: Option<&str>, url: Option<&str>| {
        resolve_server_target(
            environment.map(str::to_owned),
            saved.map(str::to_owned),
            url.map(str::to_owned),
        )
    };
    assert_eq!(target(Some("override"), Some("saved"), Some("url")), "override");
    assert_eq!(target(None, Some("saved"), Some("url")), "saved");
    assert_eq!(target(None, Some(" \n"), Some("url")), "url");
    assert_eq!(target(Some(""), Some("saved"), Some("url")), "");
    assert_eq!(target(None, None, None), "");
}

#[tokio::test]
async fn test_process_receipt_updates_status() {
    let dir = std::env::temp_dir().join(format!(
        "glyph-core-test-receipt-{}",
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let store = Store::open(&dir.join("glyph.redb")).unwrap();
    let me = EndpointId([1u8; 32]);
    let peer = EndpointId([2u8; 32]);
    let chat = ChatRecord::direct(me, peer, "peer".into());
    store.upsert_chat(&chat).unwrap();

    let msg_id = MessageId::new();
    let msg = MessageRecord {
        id: msg_id,
        chat_id: chat.id,
        sender: me,
        body: "hello world".into(),
        timestamp_ms: unix_now_ms(),
        status: MessageStatus::Sent,
        outgoing: true,
        attachments: vec![],
    };
    store.insert_message(&msg).unwrap();

    let (app_tx, app_rx) = async_channel::bounded(16);

    // Process Delivered receipt
    process_receipt(&store, &app_tx, msg_id, ReceiptKind::Delivered).await.unwrap();
    let found = store.find_message(msg_id).unwrap().unwrap();
    assert_eq!(found.status, MessageStatus::Delivered);
    assert!(matches!(app_rx.recv().await.unwrap(), AppEvent::Messages { .. }));

    // Process Read receipt
    process_receipt(&store, &app_tx, msg_id, ReceiptKind::Read).await.unwrap();
    let found = store.find_message(msg_id).unwrap().unwrap();
    assert_eq!(found.status, MessageStatus::Read);
    assert!(matches!(app_rx.recv().await.unwrap(), AppEvent::Messages { .. }));

    // Delivered receipt arriving after Read must NOT downgrade to Delivered
    process_receipt(&store, &app_tx, msg_id, ReceiptKind::Delivered).await.unwrap();
    let found = store.find_message(msg_id).unwrap().unwrap();
    assert_eq!(found.status, MessageStatus::Read);

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn test_delivery_timeout_marks_failed() {
    let dir = std::env::temp_dir().join(format!(
        "glyph-core-test-timeout-{}",
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let store = Store::open(&dir.join("glyph.redb")).unwrap();
    let me = EndpointId([1u8; 32]);
    let peer = EndpointId([2u8; 32]);
    let chat = ChatRecord::direct(me, peer, "peer".into());
    store.upsert_chat(&chat).unwrap();

    let msg_id = MessageId::new();
    let msg = MessageRecord {
        id: msg_id,
        chat_id: chat.id,
        sender: me,
        body: "will fail".into(),
        timestamp_ms: unix_now_ms(),
        status: MessageStatus::Sent,
        outgoing: true,
        attachments: vec![],
    };
    store.insert_message(&msg).unwrap();

    let (app_tx, app_rx) = async_channel::bounded(16);

    // Spawn short delivery timeout
    spawn_delivery_timeout_with_duration(
        store.clone(),
        app_tx,
        chat.id,
        msg_id,
        std::time::Duration::from_millis(50),
    );

    tokio::time::sleep(std::time::Duration::from_millis(150)).await;

    let found = store.find_message(msg_id).unwrap().unwrap();
    assert_eq!(found.status, MessageStatus::Failed);

    let mut got_messages = false;
    let mut got_failed = false;
    while let Ok(ev) = app_rx.try_recv() {
        match ev {
            AppEvent::Messages { .. } => got_messages = true,
            AppEvent::MessageDeliveryFailed { chat_id, message_id } => {
                assert_eq!(chat_id, chat.id);
                assert_eq!(message_id, msg_id);
                got_failed = true;
            }
            _ => {}
        }
    }
    assert!(got_messages);
    assert!(got_failed);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn test_image_attachment_destination() {
    assert!(is_image_attachment(Some("photo.png"), None));
    assert!(is_image_attachment(None, Some("image/jpeg")));
    assert!(is_image_attachment(Some("screenshot.webp"), Some("application/octet-stream")));
    assert!(!is_image_attachment(Some("doc.pdf"), Some("application/pdf")));

    assert!(downloads_glyph_dir().ends_with("Glyph"));
    let dir = std::env::temp_dir().join(format!("glyph-image-destination-{}", MessageId::new()));
    std::fs::create_dir(&dir).unwrap();

    let hash = [42u8; 32];
    let dest = image_dest_path_in(&dir, hash, Some("test_pic.jpg"), Some("image/jpeg"));
    assert!(dest.starts_with(&dir));
    assert_eq!(dest.file_name().unwrap(), "test_pic.jpg");

    // Simulate that test_pic.jpg already exists
    std::fs::write(&dest, b"existing photo").unwrap();
    let dest_collision = image_dest_path_in(&dir, hash, Some("test_pic.jpg"), Some("image/jpeg"));
    assert_ne!(dest_collision, dest);
    assert!(dest_collision.to_string_lossy().contains("test_pic_2a2a2a2a.jpg"));

    // Clean up test files
    std::fs::remove_file(dest).unwrap();
    std::fs::remove_dir(dir).unwrap();
}

#[tokio::test]
async fn test_export_and_import_store_backup() {
    let dir = std::env::temp_dir().join(format!("glyph-backup-test-{}", unix_now_ms()));
    let store = Store::open(&dir).unwrap();
    let me = EndpointId([10u8; 32]);
    let peer = EndpointId([20u8; 32]);

    store
        .set_profile(&Profile {
            display_name: "Original".into(),
            bio: "Original bio".into(),
            status: "Online".into(),
            avatar_hash: None,
        })
        .unwrap();
    let contact = ContactRecord::new(peer, "Bob".into());
    store.upsert_contact(&contact).unwrap();
    let chat = ChatRecord::direct(me, peer, "Bob".into());
    store.upsert_chat(&chat).unwrap();
    let msg = MessageRecord {
        id: MessageId::new(),
        chat_id: chat.id,
        sender: me,
        body: "backup me".into(),
        timestamp_ms: unix_now_ms(),
        status: MessageStatus::Delivered,
        outgoing: true,
        attachments: vec![],
    };
    store.insert_message(&msg).unwrap();

    let backup = do_export_store_backup(&store, true, true).unwrap();
    assert_eq!(backup.profile.as_ref().unwrap().display_name, "Original");
    assert_eq!(backup.chats.as_ref().unwrap().len(), 1);
    assert_eq!(backup.messages.as_ref().unwrap().len(), 1);
    assert_eq!(backup.contacts.as_ref().unwrap().len(), 1);

    let profile_only = do_export_store_backup(&store, true, false).unwrap();
    assert!(profile_only.profile.is_some());
    assert!(profile_only.chats.is_none());
    assert!(profile_only.messages.is_none());
    assert!(profile_only.contacts.is_none());

    let restore_dir = std::env::temp_dir().join(format!("glyph-restore-test-{}", unix_now_ms()));
    let restore_store = Store::open(&restore_dir).unwrap();

    let report = do_import_store_data(&restore_store, backup).unwrap();
    assert!(report.profile_imported);
    assert_eq!(report.chats_imported, 1);
    assert_eq!(report.messages_imported, 1);
    assert_eq!(report.contacts_imported, 1);

    let restored_profile = restore_store.profile().unwrap();
    assert_eq!(restored_profile.display_name, "Original");
    let restored_chats = restore_store.chats().unwrap();
    assert_eq!(restored_chats.len(), 1);

    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&restore_dir);
}

#[tokio::test]
async fn test_deleted_chat_stays_deleted_when_peer_online() {
    let dir = std::env::temp_dir().join(format!("glyph-delete-chat-test-{}", unix_now_ms()));
    let store = Store::open(&dir).unwrap();
    let me = EndpointId([10u8; 32]);
    let peer = EndpointId([20u8; 32]);

    let contact = ContactRecord::new(peer, "Bob".into());
    store.upsert_contact(&contact).unwrap();
    let chat = ChatRecord::direct(me, peer, "Bob".into());
    store.upsert_chat(&chat).unwrap();

    assert_eq!(store.chats().unwrap().len(), 1);

    // Delete the chat
    store.delete_chat(chat.id).unwrap();
    assert_eq!(store.chats().unwrap().len(), 0);

    // Contact presence update (as done by upsert_online)
    let mut contact_updated = store.get_contact(peer).unwrap().unwrap();
    contact_updated.presence = PresenceStatus::Online;
    contact_updated.last_seen_ms = unix_now_ms();
    store.upsert_contact(&contact_updated).unwrap();

    // Chat must stay deleted and not be resurrected
    assert_eq!(store.chats().unwrap().len(), 0);
    assert!(store.get_chat(chat.id).unwrap().is_none());

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn test_incoming_message_deduplication() {
    let dir = std::env::temp_dir().join(format!("glyph-dedup-test-{}", unix_now_ms()));
    let store = Store::open(&dir).unwrap();
    let me = EndpointId([10u8; 32]);
    let peer = EndpointId([20u8; 32]);
    let chat = ChatRecord::direct(me, peer, "Bob".into());
    store.upsert_chat(&chat).unwrap();

    let msg_id = MessageId::new();
    let msg = MessageRecord {
        id: msg_id,
        chat_id: chat.id,
        sender: peer,
        body: "Direct P2P hello".into(),
        timestamp_ms: unix_now_ms(),
        status: MessageStatus::Delivered,
        outgoing: false,
        attachments: vec![],
    };
    store.insert_message(&msg).unwrap();

    // Check that find_message detects the existing message so duplicate delivery is ignored
    assert!(store.find_message(msg_id).unwrap().is_some());
    assert_eq!(store.messages(chat.id, 10).unwrap().len(), 1);

    let _ = std::fs::remove_dir_all(&dir);
}

async fn wait_for_session_event(
    session: &Session,
    predicate: impl Fn(&AppEvent) -> bool,
) -> AppEvent {
    tokio::time::timeout(std::time::Duration::from_secs(10), async {
        loop {
            let event = session.events.recv().await.expect("session event stream closed");
            if predicate(&event) {
                return event;
            }
        }
    })
    .await
    .expect("timed out waiting for session event")
}

async fn wait_for_peer_profile(session: &Session, peer: EndpointId, expected: &Profile) {
    let mut contact_updated = false;
    let mut avatar_ready = expected.avatar_hash.is_none();
    tokio::time::timeout(std::time::Duration::from_secs(10), async {
        while !contact_updated || !avatar_ready {
            let event = session.events.recv().await.expect("session event stream closed");
            match event {
                AppEvent::Contacts(contacts) => {
                    contact_updated = contacts.iter().any(|c| {
                        c.endpoint_id == peer
                            && c.display_name == expected.display_name
                            && c.bio == expected.bio
                            && c.status == expected.status
                            && c.avatar_hash == expected.avatar_hash
                    });
                }
                AppEvent::MediaReady { hash, path }
                    if expected.avatar_hash == Some(BlobHash(hash)) =>
                {
                    assert!(path.starts_with(&session.data_dir));
                    assert!(path.exists());
                    avatar_ready = true;
                }
                _ => {}
            }
        }
    })
    .await
    .expect("peer did not receive the current profile and avatar");
}

#[tokio::test]
async fn test_profile_sync_on_connect_and_edit() {
    let dir = std::env::temp_dir()
        .join(format!("glyph-profile-sync-{}", Identity::generate().endpoint_id()));
    let (alice, bob) = tokio::join!(
        Session::start_with_dir(dir.join("alice"), Some("Alice".into())),
        Session::start_with_dir(dir.join("bob"), Some("Bob".into())),
    );
    let alice = alice.unwrap();
    let bob = bob.unwrap();
    let event = wait_for_session_event(&bob, |ev| matches!(ev, AppEvent::Ready { .. })).await;
    let AppEvent::Ready { ticket, .. } = event else { unreachable!() };
    // Use loopback to keep the peer connection independent of relays and LAN routing.
    let port = ticket
        .addrs
        .iter()
        .filter_map(|addr| addr.parse::<std::net::SocketAddr>().ok())
        .find(|addr| addr.is_ipv4())
        .expect("node has no IPv4 address")
        .port();
    let identity = Identity::load_or_create(&bob.data_dir.join("identity.key")).unwrap();
    let ticket = identity
        .sign_ticket(InviteTicket::unsigned(
            bob.endpoint_id,
            None,
            vec![format!("127.0.0.1:{port}")],
            "Bob".into(),
        ))
        .unwrap();

    // An unavailable contact must not stall an edit or the initial profile exchange.
    bob.store
        .upsert_contact(&ContactRecord::new(
            Identity::generate().endpoint_id(),
            "Unavailable".into(),
        ))
        .unwrap();
    let avatar_path = dir.join("avatar.bin");
    let avatar_before = b"avatar before connection";
    std::fs::write(&avatar_path, avatar_before).unwrap();
    bob.commands()
        .send(AppCommand::UpdateProfile {
            display_name: "Bob before connection".into(),
            bio: "Updated while offline".into(),
            status: "busy".into(),
            avatar_path: Some(avatar_path.clone()),
        })
        .await
        .unwrap();
    let event = wait_for_session_event(&bob, |ev| matches!(ev, AppEvent::Profile(_))).await;
    let AppEvent::Profile(before) = event else { unreachable!() };

    alice.commands().send(AppCommand::AddContact(ticket)).await.unwrap();
    wait_for_peer_profile(&alice, bob.endpoint_id, &before).await;
    wait_for_peer_profile(&bob, alice.endpoint_id, &alice.store.profile().unwrap()).await;
    assert_eq!(
        std::fs::read(media_path(&alice.data_dir, before.avatar_hash.unwrap().0)).unwrap(),
        avatar_before
    );

    let secret = ChatRecord::secret(alice.endpoint_id, bob.endpoint_id, before.display_name);
    alice.store.upsert_chat(&secret).unwrap();
    let group = ChatRecord::group(ChatId::random(), "Team".into(), vec![bob.endpoint_id]);
    alice.store.upsert_chat(&group).unwrap();
    let avatar_after = b"avatar after connection";
    std::fs::write(&avatar_path, avatar_after).unwrap();
    bob.commands()
        .send(AppCommand::UpdateProfile {
            display_name: "Bob after connection".into(),
            bio: "Updated while connected".into(),
            // Visibility is not connectivity: an invisible peer still receives edits.
            status: "offline".into(),
            avatar_path: Some(avatar_path),
        })
        .await
        .unwrap();
    let event = wait_for_session_event(&bob, |ev| matches!(ev, AppEvent::Profile(_))).await;
    let AppEvent::Profile(after) = event else { unreachable!() };
    assert_ne!(before.avatar_hash, after.avatar_hash);
    wait_for_peer_profile(&alice, bob.endpoint_id, &after).await;
    assert_eq!(
        std::fs::read(media_path(&alice.data_dir, after.avatar_hash.unwrap().0)).unwrap(),
        avatar_after
    );
    for id in [ChatId::direct(alice.endpoint_id, bob.endpoint_id), secret.id] {
        assert_eq!(alice.store.get_chat(id).unwrap().unwrap().title, after.display_name);
    }
    assert_eq!(alice.store.get_chat(group.id).unwrap().unwrap().title, "Team");

    alice.store.delete_chat(secret.id).unwrap();
    bob.commands().send(AppCommand::SetPresence(PresenceStatus::Away)).await.unwrap();
    let event = wait_for_session_event(&bob, |ev| matches!(ev, AppEvent::Profile(_))).await;
    let AppEvent::Profile(away) = event else { unreachable!() };
    wait_for_peer_profile(&alice, bob.endpoint_id, &away).await;
    assert!(alice.store.get_chat(secret.id).unwrap().is_none());

    bob.commands().send(AppCommand::SetPresence(PresenceStatus::Offline)).await.unwrap();
    let event = wait_for_session_event(&bob, |ev| matches!(ev, AppEvent::Profile(_))).await;
    let AppEvent::Profile(invisible) = event else { unreachable!() };
    wait_for_peer_profile(&alice, bob.endpoint_id, &invisible).await;
    if alice.store.get_contact(bob.endpoint_id).unwrap().unwrap().presence
        != PresenceStatus::Offline
    {
        wait_for_session_event(&alice, |ev| {
            matches!(ev, AppEvent::Contacts(contacts) if contacts.iter().any(|c| {
                c.endpoint_id == bob.endpoint_id && c.presence == PresenceStatus::Offline
            }))
        })
        .await;
    }
    // A user who appears offline must still get the other side's next profile update.
    alice
        .commands()
        .send(AppCommand::UpdateProfile {
            display_name: "Alice updated".into(),
            bio: "Still connected".into(),
            status: "online".into(),
            avatar_path: None,
        })
        .await
        .unwrap();
    let event = wait_for_session_event(&alice, |ev| matches!(ev, AppEvent::Profile(_))).await;
    let AppEvent::Profile(updated_alice) = event else { unreachable!() };
    wait_for_peer_profile(&bob, alice.endpoint_id, &updated_alice).await;
    assert!(alice.store.get_chat(secret.id).unwrap().is_none());

    alice.commands().send(AppCommand::Shutdown).await.unwrap();
    bob.commands().send(AppCommand::Shutdown).await.unwrap();
}

#[tokio::test]
async fn test_cloud_chat_server_unavailable_without_sync_server() {
    let dir1 = std::env::temp_dir().join(format!("glyph-session-1-{}", unix_now_ms()));
    let dir2 = std::env::temp_dir().join(format!("glyph-session-2-{}", unix_now_ms()));

    let s1 = Session::start_with_dir(dir1.clone(), Some("Alice".into())).await.unwrap();
    let s2 = Session::start_with_dir(dir2.clone(), Some("Bob".into())).await.unwrap();

    let mut ticket2 = None;
    while let Ok(ev) = s2.events.recv().await {
        if let AppEvent::Ready { ticket, .. } = ev {
            ticket2 = Some(ticket);
            break;
        }
    }
    let ticket2 = ticket2.expect("bob ready");

    while let Ok(ev) = s1.events.recv().await {
        if let AppEvent::Ready { .. } = ev {
            break;
        }
    }

    s1.commands().send(AppCommand::AddContact(ticket2)).await.unwrap();

    let timeout = std::time::Duration::from_secs(25);
    let start = std::time::Instant::now();
    let mut s1_saw_s2_online = false;
    let mut s2_saw_s1_online = false;
    let mut chat_id = None;

    while start.elapsed() < timeout && (!s1_saw_s2_online || !s2_saw_s1_online || chat_id.is_none())
    {
        tokio::select! {
            ev = s1.events.recv() => {
                match ev {
                    Ok(AppEvent::PeerOnline { endpoint_id, .. }) if endpoint_id == s2.endpoint_id => {
                        s1_saw_s2_online = true;
                    }
                    Ok(AppEvent::ChatOpened(cid)) => {
                        chat_id = Some(cid);
                    }
                    _ => {}
                }
            }
            ev = s2.events.recv() => {
                if let Ok(AppEvent::PeerOnline { endpoint_id, .. }) = ev
                    && endpoint_id == s1.endpoint_id {
                        s2_saw_s1_online = true;
                    }
            }
            _ = tokio::time::sleep(std::time::Duration::from_millis(50)) => {}
        }
    }

    println!("s1 saw s2 online: {s1_saw_s2_online}, s2 saw s1 online: {s2_saw_s1_online}");
    let chat_id = chat_id.expect("chat opened on s1");

    s1.commands().send(AppCommand::SendText { chat_id, body: "Hello Bob".into() }).await.unwrap();

    let mut s1_got_server_unavailable_error = false;
    let mut s1_got_delivery_failed = false;
    let mut bob_received = false;
    let start = std::time::Instant::now();
    while start.elapsed() < std::time::Duration::from_secs(2) {
        tokio::select! {
            ev = s1.events.recv() => {
                match ev {
                    Ok(AppEvent::Error(err)) if err.contains("Сервер синхронизации недоступен") => {
                        s1_got_server_unavailable_error = true;
                    }
                    Ok(AppEvent::MessageDeliveryFailed { chat_id: failed_cid, .. }) if failed_cid == chat_id => {
                        s1_got_delivery_failed = true;
                    }
                    _ => {}
                }
            }
            ev = s2.events.recv() => {
                if let Ok(AppEvent::IncomingMessage { message, .. }) = ev
                    && message.body == "Hello Bob" {
                        bob_received = true;
                    }
            }
            _ = tokio::time::sleep(std::time::Duration::from_millis(50)) => {}
        }
    }

    assert!(s1_got_server_unavailable_error, "Alice should receive ServerUnavailable error");
    assert!(s1_got_delivery_failed, "Alice should receive MessageDeliveryFailed");
    assert!(!bob_received, "Bob must not receive message when server is unavailable");

    let _ = s1.commands().send(AppCommand::Shutdown).await;
    let _ = s2.commands().send(AppCommand::Shutdown).await;
    let _ = std::fs::remove_dir_all(&dir1);
    let _ = std::fs::remove_dir_all(&dir2);
}

#[tokio::test]
async fn test_p2p_secret_chat_communication() {
    let dir1 = std::env::temp_dir().join(format!("glyph-secret-1-{}", unix_now_ms()));
    let dir2 = std::env::temp_dir().join(format!("glyph-secret-2-{}", unix_now_ms()));

    let (mut id1, mut id2) = (Identity::generate(), Identity::generate());
    // Specifically ensure s1 > s2 to test the tie-breaking bug where initiator ID is greater than peer ID
    if id1.endpoint_id().0 <= id2.endpoint_id().0 {
        std::mem::swap(&mut id1, &mut id2);
    }
    std::fs::create_dir_all(&dir1).unwrap();
    std::fs::create_dir_all(&dir2).unwrap();
    id1.save(&dir1.join("identity.key")).unwrap();
    id2.save(&dir2.join("identity.key")).unwrap();

    let s1 = Session::start_with_dir(dir1.clone(), Some("Alice".into())).await.unwrap();
    let s2 = Session::start_with_dir(dir2.clone(), Some("Bob".into())).await.unwrap();

    assert!(s1.endpoint_id.0 > s2.endpoint_id.0, "s1 must be greater than s2");

    let mut ticket2 = None;
    while let Ok(ev) = s2.events.recv().await {
        if let AppEvent::Ready { ticket, .. } = ev {
            ticket2 = Some(ticket);
            break;
        }
    }
    let ticket2 = ticket2.expect("bob ready");

    while let Ok(ev) = s1.events.recv().await {
        if let AppEvent::Ready { .. } = ev {
            break;
        }
    }

    s1.commands().send(AppCommand::AddContact(ticket2)).await.unwrap();

    let timeout = std::time::Duration::from_secs(15);
    let start = std::time::Instant::now();
    let mut s1_saw_s2_online = false;
    let mut s2_saw_s1_online = false;

    while start.elapsed() < timeout && (!s1_saw_s2_online || !s2_saw_s1_online) {
        tokio::select! {
            ev = s1.events.recv() => {
                if let Ok(AppEvent::PeerOnline { endpoint_id, .. }) = ev
                    && endpoint_id == s2.endpoint_id {
                        s1_saw_s2_online = true;
                    }
            }
            ev = s2.events.recv() => {
                if let Ok(AppEvent::PeerOnline { endpoint_id, .. }) = ev
                    && endpoint_id == s1.endpoint_id {
                        s2_saw_s1_online = true;
                    }
            }
            _ = tokio::time::sleep(std::time::Duration::from_millis(50)) => {}
        }
    }

    assert!(s1_saw_s2_online);
    assert!(s2_saw_s1_online);

    // Start secret chat from Alice (who has endpoint_id > Bob's endpoint_id)
    s1.commands().send(AppCommand::StartSecretChat { peer: s2.endpoint_id }).await.unwrap();

    let mut secret_chat_id = None;
    let start = std::time::Instant::now();
    while start.elapsed() < timeout && secret_chat_id.is_none() {
        if let Ok(AppEvent::ChatOpened(cid)) = s1.events.recv().await {
            secret_chat_id = Some(cid);
        }
    }
    let secret_chat_id = secret_chat_id.expect("secret chat opened on s1");

    // Send a message from s1
    s1.commands()
        .send(AppCommand::SendText { chat_id: secret_chat_id, body: "Secret P2P msg".into() })
        .await
        .unwrap();

    let mut received = false;
    let mut delivery_failed = false;
    let start = std::time::Instant::now();
    while start.elapsed() < timeout && !received && !delivery_failed {
        tokio::select! {
            ev = s1.events.recv() => {
                match ev {
                    Ok(AppEvent::MessageDeliveryFailed { .. }) => {
                        delivery_failed = true;
                    }
                    Ok(AppEvent::Error(err)) => {
                        println!("s1 error: {err}");
                    }
                    _ => {}
                }
            }
            ev = s2.events.recv() => {
                match ev {
                    Ok(AppEvent::IncomingMessage { message, .. }) => {
                        if message.body == "Secret P2P msg" {
                            received = true;
                        }
                    }
                    Ok(AppEvent::Error(err)) => {
                        println!("s2 error: {err}");
                    }
                    _ => {}
                }
            }
            _ = tokio::time::sleep(std::time::Duration::from_millis(50)) => {}
        }
    }

    assert!(!delivery_failed, "Delivery failed!");
    assert!(received, "Bob did not receive secret message!");

    // Now Bob replies back to Alice in the same secret chat
    s2.commands()
        .send(AppCommand::SendText {
            chat_id: secret_chat_id,
            body: "Secret reply from Bob".into(),
        })
        .await
        .unwrap();

    let mut reply_received = false;
    let start = std::time::Instant::now();
    while start.elapsed() < timeout && !reply_received {
        tokio::select! {
            ev = s1.events.recv() => {
                if let Ok(AppEvent::IncomingMessage { message, .. }) = ev
                    && message.body == "Secret reply from Bob" {
                        reply_received = true;
                    }
            }
            _ = tokio::time::sleep(std::time::Duration::from_millis(50)) => {}
        }
    }

    assert!(reply_received, "Alice did not receive Bob's reply!");

    let _ = s1.commands().send(AppCommand::Shutdown).await;
    let _ = s2.commands().send(AppCommand::Shutdown).await;
    let _ = std::fs::remove_dir_all(&dir1);
    let _ = std::fs::remove_dir_all(&dir2);
}

#[tokio::test]
async fn test_session_concurrent_lock_fails_with_is_already_running() {
    let dir =
        std::env::temp_dir().join(format!("glyph-test-lock-{}", glyph_protocol::unix_now_ms()));
    let s1 = Session::start_with_dir(dir.clone(), Some("User1".into())).await;
    assert!(s1.is_ok(), "First session should start cleanly");

    // Attempting to start a second session in the same directory should fail with is_already_running
    let s2 = Session::start_with_dir(dir.clone(), Some("User2".into())).await;
    assert!(s2.is_err(), "Second session should fail because DB is locked");
    let err = s2.err().unwrap();
    assert!(
        err.is_already_running(),
        "Error should be recognized as already running / database open, got: {err:?}"
    );

    let s1 = s1.unwrap();
    let _ = s1.commands().send(AppCommand::Shutdown).await;
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn test_p2p_voice_call_flow() {
    let dir1 = std::env::temp_dir().join(format!("glyph-call-test-1-{}", unix_now_ms()));
    let dir2 = std::env::temp_dir().join(format!("glyph-call-test-2-{}", unix_now_ms()));

    let s1 = Session::start_with_dir(dir1.clone(), Some("Alice".into())).await.unwrap();
    let s2 = Session::start_with_dir(dir2.clone(), Some("Bob".into())).await.unwrap();

    let mut ticket2 = None;
    while let Ok(ev) = s2.events.recv().await {
        if let AppEvent::Ready { ticket, .. } = ev {
            ticket2 = Some(ticket);
            break;
        }
    }
    let ticket2 = ticket2.expect("bob ready");

    while let Ok(ev) = s1.events.recv().await {
        if let AppEvent::Ready { .. } = ev {
            break;
        }
    }

    s1.commands().send(AppCommand::AddContact(ticket2)).await.unwrap();

    let timeout = std::time::Duration::from_secs(25);
    let start = std::time::Instant::now();
    let mut s1_saw_s2_online = false;
    let mut s2_saw_s1_online = false;
    let mut chat_id = None;

    while start.elapsed() < timeout && (!s1_saw_s2_online || !s2_saw_s1_online || chat_id.is_none())
    {
        tokio::select! {
            ev = s1.events.recv() => {
                match ev {
                    Ok(AppEvent::PeerOnline { endpoint_id, .. }) if endpoint_id == s2.endpoint_id => {
                        s1_saw_s2_online = true;
                    }
                    Ok(AppEvent::ChatOpened(cid)) => {
                        chat_id = Some(cid);
                    }
                    _ => {}
                }
            }
            ev = s2.events.recv() => {
                if let Ok(AppEvent::PeerOnline { endpoint_id, .. }) = ev
                    && endpoint_id == s1.endpoint_id {
                        s2_saw_s1_online = true;
                    }
            }
            _ = tokio::time::sleep(std::time::Duration::from_millis(50)) => {}
        }
    }

    assert!(s1_saw_s2_online);
    assert!(s2_saw_s1_online);
    let chat_id = chat_id.expect("chat opened on s1");

    s2.commands()
        .send(AppCommand::SetMediaConfig(glyph_protocol::MediaConfig {
            start_call_muted: true,
            ..Default::default()
        }))
        .await
        .unwrap();

    // 1. Alice starts an audio call to Bob
    s1.commands().send(AppCommand::StartCall { chat_id, video: false }).await.unwrap();

    // 2. Wait for Alice to enter Outgoing, and Bob to enter Incoming
    let mut alice_outgoing = false;
    let mut bob_incoming = false;
    let start = std::time::Instant::now();

    while start.elapsed() < timeout && (!alice_outgoing || !bob_incoming) {
        tokio::select! {
            ev = s1.events.recv() => {
                if let Ok(AppEvent::Call(CallPhase::Outgoing { .. })) = ev {
                    alice_outgoing = true;
                }
            }
            ev = s2.events.recv() => {
                if let Ok(AppEvent::Call(CallPhase::Incoming { .. })) = ev {
                    bob_incoming = true;
                }
            }
            _ = tokio::time::sleep(std::time::Duration::from_millis(50)) => {}
        }
    }

    assert!(alice_outgoing, "Alice must be in Outgoing call phase");
    assert!(bob_incoming, "Bob must receive Incoming call phase");

    // 3. Bob accepts the call
    s2.commands().send(AppCommand::AcceptCall).await.unwrap();

    // 4. Both Alice and Bob must become Active
    let mut alice_active = false;
    let mut bob_active = false;
    let start = std::time::Instant::now();

    while start.elapsed() < timeout && (!alice_active || !bob_active) {
        tokio::select! {
            ev = s1.events.recv() => {
                if let Ok(AppEvent::Call(CallPhase::Active { muted, .. })) = ev {
                    assert!(!muted);
                    alice_active = true;
                }
            }
            ev = s2.events.recv() => {
                if let Ok(AppEvent::Call(CallPhase::Active { muted, .. })) = ev {
                    assert!(muted);
                    bob_active = true;
                }
            }
            _ = tokio::time::sleep(std::time::Duration::from_millis(50)) => {}
        }
    }

    assert!(alice_active, "Alice must become Active after Bob accepts");
    assert!(bob_active, "Bob must become Active after accepting");

    // 5. Alice mutes her microphone
    s1.commands().send(AppCommand::MuteCall { muted: true }).await.unwrap();
    let mut alice_muted = false;
    let start = std::time::Instant::now();
    while start.elapsed() < timeout && !alice_muted {
        if let Ok(AppEvent::Call(CallPhase::Active { muted: true, .. })) = s1.events.recv().await {
            alice_muted = true;
        }
    }
    assert!(alice_muted, "Alice's active call must reflect muted state");

    // 6. Bob hangs up the call
    s2.commands().send(AppCommand::HangupCall).await.unwrap();

    // 7. Both must transition to Idle
    let mut alice_idle = false;
    let mut bob_idle = false;
    let start = std::time::Instant::now();

    while start.elapsed() < timeout && (!alice_idle || !bob_idle) {
        tokio::select! {
            ev = s1.events.recv() => {
                if let Ok(AppEvent::Call(CallPhase::Idle)) = ev {
                    alice_idle = true;
                }
            }
            ev = s2.events.recv() => {
                if let Ok(AppEvent::Call(CallPhase::Idle)) = ev {
                    bob_idle = true;
                }
            }
            _ = tokio::time::sleep(std::time::Duration::from_millis(50)) => {}
        }
    }

    assert!(alice_idle, "Alice must return to Idle after hangup");
    assert!(bob_idle, "Bob must return to Idle after hangup");

    let _ = s1.commands().send(AppCommand::Shutdown).await;
    let _ = s2.commands().send(AppCommand::Shutdown).await;
    let _ = std::fs::remove_dir_all(&dir1);
    let _ = std::fs::remove_dir_all(&dir2);
}
