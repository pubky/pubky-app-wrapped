//! Pubky SDK, Tor and session state shared by every app window of the shell.

use tauri::{
    AppHandle, Manager, Runtime,
    plugin::{Builder, TauriPlugin},
};

mod commands;
mod error;
mod frame;
mod keychain;
#[cfg(test)]
mod live;
mod media;
mod models;
mod net;
mod scope;
mod session;
mod state;
#[cfg(test)]
mod testnet;
mod tor;

pub use error::{Error, Result};
pub use media::{MediaAnswer, MediaRequest};
pub use models::*;
pub use scope::AppScope;
pub use state::PubkyState;

/// The plugin, with the write scope of every app the shell hosts, keyed by window label, and the client id signers
/// show for the one grant those apps share.
pub fn init<R: Runtime>(apps: Vec<AppScope>, client_id: &'static str) -> TauriPlugin<R> {
    Builder::new("pubky")
        .invoke_handler(tauri::generate_handler![
            commands::session_get,
            commands::session_watch,
            commands::auth_start,
            commands::auth_resume,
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
            commands::media_serve,
            commands::media_respond,
            commands::file_save,
        ])
        .setup(move |app, _api| {
            install_crypto();
            let state = PubkyState::new(apps, client_id, &app.config().identifier)?;
            let arti_dir = app.path().app_data_dir()?.join("arti");
            state.media.set_dir(app.path().app_cache_dir()?.join("media"));
            tauri::async_runtime::spawn(state.tor.clone().run(arti_dir));
            tauri::async_runtime::spawn(state.sessions.clone().load());
            app.manage(state);
            Ok(())
        })
        .build()
}

/// The answer to a `/_pubky/` request in window `label`, from the disk or from the page. The shell's scheme handler
/// calls it and adds its own headers.
pub async fn media<R: Runtime>(app: &AppHandle<R>, label: &str, path: &str) -> MediaAnswer {
    match app.try_state::<PubkyState>() {
        Some(state) => state.media.request(label, path).await,
        None => MediaAnswer {
            status: 503,
            mime: "text/plain".into(),
            body: Vec::new(),
        },
    }
}

/// Arti's rustls runtime takes the process default provider and panics without one; the SDK and reqwest use the same.
fn install_crypto() {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
}
