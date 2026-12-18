//! M1 checks: RPC over WebSocket with token auth, change signals, data survives a restart.

mod common;

use bosun_cli::Client;
use common::*;
use serde_json::{Value, json};

#[tokio::test]
async fn create_bot_and_project_signals_a_second_client() {
    let home = tempfile::tempdir().unwrap();
    let repo = tempfile::tempdir().unwrap();
    let h = start(home.path()).await;
    let a = client(&h).await;
    let b = client(&h).await;

    let added = a
        .call("project.add", json!({ "path": repo.path(), "name": "Deck", "init_git": true, "hello": false }))
        .await
        .unwrap();
    let (project, bot) = (&added["project"], &added["bot"]);
    assert!(wait_changed(&b, "projects").await, "second client sees the project signal");
    assert!(wait_changed(&b, "bots").await, "second client sees the agent signal");

    // The signal carries no content: the second client re-reads.
    let bots = b.call("bot.list", Value::Null).await.unwrap();
    assert_eq!(bots.as_array().unwrap().len(), 1);
    assert_eq!(bots[0]["name"], "Deck");
    assert_eq!(bots[0]["project_id"], project["id"]);
    assert_eq!(bots[0]["id"], bot["id"]);
    h.stop().await;
}

#[tokio::test]
async fn restart_keeps_data() {
    let home = tempfile::tempdir().unwrap();
    let h = start(home.path()).await;
    let c = client(&h).await;
    let bot = make_bot(&c, "Keeper").await;
    let chat = bot["chat_id"].as_str().unwrap().to_string();
    say(&c, &chat, "remember me").await;
    c.call("item.add", json!({ "bot_id": bot["id"], "title": "Ship it", "status": "needs_you" }))
        .await
        .unwrap();
    c.call("memory.write", json!({ "bot_id": bot["id"], "text": "likes tea" })).await.unwrap();
    let token = h.token().to_string();
    let host = c.call("host.info", Value::Null).await.unwrap();
    drop(c);
    h.stop().await;

    let h = start(home.path()).await;
    assert_eq!(h.token(), token, "the token file is reused");
    let c = client(&h).await;
    assert_eq!(c.call("host.info", Value::Null).await.unwrap()["id"], host["id"]);
    let bots = c.call("bot.list", Value::Null).await.unwrap();
    assert_eq!(bots[0]["name"], "Keeper");
    assert_eq!(bots[0]["last_message"], "You said: remember me");
    let msgs = c.call("chat.messages", json!({ "chat_id": chat })).await.unwrap();
    assert_eq!(msgs[0]["blocks"][0]["text"], "remember me");
    let items = c.call("item.list", json!({ "bot_id": bot["id"] })).await.unwrap();
    assert_eq!(items[0]["status"], "needs_you");
    assert_eq!(c.call("memory.read", json!({ "bot_id": bot["id"] })).await.unwrap(), "likes tea");
    h.stop().await;
}

#[tokio::test]
async fn a_bot_picture_is_kept_fetched_by_hash_and_removed_with_the_bot() {
    let home = tempfile::tempdir().unwrap();
    let h = start(home.path()).await;
    let c = client(&h).await;
    let bot = make_bot(&c, "Pic").await;
    let id = bot["id"].as_str().unwrap();
    assert_eq!(bot["avatar"], Value::Null);
    // A 1x1 PNG.
    let png = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";
    let set = c.call("bot.set_avatar", json!({ "bot_id": id, "data_url": png })).await.unwrap();
    let hash = set["avatar"].as_str().unwrap().to_string();
    assert_eq!(hash.len(), 16);
    assert!(wait_changed(&c, "bots").await);
    assert_eq!(c.call("bot.avatar", json!({ "bot_id": id })).await.unwrap()["data_url"], png);
    // Anything that isn't a picture is refused, and the old one stays.
    let svg = "data:image/svg+xml;base64,PHN2ZyBvbmxvYWQ9YWxlcnQoMSk+";
    assert!(c.call("bot.set_avatar", json!({ "bot_id": id, "data_url": svg })).await.is_err());
    assert_eq!(c.call("bot.get", json!({ "id": id })).await.unwrap()["avatar"], hash.as_str());
    // Kept over a restart.
    drop(c);
    h.stop().await;
    let h = start(home.path()).await;
    let c = client(&h).await;
    assert_eq!(c.call("bot.list", Value::Null).await.unwrap()[0]["avatar"], hash.as_str());
    // Taken away: the bot draws its face again.
    let cleared = c.call("bot.set_avatar", json!({ "bot_id": id })).await.unwrap();
    assert_eq!(cleared["avatar"], Value::Null);
    assert_eq!(c.call("bot.avatar", json!({ "bot_id": id })).await.unwrap()["data_url"], Value::Null);
    c.call("bot.set_avatar", json!({ "bot_id": id, "data_url": png })).await.unwrap();
    c.call("bot.delete", json!({ "id": id })).await.unwrap();
    assert!(!home.path().join("avatars").join(id).exists());
    h.stop().await;
}

#[tokio::test]
async fn wrong_token_is_refused() {
    let home = tempfile::tempdir().unwrap();
    let h = start(home.path()).await;

    let err = Client::connect(&h.url(), "not-the-token").await.err().expect("refused");
    assert_eq!(err.code, bosun_proto::codes::UNAUTHORIZED as i64);

    // Calls before auth are refused too.
    let raw = Client::connect_raw(&h.url()).await.unwrap();
    let err = raw.call("bot.list", Value::Null).await.unwrap_err();
    assert_eq!(err.code, bosun_proto::codes::UNAUTHORIZED as i64);
    h.stop().await;
}

#[tokio::test]
async fn every_listed_method_is_dispatched() {
    let home = tempfile::tempdir().unwrap();
    let h = start(home.path()).await;
    for method in bosund::rpc::METHODS {
        let r = bosund::rpc::dispatch(&h.daemon, None, method, Value::Null).await;
        if let Err(e) = r {
            assert_ne!(e.code, bosun_proto::codes::METHOD_NOT_FOUND, "{method} is listed but not handled");
        }
    }
    let r = bosund::rpc::dispatch(&h.daemon, None, "nope", Value::Null).await;
    assert_eq!(r.unwrap_err().code, bosun_proto::codes::METHOD_NOT_FOUND);

    // Keep the TypeScript client's method list in step with the daemon.
    if let Some(dir) = std::env::var_os("TS_RS_EXPORT_DIR") {
        let list = bosund::rpc::METHODS.iter().map(|m| format!("  '{m}',\n")).collect::<String>();
        let ts = format!(
            "// Generated by `cargo test -p bosund`. Do not edit.\n\nexport const METHODS = [\n{list}] as const\n"
        );
        let path = std::path::Path::new(&dir).join("methods.ts");
        if std::fs::read_to_string(&path).ok().as_deref() != Some(&ts) {
            std::fs::write(path, ts).unwrap();
        }
    }
    h.stop().await;
}
