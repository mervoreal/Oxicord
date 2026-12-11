//! Serialized host around the existing session executor.
//!
//! The executor remains the only owner of networking, credentials, voice and
//! gateway state. This crate translates its command and event values to JSON
//! lines for the native frontend and applies gateway events to a `Store`.
//!
//! Live sign-in is refused unless the process is started with `--live`.

pub mod script;

use std::{
    collections::HashSet,
    fs,
    path::PathBuf,
};

use async_channel::Sender;
use oxicord_client_core::{Command, Event, Settings};
use oxicord_engine::view::{self, Phase, Snapshot};
use oxicord_gateway::GatewayEvent;
use oxicord_model::{Snowflake, gateway::DispatchEvent};
use oxicord_store::Store;
use serde::{Deserialize, Serialize};

pub const PROTOCOL: u8 = 1;

#[derive(Debug, Deserialize)]
pub struct Request {
    #[serde(default)]
    pub id: Option<u64>,
    pub command: String,
    #[serde(default, rename = "guildId")]
    pub guild_id: Option<Option<String>>,
    #[serde(default, rename = "channelId")]
    pub channel_id: Option<String>,
    #[serde(default)]
    pub token: Option<String>,
    #[serde(default)]
    pub content: Option<String>,
    #[serde(default, rename = "replyTo")]
    pub reply_to: Option<String>,
    #[serde(default, rename = "messageId")]
    pub message_id: Option<String>,
    #[serde(default)]
    pub emoji: Option<String>,
    #[serde(default)]
    pub settings: Option<Settings>,
}

#[derive(Debug, Serialize)]
pub struct Response {
    pub id: Option<u64>,
    pub protocol: u8,
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub snapshot: Option<Snapshot>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub revision: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<ProtocolError>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub closing: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub settings: Option<Settings>,
}

#[derive(Debug, Serialize)]
pub struct ProtocolError {
    pub code: &'static str,
    pub message: String,
}

#[derive(Debug, Serialize)]
#[serde(tag = "event", rename_all = "camelCase")]
pub enum Push {
    Snapshot { protocol: u8, revision: u64, snapshot: Snapshot },
    Notice { protocol: u8, message: String },
}

fn load_settings(path: &std::path::Path) -> Option<Settings> {
    let text = fs::read_to_string(path).ok()?;
    if text.len() > 64 * 1024 {
        return None;
    }
    serde_json::from_str(&text).ok()
}

fn settings_path() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("OXICORD_CONFIG_DIR") {
        return Some(PathBuf::from(dir).join("settings.json"));
    }
    if let Some(dir) = std::env::var_os("XDG_CONFIG_HOME") {
        return Some(PathBuf::from(dir).join("oxicord-native").join("settings.json"));
    }
    if let Some(dir) = std::env::var_os("APPDATA").or_else(|| std::env::var_os("HOME")) {
        return Some(PathBuf::from(dir).join(".config").join("oxicord-native").join("settings.json"));
    }
    None
}

fn parse_id(value: Option<&str>) -> Option<Snowflake> {
    value?.parse().ok()
}

pub struct Host {
    store: Store,
    selected: Option<Snowflake>,
    selected_guild: Option<Snowflake>,
    loading: HashSet<Snowflake>,
    pending_history: HashSet<Snowflake>,
    phase: Phase,
    connection: String,
    error: Option<String>,
    live_enabled: bool,
    commands: Sender<Command>,
    revision: u64,
    notice: Option<String>,
    settings: Settings,
    settings_path: Option<PathBuf>,
}

impl Host {
    pub fn new(commands: Sender<Command>, live_enabled: bool) -> Self {
        Self::from_store(commands, live_enabled, Store::new(), Phase::LoggedOut, "logged_out")
    }

    /// A host backed by an already loaded offline fixture.
    pub fn from_fixture(commands: Sender<Command>, store: Store) -> Self {
        Self::from_store(commands, false, store, Phase::Ready, "fixture")
    }

