//! Device identity, durable MLS state and control payloads for the local
//! provider. Plaintext never leaves this module unencrypted on an encrypted
//! channel.

use std::{
    collections::HashMap,
    fs::{self, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
};

use base64::Engine;
use oxicord_mls::MlsDevice;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

pub const SUITE_ID: &str = "MLS_128_DHKEMX25519_AES128GCM_SHA256_Ed25519";

fn engine() -> base64::engine::GeneralPurpose {
    base64::engine::general_purpose::STANDARD
}

fn random_hex(bytes: usize) -> String {
    use std::fmt::Write;
    let mut data = vec![0u8; bytes];
    getrandom::fill(&mut data).expect("operating system randomness");
    let mut out = String::with_capacity(bytes * 2);
    for byte in data {
        let _ = write!(out, "{byte:02x}");
    }
    out
}

fn mls_vault_path() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("OXICORD_MLS_VAULT") {
        return Some(PathBuf::from(path));
    }
    std::env::var_os("OXICORD_CONFIG_DIR")
        .map(|dir| PathBuf::from(dir).join("mls-vault.bin"))
}

fn atomic_write(path: &Path, bytes: &[u8], mode: u32) -> Result<(), String> {
    let temporary = path.with_extension("tmp");
    let mut options = OpenOptions::new();
    options.create(true).truncate(true).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(mode);
    }
    let mut file = options
        .open(&temporary)
        .map_err(|error| format!("cannot create {}: {error}", temporary.display()))?;
    file.write_all(bytes)
        .map_err(|error| format!("cannot write {}: {error}", temporary.display()))?;
    file.sync_all()
        .map_err(|error| format!("cannot sync {}: {error}", temporary.display()))?;
    fs::rename(&temporary, path)
        .map_err(|error| format!("cannot replace {}: {error}", path.display()))?;
    if let Some(parent) = path.parent()
        && let Ok(directory) = fs::File::open(parent)
    {
        let _ = directory.sync_all();
    }
    Ok(())
}

#[derive(Serialize, Deserialize)]
struct VaultMeta {
    account_id: String,
    identity: String,
    device_id: String,
    #[serde(default)]
    device_token: String,
}

#[derive(Clone, Serialize, Deserialize)]
struct CachedMessage {
    hash: String,
    /// `None` marks a control message that was already processed.
    text: Option<String>,
}

#[derive(Clone, Default, Serialize, Deserialize)]
struct HistoryData {
    messages: HashMap<String, CachedMessage>,
    /// Plaintext for ciphertext that is queued but not yet acknowledged.
    #[serde(default)]
    pending: HashMap<String, String>,
}

const STATE_VERSION: u32 = 1;

fn state_version() -> u32 {
    STATE_VERSION
}

#[derive(Serialize, Deserialize)]
struct Persisted {
    #[serde(default = "state_version")]
    version: u32,
    device: Vec<u8>,
    history: HistoryData,
    #[serde(default)]
    outbox: Vec<QueuedPayload>,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct QueuedPayload {
    pub channel: u64,
    pub payload: String,
    pub plaintext: Option<String>,
}

fn payload_hash(payload: &str) -> String {
    let digest = Sha256::digest(payload.as_bytes());
    let mut out = String::with_capacity(64);
    for byte in digest {
        use std::fmt::Write;
        let _ = write!(out, "{byte:02x}");
    }
    out
}

pub struct MlsState {
    device: MlsDevice,
    history: HistoryData,
    vault: PathBuf,
    passphrase: String,
    pub identity: String,
    pub server_id: u64,
    device_token: String,
    account_id: String,
    outbox: Vec<QueuedPayload>,
}

pub enum Decoded {
    Text(String),
    Control,
}

impl MlsState {
    pub fn group_id(channel: u64) -> Vec<u8> {
        format!("oxicord-channel-{channel}").into_bytes()
    }

    pub fn has_group(&self, channel: u64) -> bool {
        self.device.has_group(&Self::group_id(channel))
    }

