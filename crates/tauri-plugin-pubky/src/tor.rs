//! Arti behind a SOCKS5 listener on loopback, so plain reqwest clients reach Tor through a proxy URL.
//!
//! The SOCKS username names the target host and maps to one Arti isolation token, giving each homeserver its own
//! circuit. The password is random per launch so other local processes cannot use this Tor client.

use std::{
    collections::HashMap,
    net::{Ipv4Addr, SocketAddr},
    path::PathBuf,
    sync::{Arc, Mutex, OnceLock},
    time::Duration,
};

use arti_client::{
    IsolationToken, StreamPrefs, TorAddr, TorClient,
    config::{BoolOrAuto, TorClientConfigBuilder},
    isolation::Isolation,
};
use futures_util::StreamExt;
use tauri::ipc::Channel;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    sync::watch,
};
use tor_rtcompat::PreferredRuntime;
use tor_socksproto::{Buffer, Handshake, NextStep, SocksAddr, SocksAuth, SocksCmd, SocksProxyHandshake, SocksStatus};

use crate::{Error, Result, SessionTraffic, TorMode, TorStatus};

/// A slow or silent local client must not hold a task forever.
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);

/// Where the listener is and the secret it asks for.
#[derive(Debug, Clone)]
pub(crate) struct SocksEndpoint {
    pub(crate) port: u16,
    pub(crate) password: String,
}

pub(crate) struct Tor {
    status: watch::Sender<TorStatus>,
    client: OnceLock<Arc<TorClient<PreferredRuntime>>>,
    endpoint: SocksEndpoint,
    /// Bound at construction so the port is known before any client is built; served once the runtime runs.
    listener: Mutex<Option<std::net::TcpListener>>,
    circuits: Mutex<HashMap<Vec<u8>, IsolationToken>>,
}

impl Tor {
    pub(crate) fn new() -> Result<Self> {
        let listener = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).map_err(internal)?;
        listener.set_nonblocking(true).map_err(internal)?;
        let port = listener.local_addr().map_err(internal)?.port();
        let mut secret = [0u8; 16];
        getrandom::fill(&mut secret).map_err(internal)?;
        Ok(Self {
            status: watch::channel(TorStatus::default()).0,
            client: OnceLock::new(),
            endpoint: SocksEndpoint {
                port,
                password: secret.iter().map(|b| format!("{b:02x}")).collect(),
            },
            listener: Mutex::new(Some(listener)),
            circuits: Mutex::new(HashMap::new()),
        })
    }

    pub(crate) fn endpoint(&self) -> &SocksEndpoint {
        &self.endpoint
    }

    pub(crate) fn status(&self) -> TorStatus {
        self.status.borrow().clone()
    }

    pub(crate) fn mode(&self) -> TorMode {
        self.status.borrow().mode
    }

    pub(crate) fn set_mode(&self, mode: TorMode) {
        self.status.send_modify(|status| {
            status.mode = mode;
            status.session_traffic = SessionTraffic::for_mode(mode);
        });
    }

    /// Sends the current status, then every change, until the page drops the channel.
    pub(crate) fn watch(&self, channel: Channel<TorStatus>) {
        let mut changes = self.status.subscribe();
        tauri::async_runtime::spawn(async move {
            loop {
                let status = changes.borrow_and_update().clone();
                if channel.send(status).is_err() || changes.changed().await.is_err() {
                    break;
                }
            }
        });
    }

    /// Serves the listener and bootstraps Arti from `dir`, kept across launches so the next start is warm.
    pub(crate) async fn run(self: Arc<Self>, dir: PathBuf) {
        tokio::spawn(self.clone().serve());
        if let Err(error) = self.bootstrap(dir).await {
            self.status.send_modify(|status| {
                status.ready = false;
                status.error = Some(error);
            });
        }
    }

    async fn bootstrap(&self, dir: PathBuf) -> std::result::Result<(), String> {
        #[allow(unused_mut, reason = "only Android changes the defaults")]
        let mut config = TorClientConfigBuilder::from_directories(dir.join("state"), dir.join("cache"));
        // Android's app dirs sit under system-owned parents that the permission check refuses; the OS sandbox
        // already keeps other apps out.
        #[cfg(target_os = "android")]
        config.storage().permissions().dangerously_trust_everyone();
        let config = config.build().map_err(|e| e.to_string())?;
        let client = TorClient::builder()
            .config(config)
            .create_unbootstrapped_async()
            .await
            .map_err(|e| e.to_string())?;
        let mut events = client.bootstrap_events();
        let _ = self.client.set(client.clone());

        let status = self.status.clone();
        tokio::spawn(async move {
            while let Some(event) = events.next().await {
                status.send_modify(|s| {
                    s.bootstrap = (event.as_frac() * 100.0).round().clamp(0.0, 100.0) as u8;
                    s.ready = event.ready_for_traffic();
                    s.error = event.blocked().map(|b| b.message().to_string());
                });
            }
        });
        client.bootstrap().await.map_err(|e| e.to_string())
    }

    async fn serve(self: Arc<Self>) {
        let Some(listener) = self.listener.lock().unwrap_or_else(|e| e.into_inner()).take() else {
            return;
        };
        let listener = match TcpListener::from_std(listener) {
            Ok(listener) => listener,
            Err(error) => {
                self.status
                    .send_modify(|s| s.error = Some(format!("SOCKS listener: {error}")));
                return;
            }
        };
        while let Ok((stream, _)) = listener.accept().await {
            let tor = self.clone();
            tokio::spawn(async move {
                let _ = tor.relay(stream).await;
            });
        }
    }

    /// One SOCKS connection: handshake, password check, then bytes both ways through an Arti stream.
    async fn relay(&self, mut stream: TcpStream) -> std::result::Result<(), Box<dyn std::error::Error + Send + Sync>> {
        let request = tokio::time::timeout(HANDSHAKE_TIMEOUT, async {
            let mut handshake = SocksProxyHandshake::new();
            // Precise reads: the client sends nothing after its request until we answer, so nothing is read ahead.
            let mut buffer = Buffer::new_precise();
            loop {
                match handshake.step(&mut buffer)? {
                    NextStep::Send(data) => stream.write_all(&data).await?,
                    NextStep::Recv(mut recv) => {
                        let read = stream.read(recv.buf()).await?;
                        recv.note_received(read)?;
                    }
                    NextStep::Finished(done) => {
                        return Ok::<_, Box<dyn std::error::Error + Send + Sync>>(done.into_output()?);
                    }
                }
            }
        })
        .await??;

        let username = match request.auth() {
            SocksAuth::Username(username, password) if self.authorized(password) => username.clone(),
            _ => {
                stream
                    .write_all(&request.reply(SocksStatus::NOT_ALLOWED, None)?)
                    .await?;
                return Ok(());
            }
        };
        if request.command() != SocksCmd::CONNECT {
            stream
                .write_all(&request.reply(SocksStatus::COMMAND_NOT_SUPPORTED, None)?)
                .await?;
            return Ok(());
        }
        let Some(client) = self.client.get() else {
            stream
                .write_all(&request.reply(SocksStatus::GENERAL_FAILURE, None)?)
                .await?;
            return Ok(());
        };

        let target = match request.addr() {
            SocksAddr::Hostname(host) => TorAddr::from((host.as_ref(), request.port())),
            // Only PubkyTLS endpoints arrive as IPs, resolved from a signed pkarr packet rather than DNS.
            SocksAddr::Ip(ip) => TorAddr::dangerously_from(SocketAddr::new(*ip, request.port())),
        };
        let isolation: Box<dyn Isolation> = Box::new(self.circuit(username));
        let mut prefs = StreamPrefs::new();
        prefs
            .set_isolation(isolation)
            .connect_to_onion_services(BoolOrAuto::Explicit(true));
        let tor_stream = match target {
            Ok(target) => client.connect_with_prefs(target, &prefs).await.ok(),
            Err(_) => None,
        };
        let Some(tor_stream) = tor_stream else {
            stream
                .write_all(&request.reply(SocksStatus::HOST_UNREACHABLE, None)?)
                .await?;
            return Ok(());
        };
        stream.write_all(&request.reply(SocksStatus::SUCCEEDED, None)?).await?;
        let mut tor_stream = Box::pin(tor_stream);
        tokio::io::copy_bidirectional(&mut stream, &mut tor_stream).await?;
        Ok(())
    }

    fn authorized(&self, password: &[u8]) -> bool {
        let expected = self.endpoint.password.as_bytes();
        // Constant time, so the password cannot be guessed byte by byte from response timing.
        expected.len() == password.len() && expected.iter().zip(password).fold(0, |acc, (a, b)| acc | (a ^ b)) == 0
    }

    fn circuit(&self, username: Vec<u8>) -> IsolationToken {
        *self
            .circuits
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .entry(username)
            .or_insert_with(IsolationToken::new)
    }
}

