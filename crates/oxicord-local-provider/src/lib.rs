//! A session backend for Oxicord's own local server.
//!
//! It speaks the same [`Command`]/[`Event`] boundary as the Discord executor,
//! so the native host and views do not know which provider is behind them.
//! Message payloads stay opaque on the wire; only this adapter translates the
//! local text envelope into a `MESSAGE_CREATE` for the shared timeline.

use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, Mutex},
    time::Duration,
};

use async_channel::{Receiver, Sender};
use base64::Engine;
use chrono::{SecondsFormat, TimeZone, Utc};
use futures_util::StreamExt;
use oxicord_client_core::{Backend, Command, Event};
use oxicord_gateway::{ConnectionState, GatewayEvent};
use oxicord_model::{Snowflake, gateway::DispatchEvent};
use serde_json::{Value, json};
use tokio::{sync::Mutex as AsyncMutex, task::JoinHandle};

mod mls;

const PAGE: u32 = 50;
const MAX_SEEN: usize = 20_000;

pub fn start(base: String) -> Backend {
    let (commands, command_rx) = async_channel::unbounded();
    let (event_tx, events) = async_channel::unbounded();
    std::thread::Builder::new()
        .name("oxicord-local".into())
        .spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("failed to start the local provider runtime");
            runtime.block_on(run(base, command_rx, event_tx));
        })
        .expect("failed to spawn the local provider thread");
    Backend { commands, events }
}

#[derive(Clone)]
struct Shared {
    base: String,
    token: String,
    http: reqwest::Client,
    names: Arc<HashMap<u64, String>>,
    encrypted: Arc<HashSet<u64>>,
    last_seq: Arc<Mutex<HashMap<u64, u64>>>,
    seen: Arc<Mutex<HashSet<u64>>>,
    mls: Arc<AsyncMutex<Option<mls::MlsState>>>,
}

impl Shared {
    fn ws_url(&self) -> String {
        let base = self.base.replacen("http://", "ws://", 1).replacen("https://", "wss://", 1);
        format!("{base}/events?token={}", self.token)
    }
}

struct Session {
    shared: Shared,
    socket: JoinHandle<()>,
}

async fn run(base: String, commands: Receiver<Command>, events: Sender<Event>) {
    let http = reqwest::Client::new();
    let mut session: Option<Session> = None;
    loop {
        let command = match commands.recv().await {
            Ok(command) => command,
            Err(_) => break,
        };
        match command {
            Command::Login(token) => {
                if let Some(previous) = session.take() {
                    previous.socket.abort();
                }
                match open_session(&http, &base, token.trim(), events.clone()).await {
                    Ok((shared, socket)) => {
                        session = Some(Session { shared, socket });
                    }
                    Err(message) => {
                        let _ = events.send(Event::LoginFailed(message)).await;
                    }
                }
            }
            Command::Logout => {
                if let Some(previous) = session.take() {
                    previous.socket.abort();
                }
                let _ = events.send(Event::LoggedOut).await;
            }
            Command::LoadHistory { channel, before } => {
                let Some(session) = &session else { continue };
                load_history(&http, session, channel, before, &events).await;
            }
            Command::SendMessage { channel, content, .. } => {
                let Some(session) = &session else { continue };
                send_message(&http, session, channel, content, &events).await;
            }
            Command::FetchImage(_) => {}
            Command::AckMessage { .. } | Command::AckBulk(_) | Command::MarkUnread { .. } => {}
            other => {
                if let Some(session) = &session {
                    let _ = events
                        .send(Event::Notice(format!(
                            "{} is not available on the local server yet.",
                            command_name(&other)
                        )))
                        .await;
                    let _ = session;
                }
            }
        }
    }
}

fn command_name(command: &Command) -> &'static str {
    match command {
        Command::EditMessage { .. } => "Editing messages",
        Command::DeleteMessage { .. } => "Deleting messages",
        Command::React { .. } => "Reactions",
        Command::Search { .. } => "Search",
        Command::LoadPins(_) => "Pins",
        Command::LoadMentions => "Mentions",
        Command::SetStatus(_) => "Status",
        _ => "That action",
    }
}