    pub fn member_identities(&self, channel: u64) -> Result<Vec<String>, String> {
        if !self.has_group(channel) {
            return Ok(Vec::new());
        }
        Ok(self
            .device
            .members(&Self::group_id(channel))
            .map_err(|e| e.to_string())?
            .into_iter()
            .map(|(identity, _)| String::from_utf8_lossy(&identity).into_owned())
            .collect())
    }

    pub fn save(&mut self) -> Result<(), String> {
        if self.history.messages.len() > 20_000 {
            let mut ids: Vec<u64> = self
                .history
                .messages
                .keys()
                .filter_map(|id| id.rsplit(':').next()?.parse::<u64>().ok())
                .collect();
            ids.sort_unstable();
            let cutoff = ids.get(ids.len() - 10_000).copied().unwrap_or(0);
            self.history.messages.retain(|key, _| {
                key.rsplit(':')
                    .next()
                    .and_then(|id| id.parse::<u64>().ok())
                    .is_some_and(|id| id >= cutoff)
            });
        }
        if self.history.pending.len() > 2_000 {
            self.history.pending.clear();
        }
        self.save_with_history(&self.history)
    }

    fn save_with_history(&self, history: &HistoryData) -> Result<(), String> {
        let device = self.device.seal(&self.passphrase).map_err(|e| e.to_string())?;
        let payload = serde_json::to_vec(&Persisted {
            version: STATE_VERSION,
            device,
            history: HistoryData {
                messages: history.messages.clone(),
                pending: history.pending.clone(),
            },
            outbox: self.outbox.clone(),
        })
        .map_err(|error| error.to_string())?;
        let sealed = oxicord_mls::vault::seal(&self.passphrase, &payload).map_err(|e| e.to_string())?;
        let meta = serde_json::to_vec_pretty(&VaultMeta {
            account_id: self.account_id.clone(),
            identity: self.identity.clone(),
            device_id: self.server_id.to_string(),
            device_token: self.device_token.clone(),
        })
        .map_err(|error| error.to_string())?;
        atomic_write(&self.vault, &sealed, 0o600)?;
        let meta_path = self.vault.with_extension("meta.json");
        atomic_write(&meta_path, &meta, 0o600)?;
        Ok(())
    }

    fn cache_key(channel: u64, id: &str) -> String {
        format!("{channel}:{id}")
    }

    fn pending_key(channel: u64, payload: &str) -> String {
        format!("pending:{channel}:{}", payload_hash(payload))
    }

    pub fn cached_text(&self, channel: u64, id: &str, payload: &str) -> Option<String> {
        if let Some(entry) = self.history.messages.get(&Self::cache_key(channel, id))
            && entry.hash == payload_hash(payload)
        {
            return entry.text.clone();
        }
        self.history.pending.get(&Self::pending_key(channel, payload)).cloned()
    }

    pub fn control_processed(&self, channel: u64, id: &str, payload: &str) -> bool {
        self.history
            .messages
            .get(&Self::cache_key(channel, id))
            .is_some_and(|entry| entry.text.is_none() && entry.hash == payload_hash(payload))
    }

    pub fn remember_text(&mut self, channel: u64, id: &str, payload: &str, text: &str) {
        self.history.pending.remove(&Self::pending_key(channel, payload));
        self.history.messages.insert(
            Self::cache_key(channel, id),
            CachedMessage { hash: payload_hash(payload), text: Some(text.to_owned()) },
        );
    }

    pub fn remember_control(&mut self, channel: u64, id: &str, payload: &str) {
        self.history.messages.insert(
            Self::cache_key(channel, id),
            CachedMessage { hash: payload_hash(payload), text: None },
        );
    }

