//! The one grant session of the process, on the Rust SDK: sign-in through a signer (Ring or another), restore after a
//! restart from the OS credential store, a pending sign-in that survives a restart, and owned storage scoped per
//! window.
//!
//! The Rust SDK builds its own HTTP clients with no proxy, so everything here is direct. In "everything" mode it is
//! refused instead, until the SDK can route through Tor.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex, Weak},
    time::Duration,
};

use percent_encoding::percent_decode_str;
use pubky::{
    AuthFlowKind, Capabilities, ClientId, GrantAuthFlowState, GrantSessionInfo, Pubky, PubkyGrantAuthFlow,
    PubkySession, PublicKey, StorageLock, deep_links::XCallbackParams, errors::RequestError,
};
use serde::{Deserialize, Serialize};
use tauri::ipc::Channel;
use tokio::sync::watch;

use crate::{
    AppScope, AuthEvent, AuthPurpose, AuthRequest, AuthStarted, Error, ListRequest, LockHandle, LockResult, Result,
    SessionView, StatusResult, TorMode,
    keychain::Keychain,
    net::{Authority, parse_address, random_id},
    tor::Tor,
};

/// Credential store accounts.
const SESSION: &str = "grant-session";
const PENDING: &str = "pending-grant";

/// What survives a restart: the Rust SDK's exported grant secret, and the view so the page sees its session before
/// the network answers.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub(crate) struct Stored {
    pub(crate) token: String,
    pub(crate) view: SessionView,
}

/// A sign-in the signer has not answered yet. Holds the flow's client key, so it lives in the credential store too.
#[derive(Serialize, Deserialize)]
struct Pending {
    flow_id: String,
    state: GrantAuthFlowState,
}

struct Slot {
    view: SessionView,
    token: String,
    /// Built from `token` on first use, which needs the homeserver.
    live: Option<PubkySession>,
}

struct Flow {
    task: tokio::task::AbortHandle,
    authorization_url: String,
    /// None for a flow resumed after a restart until the page attaches to it.
    channel: Option<Channel<AuthEvent>>,
}

pub(crate) struct Sessions {
    pubky: Pubky,
    client_id: ClientId,
    capabilities: Capabilities,
    tor: Arc<Tor>,
    keychain: Arc<Keychain>,
    slot: Mutex<Option<Slot>>,
    /// One restore at a time, so concurrent writes after a launch mint one bearer.
    restoring: tokio::sync::Mutex<()>,
    loaded: watch::Sender<bool>,
    changes: watch::Sender<Option<SessionView>>,
    flows: Mutex<HashMap<String, Flow>>,
    /// The flow whose state is in the credential store.
    pending: Mutex<Option<String>>,
    locks: Mutex<HashMap<String, StorageLock>>,
}

/// Every hosted app's write prefixes, read and write: one grant serves every window.
pub(crate) fn capabilities_for(apps: &[AppScope]) -> Result<Capabilities> {
    let list: Vec<String> = apps
        .iter()
        .flat_map(|app| app.write_prefixes.iter())
        .map(|prefix| format!("{prefix}:rw"))
        .collect();
    Capabilities::try_from(list.join(",").as_str()).map_err(|e| Error::Internal(e.to_string()))
}

/// The plain storage path of a URL in a user's own storage, if the window may write it.
pub(crate) fn owned_path(url: &str, app: &AppScope) -> Result<(String, String)> {
    let address = parse_address(url)?;
    let Authority::User(user) = address.authority else {
        return Err(Error::InvalidInput(format!(
            "owned storage takes pubky://<user>/<path>: {url}"
        )));
    };
    if address.path.contains('?') {
        return Err(Error::InvalidInput(format!("no query on a storage path: {url}")));
    }
    let path = percent_decode_str(&address.path)
        .decode_utf8()
        .map_err(|e| Error::InvalidInput(e.to_string()))?
        .into_owned();
    app.check_write(&path)?;
    Ok((user, path))
}