async fn open_session(
    http: &reqwest::Client,
    base: &str,
    token: &str,
    events: Sender<Event>,
) -> Result<(Shared, JoinHandle<()>), String> {
    if token.is_empty() {
        return Err("The local server needs a session token.".into());
    }
    let me: Value = http
        .get(format!("{base}/me"))
        .bearer_auth(token)
        .send()
        .await
        .map_err(|error| format!("Cannot reach the local server: {error}"))?
        .error_for_status()
        .map_err(|_| "The local server rejected this token.".to_string())?
        .json()
        .await
        .map_err(|error| format!("Invalid server response: {error}"))?;
    let bootstrap: Value = http
        .get(format!("{base}/bootstrap"))
        .bearer_auth(token)
        .send()
        .await
        .map_err(|error| format!("Cannot load the local account: {error}"))?
        .error_for_status()
        .map_err(|_| "The local server refused the account.".to_string())?
        .json()
        .await
        .map_err(|error| format!("Invalid bootstrap response: {error}"))?;

    let ready = ready_payload(&bootstrap, &me);
    let mut names = HashMap::new();
    let mut encrypted = HashSet::new();
    for guild in bootstrap["guilds"].as_array().into_iter().flatten() {
        let guild_id = id_of(&guild["id"]);
        for member in guild["members"].as_array().into_iter().flatten() {
            if let (Some(id), Some(username)) = (id_of(&member["id"]), member["username"].as_str())
            {
                names.insert(id, username.to_owned());
            }
        }
        for channel in guild["channels"].as_array().into_iter().flatten() {
            if let (Some(channel_id), Some(guild_id)) = (id_of(&channel["id"]), guild_id) {
                let _ = (channel_id, guild_id);
                if channel["encrypted"].as_bool() == Some(true) {
                    encrypted.insert(channel_id);
                }
            }
        }
    }
    if let (Some(id), Some(username)) = (id_of(&me["id"]), me["username"].as_str()) {
        names.insert(id, username.to_owned());
    }

    let account_id = me["id"].as_str().unwrap_or_default().to_owned();
    let (mls_state, mls_warning) =
        match mls::initialize(http, base, token, &account_id).await {
            Ok(state) => (state, None),
            Err(error) => (None, Some(error)),
        };

    let shared = Shared {
        base: base.to_owned(),
        token: token.to_owned(),
        http: http.clone(),
        names: Arc::new(names),
        encrypted: Arc::new(encrypted),
        last_seq: Arc::new(Mutex::new(HashMap::new())),
        seen: Arc::new(Mutex::new(HashSet::new())),
        mls: Arc::new(AsyncMutex::new(mls_state)),
    };

    let _ = events.send(Event::Authenticated(parse_user(&me))).await;
    let _ = events
        .send(Event::Gateway(GatewayEvent::State(ConnectionState::Connected)))
        .await;
    match DispatchEvent::parse("READY", ready) {
        Ok(dispatch) => {
            let _ = events
                .send(Event::Gateway(GatewayEvent::Dispatch(dispatch)))
                .await;
        }
        Err(error) => {
            return Err(format!("Local bootstrap could not be read: {error}"));
        }
    }

    if let Some(warning) = mls_warning {
        let _ = events.send(Event::Notice(warning)).await;
    }

    let socket = spawn_socket(shared.clone(), events);
    Ok((shared, socket))
}

fn id_of(value: &Value) -> Option<u64> {
    value.as_str()?.parse().ok()
}

fn user_json(id: u64, username: &str) -> Value {
    json!({
        "id": id.to_string(),
        "username": username,
        "discriminator": "0",
        "global_name": Value::Null,
        "avatar": Value::Null,
        "bot": false,
    })
}

