use serde::{Serialize, Serializer};

pub type Result<T> = std::result::Result<T, Error>;

/// Errors as the page sees them: `kind` is what the TS adapter branches on.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("not implemented yet: {0}")]
    NotImplemented(&'static str),
    #[error("no session")]
    NoSession,
    #[error("window {0} may not write {1}")]
    OutOfScope(String, String),
    #[error("unknown window {0}")]
    UnknownApp(String),
    #[error("invalid input: {0}")]
    InvalidInput(String),
    #[error("homeserver unreachable: {0}")]
    Unreachable(String),
    #[error("rate limited")]
    RateLimited { retry_after_ms: Option<u64> },
    #[error("larger than maxBytes")]
    TooLarge,
    #[error("internal: {0}")]
    Internal(String),
    #[error(transparent)]
    Sdk(#[from] pubky::Error),
}

impl Error {
    fn kind(&self) -> &'static str {
        match self {
            Error::NotImplemented(_) => "not-implemented",
            Error::NoSession => "no-session",
            Error::OutOfScope(..) => "out-of-scope",
            Error::UnknownApp(_) => "unknown-app",
            Error::InvalidInput(_) => "invalid-input",
            Error::Unreachable(_) => "unreachable",
            Error::RateLimited { .. } => "rate-limited",
            Error::TooLarge => "too-large",
            Error::Internal(_) => "internal",
            Error::Sdk(_) => "sdk",
        }
    }
}

impl Serialize for Error {
    fn serialize<S: Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;
        let mut s = serializer.serialize_struct("Error", 3)?;
        s.serialize_field("kind", self.kind())?;
        s.serialize_field("message", &self.to_string())?;
        let retry_after_ms = match self {
            Error::RateLimited { retry_after_ms } => *retry_after_ms,
            _ => None,
        };
        s.serialize_field("retryAfterMs", &retry_after_ms)?;
        s.end()
    }
}
