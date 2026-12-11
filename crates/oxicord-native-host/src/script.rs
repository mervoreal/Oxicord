//! Deterministic executor for offline integration tests.
//!
//! It consumes the same `Command` values as `oxicord-session-executor` and
//! emits the same `Event` values, but answers from a JSON Lines fixture. No
//! socket, token or credential store is touched. This lets the native host and
//! Svelte UI exercise the real command/event boundary end to end.

use std::{
    collections::HashMap,
    fs,
    path::Path,
    thread,
};

use async_channel::{Receiver, Sender};
use oxicord_client_core::{Command, Event};
use oxicord_gateway::GatewayEvent;
use oxicord_model::{
    Emoji, Snowflake, User,
    gateway::DispatchEvent,
};
use serde_json::{Value, json};

pub struct Script {
    ready: Option<DispatchEvent>,
    user: Option<User>,
    history: HashMap<Snowflake, Vec<oxicord_model::Message>>,
    live_messages: Vec<oxicord_model::Message>,
    guild: Option<Snowflake>,
}

impl Script {
    pub fn load(path: impl AsRef<Path>) -> Result<Self, String> {
        let text = fs::read_to_string(path.as_ref()).map_err(|error| error.to_string())?;
        let mut script = Self {
            ready: None,
            user: None,
            history: HashMap::new(),
            live_messages: Vec::new(),
            guild: None,
        };
        for (index, line) in text.lines().enumerate() {
            if line.trim().is_empty() {
                continue;
            }
            let record: Value = serde_json::from_str(line)
                .map_err(|error| format!("fixture line {}: {error}", index + 1))?;
            let event = record["event"].as_str().unwrap_or_default();
            let data = record["data"].clone();
            if event == "HISTORY" {
                let channel: Snowflake = data["channelId"]
                    .as_str()
                    .and_then(|value| value.parse().ok())
                    .ok_or_else(|| format!("fixture line {}: bad channelId", index + 1))?;
                let messages: Vec<oxicord_model::Message> = serde_json::from_value(
                    data["messages"].clone(),
                )
                .map_err(|error| format!("fixture line {}: {error}", index + 1))?;
                script.history.insert(channel, messages);
                continue;
            }
            if event == "MESSAGE_CREATE" {
                match serde_json::from_value(data.clone()) {
                    Ok(message) => script.live_messages.push(message),
                    Err(error) => eprintln!("script message line {}: {error}", index + 1),
                }
                continue;
            }
            let dispatch = DispatchEvent::parse(event, data.clone())
                .map_err(|error| format!("fixture line {}: {error}", index + 1))?;
            if event == "READY" {
                if let Some(user) = data.get("user") {
                    script.user = serde_json::from_value(user.clone()).ok();
                }
                script.ready = Some(dispatch);
            }
        }
        Ok(script)
    }

