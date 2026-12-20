//! What a bot can run, per agent and account, with the thinking levels each model takes: from
//! the agent itself on its own sign-in, from OpenRouter's list, from a server on this computer.

mod common;

use axum::Json;
use axum::routing::{get, post};
use common::*;
use serde_json::{Value, json};

/// A stand-in Ollama with a model that thinks and one that does not.
async fn fake_ollama() -> String {
    let app = axum::Router::new()
        .route(
            "/v1/models",
            get(|| async {
                Json(
                    json!({ "data": [{ "id": "thinker:8b" }, { "id": "plain:3b", "context_length": 8192 }] }),
                )
            }),
        )
        .route(
            "/api/show",
            post(|Json(b): Json<Value>| async move {
                let caps = if b["model"] == "thinker:8b" {
                    json!(["completion", "thinking"])
                } else {
                    json!(["completion"])
                };
                Json(json!({ "capabilities": caps }))
            }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    format!("http://{addr}")
}

fn efforts(list: &Value, id: &str) -> Value {
    list.as_array().unwrap().iter().find(|m| m["id"] == id).unwrap_or_else(|| panic!("{id} in {list}"))["efforts"].clone()
}

#[tokio::test(flavor = "multi_thread")]
async fn each_agent_and_account_offers_what_it_runs_and_how_it_thinks() {
    let base = fake_ollama().await;
    let home = tempfile::tempdir().unwrap();
    let places = vec![("ollama".to_string(), base.clone())];
    let h = start_with(home.path(), move |c| {
        c.local_models = Some(places);
        c.codex_bin = env!("CARGO_BIN_EXE_bosun-fake-codex").into();
        c.pi_bin = c.fake_harness.clone().unwrap();
    })
    .await;
    let c = client(&h).await;
    // The menu's groups; the first is the agent's own sign-in.
    let ask = |p: Value| {
        let c = &c;
        async move { c.call("model.choices", p).await.unwrap() }
    };
    let own_of = |groups: Value| groups[0]["models"].clone();
    // What one account or provider offers, as a turn sees it.
    let d = h.daemon.clone();
    let direct = |harness: &'static str, account: Option<&'static str>, provider: Option<&'static str>| {
        let d = d.clone();
        async move { serde_json::to_value(d.model_choices(harness, account, provider).await.unwrap()).unwrap() }
    };

    // The agent's own sign-in: what the agent says, with each model's own levels.
    let own = own_of(ask(json!({ "harness": "fake" })).await);
    let ids: Vec<&str> = own.as_array().unwrap().iter().map(|m| m["id"].as_str().unwrap()).collect();
    assert_eq!(ids, ["fake-deep", "fake-quick"], "the agent's default is the menu's own row");
    assert_eq!(efforts(&own, "fake-deep"), json!(["low", "medium", "high", "max"]));
    assert_eq!(efforts(&own, "fake-quick"), json!([]));
    assert_eq!(own[0]["name"], "Fake Deep");
    // Exactly one model runs when none is set, the one the agent's own "default" row names, and
    // every thinking model says the level it runs at.
    assert_eq!((own[0]["default"].clone(), own[1]["default"].clone()), (json!(true), json!(false)));
    assert_eq!(
        (own[0]["default_effort"].clone(), own[1]["default_effort"].clone()),
        (json!("medium"), json!(""))
    );

    let codex = own_of(ask(json!({ "harness": "codex" })).await);
    assert_eq!(codex.as_array().unwrap().len(), 1, "hidden models are left out: {codex}");
    assert_eq!(efforts(&codex, "fake-codex-big"), json!(["low", "medium", "xhigh"]));
    assert_eq!(codex[0]["default_effort"], "medium");
    assert_eq!(codex[0]["default"], true);

    let groups = ask(json!({ "harness": "pi" })).await;
    let pi = own_of(groups.clone());
    assert_eq!(efforts(&pi, "fake/fake-pi-1"), json!(["off", "minimal", "low", "medium", "high", "xhigh"]));
    assert_eq!(efforts(&pi, "fake/fake-pi-mini"), json!([]));

    // A server on this computer: only what it serves, and only a thinking model has levels.
    assert_eq!(
        (groups[1]["source"].as_str(), groups[1]["label"].as_str()),
        (Some("ollama"), Some("On this computer · Ollama"))
    );
    let local = groups[1]["models"].clone();
    let ids: Vec<&str> = local.as_array().unwrap().iter().map(|m| m["id"].as_str().unwrap()).collect();
    assert_eq!(ids, ["thinker:8b", "plain:3b"]);
    assert_eq!(efforts(&local, "thinker:8b"), json!(["off", "minimal", "low", "medium", "high", "xhigh"]));
    assert_eq!(efforts(&local, "plain:3b"), json!([]));

    // An account: its own model comes first; OpenRouter offers its list (Claude Code's names too).
    c.call("account.add", json!({ "name": "Mac", "harness": "pi", "kind": "api", "provider": "ollama", "base_url": base, "model": "plain:3b" }))
        .await
        .unwrap();
    let on_mac = direct("pi", Some("Mac"), None).await;
    assert_eq!(on_mac[0]["id"], "plain:3b");
    assert_eq!(on_mac.as_array().unwrap().len(), 2);
    let router = direct("claude", None, Some("openrouter")).await;
    // With no model on the account, OpenRouter's choice runs, and the list says so.
    assert_eq!(
        (router[0]["id"].clone(), router[0]["default"].clone()),
        (json!("~anthropic/claude-sonnet-latest"), json!(true))
    );
    assert!(router.as_array().unwrap().iter().any(|m| m["id"] == "fable"), "{router}");
    assert!(router.as_array().unwrap().iter().any(|m| m["id"].as_str().unwrap().contains('/')), "{router}");

    // A server elsewhere: nothing is known about what it runs.
    assert_eq!(direct("pi", None, Some("compatible")).await, json!([]));
    // An agent that is not installed.
    let h2 = tempfile::tempdir().unwrap();
    let gone = start_with(h2.path(), |c| c.codex_bin = "/nowhere/codex".into()).await;
    let c2 = client(&gone).await;
    assert_eq!(c2.call("model.choices", json!({ "harness": "codex" })).await.unwrap(), Value::Null);
}
