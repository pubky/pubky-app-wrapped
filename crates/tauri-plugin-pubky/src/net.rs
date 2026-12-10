//! Public reads over reqwest and pkarr, each request routed direct or through Arti by host and Tor mode.
//!
//! Built here instead of on the Rust SDK because SDK 0.20 builds its reqwest clients inside and takes no proxy, and
//! has no onion transport, so it can neither reach an onion homeserver nor keep clearnet reads inside Tor. When the
//! SDK gains both, these reads can move onto it.

use std::{
    collections::HashMap,
    future::Future,
    sync::{Arc, Mutex, RwLock},
    time::{Duration, Instant},
};

use futures_util::{StreamExt, stream};
use pubky::pkarr::{self, ResolvePolicy, SignedPacket, dns::rdata::RData, errors::ResolveError};
use reqwest::{Url, header::HeaderMap};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

use crate::{
    Error, EventPageRequest, GetRequest, ResolvedHomeserver, Result, TorMode,
    frame::Fetched,
    tor::{SocksEndpoint, Tor},
};

const USER_AGENT: &str = concat!("tauri-plugin-pubky/", env!("CARGO_PKG_VERSION"));
/// Short, so an unreachable PubkyTLS address falls back to the next endpoint quickly.
const DIRECT_CONNECT: Duration = Duration::from_secs(10);
/// Covers building a circuit, and a cold Arti bootstrap the first connect waits for.
const TOR_CONNECT: Duration = Duration::from_secs(90);
const DEFAULT_TIMEOUT: Duration = Duration::from_secs(60);
const DEFAULT_MAX_BYTES: u64 = 64 * 1024 * 1024;
const EVENTS_MAX_BYTES: u64 = 16 * 1024 * 1024;
/// How long a working endpoint is tried first before the published order applies again.
const GOOD_TARGET_TTL: Duration = Duration::from_secs(60);
/// Reads in flight per homeserver, shared by every batch and window.
const PER_HOST: usize = 8;
/// Reads in flight per batch, across hosts.
const PER_BATCH: usize = 64;
pub(crate) const MAX_BATCH: usize = 4096;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum HostKind {
    Onion,
    /// A z32 public key: PubkyTLS to the address its pkarr packet names.
    Pkarr,
    Icann,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Route {
    Direct,
    Tor,
    Refused,
}

pub(crate) fn host_kind(host: &str) -> HostKind {
    let host = host.trim_end_matches('.');
    if host.to_ascii_lowercase().ends_with(".onion") {
        HostKind::Onion
    } else if is_key(host) {
        HostKind::Pkarr
    } else {
        HostKind::Icann
    }
}

pub(crate) fn route(mode: TorMode, kind: HostKind) -> Route {
    match (mode, kind) {
        (TorMode::Off, HostKind::Onion) => Route::Refused,
        (_, HostKind::Onion) | (TorMode::Everything, _) => Route::Tor,
        _ => Route::Direct,
    }
}

/// The proxy for one request through Arti. The username names the host, so each host gets its own circuit.
/// PubkyTLS keys go as `socks5`: reqwest resolves them through pkarr and hands Arti the signed IP; everything else
/// goes as `socks5h` so no name reaches a local resolver.
pub(crate) fn proxy_url(socks: &SocksEndpoint, url: &Url) -> Option<Url> {
    let host = url.host_str()?;
    let scheme = if host_kind(host) == HostKind::Pkarr {
        "socks5"
    } else {
        "socks5h"
    };
    let mut proxy = Url::parse(&format!("{scheme}://127.0.0.1:{}", socks.port)).ok()?;
    proxy.set_username(host).ok()?;
    proxy.set_password(Some(&socks.password)).ok()?;
    Some(proxy)
}

pub(crate) fn is_key(s: &str) -> bool {
    s.len() == 52 && pkarr::PublicKey::try_from(s).is_ok()
}

/// One way to reach a homeserver, from one of its published endpoints.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Target {
    PubkyTls,
    Icann {
        domain: String,
        port: Option<u16>,
    },
    /// Plain HTTP: the onion address already authenticates the server.
    Onion {
        host: String,
        port: u16,
    },
}

