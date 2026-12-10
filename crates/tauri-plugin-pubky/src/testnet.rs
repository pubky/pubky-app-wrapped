//! The session end to end against a local testnet with a test signer: grant flow, owned storage, locks, restart, a
//! sign-in pending across a restart, sign-out. Ignored by default; needs
//!
//! - the `pubky-testnet` binary running on its fixed ports (DHT 6881, pkarr relay 15411, HTTP relay 15412,
//!   homeserver 6286 to 6288). It runs as its own process because the homeserver's sqlx and Arti link different
//!   sqlite versions, which one test binary cannot hold.
//! - `PUBKY_TEST_KEYCHAIN`: `secret-service` when an unlocked Secret Service is on the session bus, so the session
//!   must survive a restart, or `none` when there is no credential store, so it must not.
//!
//! `cargo test -p tauri-plugin-pubky testnet -- --ignored --nocapture`

use std::{sync::Arc, time::Duration};

use pubky::{Keypair, Pubky, PubkyHttpClient, PubkySigner, PublicKey};
use serde_json::Value;
use tauri::ipc::{Channel, InvokeResponseBody};
use tokio::sync::{mpsc, watch};

use crate::{
    AppScope, AuthPurpose, AuthRequest, ListRequest, LockHandle, LockResult, SessionView,
    keychain::Keychain,
    net::random_id,
    session::{Sessions, capabilities_for},
    tor::Tor,
};

const APP: AppScope = AppScope {
    label: "test",
    write_prefixes: &["/pub/test.app/"],
    service_origins: &[],
};

const WAIT: Duration = Duration::from_secs(60);
/// The testnet homeserver's fixed key and the testnet's HTTP relay.
const HOMESERVER: &str = "8pinxxgqs41n4aididenw5apqp1urfmzdztr8jt4abrkdn435ewo";
const RELAY: &str = "http://localhost:15412/inbox";

fn expect_persisted() -> bool {
    match std::env::var("PUBKY_TEST_KEYCHAIN").as_deref() {
        Ok("secret-service") => true,
        Ok("none") => false,
        _ => panic!("set PUBKY_TEST_KEYCHAIN to secret-service or none"),
    }
}

/// One app launch: fresh sessions over the same credential store entry, loaded as at startup.
async fn launch(pubky: &Pubky, service: &str) -> Arc<Sessions> {
    crate::install_crypto();
    let sessions = Arc::new(
        Sessions::new(
            pubky.clone(),
            "test.app",
            capabilities_for(&[APP]).unwrap(),
            Arc::new(Tor::new().unwrap()),
            Keychain::new(service),
        )
        .unwrap(),
    );
    sessions.clone().load().await;
    sessions
}

/// A channel as the page would hold it, delivering what the plugin sends as JSON.
fn page_channel<T>() -> (Channel<T>, mpsc::UnboundedReceiver<Value>) {
    let (sender, receiver) = mpsc::unbounded_channel();
    let channel = Channel::new(move |body| {
        if let InvokeResponseBody::Json(json) = body {
            let _ = sender.send(serde_json::from_str(&json).unwrap());
        }
        Ok(())
    });
    (channel, receiver)
}

async fn next(receiver: &mut mpsc::UnboundedReceiver<Value>) -> Value {
    tokio::time::timeout(WAIT, receiver.recv())
        .await
        .expect("an event in time")
        .expect("the channel stays open")
}

/// The session as the page's `onChange` sees it.
fn on_change(sessions: &Sessions) -> watch::Receiver<Option<Value>> {
    let (channel, mut receiver) = page_channel::<Option<SessionView>>();
    sessions.watch(channel);
    let (sender, latest) = watch::channel(None);
    tokio::spawn(async move {
        while let Some(view) = receiver.recv().await {
            sender.send_replace(Some(view));
        }
    });
    latest
}

async fn until(latest: &mut watch::Receiver<Option<Value>>, what: impl Fn(&Value) -> bool) -> Value {
    tokio::time::timeout(WAIT, latest.wait_for(|view| view.as_ref().is_some_and(&what)))
        .await
        .expect("the session changes in time")
        .unwrap()
        .clone()
        .unwrap()
}

fn signin(relay: &str) -> AuthRequest {
    AuthRequest {
        purpose: AuthPurpose::Signin,
        homeserver: None,
        relay: Some(relay.to_string()),
        invite_code: None,
        expected_signer: None,
        x_callback: None,
        fresh: false,
    }
}

