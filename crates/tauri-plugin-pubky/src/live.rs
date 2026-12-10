//! Reads against real homeservers. Ignored by default; each test names the variables it needs.
//!
//! - `PUBKY_LIVE_USER`: a user on a public homeserver, with a file at `PUBKY_LIVE_PATH`
//!   (default `/pub/pubky.app/profile.json`).
//! - `PUBKY_LIVE_ONION_USER`: a user whose homeserver publishes only an onion endpoint (`endpoint_mode = "tor_only"`),
//!   so nothing but Arti can answer; needs the real Tor network.
//! - `PUBKY_LIVE_RELAYS` (comma separated) and `PUBKY_LIVE_BOOTSTRAP` (`host:port`, comma separated) point pkarr at
//!   a testnet, such as the onion testbed's `http://localhost:15411` and `localhost:6881`.
//!
//! `cargo test -p tauri-plugin-pubky live -- --ignored --nocapture`

use std::{path::PathBuf, sync::Arc, time::Duration};

use crate::{
    EventPageRequest, GetRequest, Priority, TorMode, UserCursor,
    frame::Fetched,
    net::{PkarrConfig, Transport},
    tor::Tor,
};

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
        })
        .await
        .unwrap();
    println!("event page: {} bytes", page.len());

    let path = env("PUBKY_LIVE_PATH").unwrap_or_else(|| "/pub/pubky.app/profile.json".into());
    let owner_addressed = format!("pubky://{user}{path}");
    let homeserver_addressed = format!("https://{}/storage/{user}{path}", resolved.homeserver);
    let answers = net
        .get_many(vec![get(owner_addressed), get(homeserver_addressed)])
        .await;
    for answer in &answers {
        match answer {
            Fetched::Response { status, body } => println!("{status}: {} bytes", body.len()),
            other => panic!("read failed: {other:?}"),
        }
    }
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
    tokio::time::timeout(Duration::from_secs(300), async {
        while !tor.status().ready {
            if let Some(error) = tor.status().error.filter(|_| tor.status().bootstrap == 0) {
                println!("arti: {error}");
            }
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
    })
    .await
    .expect("Arti bootstraps within five minutes");
    println!("arti ready");

    let path = env("PUBKY_LIVE_PATH").unwrap_or_else(|| "/pub/pubky.app/profile.json".into());
    net.set_mode(TorMode::Off).unwrap();
    let off = net.get(&get(format!("pubky://{user}{path}"))).await;
    assert!(matches!(off, Fetched::Unreachable(_)), "with Tor off: {off:?}");
    net.set_mode(TorMode::OnionOnly).unwrap();
    read_path(&net, &user).await;
}
