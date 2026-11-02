use std::path::Path;

use glyph_protocol::{ChatId, EndpointId, MessageId};
use redb::{Database, ReadableTable, ReadableTableMetadata, TableDefinition};

use crate::error::{Result, StoreError};
use crate::models::{ChatKind, ChatRecord, ContactRecord, MessageRecord, MessageStatus, Profile};
use glyph_protocol::PresenceStatus;

const CONTACTS: TableDefinition<&[u8], &[u8]> = TableDefinition::new("contacts");
const CHATS: TableDefinition<&[u8], &[u8]> = TableDefinition::new("chats");
const DELETED_CONTACTS: TableDefinition<&[u8], ()> = TableDefinition::new("deleted_contacts");
const DELETED_CHATS: TableDefinition<&[u8], ()> = TableDefinition::new("deleted_chats");
const DELETED_MESSAGES: TableDefinition<&[u8], ()> = TableDefinition::new("deleted_chat_messages");
const MESSAGES: TableDefinition<&[u8], &[u8]> = TableDefinition::new("messages");
const MESSAGE_BY_ID: TableDefinition<&[u8; 16], &[u8]> = TableDefinition::new("message_by_id");
const OUTBOX: TableDefinition<&[u8], &[u8]> = TableDefinition::new("outbox");
const OUTBOX_MESSAGE: TableDefinition<&[u8], &[u8]> = TableDefinition::new("outbox_message");
const META: TableDefinition<&str, &[u8]> = TableDefinition::new("meta");
const SYNC_CURSORS: TableDefinition<&[u8], u64> = TableDefinition::new("sync_cursors");
const SYNC_APPLIED: TableDefinition<&[u8], &[u8]> = TableDefinition::new("sync_applied");

use crate::events::StoreEvent;
use tokio::sync::broadcast;

/// Local source of truth. All values are length-prefixed field encodings so
/// we don't pull a second serializer into the store crate.
#[derive(Clone)]
pub struct Store {
    db: std::sync::Arc<Database>,
    change_tx: broadcast::Sender<StoreEvent>,
    #[cfg(any(test, feature = "test-support"))]
    fail_next_commit: std::sync::Arc<std::sync::atomic::AtomicBool>,
    #[cfg(any(test, feature = "test-support"))]
    fail_next_write: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

impl Store {
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let db = Database::create(path)?;
        let (change_tx, _) = broadcast::channel(1024);
        let store = Self {
            db: std::sync::Arc::new(db),
            change_tx,
            #[cfg(any(test, feature = "test-support"))]
            fail_next_commit: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
            #[cfg(any(test, feature = "test-support"))]
            fail_next_write: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
        };
        store.init()?;
        Ok(store)
    }

    /// Subscribe to reactive store mutations.
    pub fn subscribe(&self) -> broadcast::Receiver<StoreEvent> {
        self.change_tx.subscribe()
    }

    /// Emit a change notification to all active subscribers.
    pub fn notify(&self, event: StoreEvent) {
        let _ = self.change_tx.send(event);
    }

    fn init(&self) -> Result<()> {
        let tx = self.db.begin_write()?;
        {
            let _ = tx.open_table(CONTACTS)?;
            let _ = tx.open_table(DELETED_CONTACTS)?;
            let _ = tx.open_table(CHATS)?;
            let _ = tx.open_table(DELETED_CHATS)?;
            let _ = tx.open_table(DELETED_MESSAGES)?;
            let messages = tx.open_table(MESSAGES)?;
            let mut by_id = tx.open_table(MESSAGE_BY_ID)?;
            let _ = tx.open_table(OUTBOX)?;
            let _ = tx.open_table(OUTBOX_MESSAGE)?;
            let _ = tx.open_table(META)?;
            let _ = tx.open_table(SYNC_CURSORS)?;
            let _ = tx.open_table(SYNC_APPLIED)?;

            // Auto-index existing messages if the index is empty but messages exist
            if by_id.is_empty()? && !messages.is_empty()? {
                for entry in messages.iter()? {
                    let (k, _) = entry?;
                    let key = k.value();
                    if key.len() >= 56 {
                        let mut id = [0u8; 16];
                        id.copy_from_slice(&key[40..56]);
                        by_id.insert(&id, key)?;
                    }
                }
            }
        }
        tx.commit()?;
        Ok(())
    }

    pub fn profile(&self) -> Result<Profile> {
        let tx = self.db.begin_read()?;
        let table = tx.open_table(META)?;
        if let Some(v) = table.get("profile")? {
            return decode_profile(v.value());
        }
        match table.get("display_name")? {
            Some(v) => Ok(Profile {
                display_name: String::from_utf8_lossy(v.value()).into_owned(),
                ..Profile::default()
            }),
            None => Ok(Profile::default()),
        }
    }

    pub fn set_profile(&self, profile: &Profile) -> Result<()> {
        let tx = self.db.begin_write()?;
        {
            let mut table = tx.open_table(META)?;
            let bytes = encode_profile(profile);
            table.insert("profile", bytes.as_slice())?;
            table.insert("display_name", profile.display_name.as_bytes())?;
        }
        tx.commit()?;
        self.notify(StoreEvent::ProfileChanged);
        Ok(())
    }

    pub fn set_display_name(&self, name: &str) -> Result<()> {
        let mut profile = self.profile()?;
        profile.display_name = name.to_string();
        self.set_profile(&profile)
    }

    pub fn is_deleted_contact(&self, id: EndpointId) -> Result<bool> {
        let tx = self.db.begin_read()?;
        Ok(tx.open_table(DELETED_CONTACTS)?.get(id.as_bytes().as_slice())?.is_some())
    }

    pub fn upsert_contact(&self, contact: &ContactRecord) -> Result<()> {
        let tx = self.db.begin_write()?;
        {
            tx.open_table(DELETED_CONTACTS)?.remove(contact.endpoint_id.as_bytes().as_slice())?;
            let mut table = tx.open_table(CONTACTS)?;
            let bytes = encode_contact(contact);
            table.insert(contact.endpoint_id.as_bytes().as_slice(), bytes.as_slice())?;
        }
        tx.commit()?;
        self.notify(StoreEvent::ContactChanged { endpoint_id: contact.endpoint_id });
        Ok(())
    }

    pub fn delete_contact(&self, id: EndpointId) -> Result<()> {
        let tx = self.db.begin_write()?;
        {
            tx.open_table(DELETED_CONTACTS)?.insert(id.as_bytes().as_slice(), ())?;
            let mut table = tx.open_table(CONTACTS)?;
            table.remove(id.as_bytes().as_slice())?;
        }
        tx.commit()?;
        self.notify(StoreEvent::ContactChanged { endpoint_id: id });
        Ok(())
    }

    pub fn reset_all_contacts_presence(&self) -> Result<()> {
        let tx = self.db.begin_write()?;
        {
            let mut table = tx.open_table(CONTACTS)?;
            let mut to_update = Vec::new();
            for entry in table.iter()? {
                let (_, v) = entry?;
                let mut contact = decode_contact(v.value())?;
                if contact.presence != PresenceStatus::Offline {
                    contact.presence = PresenceStatus::Offline;
                    to_update.push(contact);
                }
            }
            for contact in to_update {
                let bytes = encode_contact(&contact);
                table.insert(contact.endpoint_id.as_bytes().as_slice(), bytes.as_slice())?;
            }
        }
        tx.commit()?;
        self.notify(StoreEvent::ChatsChanged);
        Ok(())
    }

    pub fn get_contact(&self, id: EndpointId) -> Result<Option<ContactRecord>> {
        let tx = self.db.begin_read()?;
        let table = tx.open_table(CONTACTS)?;
        match table.get(id.as_bytes().as_slice())? {
            Some(v) => Ok(Some(decode_contact(v.value())?)),
            None => Ok(None),
        }
    }

    pub fn contacts(&self) -> Result<Vec<ContactRecord>> {
        let tx = self.db.begin_read()?;
        let table = tx.open_table(CONTACTS)?;
        let mut out = Vec::new();
        for entry in table.iter()? {
            let (_, v) = entry?;
            out.push(decode_contact(v.value())?);
        }
        out.sort_by(|a, b| a.display_name.cmp(&b.display_name));
        Ok(out)
    }

