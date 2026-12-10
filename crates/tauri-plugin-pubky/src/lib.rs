//! Pubky SDK, Tor and session state shared by every app window of the native shell.

use tauri::{
    Manager, Runtime,
    plugin::{Builder, TauriPlugin},
};

mod commands;
mod error;
mod models;
mod scope;
mod state;
mod tor;

pub use error::{Error, Result};
pub use models::*;
pub use scope::AppScope;
pub use state::PubkyState;

/// The plugin, with the write scope of every app the shell hosts, keyed by window label.
pub fn init<R: Runtime>(apps: Vec<AppScope>) -> TauriPlugin<R> {
    Builder::new("pubky")
        .invoke_handler(tauri::generate_handler![
            commands::session_get,
            commands::auth_start,
            commands::auth_cancel,
            commands::session_signout,
            commands::storage_get,
            commands::storage_get_many,
            commands::storage_put,
            commands::storage_delete,
            commands::storage_list,
            commands::storage_lock,
            commands::storage_lock_refresh,
            commands::storage_unlock,
            commands::events_read,
            commands::events_subscribe,
            commands::events_unsubscribe,
            commands::pkarr_resolve,
            commands::service_fetch,
            commands::request_cancel,
            commands::tor_status,
            commands::tor_set_mode,
            commands::tor_watch,
            commands::media_respond,
            commands::file_save,
        ])
        .setup(move |app, _api| {
            app.manage(PubkyState::new(apps)?);
            Ok(())
        })
        .build()
}
