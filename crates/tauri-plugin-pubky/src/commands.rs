//! The IPC surface. Bytes cross as raw bodies, never JSON arrays; streams use channels.
//! Argument names are the JS keys (camelCased by Tauri), so stubs keep them and silence the lint instead.
#![allow(unused_variables)]

use tauri::{
    Runtime, State, Webview,
    ipc::{Channel, InvokeBody, Request, Response},
};

use crate::{
    AuthEvent, AuthRequest, AuthStarted, Error, EventPageRequest, EventSubscription, GetRequest, ListRequest,
    LockHandle, LockResult, PubkyState, ResolvedHomeserver, Result, SessionView, StatusResult, TorMode, TorStatus,
    UrlRequest,
};

/// Raw-body commands carry their JSON arguments in this header.
const ARGS_HEADER: &str = "pubky-args";

fn raw_body<'a>(request: &'a Request<'_>) -> Result<&'a [u8]> {
    match request.body() {
        InvokeBody::Raw(bytes) => Ok(bytes),
        InvokeBody::Json(_) => Err(Error::InvalidInput("expected a raw body".into())),
    }
}

fn header_args<T: serde::de::DeserializeOwned>(request: &Request<'_>) -> Result<T> {
    let value = request
        .headers()
        .get(ARGS_HEADER)
        .ok_or_else(|| Error::InvalidInput(format!("missing {ARGS_HEADER} header")))?;
    serde_json::from_slice(value.as_bytes()).map_err(|e| Error::InvalidInput(e.to_string()))
}

// Session and auth

#[tauri::command]
pub(crate) async fn session_get(state: State<'_, PubkyState>) -> Result<Option<SessionView>> {
    Err(Error::NotImplemented("session_get"))
}

#[tauri::command]
pub(crate) async fn auth_start(
    state: State<'_, PubkyState>,
    request: AuthRequest,
    on_event: Channel<AuthEvent>,
) -> Result<AuthStarted> {
    Err(Error::NotImplemented("auth_start"))
}

#[tauri::command]
pub(crate) async fn auth_cancel(state: State<'_, PubkyState>, flow_id: String) -> Result<()> {
    Err(Error::NotImplemented("auth_cancel"))
}

#[tauri::command]
pub(crate) async fn session_signout(state: State<'_, PubkyState>) -> Result<()> {
    Err(Error::NotImplemented("session_signout"))
}

// Storage and network

/// Body: status (u16 BE) then the bytes.
#[tauri::command]
pub(crate) async fn storage_get(state: State<'_, PubkyState>, request: GetRequest) -> Result<Response> {
    Err(Error::NotImplemented("storage_get"))
}

/// One frame for all: per request `u8 kind, u16 status, u32 len, bytes`, in request order.
#[tauri::command]
pub(crate) async fn storage_get_many(state: State<'_, PubkyState>, requests: Vec<GetRequest>) -> Result<Response> {
    Err(Error::NotImplemented("storage_get_many"))
}

#[tauri::command]
pub(crate) async fn storage_put<R: Runtime>(
    webview: Webview<R>,
    state: State<'_, PubkyState>,
    request: Request<'_>,
) -> Result<StatusResult> {
    let app = state.app(webview.label())?;
    let args: UrlRequest = header_args(&request)?;
    let body = raw_body(&request)?;
    Err(Error::NotImplemented("storage_put"))
}

#[tauri::command]
pub(crate) async fn storage_delete<R: Runtime>(
    webview: Webview<R>,
    state: State<'_, PubkyState>,
    request: UrlRequest,
) -> Result<StatusResult> {
    let app = state.app(webview.label())?;
    Err(Error::NotImplemented("storage_delete"))
}

#[tauri::command]
pub(crate) async fn storage_list(state: State<'_, PubkyState>, request: ListRequest) -> Result<Vec<String>> {
    Err(Error::NotImplemented("storage_list"))
}

#[tauri::command]
pub(crate) async fn storage_lock<R: Runtime>(
    webview: Webview<R>,
    state: State<'_, PubkyState>,
    url: String,
    seconds: u32,
) -> Result<LockResult> {
    let app = state.app(webview.label())?;
    Err(Error::NotImplemented("storage_lock"))
}

#[tauri::command]
pub(crate) async fn storage_lock_refresh(state: State<'_, PubkyState>, lock: LockHandle, seconds: u32) -> Result<bool> {
    Err(Error::NotImplemented("storage_lock_refresh"))
}

#[tauri::command]
pub(crate) async fn storage_unlock(state: State<'_, PubkyState>, lock: LockHandle) -> Result<()> {
    Err(Error::NotImplemented("storage_unlock"))
}

/// The homeserver's event page body as it came; the app's decoder parses it.
#[tauri::command]
pub(crate) async fn events_read(state: State<'_, PubkyState>, request: EventPageRequest) -> Result<Response> {
    Err(Error::NotImplemented("events_read"))
}

#[tauri::command]
pub(crate) async fn events_subscribe(
    state: State<'_, PubkyState>,
    request: EventSubscription,
    on_chunk: Channel<Vec<u8>>,
) -> Result<String> {
    Err(Error::NotImplemented("events_subscribe"))
}

#[tauri::command]
pub(crate) async fn events_unsubscribe(state: State<'_, PubkyState>, subscription_id: String) -> Result<()> {
    Err(Error::NotImplemented("events_unsubscribe"))
}

#[tauri::command]
pub(crate) async fn pkarr_resolve(state: State<'_, PubkyState>, user: String) -> Result<Option<ResolvedHomeserver>> {
    Err(Error::NotImplemented("pkarr_resolve"))
}

/// Only origins the calling app's config names (homegate, Locks server).
#[tauri::command]
pub(crate) async fn service_fetch<R: Runtime>(
    webview: Webview<R>,
    state: State<'_, PubkyState>,
    request: Request<'_>,
) -> Result<Response> {
    let app = state.app(webview.label())?;
    Err(Error::NotImplemented("service_fetch"))
}

#[tauri::command]
pub(crate) async fn request_cancel(state: State<'_, PubkyState>, request_id: String) -> Result<()> {
    Err(Error::NotImplemented("request_cancel"))
}

// Tor

#[tauri::command]
pub(crate) async fn tor_status(state: State<'_, PubkyState>) -> Result<TorStatus> {
    Ok(state.tor.status().await)
}

#[tauri::command]
pub(crate) async fn tor_set_mode(state: State<'_, PubkyState>, mode: TorMode) -> Result<()> {
    state.tor.set_mode(mode).await
}

#[tauri::command]
pub(crate) async fn tor_watch(state: State<'_, PubkyState>, on_status: Channel<TorStatus>) -> Result<()> {
    Err(Error::NotImplemented("tor_watch"))
}

// Media and files

/// The page's answer to a `/_pubky/` request the scheme handler forwarded. Header args: `{ id, mime }`; a missing
/// `mime` means 404.
#[tauri::command]
pub(crate) async fn media_respond(state: State<'_, PubkyState>, request: Request<'_>) -> Result<()> {
    Err(Error::NotImplemented("media_respond"))
}

/// Header args: `{ name, mime }`. Opens the save dialog in Rust so no webview holds a filesystem permission.
#[tauri::command]
pub(crate) async fn file_save(request: Request<'_>) -> Result<bool> {
    Err(Error::NotImplemented("file_save"))
}