fn view_of(info: &GrantSessionInfo) -> SessionView {
    SessionView {
        pubky: info.pubky.z32(),
        homeserver: info.homeserver.z32(),
        capabilities: Capabilities::from(info.capabilities.clone()).to_string(),
        client_id: info.client_id.to_string(),
        grant_id: Some(info.grant_id.to_string()),
        expires_at: Some(info.grant_expires_at),
        persisted: false,
    }
}

/// The HTTP status of a write, or the error behind it. Statuses go to the page as answers, as for reads.
fn status_of(result: pubky::Result<reqwest::Response>) -> Result<StatusResult> {
    match result {
        Ok(response) => Ok(StatusResult {
            status: response.status().as_u16(),
        }),
        Err(pubky::Error::Request(RequestError::Server { status, .. })) if status.as_u16() != 429 => Ok(StatusResult {
            status: status.as_u16(),
        }),
        Err(error) => Err(error.into()),
    }
}

fn http_status(error: &pubky::Error) -> Option<u16> {
    match error {
        pubky::Error::Request(RequestError::Server { status, .. }) => Some(status.as_u16()),
        _ => None,
    }
}

/// Relays carry the approval, so https, or plain http to this machine for a local relay.
fn relay_allowed(relay: &url::Url) -> bool {
    match (relay.scheme(), relay.host()) {
        ("https", Some(_)) => true,
        ("http", Some(url::Host::Domain(domain))) => domain == "localhost",
        ("http", Some(url::Host::Ipv4(ip))) => ip.is_loopback(),
        ("http", Some(url::Host::Ipv6(ip))) => ip.is_loopback(),
        _ => false,
    }
}

fn failed(error: &Error) -> AuthEvent {
    AuthEvent::Failed {
        code: error.kind().into(),
        message: error.to_string(),
    }
}

/// A restore the homeserver refused: the grant expired or was revoked, so the stored secret is useless.
fn refused(error: &pubky::Error) -> bool {
    matches!(error, pubky::Error::Authentication(_)) || matches!(http_status(error), Some(401 | 403))
}

impl Sessions {
    pub(crate) fn new(
        pubky: Pubky,
        client_id: &str,
        capabilities: Capabilities,
        tor: Arc<Tor>,
        keychain: Keychain,
    ) -> Result<Self> {
        Ok(Self {
            pubky,
            client_id: ClientId::new(client_id).map_err(|e| Error::Internal(e.to_string()))?,
            capabilities,
            tor,
            keychain: Arc::new(keychain),
            slot: Mutex::new(None),
            restoring: tokio::sync::Mutex::new(()),
            loaded: watch::channel(false).0,
            changes: watch::channel(None).0,
            flows: Mutex::new(HashMap::new()),
            pending: Mutex::new(None),
            locks: Mutex::new(HashMap::new()),
        })
    }

    fn slot(&self) -> std::sync::MutexGuard<'_, Option<Slot>> {
        self.slot.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn locks(&self) -> std::sync::MutexGuard<'_, HashMap<String, StorageLock>> {
        self.locks.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn flows(&self) -> std::sync::MutexGuard<'_, HashMap<String, Flow>> {
        self.flows.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn pending(&self) -> std::sync::MutexGuard<'_, Option<String>> {
        self.pending.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Tells watchers when the session as the page sees it changed.
    fn publish(&self) {
        let view = self.slot().as_ref().map(|slot| slot.view.clone());
        self.changes.send_if_modified(|current| {
            let changed = *current != view;
            *current = view;
            changed
        });
    }

    fn direct_allowed(&self) -> Result<()> {
        if self.tor.mode() == TorMode::Everything {
            Err(Error::TorUnsupported)
        } else {
            Ok(())
        }
    }

