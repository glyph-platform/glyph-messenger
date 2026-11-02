//! Exercise the application handlers with a capture at the cloud transport boundary.
use super::*;

async fn fixture() -> (RunState, async_channel::Receiver<glyph_protocol::ServerEnvelope>, ChatRecord)
{
    let signer = Identity::generate();
    let dir = std::env::temp_dir().join(format!("glyph-cloud-security-{}", signer.endpoint_id()));
    std::fs::create_dir_all(&dir).unwrap();
    let store = Store::open(&dir.join("glyph.redb")).unwrap();
    let mls = MlsEngine::open(&dir.join("mls"), signer.endpoint_id()).unwrap();
    let node = Node::start(NodeConfig {
        identity: signer.clone(),
        display_name: "test".into(),
        data_dir: dir.clone(),
        relay_urls: Vec::new(),
    })
    .await
    .unwrap();
    let sync_client = Arc::new(SyncClient::new(
        node.endpoint.clone(),
        signer.clone(),
        "test".into(),
        SyncConfig { server_target: signer.endpoint_id().to_string(), ..SyncConfig::default() },
    ));
    let (cloud_tx, cloud_rx) = async_channel::unbounded();
    let (_, sync_rx) = async_channel::unbounded();
    let (app_tx, _) = async_channel::unbounded();
    let (_, cmd_rx) = mpsc::channel(1);
    // The larger endpoint waits for its peer's bootstrap; no network key query is needed.
    let chat = ChatRecord::direct(signer.endpoint_id(), EndpointId([0; 32]), "peer".into());
    store.upsert_chat(&chat).unwrap();
    (
        RunState {
            identity: IdentityContext { signer, profile: store.profile().unwrap() },
            messaging: MessagingContext { mls, key_packages: HashMap::new(), active_chat: None },
            delivery: DeliveryContext {
                cloud_capture: Some(cloud_tx),
                direct_capture: None,
                node,
                connected_peers: HashSet::new(),
                sync_client,
                sync_rx,
            },
            calls: CallsContext {
                default_muted: false,
                default_camera_off: false,
                initially_muted: false,
                phase: CallPhase::Idle,
                participants: vec![],
                shared_media: SharedMediaPhase::Idle,
                current_media: None,
            },
            attachments: AttachmentContext { data_dir: dir },
            store,
            app_tx,
            cmd_rx,
        },
        cloud_rx,
        chat,
    )
}

fn chat_payload(chat_id: ChatId) -> Payload {
    Payload::Chat {
        chat_id,
        message_id: MessageId::new(),
        body: "private message".into(),
        reply_to: None,
        attachments: vec![],
    }
}

#[tokio::test]
async fn cloud_without_mls_preserves_message_and_emits_no_envelope() {
    let (mut state, wire, chat) = fixture().await;
    assert!(matches!(
        send_text(&mut state, chat.id, "private message".into()).await,
        Err(CoreError::MlsNotReady(_))
    ));
    let messages = state.store.messages(chat.id, 10).unwrap();
    assert_eq!(messages.len(), 1);
    assert_eq!(messages[0].body, "private message");
    assert_eq!(messages[0].status, MessageStatus::Failed);
    assert!(retry_message(&mut state, chat.id, messages[0].id).await.is_err());
    assert!(wire.is_empty());
    assert!(state.store.outbox_peers().unwrap().is_empty());
    assert!(send_payload(&mut state, &chat, chat_payload(chat.id)).await.is_err());
    assert!(wire.is_empty());
    state.delivery.node.shutdown().await.unwrap();
}