    pub fn is_deleted_chat(&self, id: ChatId) -> Result<bool> {
        let tx = self.db.begin_read()?;
        Ok(tx.open_table(DELETED_CHATS)?.get(id.as_bytes().as_slice())?.is_some())
    }

    pub fn upsert_chat(&self, chat: &ChatRecord) -> Result<()> {
        let tx = self.db.begin_write()?;
        {
            tx.open_table(DELETED_CHATS)?.remove(chat.id.as_bytes().as_slice())?;
            let mut table = tx.open_table(CHATS)?;
            let bytes = encode_chat(chat);
            table.insert(chat.id.as_bytes().as_slice(), bytes.as_slice())?;
        }
        tx.commit()?;
        self.notify(StoreEvent::ChatsChanged);
        Ok(())
    }

    pub fn get_chat(&self, id: ChatId) -> Result<Option<ChatRecord>> {
        let tx = self.db.begin_read()?;
        let table = tx.open_table(CHATS)?;
        match table.get(id.as_bytes().as_slice())? {
            Some(v) => Ok(Some(decode_chat(v.value())?)),
            None => Ok(None),
        }
    }

    pub fn chats(&self) -> Result<Vec<ChatRecord>> {
        let tx = self.db.begin_read()?;
        let table = tx.open_table(CHATS)?;
        let mut out = Vec::new();
        for entry in table.iter()? {
            let (_, v) = entry?;
            out.push(decode_chat(v.value())?);
        }
        out.sort_by(|a, b| {
            let a_time = a.last_message_ms.max(a.created_ms);
            let b_time = b.last_message_ms.max(b.created_ms);
            b_time.cmp(&a_time)
        });
        Ok(out)
    }

    pub fn all_messages(&self) -> Result<Vec<MessageRecord>> {
        let tx = self.db.begin_read()?;
        let table = tx.open_table(MESSAGES)?;
        let mut out = Vec::new();
        for entry in table.iter()? {
            let (_, v) = entry?;
            out.push(decode_message(v.value())?);
        }
        out.sort_by_key(|a| a.timestamp_ms);
        Ok(out)
    }

    pub fn insert_message(&self, msg: &MessageRecord) -> Result<()> {
        self.insert_message_inner(msg, None)?;
        Ok(())
    }

    /// Persist a cloud message and its applied cursor in one redb transaction.
    /// The sequence must be exactly the next unapplied value; this prevents a
    /// later envelope from hiding a gap in the server stream.
    pub fn insert_cloud_message(&self, msg: &MessageRecord, seq_id: u64) -> Result<bool> {
        self.insert_message_inner(msg, Some(seq_id))
    }

    fn insert_message_inner(&self, msg: &MessageRecord, sync_seq: Option<u64>) -> Result<bool> {
        let tx = self.db.begin_write()?;
        if let Some(seq) = sync_seq {
            let table = tx.open_table(SYNC_CURSORS)?;
            let current =
                table.get(msg.chat_id.as_bytes().as_slice())?.map(|v| v.value()).unwrap_or(0);
            if seq <= current {
                return Ok(false);
            }
            if seq != current.saturating_add(1) {
                return Err(StoreError::Corrupt("cloud sequence gap"));
            }
        }
        let existing = {
            let table = tx.open_table(MESSAGE_BY_ID)?;
            table.get(&msg.id.0)?.map(|v| v.value().to_vec())
        };
        if let Some(key) = &existing {
            let table = tx.open_table(MESSAGES)?;
            let value =
                table.get(key.as_slice())?.ok_or(StoreError::Corrupt("missing indexed message"))?;
            let saved = decode_message(value.value())?;
            if saved.chat_id != msg.chat_id
                || saved.sender != msg.sender
                || saved.outgoing != msg.outgoing
                || saved.body != msg.body
                || saved.attachments != msg.attachments
            {
                return Err(StoreError::Corrupt("conflicting message identity"));
            }
        }
        let key = message_key(msg.chat_id, msg.timestamp_ms, msg.id);
        if existing.is_none() {
            {
                let mut table = tx.open_table(MESSAGES)?;
                let bytes = encode_message(msg);
                table.insert(key.as_slice(), bytes.as_slice())?;
            }
            {
                let mut by_id = tx.open_table(MESSAGE_BY_ID)?;
                by_id.insert(&msg.id.0, key.as_slice())?;
            }
        }
        {
            let mut chats = tx.open_table(CHATS)?;
            let updated = {
                chats
                    .get(msg.chat_id.as_bytes().as_slice())?
                    .map(|record| {
                        let mut chat = decode_chat(record.value())?;
                        if existing.is_none() {
                            chat.last_message_ms = msg.timestamp_ms;
                            chat.last_preview = truncate(&msg.preview(), 80);
                        }
                        if !msg.outgoing && existing.is_none() {
                            chat.unread = chat.unread.saturating_add(1);
                        }
                        if let Some(seq_id) = sync_seq {
                            chat.last_seq_id = seq_id;
                        }
                        Ok::<_, StoreError>(encode_chat(&chat))
                    })
                    .transpose()?
            };
            if let Some(encoded) = updated {
                chats.insert(msg.chat_id.as_bytes().as_slice(), encoded.as_slice())?;
            }
        }
        if let Some(seq_id) = sync_seq {
            let mut cursors = tx.open_table(SYNC_CURSORS)?;
            cursors.insert(msg.chat_id.as_bytes().as_slice(), seq_id)?;
            let mut applied = tx.open_table(SYNC_APPLIED)?;
            let mut marker = Vec::with_capacity(56);
            marker.extend_from_slice(msg.chat_id.as_bytes());
            marker.extend_from_slice(&seq_id.to_be_bytes());
            applied.insert(marker.as_slice(), msg.id.0.as_slice())?;
        }
        self.check_write_failure()?;
        self.commit_write(tx)?;
        self.notify(StoreEvent::MessagesChanged { chat_id: msg.chat_id });
        self.notify(StoreEvent::ChatsChanged);
        Ok(existing.is_none())
    }

    pub fn cloud_message_for_sequence(
        &self,
        chat_id: ChatId,
        seq_id: u64,
    ) -> Result<Option<MessageId>> {
        let tx = self.db.begin_read()?;
        let table = tx.open_table(SYNC_APPLIED)?;
        let mut key = Vec::with_capacity(40);
        key.extend_from_slice(chat_id.as_bytes());
        key.extend_from_slice(&seq_id.to_be_bytes());
        match table.get(key.as_slice())? {
            Some(value) if value.value().len() == 16 => {
                let mut id = [0; 16];
                id.copy_from_slice(value.value());
                Ok(Some(MessageId(id)))
            }
            _ => Ok(None),
        }
    }

    /// Advance a cloud cursor only after an envelope with no message record
    /// (for example an MLS commit) has been successfully applied and persisted.
    pub fn advance_sync_cursor(&self, chat_id: ChatId, seq_id: u64) -> Result<bool> {
        self.advance_sync_cursor_with_message(chat_id, seq_id, None)
    }

    pub fn advance_sync_cursor_with_message(
        &self,
        chat_id: ChatId,
        seq_id: u64,
        message_id: Option<MessageId>,
    ) -> Result<bool> {
        let tx = self.db.begin_write()?;
        if let Some(id) = message_id {
            let table = tx.open_table(MESSAGE_BY_ID)?;
            let key = table
                .get(&id.0)?
                .ok_or(StoreError::Corrupt("cursor references missing message"))?;
            if !key.value().starts_with(chat_id.as_bytes()) {
                return Err(StoreError::Corrupt("cursor references another chat"));
            }
        }
        let current = {
            let table = tx.open_table(SYNC_CURSORS)?;
            table.get(chat_id.as_bytes().as_slice())?.map(|value| value.value()).unwrap_or(0)
        };
        if seq_id <= current {
            return Ok(false);
        }
        if seq_id != current.saturating_add(1) {
            return Err(StoreError::Corrupt("cloud sequence gap"));
        }
        {
            let mut table = tx.open_table(SYNC_CURSORS)?;
            table.insert(chat_id.as_bytes().as_slice(), seq_id)?;
        }
        {
            let mut table = tx.open_table(SYNC_APPLIED)?;
            let mut key = Vec::with_capacity(40);
            key.extend_from_slice(chat_id.as_bytes());
            key.extend_from_slice(&seq_id.to_be_bytes());
            table.insert(
                key.as_slice(),
                message_id.map(|id| id.0.to_vec()).unwrap_or_default().as_slice(),
            )?;
        }
        {
            let mut chats = tx.open_table(CHATS)?;
            let updated = chats
                .get(chat_id.as_bytes().as_slice())?
                .map(|existing| {
                    let mut chat = decode_chat(existing.value())?;
                    chat.last_seq_id = seq_id;
                    Ok::<_, StoreError>(encode_chat(&chat))
                })
                .transpose()?;
            if let Some(encoded) = updated {
                chats.insert(chat_id.as_bytes().as_slice(), encoded.as_slice())?;
            }
        }
        self.check_write_failure()?;
        self.commit_write(tx)?;
        Ok(true)
    }