    /// Creates the group and adds every device except our own. Returns the
    /// control payloads to publish, in order, before any application message.
    pub fn create_group_with(
        &mut self,
        channel: u64,
        devices: &[(String, Vec<u8>)],
    ) -> Result<Vec<Value>, String> {
        let group = Self::group_id(channel);
        self.device.create_group(&group).map_err(|e| e.to_string())?;
        let group_name = String::from_utf8_lossy(&group).into_owned();
        let mut payloads = Vec::new();
        for (credential, key_package) in devices {
            if credential == &self.identity {
                continue;
            }
            let change = self
                .device
                .add_member(&group, key_package)
                .map_err(|error| format!("could not add device: {error}"))?;
            payloads.push(json!({
                "v": 1, "kind": "mls_commit", "group": group_name,
                "commit": engine().encode(&change.commit),
            }));
            if let (Some(welcome), Some(tree)) = (&change.welcome, &change.ratchet_tree) {
                payloads.push(json!({
                    "v": 1, "kind": "mls_welcome", "group": group_name,
                    "welcome": engine().encode(welcome),
                    "ratchet_tree": engine().encode(tree),
                }));
            }
        }
        self.save()?;
        Ok(payloads)
    }

    /// Reconciles the MLS group with the server's authorized device list:
    /// adds newly authorized devices, removes revoked ones, and returns the
    /// control payloads that must be published before an application message.
    pub fn sync_group_with(
        &mut self,
        channel: u64,
        authorized_devices: &[String],
        additions: &[(String, Vec<u8>)],
    ) -> Result<Vec<Value>, String> {
        if !self.has_group(channel) {
            return self.create_group_with(channel, additions);
        }
        let group = Self::group_id(channel);
        let authorized: std::collections::HashSet<&str> =
            authorized_devices.iter().map(String::as_str).collect();
        let members = self.device.members(&group).map_err(|e| e.to_string())?;
        let group_name = String::from_utf8_lossy(&group).into_owned();
        let mut payloads = Vec::new();
        for (identity, _) in &members {
            let identity = String::from_utf8_lossy(identity).into_owned();
            if authorized.contains(identity.as_str()) {
                continue;
            }
            if identity == self.identity {
                return Err("this device is no longer authorized for the channel".into());
            }
            let change = self
                .device
                .remove_member(&group, identity.as_bytes())
                .map_err(|e| e.to_string())?;
            payloads.push(json!({
                "v": 1, "kind": "mls_commit", "group": group_name,
                "commit": engine().encode(&change.commit),
            }));
        }
        for (credential, key_package) in additions {
            if credential == &self.identity
                || members
                    .iter()
                    .any(|(member, _)| member == credential.as_bytes())
            {
                continue;
            }
            let change = self
                .device
                .add_member(&group, key_package)
                .map_err(|error| format!("could not add device: {error}"))?;
            payloads.push(json!({
                "v": 1, "kind": "mls_commit", "group": group_name,
                "commit": engine().encode(&change.commit),
            }));
            if let (Some(welcome), Some(tree)) = (&change.welcome, &change.ratchet_tree) {
                payloads.push(json!({
                    "v": 1, "kind": "mls_welcome", "group": group_name,
                    "welcome": engine().encode(welcome),
                    "ratchet_tree": engine().encode(tree),
                }));
            }
        }
        if !payloads.is_empty() {
            self.save()?;
        }
        Ok(payloads)
    }

    pub fn enqueue_many(
        &mut self,
        channel: u64,
        payloads: Vec<(Value, Option<String>)>,
    ) -> Result<(), String> {
        for (payload, plaintext) in payloads {
            let encoded = payload.to_string();
            if let Some(text) = &plaintext {
                let wire = base64::engine::general_purpose::STANDARD.encode(encoded.as_bytes());
                self.history
                    .pending
                    .insert(Self::pending_key(channel, &wire), text.clone());
            }
            self.outbox.push(QueuedPayload {
                channel,
                payload: encoded,
                plaintext,
            });
        }
        self.save()
    }

    pub fn queued(&self) -> Option<QueuedPayload> {
        self.outbox.first().cloned()
    }

    pub fn remove_queued(&mut self) -> Result<(), String> {
        if !self.outbox.is_empty() {
            self.outbox.remove(0);
            self.save()?;
        }
        Ok(())
    }

    pub fn encrypt(&mut self, channel: u64, plaintext: &str) -> Result<String, String> {
        let group = Self::group_id(channel);
        let ciphertext = self.device.encrypt(&group, plaintext.as_bytes()).map_err(|e| e.to_string())?;
        self.save()?;
        Ok(engine().encode(ciphertext))
    }

