//! MLS (RFC 9420) via OpenMLS.
//!
//! Every Glyph chat — 1:1 and group — is an MLS group. Application payloads
//! are encrypted with the epoch secret; only current members can decrypt.
//! Gossip still sees ciphertext. Welcome/commit handshake bytes travel in
//! `Payload::Mls`.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::error::{CryptoError, Result};
use glyph_protocol::{ChatId, EndpointId};
use openmls::prelude::{tls_codec::*, *};
use openmls_basic_credential::SignatureKeyPair;
use openmls_rust_crypto::OpenMlsRustCrypto;
use redb::{ReadableTable, TableDefinition};

const CIPHERSUITE: Ciphersuite = Ciphersuite::MLS_128_DHKEMX25519_CHACHA20POLY1305_SHA256_Ed25519;
const STORAGE_TABLE: TableDefinition<&[u8], &[u8]> = TableDefinition::new("mls_kv");
const GROUPS_TABLE: TableDefinition<&[u8; 32], ()> = TableDefinition::new("mls_groups");
const MIGRATIONS_TABLE: TableDefinition<&str, bool> = TableDefinition::new("mls_migrations");
const APPLIED_TABLE: TableDefinition<&[u8], &[u8]> = TableDefinition::new("mls_applied_journal");
const DIRECT_DONE: TableDefinition<&[u8], ()> = TableDefinition::new("mls_direct_applied");
const OUTGOING_TABLE: TableDefinition<&[u8], &[u8]> = TableDefinition::new("mls_outgoing");
const WIRE_CACHE: TableDefinition<&[u8], &[u8]> = TableDefinition::new("mls_wire_cache");
const SENT_TABLE: TableDefinition<&[u8], &[u8]> = TableDefinition::new("mls_sent_plaintext");

pub struct PendingMlsSend {
    pub id: glyph_protocol::MessageId,
    pub message_id: Option<glyph_protocol::MessageId>,
    pub cloud: bool,
    pub envelope: crate::EncryptedApplicationEnvelope,
}

pub struct MlsEngine {
    provider: OpenMlsRustCrypto,
    signer: SignatureKeyPair,
    credential: CredentialWithKey,
    groups: HashMap<ChatId, MlsGroup>,
    _dir: PathBuf,
    known_groups: HashSet<ChatId>,
    db: Arc<redb::Database>,
    persisted_values: std::sync::Mutex<HashMap<Vec<u8>, Vec<u8>>>,
    persisted_groups: std::sync::Mutex<HashSet<ChatId>>,
    #[cfg(test)]
    fail_next_commit: std::sync::atomic::AtomicBool,
}

pub struct MlsAdd {
    pub commit: Vec<u8>,
    pub welcome: Vec<u8>,
    pub ratchet_tree: Vec<u8>,
}

#[derive(Debug, Clone)]
pub enum MlsPlaintext {
    Application { sender: EndpointId, bytes: Vec<u8> },
    Handshake,
    Welcome,
}

#[derive(Debug, Clone)]
pub struct AppliedMlsMessage {
    pub chat_id: ChatId,
    pub seq_id: u64,
    pub plaintext: MlsPlaintext,
    pub sender: EndpointId,
    pub direct_key: Option<Vec<u8>>,
}

impl MlsEngine {
    pub fn open(dir: &Path, identity: EndpointId) -> Result<Self> {
        std::fs::create_dir_all(dir)?;
        let provider = OpenMlsRustCrypto::default();

        let db = redb::Database::create(dir.join("mls.redb"))
            .map_err(|e| CryptoError::Mls(format!("open mls.redb: {e}")))?;
        let db = Arc::new(db);

        // Ensure tables exist
        {
            let tx = db.begin_write().map_err(|e| CryptoError::Mls(e.to_string()))?;
            let _ = tx.open_table(STORAGE_TABLE).map_err(|e| CryptoError::Mls(e.to_string()))?;
            let _ = tx.open_table(GROUPS_TABLE).map_err(|e| CryptoError::Mls(e.to_string()))?;
            let _ = tx.open_table(APPLIED_TABLE).map_err(|e| CryptoError::Mls(e.to_string()))?;
            let _ = tx.open_table(DIRECT_DONE).map_err(|e| CryptoError::Mls(e.to_string()))?;
            let _ = tx.open_table(OUTGOING_TABLE).map_err(|e| CryptoError::Mls(e.to_string()))?;
            let _ = tx.open_table(WIRE_CACHE).map_err(|e| CryptoError::Mls(e.to_string()))?;
            let _ = tx.open_table(SENT_TABLE).map_err(|e| CryptoError::Mls(e.to_string()))?;
            tx.commit().map_err(|e| CryptoError::Mls(e.to_string()))?;
        }

        // Import both files and the completion marker in one transaction. A leftover
        // source after a crash must never overwrite a newer ratchet state on restart.
        let storage_path = dir.join("storage.bin");
        let groups_path = dir.join("groups.bin");
        {
            let tx = db.begin_write().map_err(|e| CryptoError::Mls(e.to_string()))?;
            {
                let mut migrations =
                    tx.open_table(MIGRATIONS_TABLE).map_err(|e| CryptoError::Mls(e.to_string()))?;
                let completed = migrations
                    .get("legacy_v1")
                    .map_err(|e| CryptoError::Mls(e.to_string()))?
                    .is_some();
                if !completed {
                    if storage_path.exists() {
                        let values = deserialize_storage(&std::fs::read(&storage_path)?)?;
                        let mut table = tx
                            .open_table(STORAGE_TABLE)
                            .map_err(|e| CryptoError::Mls(e.to_string()))?;
                        for (k, v) in &values {
                            table
                                .insert(k.as_slice(), v.as_slice())
                                .map_err(|e| CryptoError::Mls(e.to_string()))?;
                        }
                    }
                    if groups_path.exists() {
                        let groups = deserialize_groups(&std::fs::read(&groups_path)?)?;
                        let mut table = tx
                            .open_table(GROUPS_TABLE)
                            .map_err(|e| CryptoError::Mls(e.to_string()))?;
                        for group in groups {
                            table
                                .insert(&group.0, ())
                                .map_err(|e| CryptoError::Mls(e.to_string()))?;
                        }
                    }
                    migrations
                        .insert("legacy_v1", true)
                        .map_err(|e| CryptoError::Mls(e.to_string()))?;
                }
            }
            tx.commit().map_err(|e| CryptoError::Mls(e.to_string()))?;
        }
        for path in [&storage_path, &groups_path] {
            match std::fs::remove_file(path) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => tracing::warn!(error = %e, "legacy MLS source cleanup failed"),
            }
        }

