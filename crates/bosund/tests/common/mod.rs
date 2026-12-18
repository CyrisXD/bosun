//! Shared helpers for daemon integration tests.
#![allow(dead_code)]

use std::path::Path;
use std::time::Duration;

use bosun_cli::Client;
use bosund::{Config, Handle};
use serde_json::{Value, json};

pub const WAIT: Duration = Duration::from_secs(15);

/// Start a daemon on a temp home with a free port.
pub async fn start(home: &Path) -> Handle {
    start_with(home, |_| {}).await
}

pub async fn start_with(home: &Path, tweak: impl FnOnce(&mut Config)) -> Handle {
    let mut config = Config::for_home(home);
    config.self_bin = Some(std::path::PathBuf::from(env!("CARGO_BIN_EXE_bosund")));
    config.fake_harness = Some(env!("CARGO_BIN_EXE_bosun-fake-harness").into());
    // No real agent CLI runs in a test, not even to list its models.
    config.claude_bin = env!("CARGO_BIN_EXE_bosun-fake-harness").into();
    config.pi_bin = env!("CARGO_BIN_EXE_bosun-fake-harness").into();
    config.codex_bin = env!("CARGO_BIN_EXE_bosun-fake-codex").into();
    config.host_name = Some("test-host".into());
    // Never the owner's microsandbox: a VM test points this at the fake.
    config.msb_bin = Some(home.join("no-msb"));
    tweak(&mut config);
    bosund::start(config).await.expect("daemon starts")
}

pub async fn client(h: &Handle) -> Client {
    Client::connect(&h.url(), h.token()).await.expect("client connects")
}

pub async fn make_bot(c: &Client, name: &str) -> Value {
    c.call("bot.create", json!({ "name": name, "colour": "#44e3ff", "kind": "personal" })).await.expect("bot")
}

/// Wait for a `changed` signal on `topic`.
pub async fn wait_changed(c: &Client, topic: &str) -> bool {
    c.wait_note(WAIT, |m, p| m == "changed" && p["topic"] == topic).await.is_some()
}

/// Send a message and wait for the agent's finished reply (the `done` event's message).
pub async fn say(c: &Client, chat_id: &str, text: &str) -> Value {
    c.call("chat.subscribe", json!({ "chat_id": chat_id })).await.unwrap();
    c.call("chat.send", json!({ "chat_id": chat_id, "text": text })).await.unwrap();
    wait_done(c, chat_id).await
}

/// Wait for the next finished bot message in a chat.
pub async fn wait_done(c: &Client, chat_id: &str) -> Value {
    let (_, p) = c
        .wait_note(WAIT, |m, p| m == "chat.event" && p["chat_id"] == chat_id && p["event"]["type"] == "done")
        .await
        .expect("the turn finishes");
    p["event"]["message"].clone()
}

/// All text blocks of a message joined.
pub fn text_of(message: &Value) -> String {
    message["blocks"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|b| b["type"] == "text")
        .filter_map(|b| b["text"].as_str())
        .collect::<Vec<_>>()
        .join("\n")
}

pub fn block<'a>(message: &'a Value, kind: &str) -> Option<&'a Value> {
    message["blocks"].as_array()?.iter().find(|b| b["type"] == kind)
}

/// Poll until `f` gives a value (for state that changes without a dedicated event).
pub async fn eventually<T, F, Fut>(mut f: F) -> T
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = Option<T>>,
{
    let deadline = tokio::time::Instant::now() + WAIT;
    loop {
        if let Some(v) = f().await {
            return v;
        }
        assert!(tokio::time::Instant::now() < deadline, "condition not met in time");
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
}