#[tokio::test]
async fn cloud_encryption_error_emits_no_envelope_and_keeps_retry() {
    let (mut state, wire, chat) = fixture().await;
    // Real inconsistent persisted state: a known group whose MLS secrets are missing.
    let broken_dir = state.attachments.data_dir.join("broken-mls");
    std::fs::create_dir_all(&broken_dir).unwrap();
    let mut groups = 1u64.to_be_bytes().to_vec();
    groups.extend_from_slice(&chat.id.0);
    std::fs::write(broken_dir.join("groups.bin"), groups).unwrap();
    state.messaging.mls =
        MlsEngine::open(&broken_dir, state.identity.signer.endpoint_id()).unwrap();
    assert!(state.messaging.mls.has_group(chat.id));
    assert!(matches!(
        send_text(&mut state, chat.id, "private message".into()).await,
        Err(CoreError::Crypto(_))
    ));
    assert!(wire.is_empty());
    assert!(state.store.outbox_peers().unwrap().is_empty());
    let failed = state.store.messages(chat.id, 10).unwrap().pop().unwrap();
    assert_eq!(failed.status, MessageStatus::Failed);
    assert_eq!(failed.body, "private message");

    // Repair keys, then retry the same stored message through the same handler.
    state.messaging.mls = MlsEngine::open(
        &state.attachments.data_dir.join("repaired-mls"),
        state.identity.signer.endpoint_id(),
    )
    .unwrap();
    let mut peer =
        MlsEngine::open(&state.attachments.data_dir.join("peer-mls"), chat.peer.unwrap()).unwrap();
    state.messaging.mls.create_group(chat.id).unwrap();
    let added = state.messaging.mls.add_member(chat.id, &peer.key_package().unwrap()).unwrap();
    peer.join_welcome(chat.id, &added.welcome, &added.ratchet_tree).unwrap();
    retry_message(&mut state, chat.id, failed.id).await.unwrap();
    let envelope = wire.try_recv().unwrap();
    assert!(wire.is_empty());
    assert!(glyph_protocol::decode_payload(&envelope.ciphertext).is_err());
    assert!(!envelope.ciphertext.windows(failed.body.len()).any(|w| w == failed.body.as_bytes()));
    match peer.decrypt(chat.id, state.identity.signer.endpoint_id(), &envelope.ciphertext).unwrap()
    {
        MlsPlaintext::Application { sender, bytes } => {
            assert_eq!(sender, state.identity.signer.endpoint_id());
            assert!(matches!(glyph_protocol::decode_payload(&bytes).unwrap(),
                Payload::Chat { message_id, body, .. } if message_id == failed.id && body == failed.body));
        }
        _ => panic!("expected MLS application"),
    }
    assert_eq!(
        state.store.get_message(chat.id, failed.id).unwrap().unwrap().status,
        MessageStatus::Sent
    );
    state.delivery.node.shutdown().await.unwrap();
}

#[tokio::test]
async fn cloud_rejects_plaintext_with_and_without_mls() {
    let (mut state, wire, chat) = fixture().await;
    for with_mls in [false, true] {
        if with_mls {
            state.messaging.mls.create_group(chat.id).unwrap();
        }
        let payload = chat_payload(chat.id);
        let Payload::Chat { message_id, .. } = &payload else { unreachable!() };
        let message_id = *message_id;
        handle_sync(
            &mut state,
            SyncEvent::EnvelopesReceived(vec![glyph_protocol::ServerEnvelope {
                seq_id: 1,
                chat_id: chat.id,
                sender: chat.peer.unwrap(),
                timestamp_ms: unix_now_ms(),
                ciphertext: glyph_protocol::encode_payload(&payload).unwrap(),
            }]),
        )
        .await;
        assert!(state.store.find_message(message_id).unwrap().is_none());
        assert!(wire.is_empty(), "rejected plaintext must not cause a receipt");
    }
    state.delivery.node.shutdown().await.unwrap();
}

