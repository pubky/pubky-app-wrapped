mod apps;
#[cfg(test)]
mod csp;

use apps::{APPS, MEDIA_PREFIX};
#[cfg(desktop)]
use tauri::Manager;
use tauri::{Emitter, WebviewUrl, WebviewWindowBuilder};
use tauri_plugin_deep_link::DeepLinkExt;
use tauri_plugin_pubky::AppScope;

/// The window deep links and a second launch go to.
const MAIN_WINDOW: &str = "social";

/// The app identity signers show when asked for a grant; a build may name another, such as a staging one.
const AUTH_CLIENT_ID: &str = match option_env!("PUBKY_AUTH_CLIENT_ID") {
    Some(id) => id,
    None => "pubky.app",
};

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let mut builder = tauri::Builder::default();

    // Must be the first plugin, so a second launch hands over its deep link before anything else starts.
    #[cfg(desktop)]
    {
        builder = builder.plugin(tauri_plugin_single_instance::init(|app, _argv, _cwd| {
            if let Some(window) = app.get_webview_window(MAIN_WINDOW) {
                let _ = window.set_focus();
            }
        }));
    }

    builder = builder
        .plugin(tauri_plugin_deep_link::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_notification::init())
        // For the plugin's file save; no window's capability names their commands.
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_fs::init())
        .plugin(tauri_plugin_pubky::init(
            APPS.iter()
                .map(|app| AppScope {
                    label: app.label,
                    write_prefixes: app.write_prefixes,
                    service_origins: app.service_origins,
                })
                .collect(),
            AUTH_CLIENT_ID,
        ));

    for app in APPS {
        builder = builder.register_asynchronous_uri_scheme_protocol(app.scheme, move |ctx, request, responder| {
            let uri = request.uri();
            if !uri.path().starts_with(MEDIA_PREFIX) {
                responder.respond(app.serve(uri.path()));
                return;
            }
            // The page answers from its own index, which can take a network read.
            let path = uri.path_and_query().map_or(uri.path(), |p| p.as_str()).to_string();
            let handle = ctx.app_handle().clone();
            tauri::async_runtime::spawn(async move {
                responder.respond(app.media(tauri_plugin_pubky::media(&handle, app.label, &path).await));
            });
        });
    }

    builder
        .setup(|handle| {
            for app in APPS {
                let window =
                    WebviewWindowBuilder::new(handle, app.label, WebviewUrl::CustomProtocol(app.url().parse()?));
                #[cfg(desktop)]
                let window = window.title(app.title).inner_size(1200.0, 800.0);
                window.build()?;
                // Tauri mobile shows one webview; the shell switches apps by loading another origin in it.
                #[cfg(mobile)]
                break;
            }

            let deep_links = handle.handle().clone();
            handle.deep_link().on_open_url(move |event| {
                let urls: Vec<String> = event.urls().iter().map(ToString::to_string).collect();
                let _ = deep_links.emit_to(MAIN_WINDOW, "pubky://deep-link", urls);
            });
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("the shell failed to start");
}