fn parse_user(value: &Value) -> oxicord_model::User {
    let id = id_of(&value["id"]).unwrap_or_default();
    serde_json::from_value(user_json(id, value["username"].as_str().unwrap_or("local")))
        .expect("minimal user is valid")
}

fn ready_payload(bootstrap: &Value, me: &Value) -> Value {
    let my_id = id_of(&me["id"]).unwrap_or_default();
    let my_name = me["username"].as_str().unwrap_or("local");
    let mut guilds = Vec::new();
    let mut merged_members = Vec::new();
    let mut users = vec![user_json(my_id, my_name)];

    for guild in bootstrap["guilds"].as_array().into_iter().flatten() {
        let guild_id = guild["id"].as_str().unwrap_or_default().to_owned();
        let mut members = Vec::new();
        let mut own = Value::Null;
        for member in guild["members"].as_array().into_iter().flatten() {
            let id = id_of(&member["id"]).unwrap_or_default();
            let username = member["username"].as_str().unwrap_or("member");
            if id != my_id && !users.iter().any(|user| id_of(&user["id"]) == Some(id)) {
                users.push(user_json(id, username));
            }
            let entry = json!({
                "user": user_json(id, username),
                "roles": [],
                "joined_at": "2026-01-01T00:00:00.000000+00:00",
            });
            if id == my_id {
                own = entry.clone();
            }
            members.push(entry);
        }
        merged_members.push(json!([own]));

        let channels: Vec<Value> = guild["channels"]
            .as_array()
            .into_iter()
            .flatten()
            .enumerate()
            .map(|(position, channel)| {
                json!({
                    "id": channel["id"],
                    "type": 0,
                    "guild_id": guild_id,
                    "name": channel["name"],
                    "position": position,
                })
            })
            .collect();

        guilds.push(json!({
            "id": guild_id,
            "name": guild["name"],
            "owner_id": guild["owner_id"],
            "member_count": members.len(),
            "roles": [{
                "id": guild_id,
                "name": "@everyone",
                "permissions": "3072",
                "position": 0,
            }],
            "channels": channels,
            "members": members,
        }));
    }

    json!({
        "user": user_json(my_id, my_name),
        "session_id": format!("local-{my_id}"),
        "guilds": guilds,
        "private_channels": [],
        "users": users,
        "merged_members": merged_members,
        "relationships": [],
    })
}

fn spawn_socket(shared: Shared, events: Sender<Event>) -> JoinHandle<()> {
    tokio::spawn(async move {
        let mut attempt = 0u32;
        loop {
            match tokio_tungstenite::connect_async(shared.ws_url()).await {
                Ok((mut socket, _)) => {
                    attempt = 0;
                    let _ = events
                        .send(Event::Gateway(GatewayEvent::State(ConnectionState::Connected)))
                        .await;
                    sync_after(&shared, &events).await;
                    flush_outbox(&shared, &events).await;
                    while let Some(message) = socket.next().await {
                        match message {
                            Ok(tokio_tungstenite::tungstenite::Message::Text(text)) => {
                                if let Some(envelope) = parse_socket_envelope(&text) {
                                    emit_envelope(&shared, &events, envelope).await;
                                }
                            }
                            Ok(tokio_tungstenite::tungstenite::Message::Close(_)) => break,
                            Err(_) => break,
                            _ => {}
                        }
                    }
                }
                Err(_) => {}
            }
            attempt = attempt.saturating_add(1);
            let _ = events
                .send(Event::Gateway(GatewayEvent::State(ConnectionState::Reconnecting {
                    attempt,
                })))
                .await;
            let delay = 500u64.saturating_mul(1 << attempt.min(4)).min(8_000);
            tokio::time::sleep(Duration::from_millis(delay)).await;
        }
    })
}

fn parse_socket_envelope(text: &str) -> Option<Value> {
    let value: Value = serde_json::from_str(text).ok()?;
    if value["type"] != "message" {
        return None;
    }
    Some(value["envelope"].clone())
}

