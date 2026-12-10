use serde::{Deserialize, Serialize};

/// The session as the page sees it. Never carries a secret.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionView {
    pub pubky: String,
    pub homeserver: String,
    pub capabilities: String,
    pub client_id: String,
    pub grant_id: Option<String>,
    pub expires_at: Option<u64>,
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
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EventSubscription {
    pub user: String,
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

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct TorStatus {
    pub mode: TorMode,
    pub bootstrap: u8,
    pub ready: bool,
    pub error: Option<String>,
}
