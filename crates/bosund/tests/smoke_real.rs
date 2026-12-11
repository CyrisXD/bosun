//! Smoke tests against the real agent CLIs. They spend real quota, so they are ignored by default:
//!
//!     cargo test -p bosund --test smoke_real -- --ignored --nocapture

mod common;

use std::time::Duration;

use common::*;
use serde_json::json;

async fn pong(harness: &str) {
    let home = tempfile::tempdir().unwrap();
    let h = start(home.path()).await;
    let c = client(&h).await;
    let bot = c
        .call(
            "bot.create",
            json!({ "name": "Smoke", "colour": "#44e3ff", "kind": "automation", "harness": harness }),
        )
        .await
        .unwrap();
    let chat = bot["chat_id"].as_str().unwrap();
    c.call("chat.subscribe", json!({ "chat_id": chat })).await.unwrap();
    c.call("chat.send", json!({ "chat_id": chat, "text": "reply with the word pong" })).await.unwrap();
    let (_, p) = c
        .wait_note(Duration::from_secs(240), |m, p| m == "chat.event" && p["event"]["type"] == "done")
        .await
        .expect("the turn finishes");
    let msg = &p["event"]["message"];
    println!("{harness} replied: {msg}");
    assert_eq!(msg["status"], "done", "{msg}");
    assert!(text_of(msg).to_lowercase().contains("pong"), "{msg}");
    h.stop().await;
}

#[tokio::test]
#[ignore = "spends real Claude Code quota"]
async fn claude_code_round_trips_pong() {
    pong("claude").await;
}

#[tokio::test]
#[ignore = "spends real Codex quota"]
async fn codex_round_trips_pong() {
    pong("codex").await;
}