    fn commit_write(&self, tx: redb::WriteTransaction) -> Result<()> {
        #[cfg(any(test, feature = "test-support"))]
        if self.fail_next_commit.swap(false, std::sync::atomic::Ordering::SeqCst) {
            return Err(StoreError::Corrupt("injected write commit failure"));
        }
        tx.commit()?;
        Ok(())
    }

    fn check_write_failure(&self) -> Result<()> {
        #[cfg(any(test, feature = "test-support"))]
        if self.fail_next_write.swap(false, std::sync::atomic::Ordering::SeqCst) {
            return Err(StoreError::Corrupt("injected table write failure"));
        }
        Ok(())
    }

    /// Deterministic fault injection on isolated test stores, never database corruption.
    #[cfg(any(test, feature = "test-support"))]
    pub fn inject_delivery_failure(&self, commit: bool) {
        if commit { &self.fail_next_commit } else { &self.fail_next_write }
            .store(true, std::sync::atomic::Ordering::SeqCst);
    }

    pub fn messages(&self, chat_id: ChatId, limit: usize) -> Result<Vec<MessageRecord>> {
        self.messages_paged(chat_id, limit, None)
    }

    pub fn messages_paged(
        &self,
        chat_id: ChatId,
        limit: usize,
        before: Option<(u64, MessageId)>,
    ) -> Result<Vec<MessageRecord>> {
        let tx = self.db.begin_read()?;
        let table = tx.open_table(MESSAGES)?;
        let mut start = Vec::with_capacity(32 + 8 + 16);
        start.extend_from_slice(&chat_id.0);
        start.extend_from_slice(&[0u8; 24]);

        let mut out = Vec::new();
        match before {
            Some((before_ts, before_id)) => {
                let before_key = message_key(chat_id, before_ts, before_id);
                for entry in table.range(start.as_slice()..before_key.as_slice())?.rev().take(limit)
                {
                    let (_, v) = entry?;
                    out.push(decode_message(v.value())?);
                }
            }
            None => {
                let mut end = Vec::with_capacity(32 + 8 + 16);
                end.extend_from_slice(&chat_id.0);
                end.extend_from_slice(&[0xff; 24]);
                for entry in table.range(start.as_slice()..=end.as_slice())?.rev().take(limit) {
                    let (_, v) = entry?;
                    out.push(decode_message(v.value())?);
                }
            }
        }
        out.reverse();
        Ok(out)
    }

    pub fn mark_chat_read(&self, chat_id: ChatId) -> Result<()> {
        let tx = self.db.begin_write()?;
        {
            let mut chats = tx.open_table(CHATS)?;
            let updated = {
                chats
                    .get(chat_id.as_bytes().as_slice())?
                    .map(|existing| {
                        let mut chat = decode_chat(existing.value())?;
                        chat.unread = 0;
                        Ok::<_, StoreError>(encode_chat(&chat))
                    })
                    .transpose()?
            };
            if let Some(encoded) = updated {
                chats.insert(chat_id.as_bytes().as_slice(), encoded.as_slice())?;
            }
        }
        tx.commit()?;
        self.notify(StoreEvent::ChatsChanged);
        Ok(())
    }

    pub fn get_sync_cursor(&self, chat_id: ChatId) -> Result<u64> {
        let tx = self.db.begin_read()?;
        let table = tx.open_table(SYNC_CURSORS)?;
        match table.get(chat_id.as_bytes().as_slice())? {
            Some(v) => Ok(v.value()),
            None => Ok(0),
        }
    }

    pub fn update_sync_cursor(&self, chat_id: ChatId, seq_id: u64) -> Result<()> {
        self.advance_sync_cursor(chat_id, seq_id)?;
        Ok(())
    }

    pub fn all_sync_cursors(&self) -> Result<Vec<glyph_protocol::ChatCursor>> {
        let tx = self.db.begin_read()?;
        let table = tx.open_table(SYNC_CURSORS)?;
        let mut cursors = Vec::new();
        for entry in table.iter()? {
            let (k, v) = entry?;
            if let Ok(chat_id) = ChatId::from_slice(k.value()) {
                cursors.push(glyph_protocol::ChatCursor { chat_id, last_seq_id: v.value() });
            }
        }
        Ok(cursors)
    }