    /// Reads the stored credential at launch and resumes a pending sign-in, then builds the live session in the
    /// background.
    pub(crate) async fn load(self: Arc<Self>) {
        let keychain = self.keychain.clone();
        let (stored, pending) =
            tokio::task::spawn_blocking(move || (keychain.load::<Stored>(SESSION), keychain.load::<Pending>(PENDING)))
                .await
                .unwrap_or((None, None));
        let found = stored.is_some();
        if let Some(Stored { token, mut view }) = stored {
            view.persisted = true;
            *self.slot() = Some(Slot {
                view,
                token,
                live: None,
            });
        }
        self.loaded.send_replace(true);
        self.publish();
        if let Some(pending) = pending {
            self.resume_pending(pending).await;
        }
        if found {
            let _ = self.live().await;
        }
    }

    /// In "everything" mode the flow stays stored for a later launch, as its relay is direct.
    async fn resume_pending(self: &Arc<Self>, pending: Pending) {
        if self.direct_allowed().is_err() {
            return;
        }
        match PubkyGrantAuthFlow::restore(pending.state, self.pubky.client().clone()) {
            Ok(flow) => {
                *self.pending() = Some(pending.flow_id.clone());
                self.run(pending.flow_id, flow, None);
            }
            Err(_) => self.delete_stored(PENDING).await,
        }
    }

    /// Sends the session now (once loaded) and on every change: sign-in, sign-out, a refused restore.
    pub(crate) fn watch(&self, channel: Channel<Option<SessionView>>) {
        let mut loaded = self.loaded.subscribe();
        let mut changes = self.changes.subscribe();
        tokio::spawn(async move {
            let _ = loaded.wait_for(|loaded| *loaded).await;
            loop {
                let view = changes.borrow_and_update().clone();
                if channel.send(view).is_err() || changes.changed().await.is_err() {
                    break;
                }
            }
        });
    }

    /// The session as stored, without waiting for the network.
    pub(crate) async fn view(&self) -> Option<SessionView> {
        let mut loaded = self.loaded.subscribe();
        let _ = loaded.wait_for(|loaded| *loaded).await;
        self.slot().as_ref().map(|slot| slot.view.clone())
    }

    #[cfg(test)]
    pub(crate) fn token(&self) -> Option<String> {
        self.slot().as_ref().map(|slot| slot.token.clone())
    }

    fn current(&self) -> Option<PubkySession> {
        self.slot().as_ref().and_then(|slot| slot.live.clone())
    }

    /// The live session, restored from the stored secret when needed. A refused restore ends the session.
    async fn live(&self) -> Result<PubkySession> {
        self.direct_allowed()?;
        if let Some(session) = self.current() {
            return Ok(session);
        }
        let _restoring = self.restoring.lock().await;
        if let Some(session) = self.current() {
            return Ok(session);
        }
        let token = self
            .slot()
            .as_ref()
            .map(|slot| slot.token.clone())
            .ok_or(Error::NoSession)?;
        match self.pubky.restore_session(&token).await {
            Ok(session) => {
                if let Some(slot) = self.slot().as_mut().filter(|slot| slot.token == token) {
                    slot.live = Some(session.clone());
                }
                Ok(session)
            }
            Err(error) if refused(&error) => {
                self.forget().await;
                Err(Error::SessionExpired(error.to_string()))
            }
            Err(error) => Err(error.into()),
        }
    }

    async fn forget(&self) {
        self.slot().take();
        self.locks().clear();
        self.publish();
        self.delete_stored(SESSION).await;
    }

    /// The stores block (the Linux one waits on D-Bus), so they run off the async threads.
    async fn delete_stored(&self, account: &'static str) {
        let keychain = self.keychain.clone();
        let _ = tokio::task::spawn_blocking(move || keychain.delete(account)).await;
    }

