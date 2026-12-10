use std::sync::Arc;

use crate::{
    AppScope, Error, Result,
    net::{PkarrConfig, Transport},
    tor::Tor,
};

/// One per process: every app window shares the Tor client, the transport and, later, the session.
pub struct PubkyState {
    apps: Vec<AppScope>,
    pub(crate) tor: Arc<Tor>,
    pub(crate) net: Transport,
}

impl PubkyState {
    pub fn new(apps: Vec<AppScope>) -> Result<Self> {
        let tor = Arc::new(Tor::new()?);
        let net = Transport::new(tor.clone(), PkarrConfig::default())?;
        Ok(Self { apps, tor, net })
    }

    /// The app behind the calling window.
    pub(crate) fn app(&self, label: &str) -> Result<&AppScope> {
        self.apps
            .iter()
            .find(|app| app.label == label)
            .ok_or_else(|| Error::UnknownApp(label.to_string()))
    }
}
