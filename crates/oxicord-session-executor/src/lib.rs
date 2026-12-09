//! The network side of a session: login, gateway, voice and on-disk state.
//!
//! It speaks only the command, event and settings types of
//! `oxicord_client_core`, so the GPUI front end and this crate meet at the
//! same boundary.

pub mod bridge;
pub mod credentials;
mod hotkey;
pub mod settings;
pub mod voice;

pub use bridge::start;