async fn sync_after(shared: &Shared, events: &Sender<Event>) {
    let pending: Vec<(u64, u64)> = shared
        .last_seq
        .lock()
        .unwrap()
        .iter()
        .map(|(channel, seq)| (*channel, *seq))
        .collect();
    for (channel, seq) in pending {
        let response = shared
            .http
            .get(format!(
                "{}/channels/{channel}/messages?after={seq}&limit=200",
                shared.base
            ))
            .bearer_auth(&shared.token)
            .send()
            .await;
        let Ok(response) = response else { continue };
        if !response.status().is_success() {
            continue;
        }
        let Ok(body) = response.json::<Value>().await else { continue };
        for envelope in body["messages"].as_array().into_iter().flatten() {
            emit_envelope(shared, events, envelope.clone()).await;
        }
    }
}

fn mark_seen(shared: &Shared, id: u64) -> bool {
    let mut seen = shared.seen.lock().unwrap();
    if !seen.insert(id) {
        return false;
    }
    if seen.len() > MAX_SEEN {
        let cutoff = id.saturating_sub(10_000);
        seen.retain(|seen_id| *seen_id >= cutoff);
    }
    true
}

fn note_seq(shared: &Shared, channel: u64, seq: u64) {
    shared.last_seq.lock().unwrap().insert(channel, seq);
}

async fn emit_envelope(shared: &Shared, events: &Sender<Event>, envelope: Value) {
    let Some(id) = id_of(&envelope["id"]) else { return };
    if !mark_seen(shared, id) {
        return;
    }
    if let (Some(channel), Some(seq)) = (id_of(&envelope["channel_id"]), id_of(&envelope["id"])) {
        note_seq(shared, channel, seq);
    }
    if let Some(message) = decode_envelope(shared, &envelope).await
        && let Ok(dispatch) = DispatchEvent::parse("MESSAGE_CREATE", message)
    {
        let _ = events
            .send(Event::Gateway(GatewayEvent::Dispatch(dispatch)))
            .await;
    }
}

fn decode_payload(payload: &Value) -> Option<Value> {
    let encoded = payload.as_str()?;
    let bytes = base64::engine::general_purpose::STANDARD.decode(encoded).ok()?;
    serde_json::from_slice(&bytes).ok()
}

/// Turns a stored envelope into a `MESSAGE_CREATE` value. Returns `None` for
/// MLS control messages, which are not part of the visible timeline.
async fn decode_envelope(shared: &Shared, envelope: &Value) -> Option<Value> {
    let channel = id_of(&envelope["channel_id"])?;
    let payload_text = envelope["payload"].as_str()?;
    let payload = decode_payload(&envelope["payload"])?;
    if !shared.encrypted.contains(&channel) {
        let content = payload["content"].as_str()?.to_owned();
        return Some(message_create(shared, envelope, content));
    }

    let id = envelope["id"].as_str()?;
    match payload["kind"].as_str() {
        Some("mls_welcome") | Some("mls_commit") => {
            let changed = {
                let mut guard = shared.mls.lock().await;
                let Some(mls) = guard.as_mut() else { return None };
                if mls.control_processed(channel, id, payload_text) {
                    return None;
                }
                let changed = mls.receive_control(channel, &payload).unwrap_or(false);
                mls.remember_control(channel, id, payload_text);
                let _ = mls.save();
                changed
            };
            if changed {
                let mut guard = shared.mls.lock().await;
                if let Some(mls) = guard.as_mut() {
                    let _ = mls
                        .publish_key_package(&shared.http, &shared.base)
                        .await;
                }
            }
            None
        }
        Some("mls") => {
            if payload["v"] != 1
                || payload["suite"].as_str().is_some_and(|suite| suite != mls::SUITE_ID)
            {
                return Some(message_create(
                    shared,
                    envelope,
                    "[Rejected an MLS payload with an unsupported suite]".into(),
                ));
            }
            let mut guard = shared.mls.lock().await;
            let Some(mls) = guard.as_mut() else {
                return Some(message_create(
                    shared,
                    envelope,
                    "[Encrypted message unavailable: this device has no MLS identity]".into(),
                ));
            };
            if let Some(text) = mls.cached_text(channel, id, payload_text) {
                return Some(message_create(shared, envelope, text));
            }
            let content = match mls.decrypt(
                channel,
                payload["ciphertext"].as_str().unwrap_or_default(),
            ) {
                Ok(mls::Decoded::Text(text)) => {
                    mls.remember_text(channel, id, payload_text, &text);
                    let _ = mls.save();
                    text
                }
                Ok(mls::Decoded::Control) => return None,
                Err(_) => "[Encrypted message unavailable on this device]".into(),
            };
            Some(message_create(shared, envelope, content))
        }
        Some("text") => Some(message_create(
            shared,
            envelope,
            "[Rejected unencrypted payload in an encrypted channel]".into(),
        )),
        _ => None,
    }
}

