const COMMANDS: &[&str] = &[
    "session_get",
    "session_watch",
    "auth_start",
    "auth_resume",
    "auth_cancel",
    "session_signout",
    "storage_get",
    "storage_get_many",
    "storage_put",
    "storage_delete",
    "storage_list",
    "storage_lock",
    "storage_lock_refresh",
    "storage_unlock",
    "events_read",
    "events_subscribe",
    "events_unsubscribe",
    "pkarr_resolve",
    "service_fetch",
    "request_cancel",
    "tor_status",
    "tor_set_mode",
    "tor_watch",
    "media_serve",
    "media_respond",
    "file_save",
];

fn main() {
    tauri_plugin::Builder::new(COMMANDS).build();
}