    /// Handles a welcome or commit. Returns true when local state changed.
    pub fn receive_control(&mut self, channel: u64, payload: &Value) -> Result<bool, String> {
        let group = Self::group_id(channel);
        match payload["kind"].as_str() {
            Some("mls_welcome") => {
                if self.device.has_group(&group) {
                    return Ok(false);
                }
                let welcome = engine()
                    .decode(payload["welcome"].as_str().unwrap_or_default())
                    .map_err(|_| "invalid welcome payload".to_string())?;
                let tree = engine()
                    .decode(payload["ratchet_tree"].as_str().unwrap_or_default())
                    .map_err(|_| "invalid ratchet tree".to_string())?;
                self.device.join_group(&group, &welcome, &tree).map_err(|e| e.to_string())?;
                self.save()?;
                Ok(true)
            }
            Some("mls_commit") => {
                if !self.device.has_group(&group) {
                    return Ok(false);
                }
                let commit = engine()
                    .decode(payload["commit"].as_str().unwrap_or_default())
                    .map_err(|_| "invalid commit payload".to_string())?;
                let _ = self.device.receive(&group, &commit).map_err(|e| e.to_string())?;
                self.save()?;
                Ok(true)
            }
            _ => Ok(false),
        }
    }

    pub fn decrypt(&mut self, channel: u64, ciphertext: &str) -> Result<Decoded, String> {
        let group = Self::group_id(channel);
        if !self.device.has_group(&group) {
            return Err("no MLS group for this channel".into());
        }
        let bytes = engine()
            .decode(ciphertext.as_bytes())
            .map_err(|_| "invalid ciphertext".to_string())?;
        let (kind, plaintext) = self.device.receive(&group, &bytes).map_err(|e| e.to_string())?;
        self.save()?;
        match (kind, plaintext) {
            (oxicord_mls::Received::Application, Some(bytes)) => {
                String::from_utf8(bytes)
                    .map(Decoded::Text)
                    .map_err(|_| "plaintext is not UTF-8".into())
            }
            _ => Ok(Decoded::Control),
        }
    }