fn message_create(shared: &Shared, envelope: &Value, content: String) -> Value {
    let author_id = id_of(&envelope["author_id"]).unwrap_or_default();
    let created_at = envelope["created_at"].as_i64().unwrap_or_default();
    let timestamp = Utc
        .timestamp_millis_opt(created_at)
        .single()
        .unwrap_or_default()
        .to_rfc3339_opts(SecondsFormat::Micros, true);
    json!({
        "id": envelope["id"],
        "channel_id": envelope["channel_id"],
        "guild_id": envelope["guild_id"],
        "author": user_json(author_id, shared.names.get(&author_id).map(String::as_str).unwrap_or("member")),
        "content": content,
        "timestamp": timestamp,
        "nonce": envelope["nonce"],
        "mention_everyone": false,
        "mentions": [],
        "mention_roles": [],
        "attachments": [],
        "embeds": [],
        "reactions": [],
        "pinned": false,
        "type": 0,
    })
}

fn nonce() -> String {
    let mut bytes = [0u8; 12];
    getrandom::fill(&mut bytes).expect("operating system randomness");
    use std::fmt::Write;
    let mut hex = String::with_capacity(24);
    for byte in bytes {
        let _ = write!(hex, "{byte:02x}");
    }
    hex
}

async fn send_message(
    http: &reqwest::Client,
    session: &Session,
    channel: Snowflake,
    content: String,
    events: &Sender<Event>,
) {
    if content.trim().is_empty() {
        return;
    }
    if session.shared.encrypted.contains(&channel.0) {
        send_encrypted(session, channel, content, events).await;
        return;
    }
    let payload = json!({"v": 1, "kind": "text", "content": content});
    match post_payload(http, &session.shared, channel.0, payload).await {
        Ok(message) => emit_envelope(&session.shared, events, message).await,
        Err(error) => {
            let _ = events
                .send(Event::Notice(format!("The local server refused the message: {error}")))
                .await;
        }
    }
}

async fn post_payload(
    http: &reqwest::Client,
    shared: &Shared,
    channel: u64,
    payload: Value,
) -> Result<Value, String> {
    let encoded = base64::engine::general_purpose::STANDARD.encode(payload.to_string());
    let response = http
        .post(format!("{}/channels/{channel}/messages", shared.base))
        .bearer_auth(&shared.token)
        .json(&json!({"nonce": nonce(), "payload": encoded}))
        .send()
        .await
        .map_err(|error| format!("{error}"))?;
    if !response.status().is_success() {
        let status = response.status();
        let body = response.text().await.unwrap_or_default();
        return Err(format!("{status}: {body}"));
    }
    let body: Value = response.json().await.map_err(|error| error.to_string())?;
    Ok(body["message"].clone())
}

