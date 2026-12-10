//! Arti behind a SOCKS5 listener on loopback, so the SDK's reqwest clients reach Tor through a proxy URL.
//!
//! The SOCKS username names the homeserver and maps to one Arti isolation token, giving each homeserver its own
//! circuit. The password is random per launch so other local processes cannot use this Tor client.

use arti_client::TorClient;
use tokio::sync::{OnceCell, RwLock};
use tor_rtcompat::PreferredRuntime;

use crate::{Error, Result, TorMode, TorStatus};

#[derive(Debug)]
pub(crate) struct SocksListener {
    pub(crate) port: u16,
    pub(crate) password: String,
}

#[derive(Default)]
pub(crate) struct Tor {
    pub(crate) status: RwLock<TorStatus>,
    client: OnceCell<TorClient<PreferredRuntime>>,
    listener: OnceCell<SocksListener>,
}

impl Tor {
    pub(crate) async fn status(&self) -> TorStatus {
        self.status.read().await.clone()
    }

    pub(crate) async fn set_mode(&self, mode: TorMode) -> Result<()> {
        self.status.write().await.mode = mode;
        // Rebuilding the SDK clients with or without the proxy, and starting Arti on first need, comes here.
        Err(Error::NotImplemented("tor mode switch"))
    }

    /// `socks5h://<homeserver>:<password>@127.0.0.1:<port>` for `.onion` and ICANN hosts in Tor mode, `socks5://` for
    /// PubkyTLS endpoints whose IP pkarr already resolved.
    pub(crate) fn proxy_url(&self, _homeserver: &str, _remote_dns: bool) -> Option<String> {
        let _ = (&self.client, &self.listener);
        None
    }
}
