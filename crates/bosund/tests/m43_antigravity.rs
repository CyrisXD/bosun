//! Antigravity as an agent's agent: `agy acp`, the Agent Client Protocol. The agy here is the fake
//! harness playing agy's ACP server; no real agy, no network, no quota.

mod common;

use bosun_cli::Client;
use common::*;
use serde_json::{Value, json};

async fn agy_host(home: &std::path::Path) -> bosund::Handle {
    start_with(home, |c| c.agy_bin = env!("CARGO_BIN_EXE_bosun-fake-harness").into()).await
}

async fn agy_bot(c: &Client, name: &str) -> (Value, String) {
    let bot = c
        .call(
            "bot.create",
            json!({ "name": name, "colour": "#4285f4", "kind": "personal", "harness": "antigravity" }),
        )
        .await
        .unwrap();
    let chat = bot["chat_id"].as_str().unwrap().to_string();
    (bot, chat)
}

#[tokio::test(flavor = "multi_thread")]
async fn an_antigravity_turn_streams_resumes_and_gets_bosuns_tools() {
    let home = tempfile::tempdir().unwrap();
    let h = agy_host(home.path()).await;
    let c = client(&h).await;
    let names = c.call("harness.list", json!({})).await.unwrap();
    assert!(names.to_string().contains("antigravity"), "{names}");
    let (bot, chat) = agy_bot(&c, "Gem").await;

    // The models agy lists for its sign-in, each with agy's thinking levels.
    let models = c.call("harness.models", json!({ "harness": "antigravity" })).await.unwrap();
    let ids: Vec<&str> = models.as_array().unwrap().iter().filter_map(|m| m["id"].as_str()).collect();
    assert_eq!(ids, ["fake-gemini", "fake-gemini-mini"], "{models}");

    let done = say(&c, &chat, "hello").await;
    assert_eq!(text_of(&done), "You said: hello");
    assert_eq!(done["status"], "done");

    // `agy acp` with Bosun's MCP server in the session and Bosun's instructions appended.
    let done = say(&c, &chat, "[[args]] [[mcp]]").await;
    let text = text_of(&done);
    assert!(text.starts_with("acp"), "{text}");
    assert!(text.ends_with("bosun"), "{text}");
    // The turn's token is in no argument.
    assert!(!text.contains("/mcp/"), "{text}");
    let done = say(&c, &chat, "[[system]]").await;
    assert!(text_of(&done).contains("Gem"), "{}", text_of(&done));

    // The model and thinking level the bot is set to, and Default mode (Bosun asks).
    let mut settings = bot["settings"].clone();
    settings["effort"] = json!("high");
    c.call("bot.update", json!({ "id": bot["id"], "model": "fake-gemini-mini", "settings": settings }))
        .await
        .unwrap();
    let done = say(&c, &chat, "[[config]]").await;
    assert_eq!(text_of(&done), "model=fake-gemini-mini thinking=high mode=default");

    // Bosun's tools work, and show in the folded tool list.
    let done = say(&c, &chat, "[[show:memory_list {}]]").await;
    assert!(text_of(&done).contains("memory_list →"), "{done}");
    let tools = block(&done, "tools").expect("a tool list");
    assert!(tools.to_string().contains("bosun.memory_list"), "{tools}");

    // Usage: cached tokens kept apart, thinking counted as output.
    let rows = c.call("usage.list", json!({ "from": 0 })).await.unwrap();
    let row = rows
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["harness"] == "antigravity")
        .expect("an antigravity usage row");
    assert_eq!(row["cache_read_tokens"], 100, "{row}");

    // Out of quota: the turn waits for the limit like any agent's.
    c.call("chat.send", json!({ "chat_id": chat, "text": "[[limit]]" })).await.unwrap();
    let card = eventually(|| async {
        let all = c.call("chat.messages", json!({ "chat_id": chat })).await.unwrap();
        all.as_array()
            .unwrap()
            .iter()
            .flat_map(|m| m["blocks"].as_array().cloned().unwrap_or_default())
            .find(|b| b["type"] == "limit" && b["answer"].is_null())
    })
    .await;
    c.call("card.answer", json!({ "card_id": card["card_id"], "answer": "stop" })).await.unwrap();
    let done = wait_done(&c, &chat).await;
    assert!(block(&done, "error").is_some(), "{done}");
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn antigravity_permission_requests_become_cards() {
    let home = tempfile::tempdir().unwrap();
    let h = agy_host(home.path()).await;
    let c = client(&h).await;
    let (bot, chat) = agy_bot(&c, "Gem").await;

    c.call("chat.subscribe", json!({ "chat_id": chat })).await.unwrap();
    c.call("chat.send", json!({ "chat_id": chat, "text": "[[permission:npm test]]" })).await.unwrap();
    let (_, p) = c
        .wait_note(WAIT, |m, p| m == "chat.event" && p["event"]["block"]["type"] == "approval")
        .await
        .expect("an approval card");
    let card = p["event"]["block"].clone();
    // The same name as Codex's: one rule covers both.
    assert_eq!(card["tool"], "shell", "{card}");
    assert!(card["preview"].as_str().unwrap_or("").contains("npm test"), "{card}");
    c.call("card.answer", json!({ "card_id": card["card_id"], "answer": "allow" })).await.unwrap();
    let done = wait_done(&c, &chat).await;
    assert_eq!(text_of(&done), "allowed");

    // A block rule answers without a card.
    c.call("approval.rule.set", json!({ "bot_id": bot["id"], "tool": "shell", "rule": "block" }))
        .await
        .unwrap();
    let done = say(&c, &chat, "[[permission:rm -rf build]]").await;
    assert_eq!(text_of(&done), "denied");
    assert!(block(&done, "approval").is_none());

    // Auto approval mode is agy's own Auto mode.
    c.call("bot.update", json!({ "id": bot["id"], "approval_mode": "auto" })).await.unwrap();
    let done = say(&c, &chat, "[[config]]").await;
    assert!(text_of(&done).contains("mode=auto"), "{}", text_of(&done));
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn antigravity_signs_in_on_this_computer_only() {
    let home = tempfile::tempdir().unwrap();
    let h = agy_host(home.path()).await;
    let c = client(&h).await;
    let agents = c.call("agent.list", json!({})).await.unwrap();
    let agy = agents.as_array().unwrap().iter().find(|a| a["harness"] == "antigravity").expect("antigravity");
    assert_eq!(agy["can_sign_in"], true, "{agy}");
    let own = &agy["signins"][0];
    assert_eq!(
        (own["name"].as_str(), own["email"].as_str()),
        (Some("System default"), Some("owner@example.com"))
    );
    assert_eq!(own["plan"], "pro");
    // No second Antigravity sign-in: agy keeps one per computer.
    let err = c.call("account.signin.start", json!({ "harness": "antigravity" })).await.unwrap_err();
    assert!(err.to_string().contains("this computer's own Google sign-in"), "{err}");

    // A walled agent is refused with what to do, before agy starts.
    let (bot, chat) = agy_bot(&c, "Gem").await;
    let mut settings = bot["settings"].clone();
    settings["isolation"] = json!("sandboxed");
    match c.call("bot.update", json!({ "id": bot["id"], "settings": settings })).await {
        Ok(_) => {
            let done = say(&c, &chat, "hello").await;
            assert!(done.to_string().contains("On this computer"), "{done}");
        }
        // This machine cannot sandbox (no Seatbelt or bubblewrap): refused when chosen.
        Err(e) => assert!(e.to_string().contains("Sandboxed"), "{e}"),
    }
    h.stop().await;
}
