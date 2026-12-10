use serde::{Deserialize, Serialize};

/// The session as the page sees it. Never carries a secret.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SessionView {
    pub pubky: String,
    pub homeserver: String,
    pub capabilities: String,
    pub client_id: String,
    pub grant_id: Option<String>,
    /// When the grant expires, Unix seconds.
    pub expires_at: Option<u64>,
    /// False when no OS credential store took the credential: the session ends with the process.
    #[serde(default)]
    pub persisted: bool,
}

#[derive(Debug, Clone, Copy, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum AuthPurpose {
    Signin,
    Signup,
    Upgrade,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct XCallback {
    pub source: String,
    pub success: String,
    pub error: String,
    pub cancel: String,
}

/// Capabilities are not chosen by the page: the plugin requests the union of the hosted apps' grants.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AuthRequest {
    pub purpose: AuthPurpose,
    /// The homeserver public key a signup creates the account on.
    pub homeserver: Option<String>,
    /// The HTTP relay inbox base; the Rust SDK's default when absent.
    pub relay: Option<String>,
    pub invite_code: Option<String>,
    pub expected_signer: Option<String>,
    pub x_callback: Option<XCallback>,
    #[serde(default)]
    pub fresh: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AuthStarted {
    pub flow_id: String,
    pub authorization_url: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum AuthEvent {
    Approved { session: SessionView },
    Failed { code: String, message: String },
    Canceled,
}

#[derive(Debug, Clone, Copy, Deserialize, Serialize, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Priority {
    #[default]
    Auto,
    Low,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GetRequest {
    pub url: String,
    #[serde(default)]
    pub fresh: bool,
    pub max_bytes: Option<u64>,
    pub timeout_ms: Option<u64>,
    #[serde(default)]
    pub priority: Priority,
    pub request_id: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UrlRequest {
    pub url: String,
    pub lock: Option<LockHandle>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListRequest {
    pub url: String,
    pub cursor: Option<String>,
    pub limit: Option<u16>,
    #[serde(default)]
    pub reverse: bool,
    #[serde(default)]
    pub shallow: bool,
}

/// A call to a service the app's config names; the raw body is the request body.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServiceRequest {
    pub url: String,
    pub method: Option<String>,
    #[serde(default)]
    pub headers: std::collections::BTreeMap<String, String>,
}

/// The page's answer to a media request; no `mime` means it has nothing for that path.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MediaResponse {
    pub id: String,
    pub mime: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileSaveRequest {
    pub name: String,
    pub mime: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StatusResult {
    pub status: u16,
}

/// Opaque to the page: the plugin finds the SDK lock behind `id`.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LockHandle {
    pub url: String,
    pub id: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(untagged)]
pub enum LockResult {
    Held(LockHandle),
    State(&'static str),
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UserCursor {
    pub user: String,
    pub cursor: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EventPageRequest {
    pub homeserver: String,
    pub users: Vec<UserCursor>,
    pub paths: Vec<String>,
    pub limit: u16,
    #[serde(default)]
    pub reverse: bool,
    pub request_id: Option<String>,
}

/// A live `/events-stream` of one user's public paths.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EventSubscription {
    pub user: String,
    pub cursor: Option<String>,
    pub paths: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ResolvedHomeserver {
    pub homeserver: String,
    /// Microseconds, from the signed packet.
    pub signed_at: u64,
}

#[derive(Debug, Clone, Copy, Deserialize, Serialize, Default, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum TorMode {
    #[default]
    OnionOnly,
    Everything,
    Off,
}

/// Where sign-in and owned-storage traffic goes. It runs on the Rust SDK, which takes no proxy yet, so it is direct
/// whatever the mode, and refused in "everything" rather than leaking outside Tor.
#[derive(Debug, Clone, Copy, Serialize, Default, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum SessionTraffic {
    #[default]
    Direct,
    Refused,
}

impl SessionTraffic {
    pub fn for_mode(mode: TorMode) -> Self {
        match mode {
            TorMode::Everything => SessionTraffic::Refused,
            TorMode::OnionOnly | TorMode::Off => SessionTraffic::Direct,
        }
    }
}

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct TorStatus {
    pub mode: TorMode,
    pub bootstrap: u8,
    pub ready: bool,
    pub error: Option<String>,
    pub session_traffic: SessionTraffic,
}
