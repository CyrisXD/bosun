//! One Bosun across servers: this host pairs with a server from a pairing link made there, and
//! the main bot here reads, makes and changes things on it. The server's own rules decide; what
//! needs the owner is a card here, and the owner's yes is carried out there.

mod common;

use bosun_cli::Client;
use common::*;
use serde_json::{Value, json};

async fn ask(c: &Client, chat: &str, text: &str) -> String {
    let count = |v: &Value| v.as_array().map(Vec::len).unwrap_or(0);
    let before = count(&c.call("chat.messages", json!({ "chat_id": chat })).await.unwrap());
    c.call("chat.send", json!({ "chat_id": chat, "text": text })).await.unwrap();
    eventually(|| async {
        let all = c.call("chat.messages", json!({ "chat_id": chat })).await.unwrap();
        all.as_array()
            .unwrap()
            .iter()
            .skip(before)
            .find(|m| m["role"] == "bot" && !matches!(m["status"].as_str(), Some("streaming")))
            .map(text_of)
    })
    .await
}

async fn bot_named(c: &Client, name: &str) -> Option<Value> {
    let all = c.call("bot.list", json!({})).await.unwrap();
    all.as_array().unwrap().iter().find(|b| b["name"] == name).cloned()
}

async fn pending(c: &Client) -> Vec<Value> {
    c.call("card.pending", json!({})).await.unwrap().as_array().cloned().unwrap()
}