async fn send_encrypted(
    session: &Session,
    channel: Snowflake,
    content: String,
    events: &Sender<Event>,
) {
    let shared = &session.shared;
    flush_outbox(shared, events).await;

    let (identity, has_group) = {
        let guard = shared.mls.lock().await;
        let Some(mls) = guard.as_ref() else {
            let _ = events
                .send(Event::Notice(
                    "Encrypted channels need an MLS device. Set OXICORD_MLS_VAULT and OXICORD_MLS_PASSPHRASE."
                        .into(),
                ))
                .await;
            return;
        };
        (mls.identity.clone(), mls.has_group(channel.0))
    };

    if !has_group {
        let claim = shared
            .http
            .post(format!(
                "{}/channels/{}/mls/claim",
                shared.base, channel.0
            ))
            .bearer_auth(&shared.token)
            .json(&json!({ "credential": identity }))
            .send()
            .await;
        let owner = match claim {
            Ok(response) if response.status().is_success() => response
                .json::<Value>()
                .await
                .ok()
                .and_then(|body| body["owner"].as_str().map(str::to_owned)),
            _ => None,
        };
        if owner.as_deref() != Some(identity.as_str()) {
            let _ = events
                .send(Event::Notice(
                    "Another device is establishing encryption for this channel. Retry after its welcome arrives."
                        .into(),
                ))
                .await;
            return;
        }
    }

    let mut guard = shared.mls.lock().await;
    let Some(mls) = guard.as_mut() else { return };

    let devices = match shared
        .http
        .get(format!("{}/channels/{}/devices", shared.base, channel.0))
        .bearer_auth(&shared.token)
        .send()
        .await
    {
        Ok(response) if response.status().is_success() => {
            response.json::<Value>().await.unwrap_or(Value::Null)
        }
        _ => {
            let _ = events
                .send(Event::Notice(
                    "Could not verify the encrypted group's devices; nothing was sent.".into(),
                ))
                .await;
            return;
        }
    };
    let members = mls.member_identities(channel.0).unwrap_or_default();
    let mut authorized = Vec::new();
    let mut additions = Vec::new();
    for device in devices.as_array().into_iter().flatten() {
        let Some(credential) = device["credential"].as_str() else { continue };
        let Some(device_id) = device["id"].as_str() else { continue };
        authorized.push(credential.to_owned());
        if credential == identity || members.iter().any(|member| member == credential) {
            continue;
        }
        let reserved = shared
            .http
            .post(format!(
                "{}/channels/{}/devices/{}/key-package/reserve",
                shared.base, channel.0, device_id
            ))
            .bearer_auth(&shared.token)
            .send()
            .await;
        let Ok(response) = reserved else {
            let _ = events
                .send(Event::Notice(
                    "Could not reserve a device KeyPackage; nothing was sent.".into(),
                ))
                .await;
            return;
        };
        if !response.status().is_success() {
            let _ = events
                .send(Event::Notice(
                    "A device KeyPackage is already reserved for another channel; retry after it rotates."
                        .into(),
                ))
                .await;
            return;
        }
        let Ok(body) = response.json::<Value>().await else { return };
        let Some(encoded) = body["key_package"].as_str() else { return };
        let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(encoded) else {
            continue;
        };
        additions.push((credential.to_owned(), bytes));
    }
    let controls = match mls.sync_group_with(channel.0, &authorized, &additions) {
        Ok(payloads) => payloads,
        Err(error) => {
            let _ = events
                .send(Event::Notice(format!(
                    "Could not update the encrypted group; nothing was sent: {error}"
                )))
                .await;
            return;
        }
    };

    let group = String::from_utf8_lossy(&mls::MlsState::group_id(channel.0)).into_owned();
    let ciphertext = match mls.encrypt(channel.0, &content) {
        Ok(ciphertext) => ciphertext,
        Err(error) => {
            let _ = events
                .send(Event::Notice(format!(
                    "Could not encrypt this message; it was not sent: {error}"
                )))
                .await;
            return;
        }
    };
    drop(guard);

    let mut queued: Vec<(Value, Option<String>)> =
        controls.into_iter().map(|control| (control, None)).collect();
    queued.push((
        json!({
            "v": 1,
            "kind": "mls",
            "group": group,
            "suite": mls::SUITE_ID,
            "ciphertext": ciphertext,
        }),
        Some(content),
    ));
    {
        let mut guard = shared.mls.lock().await;
        let Some(mls) = guard.as_mut() else { return };
        if let Err(error) = mls.enqueue_many(channel.0, queued) {
            let _ = events
                .send(Event::Notice(format!(
                    "Could not persist the encrypted message; nothing was sent: {error}"
                )))
                .await;
            return;
        }
    }
    flush_outbox(shared, events).await;
}

