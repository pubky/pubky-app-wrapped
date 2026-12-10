use std::sync::Arc;

use pubky::{Pubky, PubkyHttpClient};

use crate::{
    AppScope, Error, Result,
    keychain::Keychain,
    media::Media,
    net::{PkarrConfig, Transport},
    session::{Sessions, capabilities_for},
    tor::Tor,
};

/// One per process: every app window shares the Tor client, the transport and the session.
pub struct PubkyState {
    apps: Vec<AppScope>,
    pub(crate) tor: Arc<Tor>,
    pub(crate) net: Transport,
    pub(crate) sessions: Arc<Sessions>,
    pub(crate) media: Media,
}

impl PubkyState {
    /// `client_id` is the identity signers show; `keychain_service` names the credential store entry.
    pub fn new(apps: Vec<AppScope>, client_id: &str, keychain_service: &str) -> Result<Self> {
        let tor = Arc::new(Tor::new()?);
        let net = Transport::new(tor.clone(), PkarrConfig::default())?;
        let client = PubkyHttpClient::new().map_err(|e| Error::Internal(e.to_string()))?;
        let sessions = Arc::new(Sessions::new(
            Pubky::with_client(client),
            client_id,
            capabilities_for(&apps)?,
            tor.clone(),
            Keychain::new(keychain_service),
        )?);
        Ok(Self {
            apps,
            tor,
            net,
            sessions,
            media: Media::new(),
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
