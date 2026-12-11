//! M15 checks: every paired device has its own token. A pairing link works once and for 15
//! minutes; a token is used, listed and revoked; a revoke closes the device's connections.

mod common;

use std::time::Duration;

use bosun_cli::Client;
use bosund::FakeClock;
use bosund::devices::Who;
use common::*;
use serde_json::{Value, json};

const UNAUTHORIZED: i64 = bosun_proto::codes::UNAUTHORIZED as i64;

async fn link(c: &Client) -> (String, String) {
    let got = c.call("host.pair_link", Value::Null).await.unwrap();
    let link = got["link"].as_str().unwrap().to_string();
    assert!(got["expires_at"].as_i64().unwrap() > 0);
    bosun_proto::parse_pair_link(&link).unwrap_or_else(|| panic!("not a link: {link}"))
}

#[tokio::test(flavor = "multi_thread")]
async fn a_device_pairs_once_uses_its_token_and_is_revoked() {
    let home = tempfile::tempdir().unwrap();
    let clock = FakeClock::new(1_796_947_200_000);
    let h = start_with(home.path(), |c| c.clock = clock.clone()).await;
    let local = client(&h).await;
    assert_eq!(local.call("device.list", Value::Null).await.unwrap(), json!([]));

    // The link holds a one-time code, not this machine's token.
    let (url, code) = link(&local).await;
    assert_eq!(url, h.url());
    assert!(!code.contains(h.token()) && code != h.token());

    // Pairing gives the device its own token and lets it work straight away.
    let (phone, token) = Client::pair(&url, &code, "Mira's phone").await.unwrap();
    assert_eq!(token.len(), 64);
    assert_ne!(token, h.token());
    assert_eq!(phone.call("host.info", Value::Null).await.unwrap()["name"], "test-host");
    let listed = local.call("device.list", Value::Null).await.unwrap();
    let (id, name) = (listed[0]["id"].as_str().unwrap().to_string(), listed[0]["name"].clone());
    assert_eq!(
        (listed.as_array().unwrap().len(), name, &listed[0]["online"]),
        (1, json!("Mira's phone"), &json!(true))
    );
    // Only a hash of the token is stored.
    let db = std::fs::read(home.path().join("bosun.db")).unwrap();
    assert!(!db.windows(token.len()).any(|w| w == token.as_bytes()), "the token is in the database");

    // The same link does not work a second time, and a made-up code never works.
    let again = Client::pair(&url, &code, "Someone else").await.err().unwrap();
    assert_eq!(again.code, UNAUTHORIZED, "{again:?}");
    assert!(again.message.contains("expired or was already used"), "{again:?}");
    assert_eq!(Client::pair(&url, &"0".repeat(64), "Guess").await.err().unwrap().code, UNAUTHORIZED);

    // The token works for a new connection; last seen moves with it.
    clock.advance(60_000);
    let second = Client::connect(&url, &token).await.unwrap();
    assert_eq!(second.call("bot.list", Value::Null).await.unwrap(), json!([]));
    let seen = local.call("device.list", Value::Null).await.unwrap()[0]["last_seen"].as_i64().unwrap();
    assert_eq!(seen, 1_796_947_260_000);

    // A second device gets a different token; revoking the first leaves it alone.
    let (url2, code2) = link(&local).await;
    let (laptop, token2) = Client::pair(&url2, &code2, "Laptop").await.unwrap();
    assert_ne!(token2, token);
    assert_eq!(local.call("device.list", Value::Null).await.unwrap().as_array().unwrap().len(), 2);

    local.call("device.revoke", json!({ "id": id })).await.unwrap();
    // Both of the phone's connections are closed by the daemon.
    for c in [&phone, &second] {
        eventually(|| async { c.call("host.info", Value::Null).await.is_err().then_some(()) }).await;
    }
    let refused = Client::connect(&url, &token).await.err().unwrap();
    assert_eq!(refused.code, UNAUTHORIZED);
    assert!(refused.message.contains("revoked"), "{refused:?}");
    let left = local.call("device.list", Value::Null).await.unwrap();
    assert_eq!((left.as_array().unwrap().len(), &left[0]["name"]), (1, &json!("Laptop")));
    assert_eq!(laptop.call("host.info", Value::Null).await.unwrap()["name"], "test-host");
    assert!(local.call("device.revoke", json!({ "id": id })).await.is_err());

    // A device can give up its own access.
    laptop.call("device.leave", Value::Null).await.unwrap();
    assert!(Client::connect(&url, &token2).await.is_err());
    assert_eq!(local.call("device.list", Value::Null).await.unwrap(), json!([]));
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_link_expires_and_this_machines_token_only_works_here() {
    let home = tempfile::tempdir().unwrap();
    let clock = FakeClock::new(1_796_947_200_000);
    let h = start_with(home.path(), |c| c.clock = clock.clone()).await;
    let local = client(&h).await;

    // One second short of 15 minutes the link works; after 15 minutes it does not.
    let (url, early) = link(&local).await;
    let (_, late) = link(&local).await;
    clock.advance(15 * 60 * 1000 - 1000);
    assert!(Client::pair(&url, &early, "In time").await.is_ok());
    clock.advance(1000);
    let e = Client::pair(&url, &late, "Too late").await.err().unwrap();
    assert_eq!(e.code, UNAUTHORIZED);
    assert!(e.message.contains("expired"), "{e:?}");

    // Before pairing or authenticating nothing else is answered.
    let raw = Client::connect_raw(&url).await.unwrap();
    assert_eq!(raw.call("bot.list", Value::Null).await.err().unwrap().code, UNAUTHORIZED);

    // This machine's token from this machine is the local app. From another machine it is an old
    // pairing link's token, and it is refused with words that say what to do.
    assert_eq!(h.daemon.check_token(h.token(), true).unwrap(), Who::Local);
    let old = h.daemon.check_token(h.token(), false).unwrap_err();
    assert_eq!(old.code as i64, UNAUTHORIZED);
    assert!(old.message.contains("Make a new pairing link"), "{}", old.message);
    assert!(bosun_proto::is_old_pair_link(&format!("bosun://pair/127.0.0.1:7717#{}", h.token())));
    assert!(h.daemon.check_token("not-a-token", true).is_err());

    // Links and devices do not outlive what they are for: a restart forgets unused links, and
    // keeps paired devices.
    let (_, unused) = link(&local).await;
    let (_, used) = link(&local).await;
    let (_keep, token) = Client::pair(&url, &used, "Kept").await.unwrap();
    h.stop().await;
    let h = start_with(home.path(), |c| c.clock = clock.clone()).await;
    assert!(Client::pair(&h.url(), &unused, "After restart").await.is_err());
    let back = Client::connect(&h.url(), &token).await.unwrap();
    assert!(back.call("host.info", Value::Null).await.is_ok());
    tokio::time::sleep(Duration::from_millis(50)).await;
    h.stop().await;
}
