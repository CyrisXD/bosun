//! Sign in with OpenRouter: its PKCE sign-in gives Bosun a key for the vault and an API account,
//! with the browser coming back to the daemon or a code pasted in the app. OpenRouter here is a
//! stand-in; no real key, no network.

mod common;

use std::sync::{Arc, Mutex};

use axum::Json;
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::routing::post;
use base64::Engine;
use common::*;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

#[derive(Default)]
struct Seen {
    challenge: String,
    exchanges: Vec<Value>,
    calls: Vec<(String, String)>,
}

/// A stand-in OpenRouter: swaps the one good code for a key when the verifier matches the
/// challenge, and answers the Messages API with a cost.
async fn fake_openrouter(seen: Arc<Mutex<Seen>>) -> String {
    let (a, b) = (seen.clone(), seen.clone());
    let app = axum::Router::new()
        .route(
            "/api/v1/auth/keys",
            post(move |Json(body): Json<Value>| {
                let seen = a.clone();
                async move {
                    let mut s = seen.lock().unwrap();
                    s.exchanges.push(body.clone());
                    let verifier = body["code_verifier"].as_str().unwrap_or("");
                    let made = base64::engine::general_purpose::URL_SAFE_NO_PAD
                        .encode(Sha256::digest(verifier.as_bytes()));
                    if body["code"] == "good-code"
                        && made == s.challenge
                        && body["code_challenge_method"] == "S256"
                    {
                        Json(json!({ "key": "sk-or-v1-fake-key", "user_id": "u1" })).into_response()
                    } else {
                        (
                            StatusCode::FORBIDDEN,
                            Json(json!({ "error": { "message": "Invalid code or code_verifier" } })),
                        )
                            .into_response()
                    }
                }
            }),
        )
        .route(
            "/api/v1/messages",
            post(move |headers: axum::http::HeaderMap, Json(body): Json<Value>| {
                let seen = b.clone();
                async move {
                    let auth =
                        headers.get("authorization").and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
                    seen.lock().unwrap().calls.push((auth, body["model"].as_str().unwrap_or("").to_string()));
                    Json(json!({
                        "id": "gen-1", "type": "message", "role": "assistant", "model": body["model"],
                        "content": [{ "type": "text", "text": "router pong" }],
                        "usage": { "input_tokens": 12, "output_tokens": 3, "cost": 0.00042 }
                    }))
                }
            }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    format!("http://{addr}")
}

fn query(url: &str, key: &str) -> Option<String> {
    reqwest::Url::parse(url).unwrap().query_pairs().find(|(k, _)| k == key).map(|(_, v)| v.into_owned())
}

#[tokio::test(flavor = "multi_thread")]
async fn signing_in_with_openrouter_makes_an_account_that_runs() {
    let seen = Arc::new(Mutex::new(Seen::default()));
    let router = fake_openrouter(seen.clone()).await;
    let home = tempfile::tempdir().unwrap();
    let base = router.clone();
    let h = start_with(home.path(), move |c| {
        c.openrouter_url = base;
        // Claude Code is the fake agent here, so its OpenRouter set-up can be seen.
        c.claude_bin = env!("CARGO_BIN_EXE_bosun-fake-harness").into();
    })
    .await;
    let c = client(&h).await;

    // The sign-in page: PKCE, and the way back to this daemon on localhost.
    let s = c
        .call("account.signin.start", json!({ "harness": "claude", "provider": "openrouter" }))
        .await
        .unwrap();
    assert_eq!(s["state"], "waiting");
    let url = s["url"].as_str().unwrap();
    assert!(url.starts_with(&format!("{router}/auth?")), "{url}");
    assert_eq!(query(url, "code_challenge_method").as_deref(), Some("S256"));
    let back = query(url, "callback_url").unwrap();
    assert!(back.starts_with("http://localhost:") && back.ends_with("/openrouter/callback"), "{back}");
    let state = query(url, "state").unwrap();
    seen.lock().unwrap().challenge = query(url, "code_challenge").unwrap();
    let back = back.replace("localhost", "127.0.0.1");

    // A page that rebinds a name of its own to this computer is not answered, nor kept by the browser.
    let host =
        back.trim_start_matches("http://").split('/').next().unwrap().replace("127.0.0.1", "evil.test");
    let r = reqwest::Client::new()
        .get(format!("{back}?code=good-code&state={state}"))
        .header("host", host)
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 404);
    let r = reqwest::get(format!("{back}?code=x&state=y")).await.unwrap();
    assert_eq!(r.headers()["cache-control"], "no-store");

    // A visit with a state Bosun did not make does nothing.
    let page =
        reqwest::get(format!("{back}?code=good-code&state=not-mine")).await.unwrap().text().await.unwrap();
    assert!(page.contains("not one Bosun is waiting for"), "{page}");
    assert!(seen.lock().unwrap().exchanges.is_empty());

    // OpenRouter sends the browser back: the code becomes a key in the vault and an account.
    let page =
        reqwest::get(format!("{back}?code=good-code&state={state}")).await.unwrap().text().await.unwrap();
    assert!(page.contains("Signed in to OpenRouter"), "{page}");
    let done = c.call("account.signin.get", json!({ "id": s["id"] })).await.unwrap();
    assert_eq!(done["state"], "done");
    let account = &done["account"];
    assert_eq!(
        (
            account["provider"].as_str(),
            account["kind"].as_str(),
            account["model"].as_str(),
            account["name"].as_str()
        ),
        (Some("openrouter"), Some("api"), Some("~anthropic/claude-sonnet-latest"), Some("OpenRouter"))
    );
    let vault = c.call("vault.list", json!({})).await.unwrap();
    let entry = vault
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["id"] == account["vault_key"])
        .expect("the key is in the vault");
    // Kept for OpenRouter's own site (here the fake one), the only place it may go.
    assert!(entry["origin"].as_str().unwrap().starts_with("http://127.0.0.1:"), "{entry}");
    assert!(!vault.to_string().contains("sk-or-v1-fake-key"), "the key is never shown");
    // The same code again is no use: the sign-in is over.
    let page =
        reqwest::get(format!("{back}?code=good-code&state={state}")).await.unwrap().text().await.unwrap();
    assert!(page.contains("not one Bosun is waiting for"), "{page}");

    // A bot on it: Claude Code's model names point at OpenRouter's, calls go through the proxy
    // with the key added there, and OpenRouter's own cost is kept.
    let bot = c
        .call(
            "bot.create",
            json!({ "name": "Router", "colour": "#44e3ff", "kind": "personal", "harness": "claude" }),
        )
        .await
        .unwrap();
    c.call("bot.update", json!({ "id": bot["id"], "account": account["id"] })).await.unwrap();
    let chat = bot["chat_id"].as_str().unwrap();
    let reply = say(&c, chat, "[[api:~anthropic/claude-sonnet-latest]] [[env:ANTHROPIC_DEFAULT_OPUS_MODEL]] [[env:ANTHROPIC_AUTH_TOKEN]]").await;
    let text = text_of(&reply);
    assert!(text.contains("api 200: router pong"), "{text}");
    assert!(text.contains("~anthropic/claude-opus-latest[1m]"), "{text}");
    assert!(!text.contains("sk-or-v1"), "the agent never holds the key: {text}");
    assert_eq!(
        seen.lock().unwrap().calls,
        [("Bearer sk-or-v1-fake-key".to_string(), "~anthropic/claude-sonnet-latest".to_string())]
    );
    let rows = c.call("usage.list", json!({ "from": 0 })).await.unwrap();
    let row = rows.as_array().unwrap().iter().find(|r| r["provider"] == "openrouter").expect("a usage row");
    assert_eq!(row["cost_usd"].as_f64(), Some(0.00042));
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn from_another_device_the_code_is_pasted() {
    let seen = Arc::new(Mutex::new(Seen::default()));
    let router = fake_openrouter(seen.clone()).await;
    let home = tempfile::tempdir().unwrap();
    let base = router.clone();
    let h = start_with(home.path(), move |c| c.openrouter_url = base).await;
    let c = client(&h).await;

    let s = c
        .call(
            "account.signin.start",
            json!({ "harness": "fake", "provider": "openrouter", "model": "openai/gpt-x", "paste": true }),
        )
        .await
        .unwrap();
    let url = s["url"].as_str().unwrap();
    // No way back: OpenRouter shows the code instead.
    assert!(query(url, "callback_url").is_none() && query(url, "state").is_none(), "{url}");
    seen.lock().unwrap().challenge = query(url, "code_challenge").unwrap();

    // A wrong code fails the sign-in and says why.
    let failed = c.call("account.signin.code", json!({ "id": s["id"], "code": "bad" })).await.unwrap();
    assert_eq!(failed["state"], "failed");
    assert!(failed["error"].as_str().unwrap().contains("Invalid code or code_verifier"), "{failed}");
    assert!(c.call("account.list", json!({})).await.unwrap().as_array().unwrap().is_empty());

    // A new one with the right code adds the account, with the model picked.
    let s = c
        .call(
            "account.signin.start",
            json!({ "harness": "fake", "provider": "openrouter", "model": "openai/gpt-x", "paste": true }),
        )
        .await
        .unwrap();
    seen.lock().unwrap().challenge = query(s["url"].as_str().unwrap(), "code_challenge").unwrap();
    let done = c.call("account.signin.code", json!({ "id": s["id"], "code": "good-code" })).await.unwrap();
    assert_eq!(done["state"], "done", "{done}");
    assert_eq!(done["account"]["model"], "openai/gpt-x");

    // Cancelled: its code is no use after.
    let s = c
        .call("account.signin.start", json!({ "harness": "fake", "provider": "openrouter", "paste": true }))
        .await
        .unwrap();
    c.call("account.signin.cancel", json!({ "id": s["id"] })).await.unwrap();
    let gone = eventually(|| {
        let c = &c;
        let id = s["id"].clone();
        async move {
            let s = c.call("account.signin.get", json!({ "id": id })).await.ok()?;
            (s["state"] == "cancelled").then_some(s)
        }
    })
    .await;
    assert_eq!(gone["state"], "cancelled");
    assert!(c.call("account.signin.code", json!({ "id": s["id"], "code": "good-code" })).await.is_err());
    h.stop().await;
}
