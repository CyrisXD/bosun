//! Pi as a agent's agent: `pi --mode json` with Bosun's extension. The Pi here is the fake harness
//! playing Pi's JSON events; no real Pi, no network.

mod common;

use axum::Json;
use axum::routing::{get, post};
use bosun_cli::Client;
use common::*;
use serde_json::{Value, json};

async fn pi_host(home: &std::path::Path) -> bosund::Handle {
    start_with(home, |c| c.pi_bin = env!("CARGO_BIN_EXE_bosun-fake-harness").into()).await
}

async fn pi_bot(c: &Client, name: &str) -> (Value, String) {
    let bot = c
        .call("bot.create", json!({ "name": name, "colour": "#44e3ff", "kind": "personal", "harness": "pi" }))
        .await
        .unwrap();
    let chat = bot["chat_id"].as_str().unwrap().to_string();
    (bot, chat)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_pi_turn_streams_resumes_and_gets_bosuns_tools() {
    let home = tempfile::tempdir().unwrap();
    let h = pi_host(home.path()).await;
    let c = client(&h).await;
    let (bot, chat) = pi_bot(&c, "Pia").await;
    let names = c.call("harness.list", json!({})).await.ok();
    if let Some(names) = names {
        assert!(names.to_string().contains("pi"), "{names}");
    }

    // The models Pi says it can run, for the model picker.
    let models = c.call("harness.models", json!({ "harness": "pi" })).await.unwrap();
    let short: Vec<Value> = models
        .as_array()
        .unwrap()
        .iter()
        .map(|m| json!({ "id": m["id"], "context": m["context"], "images": m["images"], "thinks": m["efforts"] != json!([]) }))
        .collect();
    assert_eq!(
        short,
        [
            json!({ "id": "fake/fake-pi-1", "context": 200000, "images": true, "thinks": true }),
            json!({ "id": "fake/fake-pi-mini", "context": 32800, "images": false, "thinks": false })
        ]
    );
    assert_eq!(c.call("harness.models", json!({ "harness": "claude" })).await.unwrap(), json!([]));

    let done = say(&c, &chat, "hello").await;
    assert_eq!(text_of(&done), "You said: hello");
    assert_eq!(done["status"], "done");

    // The next turn resumes Pi's session; Bosun's extension is loaded, project files are not trusted.
    let done = say(&c, &chat, "[[args]]").await;
    let args = text_of(&done);
    assert!(
        args.contains("--mode json") && args.contains("--session-id ") && args.contains("--no-approve"),
        "{args}"
    );
    assert!(args.contains("bosun-pi.js"), "{args}");
    // The turn's token is in no argument: it is in the extension's config file, which only this
    // user may read.
    assert!(!args.contains("/mcp/"), "{args}");

    // Bosun's tools work through the MCP server the extension registers.
    let done = say(&c, &chat, "[[mcp]] [[show:memory_list {}]]").await;
    let text = text_of(&done);
    assert!(text.starts_with("bosun"), "{text}");
    assert!(text.contains("memory_list →"), "{text}");

    // Usage: Pi names its provider in the model.
    let rows = c.call("usage.list", json!({ "from": 0 })).await.unwrap();
    let row = rows.as_array().unwrap().iter().find(|r| r["harness"] == "pi").expect("a pi usage row");
    assert_eq!((row["provider"].as_str(), row["model"].as_str()), (Some("fake"), Some("fake/fake-pi-1")));

    // A rate limit waits for its reset like any agent's; stopped by hand it is the turn's error.
    c.call("chat.send", json!({ "chat_id": chat, "text": "[[error:429 rate limit exceeded]]" }))
        .await
        .unwrap();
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
    let _ = bot;
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn pi_asks_bosun_before_bash_edit_and_write() {
    let home = tempfile::tempdir().unwrap();
    let h = pi_host(home.path()).await;
    let c = client(&h).await;
    let (bot, chat) = pi_bot(&c, "Pia").await;

    // Reading needs no one.
    let done = say(&c, &chat, r#"[[permission:read {"path":"README.md"}]]"#).await;
    assert_eq!(text_of(&done), "allowed");
    assert!(block(&done, "approval").is_none());

    // Bash: a card, with Bosun's name for the tool.
    c.call("chat.subscribe", json!({ "chat_id": chat })).await.unwrap();
    c.call("chat.send", json!({ "chat_id": chat, "text": r#"[[permission:bash {"command":"ls -la"}]]"# }))
        .await
        .unwrap();
    let (_, p) = c
        .wait_note(WAIT, |m, p| m == "chat.event" && p["event"]["block"]["type"] == "approval")
        .await
        .expect("an approval card");
    let card = p["event"]["block"].clone();
    assert_eq!((card["tool"].as_str(), card["preview"].as_str()), (Some("Bash"), Some("ls -la")));
    c.call("card.answer", json!({ "card_id": card["card_id"], "answer": "deny" })).await.unwrap();
    let done = wait_done(&c, &chat).await;
    assert_eq!(text_of(&done), "denied");

    // A block rule needs no card, and Never mode allows.
    c.call("approval.rule.set", json!({ "bot_id": bot["id"], "tool": "Write", "rule": "block" }))
        .await
        .unwrap();
    let done = say(&c, &chat, r#"[[permission:write {"path":"a.txt","content":"x"}]]"#).await;
    assert_eq!(text_of(&done), "denied");
    c.call("bot.update", json!({ "id": bot["id"], "approval_mode": "never" })).await.unwrap();
    let done = say(&c, &chat, r#"[[permission:edit {"path":"a.txt"}]]"#).await;
    assert_eq!(text_of(&done), "allowed");
    // Tools from other extensions are asked about too (an allowlist): a block rule holds.
    c.call("approval.rule.set", json!({ "bot_id": bot["id"], "tool": "powershell", "rule": "block" }))
        .await
        .unwrap();
    let done = say(&c, &chat, r#"[[permission:powershell {"command":"dir"}]]"#).await;
    assert_eq!(text_of(&done), "denied");
    // A prompt that starts with "@" is words, not a file to read.
    let done = say(&c, &chat, "@Ana hello").await;
    assert_eq!(text_of(&done), "You said: @Ana hello");
    // The blocked tool is also kept from Pi altogether.
    let done = say(&c, &chat, "[[args]]").await;
    assert!(text_of(&done).contains("--exclude-tools=write"), "{}", text_of(&done));
    h.stop().await;
}

/// A stand-in local model server that speaks chat completions.
async fn fake_server() -> String {
    let app = axum::Router::new()
        .route(
            "/v1/models",
            get(|| async { Json(json!({ "data": [{ "id": "qwen-local", "context_length": 32768 }] })) }),
        )
        .route(
            "/v1/chat/completions",
            post(|Json(body): Json<Value>| async move {
                Json(json!({
                    "id": "cmpl_1", "model": body["model"],
                    "choices": [{ "message": { "role": "assistant", "content": "pi pong" } }],
                    "usage": { "prompt_tokens": 30, "completion_tokens": 2 }
                }))
            }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    format!("http://{addr}")
}

#[tokio::test(flavor = "multi_thread")]
async fn pi_on_a_local_model_goes_through_bosuns_proxy() {
    let base = fake_server().await;
    let home = tempfile::tempdir().unwrap();
    let h = pi_host(home.path()).await;
    let c = client(&h).await;
    c.call(
        "account.add",
        json!({ "name": "Splash", "harness": "pi", "kind": "api", "provider": "splash", "base_url": base, "model": "qwen-local" }),
    )
    .await
    .unwrap();
    let (bot, chat) = pi_bot(&c, "Pia").await;
    c.call("bot.update", json!({ "id": bot["id"], "account": "Splash" })).await.unwrap();
    let done = say(&c, &chat, "[[api]] [[args]] [[env:BOSUN_API_TOKEN]]").await;
    let text = text_of(&done);
    // The token goes in the extension's 0600 config, not the environment Pi's commands inherit.
    assert!(text.ends_with("(unset)"), "{text}");
    assert!(text.contains("api 200: pi pong"), "{text}");
    assert!(text.contains("--model bosun/qwen-local"), "{text}");
    let rows = c.call("usage.list", json!({ "from": 0 })).await.unwrap();
    let row = rows.as_array().unwrap().iter().find(|r| r["source"] == "local").expect("a local row");
    assert_eq!((row["harness"].as_str(), row["cost_usd"].as_f64()), (Some("pi"), Some(0.0)));
    assert_eq!(row["input_tokens"], 30);
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_missing_pi_says_so() {
    let home = tempfile::tempdir().unwrap();
    let h = start_with(home.path(), |c| c.pi_bin = "/nowhere/pi".into()).await;
    let c = client(&h).await;
    // Not installed: no list at all, so the app can say so instead of "not signed in".
    assert_eq!(c.call("harness.models", json!({ "harness": "pi" })).await.unwrap(), json!(null));
    let (_, chat) = pi_bot(&c, "Pia").await;
    let done = say(&c, &chat, "hello").await;
    assert_eq!(
        block(&done, "error").unwrap()["message"],
        "Pi is not installed. Install it in Settings → Harnesses."
    );
    h.stop().await;
}
