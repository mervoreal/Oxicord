//! MLS group encryption for Oxicord.
//!
//! This is a thin, deterministic wrapper around OpenMLS 0.9: credentials,
//! key packages, group creation/join, member changes, application messages
//! and an encrypted local state vault. It does not define its own
//! cryptography.

use std::collections::HashMap;

use openmls::prelude::*;
use openmls::prelude::tls_codec::*;
use openmls_basic_credential::SignatureKeyPair;
use openmls_rust_crypto::{MemoryStorage, OpenMlsRustCrypto, RustCrypto};
use openmls_traits::{OpenMlsProvider, signatures::Signer};

pub mod vault;

pub const CIPHERSUITE: Ciphersuite = Ciphersuite::MLS_128_DHKEMX25519_AES128GCM_SHA256_Ed25519;

#[derive(Debug)]
pub struct MlsError(pub String);

impl std::fmt::Display for MlsError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for MlsError {}

type Result<T, E = MlsError> = std::result::Result<T, E>;

fn failed(error: impl std::fmt::Display) -> MlsError {
    MlsError(error.to_string())
}

/// A provider we can rebuild from serialized storage. `OpenMlsRustCrypto`'s
/// fields are private, so the wrapper carries the same two pieces itself.
struct Provider {
    crypto: RustCrypto,
    storage: MemoryStorage,
}

impl Default for Provider {
    fn default() -> Self {
        Self { crypto: RustCrypto::default(), storage: MemoryStorage::default() }
    }
}

impl OpenMlsProvider for Provider {
    type CryptoProvider = RustCrypto;
    type RandProvider = RustCrypto;
    type StorageProvider = MemoryStorage;

    fn storage(&self) -> &Self::StorageProvider {
        &self.storage
    }

    fn crypto(&self) -> &Self::CryptoProvider {
        &self.crypto
    }

