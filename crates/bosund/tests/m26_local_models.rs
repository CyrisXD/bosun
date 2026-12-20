//! A bot on a model server on this machine (Ollama, Splash, LM Studio): found with its models, no
//! key, every Claude Code model name pointed at the one it serves, and no cost.

mod common;

use std::sync::{Arc, Mutex};

use axum::Json;
use axum::routing::{get, post};
use common::*;
use serde_json::{Value, json};

/// A stand-in Ollama: lists one model with its context and answers the Messages API. It notes the
/// paths it was asked for.
async fn fake_ollama(seen: Arc<Mutex<Vec<String>>>) -> String {
    let (a, b) = (seen.clone(), seen.clone());
    let app = axum::Router::new()
        .route(
            "/v1/models",
            get(|| async {
                Json(json!({ "object": "list", "data": [{ "id": "qwen3-coder:30b", "object": "model", "context_length": 65536 }] }))
            }),
        )
        .route(
            "/v1/messages",
            post(move |Json(body): Json<Value>| {
                let seen = a.clone();
                async move {
                    seen.lock().unwrap().push(format!("messages {}", body["model"].as_str().unwrap_or("")));
                    Json(json!({
                        "id": "msg_local", "type": "message", "role": "assistant", "model": body["model"],
                        "content": [{ "type": "text", "text": "local pong" }],
                        "usage": { "input_tokens": 40, "output_tokens": 3 }
                    }))
                }
            }),
        )
        .route(
            "/v1/messages/count_tokens",
            post(move || {
                let seen = b.clone();
                async move {
                    seen.lock().unwrap().push("count_tokens".into());
                    axum::http::StatusCode::NOT_FOUND
                }
            }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    format!("http://{addr}")
}

#[tokio::test(flavor = "multi_thread")]
async fn a_bot_runs_on_a_local_model_server_for_free() {
    let seen = Arc::new(Mutex::new(vec![]));
    let base = fake_ollama(seen.clone()).await;
    let home = tempfile::tempdir().unwrap();
    let places =
        vec![("ollama".to_string(), base.clone()), ("splash".to_string(), "http://127.0.0.1:9".to_string())];
    let h = start_with(home.path(), move |c| c.local_models = Some(places)).await;
    let c = client(&h).await;

    // Found: Ollama runs and serves one model; Splash is not answering.
    let servers = c.call("localmodel.servers", json!({})).await.unwrap();
    assert_eq!(servers[0]["kind"], "ollama");
    assert_eq!(servers[0]["running"], true);
    assert_eq!(
        servers[0]["models"],
        json!([{ "id": "qwen3-coder:30b", "context": 65536, "images": false, "name": "", "note": "", "efforts": [], "default_effort": "", "default": false }])
    );
    assert_eq!((&servers[1]["kind"], &servers[1]["running"]), (&json!("splash"), &json!(false)));
    // Never started from a test.
    assert!(c.call("localmodel.start", json!({ "kind": "ollama" })).await.is_err());

    // An account on it needs no key, but it needs the model to run.
    let add = |model: &str| json!({ "name": "Ollama", "harness": "fake", "kind": "api", "provider": "ollama", "base_url": base, "model": model });
    let e = c.call("account.add", add("")).await.unwrap_err();
    assert!(e.message.contains("pick the model"), "{e:?}");
    let mut far = add("qwen3-coder:30b");
    far["base_url"] = json!("https://models.example.com");
    let e = c.call("account.add", far).await.unwrap_err();
    assert!(e.message.contains("must be on this computer"), "{e:?}");
    let account = c.call("account.add", add("qwen3-coder:30b")).await.unwrap();
    assert_eq!(account["vault_key"], "");

    let bot = make_bot(&c, "Local").await;
    c.call("bot.update", json!({ "id": bot["id"], "account": "Ollama" })).await.unwrap();
    let chat = bot["chat_id"].as_str().unwrap();
    let done = say(
        &c,
        chat,
        "[[api:qwen3-coder:30b]] [[env:ANTHROPIC_DEFAULT_HAIKU_MODEL]] [[env:CLAUDE_CODE_MAX_CONTEXT_TOKENS]] [[env:CLAUDE_CODE_AUTO_MODE_SERVER]] [[args]]",
    )
    .await;
    let text = text_of(&done);
    assert!(text.contains("api 200: local pong"), "{text}");
    // Claude Code's side-work names point at the served model, with its context.
    assert!(text.contains("qwen3-coder:30b") && text.contains("65536"), "{text}");
    assert!(text.contains("--model qwen3-coder:30b"), "{text}");
    assert!(text.contains("WebSearch"), "web search is a server tool a local model lacks: {text}");
    assert_eq!(seen.lock().unwrap().as_slice(), ["messages qwen3-coder:30b"]);

    // It costs nothing, and says so.
    let rows = c.call("usage.list", json!({ "from": 0 })).await.unwrap();
    let row = &rows[0];
    assert_eq!((row["source"].as_str(), row["provider"].as_str()), (Some("local"), Some("ollama")));
    assert_eq!(row["cost_usd"].as_f64(), Some(0.0));
    assert_eq!(row["input_tokens"], 40);

    // Token counts are answered by Bosun: Ollama has no such endpoint.
    let d = &h.daemon;
    bosund::lock(&d.usage.proxy).insert(
        "turn_count".into(),
        bosund::usage::ProxyCtx {
            who: bosund::usage::Who {
                bot_id: bot["id"].as_str().unwrap().into(),
                chat_id: chat.into(),
                message_id: String::new(),
                worker_id: String::new(),
                run_id: String::new(),
            },
            account_id: account["id"].as_str().unwrap().into(),
            harness: "fake".into(),
        },
    );
    let counted: Value = reqwest::Client::new()
        .post(format!("{}/v1/messages/count_tokens?beta=true", d.proxy_base(account["id"].as_str().unwrap())))
        .bearer_auth("turn_count")
        .body("x".repeat(400))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(counted["input_tokens"], 100);
    assert!(!seen.lock().unwrap().iter().any(|s| s == "count_tokens"));
    h.stop().await;
}