    fn from_store(
        commands: Sender<Command>,
        live_enabled: bool,
        store: Store,
        phase: Phase,
        connection: &str,
    ) -> Self {
        Self {
            store,
            selected: None,
            selected_guild: None,
            loading: HashSet::new(),
            pending_history: HashSet::new(),
            phase,
            connection: connection.into(),
            error: None,
            live_enabled,
            commands,
            revision: 1,
            notice: None,
            settings: settings_path()
                .as_deref()
                .and_then(load_settings)
                .unwrap_or_default(),
            settings_path: settings_path(),
        }
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn snapshot(&self) -> Snapshot {
        view::snapshot(
            &self.store,
            self.phase,
            self.connection.clone(),
            self.error.clone(),
            self.selected,
            self.selected_guild,
            &self.loading,
        )
    }

    pub fn take_notice(&mut self) -> Option<String> {
        self.notice.take()
    }

    fn touch(&mut self) {
        self.revision = self.revision.saturating_add(1);
    }

    fn reply(&mut self, id: Option<u64>) -> Response {
        Response {
            id,
            protocol: PROTOCOL,
            ok: true,
            snapshot: Some(self.snapshot()),
            revision: Some(self.revision),
            error: None,
            closing: None,
            settings: None,
        }
    }

    fn fail(&self, id: Option<u64>, code: &'static str, message: impl Into<String>) -> Response {
        Response {
            id,
            protocol: PROTOCOL,
            ok: false,
            snapshot: None,
            revision: Some(self.revision),
            error: Some(ProtocolError { code, message: message.into() }),
            closing: None,
            settings: None,
        }
    }

    pub fn handle(&mut self, request: Request) -> Response {
        let id = request.id;
        match request.command.as_str() {
            "snapshot" => self.reply(id),
            "getSettings" => {
                let mut response = self.reply(id);
                response.settings = Some(self.settings.clone());
                response
            }
            "saveSettings" => {
                let Some(settings) = request.settings else {
                    return self.fail(id, "missingField", "saveSettings needs settings.");
                };
                if let Some(path) = &self.settings_path {
                    if let Some(parent) = path.parent()
                        && fs::create_dir_all(parent).is_err()
                    {
                        return self.fail(id, "settingsWrite", "Could not create the settings directory.");
                    }
                    let temporary = path.with_extension("json.tmp");
                    if let Err(error) = fs::write(&temporary, serde_json::to_vec_pretty(&settings).unwrap_or_default())
                        .and_then(|()| fs::rename(&temporary, path))
                    {
                        return self.fail(id, "settingsWrite", format!("Could not save settings: {error}"));
                    }
                }
                self.settings = settings;
                let mut response = self.reply(id);
                response.settings = Some(self.settings.clone());
                response
            }
            "quit" => {
                self.touch();
                let mut response = self.reply(id);
                response.closing = Some(true);
                response
            }
            "login" => {
                if !self.live_enabled {
                    return self.fail(id, "liveDisabled", "Live sign-in is not enabled for this host.");
                }
                let Some(token) = request.token.filter(|token| !token.trim().is_empty()) else {
                    return self.fail(id, "missingField", "login needs a token.");
                };
                self.reset();
                self.phase = Phase::Connecting;
                self.connection = "connecting".into();
                self.error = None;
                let _ = self.commands.try_send(Command::Login(token));
                self.touch();
                self.reply(id)
            }
            "logout" => {
                self.reset();
                let _ = self.commands.try_send(Command::Logout);
                self.touch();
                self.reply(id)
            }
            "selectGuild" => {
                let guild = match request.guild_id {
                    Some(Some(value)) => match value.parse::<Snowflake>() {
                        Ok(id) => Some(id),
                        Err(_) => return self.fail(id, "invalidRequest", "guildId is not a snowflake."),
                    },
                    Some(None) => None,
                    None => None,
                };
                if guild.is_some_and(|id| self.store.guild(id).is_none()) {
                    return self.fail(id, "unknownGuild", "That server is not in this session.");
                }
                self.selected_guild = guild;
                self.selected = None;
                self.touch();
                self.reply(id)
            }
            "selectChannel" => {
                let Some(value) = request.channel_id else {
                    return self.fail(id, "missingField", "selectChannel needs a channelId.");
                };
                let Ok(channel) = value.parse::<Snowflake>() else {
                    return self.fail(id, "invalidRequest", "channelId is not a snowflake.");
                };
                let Some(open) = self.store.channel(channel) else {
                    return self.fail(id, "unknownChannel", "That channel is not in this session.");
                };
                if !open.kind.has_messages() {
                    return self.fail(id, "unsupportedChannel", "That channel has no message timeline.");
                }
                self.selected = Some(channel);
                self.selected_guild = open.guild_id;
                self.store.open_channel(channel);
                if self.live_enabled && self.is_live() && self.store.timeline(channel).is_some_and(|t| t.messages().is_empty()) {
                    self.request_history(channel, None);
                }
                self.touch();
                self.reply(id)
            }
            "loadOlder" => {
                if !self.is_live() {
                    return self.fail(id, "offline", "History paging needs a live session.");
                }
                let Some(channel) = self.selected else {
                    return self.fail(id, "noChannel", "No channel is open.");
                };
                if self.loading.contains(&channel) {
                    return self.fail(id, "busy", "A history page is already loading.");
                }
                let Some(before) = self.store.timeline(channel).and_then(|t| t.oldest_id()) else {
                    return self.reply(id);
                };
                self.request_history(channel, Some(before));
                self.touch();
                self.reply(id)
            }
            "editMessage" => {
                if !self.is_live() {
                    return self.fail(id, "offline", "Editing needs a live session.");
                }
                let Some(channel) = self.channel_for(request.channel_id.as_deref()) else {
                    return self.fail(id, "noChannel", "No channel is open.");
                };
                let Some(message) = parse_id(request.message_id.as_deref()) else {
                    return self.fail(id, "invalidRequest", "editMessage needs a messageId.");
                };
                if !self.own_message(channel, message) {
                    return self.fail(id, "forbidden", "You can only edit your own messages in this channel.");
                }
                let Some(content) = request.content else {
                    return self.fail(id, "missingField", "editMessage needs content.");
                };
                if content.trim().is_empty() {
                    return self.fail(id, "emptyMessage", "The message is empty.");
                }
                if content.encode_utf16().count() > 2000 {
                    return self.fail(id, "messageTooLong", "Discord messages are limited to 2000 characters.");
                }
                if self.live_enabled {
                    let _ = self.commands.try_send(Command::EditMessage { channel, message, content });
                } else if let Some(open) = self.store.channel(channel) {
                    let value = serde_json::json!({
                        "id": message.to_string(),
                        "channel_id": channel.to_string(),
                        "guild_id": open.guild_id.map(|guild| guild.to_string()),
                        "content": content,
                        "edited_timestamp": chrono::Utc::now().to_rfc3339(),
                    });
                    if let Ok(update) = serde_json::from_value(value) {
                        self.store.apply(DispatchEvent::MessageUpdate(Box::new(update)));
                    }
                }
                self.touch();
                self.reply(id)
            }
            "deleteMessage" => {
                if !self.is_live() {
                    return self.fail(id, "offline", "Deletion needs a live session.");
                }
                let Some(channel) = self.channel_for(request.channel_id.as_deref()) else {
                    return self.fail(id, "noChannel", "No channel is open.");
                };
                let Some(message) = parse_id(request.message_id.as_deref()) else {
                    return self.fail(id, "invalidRequest", "deleteMessage needs a messageId.");
                };
                if !self.own_message(channel, message) {
                    return self.fail(id, "forbidden", "You can only delete your own messages in this channel.");
                }
                if self.live_enabled {
                    let _ = self.commands.try_send(Command::DeleteMessage { channel, message });
                } else {
                    let delete = oxicord_model::gateway::MessageDelete {
                        id: message,
                        channel_id: channel,
                        guild_id: self.store.channel(channel).and_then(|open| open.guild_id),
                    };
                    self.store.apply(DispatchEvent::MessageDelete(delete));
                }
                self.touch();
                self.reply(id)
            }
            "react" => {
                if !self.is_live() {
                    return self.fail(id, "offline", "Reactions need a live session.");
                }
                let Some(channel) = self.channel_for(request.channel_id.as_deref()) else {
                    return self.fail(id, "noChannel", "No channel is open.");
                };
                let Some(message) = parse_id(request.message_id.as_deref()) else {
                    return self.fail(id, "invalidRequest", "react needs a messageId.");
                };
                if self.store.timeline(channel).and_then(|timeline| timeline.get(message)).is_none() {
                    return self.fail(id, "unknownMessage", "That message is not in this channel.");
                }
                let Some(name) = request.emoji else {
                    return self.fail(id, "missingField", "react needs an emoji.");
                };
                let emoji = oxicord_model::Emoji { id: None, name: Some(name.clone()), animated: false };
                if self.live_enabled {
                    let _ = self.commands.try_send(Command::React { channel, message, emoji, add: true });
                } else if let Some(user) = self.store.me().map(|user| user.id) {
                    let event = oxicord_model::gateway::ReactionEvent {
                        user_id: user,
                        channel_id: channel,
                        message_id: message,
                        guild_id: self.store.channel(channel).and_then(|open| open.guild_id),
                        emoji,
                    };
                    self.store.apply(DispatchEvent::ReactionAdd(event));
                }
                self.touch();
                self.reply(id)
            }
            "sendMessage" => {
                if !self.is_live() {
                    return self.fail(id, "offline", "Sending needs a live session.");
                }
                let channel = match request
                    .channel_id
                    .as_deref()
                    .and_then(|value| value.parse::<Snowflake>().ok())
                    .or(self.selected)
                {
                    Some(channel) => channel,
                    None => return self.fail(id, "noChannel", "No channel is open."),
                };
                let Some(open) = self.store.channel(channel) else {
                    return self.fail(id, "unknownChannel", "That channel is not in this session.");
                };
                let Some(content) = request.content else {
                    return self.fail(id, "missingField", "sendMessage needs content.");
                };
                if content.trim().is_empty() {
                    return self.fail(id, "emptyMessage", "The message is empty.");
                }
                if content.encode_utf16().count() > 2000 {
                    return self.fail(id, "messageTooLong", "Discord messages are limited to 2000 characters.");
                }
                let reply_to = match request.reply_to {
                    Some(value) => match value.parse::<Snowflake>() {
                        Ok(id) => Some(id),
                        Err(_) => return self.fail(id, "invalidRequest", "replyTo is not a snowflake."),
                    },
                    None => None,
                };
                if self.live_enabled {
                    let _ = self.commands.try_send(Command::SendMessage {
                        channel,
                        guild: open.guild_id,
                        content,
                        reply_to,
                        ping_reply: true,
                        files: Vec::new(),
                        stickers: Vec::new(),
                        poll: None,
                    });
                } else if let Some(message) = self.local_message(channel, content, reply_to) {
                    self.store.apply(DispatchEvent::MessageCreate(Box::new(message)));
                }
                self.touch();
                self.reply(id)
            }
            other => self.fail(id, "unknownCommand", format!("Unknown command {other:?}.")),
        }
    }

    fn is_live(&self) -> bool {
        matches!(self.phase, Phase::Ready)
    }

    /// A local echo for fixture mode, with the same shape the gateway sends.
    /// Nothing here is a network write.
    fn local_message(
        &self,
        channel: Snowflake,
        content: String,
        reply_to: Option<Snowflake>,
    ) -> Option<oxicord_model::Message> {
        let me = self.store.me()?.clone();
        let guild = self.store.channel(channel)?.guild_id;
        let reference = reply_to.map(|message_id| {
            serde_json::json!({
                "message_id": message_id.to_string(),
                "channel_id": channel.to_string(),
                "guild_id": guild.map(|guild| guild.to_string()),
            })
        });
        let value = serde_json::json!({
            "id": Snowflake::nonce().to_string(),
            "channel_id": channel.to_string(),
            "guild_id": guild.map(|guild| guild.to_string()),
            "author": {
                "id": me.id.to_string(),
                "username": me.username,
                "global_name": me.global_name,
                "avatar": me.avatar,
                "bot": me.bot,
            },
            "content": content,
            "timestamp": chrono::Utc::now().to_rfc3339(),
            "message_reference": reference,
        });
        serde_json::from_value(value).ok()
    }

    pub fn attach_settings(&mut self, path: PathBuf) {
        self.settings_path = Some(path.clone());
        if let Ok(text) = fs::read_to_string(&path)
            && text.len() <= 64 * 1024
            && let Ok(settings) = serde_json::from_str(&text)
        {
            self.settings = settings;
        }
    }

    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    fn channel_for(&self, requested: Option<&str>) -> Option<Snowflake> {
        requested
            .and_then(|value| value.parse().ok())
            .or(self.selected)
    }

    /// The message must exist in the requested channel and belong to us.
    fn own_message(&self, channel: Snowflake, message: Snowflake) -> bool {
        let Some(me) = self.store.me() else { return false };
        self.store
            .timeline(channel)
            .and_then(|timeline| timeline.get(message))
            .is_some_and(|message| message.author.id == me.id)
    }

    fn request_history(&mut self, channel: Snowflake, before: Option<Snowflake>) {
        self.loading.insert(channel);
        self.pending_history.insert(channel);
        let _ = self.commands.try_send(Command::LoadHistory { channel, before });
    }

    fn reset(&mut self) {
        self.store = Store::new();
        self.selected = None;
        self.selected_guild = None;
        self.loading.clear();
        self.pending_history.clear();
        self.phase = Phase::LoggedOut;
        self.connection = "logged_out".into();
        self.error = None;
    }

    /// Applies one executor event. Returns true when the visible state changed.
    pub fn apply_event(&mut self, event: Event) -> bool {
        match event {
            Event::Authenticated(_user) => {
                self.store = Store::new();
                self.selected = None;
                self.selected_guild = None;
                self.loading.clear();
                self.pending_history.clear();
                self.phase = Phase::Ready;
                self.connection = "connected".into();
                self.error = None;
            }
            Event::LoginFailed(message) => {
                self.reset();
                self.phase = Phase::Failed;
                self.connection = "closed".into();
                self.error = Some(message);
            }
            Event::LoggedOut => {
                self.reset();
            }
            Event::Gateway(event) => {
                if matches!(self.phase, Phase::LoggedOut) {
                    return false;
                }
                match event {
                    GatewayEvent::State(state) => {
                        self.connection = match state {
                            oxicord_gateway::ConnectionState::Connecting => "connecting",
                            oxicord_gateway::ConnectionState::Connected => "connected",
                            oxicord_gateway::ConnectionState::Reconnecting { .. } => "reconnecting",
                            oxicord_gateway::ConnectionState::AuthFailed => "closed",
                            oxicord_gateway::ConnectionState::Closed(_) => "closed",
                        }
                        .into();
                    }
                    GatewayEvent::Dispatch(dispatch) => {
                        self.apply_dispatch(dispatch);
                    }
                }
            }
            Event::History { channel, result, requested } => {
                if !self.pending_history.remove(&channel) {
                    return false;
                }
                self.loading.remove(&channel);
                match result {
                    Ok(messages) => {
                        self.store.set_history(channel, messages, requested);
                    }
                    Err(message) => {
                        self.notice = Some(format!("Could not load this channel: {message}"));
                    }
                }
            }
            Event::Notice(message) => self.notice = Some(message),
            _ => return false,
        }
        self.touch();
        true
    }

    fn apply_dispatch(&mut self, dispatch: DispatchEvent) {
        let ready = matches!(dispatch, DispatchEvent::Ready(_));
        if let DispatchEvent::MessageCreate(message) = &dispatch {
            self.store.open_channel(message.channel_id);
        }
        self.store.apply(dispatch);
        if ready && self.selected.is_none() {
            let first_guild = self.store.guilds().next().map(|guild| guild.id);
            if let Some(guild) = first_guild {
                self.selected_guild = Some(guild);
                let first_channel = self
                    .store
                    .channel_groups(guild)
                    .into_iter()
                    .flat_map(|group| group.channels)
                    .find(|channel| channel.kind.has_messages())
                    .map(|channel| channel.id);
                if let Some(channel) = first_channel {
                    self.selected = Some(channel);
                    self.store.open_channel(channel);
                    if self.live_enabled {
                        self.request_history(channel, None);
                    }
                }
            }
        }
    }
}

/// Classifies a channel as having a message timeline. Kept small so tests can
/// exercise selection without a socket.
pub fn is_live_channel(kind: oxicord_model::ChannelType) -> bool {
    kind.has_messages()
}

#[cfg(test)]
mod tests {
    use async_channel::Receiver;
    use oxicord_model::{User, gateway::DispatchEvent};
    use serde_json::json;