        // Load all values from redb into provider storage
        let mut loaded_values = HashMap::new();
        let mut known_groups = HashSet::new();
        {
            let tx = db.begin_read().map_err(|e| CryptoError::Mls(e.to_string()))?;
            let table =
                tx.open_table(STORAGE_TABLE).map_err(|e| CryptoError::Mls(e.to_string()))?;
            for entry in table.iter().map_err(|e| CryptoError::Mls(e.to_string()))? {
                let (k, v) = entry.map_err(|e| CryptoError::Mls(e.to_string()))?;
                loaded_values.insert(k.value().to_vec(), v.value().to_vec());
            }
            let grp_table =
                tx.open_table(GROUPS_TABLE).map_err(|e| CryptoError::Mls(e.to_string()))?;
            for entry in grp_table.iter().map_err(|e| CryptoError::Mls(e.to_string()))? {
                let (k, _) = entry.map_err(|e| CryptoError::Mls(e.to_string()))?;
                known_groups.insert(ChatId(*k.value()));
            }
        }
        *provider.storage().values.write().unwrap() = loaded_values.clone();

        let signer_path = dir.join("mls_signer.bin");
        let signer = load_or_create_signer(&signer_path, &provider)?;
        let credential = CredentialWithKey {
            credential: BasicCredential::new(identity.0.to_vec()).into(),
            signature_key: signer.public().into(),
        };

        let mut groups = HashMap::new();
        for chat_id in &known_groups {
            let id = GroupId::from_slice(&chat_id.0);
            if let Ok(Some(group)) = MlsGroup::load(provider.storage(), &id) {
                groups.insert(*chat_id, group);
            }
        }