fn internal(error: impl std::fmt::Display) -> Error {
    Error::Internal(error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Runs the SOCKS5 greeting and username/password exchange, then a CONNECT; returns the reply code.
    async fn connect_reply(port: u16, password: &str) -> u8 {
        let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).await.unwrap();
        stream.write_all(&[5, 1, 2]).await.unwrap();
        let mut method = [0u8; 2];
        stream.read_exact(&mut method).await.unwrap();
        assert_eq!(method, [5, 2]);
        let user = b"example.onion";
        let mut auth = vec![1, user.len() as u8];
        auth.extend_from_slice(user);
        auth.push(password.len() as u8);
        auth.extend_from_slice(password.as_bytes());
        stream.write_all(&auth).await.unwrap();
        let mut auth_reply = [0u8; 2];
        stream.read_exact(&mut auth_reply).await.unwrap();
        let host = b"example.org";
        let mut connect = vec![5, 1, 0, 3, host.len() as u8];
        connect.extend_from_slice(host);
        connect.extend_from_slice(&443u16.to_be_bytes());
        stream.write_all(&connect).await.unwrap();
        let mut reply = [0u8; 2];
        stream.read_exact(&mut reply).await.unwrap();
        reply[1]
    }

    #[tokio::test]
    async fn listener_refuses_a_wrong_password() {
        let tor = Arc::new(Tor::new().unwrap());
        let port = tor.endpoint().port;
        tokio::spawn(tor.clone().serve());
        assert_eq!(
            connect_reply(port, "not-the-password").await,
            u8::from(SocksStatus::NOT_ALLOWED)
        );
    }

    #[tokio::test]
    async fn listener_fails_softly_before_arti_exists() {
        let tor = Arc::new(Tor::new().unwrap());
        let port = tor.endpoint().port;
        let password = tor.endpoint().password.clone();
        tokio::spawn(tor.clone().serve());
        assert_eq!(
            connect_reply(port, &password).await,
            u8::from(SocksStatus::GENERAL_FAILURE)
        );
    }

    #[test]
    fn each_host_keeps_its_own_circuit() {
        let tor = Tor::new().unwrap();
        let a = tor.circuit(b"a.onion".to_vec());
        assert_eq!(a, tor.circuit(b"a.onion".to_vec()));
        assert_ne!(a, tor.circuit(b"b.onion".to_vec()));
    }
}
