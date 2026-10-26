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
                node,
                connected_peers: HashSet::new(),
                sync_client,
                sync_rx,
            },
            calls: CallsContext {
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
    match peer.decrypt(chat.id, &envelope.ciphertext).unwrap() {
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
        handle_sync(
            &mut state,
            SyncEvent::EnvelopesReceived(vec![
                encrypted.into_server_envelope(sender, unix_now_ms()),
            ]),
        )
        .await;
        assert_eq!(state.store.find_message(message_id).unwrap().is_some(), authenticated);
        if authenticated {
            let receipt = wire.try_recv().expect("encrypted delivery receipt");
            assert!(glyph_protocol::decode_payload(&receipt.ciphertext).is_err());
            assert!(matches!(
                peer.decrypt(chat.id, &receipt.ciphertext).unwrap(),
                MlsPlaintext::Application { .. }
            ));
        }
        assert!(wire.is_empty());
    }
    state.delivery.node.shutdown().await.unwrap();
}
