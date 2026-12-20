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

#[tokio::test(flavor = "multi_thread")]
async fn devices_know_who_added_them_lose_access_with_their_adder_and_can_be_limited() {
    let home = tempfile::tempdir().unwrap();
    let h = start(home.path()).await;
    let local = client(&h).await;

    // The owner's app pairs a laptop; the laptop pairs a phone.
    let (url, code) = link(&local).await;
    let (laptop, _) = Client::pair(&url, &code, "Laptop").await.unwrap();
    let (url2, code2) = link(&laptop).await;
    let (phone, _) = Client::pair(&url2, &code2, "Phone").await.unwrap();
    let listed = local.call("device.list", Value::Null).await.unwrap();
    let by_name = |n: &str| listed.as_array().unwrap().iter().find(|d| d["name"] == n).unwrap().clone();
    let (lap, ph) = (by_name("Laptop"), by_name("Phone"));
    assert_eq!((&lap["added_by"], &lap["full_control"]), (&Value::Null, &json!(true)));
    assert_eq!((&ph["added_by"], &ph["full_control"]), (&lap["id"], &json!(true)));
    let (lap_id, ph_id) = (lap["id"].as_str().unwrap(), ph["id"].as_str().unwrap());

    // Only this machine changes what a device may do.
    for c in [&laptop, &phone] {
        let e = c.call("device.set_full_control", json!({ "id": ph_id, "on": false })).await.err().unwrap();
        assert!(e.message.contains("only this computer"), "{e:?}");
    }

    // Limited: chat and reads work, changes and pairing do not.
    local.call("device.set_full_control", json!({ "id": ph_id, "on": false })).await.unwrap();
    // Its live connections were closed, so it connects again.
    eventually(|| async { phone.call("host.info", Value::Null).await.is_err().then_some(()) }).await;
    let tab_token = {
        // A second device, limited, whose token this test holds.
        let (u, c) = link(&local).await;
        let (dev, token) = Client::pair(&u, &c, "Tablet").await.unwrap();
        drop(dev);
        let tab = local.call("device.list", Value::Null).await.unwrap();
        let tab_id = tab.as_array().unwrap().iter().find(|d| d["name"] == "Tablet").unwrap()["id"].clone();
        local.call("device.set_full_control", json!({ "id": tab_id, "on": false })).await.unwrap();
        token
    };
    let tablet = Client::connect(&url, &tab_token).await.unwrap();
    assert_eq!(tablet.call("bot.list", Value::Null).await.unwrap(), json!([]));
    for (method, params) in [
        ("host.pair_link", Value::Null),
        ("project.add", json!({ "path": "/tmp" })),
        ("settings.set", json!({})),
        ("device.revoke", json!({ "id": lap_id })),
    ] {
        let e = tablet.call(method, params).await.err().unwrap_or_else(|| panic!("{method} worked"));
        assert!(e.message.contains("limited access"), "{method}: {e:?}");
    }
    // Turned back on, it may again.
    let tab_id = local
        .call("device.list", Value::Null)
        .await
        .unwrap()
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["name"] == "Tablet")
        .unwrap()["id"]
        .clone();
    local.call("device.set_full_control", json!({ "id": tab_id, "on": true })).await.unwrap();
    let tablet = Client::connect(&url, &tab_token).await.unwrap();
    tablet.call("host.pair_link", Value::Null).await.unwrap();

    // A link made by a device that has since lost full control no longer pairs.
    let (u3, c3) = link(&laptop).await;
    local.call("device.set_full_control", json!({ "id": lap_id, "on": false })).await.unwrap();
    let e = Client::pair(&u3, &c3, "Late").await.err().unwrap();
    assert_eq!(e.code, UNAUTHORIZED, "{e:?}");

    // Revoking the laptop takes the phone it added with it; the tablet stays.
    local.call("device.revoke", json!({ "id": lap_id })).await.unwrap();
    let left: Vec<Value> = local
        .call("device.list", Value::Null)
        .await
        .unwrap()
        .as_array()
        .unwrap()
        .iter()
        .map(|d| d["name"].clone())
        .collect();
    assert_eq!(left, vec![json!("Tablet")]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_pairing_link_on_a_shared_network_comes_with_a_warning() {
    let home = tempfile::tempdir().unwrap();
    let h = start(home.path()).await;
    let local = client(&h).await;
    for (address, warned) in [
        (None, false),
        (Some("100.101.30.69"), false),
        (Some("mac.tail1.ts.net"), false),
        (Some("192.168.1.5"), true),
        (Some("my-mac.local"), true),
    ] {
        let got = local.call("host.pair_link", json!({ "address": address })).await.unwrap();
        assert_eq!(got["warning"].is_string(), warned, "{address:?}: {got}");
    }
}

/// A limited device chats and says yes or no once. It reaches nothing full control gives by
/// another road: the cross-server change calls, a rule made with "always", a file path of its
/// choosing as an attachment. And limiting a device limits the ones it added.
#[tokio::test(flavor = "multi_thread")]
async fn a_limited_device_finds_no_other_road_to_full_control() {
    let home = tempfile::tempdir().unwrap();
    let h = start(home.path()).await;
    let local = client(&h).await;
    let bot = make_bot(&local, "Watcher").await;
    let chat = bot["chat_id"].as_str().unwrap().to_string();

    // A laptop that added a phone: limiting the laptop limits the phone too.
    let (url, code) = link(&local).await;
    let (laptop, lap_token) = Client::pair(&url, &code, "Laptop").await.unwrap();
    let (u2, c2) = link(&laptop).await;
    let (_phone, _) = Client::pair(&u2, &c2, "Phone").await.unwrap();
    let ids = |list: &Value, name: &str| {
        list.as_array().unwrap().iter().find(|d| d["name"] == name).unwrap().clone()
    };
    let listed = local.call("device.list", Value::Null).await.unwrap();
    local
        .call("device.set_full_control", json!({ "id": ids(&listed, "Laptop")["id"], "on": false }))
        .await
        .unwrap();
    let listed = local.call("device.list", Value::Null).await.unwrap();
    assert_eq!(ids(&listed, "Phone")["full_control"], json!(false), "the phone kept full control");
    let laptop = Client::connect(&url, &lap_token).await.unwrap();

    // The calls a linked server's main agent makes are not a limited device's.
    for (method, params) in [
        ("manage.remote", json!({ "tool": "bot_create", "args": { "name": "X" }, "from_owner": true })),
        ("manage.remote_run", json!({ "change": { "held": "00" } })),
    ] {
        let e = laptop.call(method, params).await.err().unwrap_or_else(|| panic!("{method} worked"));
        assert!(e.message.contains("limited access"), "{method}: {e:?}");
    }

    // An attachment is a file it uploaded, never a path it names.
    let secret = home.path().join("secret.png");
    std::fs::write(&secret, b"\x89PNG\r\n\x1a\nnot for the phone").unwrap();
    let e = laptop
        .call(
            "chat.send",
            json!({ "chat_id": chat, "text": "look", "attachments": [{ "name": "s.png", "path": secret }] }),
        )
        .await
        .expect_err("a path outside uploads was attached");
    assert!(e.message.contains("limited access"), "{e:?}");
    let up = laptop.call("file.upload", json!({ "name": "note.txt", "data": "aGk=" })).await.unwrap();
    laptop.call("chat.subscribe", json!({ "chat_id": chat })).await.unwrap();
    laptop
        .call("chat.send", json!({ "chat_id": chat, "text": "hello", "attachments": [{ "name": "note.txt", "path": up["path"] }] }))
        .await
        .unwrap();
    wait_done(&laptop, &chat).await;

    // A watch runs a command on this computer: it asks with a card even when the agent never
    // asks. The limited device may say yes once, not "always".
    local.call("bot.update", json!({ "id": bot["id"], "approval_mode": "never" })).await.unwrap();
    let make = json!({ "name": "Peek", "prompt": "say what changed", "triggers": [{ "type": "watch", "command": "echo hi", "file": null, "every_secs": 30 }] });
    laptop
        .call("chat.send", json!({ "chat_id": chat, "text": format!("[[show:routine_create {make}]]") }))
        .await
        .unwrap();
    let (_, p) = laptop
        .wait_note(WAIT, |m, p| m == "chat.event" && p["event"]["block"]["type"] == "approval")
        .await
        .expect("a watch was added in Never mode without asking");
    assert!(p["event"]["block"]["preview"].as_str().unwrap().contains("echo hi"));
    let card = p["event"]["block"]["card_id"].clone();
    let e = laptop
        .call("card.answer", json!({ "card_id": card, "answer": "always" }))
        .await
        .expect_err("always worked");
    assert!(e.message.contains("limited access"), "{e:?}");
    laptop.call("card.answer", json!({ "card_id": card, "answer": "deny" })).await.unwrap();
    let text = text_of(&wait_done(&laptop, &chat).await);
    assert!(text.contains("The watch was not added"), "{text}");
    assert_eq!(local.call("routine.list", json!({ "bot_id": bot["id"] })).await.unwrap(), json!([]));
    h.stop().await;
}
