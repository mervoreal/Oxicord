//! Compatibility shim: preferences live in `oxicord-session-executor`.
#![allow(unused_imports)]

pub use oxicord_session_executor::settings::{load, save};
