//! MLS (RFC 9420) via OpenMLS.
//!
//! Every Glyph chat — 1:1 and group — is an MLS group. Application payloads
//! are encrypted with the epoch secret; only current members can decrypt.
//! Gossip still sees ciphertext. Welcome/commit handshake bytes travel in
//! `Payload::Mls`.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use crate::error::{CryptoError, Result};
use glyph_protocol::{ChatId, EndpointId};
use openmls::prelude::{tls_codec::*, *};
use openmls_basic_credential::SignatureKeyPair;
use openmls_rust_crypto::OpenMlsRustCrypto;

const CIPHERSUITE: Ciphersuite = Ciphersuite::MLS_128_DHKEMX25519_CHACHA20POLY1305_SHA256_Ed25519;

pub struct MlsEngine {
    provider: OpenMlsRustCrypto,
    signer: SignatureKeyPair,
    credential: CredentialWithKey,
    groups: HashMap<ChatId, MlsGroup>,
    dir: PathBuf,
    known_groups: HashSet<ChatId>,
}

pub struct MlsAdd {
    pub commit: Vec<u8>,
    pub welcome: Vec<u8>,
    pub ratchet_tree: Vec<u8>,
}

pub enum MlsPlaintext {
    Application(Vec<u8>),
    Handshake,
}

impl MlsEngine {
    pub fn open(dir: &Path, identity: EndpointId) -> Result<Self> {
        std::fs::create_dir_all(dir)?;
        let provider = OpenMlsRustCrypto::default();

        let storage_path = dir.join("storage.bin");
        if storage_path.exists() {
            let bytes = std::fs::read(&storage_path)?;
            let loaded = deserialize_storage(&bytes)?;
            *provider.storage().values.write().unwrap() = loaded;
        }

        let signer_path = dir.join("mls_signer.bin");
        let signer = load_or_create_signer(&signer_path, &provider)?;
        let credential = CredentialWithKey {
            credential: BasicCredential::new(identity.0.to_vec()).into(),
            signature_key: signer.public().into(),
        };

        let groups_path = dir.join("groups.bin");
        let known_groups = if groups_path.exists() {
            let bytes = std::fs::read(&groups_path)?;
            deserialize_groups(&bytes)?
        } else {
            HashSet::new()
        };

        let mut groups = HashMap::new();
        for chat_id in &known_groups {
            let id = GroupId::from_slice(&chat_id.0);
            if let Ok(Some(group)) = MlsGroup::load(provider.storage(), &id) {
                groups.insert(*chat_id, group);
            }
        }

        let engine =
            Self { provider, signer, credential, groups, dir: dir.to_path_buf(), known_groups };
        engine.flush_storage()?;
        Ok(engine)
    }

    pub fn key_package(&self) -> Result<Vec<u8>> {
        let bundle = KeyPackage::builder()
            .build(CIPHERSUITE, &self.provider, &self.signer, self.credential.clone())
            .map_err(|e| CryptoError::Mls(e.to_string()))?;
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
        let res = match processed.into_content() {
            ProcessedMessageContent::ApplicationMessage(app) => {
                Ok(MlsPlaintext::Application(app.into_bytes()))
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
        let data = serialize_storage(&values);
        atomic_write_secure(&self.dir.join("storage.bin"), &data)?;
        let groups_data = serialize_groups(&self.known_groups);
        atomic_write_secure(&self.dir.join("groups.bin"), &groups_data)?;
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

fn serialize_storage(values: &HashMap<Vec<u8>, Vec<u8>>) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&(values.len() as u64).to_be_bytes());
    for (k, v) in values {
        out.extend_from_slice(&(k.len() as u64).to_be_bytes());
        out.extend_from_slice(&(v.len() as u64).to_be_bytes());
        out.extend_from_slice(k);
        out.extend_from_slice(v);
    }
    out
}

fn deserialize_storage(bytes: &[u8]) -> Result<HashMap<Vec<u8>, Vec<u8>>> {
    let mut cursor = 0;
    if bytes.len() < 8 {
        return Ok(HashMap::new());
    }
    let count = u64::from_be_bytes(bytes[cursor..cursor + 8].try_into().unwrap()) as usize;
    cursor += 8;
    let mut map = HashMap::with_capacity(count);
    for _ in 0..count {
        if cursor + 16 > bytes.len() {
            return Err(CryptoError::Mls("truncated mls storage".into()));
        }
        let k_len = u64::from_be_bytes(bytes[cursor..cursor + 8].try_into().unwrap()) as usize;
        cursor += 8;
        let v_len = u64::from_be_bytes(bytes[cursor..cursor + 8].try_into().unwrap()) as usize;
        cursor += 8;
        if cursor + k_len + v_len > bytes.len() {
            return Err(CryptoError::Mls("truncated mls storage record".into()));
        }
        let k = bytes[cursor..cursor + k_len].to_vec();
        cursor += k_len;
        let v = bytes[cursor..cursor + v_len].to_vec();
        cursor += v_len;
        map.insert(k, v);
    }
    Ok(map)
}

fn serialize_groups(groups: &HashSet<ChatId>) -> Vec<u8> {
    let mut out = Vec::with_capacity(8 + groups.len() * 32);
    out.extend_from_slice(&(groups.len() as u64).to_be_bytes());
    for g in groups {
        out.extend_from_slice(&g.0);
    }
    out
}

fn deserialize_groups(bytes: &[u8]) -> Result<HashSet<ChatId>> {
    let mut set = HashSet::new();
    if bytes.len() < 8 {
        return Ok(set);
    }
    let count = u64::from_be_bytes(bytes[..8].try_into().unwrap()) as usize;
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
            MlsPlaintext::Application(pt) => assert_eq!(pt, b"secret glyph"),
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
                MlsPlaintext::Application(pt) => assert_eq!(pt, b"message 1 from alice"),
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
                MlsPlaintext::Application(pt) => assert_eq!(pt, b"message 2 from bob"),
                _ => panic!("expected application plaintext"),
            }

            // Alice replies back to Bob
            let ct3 = alice_reopened.encrypt(chat, b"message 3 from alice").unwrap();
            match bob_reopened.decrypt(chat, &ct3).unwrap() {
                MlsPlaintext::Application(pt) => assert_eq!(pt, b"message 3 from alice"),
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
