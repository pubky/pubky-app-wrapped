//! Secrets in the OS credential store: Keychain on macOS, Credential Manager on Windows, Secret Service on Linux,
//! Keystore-encrypted shared preferences on Android. Calls block, so callers run them off the async runtime.

use std::sync::Arc;

use keyring_core::{CredentialStore, Entry};
use serde::{Serialize, de::DeserializeOwned};

pub(crate) struct Keychain {
    /// Why there is none, when the platform has no usable store (a Linux desktop without Secret Service).
    store: std::result::Result<Arc<CredentialStore>, String>,
    service: String,
}

impl Keychain {
    /// `service` is the app identifier, so another app's entries never collide with ours.
    pub(crate) fn new(service: &str) -> Self {
        Self {
            store: platform_store(),
            service: service.to_string(),
        }
    }

    fn entry(&self, account: &str) -> std::result::Result<Entry, String> {
        let store = self.store.as_ref().map_err(Clone::clone)?;
        Entry::new_in_store(store, &self.service, account).map_err(|e| e.to_string())
    }

    /// A stored value that no longer decodes is deleted, so it cannot fail every launch.
    pub(crate) fn load<T: DeserializeOwned>(&self, account: &str) -> Option<T> {
        let entry = self.entry(account).ok()?;
        let secret = entry.get_secret().ok()?;
        match serde_json::from_slice(&secret) {
            Ok(value) => Some(value),
            Err(_) => {
                let _ = entry.delete_credential();
                None
            }
        }
    }

    pub(crate) fn save<T: Serialize>(&self, account: &str, value: &T) -> std::result::Result<(), String> {
        let secret = serde_json::to_vec(value).map_err(|e| e.to_string())?;
        self.entry(account)?.set_secret(&secret).map_err(|e| e.to_string())
    }

    pub(crate) fn delete(&self, account: &str) {
        if let Ok(entry) = self.entry(account) {
            let _ = entry.delete_credential();
        }
    }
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