#[tokio::test]
async fn cloud_accepts_mls_and_checks_authenticated_author() {
    let (mut state, wire, chat) = fixture().await;
    let mut peer =
        MlsEngine::open(&state.attachments.data_dir.join("sender-mls"), chat.peer.unwrap())
            .unwrap();
    peer.create_group(chat.id).unwrap();
    let added = peer.add_member(chat.id, &state.messaging.mls.key_package().unwrap()).unwrap();
    state.messaging.mls.join_welcome(chat.id, &added.welcome, &added.ratchet_tree).unwrap();
    for authenticated in [false, true] {
        let payload = chat_payload(chat.id);
        let Payload::Chat { message_id, .. } = &payload else { unreachable!() };
        let message_id = *message_id;
        let encrypted = peer
            .encrypt_application(chat.id, &glyph_protocol::encode_payload(&payload).unwrap())
            .unwrap();
        let sender = if authenticated { chat.peer.unwrap() } else { EndpointId([9; 32]) };
        let mut server_envelope = encrypted.into_server_envelope(sender, unix_now_ms());
        server_envelope.seq_id = 1;
        handle_sync(&mut state, SyncEvent::EnvelopesReceived(vec![server_envelope])).await;
        assert_eq!(state.store.find_message(message_id).unwrap().is_some(), authenticated);
        if authenticated {
            let receipt = wire.try_recv().expect("encrypted delivery receipt");
            assert!(glyph_protocol::decode_payload(&receipt.ciphertext).is_err());
            assert!(matches!(
                peer.decrypt(chat.id, state.identity.signer.endpoint_id(), &receipt.ciphertext)
                    .unwrap(),
                MlsPlaintext::Application { .. }
            ));
        }
        assert!(wire.is_empty());
    }
    state.delivery.node.shutdown().await.unwrap();
}

fn incoming_peer(state: &mut RunState, chat: &ChatRecord) -> MlsEngine {
    let mut peer =
        MlsEngine::open(&state.attachments.data_dir.join("delivery-sender"), chat.peer.unwrap())
            .unwrap();
    peer.create_group(chat.id).unwrap();
    let added = peer.add_member(chat.id, &state.messaging.mls.key_package().unwrap()).unwrap();
    state.messaging.mls.join_welcome(chat.id, &added.welcome, &added.ratchet_tree).unwrap();
    peer
}

fn restart_delivery_storage(state: &mut RunState) {
    let dir = &state.attachments.data_dir;
    // Drop both real handles before reopening, exactly as a new process does.
    let placeholder = Store::open(&dir.join("placeholder.redb")).unwrap();
    drop(std::mem::replace(&mut state.store, placeholder));
    state.store = Store::open(&dir.join("glyph.redb")).unwrap();
    let placeholder =
        MlsEngine::open(&dir.join("placeholder-mls"), state.identity.signer.endpoint_id()).unwrap();
    drop(std::mem::replace(&mut state.messaging.mls, placeholder));
    state.messaging.mls =
        MlsEngine::open(&dir.join("mls"), state.identity.signer.endpoint_id()).unwrap();
}

#[tokio::test]
async fn deleted_records_stay_deleted_after_restart_and_background_delivery() {
    let (mut state, _, chat) = fixture().await;
    let peer = chat.peer.unwrap();
    upsert_online(&state, peer, "peer".into());
    let message = MessageRecord {
        id: MessageId::new(),
        chat_id: chat.id,
        sender: peer,
        body: "old message".into(),
        timestamp_ms: 1,
        status: MessageStatus::Delivered,
        outgoing: false,
        attachments: vec![],
    };
    state.store.insert_message(&message).unwrap();
    state.store.delete_contact(peer).unwrap();
    state.store.delete_chat(chat.id).unwrap();
    restart_delivery_storage(&mut state);

    upsert_online(&state, peer, "updated profile".into());
    assert!(state.store.get_contact(peer).unwrap().is_none());
    apply_mls_plaintext(&mut state, peer, chat.id, Some(1), MlsPlaintext::Welcome).await.unwrap();
    handle_incoming_chat(
        &mut state,
        peer,
        chat.id,
        message.id,
        message.body,
        vec![],
        1,
        false,
        Some(2),
    )
    .await
    .unwrap();
    assert_eq!(state.store.get_sync_cursor(chat.id).unwrap(), 2);
    assert!(state.store.get_chat(chat.id).unwrap().is_none());
    assert!(state.store.get_message(chat.id, message.id).unwrap().is_none());

    start_direct_chat(&mut state, peer).await.unwrap();
    assert!(!state.store.is_deleted_chat(chat.id).unwrap());
    assert!(state.store.messages(chat.id, 10).unwrap().is_empty());
}

