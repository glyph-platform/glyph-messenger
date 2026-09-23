//! MLS (RFC 9420) via OpenMLS.
//!
//! Every Glyph chat — 1:1 and group — is an MLS group. Application payloads
//! are encrypted with the epoch secret; only current members can decrypt.
//! Gossip still sees ciphertext. Welcome/commit handshake bytes travel in
//! `Payload::Mls`.

use std::collections::HashMap;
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
    signer_path: PathBuf,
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
        let signer_path = dir.join("mls_signer.bin");
        let signer = load_or_create_signer(&signer_path, &provider)?;
        let credential = CredentialWithKey {
            credential: BasicCredential::new(identity.0.to_vec()).into(),
            signature_key: signer.public().into(),
        };
        Ok(Self { provider, signer, credential, groups: HashMap::new(), signer_path })
    }

    pub fn key_package(&self) -> Result<Vec<u8>> {
        let bundle = KeyPackage::builder()
            .build(CIPHERSUITE, &self.provider, &self.signer, self.credential.clone())
            .map_err(|e| CryptoError::Mls(e.to_string()))?;
        bundle.key_package().tls_serialize_detached().map_err(|e| CryptoError::Mls(e.to_string()))
    }

    pub fn has_group(&self, chat_id: ChatId) -> bool {
        self.groups.contains_key(&chat_id) || self.load_group(chat_id).is_some()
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
        let _ = &self.signer_path;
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
        Ok(())
    }

    pub fn encrypt(&mut self, chat_id: ChatId, plaintext: &[u8]) -> Result<Vec<u8>> {
        self.ensure_loaded(chat_id)?;
        let group =
            self.groups.get_mut(&chat_id).ok_or_else(|| CryptoError::Mls("no group".into()))?;
        let msg = group
            .create_message(&self.provider, &self.signer, plaintext)
            .map_err(|e| CryptoError::Mls(e.to_string()))?;
        msg.tls_serialize_detached().map_err(|e| CryptoError::Mls(e.to_string()))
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
        match processed.into_content() {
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
        }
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
            self.groups.insert(chat_id, group);
            return Ok(());
        }
        Err(CryptoError::Mls("mls group not found".into()))
    }

    fn load_group(&self, chat_id: ChatId) -> Option<MlsGroup> {
        let id = GroupId::from_slice(&chat_id.0);
        MlsGroup::load(self.provider.storage(), &id).ok().flatten()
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
    std::fs::write(path, &out)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut perms = std::fs::metadata(path)?.permissions();
        perms.set_mode(0o600);
        std::fs::set_permissions(path, perms)?;
    }
    Ok(signer)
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

    fn unique() -> u128 {
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
    }
}