    use super::*;

    fn request(command: &str) -> Request {
        Request {
            id: Some(1),
            command: command.into(),
            guild_id: None,
            channel_id: None,
            token: None,
            content: None,
            reply_to: None,
            message_id: None,
            emoji: None,
            settings: None,
        }
    }

    fn ready() -> DispatchEvent {
        DispatchEvent::parse(
            "READY",
            json!({
                "user": { "id": "1", "username": "me" },
                "session_id": "s",
                "guilds": [{
                    "id": "100",
                    "properties": { "name": "Home", "owner_id": "1" },
                    "roles": [{ "id": "100", "name": "@everyone", "permissions": "3072" }],
                    "channels": [
                        { "id": "10", "type": 4, "name": "Text" },
                        { "id": "11", "type": 0, "name": "general", "parent_id": "10" }
                    ]
                }]
            }),
        )
        .unwrap()
    }

    fn live_host() -> (Host, Receiver<Command>) {
        let (tx, rx) = async_channel::unbounded();
        (Host::new(tx, true), rx)
    }

    #[test]
    fn live_login_is_refused_without_the_flag() {
        let (tx, rx) = async_channel::unbounded();
        let mut host = Host::new(tx, false);
        let response = host.handle(Request {
            id: Some(4),
            command: "login".into(),
            guild_id: None,
            channel_id: None,
            token: Some("secret".into()),
            content: None,
            reply_to: None,
            message_id: None,
            emoji: None,
            settings: None,
        });
        assert!(!response.ok);
        assert_eq!(response.error.unwrap().code, "liveDisabled");
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn login_and_ready_establish_the_guild_list() {
        let (mut host, commands) = live_host();
        let response = host.handle(Request {
            id: Some(1),
            command: "login".into(),
            guild_id: None,
            channel_id: None,
            token: Some("fixture-token".into()),
            content: None,
            reply_to: None,
            message_id: None,
            emoji: None,
            settings: None,
        });
        assert!(response.ok);
        assert!(matches!(commands.try_recv(), Ok(Command::Login(_))));
        assert_eq!(host.snapshot().status, "connecting");

        let user: User = serde_json::from_value(json!({ "id": "1", "username": "me" })).unwrap();
        assert!(host.apply_event(Event::Authenticated(user)));
        assert!(host.apply_event(Event::Gateway(GatewayEvent::Dispatch(ready()))));
        let snapshot = host.snapshot();
        assert_eq!(snapshot.status, "ready");
        assert_eq!(snapshot.guilds[0].name, "Home");
    }

    #[test]
    fn selecting_a_channel_requests_history_and_draws_it() {
        let (mut host, commands) = live_host();
        let user: User = serde_json::from_value(json!({ "id": "1", "username": "me" })).unwrap();
        host.apply_event(Event::Authenticated(user));
        host.apply_event(Event::Gateway(GatewayEvent::Dispatch(ready())));

        let mut select = request("selectChannel");
        select.channel_id = Some("11".into());
        assert!(host.handle(select).ok);
        assert!(matches!(commands.try_recv(), Ok(Command::LoadHistory { before: None, .. })));

        let message = serde_json::from_value(json!({
            "id": "501", "channel_id": "11", "guild_id": "100",
            "author": { "id": "2", "username": "ada" },
            "content": "hello", "timestamp": "2026-12-09T12:00:00+00:00"
        })).unwrap();
        assert!(host.apply_event(Event::History {
            channel: Snowflake(11),
            result: Ok(vec![message]),
            requested: 50,
        }));
        let snapshot = host.snapshot();
        assert_eq!(snapshot.selected.unwrap().messages[0].content, "hello");
    }

    #[test]
    fn logout_clears_state_and_ignores_a_late_history_page() {
        let (mut host, _commands) = live_host();
        let user: User = serde_json::from_value(json!({ "id": "1", "username": "me" })).unwrap();
        host.apply_event(Event::Authenticated(user));
        host.apply_event(Event::Gateway(GatewayEvent::Dispatch(ready())));
        let mut select = request("selectChannel");
        select.channel_id = Some("11".into());
        host.handle(select);

        assert!(host.handle(request("logout")).ok);
        assert_eq!(host.snapshot().status, "logged_out");

        let message = serde_json::from_value(json!({
            "id": "501", "channel_id": "11", "guild_id": "100",
            "author": { "id": "2", "username": "ada" },
            "content": "late", "timestamp": "2026-12-09T12:00:00+00:00"
        })).unwrap();
        assert!(!host.apply_event(Event::History {
            channel: Snowflake(11),
            result: Ok(vec![message]),
            requested: 50,
        }));
        assert!(host.snapshot().selected.is_none());
    }

    #[test]
    fn sending_forwards_the_existing_send_message_command() {
        let (mut host, commands) = live_host();
        let user: User = serde_json::from_value(json!({ "id": "1", "username": "me" })).unwrap();
        host.apply_event(Event::Authenticated(user));
        host.apply_event(Event::Gateway(GatewayEvent::Dispatch(ready())));
        let mut select = request("selectChannel");
        select.channel_id = Some("11".into());
        host.handle(select);
        let _ = commands.try_recv();

        let response = host.handle(Request {
            id: Some(7),
            command: "sendMessage".into(),
            guild_id: None,
            channel_id: None,
            token: None,
            content: Some("hello from the native host".into()),
            reply_to: Some("501".into()),
            message_id: None,
            emoji: None,
            settings: None,
        });
        assert!(response.ok, "{:?}", response.error.map(|error| error.message));
        let mut sent = false;
        while let Ok(command) = commands.try_recv() {
            if let Command::SendMessage { channel, guild, content, reply_to, files, stickers, ping_reply, .. } = command {
                assert_eq!(channel, Snowflake(11));
                assert_eq!(guild, Some(Snowflake(100)));
                assert_eq!(content, "hello from the native host");
                assert_eq!(reply_to, Some(Snowflake(501)));
                assert!(files.is_empty() && stickers.is_empty() && ping_reply);
                sent = true;
                break;
            }
        }
        assert!(sent, "send command was not forwarded");
    }

    #[test]
    fn sending_without_a_live_session_is_refused() {
        let (mut host, _commands) = live_host();
        let response = host.handle(Request {
            id: Some(8),
            command: "sendMessage".into(),
            guild_id: None,
            channel_id: None,
            token: None,
            content: Some("hello".into()),
            reply_to: None,
            message_id: None,
            emoji: None,
            settings: None,
        });
        assert!(!response.ok);
        assert_eq!(response.error.unwrap().code, "offline");
    }

    #[test]
    fn fixture_edit_delete_and_reaction_update_the_local_store() {
        let mut bridge = oxicord_native_bridge::Bridge::new();
        bridge
            .load_fixture_str(concat!(
                r#"{"event":"READY","data":{"user":{"id":"1","username":"me"},"session_id":"s","guilds":[{"id":"100","properties":{"name":"G","owner_id":"1"},"roles":[{"id":"100","name":"@everyone","permissions":"3072"}],"channels":[{"id":"11","type":0,"name":"general"}]}]}}"#,
                "\n",
                r#"{"event":"HISTORY","data":{"channelId":"11","messages":[{"id":"501","channel_id":"11","guild_id":"100","author":{"id":"2","username":"ada"},"content":"before","timestamp":"2026-12-09T12:00:00+00:00"},{"id":"604","channel_id":"11","guild_id":"100","author":{"id":"1","username":"me"},"content":"mine","timestamp":"2026-12-09T12:01:00+00:00"}]}}"#
            ))
            .unwrap();
        let (tx, _commands) = async_channel::unbounded();
        let mut host = Host::from_fixture(tx, bridge.into_store());
        let mut select = request("selectChannel");
        select.channel_id = Some("11".into());
        assert!(host.handle(select).ok);

        let edit = host.handle(Request {
            id: Some(30), command: "editMessage".into(), guild_id: None, channel_id: None,
            token: None, content: Some("after".into()), reply_to: None,
            message_id: Some("604".into()), emoji: None, settings: None,
        });
        assert!(edit.ok);
        let snapshot = host.snapshot();
        let edited = snapshot.selected.unwrap().messages.iter().find(|message| message.id.0 == 604).unwrap().content.clone();
        assert_eq!(edited, "after");

        let forbidden = host.handle(Request {
            id: Some(33), command: "editMessage".into(), guild_id: None, channel_id: None,
            token: None, content: Some("not mine".into()), reply_to: None,
            message_id: Some("501".into()), emoji: None, settings: None,
        });
        assert!(!forbidden.ok);
        assert_eq!(forbidden.error.unwrap().code, "forbidden");

        let react = host.handle(Request {
            id: Some(31), command: "react".into(), guild_id: None, channel_id: None,
            token: None, content: None, reply_to: None,
            message_id: Some("501".into()), emoji: Some("ok".into()), settings: None,
        });
        assert!(react.ok);
        let snapshot = host.snapshot();
        let reaction = snapshot.selected.unwrap().messages.iter().find(|message| message.id.0 == 501).unwrap().reactions[0].emoji.clone();
        assert_eq!(reaction, "ok");

        let delete = host.handle(Request {
            id: Some(32), command: "deleteMessage".into(), guild_id: None, channel_id: None,
            token: None, content: None, reply_to: None,
            message_id: Some("604".into()), emoji: None, settings: None,
        });
        assert!(delete.ok);
        let snapshot = host.snapshot();
        let remaining = snapshot.selected.unwrap().messages;
        assert_eq!(remaining.len(), 1);
        assert_eq!(remaining[0].id.0, 501);
    }

    #[test]
    fn a_fixture_send_is_an_honest_local_echo() {
        let mut bridge = oxicord_native_bridge::Bridge::new();
        bridge
            .load_fixture_str(
                r#"{"event":"READY","data":{"user":{"id":"1","username":"me"},"session_id":"s","guilds":[{"id":"100","properties":{"name":"G","owner_id":"1"},"roles":[{"id":"100","name":"@everyone","permissions":"3072"}],"channels":[{"id":"11","type":0,"name":"general"}]}]}}"#,
            )
            .unwrap();
        let (tx, commands) = async_channel::unbounded();
        let mut host = Host::from_fixture(tx, bridge.into_store());
        let mut select = request("selectChannel");
        select.channel_id = Some("11".into());
        assert!(host.handle(select).ok);
        assert!(commands.try_recv().is_err(), "fixture selection makes no network request");

        let response = host.handle(Request {
            id: Some(9),
            command: "sendMessage".into(),
            guild_id: None,
            channel_id: None,
            token: None,
            content: Some("local echo".into()),
            reply_to: None,
            message_id: None,
            emoji: None,
            settings: None,
        });
        assert!(response.ok);
        let selected = host.snapshot().selected.unwrap();
        assert_eq!(selected.messages.last().unwrap().content, "local echo");
    }

    #[test]
    fn settings_persist_across_host_instances_and_bad_files_use_defaults() {
        let directory = std::env::temp_dir().join(format!("oxicord-settings-{}", std::process::id()));
        let _ = fs::remove_dir_all(&directory);
        fs::create_dir_all(&directory).unwrap();
        let path = directory.join("settings.json");

        let (tx, _commands) = async_channel::unbounded();
        let mut host = Host::new(tx, false);
        host.attach_settings(path.clone());
        let mut settings = Settings::default();
        settings.show_members = false;
        let response = host.handle(Request {
            id: Some(40), command: "saveSettings".into(), guild_id: None, channel_id: None,
            token: None, content: None, reply_to: None, message_id: None, emoji: None,
            settings: Some(settings),
        });
        assert!(response.ok, "{:?}", response.error.map(|error| error.message));
        assert!(path.exists());

        let (tx, _commands) = async_channel::unbounded();
        let mut reloaded = Host::new(tx, false);
        reloaded.attach_settings(path.clone());
        assert!(!reloaded.settings().show_members);

        fs::write(&path, b"not json").unwrap();
        let (tx, _commands) = async_channel::unbounded();
        let mut corrupt = Host::new(tx, false);
        corrupt.attach_settings(path);
        assert!(corrupt.settings().show_members);
        let _ = fs::remove_dir_all(&directory);
    }

    #[test]
    fn reconnect_state_is_visible_and_categories_are_not_selectable() {        let (mut host, _commands) = live_host();
        let user: User = serde_json::from_value(json!({ "id": "1", "username": "me" })).unwrap();
        host.apply_event(Event::Authenticated(user));
        host.apply_event(Event::Gateway(GatewayEvent::Dispatch(ready())));
        host.apply_event(Event::Gateway(GatewayEvent::State(
            oxicord_gateway::ConnectionState::Reconnecting { attempt: 1 },
        )));
        assert_eq!(host.snapshot().connection, "reconnecting");

        let mut select = request("selectChannel");
        select.channel_id = Some("10".into());
        let response = host.handle(select);
        assert!(!response.ok);
        assert_eq!(response.error.unwrap().code, "unsupportedChannel");
    }
}
