//! Oxicord's independent local server.
//!
//! Accounts, guilds, roles, invites, opaque message envelopes, durable
//! storage and WebSocket delivery. It never contacts Discord and does not
//! interpret payload bytes.

pub mod auth;
pub mod domain;
pub mod http;
pub mod pg;
pub mod store;

pub use domain::{
    Account, ApiError, Channel, Envelope, Guild, GuildAccess, GuildMember, Id, Invite, NewInvite,
    Provider, Role,
};
pub use http::{ServerState, app};
pub use pg::PgStore;
pub use store::{FileStore, MemoryStore, Store};