#[tokio::test]
async fn delivery_faults_restart_redelivery_and_sequence_gap() {
    for commit in [false, true] {
        let (mut state, receipts, chat) = fixture().await;
        let mut peer = incoming_peer(&mut state, &chat);
        let payload = chat_payload(chat.id);
        let Payload::Chat { message_id, .. } = &payload else { unreachable!() };
        let message_id = *message_id;
        let encrypted = peer
            .encrypt_application(chat.id, &glyph_protocol::encode_payload(&payload).unwrap())
            .unwrap();
        let mut envelope = encrypted.into_server_envelope(chat.peer.unwrap(), unix_now_ms());
        envelope.seq_id = 1;
        state.store.inject_delivery_failure(commit);
        handle_sync(&mut state, SyncEvent::EnvelopesReceived(vec![envelope.clone()])).await;
        assert!(state.store.find_message(message_id).unwrap().is_none());
        assert_eq!(state.store.get_sync_cursor(chat.id).unwrap(), 0);
        assert!(receipts.is_empty(), "failed persistence must not emit Delivered");
        assert_eq!(state.messaging.mls.pending_applied().unwrap().len(), 1);

        restart_delivery_storage(&mut state);
        recover_mls_journal(&mut state).await.unwrap();
        assert_eq!(state.store.get_sync_cursor(chat.id).unwrap(), 1);
        assert_eq!(state.store.messages(chat.id, 10).unwrap().len(), 1);
        assert_eq!(state.store.get_chat(chat.id).unwrap().unwrap().unread, 1);
        assert_eq!(receipts.len(), 1);
        receipts.try_recv().unwrap();
        assert!(state.messaging.mls.pending_applied().unwrap().is_empty());

        // The original sequence retries its ACK without decrypting again.
        handle_sync(&mut state, SyncEvent::EnvelopesReceived(vec![envelope.clone()])).await;
        assert_eq!(receipts.len(), 1);
        receipts.try_recv().unwrap();
        // A lost server acceptance ACK can cause identical ciphertext at a new sequence.
        envelope.seq_id = 2;
        handle_sync(&mut state, SyncEvent::EnvelopesReceived(vec![envelope.clone()])).await;
        assert_eq!(state.store.get_sync_cursor(chat.id).unwrap(), 2);
        assert_eq!(state.store.messages(chat.id, 10).unwrap().len(), 1);
        assert_eq!(state.store.get_chat(chat.id).unwrap().unwrap().unread, 1);
        assert_eq!(receipts.len(), 1);
        receipts.try_recv().unwrap();
        envelope.seq_id = 4;
        handle_sync(&mut state, SyncEvent::EnvelopesReceived(vec![envelope])).await;
        assert_eq!(state.store.get_sync_cursor(chat.id).unwrap(), 2);
        assert!(receipts.is_empty());
        state.delivery.node.shutdown().await.unwrap();
    }
}

#[tokio::test]
async fn direct_mls_failure_recovers_and_duplicate_repeats_only_receipt() {
    let (mut state, receipts, chat) = fixture().await;
    let mut peer = incoming_peer(&mut state, &chat);
    let payload = chat_payload(chat.id);
    let bytes = glyph_protocol::encode_payload(&payload).unwrap();
    let ciphertext = peer.encrypt(chat.id, &bytes).unwrap();
    state.store.inject_delivery_failure(true);
    assert!(
        ingest_mls(&mut state, chat.peer.unwrap(), chat.id, ciphertext.clone(), vec![], None)
            .await
            .is_err()
    );
    assert!(receipts.is_empty());
    restart_delivery_storage(&mut state);
    recover_mls_journal(&mut state).await.unwrap();
    assert_eq!(receipts.len(), 1);
    receipts.try_recv().unwrap();
    restart_delivery_storage(&mut state);
    ingest_mls(&mut state, chat.peer.unwrap(), chat.id, ciphertext, vec![], None).await.unwrap();
    assert_eq!(receipts.len(), 1);
    assert_eq!(state.store.messages(chat.id, 10).unwrap().len(), 1);
    assert_eq!(state.store.get_chat(chat.id).unwrap().unwrap().unread, 1);
    assert!(state.messaging.mls.pending_applied().unwrap().is_empty());
    state.delivery.node.shutdown().await.unwrap();
}

