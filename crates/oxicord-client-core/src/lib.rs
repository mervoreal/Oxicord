//! UI-independent account and server-management state.

pub mod account;
pub mod admin;

pub use account::{AccountEvent, AccountRequest, AccountState, Load};
pub use admin::{AdminEvent, AdminRequest, AdminState};