        let engine = Self {
            provider,
            signer,
            credential,
            groups,
            _dir: dir.to_path_buf(),
            known_groups: known_groups.clone(),
            db,
            persisted_values: std::sync::Mutex::new(loaded_values),
            persisted_groups: std::sync::Mutex::new(known_groups),
            #[cfg(test)]
            fail_next_commit: std::sync::atomic::AtomicBool::new(false),
        };
        engine.flush_storage()?;
        Ok(engine)
    }

    pub fn key_package(&self) -> Result<Vec<u8>> {
        let bundle = KeyPackage::builder()
            .build(CIPHERSUITE, &self.provider, &self.signer, self.credential.clone())
            .map_err(|e| CryptoError::Mls(e.to_string()))?;
        self.flush_storage()?;
        bundle.key_package().tls_serialize_detached().map_err(|e| CryptoError::Mls(e.to_string()))
    }

    pub fn has_group(&self, chat_id: ChatId) -> bool {
        self.groups.contains_key(&chat_id)
            || self.known_groups.contains(&chat_id)
            || self.load_group(chat_id).is_some()
    }

    pub fn create_group(&mut self, chat_id: ChatId) -> Result<()> {
        if self.has_group(chat_id) {
            return Ok(());
        }
        let config = group_create_config();
        let group = MlsGroup::new_with_group_id(
            &self.provider,
            &self.signer,
            &config,
            GroupId::from_slice(&chat_id.0),
            self.credential.clone(),
        )
        .map_err(|e| CryptoError::Mls(e.to_string()))?;
        self.groups.insert(chat_id, group);
        self.known_groups.insert(chat_id);
        self.flush_storage()?;
        Ok(())
    }

    pub fn add_member(&mut self, chat_id: ChatId, key_package: &[u8]) -> Result<MlsAdd> {
        self.ensure_loaded(chat_id)?;
        let kp = KeyPackageIn::tls_deserialize_exact(key_package)
            .map_err(|e| CryptoError::Mls(e.to_string()))?
            .validate(self.provider.crypto(), ProtocolVersion::Mls10)
            .map_err(|e| CryptoError::Mls(format!("{e:?}")))?;
        let group =
            self.groups.get_mut(&chat_id).ok_or_else(|| CryptoError::Mls("no group".into()))?;
        let (commit, welcome, _info) = group
            .add_members(&self.provider, &self.signer, &[kp])
            .map_err(|e| CryptoError::Mls(e.to_string()))?;
        group.merge_pending_commit(&self.provider).map_err(|e| CryptoError::Mls(e.to_string()))?;
        let tree = group.export_ratchet_tree();
        self.known_groups.insert(chat_id);
        self.flush_storage()?;
        Ok(MlsAdd {
            commit: commit.tls_serialize_detached().map_err(|e| CryptoError::Mls(e.to_string()))?,
            welcome: welcome
                .tls_serialize_detached()
                .map_err(|e| CryptoError::Mls(e.to_string()))?,
            ratchet_tree: tree
                .tls_serialize_detached()
                .map_err(|e| CryptoError::Mls(e.to_string()))?,
        })
    }

    pub fn join_welcome(
        &mut self,
        chat_id: ChatId,
        welcome: &[u8],
        ratchet_tree: &[u8],
    ) -> Result<()> {
        self.join_welcome_inner(chat_id, welcome, ratchet_tree, None)
    }

    fn join_welcome_inner(
        &mut self,
        chat_id: ChatId,
        welcome: &[u8],
        ratchet_tree: &[u8],
        journal: Option<(Vec<u8>, EndpointId)>,
    ) -> Result<()> {
        let result = self.join_welcome_unchecked(chat_id, welcome, ratchet_tree, journal);
        if result.is_err() {
            self.rollback_group(chat_id);
        }
        result
    }

    fn join_welcome_unchecked(
        &mut self,
        chat_id: ChatId,
        welcome: &[u8],
        ratchet_tree: &[u8],
        journal: Option<(Vec<u8>, EndpointId)>,
    ) -> Result<()> {
        let wire_key = journal
            .as_ref()
            .map(|(_, sender)| Self::direct_delivery_key(chat_id, *sender, welcome));
        if self.has_group(chat_id) {
            return Ok(());
        }
        let mls_in = MlsMessageIn::tls_deserialize_exact(welcome)
            .map_err(|e| CryptoError::Mls(e.to_string()))?;
        let welcome = match mls_in.extract() {
            MlsMessageBodyIn::Welcome(w) => w,
            other => return Err(CryptoError::Mls(format!("expected welcome, got {other:?}"))),
        };
        let tree = if ratchet_tree.is_empty() {
            None
        } else {
            Some(
                RatchetTreeIn::tls_deserialize_exact(ratchet_tree)
                    .map_err(|e| CryptoError::Mls(e.to_string()))?,
            )
        };
        let staged = StagedWelcome::new_from_welcome(
            &self.provider,
            &MlsGroupJoinConfig::default(),
            welcome,
            tree,
        )
        .map_err(|e| CryptoError::Mls(e.to_string()))?;
        let group =
            staged.into_group(&self.provider).map_err(|e| CryptoError::Mls(e.to_string()))?;
        self.groups.insert(chat_id, group);
        self.known_groups.insert(chat_id);
        if let Err(err) = self.flush_storage_with_records(
            journal.as_ref().map(|(key, sender)| (key.as_slice(), *sender, &MlsPlaintext::Welcome)),
            None,
            wire_key.as_deref(),
        ) {
            self.rollback_group(chat_id);
            return Err(err);
        }
        Ok(())
    }

    pub fn encrypt(&mut self, chat_id: ChatId, plaintext: &[u8]) -> Result<Vec<u8>> {
        self.ensure_loaded(chat_id)?;
        let group =
            self.groups.get_mut(&chat_id).ok_or_else(|| CryptoError::Mls("no group".into()))?;
        let msg = group
            .create_message(&self.provider, &self.signer, plaintext)
            .map_err(|e| CryptoError::Mls(e.to_string()))?;
        let bytes = msg.tls_serialize_detached().map_err(|e| CryptoError::Mls(e.to_string()))?;
        self.flush_storage()?;
        Ok(bytes)
    }

    /// Persist retry ciphertext in the same transaction as the sending ratchet.
    pub fn prepare_send(
        &mut self,
        chat_id: ChatId,
        plaintext: &[u8],
        cloud: bool,
        message_id: Option<glyph_protocol::MessageId>,
    ) -> Result<PendingMlsSend> {
        let result = (|| {
            self.ensure_loaded(chat_id)?;
            let group =
                self.groups.get_mut(&chat_id).ok_or_else(|| CryptoError::Mls("no group".into()))?;
            let msg = group
                .create_message(&self.provider, &self.signer, plaintext)
                .map_err(|e| CryptoError::Mls(e.to_string()))?;
            let ciphertext =
                msg.tls_serialize_detached().map_err(|e| CryptoError::Mls(e.to_string()))?;
            let pending = PendingMlsSend {
                id: glyph_protocol::MessageId::new(),
                message_id,
                cloud,
                envelope: crate::EncryptedApplicationEnvelope { chat_id, ciphertext },
            };
            let mut bytes = vec![u8::from(cloud), u8::from(message_id.is_some())];
            bytes.extend_from_slice(&message_id.map(|id| id.0).unwrap_or([0; 16]));
            bytes.extend_from_slice(&chat_id.0);
            bytes.extend_from_slice(&pending.envelope.ciphertext);
            self.flush_storage_with_records(None, Some((&pending.id.0, &bytes, plaintext)), None)?;
            Ok(pending)
        })();
        if result.is_err() {
            self.rollback_group(chat_id);
        }
        result
    }

    pub fn pending_sends(&self) -> Result<Vec<PendingMlsSend>> {
        let tx = self.db.begin_read().map_err(|e| CryptoError::Mls(e.to_string()))?;
        let table = tx.open_table(OUTGOING_TABLE).map_err(|e| CryptoError::Mls(e.to_string()))?;
        let mut out = Vec::new();
        for entry in table.iter().map_err(|e| CryptoError::Mls(e.to_string()))? {
            let (key, value) = entry.map_err(|e| CryptoError::Mls(e.to_string()))?;
            let bytes = value.value();
            if key.value().len() != 16 || bytes.len() < 50 {
                return Err(CryptoError::Mls("invalid outgoing journal".into()));
            }
            out.push(PendingMlsSend {
                id: glyph_protocol::MessageId(key.value().try_into().unwrap()),
                cloud: bytes[0] != 0,
                message_id: (bytes[1] != 0)
                    .then(|| glyph_protocol::MessageId(bytes[2..18].try_into().unwrap())),
                envelope: crate::EncryptedApplicationEnvelope {
                    chat_id: ChatId(bytes[18..50].try_into().unwrap()),
                    ciphertext: bytes[50..].to_vec(),
                },
            });
        }
        Ok(out)
    }

    pub fn sent_plaintext(
        &self,
        chat_id: ChatId,
        sender: EndpointId,
        wire: &[u8],
    ) -> Result<Option<Vec<u8>>> {
        let tx = self.db.begin_read().map_err(|e| CryptoError::Mls(e.to_string()))?;
        let table = tx.open_table(SENT_TABLE).map_err(|e| CryptoError::Mls(e.to_string()))?;
        Ok(table
            .get(Self::direct_delivery_key(chat_id, sender, wire).as_slice())
            .map_err(|e| CryptoError::Mls(e.to_string()))?
            .map(|v| v.value().to_vec()))
    }

    pub fn clear_pending_send(&self, id: glyph_protocol::MessageId) -> Result<()> {
        let tx = self.db.begin_write().map_err(|e| CryptoError::Mls(e.to_string()))?;
        {
            tx.open_table(OUTGOING_TABLE)
                .map_err(|e| CryptoError::Mls(e.to_string()))?
                .remove(id.0.as_slice())
                .map_err(|e| CryptoError::Mls(e.to_string()))?;
        }
        self.commit_mls_write(tx)
    }

    pub fn decrypt(
        &mut self,
        chat_id: ChatId,
        expected_sender: EndpointId,
        wire: &[u8],
    ) -> Result<MlsPlaintext> {
        self.decrypt_inner(chat_id, wire, None, Some(expected_sender))
    }

    /// Decrypt and journal the resulting plaintext in the same redb transaction
    /// that commits the MLS ratchet. The journal bridges the independent MLS
    /// and message-store databases across process crashes.
    pub fn decrypt_sequenced(
        &mut self,
        chat_id: ChatId,
        seq_id: u64,
        expected_sender: EndpointId,
        wire: &[u8],
    ) -> Result<MlsPlaintext> {
        let key = sequence_key(chat_id, seq_id);
        if let Some(plaintext) = self.journal_plaintext(&key, expected_sender)? {
            return Ok(plaintext);
        }
        self.decrypt_inner(chat_id, wire, Some(key), Some(expected_sender))
    }

    /// Journal all inbound MLS transitions, including Welcome and direct delivery.
    /// The ratchet and recoverable application data commit in mls.redb together.
    pub fn receive_durable(
        &mut self,
        chat_id: ChatId,
        sender: EndpointId,
        wire: &[u8],
        tree: &[u8],
        sequence: Option<u64>,
    ) -> Result<MlsPlaintext> {
        let key = sequence
            .map(|seq| sequence_key(chat_id, seq))
            .unwrap_or_else(|| Self::direct_delivery_key(chat_id, sender, wire));
        if let Some(plaintext) = self.journal_plaintext(&key, sender)? {
            return Ok(plaintext);
        }
        // A lost server ACK can assign the same ciphertext a second sequence.
        // Reuse its durable result instead of consuming an MLS generation twice.
        let wire_key = Self::direct_delivery_key(chat_id, sender, wire);
        let cached = {
            let tx = self.db.begin_read().map_err(|e| CryptoError::Mls(e.to_string()))?;
            let table = tx.open_table(WIRE_CACHE).map_err(|e| CryptoError::Mls(e.to_string()))?;
            table
                .get(wire_key.as_slice())
                .map_err(|e| CryptoError::Mls(e.to_string()))?
                .map(|v| decode_applied(v.value()))
                .transpose()?
        };
        if let Some((_, plaintext)) = cached {
            self.flush_storage_with_journal(Some((&key, sender, &plaintext)))?;
            return Ok(plaintext);
        }
        if !self.has_group(chat_id) {
            self.join_welcome_inner(chat_id, wire, tree, Some((key, sender)))?;
            return Ok(MlsPlaintext::Welcome);
        }
        self.decrypt_inner(chat_id, wire, Some(key), Some(sender))
    }

    pub fn direct_delivery_key(chat_id: ChatId, sender: EndpointId, wire: &[u8]) -> Vec<u8> {
        let mut key = chat_id.0.to_vec();
        key.extend_from_slice(&sender.0);
        key.extend_from_slice(blake3::hash(wire).as_bytes());
        key
    }

    pub fn direct_is_applied(&self, key: &[u8]) -> Result<bool> {
        let tx = self.db.begin_read().map_err(|e| CryptoError::Mls(e.to_string()))?;
        let table = tx.open_table(DIRECT_DONE).map_err(|e| CryptoError::Mls(e.to_string()))?;
        Ok(table.get(key).map_err(|e| CryptoError::Mls(e.to_string()))?.is_some())
    }

    pub fn mark_direct_applied(&self, key: &[u8]) -> Result<()> {
        let tx = self.db.begin_write().map_err(|e| CryptoError::Mls(e.to_string()))?;
        {
            tx.open_table(DIRECT_DONE)
                .map_err(|e| CryptoError::Mls(e.to_string()))?
                .insert(key, ())
                .map_err(|e| CryptoError::Mls(e.to_string()))?;
        }
        self.commit_mls_write(tx)
    }

    fn journal_plaintext(&self, key: &[u8], sender: EndpointId) -> Result<Option<MlsPlaintext>> {
        let tx = self.db.begin_read().map_err(|e| CryptoError::Mls(e.to_string()))?;
        let table = tx.open_table(APPLIED_TABLE).map_err(|e| CryptoError::Mls(e.to_string()))?;
        table
            .get(key)
            .map_err(|e| CryptoError::Mls(e.to_string()))?
            .map(|value| {
                let (author, plaintext) = decode_applied(value.value())?;
                if author != sender {
                    return Err(CryptoError::Mls("journal sender mismatch".into()));
                }
                Ok(plaintext)
            })
            .transpose()
    }

    fn decrypt_inner(
        &mut self,
        chat_id: ChatId,
        wire: &[u8],
        journal_key: Option<Vec<u8>>,
        expected_sender: Option<EndpointId>,
    ) -> Result<MlsPlaintext> {
        let result = self.decrypt_inner_unchecked(chat_id, wire, journal_key, expected_sender);
        if result.is_err() {
            self.rollback_group(chat_id);
        }
        result
    }

    fn decrypt_inner_unchecked(
        &mut self,
        chat_id: ChatId,
        wire: &[u8],
        journal_key: Option<Vec<u8>>,
        expected_sender: Option<EndpointId>,
    ) -> Result<MlsPlaintext> {
        self.ensure_loaded(chat_id)?;
        let mls_in = MlsMessageIn::tls_deserialize_exact(wire)
            .map_err(|e| CryptoError::Mls(e.to_string()))?;
        let protocol = match ProtocolMessage::try_from(mls_in) {
            Ok(p) => p,
            Err(err) => return Err(CryptoError::Mls(format!("unexpected MLS message: {err:?}"))),
        };
        let group =
            self.groups.get_mut(&chat_id).ok_or_else(|| CryptoError::Mls("no group".into()))?;
        let processed = group
            .process_message(&self.provider, protocol)
            .map_err(|e| CryptoError::Mls(e.to_string()))?;
        let sender = EndpointId::from_slice(processed.credential().serialized_content())
            .map_err(|_| CryptoError::Mls("invalid MLS sender credential".into()))?;
        let res = match processed.into_content() {
            ProcessedMessageContent::ApplicationMessage(app) => {
                Ok(MlsPlaintext::Application { sender, bytes: app.into_bytes() })
            }
            ProcessedMessageContent::ProposalMessage(proposal) => {
                group
                    .store_pending_proposal(self.provider.storage(), *proposal)
                    .map_err(|e| CryptoError::Mls(e.to_string()))?;
                Ok(MlsPlaintext::Handshake)
            }
            ProcessedMessageContent::StagedCommitMessage(commit) => {
                group
                    .merge_staged_commit(&self.provider, *commit)
                    .map_err(|e| CryptoError::Mls(e.to_string()))?;
                Ok(MlsPlaintext::Handshake)
            }
            _ => Ok(MlsPlaintext::Handshake),
        };
        if expected_sender.is_some_and(|expected| sender != expected) {
            self.rollback_group(chat_id);
            return Err(CryptoError::Mls("MLS author does not match envelope sender".into()));
        }
        if res.is_err() {
            self.rollback_group(chat_id);
            return res;
        }
        if let Err(err) = self.flush_storage_with_records(
            journal_key
                .as_ref()
                .map(|key| (key.as_slice(), sender, res.as_ref().expect("checked MLS result"))),
            None,
            journal_key
                .as_ref()
                .map(|_| Self::direct_delivery_key(chat_id, sender, wire))
                .as_deref(),
        ) {
            // Do not leave the live provider ahead of its durable state. A
            // retry in this process must be able to apply the same sequence.
            self.rollback_group(chat_id);
            return Err(err);
        }
        res
    }

    fn rollback_group(&mut self, chat_id: ChatId) {
        *self.provider.storage().values.write().unwrap() =
            self.persisted_values.lock().unwrap().clone();
        self.groups.remove(&chat_id);
        if let Some(group) = self.load_group(chat_id) {
            self.groups.insert(chat_id, group);
        }
        self.known_groups = self.persisted_groups.lock().unwrap().clone();
    }

    pub fn pending_applied(&self) -> Result<Vec<AppliedMlsMessage>> {
        let tx = self.db.begin_read().map_err(|e| CryptoError::Mls(e.to_string()))?;
        let table = tx.open_table(APPLIED_TABLE).map_err(|e| CryptoError::Mls(e.to_string()))?;
        let mut entries = Vec::new();
        for entry in table.iter().map_err(|e| CryptoError::Mls(e.to_string()))? {
            let (key, value) = entry.map_err(|e| CryptoError::Mls(e.to_string()))?;
            let key = key.value();
            if key.len() != 40 && key.len() != 96 {
                return Err(CryptoError::Mls("invalid applied journal key".into()));
            }
            let mut chat = [0; 32];
            chat.copy_from_slice(&key[..32]);
            let direct_key = (key.len() == 96).then(|| key.to_vec());
            if direct_key.is_some() && self.direct_is_applied(key)? {
                continue;
            }
            let seq_id =
                if key.len() == 40 { u64::from_be_bytes(key[32..].try_into().unwrap()) } else { 0 };
            let bytes = value.value();
            let (sender, plaintext) = decode_applied(bytes)?;
            entries.push(AppliedMlsMessage {
                chat_id: ChatId(chat),
                seq_id,
                plaintext,
                sender,
                direct_key,
            });
        }
        entries.sort_by_key(|entry| (entry.chat_id, entry.seq_id));
        Ok(entries)
    }

    pub fn clear_applied(&self, chat_id: ChatId, seq_id: u64) -> Result<()> {
        let tx = self.db.begin_write().map_err(|e| CryptoError::Mls(e.to_string()))?;
        {
            let mut table =
                tx.open_table(APPLIED_TABLE).map_err(|e| CryptoError::Mls(e.to_string()))?;
            let mut key = Vec::with_capacity(40);
            key.extend_from_slice(&chat_id.0);
            key.extend_from_slice(&seq_id.to_be_bytes());
            table.remove(key.as_slice()).map_err(|e| CryptoError::Mls(e.to_string()))?;
        }
        self.commit_mls_write(tx)
    }

    pub fn export_tree(&mut self, chat_id: ChatId) -> Result<Vec<u8>> {
        self.ensure_loaded(chat_id)?;
        let group = self.groups.get(&chat_id).ok_or_else(|| CryptoError::Mls("no group".into()))?;
        group
            .export_ratchet_tree()
            .tls_serialize_detached()
            .map_err(|e| CryptoError::Mls(e.to_string()))
    }

    fn ensure_loaded(&mut self, chat_id: ChatId) -> Result<()> {
        if self.groups.contains_key(&chat_id) {
            return Ok(());
        }
        if let Some(group) = self.load_group(chat_id) {
            self.known_groups.insert(chat_id);
            self.groups.insert(chat_id, group);
            return Ok(());
        }
        Err(CryptoError::Mls("mls group not found".into()))
    }

    fn load_group(&self, chat_id: ChatId) -> Option<MlsGroup> {
        let id = GroupId::from_slice(&chat_id.0);
        MlsGroup::load(self.provider.storage(), &id).ok().flatten()
    }

    fn flush_storage(&self) -> Result<()> {
        self.flush_storage_with_journal(None)
    }

    fn flush_storage_with_journal(
        &self,
        journal: Option<(&[u8], EndpointId, &MlsPlaintext)>,
    ) -> Result<()> {
        self.flush_storage_with_records(journal, None, None)
    }

    fn flush_storage_with_records(
        &self,
        journal: Option<(&[u8], EndpointId, &MlsPlaintext)>,
        outgoing: Option<(&[u8], &[u8], &[u8])>,
        wire_key: Option<&[u8]>,
    ) -> Result<()> {
        let values = self.provider.storage().values.read().unwrap();
        let mut persisted = self.persisted_values.lock().unwrap();
        let mut persisted_grp = self.persisted_groups.lock().unwrap();

        let mut upserts = Vec::new();
        for (k, v) in values.iter() {
            if persisted.get(k) != Some(v) {
                upserts.push((k.clone(), v.clone()));
            }
        }
        let mut deletes = Vec::new();
        for k in persisted.keys() {
            if !values.contains_key(k) {
                deletes.push(k.clone());
            }
        }
        let new_groups: Vec<ChatId> =
            self.known_groups.iter().filter(|g| !persisted_grp.contains(g)).copied().collect();

        if upserts.is_empty()
            && deletes.is_empty()
            && new_groups.is_empty()
            && journal.is_none()
            && outgoing.is_none()
        {
            return Ok(());
        }

        let tx = self.db.begin_write().map_err(|e| CryptoError::Mls(e.to_string()))?;
        {
            if !upserts.is_empty() || !deletes.is_empty() {
                let mut table =
                    tx.open_table(STORAGE_TABLE).map_err(|e| CryptoError::Mls(e.to_string()))?;
                for (k, v) in &upserts {
                    table
                        .insert(k.as_slice(), v.as_slice())
                        .map_err(|e| CryptoError::Mls(e.to_string()))?;
                }
                for k in &deletes {
                    table.remove(k.as_slice()).map_err(|e| CryptoError::Mls(e.to_string()))?;
                }
            }
            if !new_groups.is_empty() {
                let mut table =
                    tx.open_table(GROUPS_TABLE).map_err(|e| CryptoError::Mls(e.to_string()))?;
                for g in &new_groups {
                    table.insert(&g.0, ()).map_err(|e| CryptoError::Mls(e.to_string()))?;
                }
            }
            if let Some((key, sender, plaintext)) = journal {
                let mut encoded = Vec::new();
                match plaintext {
                    MlsPlaintext::Welcome => {
                        encoded.push(2);
                        encoded.extend_from_slice(&sender.0);
                    }
                    MlsPlaintext::Handshake => {
                        encoded.push(0);
                        encoded.extend_from_slice(&sender.0);
                    }
                    MlsPlaintext::Application { sender, bytes } => {
                        encoded.push(1);
                        encoded.extend_from_slice(&sender.0);
                        encoded.extend_from_slice(bytes);
                    }
                }
                let mut table =
                    tx.open_table(APPLIED_TABLE).map_err(|e| CryptoError::Mls(e.to_string()))?;
                table
                    .insert(key, encoded.as_slice())
                    .map_err(|e| CryptoError::Mls(e.to_string()))?;
                if let Some(wire_key) = wire_key {
                    tx.open_table(WIRE_CACHE)
                        .map_err(|e| CryptoError::Mls(e.to_string()))?
                        .insert(wire_key, encoded.as_slice())
                        .map_err(|e| CryptoError::Mls(e.to_string()))?;
                }
            }
            if let Some((key, bytes, plaintext)) = outgoing {
                tx.open_table(OUTGOING_TABLE)
                    .map_err(|e| CryptoError::Mls(e.to_string()))?
                    .insert(key, bytes)
                    .map_err(|e| CryptoError::Mls(e.to_string()))?;
                let chat_id = ChatId(bytes[18..50].try_into().unwrap());
                let sender =
                    EndpointId::from_slice(self.credential.credential.serialized_content())
                        .map_err(|_| CryptoError::Mls("invalid own credential".into()))?;
                tx.open_table(SENT_TABLE)
                    .map_err(|e| CryptoError::Mls(e.to_string()))?
                    .insert(
                        Self::direct_delivery_key(chat_id, sender, &bytes[50..]).as_slice(),
                        plaintext,
                    )
                    .map_err(|e| CryptoError::Mls(e.to_string()))?;
            }
        }
        self.commit_mls_write(tx)?;

        *persisted = values.clone();
        *persisted_grp = self.known_groups.clone();
        Ok(())
    }

    fn commit_mls_write(&self, tx: redb::WriteTransaction) -> Result<()> {
        #[cfg(test)]
        if self.fail_next_commit.swap(false, std::sync::atomic::Ordering::SeqCst) {
            return Err(CryptoError::Mls("injected MLS write commit failure".into()));
        }
        tx.commit().map_err(|e| CryptoError::Mls(e.to_string()))?;
        Ok(())
    }
}

