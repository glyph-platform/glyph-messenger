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
}

pub struct MlsAdd {
    pub commit: Vec<u8>,
    pub welcome: Vec<u8>,
    pub ratchet_tree: Vec<u8>,
}

pub enum MlsPlaintext {
    Application { sender: EndpointId, bytes: Vec<u8> },
    Handshake,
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
            tx.commit().map_err(|e| CryptoError::Mls(e.to_string()))?;
        }

        // Import both files and the completion marker in one transaction. A leftover
        // source after a crash must never overwrite a newer ratchet state on restart.
        let storage_path = dir.join("storage.bin");
        let groups_path = dir.join("groups.bin");
        {
            let tx = db.begin_write().map_err(|e| CryptoError::Mls(e.to_string()))?;
            {
                let mut migrations = tx.open_table(MIGRATIONS_TABLE)
                    .map_err(|e| CryptoError::Mls(e.to_string()))?;
                let completed = migrations.get("legacy_v1")
                    .map_err(|e| CryptoError::Mls(e.to_string()))?.is_some();
                if !completed {
                    if storage_path.exists() {
                        let values = deserialize_storage(&std::fs::read(&storage_path)?)?;
                        let mut table = tx.open_table(STORAGE_TABLE)
                            .map_err(|e| CryptoError::Mls(e.to_string()))?;
                        for (k, v) in &values {
                            table.insert(k.as_slice(), v.as_slice())
                                .map_err(|e| CryptoError::Mls(e.to_string()))?;
                        }
                    }
                    if groups_path.exists() {
                        let groups = deserialize_groups(&std::fs::read(&groups_path)?)?;
                        let mut table = tx.open_table(GROUPS_TABLE)
                            .map_err(|e| CryptoError::Mls(e.to_string()))?;
                        for group in groups {
                            table.insert(&group.0, ())
                                .map_err(|e| CryptoError::Mls(e.to_string()))?;
                        }
                    }
                    migrations.insert("legacy_v1", true)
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
        self.flush_storage()?;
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

    pub fn decrypt(&mut self, chat_id: ChatId, wire: &[u8]) -> Result<MlsPlaintext> {
        self.ensure_loaded(chat_id)?;
        let mls_in = MlsMessageIn::tls_deserialize_exact(wire)
            .map_err(|e| CryptoError::Mls(e.to_string()))?;
        let protocol = match ProtocolMessage::try_from(mls_in) {
            Ok(p) => p,
            Err(_) => return Ok(MlsPlaintext::Handshake),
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
        self.flush_storage()?;
        res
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

        if upserts.is_empty() && deletes.is_empty() && new_groups.is_empty() {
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
        }
        tx.commit().map_err(|e| CryptoError::Mls(e.to_string()))?;

        *persisted = values.clone();
        *persisted_grp = self.known_groups.clone();
        Ok(())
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
        let dir_a = std::env::temp_dir().join(format!("glyph-mls-a-{}", unique()));
        let dir_b = std::env::temp_dir().join(format!("glyph-mls-b-{}", unique()));
        let mut alice = MlsEngine::open(&dir_a, EndpointId([1u8; 32])).unwrap();
        let mut bob = MlsEngine::open(&dir_b, EndpointId([2u8; 32])).unwrap();
        let chat = ChatId::direct(EndpointId([1u8; 32]), EndpointId([2u8; 32]));
        alice.create_group(chat).unwrap();
        let kp = bob.key_package().unwrap();
        let added = alice.add_member(chat, &kp).unwrap();
        bob.join_welcome(chat, &added.welcome, &added.ratchet_tree).unwrap();
        let ct = alice.encrypt(chat, b"secret glyph").unwrap();
        match bob.decrypt(chat, &ct).unwrap() {
            MlsPlaintext::Application { bytes, .. } => assert_eq!(bytes, b"secret glyph"),
            MlsPlaintext::Handshake => panic!("expected application plaintext"),
        }
        let _ = std::fs::remove_dir_all(dir_a);
        let _ = std::fs::remove_dir_all(dir_b);
    }

    #[test]
    fn persistence_across_restarts() {
        let dir_a = std::env::temp_dir().join(format!("glyph-mls-persist-a-{}", unique()));
        let dir_b = std::env::temp_dir().join(format!("glyph-mls-persist-b-{}", unique()));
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
            match bob.decrypt(chat, &ct1).unwrap() {
                MlsPlaintext::Application { bytes, .. } => assert_eq!(bytes, b"message 1 from alice"),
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
            match alice_reopened.decrypt(chat, &ct2).unwrap() {
                MlsPlaintext::Application { bytes, .. } => assert_eq!(bytes, b"message 2 from bob"),
                _ => panic!("expected application plaintext"),
            }

            // Alice replies back to Bob
            let ct3 = alice_reopened.encrypt(chat, b"message 3 from alice").unwrap();
            match bob_reopened.decrypt(chat, &ct3).unwrap() {
                MlsPlaintext::Application { bytes, .. } => assert_eq!(bytes, b"message 3 from alice"),
                _ => panic!("expected application plaintext"),
            }
        }

        let _ = std::fs::remove_dir_all(dir_a);
        let _ = std::fs::remove_dir_all(dir_b);
    }

    fn unique() -> u128 {
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
    }
}