    async fn save_stored<T: Serialize + Send + 'static>(&self, account: &'static str, value: T) -> bool {
        let keychain = self.keychain.clone();
        tokio::task::spawn_blocking(move || keychain.save(account, &value))
            .await
            .is_ok_and(|saved| saved.is_ok())
    }

    /// Forgets the stored pending flow if it is this one.
    async fn settle(&self, flow_id: &str) {
        let stored = {
            let mut pending = self.pending();
            pending.as_deref() == Some(flow_id) && pending.take().is_some()
        };
        if stored {
            self.delete_stored(PENDING).await;
        }
    }

    /// Ends a session the homeserver stopped honoring mid-use.
    async fn check<T>(&self, result: Result<T>) -> Result<T> {
        if let Err(Error::SessionExpired(_)) = &result {
            self.forget().await;
        }
        result
    }

    /// Starts a grant flow for the signer; `channel` gets its outcome. The flow is stored first, so a restart before
    /// the signer answers resumes it.
    pub(crate) async fn start(
        self: &Arc<Self>,
        request: AuthRequest,
        channel: Channel<AuthEvent>,
    ) -> Result<AuthStarted> {
        self.direct_allowed()?;
        let key = |z32: &str| PublicKey::try_from(z32).map_err(|e| Error::InvalidInput(e.to_string()));
        let kind = match request.purpose {
            AuthPurpose::Signin | AuthPurpose::Upgrade => AuthFlowKind::signin(),
            AuthPurpose::Signup => {
                let homeserver = request
                    .homeserver
                    .as_deref()
                    .ok_or_else(|| Error::InvalidInput("a signup names its homeserver".into()))?;
                AuthFlowKind::signup(key(homeserver)?, request.invite_code.clone())
            }
        };
        let mut builder = PubkyGrantAuthFlow::builder(&self.capabilities, kind, self.client_id.clone())
            .client(self.pubky.client().clone());
        if let Some(relay) = &request.relay {
            let relay = url::Url::parse(relay).map_err(|e| Error::InvalidInput(e.to_string()))?;
            if !relay_allowed(&relay) {
                return Err(Error::InvalidInput(
                    "the relay must be https, or http on this machine".into(),
                ));
            }
            builder = builder.relay(relay);
        }
        if let Some(signer) = &request.expected_signer
            && request.purpose != AuthPurpose::Signup
        {
            builder = builder.expected_signer(key(signer)?);
        }
        if let Some(callback) = &request.x_callback {
            builder = builder.x_callback(XCallbackParams {
                x_source: Some(callback.source.clone()),
                x_success: Some(callback.success.clone()),
                x_error: Some(callback.error.clone()),
                x_cancel: Some(callback.cancel.clone()),
            });
        }
        let flow = builder.start()?;
        let flow_id = random_id()?;
        if let Some(state) = flow.save_local() {
            let pending = Pending {
                flow_id: flow_id.clone(),
                state,
            };
            if self.save_stored(PENDING, pending).await {
                *self.pending() = Some(flow_id.clone());
            }
        }
        let authorization_url = flow.authorization_url().to_string();
        self.run(flow_id.clone(), flow, Some(channel));
        Ok(AuthStarted {
            flow_id,
            authorization_url,
        })
    }

    /// Waits for the signer in the background. The task holds the sessions weakly, so dropping them ends it.
    fn run(self: &Arc<Self>, flow_id: String, flow: PubkyGrantAuthFlow, channel: Option<Channel<AuthEvent>>) {
        let authorization_url = flow.authorization_url().to_string();
        let this: Weak<Self> = Arc::downgrade(self);
        // Held across the spawn, so the task cannot finish before its entry exists.
        let mut flows = self.flows();
        let task = tokio::spawn({
            let flow_id = flow_id.clone();
            async move {
                let approval = flow.await_approval().await;
                let Some(this) = this.upgrade() else { return };
                let outcome = match approval {
                    Ok(session) => this.adopt(session).await,
                    Err(error) => Err(error.into()),
                };
                let flow = this.flows().remove(&flow_id);
                this.settle(&flow_id).await;
                let event = match outcome {
                    Ok(session) => AuthEvent::Approved { session },
                    Err(error) => failed(&error),
                };
                if let Some(channel) = flow.and_then(|flow| flow.channel) {
                    let _ = channel.send(event);
                }
            }
        });
        flows.insert(
            flow_id,
            Flow {
                task: task.abort_handle(),
                authorization_url,
                channel,
            },
        );
    }

    /// The sign-in a restart interrupted, if it is still waiting; `channel` gets its outcome from now on.
    pub(crate) fn resume(&self, channel: Channel<AuthEvent>) -> Option<AuthStarted> {
        let flow_id = self.pending().clone()?;
        let mut flows = self.flows();
        let flow = flows.get_mut(&flow_id)?;
        flow.channel = Some(channel);
        Some(AuthStarted {
            flow_id,
            authorization_url: flow.authorization_url.clone(),
        })
    }

    pub(crate) async fn cancel(&self, flow_id: &str) {
        let flow = self.flows().remove(flow_id);
        // A finished task already sent its outcome.
        if let Some(flow) = flow.filter(|flow| !flow.task.is_finished()) {
            flow.task.abort();
            if let Some(channel) = flow.channel {
                let _ = channel.send(AuthEvent::Canceled);
            }
        }
        self.settle(flow_id).await;
    }

    /// Pending flows poll their relay directly, so a switch to "everything" ends them.
    pub(crate) async fn on_mode(&self, mode: TorMode) {
        if mode != TorMode::Everything {
            return;
        }
        let flows: Vec<(String, Flow)> = self.flows().drain().collect();
        for (flow_id, flow) in flows {
            flow.task.abort();
            if let Some(channel) = flow.channel {
                let _ = channel.send(failed(&Error::TorUnsupported));
            }
            self.settle(&flow_id).await;
        }
    }

    /// Makes an approved session the current one and stores it; the one it replaces is signed out.
    async fn adopt(&self, session: PubkySession) -> Result<SessionView> {
        let grant = session
            .as_grant()
            .ok_or_else(|| Error::Internal("the signer returned a non-grant session".into()))?;
        let mut view = view_of(&grant.session_info().await);
        let token = grant
            .export_local_secret()
            .await
            .ok_or_else(|| Error::Internal("the grant credential is not exportable".into()))?;
        let stored = Stored {
            token: token.clone(),
            view: view.clone(),
        };
        view.persisted = self.save_stored(SESSION, stored).await;
        let previous = self.slot().replace(Slot {
            view: view.clone(),
            token,
            live: Some(session),
        });
        self.locks().clear();
        self.publish();
        if let Some(old) = previous.and_then(|slot| slot.live)
            && self.direct_allowed().is_ok()
        {
            tokio::spawn(async move {
                let _ = old.signout().await;
            });
        }
        Ok(view)
    }

    /// Always ends the session on this device. The homeserver revokes the grant too, unless that would go outside
    /// Tor in "everything" mode; then the grant lives until it expires.
    pub(crate) async fn signout(&self) {
        let slot = self.slot().take();
        self.locks().clear();
        self.publish();
        self.delete_stored(SESSION).await;
        let Some(slot) = slot else { return };
        if self.direct_allowed().is_err() {
            return;
        }
        let session = match slot.live {
            Some(session) => Some(session),
            None => self.pubky.restore_session(&slot.token).await.ok(),
        };
        if let Some(session) = session {
            let _ = session.signout().await;
        }
    }

    /// The live session and the path `url` names in it, if `url` is in the signed-in user's storage.
    async fn owned(&self, app: &AppScope, url: &str) -> Result<(PubkySession, String)> {
        let (user, path) = owned_path(url, app)?;
        let session = self.live().await?;
        if session.public_key().z32() != user {
            return Err(Error::InvalidInput(format!(
                "{url} is not in the signed-in user's storage"
            )));
        }
        Ok((session, path))
    }

    fn held(&self, app: &AppScope, handle: &LockHandle) -> Result<Option<StorageLock>> {
        let lock = self.locks().get(&handle.id).cloned();
        if let Some(lock) = &lock {
            app.check_write(lock.path().as_str())?;
        }
        Ok(lock)
    }

    /// 412 when the lock is not one this process holds, as the homeserver answers for an expired one.
    pub(crate) async fn put(
        &self,
        app: &AppScope,
        url: &str,
        lock: Option<&LockHandle>,
        body: Vec<u8>,
    ) -> Result<StatusResult> {
        let result = async {
            let (session, path) = self.owned(app, url).await?;
            let storage = session.storage();
            match lock {
                None => status_of(storage.put(path.as_str(), body).await),
                Some(handle) => match self.held(app, handle)? {
                    Some(lock) if lock.path().as_str() == path => status_of(storage.put_locked(&lock, body).await),
                    Some(_) => Err(Error::InvalidInput("the lock is for another path".into())),
                    None => Ok(StatusResult { status: 412 }),
                },
            }
        }
        .await;
        self.check(result).await
    }

    pub(crate) async fn delete(&self, app: &AppScope, url: &str, lock: Option<&LockHandle>) -> Result<StatusResult> {
        let result = async {
            let (session, path) = self.owned(app, url).await?;
            let storage = session.storage();
            match lock {
                None => status_of(storage.delete(path.as_str()).await),
                Some(handle) => match self.held(app, handle)? {
                    Some(lock) if lock.path().as_str() == path => status_of(storage.delete_locked(&lock).await),
                    Some(_) => Err(Error::InvalidInput("the lock is for another path".into())),
                    None => Ok(StatusResult { status: 412 }),
                },
            }
        }
        .await;
        self.check(result).await
    }

    /// Entry URLs, `pubky://<user>/<path>`. A missing directory lists empty.
    pub(crate) async fn list(&self, app: &AppScope, request: &ListRequest) -> Result<Vec<String>> {
        let result = async {
            let (session, path) = self.owned(app, &request.url).await?;
            let storage = session.storage();
            let mut list = storage
                .list(path.as_str())?
                .reverse(request.reverse)
                .shallow(request.shallow);
            if let Some(limit) = request.limit {
                list = list.limit(limit);
            }
            if let Some(cursor) = &request.cursor {
                list = list.cursor(cursor);
            }
            match list.send().await {
                Ok(entries) => Ok(entries.iter().map(|entry| entry.to_pubky_url()).collect()),
                Err(error) if http_status(&error) == Some(404) => Ok(Vec::new()),
                Err(error) => Err(error.into()),
            }
        }
        .await;
        self.check(result).await
    }

    /// WebDAV LOCK: 423 is `locked`, 405 is `unsupported`.
    pub(crate) async fn lock(&self, app: &AppScope, url: &str, seconds: u32) -> Result<LockResult> {
        let result = async {
            let (session, path) = self.owned(app, url).await?;
            match session
                .storage()
                .lock(path.as_str(), Duration::from_secs(seconds.into()))
                .await
            {
                Ok(lock) => {
                    let id = random_id()?;
                    self.locks().insert(id.clone(), lock);
                    Ok(LockResult::Held(LockHandle {
                        url: url.to_string(),
                        id,
                    }))
                }
                Err(error) => match http_status(&error) {
                    Some(423) => Ok(LockResult::State("locked")),
                    Some(405) => Ok(LockResult::State("unsupported")),
                    _ => Err(error.into()),
                },
            }
        }
        .await;
        self.check(result).await
    }

    /// False when the lock is gone (412, or unknown to this process): take a new one and read the file again.
    pub(crate) async fn refresh_lock(&self, app: &AppScope, handle: &LockHandle, seconds: u32) -> Result<bool> {
        let result = async {
            let Some(mut lock) = self.held(app, handle)? else {
                return Ok(false);
            };
            let session = self.live().await?;
            match session
                .storage()
                .refresh_lock(&mut lock, Duration::from_secs(seconds.into()))
                .await
            {
                Ok(()) => {
                    self.locks().insert(handle.id.clone(), lock);
                    Ok(true)
                }
                Err(error) if matches!(http_status(&error), Some(409 | 412)) => {
                    self.locks().remove(&handle.id);
                    Ok(false)
                }
                Err(error) => Err(error.into()),
            }
        }
        .await;
        self.check(result).await
    }

    /// A lock already gone counts as released.
    pub(crate) async fn unlock(&self, app: &AppScope, handle: &LockHandle) -> Result<()> {
        let result = async {
            let Some(lock) = self.held(app, handle)? else {
                return Ok(());
            };
            let session = self.live().await?;
            self.locks().remove(&handle.id);
            match session.storage().unlock(&lock).await {
                Ok(()) => Ok(()),
                Err(error) if matches!(http_status(&error), Some(409 | 412)) => Ok(()),
                Err(error) => Err(error.into()),
            }
        }
        .await;
        self.check(result).await
    }
}