fn sequence_key(chat_id: ChatId, seq_id: u64) -> Vec<u8> {
    let mut key = chat_id.0.to_vec();
    key.extend_from_slice(&seq_id.to_be_bytes());
    key
}

fn decode_applied(bytes: &[u8]) -> Result<(EndpointId, MlsPlaintext)> {
    if bytes == [0] {
        return Ok((EndpointId([0; 32]), MlsPlaintext::Handshake));
    }
    if bytes.len() < 33 {
        return Err(CryptoError::Mls("invalid applied journal value".into()));
    }
    let sender = EndpointId(bytes[1..33].try_into().unwrap());
    match bytes[0] {
        0 => Ok((sender, MlsPlaintext::Handshake)),
        2 => Ok((sender, MlsPlaintext::Welcome)),
        1 => Ok((sender, MlsPlaintext::Application { sender, bytes: bytes[33..].to_vec() })),
        _ => Err(CryptoError::Mls("invalid applied journal tag".into())),
    }
}

fn group_create_config() -> MlsGroupCreateConfig {
    MlsGroupCreateConfig::builder()
        .ciphersuite(CIPHERSUITE)
        .use_ratchet_tree_extension(true)
        .build()
}

fn load_or_create_signer(path: &Path, provider: &OpenMlsRustCrypto) -> Result<SignatureKeyPair> {
    if path.exists() {
        let bytes = std::fs::read(path)?;
        let signer = SignatureKeyPair::tls_deserialize_exact(bytes)
            .map_err(|e| CryptoError::Mls(e.to_string()))?;
        signer.store(provider.storage()).map_err(|e| CryptoError::Mls(format!("{e:?}")))?;
        return Ok(signer);
    }
    let signer = SignatureKeyPair::new(CIPHERSUITE.signature_algorithm())
        .map_err(|e| CryptoError::Mls(e.to_string()))?;
    signer.store(provider.storage()).map_err(|e| CryptoError::Mls(format!("{e:?}")))?;
    let out = signer.tls_serialize_detached().map_err(|e| CryptoError::Mls(e.to_string()))?;
    atomic_write_secure(path, &out)?;
    Ok(signer)
}