async fn approve(signer: &PubkySigner, url: &str) {
    signer.approve_auth(url).await.expect("the signer approves");
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a running pubky-testnet and PUBKY_TEST_KEYCHAIN"]
async fn testnet_session_end_to_end() {
    let persisted = expect_persisted();
    let pubky = Pubky::with_client(PubkyHttpClient::testnet().unwrap());
    let relay = RELAY.to_string();
    let signer = pubky.signer(Keypair::random());
    signer
        .signup(&PublicKey::try_from(HOMESERVER).unwrap(), None)
        .await
        .expect("the testnet is running");
    let user = signer.public_key().z32();
    let service = format!("app.pubky.apps.test.{}", random_id().unwrap());

    // Sign-in through the grant flow, approved by the signer as Ring would.
    let first = launch(&pubky, &service).await;
    let mut changes = on_change(&first);
    let (channel, mut events) = page_channel();
    let started = first.start(signin(&relay), channel).await.unwrap();
    approve(&signer, &started.authorization_url).await;
    let event = next(&mut events).await;
    assert_eq!(event["type"], "approved", "{event}");
    assert_eq!(event["session"]["pubky"], user.as_str());
    assert_eq!(event["session"]["persisted"], persisted, "{event}");
    until(&mut changes, |view| view["pubky"] == user.as_str()).await;
    println!("signed in as {user}, persisted: {persisted}");

    // Owned storage.
    let dir = format!("pubky://{user}/pub/test.app/");
    let file = format!("{dir}hello.txt");
    let put = first.put(&APP, &file, None, b"hello".to_vec()).await.unwrap();
    assert!((200..300).contains(&put.status), "put answered {}", put.status);
    let listed = first.list(&APP, &list(&dir)).await.unwrap();
    assert_eq!(listed, vec![file.clone()]);
    assert!(
        first
            .put(&APP, &format!("pubky://{user}/pub/other/x"), None, vec![1])
            .await
            .is_err()
    );

    // Locks: 423 to anyone else, writes under the lock, 412 once it is gone.
    let LockResult::Held(lock) = first.lock(&APP, &file, 30).await.unwrap() else {
        panic!("the testnet supports locks")
    };
    assert_eq!(first.put(&APP, &file, None, vec![2]).await.unwrap().status, 423);
    assert!(matches!(
        first.lock(&APP, &file, 30).await.unwrap(),
        LockResult::State("locked")
    ));
    let under = first
        .put(&APP, &file, Some(&lock), b"locked write".to_vec())
        .await
        .unwrap();
    assert!(
        (200..300).contains(&under.status),
        "a write under the lock answered {}",
        under.status
    );
    assert!(first.refresh_lock(&APP, &lock, 30).await.unwrap());
    first.unlock(&APP, &lock).await.unwrap();
    assert_eq!(first.put(&APP, &file, Some(&lock), vec![3]).await.unwrap().status, 412);
    let LockResult::Held(short) = first.lock(&APP, &file, 1).await.unwrap() else {
        panic!("the path is free again")
    };
    tokio::time::sleep(Duration::from_millis(2500)).await;
    assert_eq!(first.put(&APP, &file, Some(&short), vec![4]).await.unwrap().status, 412);
    assert!(!first.refresh_lock(&APP, &short, 30).await.unwrap());
    let forged = LockHandle {
        url: file.clone(),
        id: "not-a-lock".into(),
    };
    assert_eq!(first.delete(&APP, &file, Some(&forged)).await.unwrap().status, 412);
    println!("locks: 423, write under lock, refresh, 412 after unlock and after expiry");

    // A restart: the session comes back from the credential store, or is gone without one.
    drop(changes);
    drop(first);
    let second = launch(&pubky, &service).await;
    let restored = second.view().await;
    if persisted {
        let view = restored.expect("the session survives a restart");
        assert!(view.persisted);
        assert_eq!(view.pubky, user);
        assert_eq!(second.list(&APP, &list(&dir)).await.unwrap(), vec![file.clone()]);
        println!("restored after restart from the Secret Service");
    } else {
        assert!(restored.is_none(), "no credential store, no session after a restart");
        println!("no credential store: signed out after restart, as expected");
    }

    // A sign-in pending across a restart: started, the app quits, the relaunched page attaches, the signer answers.
    let (channel, _events) = page_channel();
    let pending = second.start(signin(&relay), channel).await.unwrap();
    drop(second);
    let third = launch(&pubky, &service).await;
    let mut changes = on_change(&third);
    let (channel, mut events) = page_channel();
    match third.resume(channel) {
        Some(resumed) if persisted => {
            assert_eq!(resumed.flow_id, pending.flow_id);
            assert_eq!(resumed.authorization_url, pending.authorization_url);
            approve(&signer, &resumed.authorization_url).await;
            let event = next(&mut events).await;
            assert_eq!(event["type"], "approved", "{event}");
            let grant = event["session"]["grantId"].clone();
            let view = until(&mut changes, |view| view["grantId"] == grant).await;
            assert_eq!(view["pubky"], user.as_str());
            println!("the pending sign-in resumed after restart and completed");
        }
        None if !persisted => println!("no credential store: the pending sign-in ended with the app, as expected"),
        other => panic!(
            "resume after restart: {:?}, persisted: {persisted}",
            other.map(|s| s.flow_id)
        ),
    }

    // Sign-out: the page hears it, the store is empty and the homeserver revoked the grant.
    if !persisted {
        let (channel, mut events) = page_channel();
        let started = third.start(signin(&relay), channel).await.unwrap();
        approve(&signer, &started.authorization_url).await;
        assert_eq!(next(&mut events).await["type"], "approved");
        until(&mut changes, |view| view["pubky"] == user.as_str()).await;
    }
    let token = third.token().unwrap();
    third.signout().await;
    tokio::time::timeout(WAIT, changes.wait_for(|view| view.as_ref().is_some_and(Value::is_null)))
        .await
        .expect("the page hears the sign-out")
        .unwrap();
    assert!(launch(&pubky, &service).await.view().await.is_none());
    assert!(pubky.restore_session(&token).await.is_err(), "the grant is revoked");
    println!("signed out: watchers told, store empty, grant revoked");
}

fn list(url: &str) -> ListRequest {
    ListRequest {
        url: url.to_string(),
        cursor: None,
        limit: None,
        reverse: false,
        shallow: false,
    }
}
