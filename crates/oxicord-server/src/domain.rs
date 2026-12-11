//! Domain types for the local Oxicord server.
//!
//! Message bodies are opaque bytes. The server stores and distributes them
//! without parsing, which keeps Stage C MLS envelopes a payload-format change
//! rather than a storage or delivery rewrite.

use std::fmt;

use axum::{
    Json,
    http::StatusCode,
    response::{IntoResponse, Response},
};
use serde::{Deserialize, Deserializer, Serialize, Serializer, de};

/// A provider-scoped numeric identifier. Serialized as a string so it is safe
/// in JavaScript and matches Discord's snowflake shape without ever being
/// confused with one: the `provider` on the record says whose id space it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Id(pub u64);

impl fmt::Display for Id {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl Serialize for Id {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.0.to_string())
    }
}

impl<'de> Deserialize<'de> for Id {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Visitor;
        impl de::Visitor<'_> for Visitor {
            type Value = Id;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a numeric id string")
            }
            fn visit_str<E: de::Error>(self, value: &str) -> Result<Id, E> {
                value.parse().map(Id).map_err(E::custom)
            }
            fn visit_u64<E: de::Error>(self, value: u64) -> Result<Id, E> {
                Ok(Id(value))
            }
        }
        deserializer.deserialize_any(Visitor)
    }
}

/// Which network a record belongs to. The local server only serves
/// `Oxicord`; Discord records are rejected rather than silently proxied.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Provider {
    Oxicord,
    Discord,
}

impl Provider {
    pub fn as_str(self) -> &'static str {
        match self {
            Provider::Oxicord => "oxicord",
            Provider::Discord => "discord",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "oxicord" => Some(Provider::Oxicord),
            "discord" => Some(Provider::Discord),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    Owner,
    Admin,
    Member,
}

impl Role {
    pub fn as_str(self) -> &'static str {
        match self {
            Role::Owner => "owner",
            Role::Admin => "admin",
            Role::Member => "member",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "owner" => Some(Role::Owner),
            "admin" => Some(Role::Admin),
            "member" => Some(Role::Member),
            _ => None,
        }
    }

    pub fn can_manage(self) -> bool {
        matches!(self, Role::Owner | Role::Admin)
    }

    /// Owners and admins may post in a read-only channel; members may not.
    pub fn can_send(self, readonly: bool) -> bool {
        self.can_manage() || !readonly
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Account {
    pub id: Id,
    pub username: String,
    pub provider: Provider,
    pub created_at: i64,
}

#[derive(Clone, Debug)]
pub struct AccountSecret {
    pub account: Account,
    pub password_hash: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Guild {
    pub id: Id,
    pub name: String,
    pub owner_id: Id,
    pub provider: Provider,
    pub created_at: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Channel {
    pub id: Id,
    pub guild_id: Id,
    pub name: String,
    pub readonly: bool,
    /// True when members must exchange opaque MLS payloads for this channel.
    #[serde(default)]
    pub encrypted: bool,
    /// Device credential that owns MLS group creation for this channel.
    #[serde(default)]
    pub mls_owner: Option<String>,
    pub provider: Provider,
    pub created_at: i64,
}

/// An independently registered device belonging to one account.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Device {
    pub id: Id,
    pub account_id: Id,
    pub name: String,
    /// MLS credential identity. Opaque to the server and never reused.
    pub credential: String,
    /// Base64 KeyPackage published by the device.
    pub key_package: String,
    /// Base64 Ed25519 public key that signs device approvals.
    pub signing_key: String,
    /// Channel that has atomically reserved this device's current KeyPackage.
    #[serde(default)]
    pub reserved_channel: Option<Id>,
    pub authorized: bool,
    /// Present while the device waits for an authorized device to approve it.
    #[serde(default)]
    pub pairing_code: Option<String>,
    pub created_at: i64,
}

#[derive(Clone, Debug, Serialize)]
pub struct GuildDevice {
    pub id: Id,
    pub account_id: Id,
    pub username: String,
    pub name: String,
    pub credential: String,
    pub key_package: String,
    pub created_at: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Invite {
    pub code: String,
    pub guild_id: Id,
    pub role: Role,
    pub created_by: Id,
    /// Zero means unlimited.
    pub max_uses: u32,
    pub uses: u32,
    /// Epoch milliseconds; `None` never expires.
    pub expires_at: Option<i64>,
    pub channel_id: Option<Id>,
    pub provider: Provider,
}

/// A stored message envelope. `payload` is the base64 of the client's opaque
/// bytes; the server never decodes or interprets it.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Envelope {
    pub id: Id,
    pub channel_id: Id,
    pub guild_id: Id,
    pub author_id: Id,
    pub provider: Provider,
    pub payload: String,
    pub payload_encoding: String,
    pub created_at: i64,
    pub nonce: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct GuildAccess {
    pub guild: Guild,
    pub role: Role,
    pub channels: Vec<Channel>,
}

#[derive(Clone, Debug, Serialize)]
pub struct GuildMember {
    pub account: Account,
    pub role: Role,
}

#[derive(Clone, Debug)]
pub struct NewInvite {
    pub code: String,
    pub guild_id: Id,
    pub role: Role,
    pub created_by: Id,
    pub max_uses: u32,
    pub expires_at: Option<i64>,
    pub channel_id: Option<Id>,
    pub provider: Provider,
}

#[derive(Debug)]
pub struct ApiError {
    pub status: StatusCode,
    pub code: &'static str,
    pub message: String,
}

impl ApiError {
    pub fn new(status: StatusCode, code: &'static str, message: impl Into<String>) -> Self {
        Self { status, code, message: message.into() }
    }

    pub fn bad_request(code: &'static str, message: impl Into<String>) -> Self {
        Self::new(StatusCode::BAD_REQUEST, code, message)
    }

    pub fn unauthorized(message: impl Into<String>) -> Self {
        Self::new(StatusCode::UNAUTHORIZED, "unauthorized", message)
    }

    pub fn forbidden(message: impl Into<String>) -> Self {
        Self::new(StatusCode::FORBIDDEN, "forbidden", message)
    }

    pub fn not_found(message: impl Into<String>) -> Self {
        Self::new(StatusCode::NOT_FOUND, "not_found", message)
    }

    pub fn conflict(message: impl Into<String>) -> Self {
        Self::new(StatusCode::CONFLICT, "conflict", message)
    }

    pub fn internal(message: impl Into<String>) -> Self {
        Self::new(StatusCode::INTERNAL_SERVER_ERROR, "internal", message)
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (
            self.status,
            Json(serde_json::json!({
                "error": { "code": self.code, "message": self.message }
            })),
        )
            .into_response()
    }
}

#[derive(Debug)]
pub struct StoreError(pub String);

impl std::fmt::Display for StoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for StoreError {}

impl From<StoreError> for ApiError {
    fn from(error: StoreError) -> Self {
        ApiError::internal(error.0)
    }
}

impl From<tokio_postgres::Error> for StoreError {
    fn from(error: tokio_postgres::Error) -> Self {
        StoreError(format!("database: {error}"))
    }
}

impl From<std::io::Error> for StoreError {
    fn from(error: std::io::Error) -> Self {
        StoreError(format!("storage: {error}"))
    }
}

impl From<serde_json::Error> for StoreError {
    fn from(error: serde_json::Error) -> Self {
        StoreError(format!("storage: {error}"))
    }
}
