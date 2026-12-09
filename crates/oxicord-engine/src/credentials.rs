//! Read-only access to the login the gpui binary saved in the OS credential
//! store.
//!
//! The engine's offline build never writes this entry. Live sign-in and resume
//! are disabled, so there is no code path here that can replace the token or
//! drop the identity it was issued to.

use keyring::Entry;
use serde::Deserialize;

const SERVICE: &str = "oxicord";
const ACCOUNT: &str = "discord-token";

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct SavedLogin {
    pub token: String,
    /// The browser identity the token was issued to, kept as the raw JSON the
    /// gpui credential store wrote. It is never rewritten by this crate.
    pub identity: Option<serde_json::Value>,
}

fn entry() -> keyring::Result<Entry> {
    Entry::new(SERVICE, ACCOUNT)
}

/// Reads the stored form. Early versions stored the bare token, so anything
/// that isn't a JSON object is taken to be one.
fn decode(text: &str) -> Option<SavedLogin> {
    let text = text.trim();
    if text.starts_with('{') {
        serde_json::from_str(text).ok()
    } else if text.is_empty() {
        None
    } else {
        Some(SavedLogin {
            token: text.to_owned(),
            identity: None,
        })
    }
}

pub fn load() -> Option<SavedLogin> {
    match entry().and_then(|e| e.get_password()) {
        Ok(text) => decode(&text),
        Err(keyring::Error::NoEntry) => None,
        Err(err) => {
            // A broken keyring shouldn't stop the app. Leave the entry alone
            // and treat it as no saved login for this read-only check.
            tracing::warn!(%err, "could not read the saved login");
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_saved_login_keeps_its_identity() {
        let text = r#"{
            "token": "tok",
            "identity": {
                "user_agent": "Mozilla/5.0 Test",
                "super_properties": "e30=",
                "locale": "en-GB",
                "timezone": null
            }
        }"#;

        let login = decode(text).expect("the gpui form still loads");
        assert_eq!(login.token, "tok");
        let identity = login.identity.expect("the identity is kept");
        assert_eq!(identity["user_agent"], json!("Mozilla/5.0 Test"));
        assert_eq!(identity["super_properties"], json!("e30="));
        assert_eq!(identity["locale"], json!("en-GB"));
    }

    #[test]
    fn the_old_bare_token_format_still_loads() {
        let login = decode("  abc.def.ghi\n").unwrap();
        assert_eq!(login.token, "abc.def.ghi");
        assert_eq!(login.identity, None);
    }

    #[test]
    fn empty_or_corrupt_entries_load_as_nothing() {
        assert_eq!(decode(""), None);
        assert_eq!(decode("{ not json"), None);
    }
}