#[tokio::test]
async fn welcome_cursor_failure_recovers_without_consuming_welcome_twice() {
    let (mut state, receipts, chat) = fixture().await;
    let mut peer =
        MlsEngine::open(&state.attachments.data_dir.join("welcome-peer"), chat.peer.unwrap())
            .unwrap();
    peer.create_group(chat.id).unwrap();
    let added = peer.add_member(chat.id, &state.messaging.mls.key_package().unwrap()).unwrap();
    state.store.inject_delivery_failure(true);
    assert!(
        ingest_mls(
            &mut state,
            chat.peer.unwrap(),
            chat.id,
            added.welcome.clone(),
            added.ratchet_tree.clone(),
            Some(1)
        )
        .await
        .is_err()
    );
    assert_eq!(state.store.get_sync_cursor(chat.id).unwrap(), 0);
    assert!(receipts.is_empty());
    restart_delivery_storage(&mut state);
    recover_mls_journal(&mut state).await.unwrap();
    assert!(state.messaging.mls.has_group(chat.id));
    assert_eq!(state.store.get_sync_cursor(chat.id).unwrap(), 1);
    assert!(state.messaging.mls.pending_applied().unwrap().is_empty());
    state.delivery.node.shutdown().await.unwrap();
}

#[tokio::test]
async fn outbound_journal_survives_failed_outbox_commit_and_queue_acceptance() {
    let (mut state, cloud, _) = fixture().await;
    let (transport_tx, transport_rx) = async_channel::unbounded();
    state.delivery.direct_capture = Some(transport_tx);
    let peer_id = EndpointId([0; 32]);
    let chat = ChatRecord::secret(state.identity.signer.endpoint_id(), peer_id, "secret".into());
    state.store.upsert_chat(&chat).unwrap();
    let _peer = incoming_peer(&mut state, &chat);
    let payload = chat_payload(chat.id);
    let Payload::Chat { message_id, .. } = payload.clone() else { unreachable!() };
    let msg = MessageRecord {
        id: message_id,
        chat_id: chat.id,
        sender: state.identity.signer.endpoint_id(),
        body: "private message".into(),
        timestamp_ms: 1,
        status: MessageStatus::Sent,
        outgoing: true,
        attachments: vec![],
    };
    state.store.insert_message(&msg).unwrap();
    state.store.inject_delivery_failure(true);
    assert!(seal_and_send(&mut state, &chat, payload).await.is_err());
    assert_eq!(state.messaging.mls.pending_sends().unwrap().len(), 1);
    assert!(state.store.peek_outbox(peer_id).unwrap().is_empty());
    assert!(transport_rx.is_empty(), "failed outbox commit must not enqueue transport bytes");
    restart_delivery_storage(&mut state);
    flush_mls_outgoing(&mut state).await.unwrap();
    assert_eq!(transport_rx.len(), 1);
    assert!(state.messaging.mls.pending_sends().unwrap().is_empty());
    assert_eq!(state.store.peek_outbox(peer_id).unwrap().len(), 1);
    flush_peer_outbox(&state, peer_id).await;
    assert_eq!(transport_rx.len(), 2, "transport queue accepted both attempts");
    assert_eq!(state.store.peek_outbox(peer_id).unwrap().len(), 1);
    assert!(cloud.is_empty());
    assert_eq!(state.store.find_message(message_id).unwrap().unwrap().status, MessageStatus::Sent);
    state.store.inject_delivery_failure(true);
    assert!(
        handle_receipt_or_ack(&state, peer_id, message_id, ReceiptKind::Delivered).await.is_err()
    );
    assert_eq!(state.store.peek_outbox(peer_id).unwrap().len(), 1);
    assert_eq!(state.store.find_message(message_id).unwrap().unwrap().status, MessageStatus::Sent);
    restart_delivery_storage(&mut state);
    handle_receipt_or_ack(&state, peer_id, message_id, ReceiptKind::Delivered).await.unwrap();
    assert!(state.store.peek_outbox(peer_id).unwrap().is_empty());
    assert_eq!(
        state.store.find_message(message_id).unwrap().unwrap().status,
        MessageStatus::Delivered
    );
    state.delivery.node.shutdown().await.unwrap();
}