    pub fn set_chat_seq_id(&self, chat_id: ChatId, seq_id: u64) -> Result<()> {
        let tx = self.db.begin_write()?;
        {
            let mut chats = tx.open_table(CHATS)?;
            let updated = {
                chats
                    .get(chat_id.as_bytes().as_slice())?
                    .map(|existing| {
                        let mut chat = decode_chat(existing.value())?;
                        chat.last_seq_id = seq_id;
                        Ok::<_, StoreError>(encode_chat(&chat))
                    })
                    .transpose()?
            };
            if let Some(encoded) = updated {
                chats.insert(chat_id.as_bytes().as_slice(), encoded.as_slice())?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    pub fn was_message_deleted_with_chat(&self, id: MessageId) -> Result<bool> {
        let tx = self.db.begin_read()?;
        Ok(tx.open_table(DELETED_MESSAGES)?.get(id.0.as_slice())?.is_some())
    }

    pub fn delete_chat(&self, chat_id: ChatId) -> Result<()> {
        let tx = self.db.begin_write()?;
        {
            tx.open_table(DELETED_CHATS)?.insert(chat_id.as_bytes().as_slice(), ())?;
            let mut chats = tx.open_table(CHATS)?;
            chats.remove(chat_id.as_bytes().as_slice())?;

            let mut messages = tx.open_table(MESSAGES)?;
            let mut by_id = tx.open_table(MESSAGE_BY_ID)?;

            let mut start = Vec::with_capacity(32 + 24);
            start.extend_from_slice(&chat_id.0);
            start.extend_from_slice(&[0u8; 24]);
            let mut end = Vec::with_capacity(32 + 24);
            end.extend_from_slice(&chat_id.0);
            end.extend_from_slice(&[0xff; 24]);

            let mut keys_to_remove = Vec::new();
            for entry in messages.range(start.as_slice()..=end.as_slice())? {
                let (k, _) = entry?;
                keys_to_remove.push(k.value().to_vec());
            }

            let mut deleted = tx.open_table(DELETED_MESSAGES)?;
            for key in keys_to_remove {
                if key.len() >= 56 {
                    let mut id = [0u8; 16];
                    id.copy_from_slice(&key[40..56]);
                    deleted.insert(id.as_slice(), ())?;
                    by_id.remove(&id)?;
                }
                messages.remove(key.as_slice())?;
            }
        }
        tx.commit()?;
        self.notify(StoreEvent::MessagesChanged { chat_id });
        self.notify(StoreEvent::ChatsChanged);
        Ok(())
    }

    pub fn delete_message(&self, chat_id: ChatId, id: MessageId) -> Result<()> {
        let tx = self.db.begin_write()?;
        {
            let mut target_key = None;
            {
                let by_id = tx.open_table(MESSAGE_BY_ID)?;
                if let Some(pk_ref) = by_id.get(&id.0)? {
                    let pk = pk_ref.value();
                    if pk.len() >= 32 && pk[..32] == chat_id.0 {
                        target_key = Some(pk.to_vec());
                    }
                }
            }

            let mut table = tx.open_table(MESSAGES)?;
            let mut by_id = tx.open_table(MESSAGE_BY_ID)?;
            if let Some(key) = target_key {
                table.remove(key.as_slice())?;
                by_id.remove(&id.0)?;
            } else {
                let mut start = Vec::with_capacity(32 + 24);
                start.extend_from_slice(&chat_id.0);
                start.extend_from_slice(&[0u8; 24]);
                let mut end = Vec::with_capacity(32 + 24);
                end.extend_from_slice(&chat_id.0);
                end.extend_from_slice(&[0xff; 24]);

                let mut found_key = None;
                for entry in table.range(start.as_slice()..=end.as_slice())? {
                    let (k, _) = entry?;
                    let key = k.value();
                    if key.len() >= 56 && key[40..56] == id.0 {
                        found_key = Some(key.to_vec());
                        break;
                    }
                }
                if let Some(key) = found_key {
                    table.remove(key.as_slice())?;
                    by_id.remove(&id.0)?;
                }
            }
        }
        tx.commit()?;
        self.notify(StoreEvent::MessagesChanged { chat_id });
        self.notify(StoreEvent::ChatsChanged);
        Ok(())
    }

    pub fn get_message(&self, chat_id: ChatId, id: MessageId) -> Result<Option<MessageRecord>> {
        let tx = self.db.begin_read()?;
        // Try fast O(1) lookup via secondary index
        let by_id = tx.open_table(MESSAGE_BY_ID)?;
        if let Some(pk_ref) = by_id.get(&id.0)? {
            let pk = pk_ref.value();
            if pk.len() >= 32 && pk[..32] == chat_id.0 {
                let table = tx.open_table(MESSAGES)?;
                if let Some(v) = table.get(pk)? {
                    return Ok(Some(decode_message(v.value())?));
                }
            }
        }

        // Fallback range scan if index misses
        let table = tx.open_table(MESSAGES)?;
        let mut start = Vec::with_capacity(32 + 24);
        start.extend_from_slice(&chat_id.0);
        start.extend_from_slice(&[0u8; 24]);
        let mut end = Vec::with_capacity(32 + 24);
        end.extend_from_slice(&chat_id.0);
        end.extend_from_slice(&[0xff; 24]);

        for entry in table.range(start.as_slice()..=end.as_slice())? {
            let (k, v) = entry?;
            let key = k.value();
            if key.len() >= 56 && key[40..56] == id.0 {
                return Ok(Some(decode_message(v.value())?));
            }
        }
        Ok(None)
    }

    pub fn find_message(&self, id: MessageId) -> Result<Option<MessageRecord>> {
        let tx = self.db.begin_read()?;
        // Fast O(1) lookup via secondary index
        let by_id = tx.open_table(MESSAGE_BY_ID)?;
        if let Some(pk_ref) = by_id.get(&id.0)? {
            let table = tx.open_table(MESSAGES)?;
            if let Some(v) = table.get(pk_ref.value())? {
                return Ok(Some(decode_message(v.value())?));
            }
        }

        // Fallback scan across all messages
        let table = tx.open_table(MESSAGES)?;
        for entry in table.iter()? {
            let (k, v) = entry?;
            let key = k.value();
            if key.len() >= 56 && key[40..56] == id.0 {
                return Ok(Some(decode_message(v.value())?));
            }
        }
        Ok(None)
    }

    pub fn set_message_status(
        &self,
        chat_id: ChatId,
        id: MessageId,
        status: MessageStatus,
    ) -> Result<()> {
        let tx = self.db.begin_write()?;
        {
            let mut target_key = None;
            {
                let by_id = tx.open_table(MESSAGE_BY_ID)?;
                if let Some(pk_ref) = by_id.get(&id.0)? {
                    let pk = pk_ref.value();
                    if pk.len() >= 32 && pk[..32] == chat_id.0 {
                        target_key = Some(pk.to_vec());
                    }
                }
            }

            let mut table = tx.open_table(MESSAGES)?;
            if let Some(key) = target_key {
                let updated = {
                    if let Some(v) = table.get(key.as_slice())? {
                        let mut msg = decode_message(v.value())?;
                        msg.status = status;
                        Some(encode_message(&msg))
                    } else {
                        None
                    }
                };
                if let Some(encoded) = updated {
                    table.insert(key.as_slice(), encoded.as_slice())?;
                }
            } else {
                // Fallback range scan
                let mut start = Vec::with_capacity(32 + 24);
                start.extend_from_slice(&chat_id.0);
                start.extend_from_slice(&[0u8; 24]);
                let mut end = Vec::with_capacity(32 + 24);
                end.extend_from_slice(&chat_id.0);
                end.extend_from_slice(&[0xff; 24]);

                let mut found = None;
                for entry in table.range(start.as_slice()..=end.as_slice())? {
                    let (k, v) = entry?;
                    let key = k.value();
                    if key.len() >= 56 && key[40..56] == id.0 {
                        let mut msg = decode_message(v.value())?;
                        msg.status = status;
                        found = Some((key.to_vec(), encode_message(&msg)));
                        break;
                    }
                }
                if let Some((key, encoded)) = found {
                    table.insert(key.as_slice(), encoded.as_slice())?;
                }
            }
        }
        tx.commit()?;
        self.notify(StoreEvent::MessagesChanged { chat_id });
        Ok(())
    }

    pub fn enqueue_outbox(&self, packed_envelope: &[u8], peer: EndpointId) -> Result<()> {
        self.enqueue_outbox_for_message(packed_envelope, peer, None)
    }

    pub fn enqueue_outbox_for_message(
        &self,
        packed_envelope: &[u8],
        peer: EndpointId,
        message_id: Option<MessageId>,
    ) -> Result<()> {
        let tx = self.db.begin_write()?;
        {
            let mut table = tx.open_table(OUTBOX)?;
            let mut message_table = tx.open_table(OUTBOX_MESSAGE)?;
            let mut key = Vec::with_capacity(32 + 8 + 8);
            key.extend_from_slice(&peer.0);
            key.extend_from_slice(&glyph_protocol::unix_now_ms().to_be_bytes());
            let unique_tick = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos() as u64;
            key.extend_from_slice(&unique_tick.to_be_bytes());
            table.insert(key.as_slice(), packed_envelope)?;
            if let Some(message_id) = message_id {
                message_table.insert(key.as_slice(), message_id.0.as_slice())?;
            }
        }
        self.check_write_failure()?;
        self.commit_write(tx)?;
        self.notify(StoreEvent::OutboxChanged);
        Ok(())
    }

    /// Remove outbox entries only after the peer's persisted-message receipt.
    pub fn ack_outbox_message(&self, message_id: MessageId) -> Result<()> {
        self.commit_receipt(message_id, glyph_protocol::ReceiptKind::Delivered)
    }

    /// Persist the recipient's receipt and remove its retry bytes atomically.
    pub fn commit_receipt(
        &self,
        message_id: MessageId,
        kind: glyph_protocol::ReceiptKind,
    ) -> Result<()> {
        self.commit_receipt_from(message_id, kind, None)
    }

    pub fn commit_receipt_from(
        &self,
        message_id: MessageId,
        kind: glyph_protocol::ReceiptKind,
        peer: Option<EndpointId>,
    ) -> Result<()> {
        let tx = self.db.begin_write()?;
        {
            let by_id = tx.open_table(MESSAGE_BY_ID)?;
            if let Some(key) = by_id.get(&message_id.0)? {
                let mut table = tx.open_table(MESSAGES)?;
                let updated = table
                    .get(key.value())?
                    .map(|v| {
                        let mut msg = decode_message(v.value())?;
                        if !msg.outgoing {
                            return Err(StoreError::Corrupt("receipt for incoming message"));
                        }
                        msg.status = msg.status.apply_receipt(kind);
                        Ok::<_, StoreError>(encode_message(&msg))
                    })
                    .transpose()?;
                if let Some(bytes) = updated {
                    table.insert(key.value(), bytes.as_slice())?;
                }
            }
        }
        let keys = {
            let table = tx.open_table(OUTBOX_MESSAGE)?;
            let mut keys = Vec::new();
            for entry in table.iter()? {
                let (key, value) = entry?;
                if value.value() == message_id.0
                    && peer.is_none_or(|peer| key.value().starts_with(&peer.0))
                {
                    keys.push(key.value().to_vec());
                }
            }
            keys
        };
        {
            let mut table = tx.open_table(OUTBOX)?;
            let mut message_table = tx.open_table(OUTBOX_MESSAGE)?;
            for key in &keys {
                table.remove(key.as_slice())?;
                message_table.remove(key.as_slice())?;
            }
        }
        self.check_write_failure()?;
        self.commit_write(tx)?;
        self.notify(StoreEvent::OutboxChanged);
        Ok(())
    }

    /// Read outbox messages without deleting them (Two-phase delivery Phase 1).
    pub fn peek_outbox(&self, peer: EndpointId) -> Result<Vec<(Vec<u8>, Vec<u8>)>> {
        let tx = self.db.begin_read()?;
        let table = tx.open_table(OUTBOX)?;
        let mut start = Vec::with_capacity(32 + 8);
        start.extend_from_slice(&peer.0);
        start.extend_from_slice(&[0u8; 8]);
        let mut end = Vec::with_capacity(32 + 32);
        end.extend_from_slice(&peer.0);
        end.extend_from_slice(&[0xff; 32]);

        let mut items = Vec::new();
        for entry in table.range(start.as_slice()..=end.as_slice())? {
            let (k, v) = entry?;
            items.push((k.value().to_vec(), v.value().to_vec()));
        }
        Ok(items)
    }

    pub fn take_outbox(&self, peer: EndpointId) -> Result<Vec<Vec<u8>>> {
        let entries = self.peek_outbox(peer)?;
        Ok(entries.into_iter().map(|(_, v)| v).collect())
    }

    /// Return all distinct peers that currently have pending messages in the outbox.
    pub fn outbox_peers(&self) -> Result<Vec<EndpointId>> {
        let tx = self.db.begin_read()?;
        let table = tx.open_table(OUTBOX)?;
        let mut peers = Vec::new();
        for entry in table.iter()? {
            let (k, _) = entry?;
            let key = k.value();
            if key.len() >= 32 {
                let mut peer_bytes = [0u8; 32];
                peer_bytes.copy_from_slice(&key[0..32]);
                let peer = EndpointId(peer_bytes);
                if !peers.contains(&peer) {
                    peers.push(peer);
                }
            }
        }
        Ok(peers)
    }
}

fn message_key(chat_id: ChatId, ts: u64, id: MessageId) -> Vec<u8> {
    let mut key = Vec::with_capacity(32 + 8 + 16);
    key.extend_from_slice(&chat_id.0);
    key.extend_from_slice(&ts.to_be_bytes());
    key.extend_from_slice(&id.0);
    key
}

fn truncate(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        s.to_string()
    } else {
        s.chars().take(n).collect::<String>() + "…"
    }
}

fn encode_contact(c: &ContactRecord) -> Vec<u8> {
    let mut buf = Vec::new();
    put_bytes(&mut buf, &c.endpoint_id.0);
    put_str(&mut buf, &c.display_name);
    put_str(&mut buf, c.relay_url.as_deref().unwrap_or(""));
    put_u32(&mut buf, c.addrs.len() as u32);
    for a in &c.addrs {
        put_str(&mut buf, a);
    }
    buf.push(match c.presence {
        PresenceStatus::Online => 0,
        PresenceStatus::Away => 1,
        PresenceStatus::Offline => 2,
        PresenceStatus::Busy => 3,
    });
    buf.extend_from_slice(&c.added_ms.to_le_bytes());
    buf.extend_from_slice(&c.last_seen_ms.to_le_bytes());
    put_str(&mut buf, &c.bio);
    put_str(&mut buf, &c.status);
    put_bytes(&mut buf, c.avatar_hash.as_ref().map(|h| h.0.as_slice()).unwrap_or(&[]));
    buf
}

fn decode_contact(bytes: &[u8]) -> Result<ContactRecord> {
    let mut r = Reader::new(bytes);
    let mut contact = ContactRecord {
        endpoint_id: EndpointId::from_slice(r.bytes()?)
            .map_err(|_| StoreError::Corrupt("contact id"))?,
        display_name: r.str()?.to_string(),
        bio: String::new(),
        status: String::new(),
        avatar_hash: None,
        relay_url: {
            let s = r.str()?;
            if s.is_empty() { None } else { Some(s.to_string()) }
        },
        addrs: {
            let n = r.u32()? as usize;
            let mut addrs = Vec::with_capacity(n);
            for _ in 0..n {
                addrs.push(r.str()?.to_string());
            }
            addrs
        },
        presence: match r.u8()? {
            0 => PresenceStatus::Online,
            1 => PresenceStatus::Away,
            3 => PresenceStatus::Busy,
            _ => PresenceStatus::Offline,
        },
        added_ms: r.u64()?,
        last_seen_ms: r.u64()?,
    };
    if r.has_remaining() {
        contact.bio = r.str()?.to_string();
        contact.status = r.str()?.to_string();
        let av = r.bytes()?;
        if !av.is_empty() {
            contact.avatar_hash = Some(
                glyph_protocol::BlobHash::from_slice(av)
                    .map_err(|_| StoreError::Corrupt("avatar"))?,
            );
        }
    }
    Ok(contact)
}

fn encode_chat(c: &ChatRecord) -> Vec<u8> {
    let mut buf = Vec::new();
    put_bytes(&mut buf, &c.id.0);
    buf.push(match c.kind {
        ChatKind::Direct => 0,
        ChatKind::Group => 1,
    });
    put_str(&mut buf, &c.title);
    match c.peer {
        Some(p) => {
            buf.push(1);
            put_bytes(&mut buf, &p.0);
        }
        None => buf.push(0),
    }
    put_u32(&mut buf, c.members.len() as u32);
    for m in &c.members {
        put_bytes(&mut buf, &m.0);
    }
    buf.extend_from_slice(&c.created_ms.to_le_bytes());
    buf.extend_from_slice(&c.last_message_ms.to_le_bytes());
    put_str(&mut buf, &c.last_preview);
    buf.extend_from_slice(&c.unread.to_le_bytes());
    buf.push(match c.chat_type {
        glyph_protocol::ChatType::CloudDirect => 0,
        glyph_protocol::ChatType::CloudGroup => 1,
        glyph_protocol::ChatType::P2PSecret => 2,
        glyph_protocol::ChatType::P2PGroup => 3,
    });
    buf.extend_from_slice(&c.last_seq_id.to_le_bytes());
    buf
}

fn decode_chat(bytes: &[u8]) -> Result<ChatRecord> {
    let mut r = Reader::new(bytes);
    let id = ChatId::from_slice(r.bytes()?).map_err(|_| StoreError::Corrupt("chat id"))?;
    let kind = match r.u8()? {
        0 => ChatKind::Direct,
        _ => ChatKind::Group,
    };
    let title = r.str()?.to_string();
    let peer = if r.u8()? == 1 {
        Some(EndpointId::from_slice(r.bytes()?).map_err(|_| StoreError::Corrupt("peer"))?)
    } else {
        None
    };
    let n = r.u32()? as usize;
    let mut members = Vec::with_capacity(n);
    for _ in 0..n {
        members
            .push(EndpointId::from_slice(r.bytes()?).map_err(|_| StoreError::Corrupt("member"))?);
    }
    let created_ms = r.u64()?;
    let last_message_ms = r.u64()?;
    let last_preview = r.str()?.to_string();
    let unread = r.u32()?;
    let chat_type = if r.has_remaining() {
        match r.u8()? {
            0 => glyph_protocol::ChatType::CloudDirect,
            1 => glyph_protocol::ChatType::CloudGroup,
            2 => glyph_protocol::ChatType::P2PSecret,
            3 => glyph_protocol::ChatType::P2PGroup,
            _ => glyph_protocol::ChatType::CloudDirect,
        }
    } else {
        match kind {
            ChatKind::Direct => glyph_protocol::ChatType::CloudDirect,
            ChatKind::Group => glyph_protocol::ChatType::CloudGroup,
        }
    };
    let last_seq_id = if r.has_remaining() { r.u64()? } else { 0 };
    Ok(ChatRecord {
        id,
        kind,
        chat_type,
        title,
        peer,
        members,
        created_ms,
        last_message_ms,
        last_preview,
        unread,
        last_seq_id,
    })
}

fn encode_message(m: &MessageRecord) -> Vec<u8> {
    let mut buf = Vec::new();
    put_bytes(&mut buf, &m.id.0);
    put_bytes(&mut buf, &m.chat_id.0);
    put_bytes(&mut buf, &m.sender.0);
    put_str(&mut buf, &m.body);
    buf.extend_from_slice(&m.timestamp_ms.to_le_bytes());
    buf.push(match m.status {
        MessageStatus::Pending => 0,
        MessageStatus::Sent => 1,
        MessageStatus::Delivered => 2,
        MessageStatus::Read => 3,
        MessageStatus::Failed => 4,
    });
    buf.push(u8::from(m.outgoing));
    put_u32(&mut buf, m.attachments.len() as u32);
    for att in &m.attachments {
        put_bytes(&mut buf, &att.blob_hash.0);
        put_str(&mut buf, &att.name);
        put_str(&mut buf, &att.mime);
        buf.extend_from_slice(&att.size.to_le_bytes());
    }
    buf
}

fn decode_message(bytes: &[u8]) -> Result<MessageRecord> {
    let mut r = Reader::new(bytes);
    let mut msg = MessageRecord {
        id: MessageId::from_slice(r.bytes()?).map_err(|_| StoreError::Corrupt("msg id"))?,
        chat_id: ChatId::from_slice(r.bytes()?).map_err(|_| StoreError::Corrupt("chat id"))?,
        sender: EndpointId::from_slice(r.bytes()?).map_err(|_| StoreError::Corrupt("sender"))?,
        body: r.str()?.to_string(),
        timestamp_ms: r.u64()?,
        status: match r.u8()? {
            0 => MessageStatus::Pending,
            1 => MessageStatus::Sent,
            2 => MessageStatus::Delivered,
            3 => MessageStatus::Read,
            _ => MessageStatus::Failed,
        },
        outgoing: r.u8()? != 0,
        attachments: Vec::new(),
    };
    if r.has_remaining() {
        let n = r.u32()? as usize;
        for _ in 0..n {
            let hash = glyph_protocol::BlobHash::from_slice(r.bytes()?)
                .map_err(|_| StoreError::Corrupt("att hash"))?;
            let name = r.str()?.to_string();
            let mime = r.str()?.to_string();
            let size = r.u64()?;
            msg.attachments.push(glyph_protocol::Attachment { blob_hash: hash, name, mime, size });
        }
    }
    Ok(msg)
}

fn encode_profile(p: &Profile) -> Vec<u8> {
    let mut buf = Vec::new();
    put_str(&mut buf, &p.display_name);
    put_str(&mut buf, &p.bio);
    put_str(&mut buf, &p.status);
    put_bytes(&mut buf, p.avatar_hash.as_ref().map(|h| h.0.as_slice()).unwrap_or(&[]));
    buf
}

fn decode_profile(bytes: &[u8]) -> Result<Profile> {
    let mut r = Reader::new(bytes);
    let display_name = r.str()?.to_string();
    let bio = r.str()?.to_string();
    let status = r.str()?.to_string();
    let av = r.bytes()?;
    Ok(Profile {
        display_name,
        bio,
        status,
        avatar_hash: if av.is_empty() {
            None
        } else {
            Some(
                glyph_protocol::BlobHash::from_slice(av)
                    .map_err(|_| StoreError::Corrupt("avatar"))?,
            )
        },
    })
}

fn put_bytes(buf: &mut Vec<u8>, bytes: &[u8]) {
    put_u32(buf, bytes.len() as u32);
    buf.extend_from_slice(bytes);
}

fn put_str(buf: &mut Vec<u8>, s: &str) {
    put_bytes(buf, s.as_bytes());
}

fn put_u32(buf: &mut Vec<u8>, n: u32) {
    buf.extend_from_slice(&n.to_le_bytes());
}

struct Reader<'a> {
    buf: &'a [u8],
}

impl<'a> Reader<'a> {
    fn new(buf: &'a [u8]) -> Self {
        Self { buf }
    }

    fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        if self.buf.len() < n {
            return Err(StoreError::Corrupt("eof"));
        }
        let (head, rest) = self.buf.split_at(n);
        self.buf = rest;
        Ok(head)
    }

    fn u8(&mut self) -> Result<u8> {
        Ok(self.take(1)?[0])
    }

    fn u32(&mut self) -> Result<u32> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }

    fn u64(&mut self) -> Result<u64> {
        Ok(u64::from_le_bytes(self.take(8)?.try_into().unwrap()))
    }

    fn bytes(&mut self) -> Result<&'a [u8]> {
        let n = self.u32()? as usize;
        self.take(n)
    }

    fn str(&mut self) -> Result<&'a str> {
        std::str::from_utf8(self.bytes()?).map_err(|_| StoreError::Corrupt("utf8"))
    }

    fn has_remaining(&self) -> bool {
        !self.buf.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glyph_protocol::{ChatId, EndpointId, MessageId};

    #[test]
    fn persist_contact_and_message() {
        let dir = std::env::temp_dir().join(format!(
            "glyph-store-{}",
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let store = Store::open(&dir.join("glyph.redb")).unwrap();
        let me = EndpointId([1u8; 32]);
        let peer = EndpointId([2u8; 32]);
        store.upsert_contact(&ContactRecord::new(peer, "bob".into())).unwrap();
        let chat = ChatRecord::direct(me, peer, "bob".into());
        store.upsert_chat(&chat).unwrap();
        let msg_id = MessageId::new();
        store
            .insert_message(&MessageRecord {
                id: msg_id,
                chat_id: chat.id,
                sender: me,
                body: "hi".into(),
                timestamp_ms: 1,
                status: MessageStatus::Sent,
                outgoing: true,
                attachments: vec![],
            })
            .unwrap();
        assert_eq!(store.contacts().unwrap()[0].display_name, "bob");
        assert_eq!(store.messages(chat.id, 10).unwrap()[0].body, "hi");

        // Test get_message and find_message
        let found = store.find_message(msg_id).unwrap().expect("message must exist");
        assert_eq!(found.id, msg_id);
        assert_eq!(found.status, MessageStatus::Sent);

        let got = store.get_message(chat.id, msg_id).unwrap().expect("message must exist");
        assert_eq!(got.id, msg_id);

        store.set_message_status(chat.id, msg_id, MessageStatus::Delivered).unwrap();
        let updated = store.find_message(msg_id).unwrap().expect("message must exist");
        assert_eq!(updated.status, MessageStatus::Delivered);

        store.set_message_status(chat.id, msg_id, MessageStatus::Read).unwrap();
        let updated_read = store.find_message(msg_id).unwrap().expect("message must exist");
        assert_eq!(updated_read.status, MessageStatus::Read);

        let _ = std::fs::remove_dir_all(&dir);
        let _ = ChatId::direct(me, peer);
    }

    #[test]
    fn chat_sorting_prefers_recent_created_or_message() {
        let dir = std::env::temp_dir()
            .join(format!("glyph-store-sort-{}", glyph_protocol::unix_now_ms()));
        let store = Store::open(&dir).unwrap();
        let me = EndpointId([1u8; 32]);
        let peer1 = EndpointId([2u8; 32]);
        let peer2 = EndpointId([3u8; 32]);

        // Chat 1 created at 100 with last_message_ms = 150
        let mut chat1 = ChatRecord::direct(me, peer1, "Alice".into());
        chat1.created_ms = 100;
        chat1.last_message_ms = 150;
        store.upsert_chat(&chat1).unwrap();

        // Chat 2 created at 200 with last_message_ms = 0 (newly created empty chat)
        let mut chat2 = ChatRecord::direct(me, peer2, "Bob".into());
        chat2.created_ms = 200;
        chat2.last_message_ms = 0;
        store.upsert_chat(&chat2).unwrap();

        let chats = store.chats().unwrap();
        assert_eq!(chats.len(), 2);
        // Bob was created at 200 > Alice's last message at 150, so Bob must be at the top!
        assert_eq!(chats[0].title, "Bob");
        assert_eq!(chats[1].title, "Alice");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn range_queries_messages_and_outbox() {
        let dir = std::env::temp_dir()
            .join(format!("glyph-store-range-{}", glyph_protocol::unix_now_ms()));
        let store = Store::open(&dir).unwrap();
        let me = EndpointId([1u8; 32]);
        let peer1 = EndpointId([2u8; 32]);
        let peer2 = EndpointId([3u8; 32]);
        let chat1 = ChatRecord::direct(me, peer1, "Chat 1".into());
        let chat2 = ChatRecord::direct(me, peer2, "Chat 2".into());
        store.upsert_chat(&chat1).unwrap();
        store.upsert_chat(&chat2).unwrap();

        // Insert messages in chat 1
        for i in 1..=5 {
            store
                .insert_message(&MessageRecord {
                    id: MessageId::new(),
                    chat_id: chat1.id,
                    sender: me,
                    body: format!("chat1 msg {i}"),
                    timestamp_ms: i * 10,
                    status: MessageStatus::Sent,
                    outgoing: true,
                    attachments: vec![],
                })
                .unwrap();
        }

        // Insert messages in chat 2
        for i in 1..=3 {
            store
                .insert_message(&MessageRecord {
                    id: MessageId::new(),
                    chat_id: chat2.id,
                    sender: peer2,
                    body: format!("chat2 msg {i}"),
                    timestamp_ms: i * 10,
                    status: MessageStatus::Delivered,
                    outgoing: false,
                    attachments: vec![],
                })
                .unwrap();
        }

        // Test messages() range query and limit on chat 1
        let msgs1 = store.messages(chat1.id, 3).unwrap();
        assert_eq!(msgs1.len(), 3);
        // Must return the 3 latest in chronological order: msg 3, msg 4, msg 5
        assert_eq!(msgs1[0].body, "chat1 msg 3");
        assert_eq!(msgs1[1].body, "chat1 msg 4");
        assert_eq!(msgs1[2].body, "chat1 msg 5");

        // Test messages() on chat 2 returns only chat 2
        let msgs2 = store.messages(chat2.id, 10).unwrap();
        assert_eq!(msgs2.len(), 3);
        assert_eq!(msgs2[0].body, "chat2 msg 1");
        assert_eq!(msgs2[2].body, "chat2 msg 3");

        // Test outbox range isolation
        store.enqueue_outbox(b"for-peer1-a", peer1).unwrap();
        store.enqueue_outbox(b"for-peer1-b", peer1).unwrap();
        store.enqueue_outbox(b"for-peer2-a", peer2).unwrap();

        let out_peer1 = store.take_outbox(peer1).unwrap();
        assert_eq!(out_peer1.len(), 2);

        // Reading/queuing entries is non-destructive; only an explicit
        // acknowledgement may remove a durable outbox entry.
        assert_eq!(store.take_outbox(peer1).unwrap().len(), 2);

        // Peer 2 outbox should still be untouched
        let out_peer2 = store.take_outbox(peer2).unwrap();
        assert_eq!(out_peer2.len(), 1);
        assert_eq!(out_peer2[0], b"for-peer2-a");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn message_secondary_index_and_status_update() {
        let dir = std::env::temp_dir()
            .join(format!("glyph-store-index-{}", glyph_protocol::unix_now_ms()));
        let store = Store::open(&dir).unwrap();
        let me = EndpointId([1u8; 32]);
        let peer = EndpointId([2u8; 32]);
        let chat = ChatRecord::direct(me, peer, "Alice".into());
        store.upsert_chat(&chat).unwrap();

        let msg_id = MessageId::new();
        let msg = MessageRecord {
            id: msg_id,
            chat_id: chat.id,
            sender: me,
            body: "indexed message".into(),
            timestamp_ms: 12345,
            status: MessageStatus::Pending,
            outgoing: true,
            attachments: vec![],
        };
        store.insert_message(&msg).unwrap();

        // 1. Fast find_message by id O(1)
        let found = store.find_message(msg_id).unwrap().expect("must find message");
        assert_eq!(found.body, "indexed message");
        assert_eq!(found.status, MessageStatus::Pending);

        // 2. Fast get_message by chat_id and msg_id
        let got = store.get_message(chat.id, msg_id).unwrap().expect("must get message");
        assert_eq!(got.body, "indexed message");

        // 3. Fast set_message_status
        store.set_message_status(chat.id, msg_id, MessageStatus::Delivered).unwrap();
        let updated = store.find_message(msg_id).unwrap().unwrap();
        assert_eq!(updated.status, MessageStatus::Delivered);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn cursor_pagination() {
        let dir = std::env::temp_dir()
            .join(format!("glyph-store-paged-{}", glyph_protocol::unix_now_ms()));
        let store = Store::open(&dir).unwrap();
        let me = EndpointId([1u8; 32]);
        let peer = EndpointId([2u8; 32]);
        let chat = ChatRecord::direct(me, peer, "Alice".into());
        store.upsert_chat(&chat).unwrap();

        let mut ids = Vec::new();
        for i in 1..=10 {
            let id = MessageId::new();
            ids.push(id);
            store
                .insert_message(&MessageRecord {
                    id,
                    chat_id: chat.id,
                    sender: me,
                    body: format!("msg {i}"),
                    timestamp_ms: i * 100,
                    status: MessageStatus::Sent,
                    outgoing: true,
                    attachments: vec![],
                })
                .unwrap();
        }

        // Fetch latest 4 messages (msg 7, 8, 9, 10)
        let page1 = store.messages_paged(chat.id, 4, None).unwrap();
        assert_eq!(page1.len(), 4);
        assert_eq!(page1[0].body, "msg 7");
        assert_eq!(page1[3].body, "msg 10");

        // Cursor pagination before msg 7
        let cursor = (page1[0].timestamp_ms, page1[0].id);
        let page2 = store.messages_paged(chat.id, 4, Some(cursor)).unwrap();
        assert_eq!(page2.len(), 4);
        assert_eq!(page2[0].body, "msg 3");
        assert_eq!(page2[3].body, "msg 6");

        // Cursor pagination before msg 3
        let cursor2 = (page2[0].timestamp_ms, page2[0].id);
        let page3 = store.messages_paged(chat.id, 4, Some(cursor2)).unwrap();
        assert_eq!(page3.len(), 2);
        assert_eq!(page3[0].body, "msg 1");
        assert_eq!(page3[1].body, "msg 2");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn two_phase_outbox() {
        let dir = std::env::temp_dir()
            .join(format!("glyph-store-twophase-{}", glyph_protocol::unix_now_ms()));
        let store = Store::open(&dir).unwrap();
        let peer = EndpointId([5u8; 32]);

        let first_message_id = MessageId::new();
        store.enqueue_outbox_for_message(b"envelope-1", peer, Some(first_message_id)).unwrap();
        let message_id = MessageId::new();
        store.enqueue_outbox_for_message(b"envelope-2", peer, Some(message_id)).unwrap();

        // Phase 1: Peek does NOT delete
        let peeked = store.peek_outbox(peer).unwrap();
        assert_eq!(peeked.len(), 2);
        assert_eq!(peeked[0].1, b"envelope-1");
        assert_eq!(peeked[1].1, b"envelope-2");

        // Peek again -> still there
        assert_eq!(store.peek_outbox(peer).unwrap().len(), 2);

        // Only the recipient's Delivered receipt acknowledges a correlated
        // message. Queue acceptance itself leaves the outbox intact.
        store.ack_outbox_message(message_id).unwrap();

        assert_eq!(store.outbox_peers().unwrap(), vec![peer]);

        // Remaining should be 1
        let remaining = store.peek_outbox(peer).unwrap();
        assert_eq!(remaining.len(), 1);
        assert_eq!(remaining[0].1, b"envelope-1");

        store.ack_outbox_message(first_message_id).unwrap();
        assert!(store.outbox_peers().unwrap().is_empty());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_delete_chat_and_messages() {
        let dir = std::env::temp_dir()
            .join(format!("glyph-store-delete-chat-{}", glyph_protocol::unix_now_ms()));
        let store = Store::open(&dir).unwrap();
        let me = EndpointId([1u8; 32]);
        let peer = EndpointId([2u8; 32]);

        let chat = ChatRecord::direct(me, peer, "Alice".into());
        store.upsert_chat(&chat).unwrap();

        let msg_id = MessageId::new();
        let msg = MessageRecord {
            id: msg_id,
            chat_id: chat.id,
            sender: me,
            body: "hello".into(),
            timestamp_ms: 100,
            status: MessageStatus::Sent,
            outgoing: true,
            attachments: Vec::new(),
        };
        store.insert_message(&msg).unwrap();

        assert_eq!(store.chats().unwrap().len(), 1);
        assert_eq!(store.messages(chat.id, 10).unwrap().len(), 1);
        assert!(store.get_message(chat.id, msg_id).unwrap().is_some());
        assert!(store.find_message(msg_id).unwrap().is_some());

        // Delete the chat
        store.delete_chat(chat.id).unwrap();

        assert_eq!(store.chats().unwrap().len(), 0);
        assert_eq!(store.messages(chat.id, 10).unwrap().len(), 0);
        assert!(store.get_message(chat.id, msg_id).unwrap().is_none());
        assert!(store.find_message(msg_id).unwrap().is_none());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_delete_contact() {
        let dir = std::env::temp_dir()
            .join(format!("glyph-store-delete-contact-{}", glyph_protocol::unix_now_ms()));
        let store = Store::open(&dir).unwrap();
        let peer = EndpointId([2u8; 32]);

        let contact = ContactRecord::new(peer, "Bob".into());
        store.upsert_contact(&contact).unwrap();
        assert_eq!(store.contacts().unwrap().len(), 1);
        assert!(store.get_contact(peer).unwrap().is_some());

        store.delete_contact(peer).unwrap();
        assert_eq!(store.contacts().unwrap().len(), 0);
        assert!(store.get_contact(peer).unwrap().is_none());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_chat_types_and_sync_cursors() {
        let dir = std::env::temp_dir()
            .join(format!("glyph-store-sync-cursors-{}", glyph_protocol::unix_now_ms()));
        let store = Store::open(&dir).unwrap();
        let me = EndpointId([1u8; 32]);
        let peer = EndpointId([2u8; 32]);

        let cloud_chat = ChatRecord::direct(me, peer, "Cloud Alice".into());
        assert_eq!(cloud_chat.chat_type, glyph_protocol::ChatType::CloudDirect);
        store.upsert_chat(&cloud_chat).unwrap();

        let secret_chat = ChatRecord::secret(me, peer, "Secret Alice".into());
        assert_eq!(secret_chat.chat_type, glyph_protocol::ChatType::P2PSecret);
        store.upsert_chat(&secret_chat).unwrap();

        // Check sync cursor
        assert_eq!(store.get_sync_cursor(cloud_chat.id).unwrap(), 0);
        store.update_sync_cursor(cloud_chat.id, 1).unwrap();
        assert_eq!(store.get_sync_cursor(cloud_chat.id).unwrap(), 1);

        // Check seq_id update
        store.set_chat_seq_id(cloud_chat.id, 42).unwrap();
        let retrieved = store.get_chat(cloud_chat.id).unwrap().unwrap();
        assert_eq!(retrieved.last_seq_id, 42);
        assert_eq!(retrieved.chat_type, glyph_protocol::ChatType::CloudDirect);

        let cursors = store.all_sync_cursors().unwrap();
        assert_eq!(cursors.len(), 1);
        assert_eq!(cursors[0].chat_id, cloud_chat.id);
        assert_eq!(cursors[0].last_seq_id, 1);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn cloud_message_commit_is_atomic_with_cursor_and_recovers_after_restart() {
        let dir = std::env::temp_dir().join(format!(
            "glyph-store-cloud-apply-{}",
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("glyph.redb");
        let me = EndpointId([41; 32]);
        let peer = EndpointId([42; 32]);
        let chat = ChatRecord::direct(me, peer, "peer".into());
        let message = MessageRecord {
            id: MessageId::new(),
            chat_id: chat.id,
            sender: peer,
            body: "durable".into(),
            timestamp_ms: 7,
            status: MessageStatus::Delivered,
            outgoing: false,
            attachments: vec![],
        };

        {
            let store = Store::open(&path).unwrap();
            store.upsert_chat(&chat).unwrap();
            store.fail_next_commit.store(true, std::sync::atomic::Ordering::SeqCst);
            assert!(store.insert_cloud_message(&message, 1).is_err());
            assert_eq!(store.get_sync_cursor(chat.id).unwrap(), 0);
            assert!(store.get_message(chat.id, message.id).unwrap().is_none());

            assert!(store.insert_cloud_message(&message, 1).unwrap());
            assert_eq!(store.get_sync_cursor(chat.id).unwrap(), 1);
            assert_eq!(store.cloud_message_for_sequence(chat.id, 1).unwrap(), Some(message.id));
            assert!(!store.insert_cloud_message(&message, 1).unwrap());
            assert!(
                store
                    .insert_cloud_message(
                        &MessageRecord { id: MessageId::new(), ..message.clone() },
                        3
                    )
                    .is_err()
            );
            assert_eq!(store.get_sync_cursor(chat.id).unwrap(), 1);

            store.fail_next_commit.store(true, std::sync::atomic::Ordering::SeqCst);
            assert!(store.advance_sync_cursor(chat.id, 2).is_err());
            assert_eq!(store.get_sync_cursor(chat.id).unwrap(), 1);
        }

        let reopened = Store::open(&path).unwrap();
        assert_eq!(reopened.get_sync_cursor(chat.id).unwrap(), 1);
        assert_eq!(reopened.messages(chat.id, 10).unwrap().len(), 1);
        assert_eq!(reopened.cloud_message_for_sequence(chat.id, 1).unwrap(), Some(message.id));
        drop(reopened);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn test_reset_all_contacts_presence() {
        let dir = std::env::temp_dir()
            .join(format!("glyph-store-reset-presence-{}", glyph_protocol::unix_now_ms()));
        let store = Store::open(&dir).unwrap();
        let peer1 = EndpointId([2u8; 32]);
        let peer2 = EndpointId([3u8; 32]);

        let mut c1 = ContactRecord::new(peer1, "Bob".into());
        c1.presence = PresenceStatus::Online;
        store.upsert_contact(&c1).unwrap();

        let mut c2 = ContactRecord::new(peer2, "Alice".into());
        c2.presence = PresenceStatus::Busy;
        store.upsert_contact(&c2).unwrap();

        assert_eq!(store.get_contact(peer1).unwrap().unwrap().presence, PresenceStatus::Online);
        assert_eq!(store.get_contact(peer2).unwrap().unwrap().presence, PresenceStatus::Busy);

        store.reset_all_contacts_presence().unwrap();

        assert_eq!(store.get_contact(peer1).unwrap().unwrap().presence, PresenceStatus::Offline);
        assert_eq!(store.get_contact(peer2).unwrap().unwrap().presence, PresenceStatus::Offline);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn test_reactive_store_events() {
        let dir = std::env::temp_dir()
            .join(format!("glyph-store-reactive-{}", glyph_protocol::unix_now_ms()));
        let store = Store::open(&dir).unwrap();
        let mut sub = store.subscribe();

        let me = EndpointId([10u8; 32]);
        let peer = EndpointId([20u8; 32]);
        let chat = ChatRecord::direct(me, peer, "Bob".into());
        store.upsert_chat(&chat).unwrap();

        assert_eq!(sub.recv().await.unwrap(), StoreEvent::ChatsChanged);

        let msg = MessageRecord {
            id: glyph_protocol::MessageId::new(),
            chat_id: chat.id,
            sender: me,
            body: "Reactive Hello".into(),
            timestamp_ms: glyph_protocol::unix_now_ms(),
            status: MessageStatus::Pending,
            outgoing: true,
            attachments: Vec::new(),
        };
        store.insert_message(&msg).unwrap();

        assert_eq!(sub.recv().await.unwrap(), StoreEvent::MessagesChanged { chat_id: chat.id });
        assert_eq!(sub.recv().await.unwrap(), StoreEvent::ChatsChanged);

        store.set_message_status(chat.id, msg.id, MessageStatus::Sent).unwrap();
        assert_eq!(sub.recv().await.unwrap(), StoreEvent::MessagesChanged { chat_id: chat.id });

        let _ = std::fs::remove_dir_all(&dir);
    }
}
