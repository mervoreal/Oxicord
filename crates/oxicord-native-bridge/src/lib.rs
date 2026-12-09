//! Offline fixture bridge for a native Svelte frontend.
//!
//! The bridge owns an `oxicord_store::Store`, fills it from JSON Lines
//! fixtures, and projects it with the same `oxicord_engine::view::snapshot`
//! the Tauri shell uses. It never constructs an engine session, never reads a
//! credential, and never opens a connection: the only input is fixture data
//! on disk and the only output is a snapshot.
//!
//! One JSON request per line comes in on stdin, one JSON response per line
//! goes out on stdout. See `README.md` for the protocol and fixtures.

#![forbid(unsafe_code)]

use std::{
    collections::HashSet,
    fmt, fs, io,
    path::{Path, PathBuf},
};

use oxicord_engine::{Phase, Snapshot};
use oxicord_model::{Message, Snowflake, gateway::DispatchEvent};
use oxicord_store::Store;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Version of the stdin/stdout request and response format.
pub const PROTOCOL_VERSION: u32 = 1;

/// Connection label used when fixture state is loaded. A real engine would
/// say `connected`; `fixture` makes it obvious no server is involved.
pub const FIXTURE_CONNECTION: &str = "fixture";

const OFFLINE_CONNECTION: &str = "offline";

/// One request line. `id` is optional and echoed in the response. Command
/// names and fields are documented in the crate README.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Request {
    #[serde(default)]
    pub id: Option<u64>,
    pub command: String,
    #[serde(default)]
    pub guild_id: Option<Snowflake>,
    #[serde(default)]
    pub channel_id: Option<Snowflake>,
}

/// One response line. `snapshot` is present on success, `error` on failure,
/// and `closing` is `true` on the reply to `quit`.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Response {
    pub id: Option<u64>,
    pub protocol: u32,
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub snapshot: Option<Snapshot>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<ErrorBody>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub closing: Option<bool>,
}

#[derive(Clone, Debug, Serialize)]
pub struct ErrorBody {
    pub code: &'static str,
    pub message: String,
}

impl Response {
    fn snapshot(id: Option<u64>, snapshot: Snapshot) -> Self {
        Self {
            id,
            protocol: PROTOCOL_VERSION,
            ok: true,
            snapshot: Some(snapshot),
            error: None,
            closing: None,
        }
    }

    fn error(id: Option<u64>, code: &'static str, message: impl Into<String>) -> Self {
        Self {
            id,
            protocol: PROTOCOL_VERSION,
            ok: false,
            snapshot: None,
            error: Some(ErrorBody {
                code,
                message: message.into(),
            }),
            closing: None,
        }
    }

    fn closing(id: Option<u64>) -> Self {
        Self {
            id,
            protocol: PROTOCOL_VERSION,
            ok: true,
            snapshot: None,
            error: None,
            closing: Some(true),
        }
    }
}

/// A rejected selection. The code is one of the protocol error codes; the
/// message is for a person reading a log or a test failure.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommandError {
    pub code: &'static str,
    pub message: String,
}

impl CommandError {
    fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
}

/// Why a fixture could not be loaded. Loading is atomic: on any error the
/// bridge keeps the state it had before the call.
#[derive(Debug)]
pub enum FixtureError {
    Read {
        path: PathBuf,
        source: io::Error,
    },
    Json {
        line: usize,
        source: serde_json::Error,
    },
    UnknownEvent {
        line: usize,
        event: String,
    },
    HistoryChannel {
        line: usize,
        channel: Snowflake,
        message_channel: Snowflake,
    },
}

impl fmt::Display for FixtureError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Read { path, source } => {
                write!(f, "could not read fixture {}: {source}", path.display())
            }
            Self::Json { line, source } => {
                write!(f, "fixture line {line}: {source}")
            }
            Self::UnknownEvent { line, event } => {
                write!(f, "fixture line {line}: unknown event {event}")
            }
            Self::HistoryChannel {
                line,
                channel,
                message_channel,
            } => write!(
                f,
                "fixture line {line}: history for channel {channel} contains a message for channel {message_channel}"
            ),
        }
    }
}

impl std::error::Error for FixtureError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Read { source, .. } => Some(source),
            Self::Json { source, .. } => Some(source),
            Self::UnknownEvent { .. } | Self::HistoryChannel { .. } => None,
        }
    }
}

