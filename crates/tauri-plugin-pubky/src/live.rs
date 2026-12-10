//! Reads against real homeservers. Ignored by default; each test names the variables it needs.
//!
//! - `PUBKY_LIVE_USER`: a user on a public homeserver. With `PUBKY_LIVE_PATH`, a file that user has, the read must
//!   return it; without, `/pub/social/v1/profile.json` is read and any status passes.
//! - `PUBKY_LIVE_ONION_USER`: a user whose homeserver publishes only an onion endpoint (`endpoint_mode = "tor_only"`),
//!   so nothing but Arti can answer; needs the real Tor network.
//! - `PUBKY_LIVE_ONION_URL`: an onion site to fetch after a cold Arti bootstrap (default: the Tor Project's).
//! - `PUBKY_LIVE_RELAYS` (comma separated) and `PUBKY_LIVE_BOOTSTRAP` (`host:port`, comma separated) point pkarr at
//!   a testnet, such as the onion testbed's `http://localhost:15411` and `localhost:6881`.
//!
//! In a Docker container Arti refuses its state dir unless `ARTI_FS_DISABLE_PERMISSION_CHECKS=1`.
//!
//! `cargo test -p tauri-plugin-pubky live -- --ignored --nocapture`

use std::{
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};

use crate::{
    EventPageRequest, GetRequest, Priority, TorMode, UserCursor,
    frame::Fetched,
    net::{PkarrConfig, Transport, icann_client},
    tor::Tor,
};

/// torproject.org's onion service.
const TOR_PROJECT_ONION: &str = "http://2gzyxa5ihm7nsggfxnu52rck2vv4rvmdlkiu3zzui5du4xyclen53wid.onion/";

fn env(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|value| !value.is_empty())
}

fn list(name: &str) -> Option<Vec<String>> {
    env(name).map(|value| value.split(',').map(|item| item.trim().to_string()).collect())
}

fn transport() -> (Arc<Tor>, Transport) {
    crate::install_crypto();
    let tor = Arc::new(Tor::new().unwrap());
    let config = PkarrConfig {
        relays: list("PUBKY_LIVE_RELAYS"),
        bootstrap: list("PUBKY_LIVE_BOOTSTRAP"),
    };
    let net = Transport::new(tor.clone(), config).unwrap();
    (tor, net)
}

fn get(url: String) -> GetRequest {
    GetRequest {
        url,
        fresh: true,
        max_bytes: Some(1024 * 1024),
        timeout_ms: Some(120_000),
        priority: Priority::Auto,
        request_id: None,
    }
}

/// Resolves the user, reads one event page from their homeserver and one file both ways.
async fn read_path(net: &Transport, user: &str) {
    let resolved = net
        .resolve(user)
        .await
        .unwrap()
        .expect("the user publishes a homeserver");
    println!(
        "{user} is on {} (signed at {} us)",
        resolved.homeserver, resolved.signed_at
    );

    let page = net
        .read_events(&EventPageRequest {
            homeserver: resolved.homeserver.clone(),
            users: vec![UserCursor {
                user: user.to_string(),
                cursor: None,
            }],
            paths: vec!["/pub/".into()],
            limit: 5,
            reverse: false,
            request_id: None,
        })
        .await
        .unwrap();
    println!("event page: {} bytes", page.len());

    let named = env("PUBKY_LIVE_PATH");
    let path = named.clone().unwrap_or_else(|| "/pub/social/v1/profile.json".into());
    let owner_addressed = format!("pubky://{user}{path}");
    let homeserver_addressed = format!("https://{}/storage/{user}{path}", resolved.homeserver);
    let answers = net
        .get_many(vec![get(owner_addressed), get(homeserver_addressed)])
        .await;
    let mut bodies = Vec::new();
    for answer in answers {
        match answer {
            Fetched::Response { status, body } => {
                println!("{status}: {} bytes", body.len());
                bodies.push((status, body));
            }
            other => panic!("read failed: {other:?}"),
        }
    }
    // A path the user is known to have must come back whole, the same both ways.
    if named.is_some() {
        assert_eq!(bodies[0].0, 200, "{path}");
        assert!(!bodies[0].1.is_empty(), "{path} came back empty");
        assert_eq!(bodies[0], bodies[1], "both addressings read the same file");
        println!("{path}: {}", String::from_utf8_lossy(&bodies[0].1));
    }
}

/// Waits for Arti to carry traffic, printing progress, and returns how long it took.
async fn bootstrapped(tor: &Tor) -> Duration {
    let started = Instant::now();
    let mut last = None;
    tokio::time::timeout(Duration::from_secs(300), async {
        while !tor.status().ready {
            let status = tor.status();
            if last != Some((status.bootstrap, status.error.clone())) {
                println!(
                    "arti {:>3}% at {:.1} s {}",
                    status.bootstrap,
                    started.elapsed().as_secs_f64(),
                    status.error.clone().unwrap_or_default()
                );
                last = Some((status.bootstrap, status.error));
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    })
    .await
    .expect("Arti bootstraps within five minutes");
    let took = started.elapsed();
    println!("arti ready after {:.1} s", took.as_secs_f64());
    took
}

/// A cold bootstrap from an empty state dir, then one onion fetch through the plugin's SOCKS listener, as a page
/// read of an onion homeserver would go.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the Tor network"]
async fn live_arti_onion_site() {
    let url = env("PUBKY_LIVE_ONION_URL").unwrap_or_else(|| TOR_PROJECT_ONION.into());
    crate::install_crypto();
    let tor = Arc::new(Tor::new().unwrap());
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/arti-live-cold");
    let _ = std::fs::remove_dir_all(&dir);
    tokio::spawn(tor.clone().run(dir));
    let cold = bootstrapped(&tor).await;

    let client = icann_client(Some(tor.endpoint())).unwrap();
    let started = Instant::now();
    let response = client
        .get(&url)
        .timeout(Duration::from_secs(180))
        .send()
        .await
        .unwrap_or_else(|e| panic!("{url}: {}", crate::net::describe(&e)));
    let status = response.status();
    let body = response.bytes().await.unwrap();
    println!(
        "cold bootstrap {:.1} s; {url} answered {status} with {} bytes in {:.1} s",
        cold.as_secs_f64(),
        body.len(),
        started.elapsed().as_secs_f64()
    );
    assert!(status.is_success(), "{url}: {status}");
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the network and PUBKY_LIVE_USER"]
async fn live_public_homeserver() {
    let user = env("PUBKY_LIVE_USER").expect("set PUBKY_LIVE_USER");
    let (_tor, net) = transport();
    read_path(&net, &user).await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the Tor network and PUBKY_LIVE_ONION_USER"]
async fn live_onion_homeserver() {
    let user = env("PUBKY_LIVE_ONION_USER").expect("set PUBKY_LIVE_ONION_USER");
    let (tor, net) = transport();
    // Kept across runs, so the second run starts warm.
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/arti-live");
    tokio::spawn(tor.clone().run(dir));
    bootstrapped(&tor).await;

    let path = env("PUBKY_LIVE_PATH").unwrap_or_else(|| "/pub/social/v1/profile.json".into());
    net.set_mode(TorMode::Off).unwrap();
    let off = net.get(&get(format!("pubky://{user}{path}"))).await;
    assert!(matches!(off, Fetched::Unreachable(_)), "with Tor off: {off:?}");
    net.set_mode(TorMode::OnionOnly).unwrap();
    read_path(&net, &user).await;
}