fn atomic_write_secure(path: &Path, data: &[u8]) -> Result<()> {
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, data)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600));
    }
    std::fs::rename(&tmp, path)?;
    Ok(())
}

fn deserialize_storage(bytes: &[u8]) -> Result<HashMap<Vec<u8>, Vec<u8>>> {
    let mut cursor = 0;
    if bytes.len() < 8 {
        return Err(CryptoError::Mls("truncated mls storage header".into()));
    }
    let count = u64::from_be_bytes(bytes[cursor..cursor + 8].try_into().unwrap()) as usize;
    cursor += 8;
    if count > (bytes.len() - 8) / 16 {
        return Err(CryptoError::Mls("invalid mls storage count".into()));
    }
    let mut map = HashMap::new();
    for _ in 0..count {
        if cursor + 16 > bytes.len() {
            return Err(CryptoError::Mls("truncated mls storage".into()));
        }
        let k_len = u64::from_be_bytes(bytes[cursor..cursor + 8].try_into().unwrap()) as usize;
        cursor += 8;
        let v_len = u64::from_be_bytes(bytes[cursor..cursor + 8].try_into().unwrap()) as usize;
        cursor += 8;
        if k_len > bytes.len() - cursor || v_len > bytes.len() - cursor - k_len {
            return Err(CryptoError::Mls("truncated mls storage record".into()));
        }
        let k = bytes[cursor..cursor + k_len].to_vec();
        cursor += k_len;
        let v = bytes[cursor..cursor + v_len].to_vec();
        cursor += v_len;
        map.insert(k, v);
    }
    if cursor != bytes.len() {
        return Err(CryptoError::Mls("trailing mls storage bytes".into()));
    }
    Ok(map)
}