/// Sends queued ciphertext in order. The queue is persisted before the first
/// POST, so a crash or a failed request retries the same nonce instead of
/// losing the message or consuming another key.
async fn flush_outbox(shared: &Shared, events: &Sender<Event>) {
    loop {
        let next = {
            let guard = shared.mls.lock().await;
            guard.as_ref().and_then(|mls| mls.queued())
        };
        let Some(item) = next else { break };
        let Ok(payload) = serde_json::from_str::<Value>(&item.payload) else {
            let mut guard = shared.mls.lock().await;
            if let Some(mls) = guard.as_mut() {
                let _ = mls.remove_queued();
            }
            continue;
        };
        match post_payload(&shared.http, shared, item.channel, payload).await {
            Ok(message) => {
                {
                    let mut guard = shared.mls.lock().await;
                    if let Some(mls) = guard.as_mut() {
                        if let Some(text) = &item.plaintext {
                            let id = message["id"].as_str().unwrap_or_default();
                            let payload_text = message["payload"].as_str().unwrap_or_default();
                            mls.remember_text(item.channel, id, payload_text, text);
                        }
                        if let Err(error) = mls.remove_queued() {
                            let _ = events
                                .send(Event::Notice(format!(
                                    "Could not update the encrypted outbox: {error}"
                                )))
                                .await;
                        }
                    }
                }
                if item.plaintext.is_some() {
                    emit_envelope(shared, events, message).await;
                }
            }
            Err(error) => {
                let _ = events
                    .send(Event::Notice(format!(
                        "Encrypted messages are queued and will retry: {error}"
                    )))
                    .await;
                break;
            }
        }
    }
}

async fn load_history(
    http: &reqwest::Client,
    session: &Session,
    channel: Snowflake,
    before: Option<Snowflake>,
    events: &Sender<Event>,
) {
    let mut url = format!(
        "{}/channels/{}/messages?limit={PAGE}",
        session.shared.base, channel.0
    );
    if let Some(before) = before {
        url.push_str(&format!("&before={}", before.0));
    }
    let result = match http
        .get(url)
        .bearer_auth(&session.shared.token)
        .send()
        .await
    {
        Ok(response) if response.status().is_success() => match response.json::<Value>().await {
            Ok(body) => {
                let mut parsed = Vec::new();
                for envelope in body["messages"].as_array().into_iter().flatten() {
                    let Some(id) = id_of(&envelope["id"]) else { continue };
                    if !mark_seen(&session.shared, id) {
                        continue;
                    }
                    if let Some(channel_id) = id_of(&envelope["channel_id"]) {
                        note_seq(&session.shared, channel_id, id);
                    }
                    if let Some(message) = decode_envelope(&session.shared, envelope).await
                        && let Ok(message) =
                            serde_json::from_value::<oxicord_model::Message>(message)
                    {
                        parsed.push(message);
                    }
                }
                // The native store expects newest first.
                parsed.reverse();
                let _ = events
                    .send(Event::History {
                        channel,
                        result: Ok(parsed),
                        requested: PAGE as usize,
                    })
                    .await;
                return;
            }
            Err(error) => format!("Invalid history response: {error}"),
        },
        Ok(response) => format!("History request failed: {}", response.status()),
        Err(error) => format!("Cannot reach the local server: {error}"),
    };
    let _ = events
        .send(Event::History { channel, result: Err(result), requested: PAGE as usize })
        .await;
}
