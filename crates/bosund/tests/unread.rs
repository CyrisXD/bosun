//! Unread replies: counted per chat by the daemon, shared by every client of the host.

mod common;

use bosun_cli::Client;
use common::*;
use serde_json::{Value, json};

async fn unread(c: &Client, bot_id: &Value) -> u64 {
    let bots = c.call("bot.list", Value::Null).await.unwrap();
    let bot = bots.as_array().unwrap().iter().find(|b| b["id"] == *bot_id).expect("the agent").clone();
    bot["unread"].as_u64().expect("an unread count")
}

#[tokio::test]
async fn replies_count_until_read_and_every_client_sees_it() {
    let home = tempfile::tempdir().unwrap();
    let h = start(home.path()).await;
    let mac = client(&h).await;
    let phone = client(&h).await;
    let bot = make_bot(&mac, "Atlas").await;
    let chat = bot["chat_id"].as_str().unwrap().to_string();
    mac.call("chat.read", json!({ "chat_id": chat })).await.unwrap();
    assert_eq!(unread(&mac, &bot["id"]).await, 0);

    // The owner's own words never count; the reply does once it is done.
    say(&mac, &chat, "first").await;
    assert_eq!(unread(&mac, &bot["id"]).await, 1, "the finished reply is unread");
    // Writing again reads what came before; the next reply is the only one unread.
    say(&mac, &chat, "second").await;
    assert_eq!(unread(&mac, &bot["id"]).await, 1);

    // A system divider does not count.
    mac.call("chat.clear", json!({ "chat_id": chat })).await.unwrap();
    assert_eq!(unread(&mac, &bot["id"]).await, 0, "cleared replies are not unread");
    say(&mac, &chat, "third").await;
    assert_eq!(unread(&phone, &bot["id"]).await, 1);

    // Reading on one client clears it on the other, with a signal.
    phone.call("chat.read", json!({ "chat_id": chat })).await.unwrap();
    assert!(wait_changed(&mac, "bots").await, "the Mac is told to re-read");
    assert_eq!(unread(&mac, &bot["id"]).await, 0);

    // An older seq never moves the mark back.
    mac.call("chat.read", json!({ "chat_id": chat, "seq": 1 })).await.unwrap();
    assert_eq!(unread(&mac, &bot["id"]).await, 0);

    // "Mark as unread" brings the last reply back.
    phone.call("chat.unread", json!({ "chat_id": chat })).await.unwrap();
    assert!(wait_changed(&mac, "bots").await);
    assert_eq!(unread(&mac, &bot["id"]).await, 1);

    // It survives a restart.
    drop((mac, phone));
    h.stop().await;
    let h = start(home.path()).await;
    let c = client(&h).await;
    assert_eq!(unread(&c, &bot["id"]).await, 1);
    assert!(c.call("chat.read", json!({ "chat_id": "chat_nope" })).await.is_err());
    h.stop().await;
}

#[tokio::test]
async fn group_replies_are_unread_on_the_group() {
    let home = tempfile::tempdir().unwrap();
    let h = start(home.path()).await;
    let c = client(&h).await;
    let (a, b) = (make_bot(&c, "Alpha").await, make_bot(&c, "Beta").await);
    let g = c.call("group.create", json!({ "name": "Launch", "bot_ids": [a["id"], b["id"]] })).await.unwrap();
    let chat = g["id"].as_str().unwrap().to_string();
    c.call("chat.subscribe", json!({ "chat_id": chat })).await.unwrap();
    c.call("chat.send", json!({ "chat_id": chat, "text": "@Alpha status?" })).await.unwrap();
    wait_done(&c, &chat).await;
    let count = || async {
        let groups = c.call("group.list", Value::Null).await.unwrap();
        groups[0]["unread"].as_u64().unwrap()
    };
    assert_eq!(count().await, 1);
    c.call("chat.read", json!({ "chat_id": chat })).await.unwrap();
    assert!(wait_changed(&c, "groups").await);
    assert_eq!(count().await, 0);
    h.stop().await;
}

/// A reply still being written is not read: neither a too-high `seq` nor writing in the chat
/// marks it, so it is unread once it is done.
#[tokio::test]
async fn a_streaming_reply_is_never_marked_read() {
    let home = tempfile::tempdir().unwrap();
    let h = start(home.path()).await;
    let c = client(&h).await;
    let bot = make_bot(&c, "Atlas").await;
    let chat = bot["chat_id"].as_str().unwrap().to_string();
    c.call("chat.subscribe", json!({ "chat_id": chat })).await.unwrap();

    c.call("chat.send", json!({ "chat_id": chat, "text": "[[sleep:1500]] slow" })).await.unwrap();
    eventually(|| async {
        let all = c.call("chat.messages", json!({ "chat_id": chat })).await.unwrap();
        all.as_array().unwrap().iter().any(|m| m["status"] == "streaming").then_some(())
    })
    .await;
    // A seq past the end, and the owner writing again, while it streams.
    c.call("chat.read", json!({ "chat_id": chat, "seq": 9999 })).await.unwrap();
    // Two more while it streams: the second is sent with the first queued after the reply.
    c.call("chat.send", json!({ "chat_id": chat, "text": "and then" })).await.unwrap();
    c.call("chat.send", json!({ "chat_id": chat, "text": "and also" })).await.unwrap();
    wait_done(&c, &chat).await;
    assert_eq!(unread(&c, &bot["id"]).await, 1, "the reply that streamed is unread");
    wait_done(&c, &chat).await;
    wait_done(&c, &chat).await;
    assert_eq!(unread(&c, &bot["id"]).await, 3);
    h.stop().await;
}