#[derive(Debug, Deserialize)]
struct FixtureRecord {
    event: String,
    #[serde(default)]
    data: Value,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct HistoryRecord {
    channel_id: Snowflake,
    messages: Vec<Message>,
    #[serde(default)]
    has_more_before: bool,
}

/// The offline session: a store, a selection and the view phase. It mirrors
/// the state `oxicord-engine` keeps for a real session, minus the API, gateway
/// and credentials.
pub struct Bridge {
    store: Store,
    phase: Phase,
    connection: &'static str,
    selected: Option<Snowflake>,
    selected_guild: Option<Snowflake>,
}

impl Default for Bridge {
    fn default() -> Self {
        Self::new()
    }
}

impl Bridge {
    /// An empty, logged out bridge. No fixture, no selection, no I/O.
    pub fn new() -> Self {
        Self {
            store: Store::new(),
            phase: Phase::LoggedOut,
            connection: OFFLINE_CONNECTION,
            selected: None,
            selected_guild: None,
        }
    }

    /// Reads JSON Lines from `path` and replaces all bridge state with it.
    /// See `README.md` for the fixture records.
    pub fn load_fixture(&mut self, path: impl AsRef<Path>) -> Result<usize, FixtureError> {
        let path = path.as_ref();
        let text = fs::read_to_string(path).map_err(|source| FixtureError::Read {
            path: path.to_path_buf(),
            source,
        })?;
        self.load_fixture_str(&text)
    }

    /// Parses and applies fixture text. The bridge is only swapped over once
    /// every non-empty line has been applied, so a bad line leaves the old
    /// state untouched. Returns the number of records applied.
    pub fn load_fixture_str(&mut self, text: &str) -> Result<usize, FixtureError> {
        let mut next = Self::new();
        let mut applied = 0;

        for (index, line) in text.lines().enumerate() {
            if line.trim().is_empty() {
                continue;
            }
            next.apply_fixture_line(line, index + 1)?;
            applied += 1;
        }

        next.phase = Phase::Ready;
        next.connection = FIXTURE_CONNECTION;
        *self = next;
        Ok(applied)
    }

    /// Takes the loaded store out, for a host that projects the same state.
    pub fn into_store(self) -> Store {
        self.store
    }

    fn apply_fixture_line(&mut self, line: &str, number: usize) -> Result<(), FixtureError> {
        let record: FixtureRecord = serde_json::from_str(line).map_err(|source| FixtureError::Json {
            line: number,
            source,
        })?;

        if record.event == "HISTORY" {
            let history: HistoryRecord =
                serde_json::from_value(record.data).map_err(|source| FixtureError::Json {
                    line: number,
                    source,
                })?;
            // `set_history` files the whole page under one channel. Refuse a
            // page whose messages name a different channel instead of showing
            // one channel's history in another.
            if let Some(message) = history
                .messages
                .iter()
                .find(|message| message.channel_id != history.channel_id)
            {
                return Err(FixtureError::HistoryChannel {
                    line: number,
                    channel: history.channel_id,
                    message_channel: message.channel_id,
                });
            }
            // `set_history` treats a full page as "there may be older
            // messages". A fixture is complete unless it says otherwise.
            let requested = if history.has_more_before {
                history.messages.len()
            } else {
                history.messages.len().saturating_add(1)
            };
            self.store
                .set_history(history.channel_id, history.messages, requested);
            return Ok(());
        }

        let event = DispatchEvent::parse(&record.event, record.data).map_err(|source| {
            FixtureError::Json {
                line: number,
                source,
            }
        })?;
        if matches!(event, DispatchEvent::Unknown { .. }) {
            return Err(FixtureError::UnknownEvent {
                line: number,
                event: record.event,
            });
        }

        // A MESSAGE_CREATE only lands in an open timeline. Fixture authors
        // should not have to know that, so open the channel first.
        if let DispatchEvent::MessageCreate(message) = &event {
            self.store.open_channel(message.channel_id);
        }
        self.store.apply(event);
        Ok(())
    }

    /// The whole frontend state, built by the engine's own view projection.
    pub fn snapshot(&self) -> Snapshot {
        oxicord_engine::view::snapshot(
            &self.store,
            self.phase,
            self.connection.to_owned(),
            None,
            self.selected,
            self.selected_guild,
            &HashSet::new(),
        )
    }

    /// Opens a guild sidebar. `None` returns to the direct message list.
    pub fn select_guild(&mut self, guild: Option<Snowflake>) -> Result<(), CommandError> {
        if let Some(id) = guild
            && self.store.guild(id).is_none()
        {
            return Err(CommandError::new(
                "unknownGuild",
                format!("No guild {id} in this fixture."),
            ));
        }
        self.selected_guild = guild;
        self.selected = None;
        Ok(())
    }