async fn devices(c: &Client) -> Vec<String> {
    let all = c.call("device.list", json!({})).await.unwrap();
    all.as_array().unwrap().iter().map(|d| d["name"].as_str().unwrap().to_string()).collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn the_main_bot_manages_bots_on_a_linked_server() {
    let (home_a, home_b) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let a = start(home_a.path()).await;
    let b = start_with(home_b.path(), |c| c.host_name = Some("lab".into())).await;
    let (ca, cb) = (client(&a).await, client(&b).await);

    // Link the server with a pairing link made there.
    let authority = b.url().trim_start_matches("ws://").trim_end_matches("/rpc").to_string();
    let link = cb.call("host.pair_link", json!({ "address": authority })).await.unwrap();
    let bad = ca.call("peer.add", json!({ "link": "bosun://pair/nowhere" })).await;
    assert!(bad.is_err());
    let peer = ca.call("peer.add", json!({ "link": link["link"] })).await.unwrap();
    assert_eq!(peer["name"], "lab");
    assert!(peer.get("token").is_none(), "the token never leaves the daemon: {peer}");
    let listed = ca.call("peer.list", json!({})).await.unwrap();
    assert_eq!(listed.as_array().unwrap().len(), 1);
    assert!(!listed.to_string().contains("token"), "{listed}");
    assert!(devices(&cb).await.iter().any(|n| n.starts_with("Main Bosun on ")), "it is a device there");
    // A change the server never asked about is not carried out there, whoever sends it.
    let forged =
        cb.call("manage.remote_run", json!({ "change": { "tool": "bot_create", "args": {} } })).await;
    assert!(forged.is_err(), "{forged:?}");
    let reused = cb.call("manage.remote_run", json!({ "change": { "held": "00ff" } })).await;
    assert!(reused.is_err(), "{reused:?}");
    // The token is sealed in the database, and the home is the owner's alone.
    let db = rusqlite::Connection::open(home_a.path().join("bosun.db")).unwrap();
    let kept: String = db.query_row("SELECT value FROM kv WHERE key = 'peers'", [], |r| r.get(0)).unwrap();
    assert!(kept.starts_with("sealed:") && !kept.contains("lab"), "{kept}");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = |p: &std::path::Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(home_a.path()), 0o700);
        assert_eq!(mode(&home_a.path().join("bosun.db")), 0o600);
    }
    // A server cannot link itself to the host that manages it.
    let own = ca.call("host.pair_link", json!({ "address": "127.0.0.1:1" })).await.unwrap();
    assert!(ca.call("peer.add", json!({ "link": own["link"] })).await.is_err());

    let main =
        ca.call("bot.create", json!({ "name": "Bosun", "colour": "#44e3ff", "kind": "main" })).await.unwrap();
    let chat = main["chat_id"].as_str().unwrap().to_string();

    let shown = ask(&ca, &chat, "[[show:server_list {}]]").await;
    assert!(shown.contains("lab") && shown.contains("reachable"), "{shown}");
    let shown = ask(&ca, &chat, "[[show:fleet_list {}]]").await;
    assert!(shown.contains("Other servers") && shown.contains("lab"), "{shown}");

    // Make a bot there, in the owner's own turn: at once, there and not here.
    let done =
        ask(&ca, &chat, r#"[[show:bot_create {"server":"lab","name":"Scout","kind":"personal"}]]"#).await;
    assert!(done.contains("On lab") && done.contains("Created the agent Scout"), "{done}");
    assert!(bot_named(&cb, "Scout").await.is_some());
    assert!(bot_named(&ca, "Scout").await.is_none());
    let shown = ask(&ca, &chat, r#"[[show:fleet_list {"server":"lab"}]]"#).await;
    assert!(shown.contains("Scout"), "{shown}");
    let wrong = ask(&ca, &chat, r#"[[show:fleet_list {"server":"nowhere"}]]"#).await;
    assert!(wrong.contains("no server"), "{wrong}");

    // Give a bot there work: it arrives in its chat, marked as from this host's Bosun.
    let done =
        ask(&ca, &chat, r#"[[show:server_message {"server":"lab","bot":"Scout","text":"Check the logs."}]]"#)
            .await;
    assert!(done.contains("Sent Scout the message"), "{done}");
    let scout = bot_named(&cb, "Scout").await.unwrap();
    let said = eventually(|| async {
        let all = cb.call("chat.messages", json!({ "chat_id": scout["chat_id"] })).await.unwrap();
        all.as_array().unwrap().iter().find(|m| m["role"] == "user").map(text_of)
    })
    .await;
    assert!(said.contains("[from Bosun on test-host] Check the logs."), "{said}");

    // Removing asks the owner here, and nothing there, until they say yes.
    let asked = ask(&ca, &chat, r#"[[show:bot_delete {"server":"lab","bot":"Scout"}]]"#).await;
    assert!(asked.contains("Asked the owner"), "{asked}");
    let cards = pending(&ca).await;
    assert_eq!(cards.len(), 1);
    assert!(pending(&cb).await.is_empty());
    assert!(cards[0].to_string().contains("on lab"), "{}", cards[0]);
    assert!(bot_named(&cb, "Scout").await.is_some());
    ca.call("card.answer", json!({ "card_id": cards[0]["card_id"], "answer": "allow" })).await.unwrap();
    eventually(|| async { bot_named(&cb, "Scout").await.is_none().then_some(()) }).await;

    // Unlinking gives up the access there.
    ca.call("peer.remove", json!({ "id": peer["id"] })).await.unwrap();
    assert!(ca.call("peer.list", json!({})).await.unwrap().as_array().unwrap().is_empty());
    assert!(!devices(&cb).await.iter().any(|n| n.starts_with("Main Bosun on ")));
    let gone = ask(&ca, &chat, r#"[[show:fleet_list {"server":"lab"}]]"#).await;
    assert!(gone.contains("no server"), "{gone}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_paired_device_cannot_link_servers() {
    let home = tempfile::tempdir().unwrap();
    let h = start(home.path()).await;
    let c = client(&h).await;
    let authority = h.url().trim_start_matches("ws://").trim_end_matches("/rpc").to_string();
    let link = c.call("host.pair_link", json!({ "address": authority })).await.unwrap();
    let (url, code) = bosun_proto::parse_pair_link(link["link"].as_str().unwrap()).unwrap();
    let (phone, _) = Client::pair(&url, &code, "phone").await.unwrap();
    for (m, p) in [
        ("peer.add", json!({ "link": "x" })),
        ("peer.list", json!({})),
        ("peer.remove", json!({ "id": "x" })),
    ] {
        let e = phone.call(m, p).await.unwrap_err();
        assert!(e.message.contains("only this computer"), "{m}: {e}");
    }
}