impl Target {
    fn kind(&self) -> HostKind {
        match self {
            Target::PubkyTls => HostKind::Pkarr,
            Target::Icann { .. } => HostKind::Icann,
            Target::Onion { .. } => HostKind::Onion,
        }
    }

    fn origin(&self, homeserver: &str) -> String {
        match self {
            Target::PubkyTls => format!("https://{homeserver}"),
            Target::Icann {
                domain,
                port: Some(port),
            } => format!("https://{domain}:{port}"),
            Target::Icann { domain, port: None } => format!("https://{domain}"),
            Target::Onion { host, port } => format!("http://{host}:{port}"),
        }
    }
}

/// The targets to try, in order, from the endpoints a homeserver published (target and port, in its priority order).
pub(crate) fn plan(published: &[(String, Option<u16>)], mode: TorMode) -> Vec<Target> {
    let mut targets: Vec<Target> = published
        .iter()
        .filter_map(|(target, port)| {
            let target = target.trim_end_matches('.');
            if target.is_empty() {
                Some(Target::PubkyTls)
            } else if host_kind(target) == HostKind::Onion {
                Some(Target::Onion {
                    host: target.to_ascii_lowercase(),
                    port: port.unwrap_or(80),
                })
            } else if is_key(target) {
                // A chain pkarr could not follow further.
                None
            } else {
                Some(Target::Icann {
                    domain: target.to_string(),
                    port: *port,
                })
            }
        })
        .filter(|target| route(mode, target.kind()) != Route::Refused)
        .collect();
    targets.dedup();
    if mode == TorMode::Everything {
        // Inside Tor an onion needs no exit relay, so it beats the clearnet endpoints there.
        targets.sort_by_key(|target| target.kind() != HostKind::Onion);
    }
    targets
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Authority {
    /// `https://<homeserver>/...`: the homeserver's own paths, such as `/events-stream` or `/storage/<user>/...`.
    Homeserver(String),
    /// `pubky://<user>/...`: the user's storage on whatever homeserver their packet names.
    User(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Address {
    pub(crate) authority: Authority,
    /// Path and query, starting with `/`.
    pub(crate) path: String,
}

pub(crate) fn parse_address(input: &str) -> Result<Address> {
    let invalid = || Error::InvalidInput(format!("not a pubky:// or homeserver URL: {input}"));
    let url = Url::parse(input).map_err(|_| invalid())?;
    if url.port().is_some() || !url.username().is_empty() || url.password().is_some() {
        return Err(invalid());
    }
    let host = url.host_str().unwrap_or_default();
    let authority = match (url.scheme(), host.strip_prefix("_pubky.")) {
        ("pubky", None) if is_key(host) => Authority::User(host.to_string()),
        ("https", Some(user)) if is_key(user) => Authority::User(user.to_string()),
        ("https", None) if is_key(host) => Authority::Homeserver(host.to_string()),
        _ => return Err(invalid()),
    };
    let mut path = match url.path() {
        "" => "/".to_string(),
        path => path.to_string(),
    };
    if let Some(query) = url.query() {
        path.push('?');
        path.push_str(query);
    }
    Ok(Address { authority, path })
}

/// One page of `/events-stream`, the same query the web app sends, so the page's decoder reads the answer as is.
pub(crate) fn events_path(request: &EventPageRequest) -> String {
    let mut query = url::form_urlencoded::Serializer::new(String::new());
    for user in &request.users {
        match &user.cursor {
            Some(cursor) => query.append_pair("user", &format!("{}:{cursor}", user.user)),
            None => query.append_pair("user", &user.user),
        };
    }
    query.append_pair("limit", &request.limit.to_string());
    if request.reverse {
        query.append_pair("reverse", "true");
    }
    for path in &request.paths {
        query.append_pair("path", path);
    }
    format!("/events-stream?{}", query.finish())
}

/// The target of the packet's first `_pubky` record, as the SDK reads it.
pub(crate) fn homeserver_in(packet: &SignedPacket) -> Option<String> {
    packet
        .resource_records("_pubky")
        .find_map(|record| match &record.rdata {
            RData::SVCB(svcb) => Some(svcb.target.to_string()),
            RData::HTTPS(https) => Some(https.0.target.to_string()),
            _ => None,
        })
        .map(|target| target.trim_end_matches('.').to_string())
        .filter(|target| is_key(target))
}

fn retry_after_ms(headers: &HeaderMap) -> Option<u64> {
    let mut values = headers.get_all(reqwest::header::RETRY_AFTER).iter();
    let value = values.next()?.to_str().ok()?.trim();
    if values.next().is_some() || value.is_empty() || !value.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    value.parse::<u64>().ok().map(|seconds| seconds.saturating_mul(1000))
}

/// The body, or `None` past `max` bytes, read no further than that.
async fn read_capped(mut response: reqwest::Response, max: u64) -> reqwest::Result<Option<Vec<u8>>> {
    if response.content_length().is_some_and(|len| len > max) {
        return Ok(None);
    }
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        if (body.len() + chunk.len()) as u64 > max {
            return Ok(None);
        }
        body.extend_from_slice(&chunk);
    }
    Ok(Some(body))
}

/// The error and its causes, since reqwest's own message hides why a connect failed.
fn describe(error: &dyn std::error::Error) -> String {
    let mut message = error.to_string();
    let mut source = error.source();
    while let Some(cause) = source {
        message.push_str(": ");
        message.push_str(&cause.to_string());
        source = cause.source();
    }
    message
}

/// Runs `f` over `items` with at most `concurrency` in flight, answers in item order.
pub(crate) async fn run_batch<T, F, Fut>(items: Vec<T>, concurrency: usize, f: F) -> Vec<Fut::Output>
where
    F: Fn(T) -> Fut,
    Fut: Future,
{
    let mut out: Vec<Option<Fut::Output>> = std::iter::repeat_with(|| None).take(items.len()).collect();
    let mut done = stream::iter(items.into_iter().enumerate())
        .map(|(index, item)| {
            let run = f(item);
            async move { (index, run.await) }
        })
        .buffer_unordered(concurrency.max(1));
    while let Some((index, output)) = done.next().await {
        out[index] = Some(output);
    }
    out.into_iter().flatten().collect()
}

/// A cap on reads in flight per host.
pub(crate) struct HostLimits {
    per_host: usize,
    hosts: Mutex<HashMap<String, Arc<Semaphore>>>,
}

impl HostLimits {
    pub(crate) fn new(per_host: usize) -> Self {
        Self {
            per_host,
            hosts: Mutex::new(HashMap::new()),
        }
    }

    pub(crate) async fn acquire(&self, host: &str) -> OwnedSemaphorePermit {
        let semaphore = self
            .hosts
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .entry(host.to_string())
            .or_insert_with(|| Arc::new(Semaphore::new(self.per_host)))
            .clone();
        semaphore
            .acquire_owned()
            .await
            .expect("host semaphores are never closed")
    }
}

/// Network settings that survive a mode switch; `None` keeps pkarr's defaults.
#[derive(Debug, Clone, Default)]
pub(crate) struct PkarrConfig {
    pub(crate) relays: Option<Vec<String>>,
    pub(crate) bootstrap: Option<Vec<String>>,
}

struct Clients {
    pubky_tls: reqwest::Client,
    icann: reqwest::Client,
}

impl Clients {
    /// Onions go over the ICANN client: plain HTTP needs no TLS config, and socks5h keeps the name off DNS.
    fn for_target(&self, target: &Target) -> &reqwest::Client {
        match target {
            Target::PubkyTls => &self.pubky_tls,
            Target::Icann { .. } | Target::Onion { .. } => &self.icann,
        }
    }
}

/// Everything that depends on the mode, rebuilt whole on a switch so no pooled connection outlives its mode.
struct Network {
    mode: TorMode,
    pkarr: pkarr::Client,
    direct: Clients,
    tor: Clients,
    good: Mutex<HashMap<String, (Instant, Target)>>,
}

impl Network {
    fn build(mode: TorMode, socks: &SocksEndpoint, config: &PkarrConfig) -> Result<Self> {
        let direct_icann = icann_client(None)?;
        let tor_icann = icann_client(Some(socks))?;
        let mut builder = pkarr::Client::builder();
        if let Some(relays) = &config.relays {
            builder.relays(relays).map_err(|e| Error::Internal(e.to_string()))?;
        }
        if let Some(bootstrap) = &config.bootstrap {
            builder.bootstrap(bootstrap);
        }
        // Relays get our ICANN client: the same roots on every platform, and through Arti in "everything".
        if mode == TorMode::Everything {
            // Mainline is UDP, which Tor does not carry, so lookups use relays only.
            builder.no_dht().reqwest_client(tor_icann.clone());
        } else {
            builder.reqwest_client(direct_icann.clone());
        }
        let pkarr = builder.build().map_err(|e| Error::Internal(e.to_string()))?;
        Ok(Self {
            mode,
            direct: Clients {
                pubky_tls: pubky_tls_client(&pkarr, None)?,
                icann: direct_icann,
            },
            tor: Clients {
                pubky_tls: pubky_tls_client(&pkarr, Some(socks))?,
                icann: tor_icann,
            },
            pkarr,
            good: Mutex::new(HashMap::new()),
        })
    }

    async fn homeserver(&self, address: &Address) -> Result<String> {
        let user = match &address.authority {
            Authority::Homeserver(homeserver) => return Ok(homeserver.clone()),
            Authority::User(user) => user,
        };
        let key = pkarr::PublicKey::try_from(user.as_str()).map_err(|e| Error::InvalidInput(e.to_string()))?;
        match self.pkarr.resolve(&key, ResolvePolicy::CacheFirst).await {
            Ok(packet) => {
                homeserver_in(&packet).ok_or_else(|| Error::Unreachable(format!("{user} names no homeserver")))
            }
            Err(ResolveError::NotFound) => Err(Error::Unreachable(format!("no pkarr packet for {user}"))),
            Err(error) => Err(Error::Unreachable(describe(&error))),
        }
    }

    async fn targets(&self, homeserver: &str) -> Result<Vec<Target>> {
        let mut endpoints = std::pin::pin!(self.pkarr.resolve_https_endpoints(homeserver));
        let mut published = Vec::new();
        while let Some(endpoint) = endpoints.next().await {
            published.push((endpoint.target().to_string(), endpoint.port()));
        }
        let mut targets = plan(&published, self.mode);
        if targets.is_empty() {
            let only_onion = published.iter().any(|(target, _)| host_kind(target) == HostKind::Onion);
            return Err(Error::Unreachable(if only_onion && self.mode == TorMode::Off {
                format!("homeserver {homeserver} is reachable only over Tor, which is off")
            } else {
                format!("homeserver {homeserver} publishes no usable endpoint")
            }));
        }
        let good = self
            .good
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(homeserver)
            .cloned();
        if let Some((at, good)) = good
            && at.elapsed() < GOOD_TARGET_TTL
            && let Some(index) = targets.iter().position(|target| *target == good)
        {
            let good = targets.remove(index);
            targets.insert(0, good);
        }
        Ok(targets)
    }

    /// Tries the homeserver's endpoints in order; only a failed connect moves on to the next.
    async fn send(
        &self,
        homeserver: &str,
        address: &Address,
        timeout: Duration,
        fresh: bool,
    ) -> Result<reqwest::Response> {
        let mut failure = String::new();
        for target in self.targets(homeserver).await? {
            let client = match route(self.mode, target.kind()) {
                Route::Direct => self.direct.for_target(&target),
                Route::Tor => self.tor.for_target(&target),
                Route::Refused => continue,
            };
            let mut request = client
                .get(format!("{}{}", target.origin(homeserver), address.path))
                .timeout(timeout);
            if let Authority::User(user) = &address.authority {
                request = request.header("pubky-host", user);
            }
            if fresh {
                request = request.header(reqwest::header::CACHE_CONTROL, "no-cache");
            }
            match request.send().await {
                Ok(response) => {
                    let mut good = self.good.lock().unwrap_or_else(|e| e.into_inner());
                    good.insert(homeserver.to_string(), (Instant::now(), target));
                    return Ok(response);
                }
                Err(error) if error.is_connect() => {
                    self.good.lock().unwrap_or_else(|e| e.into_inner()).remove(homeserver);
                    failure = describe(&error);
                }
                Err(error) => return Err(Error::Unreachable(describe(&error))),
            }
        }
        Err(Error::Unreachable(failure))
    }
}

fn with_route(builder: reqwest::ClientBuilder, socks: Option<&SocksEndpoint>) -> reqwest::ClientBuilder {
    let builder = builder.user_agent(USER_AGENT);
    match socks {
        None => builder.no_proxy().connect_timeout(DIRECT_CONNECT),
        Some(socks) => {
            let socks = socks.clone();
            builder
                .proxy(reqwest::Proxy::custom(move |url| proxy_url(&socks, url)))
                .connect_timeout(TOR_CONNECT)
        }
    }
}

fn icann_client(socks: Option<&SocksEndpoint>) -> Result<reqwest::Client> {
    // Mozilla roots rather than the platform verifier, which needs JNI setup on Android.
    let mut roots = rustls::RootCertStore::empty();
    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    let mut tls = rustls::ClientConfig::builder_with_provider(Arc::new(rustls::crypto::aws_lc_rs::default_provider()))
        .with_safe_default_protocol_versions()
        .map_err(|e| Error::Internal(e.to_string()))?
        .with_root_certificates(roots)
        .with_no_client_auth();
    tls.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()];
    with_route(reqwest::Client::builder().tls_backend_preconfigured(tls), socks)
        .build()
        .map_err(|e| Error::Internal(describe(&e)))
}

fn pubky_tls_client(pkarr: &pkarr::Client, socks: Option<&SocksEndpoint>) -> Result<reqwest::Client> {
    with_route(reqwest::ClientBuilder::from(pkarr.clone()), socks)
        .build()
        .map_err(|e| Error::Internal(describe(&e)))
}

impl From<Error> for Fetched {
    fn from(error: Error) -> Self {
        match error {
            Error::InvalidInput(message) => Fetched::Invalid(message),
            Error::RateLimited { retry_after_ms } => Fetched::RateLimited { retry_after_ms },
            Error::Unreachable(message) => Fetched::Unreachable(message),
            other => Fetched::Unreachable(other.to_string()),
        }
    }
}

/// The read path shared by every window.
pub(crate) struct Transport {
    tor: Arc<Tor>,
    config: PkarrConfig,
    network: RwLock<Arc<Network>>,
    limits: HostLimits,
}

impl Transport {
    pub(crate) fn new(tor: Arc<Tor>, config: PkarrConfig) -> Result<Self> {
        let network = Network::build(tor.mode(), tor.endpoint(), &config)?;
        Ok(Self {
            tor,
            config,
            network: RwLock::new(Arc::new(network)),
            limits: HostLimits::new(PER_HOST),
        })
    }

    fn network(&self) -> Arc<Network> {
        self.network.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub(crate) fn set_mode(&self, mode: TorMode) -> Result<()> {
        let network = Network::build(mode, self.tor.endpoint(), &self.config)?;
        *self.network.write().unwrap_or_else(|e| e.into_inner()) = Arc::new(network);
        self.tor.set_mode(mode);
        Ok(())
    }

    /// The newest packet the DHT and relays hold, not the first fresh one: an old packet a DHT node still serves
    /// would name a homeserver the user left.
    pub(crate) async fn resolve(&self, user: &str) -> Result<Option<ResolvedHomeserver>> {
        if !is_key(user) {
            return Err(Error::InvalidInput(format!("not a public key: {user}")));
        }
        let key = pkarr::PublicKey::try_from(user).map_err(|e| Error::InvalidInput(e.to_string()))?;
        match self.network().pkarr.resolve(&key, ResolvePolicy::NetworkOnly).await {
            Ok(packet) => Ok(homeserver_in(&packet).map(|homeserver| ResolvedHomeserver {
                homeserver,
                signed_at: packet.timestamp().as_u64(),
            })),
            Err(ResolveError::NotFound) => Ok(None),
            Err(error) => Err(Error::Unreachable(describe(&error))),
        }
    }

    pub(crate) async fn get(&self, request: &GetRequest) -> Fetched {
        let address = match parse_address(&request.url) {
            Ok(address) => address,
            Err(error) => return error.into(),
        };
        let network = self.network();
        let homeserver = match network.homeserver(&address).await {
            Ok(homeserver) => homeserver,
            Err(error) => return error.into(),
        };
        let _permit = self.limits.acquire(&homeserver).await;
        let timeout = request.timeout_ms.map_or(DEFAULT_TIMEOUT, Duration::from_millis);
        let response = match network.send(&homeserver, &address, timeout, request.fresh).await {
            Ok(response) => response,
            Err(error) => return error.into(),
        };
        let status = response.status().as_u16();
        if status == 429 {
            return Fetched::RateLimited {
                retry_after_ms: retry_after_ms(response.headers()),
            };
        }
        match read_capped(response, request.max_bytes.unwrap_or(DEFAULT_MAX_BYTES)).await {
            Ok(Some(body)) => Fetched::Response { status, body },
            Ok(None) => Fetched::TooLarge { status },
            Err(error) => Fetched::Unreachable(describe(&error)),
        }
    }

    pub(crate) async fn get_many(&self, requests: Vec<GetRequest>) -> Vec<Fetched> {
        run_batch(requests, PER_BATCH, |request| async move { self.get(&request).await }).await
    }

    pub(crate) async fn read_events(&self, request: &EventPageRequest) -> Result<Vec<u8>> {
        if let Some(bad) = std::iter::once(&request.homeserver)
            .chain(request.users.iter().map(|user| &user.user))
            .find(|key| !is_key(key))
        {
            return Err(Error::InvalidInput(format!("not a public key: {bad}")));
        }
        let address = Address {
            authority: Authority::Homeserver(request.homeserver.clone()),
            path: events_path(request),
        };
        let response = self
            .network()
            .send(&request.homeserver, &address, DEFAULT_TIMEOUT, true)
            .await?;
        let status = response.status();
        if status.as_u16() == 429 {
            return Err(Error::RateLimited {
                retry_after_ms: retry_after_ms(response.headers()),
            });
        }
        if !status.is_success() {
            let message = format!("homeserver answered {status}");
            return Err(if status.is_server_error() {
                Error::Unreachable(message)
            } else {
                Error::InvalidInput(message)
            });
        }
        read_capped(response, EVENTS_MAX_BYTES)
            .await
            .map_err(|e| Error::Unreachable(describe(&e)))?
            .ok_or_else(|| Error::Unreachable("event page over 16 MiB".into()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::UserCursor;
    use pkarr::{Keypair, dns::rdata::SVCB};
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn key() -> String {
        Keypair::random().public_key().to_z32()
    }

    const ONION: &str = "pubkytestonionaddressxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx.onion";

    #[test]
    fn routes_follow_the_mode_table() {
        use HostKind::*;
        use Route::{Direct, Refused};
        use TorMode::*;
        let table = [
            (OnionOnly, Onion, Route::Tor),
            (OnionOnly, Pkarr, Direct),
            (OnionOnly, Icann, Direct),
            (Everything, Onion, Route::Tor),
            (Everything, Pkarr, Route::Tor),
            (Everything, Icann, Route::Tor),
            (Off, Onion, Refused),
            (Off, Pkarr, Direct),
            (Off, Icann, Direct),
        ];
        for (mode, kind, expected) in table {
            assert_eq!(route(mode, kind), expected, "{mode:?} {kind:?}");
        }
    }

    #[test]
    fn hosts_are_classified() {
        assert_eq!(host_kind(ONION), HostKind::Onion);
        assert_eq!(host_kind("EXAMPLE.ONION."), HostKind::Onion);
        assert_eq!(host_kind(&key()), HostKind::Pkarr);
        assert_eq!(host_kind("homeserver.example.org"), HostKind::Icann);
        assert_eq!(host_kind("127.0.0.1"), HostKind::Icann);
    }

    #[test]
    fn proxy_urls_name_the_host_and_keep_names_off_local_dns() {
        let socks = SocksEndpoint {
            port: 9150,
            password: "secret".into(),
        };
        let onion = proxy_url(&socks, &Url::parse(&format!("http://{ONION}/events-stream")).unwrap()).unwrap();
        assert_eq!(onion.scheme(), "socks5h");
        assert_eq!(onion.username(), ONION);
        assert_eq!(onion.password(), Some("secret"));
        assert_eq!(onion.port(), Some(9150));
        assert_eq!(onion.host_str(), Some("127.0.0.1"));

        let icann = proxy_url(&socks, &Url::parse("https://homeserver.example.org/x").unwrap()).unwrap();
        assert_eq!(icann.scheme(), "socks5h");

        let homeserver = key();
        let pubky_tls = proxy_url(&socks, &Url::parse(&format!("https://{homeserver}/x")).unwrap()).unwrap();
        assert_eq!(pubky_tls.scheme(), "socks5");
        assert_eq!(pubky_tls.username(), homeserver);
    }

    fn published() -> Vec<(String, Option<u16>)> {
        vec![
            (".".into(), Some(6287)),
            ("homeserver.example.org".into(), None),
            (format!("{ONION}."), Some(80)),
        ]
    }

    #[test]
    fn onion_only_keeps_the_published_order() {
        assert_eq!(
            plan(&published(), TorMode::OnionOnly),
            vec![
                Target::PubkyTls,
                Target::Icann {
                    domain: "homeserver.example.org".into(),
                    port: None
                },
                Target::Onion {
                    host: ONION.into(),
                    port: 80
                },
            ]
        );
    }

    #[test]
    fn everything_prefers_the_onion() {
        let targets = plan(&published(), TorMode::Everything);
        assert_eq!(
            targets[0],
            Target::Onion {
                host: ONION.into(),
                port: 80
            }
        );
        assert_eq!(targets[1], Target::PubkyTls);
    }

    #[test]
    fn off_drops_onions_and_unfollowed_keys() {
        let mut published = published();
        published.push((key(), None));
        let targets = plan(&published, TorMode::Off);
        assert_eq!(targets.len(), 2);
        assert!(targets.iter().all(|target| target.kind() != HostKind::Onion));
        assert!(plan(&[(ONION.into(), None)], TorMode::Off).is_empty());
    }

    #[test]
    fn onion_targets_default_to_port_80_over_plain_http() {
        let targets = plan(&[(ONION.into(), None)], TorMode::OnionOnly);
        assert_eq!(targets[0].origin("unused"), format!("http://{ONION}:80"));
        let homeserver = key();
        assert_eq!(Target::PubkyTls.origin(&homeserver), format!("https://{homeserver}"));
    }

    #[test]
    fn addresses_accept_pubky_and_homeserver_urls_only() {
        let user = key();
        assert_eq!(
            parse_address(&format!("pubky://{user}/pub/pubky.app/profile.json")).unwrap(),
            Address {
                authority: Authority::User(user.clone()),
                path: "/pub/pubky.app/profile.json".into()
            }
        );
        assert_eq!(
            parse_address(&format!("https://_pubky.{user}/pub/a?x=1"))
                .unwrap()
                .authority,
            Authority::User(user.clone())
        );
        let address = parse_address(&format!("https://{user}/storage/{user}/pub/a")).unwrap();
        assert_eq!(address.authority, Authority::Homeserver(user.clone()));
        assert_eq!(address.path, format!("/storage/{user}/pub/a"));

        for bad in [
            "https://example.org/pub/a".to_string(),
            format!("http://{user}/pub/a"),
            format!("https://{user}:6287/pub/a"),
            "pubky://not-a-key/pub/a".to_string(),
            format!("file:///{user}"),
        ] {
            assert!(parse_address(&bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn event_pages_match_the_web_query() {
        let (homeserver, a, b) = (key(), key(), key());
        let request = EventPageRequest {
            homeserver,
            users: vec![
                UserCursor {
                    user: a.clone(),
                    cursor: Some("42".into()),
                },
                UserCursor {
                    user: b.clone(),
                    cursor: None,
                },
            ],
            paths: vec!["/pub/pubky.app/".into()],
            limit: 100,
            reverse: true,
        };
        assert_eq!(
            events_path(&request),
            format!("/events-stream?user={a}%3A42&user={b}&limit=100&reverse=true&path=%2Fpub%2Fpubky.app%2F")
        );
    }

    #[test]
    fn the_homeserver_and_signed_time_come_from_the_packet() {
        let user = Keypair::random();
        let homeserver = key();
        let packet = SignedPacket::builder()
            .https(
                "_pubky".try_into().unwrap(),
                SVCB::new(0, homeserver.as_str().try_into().unwrap()),
                3600,
            )
            .sign(&user)
            .unwrap();
        assert_eq!(homeserver_in(&packet), Some(homeserver));
        assert!(packet.timestamp().as_u64() > 1_700_000_000_000_000);

        let empty = SignedPacket::builder().sign(&user).unwrap();
        assert_eq!(homeserver_in(&empty), None);
    }

    #[test]
    fn retry_after_takes_one_delta_in_seconds() {
        let mut headers = HeaderMap::new();
        headers.insert(reqwest::header::RETRY_AFTER, "3".parse().unwrap());
        assert_eq!(retry_after_ms(&headers), Some(3000));
        headers.insert(
            reqwest::header::RETRY_AFTER,
            "Wed, 21 Oct 2015 07:28:00 GMT".parse().unwrap(),
        );
        assert_eq!(retry_after_ms(&headers), None);
        headers.append(reqwest::header::RETRY_AFTER, "3".parse().unwrap());
        assert_eq!(retry_after_ms(&headers), None);
    }

    #[tokio::test]
    async fn batches_answer_in_order_within_their_concurrency() {
        let running = AtomicUsize::new(0);
        let peak = AtomicUsize::new(0);
        let delays: Vec<u64> = vec![40, 5, 30, 1, 20, 10, 2, 15];
        let out = run_batch(delays.clone(), 3, |ms| {
            let (running, peak) = (&running, &peak);
            async move {
                let now = running.fetch_add(1, Ordering::SeqCst) + 1;
                peak.fetch_max(now, Ordering::SeqCst);
                tokio::time::sleep(Duration::from_millis(ms)).await;
                running.fetch_sub(1, Ordering::SeqCst);
                ms
            }
        })
        .await;
        assert_eq!(out, delays);
        assert_eq!(peak.load(Ordering::SeqCst), 3);
    }

    #[tokio::test]
    async fn hosts_have_separate_limits() {
        let limits = HostLimits::new(2);
        let _a1 = limits.acquire("a").await;
        let _a2 = limits.acquire("a").await;
        let blocked = tokio::time::timeout(Duration::from_millis(20), limits.acquire("a")).await;
        assert!(blocked.is_err(), "a third read to the same host waits");
        let other = tokio::time::timeout(Duration::from_millis(20), limits.acquire("b")).await;
        assert!(other.is_ok(), "another host does not wait");
    }

    /// A one-shot HTTP server answering `body` with the given headers.
    async fn serve_once(body: Vec<u8>, content_length: bool) -> Url {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut request = [0u8; 1024];
            let _ = stream.read(&mut request).await;
            let head = if content_length {
                format!(
                    "HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                    body.len()
                )
            } else {
                "HTTP/1.1 200 OK\r\nconnection: close\r\n\r\n".to_string()
            };
            let _ = stream.write_all(head.as_bytes()).await;
            let _ = stream.write_all(&body).await;
        });
        Url::parse(&format!("http://127.0.0.1:{port}/")).unwrap()
    }

    #[tokio::test]
    async fn bodies_stop_at_the_cap() {
        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        for content_length in [true, false] {
            let url = serve_once(vec![7; 100], content_length).await;
            let response = client.get(url).send().await.unwrap();
            assert_eq!(read_capped(response, 99).await.unwrap(), None, "{content_length}");
            let url = serve_once(vec![7; 100], content_length).await;
            let response = client.get(url).send().await.unwrap();
            assert_eq!(read_capped(response, 100).await.unwrap(), Some(vec![7; 100]));
        }
    }
}
