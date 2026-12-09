//! UI-independent account and server-management state.

pub mod account;
pub mod admin;
pub mod backend;
pub mod lifecycle;
mod settings;
pub mod talk_key;

pub use account::{AccountEvent, AccountRequest, AccountState, Load};
pub use admin::{AdminEvent, AdminRequest, AdminState};
pub use backend::{Backend, Command, Event, VoiceNotice};
pub use settings::Settings;
