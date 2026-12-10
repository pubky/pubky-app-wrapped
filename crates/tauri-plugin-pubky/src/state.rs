use tokio::sync::RwLock;

use crate::{AppScope, Error, Result, tor::Tor};

/// One per process: every app window shares the SDK client, the Tor client and the session.
pub struct PubkyState {
    apps: Vec<AppScope>,
    pub(crate) sdk: pubky::Pubky,
    pub(crate) session: RwLock<Option<pubky::PubkySession>>,
    pub(crate) tor: Tor,
}

impl PubkyState {
    pub fn new(apps: Vec<AppScope>) -> Result<Self> {
        // The SDK gains its proxy once Tor is up; see ARCHITECTURE section 5 for the builder option it needs upstream.
        Ok(Self {
            apps,
            sdk: pubky::Pubky::new()?,
            session: RwLock::new(None),
            tor: Tor::default(),
        })
    }

    /// The app behind the calling window.
    pub(crate) fn app(&self, label: &str) -> Result<&AppScope> {
        self.apps
            .iter()
            .find(|app| app.label == label)
            .ok_or_else(|| Error::UnknownApp(label.to_string()))
    }
}
