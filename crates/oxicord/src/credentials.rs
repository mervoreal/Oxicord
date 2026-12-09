//! Compatibility shim: the saved login lives in `oxicord-session-executor`.
#![allow(unused_imports)]

pub use oxicord_session_executor::credentials::{SavedLogin, clear, load, save};
