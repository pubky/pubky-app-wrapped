use pubky::errors::{CredentialRefreshError, RequestError};
use serde::{Serialize, Serializer};

pub type Result<T> = std::result::Result<T, Error>;

/// Errors as the page sees them: `kind` is what the TS adapter branches on.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("not implemented yet: {0}")]
    NotImplemented(&'static str),
    #[error("no session")]
    NoSession,
    #[error("the session ended: {0}")]
    SessionExpired(String),
    #[error("sign-in failed: {0}")]
    Auth(String),
    #[error("{1} is outside the scope of window {0}")]
    OutOfScope(String, String),
    #[error("unknown window {0}")]
    UnknownApp(String),
    #[error("invalid input: {0}")]
    InvalidInput(String),
    #[error("homeserver unreachable: {0}")]
    Unreachable(String),
    #[error("rate limited")]
    RateLimited { retry_after_ms: Option<u64> },
    #[error("homeserver answered {status}: {message}")]
    Http { status: u16, message: String },
    #[error("larger than maxBytes")]
    TooLarge,
    #[error("canceled")]
    Canceled,
    #[error(
        "sign-in and owned storage run on the Rust SDK, which cannot use Tor yet, so they are refused in \
         \"everything\" mode; switch to \"onion-only\" or \"off\""
    )]
    TorUnsupported,
    #[error("internal: {0}")]
    Internal(String),
    #[error("Rust SDK: {0}")]
    Sdk(String),
}

impl Error {
    pub(crate) fn kind(&self) -> &'static str {
        match self {
            Error::NotImplemented(_) => "not-implemented",
            Error::NoSession => "no-session",
            Error::SessionExpired(_) => "session-expired",
            Error::Auth(_) => "auth",
            Error::OutOfScope(..) => "out-of-scope",
            Error::UnknownApp(_) => "unknown-app",
            Error::InvalidInput(_) => "invalid-input",
            Error::Unreachable(_) => "unreachable",
            Error::RateLimited { .. } => "rate-limited",
            Error::Http { .. } => "http",
            Error::TooLarge => "too-large",
            Error::Canceled => "canceled",
            Error::TorUnsupported => "tor-unsupported",
            Error::Internal(_) => "internal",
            Error::Sdk(_) => "sdk",
        }
    }
}

impl From<pubky::Error> for Error {
    fn from(error: pubky::Error) -> Self {
        match error {
            pubky::Error::Request(RequestError::Transport(error)) => Error::Unreachable(crate::net::describe(&error)),
            pubky::Error::Request(RequestError::Server {
                status, retry_after, ..
            }) if status.as_u16() == 429 => Error::RateLimited {
                retry_after_ms: retry_after.map(|d| d.as_millis() as u64),
            },
            pubky::Error::Request(RequestError::Server { status, message, .. }) => Error::Http {
                status: status.as_u16(),
                message,
            },
            pubky::Error::Request(RequestError::Validation { message }) => Error::InvalidInput(message),
            pubky::Error::CredentialRefresh(CredentialRefreshError::Request {
                status: Some(status), ..
            }) if matches!(status.as_u16(), 401 | 403) => {
                Error::SessionExpired(format!("the homeserver refused to refresh it ({status})"))
            }
            pubky::Error::CredentialRefresh(error) => Error::Unreachable(error.to_string()),
            pubky::Error::Pkarr(error) => Error::Unreachable(error.to_string()),
            pubky::Error::Authentication(error) => Error::Auth(error.to_string()),
            other => Error::Sdk(other.to_string()),
        }
    }
}

impl Serialize for Error {
    fn serialize<S: Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;
        let mut s = serializer.serialize_struct("Error", 4)?;
        s.serialize_field("kind", self.kind())?;
        s.serialize_field("message", &self.to_string())?;
        let retry_after_ms = match self {
            Error::RateLimited { retry_after_ms } => *retry_after_ms,
            _ => None,
        };
        s.serialize_field("retryAfterMs", &retry_after_ms)?;
        let status = match self {
            Error::Http { status, .. } => Some(*status),
            _ => None,
        };
        s.serialize_field("status", &status)?;
        s.end()
    }
}