fn deserialize_groups(bytes: &[u8]) -> Result<HashSet<ChatId>> {
    let mut set = HashSet::new();
    if bytes.len() < 8 {
        return Err(CryptoError::Mls("truncated mls groups header".into()));
    }
    let count = u64::from_be_bytes(bytes[..8].try_into().unwrap()) as usize;
    if count != (bytes.len() - 8) / 32 || (bytes.len() - 8) % 32 != 0 {
        return Err(CryptoError::Mls("invalid mls groups length".into()));
    }
    let mut cursor = 8;
    for _ in 0..count {
        if cursor + 32 > bytes.len() {
            break;
        }
        let mut id = [0u8; 32];
        id.copy_from_slice(&bytes[cursor..cursor + 32]);
        cursor += 32;
        set.insert(ChatId(id));
    }
    Ok(set)
}

#[cfg(test)]
mod tests {
    use super::*;
    use glyph_protocol::EndpointId;

    #[test]
    fn two_party_encrypt_decrypt() {
        let dir_a = test_dir("glyph-mls-a");
        let dir_b = test_dir("glyph-mls-b");
        let mut alice = MlsEngine::open(&dir_a, EndpointId([1u8; 32])).unwrap();
        let mut bob = MlsEngine::open(&dir_b, EndpointId([2u8; 32])).unwrap();
        let chat = ChatId::direct(EndpointId([1u8; 32]), EndpointId([2u8; 32]));
        alice.create_group(chat).unwrap();
        let kp = bob.key_package().unwrap();
        let added = alice.add_member(chat, &kp).unwrap();
        bob.join_welcome(chat, &added.welcome, &added.ratchet_tree).unwrap();
        let ct = alice.encrypt(chat, b"secret glyph").unwrap();
        match bob.decrypt(chat, EndpointId([1u8; 32]), &ct).unwrap() {
            MlsPlaintext::Application { bytes, .. } => assert_eq!(bytes, b"secret glyph"),
            MlsPlaintext::Handshake | MlsPlaintext::Welcome => {
                panic!("expected application plaintext")
            }
        }
        let _ = std::fs::remove_dir_all(dir_a);
        let _ = std::fs::remove_dir_all(dir_b);
    }

