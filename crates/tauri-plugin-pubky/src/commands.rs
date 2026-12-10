//! The IPC surface. Bytes cross as raw bodies, never JSON arrays; streams use channels.
#![allow(
    unused_variables,
    reason = "argument names are the JS keys (camelCased by Tauri), so the stubs keep them until implemented"
)]

use tauri::{
    Runtime, State, Webview,
    ipc::{Channel, InvokeBody, Request, Response},
};

use crate::{
    AuthEvent, AuthRequest, AuthStarted, Error, EventPageRequest, EventSubscription, GetRequest, ListRequest,
    LockHandle, LockResult, PubkyState, ResolvedHomeserver, Result, SessionView, StatusResult, TorMode, TorStatus,
    UrlRequest, frame, net,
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

/// The stored session, at once: a restart shows it before the homeserver answers.
#[tauri::command]
pub(crate) async fn session_get(state: State<'_, PubkyState>) -> Result<Option<SessionView>> {
    Ok(state.sessions.view().await)
}

/// The authorization URL to show or open in a signer; `on_event` gets the outcome.
#[tauri::command]
pub(crate) async fn auth_start(
    state: State<'_, PubkyState>,
    request: AuthRequest,
    on_event: Channel<AuthEvent>,
) -> Result<AuthStarted> {
    state.sessions.start(request, on_event)
}

#[tauri::command]
pub(crate) async fn auth_cancel(state: State<'_, PubkyState>, flow_id: String) -> Result<()> {
    state.sessions.cancel(&flow_id);
    Ok(())
}

#[tauri::command]
pub(crate) async fn session_signout(state: State<'_, PubkyState>) -> Result<()> {
    state.sessions.signout().await;
    Ok(())
}

// Storage and network

/// Body: status (u16 BE) then the bytes. Too large, unreachable and rate limited come back as errors.
#[tauri::command]
pub(crate) async fn storage_get(state: State<'_, PubkyState>, request: GetRequest) -> Result<Response> {
    match state.net.get(&request).await {
        frame::Fetched::Response { status, body } => Ok(Response::new(frame::status_body(status, &body))),
        frame::Fetched::TooLarge { .. } => Err(Error::TooLarge),
        frame::Fetched::RateLimited { retry_after_ms } => Err(Error::RateLimited { retry_after_ms }),
        frame::Fetched::Unreachable(message) => Err(Error::Unreachable(message)),
        frame::Fetched::Invalid(message) => Err(Error::InvalidInput(message)),
        frame::Fetched::Canceled => Err(Error::Canceled),
    }
}

/// One frame for all, in request order; see `frame::encode`. A failed item fails only itself. `low` items wait
/// behind every `auto` read to the same homeserver.
#[tauri::command]
pub(crate) async fn storage_get_many(state: State<'_, PubkyState>, requests: Vec<GetRequest>) -> Result<Response> {
    if requests.len() > net::MAX_BATCH {
        return Err(Error::InvalidInput(format!(
            "over {} reads in one batch",
            net::MAX_BATCH
        )));
    }
    Ok(Response::new(frame::encode(&state.net.get_many(requests).await)))
}

/// Header args: `{ url, lock? }`; the raw body is the file.
#[tauri::command]
pub(crate) async fn storage_put<R: Runtime>(
    webview: Webview<R>,
    state: State<'_, PubkyState>,
    request: Request<'_>,
) -> Result<StatusResult> {
    let app = state.app(webview.label())?;
    let args: UrlRequest = header_args(&request)?;
    let body = raw_body(&request)?.to_vec();
    state.sessions.put(app, &args.url, args.lock.as_ref(), body).await
}

#[tauri::command]
pub(crate) async fn storage_delete<R: Runtime>(
    webview: Webview<R>,
    state: State<'_, PubkyState>,
    request: UrlRequest,
) -> Result<StatusResult> {
    let app = state.app(webview.label())?;
    state.sessions.delete(app, &request.url, request.lock.as_ref()).await
}

/// The signed-in user's own storage, within the calling window's scope.
#[tauri::command]
pub(crate) async fn storage_list<R: Runtime>(
    webview: Webview<R>,
    state: State<'_, PubkyState>,
    request: ListRequest,
) -> Result<Vec<String>> {
    let app = state.app(webview.label())?;
    state.sessions.list(app, &request).await
}

#[tauri::command]
pub(crate) async fn storage_lock<R: Runtime>(
    webview: Webview<R>,
    state: State<'_, PubkyState>,
    url: String,
    seconds: u32,
) -> Result<LockResult> {
    let app = state.app(webview.label())?;
    state.sessions.lock(app, &url, seconds).await
}

#[tauri::command]
pub(crate) async fn storage_lock_refresh<R: Runtime>(
    webview: Webview<R>,
    state: State<'_, PubkyState>,
    lock: LockHandle,
    seconds: u32,
) -> Result<bool> {
    let app = state.app(webview.label())?;
    state.sessions.refresh_lock(app, &lock, seconds).await
}

#[tauri::command]
pub(crate) async fn storage_unlock<R: Runtime>(
    webview: Webview<R>,
    state: State<'_, PubkyState>,
    lock: LockHandle,
) -> Result<()> {
    let app = state.app(webview.label())?;
    state.sessions.unlock(app, &lock).await
}

/// The homeserver's event page body as it came; the app's decoder parses it.
#[tauri::command]
pub(crate) async fn events_read(state: State<'_, PubkyState>, request: EventPageRequest) -> Result<Response> {
    Ok(Response::new(state.net.read_events(&request).await?))
}

/// Raw body chunks of a live `/events-stream` as they arrive, routed like reads; an empty chunk means it ended, also
/// when a Tor mode switch closed it, and the page reopens it from its last cursor.
#[tauri::command]
pub(crate) async fn events_subscribe(
    state: State<'_, PubkyState>,
    request: EventSubscription,
    on_chunk: Channel,
) -> Result<String> {
    state.net.subscribe(&request, on_chunk).await
}

#[tauri::command]
pub(crate) async fn events_unsubscribe(state: State<'_, PubkyState>, subscription_id: String) -> Result<()> {
    state.net.unsubscribe(&subscription_id);
    Ok(())
}

#[tauri::command]
pub(crate) async fn pkarr_resolve(state: State<'_, PubkyState>, user: String) -> Result<Option<ResolvedHomeserver>> {
    state.net.resolve(&user).await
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

/// Stops every read sent with this `requestId`: `canceled` for a single read, the `canceled` kind in a batch.
#[tauri::command]
pub(crate) async fn request_cancel(state: State<'_, PubkyState>, request_id: String) -> Result<()> {
    state.net.cancels.cancel(&request_id);
    Ok(())
}

// Tor

#[tauri::command]
pub(crate) async fn tor_status(state: State<'_, PubkyState>) -> Result<TorStatus> {
    Ok(state.tor.status())
}

/// Sign-in and owned storage are direct whatever the mode (`sessionTraffic` in the status), and refused in
/// "everything" until the Rust SDK can use Tor; pending sign-ins end on the switch.
#[tauri::command]
pub(crate) async fn tor_set_mode(state: State<'_, PubkyState>, mode: TorMode) -> Result<()> {
    state.net.set_mode(mode)?;
    state.sessions.on_mode(mode);
    Ok(())
}

/// Sends the status now and on every change: bootstrap progress, readiness, errors and mode.
#[tauri::command]
pub(crate) async fn tor_watch(state: State<'_, PubkyState>, on_status: Channel<TorStatus>) -> Result<()> {
    state.tor.watch(on_status);
    Ok(())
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