    fn rand(&self) -> &Self::RandProvider {
        &self.crypto
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Received {
    Application,
    Commit,
    Proposal,
}

#[derive(Debug, Clone)]
pub struct MembershipChange {
    /// Serialized commit that existing members must process.
    pub commit: Vec<u8>,
    /// Serialized welcome for a newly added member, if any.
    pub welcome: Option<Vec<u8>>,
    /// Serialized ratchet tree for the welcome, if any.
    pub ratchet_tree: Option<Vec<u8>>,
}

/// One device's MLS identity and its groups.
pub struct MlsDevice {
    provider: Provider,
    signer: SignatureKeyPair,
    credential: CredentialWithKey,
    identity: Vec<u8>,
    groups: HashMap<Vec<u8>, MlsGroup>,
}

impl MlsDevice {
    pub fn new(identity: &str) -> Result<Self> {
        let provider = Provider::default();
        let signer = SignatureKeyPair::new(CIPHERSUITE.signature_algorithm())
            .map_err(failed)?;
        signer.store(provider.storage()).map_err(failed)?;
        let credential = BasicCredential::new(identity.as_bytes().to_vec());
        let credential = CredentialWithKey {
            credential: credential.into(),
            signature_key: signer.public().into(),
        };
        Ok(Self {
            provider,
            signer,
            credential,
            identity: identity.as_bytes().to_vec(),
            groups: HashMap::new(),
        })
    }

    pub fn identity(&self) -> &[u8] {
        &self.identity
    }

    /// The Ed25519 public key that authenticates this device's approvals.
    pub fn signing_key(&self) -> Vec<u8> {
        self.signer.public().to_vec()
    }

    pub fn sign(&self, payload: &[u8]) -> Result<Vec<u8>> {
        self.signer.sign(payload).map_err(|error| MlsError(format!("{error:?}")))
    }

    /// A fresh KeyPackage that can be published to the server.
    pub fn key_package(&self) -> Result<Vec<u8>> {
        let bundle = KeyPackage::builder()
            .build(
                CIPHERSUITE,
                &self.provider,
                &self.signer,
                self.credential.clone(),
            )
            .map_err(failed)?;
        bundle
            .key_package()
            .tls_serialize_detached()
            .map_err(failed)
    }

    pub fn create_group(&mut self, group_id: &[u8]) -> Result<()> {
        let config = MlsGroupCreateConfig::builder()
            .ciphersuite(CIPHERSUITE)
            .use_ratchet_tree_extension(true)
            .build();
        let group = MlsGroup::new_with_group_id(
            &self.provider,
            &self.signer,
            &config,
            GroupId::from_slice(group_id),
            self.credential.clone(),
        )
        .map_err(failed)?;
        self.groups.insert(group_id.to_vec(), group);
        Ok(())
    }

    pub fn has_group(&self, group_id: &[u8]) -> bool {
        self.groups.contains_key(group_id)
    }

    pub fn epoch(&self, group_id: &[u8]) -> Result<u64> {
        Ok(self.group(group_id)?.epoch().as_u64())
    }

    pub fn members(&self, group_id: &[u8]) -> Result<Vec<(Vec<u8>, Vec<u8>)>> {
        self.group(group_id)?
            .members()
            .map(|member| {
                let basic = BasicCredential::try_from(member.credential.clone())
                    .map_err(failed)?;
                Ok((basic.identity().to_vec(), member.encryption_key.clone()))
            })
            .collect()
    }

    fn group(&self, group_id: &[u8]) -> Result<&MlsGroup> {
        self.groups
            .get(group_id)
            .ok_or_else(|| MlsError("unknown group".into()))
    }

    /// Adds a member from their serialized key package and merges our commit.
    pub fn add_member(
        &mut self,
        group_id: &[u8],
        key_package: &[u8],
    ) -> Result<MembershipChange> {
        let key_package = KeyPackageIn::tls_deserialize_exact(key_package)
            .map_err(failed)?
            .validate(self.provider.crypto(), ProtocolVersion::Mls10)
            .map_err(failed)?;
        let group = self
            .groups
            .get_mut(group_id)
            .ok_or_else(|| MlsError("unknown group".into()))?;
        let (commit, welcome, _) = group
            .add_members(
                &self.provider,
                &self.signer,
                std::slice::from_ref(&key_package),
            )
            .map_err(failed)?;
        let commit = commit.tls_serialize_detached().map_err(failed)?;
        let welcome = welcome.tls_serialize_detached().map_err(failed)?;
        let ratchet_tree = group
            .export_ratchet_tree()
            .tls_serialize_detached()
            .map_err(failed)?;
        group.merge_pending_commit(&self.provider).map_err(failed)?;
        Ok(MembershipChange {
            commit,
            welcome: Some(welcome),
            ratchet_tree: Some(ratchet_tree),
        })
    }

    /// Joins from a welcome and the matching ratchet tree.
    pub fn join_group(
        &mut self,
        group_id: &[u8],
        welcome: &[u8],
        ratchet_tree: &[u8],
    ) -> Result<()> {
        let welcome = match MlsMessageIn::tls_deserialize_exact(welcome)
            .map_err(failed)?
            .extract()
        {
            MlsMessageBodyIn::Welcome(welcome) => welcome,
            _ => return Err(MlsError("message is not a welcome".into())),
        };
        let ratchet_tree = RatchetTreeIn::tls_deserialize_exact(ratchet_tree).map_err(failed)?;
        let config = MlsGroupJoinConfig::builder()
            .use_ratchet_tree_extension(true)
            .build();
        let group = StagedWelcome::new_from_welcome(
            &self.provider,
            &config,
            welcome,
            Some(ratchet_tree),
        )
        .map_err(failed)?
        .into_group(&self.provider)
        .map_err(failed)?;
        self.groups.insert(group_id.to_vec(), group);
        Ok(())
    }

    /// Removes the member whose credential identity matches `identity`.
    pub fn remove_member(
        &mut self,
        group_id: &[u8],
        identity: &[u8],
    ) -> Result<MembershipChange> {
        let index = {
            let group = self.group(group_id)?;
            group
                .members()
                .find(|member| {
                    BasicCredential::try_from(member.credential.clone())
                        .is_ok_and(|basic| basic.identity() == identity)
                })
                .map(|member| member.index)
                .ok_or_else(|| MlsError("identity is not in the group".into()))?
        };
        let group = self
            .groups
            .get_mut(group_id)
            .ok_or_else(|| MlsError("unknown group".into()))?;
        let (commit, _welcome, _) = group
            .remove_members(&self.provider, &self.signer, &[index])
            .map_err(failed)?;
        let commit = commit.tls_serialize_detached().map_err(failed)?;
        group.merge_pending_commit(&self.provider).map_err(failed)?;
        Ok(MembershipChange { commit, welcome: None, ratchet_tree: None })
    }

    pub fn encrypt(&mut self, group_id: &[u8], plaintext: &[u8]) -> Result<Vec<u8>> {
        let group = self
            .groups
            .get_mut(group_id)
            .ok_or_else(|| MlsError("unknown group".into()))?;
        let message = group
            .create_message(&self.provider, &self.signer, plaintext)
            .map_err(failed)?;
        message.tls_serialize_detached().map_err(failed)
    }

    /// Processes any MLS message. Application plaintext is returned in
    /// `plaintext`; commits are merged immediately.
    pub fn receive(
        &mut self,
        group_id: &[u8],
        message: &[u8],
    ) -> Result<(Received, Option<Vec<u8>>)> {
        let message = MlsMessageIn::tls_deserialize_exact(message).map_err(failed)?;
        let protocol = message.try_into_protocol_message().map_err(failed)?;
        let processed = {
            let group = self
                .groups
                .get_mut(group_id)
                .ok_or_else(|| MlsError("unknown group".into()))?;
            group
                .process_message(&self.provider, protocol)
                .map_err(failed)?
        };
        match processed.into_content() {
            ProcessedMessageContent::ApplicationMessage(application) => {
                Ok((Received::Application, Some(application.into_bytes())))
            }
            ProcessedMessageContent::StagedCommitMessage(commit) => {
                let group = self
                    .groups
                    .get_mut(group_id)
                    .ok_or_else(|| MlsError("unknown group".into()))?;
                group
                    .merge_staged_commit(&self.provider, *commit)
                    .map_err(failed)?;
                Ok((Received::Commit, None))
            }
            ProcessedMessageContent::ProposalMessage(proposal) => {
                let group = self
                    .groups
                    .get_mut(group_id)
                    .ok_or_else(|| MlsError("unknown group".into()))?;
                group
                    .store_pending_proposal(self.provider.storage(), *proposal)
                    .map_err(failed)?;
                Ok((Received::Proposal, None))
            }
            _ => Ok((Received::Proposal, None)),
        }
    }

    /// Serializes identity, signature keys, group state and the OpenMLS
    /// storage map, encrypted with a passphrase-derived key.
    pub fn seal(&self, passphrase: &str) -> Result<Vec<u8>> {
        let mut storage = Vec::new();
        self.provider.storage().serialize(&mut storage).map_err(failed)?;
        let state = StoredState {
            identity: String::from_utf8_lossy(&self.identity).into_owned(),
            signer: serde_json::to_vec(&self.signer).map_err(failed)?,
            storage,
            groups: self.groups.keys().cloned().collect(),
        };
        let bytes = serde_json::to_vec(&state).map_err(failed)?;
        vault::seal(passphrase, &bytes)
    }

    pub fn open(passphrase: &str, sealed: &[u8]) -> Result<Self> {
        let bytes = vault::open(passphrase, sealed)?;
        let state: StoredState = serde_json::from_slice(&bytes).map_err(failed)?;
        let signer: SignatureKeyPair = serde_json::from_slice(&state.signer).map_err(failed)?;
        let storage = MemoryStorage::deserialize(&mut state.storage.as_slice())
            .map_err(failed)?;
        signer.store(&storage).map_err(failed)?;
        let credential = BasicCredential::new(state.identity.as_bytes().to_vec());
        let credential = CredentialWithKey {
            credential: credential.into(),
            signature_key: signer.public().into(),
        };
        let provider = Provider { crypto: RustCrypto::default(), storage };
        let mut groups = HashMap::new();
        for bytes in state.groups {
            let group_id = GroupId::from_slice(&bytes);
            if let Some(group) = MlsGroup::load(provider.storage(), &group_id).map_err(failed)? {
                groups.insert(bytes, group);
            }
        }
        Ok(Self {
            provider,
            signer,
            credential,
            identity: state.identity.into_bytes(),
            groups,
        })
    }
}

#[derive(serde::Serialize, serde::Deserialize)]
struct StoredState {
    identity: String,
    signer: Vec<u8>,
    storage: Vec<u8>,
    groups: Vec<Vec<u8>>,
}

#[allow(dead_code)]
fn _provider_type_is_public(provider: &OpenMlsRustCrypto) -> bool {
    provider.storage().values.read().is_ok()
}
