//! The grant credential in the OS credential store: Keychain on macOS, Credential Manager on Windows, Secret Service
//! on Linux, Keystore-encrypted shared preferences on Android. Calls block, so callers run them off the async runtime.

use std::sync::Arc;

use keyring_core::{CredentialStore, Entry};
use serde::{Deserialize, Serialize};

use crate::SessionView;

const ACCOUNT: &str = "grant-session";

/// What survives a restart: the Rust SDK's exported grant secret, and the view so the page sees its session before
/// the network answers.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub(crate) struct Stored {
    pub(crate) token: String,
    pub(crate) view: SessionView,
}

pub(crate) struct Keychain {
    /// Why there is none, when the platform has no usable store (a Linux desktop without Secret Service).
    entry: std::result::Result<Entry, String>,
}

impl Keychain {
    /// `service` is the app identifier, so another app's entries never collide with ours.
    pub(crate) fn new(service: &str) -> Self {
        let entry =
            platform_store().and_then(|store| Entry::new_in_store(&store, service, ACCOUNT).map_err(|e| e.to_string()));
        Self { entry }
    }

    /// A stored credential that no longer decodes is deleted, so it cannot fail every launch.
    pub(crate) fn load(&self) -> Option<Stored> {
        let entry = self.entry.as_ref().ok()?;
        let secret = entry.get_secret().ok()?;
        match decode(&secret) {
            Some(stored) => Some(stored),
            None => {
                let _ = entry.delete_credential();
                None
            }
        }
    }

    pub(crate) fn save(&self, stored: &Stored) -> std::result::Result<(), String> {
        let entry = self.entry.as_ref().map_err(Clone::clone)?;
        entry.set_secret(&encode(stored)).map_err(|e| e.to_string())
    }

    pub(crate) fn delete(&self) {
        if let Ok(entry) = &self.entry {
            let _ = entry.delete_credential();
        }
    }
}

fn encode(stored: &Stored) -> Vec<u8> {
    serde_json::to_vec(stored).expect("strings and numbers always serialize")
}

fn decode(secret: &[u8]) -> Option<Stored> {
    let mut stored: Stored = serde_json::from_slice(secret).ok()?;
    stored.view.persisted = true;
    Some(stored)
}

#[allow(unreachable_code, reason = "each platform returns from its own block")]
fn platform_store() -> std::result::Result<Arc<CredentialStore>, String> {
    #[cfg(target_os = "macos")]
    {
        let store: Arc<CredentialStore> =
            apple_native_keyring_store::keychain::Store::new().map_err(|e| e.to_string())?;
        return Ok(store);
    }
    #[cfg(target_os = "windows")]
    {
        let store: Arc<CredentialStore> = windows_native_keyring_store::Store::new().map_err(|e| e.to_string())?;
        return Ok(store);
    }
    #[cfg(target_os = "linux")]
    {
        let store: Arc<CredentialStore> = zbus_secret_service_keyring_store::Store::new().map_err(|e| e.to_string())?;
        return Ok(store);
    }
    #[cfg(target_os = "android")]
    {
        let store: Arc<CredentialStore> = android_native_keyring_store::Store::new().map_err(|e| e.to_string())?;
        return Ok(store);
    }
    Err("no OS credential store on this platform".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stored_session_round_trips_and_loads_as_persisted() {
        let stored = Stored {
            token: "secret-token".into(),
            view: SessionView {
                pubky: "user".into(),
                homeserver: "homeserver".into(),
                capabilities: "/pub/pubky.app/:rw".into(),
                client_id: "pubky.app".into(),
                grant_id: Some("grant".into()),
                expires_at: Some(1_900_000_000),
                persisted: false,
            },
        };
        let loaded = decode(&encode(&stored)).unwrap();
        assert!(loaded.view.persisted);
        assert_eq!(loaded.token, stored.token);
        assert_eq!(decode(b"not json"), None);
    }
}