    /// Opens a channel and follows the engine: the channel's guild becomes
    /// the open sidebar, and an empty timeline is created if needed. Channels
    /// that do not hold a message timeline, such as categories, are refused.
    pub fn select_channel(&mut self, channel: Snowflake) -> Result<(), CommandError> {
        let Some(open) = self.store.channel(channel) else {
            return Err(CommandError::new(
                "unknownChannel",
                format!("No channel {channel} in this fixture."),
            ));
        };
        if !open.kind.has_messages() {
            return Err(CommandError::new(
                "unsupportedChannel",
                format!("Channel {channel} is not a message channel and has no timeline."),
            ));
        }
        let guild = open.guild_id;

        self.selected = Some(channel);
        self.selected_guild = guild;
        self.store.open_channel(channel);
        Ok(())
    }

    /// Applies one parsed request and returns the response line to write.
    pub fn handle(&mut self, request: Request) -> Response {
        let id = request.id;

        match request.command.as_str() {
            "snapshot" => Response::snapshot(id, self.snapshot()),
            "selectGuild" => {
                if let Err(error) = self.select_guild(request.guild_id) {
                    return Response::error(id, error.code, error.message);
                }
                Response::snapshot(id, self.snapshot())
            }
            "selectChannel" => {
                let Some(channel) = request.channel_id else {
                    return Response::error(
                        id,
                        "missingField",
                        "selectChannel needs a channelId.",
                    );
                };
                if let Err(error) = self.select_channel(channel) {
                    return Response::error(id, error.code, error.message);
                }
                Response::snapshot(id, self.snapshot())
            }
            "quit" => Response::closing(id),
            other => Response::error(
                id,
                "unknownCommand",
                format!("Unknown command {other}."),
            ),
        }
    }

    /// Parses and handles one JSON Lines request. A malformed line gets an
    /// `invalidRequest` response instead of ending the loop. When the line is
    /// a JSON object with a numeric `id`, that `id` is echoed even though the
    /// request itself was rejected, so a shell waiting on the request is not
    /// left hanging.
    pub fn handle_line(&mut self, line: &str) -> Response {
        match serde_json::from_str::<Request>(line) {
            Ok(request) => self.handle(request),
            Err(error) => Response::error(
                recoverable_id(line),
                "invalidRequest",
                format!("not a request: {error}"),
            ),
        }
    }

    /// Parses and handles one raw line from stdin, which may not be valid
    /// UTF-8. A bad line is answered with an `invalidRequest` response and the
    /// loop continues; a trailing `\n` or `\r\n` is accepted. Invalid UTF-8
    /// carries no recoverable `id`, so its response has `id: null`.
    pub fn handle_bytes(&mut self, line: &[u8]) -> Response {
        let line = line.strip_suffix(b"\n").unwrap_or(line);
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        match std::str::from_utf8(line) {
            Ok(line) => self.handle_line(line),
            Err(error) => Response::error(
                None,
                "invalidRequest",
                format!("not utf-8: {error}"),
            ),
        }
    }
}

/// Best-effort `id` from a line that failed to deserialize as a request. Only
/// a well-formed JSON object with an unsigned integer `id` yields one; a line
/// that is not JSON at all has no id to recover.
fn recoverable_id(line: &str) -> Option<u64> {
    let value: Value = serde_json::from_str(line).ok()?;
    value.get("id")?.as_u64()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_empty_bridge_is_logged_out_and_offline() {
        let bridge = Bridge::new();
        let snapshot = bridge.snapshot();
        assert_eq!(snapshot.status, "logged_out");
        assert_eq!(snapshot.connection, "offline");
        assert!(snapshot.guilds.is_empty());
        assert!(snapshot.selected.is_none());
    }

    #[test]
    fn an_empty_fixture_still_marks_the_bridge_ready() {
        let mut bridge = Bridge::new();
        assert_eq!(bridge.load_fixture_str("\n  \n").unwrap(), 0);
        let snapshot = bridge.snapshot();
        assert_eq!(snapshot.status, "ready");
        assert_eq!(snapshot.connection, "fixture");
        assert!(snapshot.guilds.is_empty());
    }

    #[test]
    fn a_fixture_error_names_the_line_and_leaves_state_alone() {
        let mut bridge = Bridge::new();
        bridge
            .load_fixture_str(r#"{"event":"READY","data":{"user":{"id":"1","username":"me"},"session_id":"s"}}"#)
            .unwrap();
        let before = serde_json::to_string(&bridge.snapshot()).unwrap();

        let error = bridge
            .load_fixture_str("{\"event\":\"NOPE\",\"data\":{}}")
            .unwrap_err();
        assert_eq!(error.to_string(), "fixture line 1: unknown event NOPE");

        let after = serde_json::to_string(&bridge.snapshot()).unwrap();
        assert_eq!(before, after);
    }
}