    pub async fn publish_key_package(
        &mut self,
        http: &reqwest::Client,
        base: &str,
    ) -> Result<(), String> {
        let key_package = self.device.key_package().map_err(|e| e.to_string())?;
        let response = http
            .post(format!("{base}/devices/{}/key-package", self.server_id))
            .bearer_auth(&self.device_token)
            .json(&json!({ "key_package": engine().encode(key_package) }))
            .send()
            .await
            .map_err(|error| format!("key package upload failed: {error}"))?;
        if !response.status().is_success() {
            return Err(format!("key package upload rejected: {}", response.status()));
        }
        Ok(())
    }
}

/// Loads the encrypted vault or registers this device with the server. A new
/// device other than the account's first is held pending until an authorized
/// device approves it; this function waits for that approval.
pub async fn initialize(
    http: &reqwest::Client,
    base: &str,
    token: &str,
    account_id: &str,
) -> Result<Option<MlsState>, String> {
    let Some(vault) = mls_vault_path() else {
        return Ok(None);
    };
    let Some(passphrase) = std::env::var("OXICORD_MLS_PASSPHRASE").ok().filter(|value| !value.is_empty()) else {
        return Err("Encrypted channels are configured but OXICORD_MLS_PASSPHRASE is missing.".into());
    };
    let meta_path = vault.with_extension("meta.json");

    let (device, history, outbox, stored_token) = if vault.exists() {
        let meta: VaultMeta = serde_json::from_slice(
            &fs::read(&meta_path)
                .map_err(|_| "The MLS vault metadata is missing or unreadable.".to_string())?,
        )
        .map_err(|_| "The MLS vault metadata is corrupted.".to_string())?;
        if meta.account_id != account_id {
            return Err("The MLS vault belongs to a different account.".into());
        }
        let sealed = fs::read(&vault).map_err(|error| format!("cannot read MLS vault: {error}"))?;
        let opened = oxicord_mls::vault::open(&passphrase, &sealed)
            .map_err(|_| "The MLS vault could not be opened (wrong passphrase or corrupted state).".to_string())?;
        let persisted: Persisted = serde_json::from_slice(&opened)
            .map_err(|_| "The MLS vault payload is corrupted.".to_string())?;
        if persisted.version != STATE_VERSION {
            return Err(format!(
                "Unsupported MLS vault version {}; this build only opens version {STATE_VERSION}.",
                persisted.version
            ));
        }
        let device = MlsDevice::open(&passphrase, &persisted.device)
            .map_err(|_| "The MLS device state is corrupted.".to_string())?;
        (device, persisted.history, persisted.outbox, meta.device_token)
    } else {
        let identity = format!("oxicord-device-{}", random_hex(16));
        let device = MlsDevice::new(&identity).map_err(|e| e.to_string())?;
        (device, HistoryData::default(), Vec::new(), String::new())
    };

    let identity = String::from_utf8_lossy(device.identity()).into_owned();
    let listed: Value = http
        .get(format!("{base}/devices"))
        .bearer_auth(token)
        .send()
        .await
        .map_err(|error| format!("cannot list devices: {error}"))?
        .error_for_status()
        .map_err(|_| "the server refused the device list".to_string())?
        .json()
        .await
        .map_err(|error| format!("invalid device list: {error}"))?;
    let existing = listed
        .as_array()
        .into_iter()
        .flatten()
        .find(|entry| entry["credential"].as_str() == Some(identity.as_str()));

    let (server_id, device_token) = match existing {
        Some(entry) if entry["authorized"] != true => {
            return Err(
                "This device has been revoked and cannot open encrypted channels.".into(),
            );
        }
        Some(entry) => {
            if stored_token.is_empty() {
                return Err("The MLS vault has no device token. Re-register this device.".into());
            }
            let id = entry["id"]
                .as_str()
                .and_then(|value| value.parse::<u64>().ok())
                .ok_or_else(|| "device list contained an invalid id".to_string())?;
            (id, stored_token)
        }
        None => {
            let key_package = device.key_package().map_err(|e| e.to_string())?;
            let response = http
                .post(format!("{base}/devices"))
                .bearer_auth(token)
                .json(&json!({
                    "name": "Native device",
                    "credential": identity,
                    "key_package": engine().encode(key_package),
                    "signing_key": engine().encode(device.signing_key()),
                }))
                .send()
                .await
                .map_err(|error| format!("device registration failed: {error}"))?;
            if !response.status().is_success() {
                return Err(format!(
                    "device registration rejected: {}",
                    response.status()
                ));
            }
            let body: Value = response.json().await.map_err(|error| error.to_string())?;
            let id = body["id"]
                .as_str()
                .and_then(|value| value.parse::<u64>().ok())
                .ok_or_else(|| "device registration returned no id".to_string())?;
            let device_token = body["token"]
                .as_str()
                .ok_or_else(|| "device registration returned no token".to_string())?
                .to_owned();
            if body["authorized"] != true {
                wait_for_approval(http, base, token, &identity).await?;
            }
            (id, device_token)
        }
    };

    let mut state = MlsState {
        device,
        history,
        vault,
        passphrase,
        identity,
        server_id,
        device_token,
        account_id: account_id.to_owned(),
        outbox,
    };
    state.save()?;
    state.publish_key_package(http, base).await?;
    Ok(Some(state))
}

async fn wait_for_approval(
    http: &reqwest::Client,
    base: &str,
    token: &str,
    identity: &str,
) -> Result<(), String> {
    for _ in 0..60 {
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        let Ok(response) = http.get(format!("{base}/devices")).bearer_auth(token).send().await else {
            continue;
        };
        if !response.status().is_success() {
            continue;
        }
        let Ok(listed) = response.json::<Value>().await else { continue };
        if listed
            .as_array()
            .into_iter()
            .flatten()
            .any(|entry| {
                entry["credential"].as_str() == Some(identity)
                    && entry["authorized"] == true
            })
        {
            return Ok(());
        }
    }
    Err("This device is still awaiting approval by an authorized device.".into())
}