    #[test]
    fn persistence_across_restarts() {
        let dir_a = test_dir("glyph-mls-persist-a");
        let dir_b = test_dir("glyph-mls-persist-b");
        let id_a = EndpointId([10u8; 32]);
        let id_b = EndpointId([20u8; 32]);
        let chat = ChatId::direct(id_a, id_b);

        // 1. Initial setup and first message
        {
            let mut alice = MlsEngine::open(&dir_a, id_a).unwrap();
            let mut bob = MlsEngine::open(&dir_b, id_b).unwrap();
            alice.create_group(chat).unwrap();
            let kp = bob.key_package().unwrap();
            let added = alice.add_member(chat, &kp).unwrap();
            bob.join_welcome(chat, &added.welcome, &added.ratchet_tree).unwrap();

            let ct1 = alice.encrypt(chat, b"message 1 from alice").unwrap();
            match bob.decrypt(chat, id_a, &ct1).unwrap() {
                MlsPlaintext::Application { bytes, .. } => {
                    assert_eq!(bytes, b"message 1 from alice")
                }
                _ => panic!("expected application plaintext"),
            }
        } // Both Alice and Bob are dropped here (simulating application exit)

        // 2. Reopen both from disk and verify they can still encrypt & decrypt
        {
            let mut alice_reopened = MlsEngine::open(&dir_a, id_a).unwrap();
            let mut bob_reopened = MlsEngine::open(&dir_b, id_b).unwrap();

            assert!(alice_reopened.has_group(chat));
            assert!(bob_reopened.has_group(chat));

            // Bob sends message to Alice
            let ct2 = bob_reopened.encrypt(chat, b"message 2 from bob").unwrap();
            match alice_reopened.decrypt(chat, id_b, &ct2).unwrap() {
                MlsPlaintext::Application { bytes, .. } => assert_eq!(bytes, b"message 2 from bob"),
                _ => panic!("expected application plaintext"),
            }

            // Alice replies back to Bob
            let ct3 = alice_reopened.encrypt(chat, b"message 3 from alice").unwrap();
            match bob_reopened.decrypt(chat, id_a, &ct3).unwrap() {
                MlsPlaintext::Application { bytes, .. } => {
                    assert_eq!(bytes, b"message 3 from alice")
                }
                _ => panic!("expected application plaintext"),
            }
        }

        let _ = std::fs::remove_dir_all(dir_a);
        let _ = std::fs::remove_dir_all(dir_b);
    }