impl Drop for Sessions {
    fn drop(&mut self) {
        for flow in self.flows().values() {
            flow.task.abort();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pubky::pkarr::Keypair;

    #[test]
    fn relays_are_https_or_on_this_machine() {
        let allowed = |url: &str| relay_allowed(&url::Url::parse(url).unwrap());
        assert!(allowed("https://httprelay.pubky.app/inbox"));
        assert!(allowed("http://localhost:15412/inbox"));
        assert!(allowed("http://127.0.0.1:15412/inbox"));
        assert!(allowed("http://[::1]:15412/inbox"));
        assert!(!allowed("http://httprelay.pubky.app/inbox"));
        assert!(!allowed("http://localhost.example.org/inbox"));
        assert!(!allowed("ftp://localhost/inbox"));
    }

    const SOCIAL: AppScope = AppScope {
        label: "social",
        write_prefixes: &["/pub/pubky.app/", "/priv/social/"],
        service_origins: &[],
    };

    #[test]
    fn the_grant_asks_for_every_hosted_prefix() {
        let market = AppScope {
            label: "market",
            write_prefixes: &["/pub/market/"],
            service_origins: &[],
        };
        let capabilities = capabilities_for(&[SOCIAL, market]).unwrap().to_string();
        for prefix in ["/pub/pubky.app/:rw", "/priv/social/:rw", "/pub/market/:rw"] {
            assert!(capabilities.contains(prefix), "{capabilities}");
        }
    }

    #[test]
    fn owned_paths_are_plain_and_scoped() {
        let user = Keypair::random().public_key().to_z32();
        assert_eq!(
            owned_path(&format!("pubky://{user}/pub/pubky.app/My%20File.txt"), &SOCIAL).unwrap(),
            (user.clone(), "/pub/pubky.app/My File.txt".to_string())
        );
        assert!(matches!(
            owned_path(&format!("pubky://{user}/pub/market/x"), &SOCIAL),
            Err(Error::OutOfScope(..))
        ));
        // Decoding must not smuggle a climb past the scope check.
        assert!(owned_path(&format!("pubky://{user}/pub/pubky.app/%2E%2E/market/x"), &SOCIAL).is_err());
        assert!(owned_path(&format!("pubky://{user}/pub/pubky.app/x?y=1"), &SOCIAL).is_err());
        assert!(owned_path(&format!("https://{user}/storage/{user}/pub/pubky.app/x"), &SOCIAL).is_err());
    }

    #[test]
    fn write_statuses_are_answers_and_429_is_an_error() {
        let server = |status: u16| {
            Err(pubky::Error::Request(RequestError::Server {
                status: reqwest::StatusCode::from_u16(status).unwrap(),
                message: String::new(),
                retry_after: Some(Duration::from_secs(2)),
            }))
        };
        assert_eq!(status_of(server(412)).unwrap().status, 412);
        assert_eq!(status_of(server(423)).unwrap().status, 423);
        assert!(matches!(
            status_of(server(429)),
            Err(Error::RateLimited {
                retry_after_ms: Some(2000)
            })
        ));
    }

    #[test]
    fn a_refused_restore_ends_the_session_and_a_network_failure_does_not() {
        let server = |status: u16| {
            pubky::Error::Request(RequestError::Server {
                status: reqwest::StatusCode::from_u16(status).unwrap(),
                message: String::new(),
                retry_after: None,
            })
        };
        assert!(refused(&server(401)));
        assert!(refused(&server(403)));
        assert!(!refused(&server(503)));
        assert!(!refused(&pubky::Error::Request(RequestError::Validation {
            message: String::new()
        })));
    }
}