    pub fn spawn(
        self,
        commands: Receiver<Command>,
        events: Sender<Event>,
    ) -> thread::JoinHandle<()> {
        thread::Builder::new()
            .name("scripted-executor".into())
            .spawn(move || {
                let mut guild = self.guild;
                while let Ok(command) = commands.recv_blocking() {
                    match command {
                        Command::Login(_) => {
                            if let Some(user) = self.user.clone() {
                                let _ = events.try_send(Event::Authenticated(user));
                            }
                            if let Some(ready) = self.ready.clone() {
                                for guild_entry in ready_guilds(&ready) {
                                    guild = Some(guild_entry);
                                    break;
                                }
                                let _ = events.try_send(Event::Gateway(GatewayEvent::Dispatch(ready)));
                                for message in self.live_messages.iter().cloned() {
                                    let _ = events.try_send(Event::Gateway(GatewayEvent::Dispatch(
                                        DispatchEvent::MessageCreate(Box::new(message)),
                                    )));
                                }
                                let reconnect = events.clone();
                                std::thread::spawn(move || {
                                    std::thread::sleep(std::time::Duration::from_millis(1500));
                                    let _ = reconnect.try_send(Event::Gateway(GatewayEvent::State(
                                        oxicord_gateway::ConnectionState::Reconnecting { attempt: 1 },
                                    )));
                                    std::thread::sleep(std::time::Duration::from_millis(4000));
                                    let _ = reconnect.try_send(Event::Gateway(GatewayEvent::State(
                                        oxicord_gateway::ConnectionState::Connected,
                                    )));
                                });
                            }
                        }
                        Command::Logout => {
                            let _ = events.try_send(Event::LoggedOut);
                        }
                        Command::LoadHistory { channel, before } => {
                            let mut all = self.history.get(&channel).cloned().unwrap_or_default();
                            all.sort_by_key(|message| message.id);
                            let end = before
                                .and_then(|before| all.iter().position(|message| message.id >= before))
                                .unwrap_or(all.len());
                            let start = end.saturating_sub(50);
                            let messages = all[start..end].to_vec();
                            let _ = events.try_send(Event::History {
                                channel,
                                result: Ok(messages),
                                requested: 50,
                            });
                        }
                        Command::SendMessage { channel, guild: command_guild, content, reply_to, .. } => {
                            if let Some(user) = self.user.clone() {
                                let guild_id = command_guild.or(guild);
                                let value = json!({
                                    "id": Snowflake::nonce().to_string(),
                                    "channel_id": channel.to_string(),
                                    "guild_id": guild_id.map(|guild| guild.to_string()),
                                    "message_reference": reply_to.map(|id| json!({
                                        "message_id": id.to_string(),
                                        "channel_id": channel.to_string(),
                                        "guild_id": guild_id.map(|guild| guild.to_string()),
                                    })),
                                    "author": {
                                        "id": user.id.to_string(),
                                        "username": user.username,
                                        "global_name": user.global_name,
                                        "avatar": user.avatar,
                                        "bot": user.bot,
                                    },
                                    "content": content,
                                    "timestamp": chrono::Utc::now().to_rfc3339(),
                                });
                                if let Ok(message) = serde_json::from_value(value) {
                                    let _ = events.try_send(Event::Gateway(GatewayEvent::Dispatch(
                                        DispatchEvent::MessageCreate(Box::new(message)),
                                    )));
                                }
                            }
                        }
                        Command::EditMessage { channel, message, content } => {
                            let value = json!({
                                "id": message.to_string(),
                                "channel_id": channel.to_string(),
                                "guild_id": guild.map(|guild| guild.to_string()),
                                "content": content,
                                "edited_timestamp": chrono::Utc::now().to_rfc3339(),
                            });
                            if let Ok(update) = serde_json::from_value(value) {
                                let _ = events.try_send(Event::Gateway(GatewayEvent::Dispatch(
                                    DispatchEvent::MessageUpdate(Box::new(update)),
                                )));
                            }
                        }
                        Command::DeleteMessage { channel, message } => {
                            let delete = oxicord_model::gateway::MessageDelete {
                                id: message,
                                channel_id: channel,
                                guild_id: guild,
                            };
                            let _ = events.try_send(Event::Gateway(GatewayEvent::Dispatch(
                                DispatchEvent::MessageDelete(delete),
                            )));
                        }
                        Command::React { channel, message, emoji, .. } => {
                            if let Some(user) = self.user.clone() {
                                let event = oxicord_model::gateway::ReactionEvent {
                                    user_id: user.id,
                                    channel_id: channel,
                                    message_id: message,
                                    guild_id: guild,
                                    emoji: Emoji { id: None, name: emoji.name, animated: false },
                                };
                                let _ = events.try_send(Event::Gateway(GatewayEvent::Dispatch(
                                    DispatchEvent::ReactionAdd(event),
                                )));
                            }
                        }
                        _ => {}
                    }
                }
            })
            .expect("failed to spawn scripted executor")
    }
}

fn ready_guilds(event: &DispatchEvent) -> Vec<Snowflake> {
    match event {
        DispatchEvent::Ready(ready) => ready.guilds.iter().map(|guild| guild.id).collect(),
        _ => Vec::new(),
    }
}