    #[test]
    fn sequenced_decrypt_journal_survives_restart_and_commit_failure_is_retryable() {
        let dir_a = test_dir("glyph-mls-journal-a");
        let dir_b = test_dir("glyph-mls-journal-b");
        let id_a = EndpointId([31; 32]);
        let id_b = EndpointId([32; 32]);
        let chat = ChatId::direct(id_a, id_b);
        let ciphertext = {
            let mut alice = MlsEngine::open(&dir_a, id_a).unwrap();
            let mut bob = MlsEngine::open(&dir_b, id_b).unwrap();
            alice.create_group(chat).unwrap();
            let added = alice.add_member(chat, &bob.key_package().unwrap()).unwrap();
            bob.join_welcome(chat, &added.welcome, &added.ratchet_tree).unwrap();
            alice.encrypt(chat, b"journaled plaintext").unwrap()
        };

        {
            let mut bob = MlsEngine::open(&dir_b, id_b).unwrap();
            bob.fail_next_commit.store(true, std::sync::atomic::Ordering::SeqCst);
            assert!(bob.decrypt_sequenced(chat, 1, id_a, &ciphertext).is_err());
            match bob.decrypt_sequenced(chat, 1, id_a, &ciphertext).unwrap() {
                MlsPlaintext::Application { sender, bytes } => {
                    assert_eq!(sender, id_a);
                    assert_eq!(bytes, b"journaled plaintext");
                }
                MlsPlaintext::Handshake | MlsPlaintext::Welcome => {
                    panic!("expected application plaintext")
                }
            }
        }

        let recovered = MlsEngine::open(&dir_b, id_b).unwrap();
        let pending = recovered.pending_applied().unwrap();
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0].chat_id, chat);
        assert_eq!(pending[0].seq_id, 1);
        match &pending[0].plaintext {
            MlsPlaintext::Application { sender, bytes } => {
                assert_eq!(*sender, id_a);
                assert_eq!(bytes, b"journaled plaintext");
            }
            MlsPlaintext::Handshake | MlsPlaintext::Welcome => {
                panic!("expected application journal entry")
            }
        }
        recovered.clear_applied(chat, 1).unwrap();
        assert!(recovered.pending_applied().unwrap().is_empty());
        let _ = std::fs::remove_dir_all(dir_a);
        let _ = std::fs::remove_dir_all(dir_b);
    }

    #[test]
    fn welcome_and_outbound_commit_failures_are_retryable_after_restart() {
        let dir_a = test_dir("glyph-delivery-commit-a");
        let dir_b = test_dir("glyph-delivery-commit-b");
        let id_a = EndpointId([61; 32]);
        let id_b = EndpointId([62; 32]);
        let chat = ChatId::direct(id_a, id_b);
        let mut alice = MlsEngine::open(&dir_a, id_a).unwrap();
        let mut bob = MlsEngine::open(&dir_b, id_b).unwrap();
        alice.create_group(chat).unwrap();
        let added = alice.add_member(chat, &bob.key_package().unwrap()).unwrap();
        bob.fail_next_commit.store(true, std::sync::atomic::Ordering::SeqCst);
        assert!(
            bob.receive_durable(chat, id_a, &added.welcome, &added.ratchet_tree, Some(1)).is_err()
        );
        assert!(!bob.has_group(chat));
        drop(bob);
        let mut bob = MlsEngine::open(&dir_b, id_b).unwrap();
        assert!(!bob.has_group(chat));
        bob.receive_durable(chat, id_a, &added.welcome, &added.ratchet_tree, Some(1)).unwrap();
        assert_eq!(bob.pending_applied().unwrap().len(), 1);
        bob.clear_applied(chat, 1).unwrap();

        alice.fail_next_commit.store(true, std::sync::atomic::Ordering::SeqCst);
        assert!(alice.prepare_send(chat, b"outgoing", true, None).is_err());
        assert!(alice.pending_sends().unwrap().is_empty());
        drop(alice);
        let mut alice = MlsEngine::open(&dir_a, id_a).unwrap();
        assert!(alice.pending_sends().unwrap().is_empty());
        alice.prepare_send(chat, b"outgoing", true, None).unwrap();
        drop(alice);
        let alice = MlsEngine::open(&dir_a, id_a).unwrap();
        let pending = alice.pending_sends().unwrap().pop().unwrap();
        let envelope = pending.envelope.into_server_envelope(id_a, 0);
        assert_eq!(
            alice.sent_plaintext(chat, id_a, &envelope.ciphertext).unwrap().unwrap(),
            b"outgoing"
        );
        bob.receive_durable(chat, id_a, &envelope.ciphertext, &[], Some(2)).unwrap();
        alice.fail_next_commit.store(true, std::sync::atomic::Ordering::SeqCst);
        assert!(alice.clear_pending_send(pending.id).is_err());
        assert_eq!(alice.pending_sends().unwrap().len(), 1);
        drop(bob);
        let mut bob = MlsEngine::open(&dir_b, id_b).unwrap();
        // Identical cipher under another server sequence must reuse its result.
        assert!(
            matches!(bob.receive_durable(chat, id_a, &envelope.ciphertext, &[], Some(3)).unwrap(), MlsPlaintext::Application { bytes, .. } if bytes == b"outgoing")
        );
        alice.clear_pending_send(pending.id).unwrap();
        assert!(alice.pending_sends().unwrap().is_empty());
    }

    fn unique() -> u128 {
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
    }

    fn test_dir(prefix: &str) -> std::path::PathBuf {
        let dir = std::env::current_dir()
            .unwrap()
            .join("target")
            .join("glyph-crypto-test-data")
            .join(format!("{prefix}-{}", unique()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }
}
