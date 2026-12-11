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
use tokio::task::JoinHandle;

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
    names: Arc<HashMap<u64, String>>,
    last_seq: Arc<Mutex<HashMap<u64, u64>>>,
    seen: Arc<Mutex<HashSet<u64>>>,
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
    for guild in bootstrap["guilds"].as_array().into_iter().flatten() {
        for member in guild["members"].as_array().into_iter().flatten() {
            if let (Some(id), Some(username)) = (id_of(&member["id"]), member["username"].as_str())
            {
                names.insert(id, username.to_owned());
            }
        }
    }
    if let (Some(id), Some(username)) = (id_of(&me["id"]), me["username"].as_str()) {
        names.insert(id, username.to_owned());
    }

    let shared = Shared {
        base: base.to_owned(),
        token: token.to_owned(),
        names: Arc::new(names),
        last_seq: Arc::new(Mutex::new(HashMap::new())),
        seen: Arc::new(Mutex::new(HashSet::new())),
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
    let http = reqwest::Client::new();
    for (channel, seq) in pending {
        let response = http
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

async fn emit_envelope(shared: &Shared, events: &Sender<Event>, envelope: Value) {
    let Some(id) = id_of(&envelope["id"]) else { return };
    {
        let mut seen = shared.seen.lock().unwrap();
        if !seen.insert(id) {
            return;
        }
        if seen.len() > MAX_SEEN {
            // Keep the newest window; older ids are behind any sync cursor.
            let cutoff = id.saturating_sub(10_000);
            seen.retain(|seen_id| *seen_id >= cutoff);
        }
    }
    if let (Some(channel), Some(seq)) = (id_of(&envelope["channel_id"]), id_of(&envelope["id"])) {
        shared.last_seq.lock().unwrap().insert(channel, seq);
    }
    let message = message_create(shared, &envelope);
    if let Ok(dispatch) = DispatchEvent::parse("MESSAGE_CREATE", message) {
        let _ = events
            .send(Event::Gateway(GatewayEvent::Dispatch(dispatch)))
            .await;
    }
}

fn message_create(shared: &Shared, envelope: &Value) -> Value {
    let author_id = id_of(&envelope["author_id"]).unwrap_or_default();
    let created_at = envelope["created_at"].as_i64().unwrap_or_default();
    let timestamp = Utc
        .timestamp_millis_opt(created_at)
        .single()
        .unwrap_or_default()
        .to_rfc3339_opts(SecondsFormat::Micros, true);
    let content = decode_content(&envelope["payload"]);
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

fn decode_content(payload: &Value) -> String {
    let Some(encoded) = payload.as_str() else {
        return "[unsupported payload]".into();
    };
    let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(encoded) else {
        return "[unsupported payload]".into();
    };
    let Ok(value) = serde_json::from_slice::<Value>(&bytes) else {
        return "[unsupported payload]".into();
    };
    value["content"]
        .as_str()
        .map(str::to_owned)
        .unwrap_or_else(|| "[unsupported payload]".into())
}

fn text_payload(content: &str) -> String {
    base64::engine::general_purpose::STANDARD
        .encode(json!({"v": 1, "kind": "text", "content": content}).to_string())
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
    let response = http
        .post(format!("{}/channels/{}/messages", session.shared.base, channel.0))
        .bearer_auth(&session.shared.token)
        .json(&json!({"nonce": nonce(), "payload": text_payload(&content)}))
        .send()
        .await;
    match response {
        Ok(response) if response.status().is_success() => {
            if let Ok(body) = response.json::<Value>().await {
                emit_envelope(&session.shared, events, body["message"].clone()).await;
            }
        }
        Ok(response) => {
            let status = response.status();
            let body = response.text().await.unwrap_or_default();
            let _ = events
                .send(Event::Notice(format!(
                    "The local server refused the message ({status}): {body}"
                )))
                .await;
        }
        Err(error) => {
            let _ = events
                .send(Event::Notice(format!("Could not reach the local server: {error}")))
                .await;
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
                let mut messages: Vec<Value> = body["messages"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|envelope| message_create(&session.shared, envelope))
                    .collect();
                // The native store expects newest first.
                messages.reverse();
                let mut parsed = Vec::with_capacity(messages.len());
                for message in &messages {
                    match serde_json::from_value::<oxicord_model::Message>(message.clone()) {
                        Ok(message) => parsed.push(message),
                        Err(_) => {}
                    }
                }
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