#[tokio::test]
async fn server_acceptance_and_own_sequence_do_not_mark_recipient_delivery() {
    let (mut state, wire, chat) = fixture().await;
    let _peer = incoming_peer(&mut state, &chat);
    send_text(&mut state, chat.id, "server accepted".into()).await.unwrap();
    let msg = state.store.messages(chat.id, 10).unwrap().pop().unwrap();
    assert_eq!(msg.status, MessageStatus::Sent);
    let mut own = wire.try_recv().unwrap();
    own.seq_id = 1;
    state.store.inject_delivery_failure(true);
    handle_sync(&mut state, SyncEvent::EnvelopesReceived(vec![own.clone()])).await;
    assert_eq!(state.store.get_sync_cursor(chat.id).unwrap(), 0);
    restart_delivery_storage(&mut state);
    handle_sync(&mut state, SyncEvent::EnvelopesReceived(vec![own])).await;
    assert_eq!(state.store.get_sync_cursor(chat.id).unwrap(), 1);
    assert_eq!(state.store.find_message(msg.id).unwrap().unwrap().status, MessageStatus::Sent);
    assert!(wire.is_empty());
    state.delivery.node.shutdown().await.unwrap();
}

#[tokio::test]
async fn receipt_transport_failure_after_commit_recovers_and_repeats_ack() {
    let (mut state, receipts, chat) = fixture().await;
    let mut peer = incoming_peer(&mut state, &chat);
    let payload = chat_payload(chat.id);
    let encrypted = peer
        .encrypt_application(chat.id, &glyph_protocol::encode_payload(&payload).unwrap())
        .unwrap();
    let mut envelope = encrypted.into_server_envelope(chat.peer.unwrap(), unix_now_ms());
    envelope.seq_id = 1;
    receipts.close();
    handle_sync(&mut state, SyncEvent::EnvelopesReceived(vec![envelope])).await;
    assert_eq!(state.store.get_sync_cursor(chat.id).unwrap(), 1);
    assert_eq!(state.store.messages(chat.id, 10).unwrap().len(), 1);
    assert_eq!(state.messaging.mls.pending_applied().unwrap().len(), 1);
    assert_eq!(state.messaging.mls.pending_sends().unwrap().len(), 1);
    restart_delivery_storage(&mut state);
    let (tx, receipts) = async_channel::unbounded();
    state.delivery.cloud_capture = Some(tx);
    flush_mls_outgoing(&mut state).await.unwrap();
    recover_mls_journal(&mut state).await.unwrap();
    assert!(!receipts.is_empty());
    assert!(state.messaging.mls.pending_applied().unwrap().is_empty());
    assert!(state.messaging.mls.pending_sends().unwrap().is_empty());
    assert_eq!(state.store.messages(chat.id, 10).unwrap().len(), 1);
    assert_eq!(state.store.get_chat(chat.id).unwrap().unwrap().unread, 1);
    state.delivery.node.shutdown().await.unwrap();
}

#[tokio::test]
async fn processing_failure_retains_journal_and_blocks_later_sequence() {
    let (mut state, receipts, chat) = fixture().await;
    let mut peer = incoming_peer(&mut state, &chat);
    let encrypted = peer.encrypt_application(chat.id, b"invalid application encoding").unwrap();
    let mut envelope = encrypted.into_server_envelope(chat.peer.unwrap(), unix_now_ms());
    envelope.seq_id = 1;
    handle_sync(&mut state, SyncEvent::EnvelopesReceived(vec![envelope])).await;
    restart_delivery_storage(&mut state);
    let payload = glyph_protocol::encode_payload(&chat_payload(chat.id)).unwrap();
    let mut next = peer
        .encrypt_application(chat.id, &payload)
        .unwrap()
        .into_server_envelope(chat.peer.unwrap(), unix_now_ms());
    next.seq_id = 2;
    handle_sync(&mut state, SyncEvent::EnvelopesReceived(vec![next])).await;
    assert_eq!(state.store.get_sync_cursor(chat.id).unwrap(), 0);
    assert_eq!(state.messaging.mls.pending_applied().unwrap().len(), 1);
    assert!(state.store.messages(chat.id, 10).unwrap().is_empty());
    assert!(receipts.is_empty());
    state.delivery.node.shutdown().await.unwrap();
}
