//! An MCP server that needs a token: the token is kept in the vault, Bosun adds it on the way, and
//! the agent only gets an address on this daemon.

mod common;

use std::sync::{Arc, Mutex};

use axum::Json;
use axum::http::HeaderMap;
use axum::routing::post;
use common::*;
use serde_json::{Value, json};

/// A stand-in MCP server that answers only with `Authorization: Bearer good-token`, and notes
/// the Authorization headers it saw.
async fn server(seen: Arc<Mutex<Vec<String>>>) -> String {
    use axum::http::StatusCode;
    use axum::response::IntoResponse;
    let app = axum::Router::new().route(
        "/mcp",
        post(move |headers: HeaderMap, Json(body): Json<Value>| {
            let seen = seen.clone();
            async move {
                let auth =
                    headers.get("authorization").and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
                seen.lock().unwrap().push(auth.clone());
                if auth != "Bearer good-token" {
                    return StatusCode::UNAUTHORIZED.into_response();
                }
                let result = match body["method"].as_str() {
                    Some("initialize") => json!({ "serverInfo": { "name": "nurb" }, "capabilities": {} }),
                    _ => json!({ "tools": [{ "name": "build_part" }] }),
                };
                Json(json!({ "jsonrpc": "2.0", "id": body["id"], "result": result })).into_response()
            }
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    format!("http://{addr}/mcp")
}

#[tokio::test(flavor = "multi_thread")]
async fn a_token_from_the_vault_is_added_by_bosun_not_given_to_the_agent() {
    let seen = Arc::new(Mutex::new(vec![]));
    let url = server(seen.clone()).await;
    let home = tempfile::tempdir().unwrap();
    let h = start(home.path()).await;
    let c = client(&h).await;
    let bot = make_bot(&c, "Builder").await;

    // The token goes to the vault; the server keeps only which entry holds it.
    let key = c
        .call(
            "vault.add",
            json!({ "kind": "api_key", "name": "nurb token", "origin": url, "secret": "Bearer good-token", "prefix": "" }),
        )
        .await
        .unwrap();
    let nurb = json!({ "name": "nurb", "command": "", "url": url, "enabled": true,
        "headers": [{ "name": "Authorization", "vault": key["id"] }] });

    // Test: without the header it is refused; with it, the tools show.
    let bare = c.call("mcp.test", json!({ "url": url })).await.unwrap();
    assert_eq!(bare["ok"], false);
    let t = c.call("mcp.test", nurb.clone()).await.unwrap();
    assert_eq!(
        (&t["ok"], &t["server"], &t["tools"]),
        (&json!(true), &json!("nurb"), &json!(["build_part"])),
        "{t}"
    );

    // Into the library, given to the bot. A test of the stored server keeps its health and size.
    let saved = c.call("library.mcp.add", json!({ "server": nurb, "bot_ids": [bot["id"]] })).await.unwrap();
    let stored = saved["mcp"].to_string();
    assert!(!stored.contains("good-token"), "the secret is in the library: {stored}");
    assert_eq!(saved["bot_ids"], json!([bot["id"]]));
    let t = c.call("mcp.test", json!({ "id": saved["id"] })).await.unwrap();
    assert_eq!(t["ok"], true, "{t}");
    let after = c.call("library.list", json!({ "kind": "mcp" })).await.unwrap()[0].clone();
    assert_eq!(after["health"], "ok");
    assert!(after["tokens"].as_u64().unwrap() > 5 && after["checked_at"].is_number(), "{after}");

    // A bad header name, or headers on a command server, are refused.
    for (bad, why) in [
        (
            json!({ "name": "x", "url": url, "enabled": true, "headers": [{ "name": "Bad Name", "value": "1" }] }),
            "header name",
        ),
        (
            json!({ "name": "x", "command": "true", "enabled": true, "headers": [{ "name": "A", "value": "1" }] }),
            "URL server",
        ),
        (
            json!({ "name": "x", "command": "true", "enabled": true, "env": [{ "name": "A-B", "value": "1" }] }),
            "variable name",
        ),
    ] {
        let e = c.call("library.mcp.add", json!({ "server": bad })).await.unwrap_err();
        assert!(e.message.contains(why), "{e:?}");
    }

    // A key kept for another site is not sent here, not by a test and not from settings.
    let other = c
        .call("vault.add", json!({ "kind": "api_key", "name": "elsewhere", "origin": "https://api.example.com", "secret": "other-key" }))
        .await
        .unwrap();
    let stolen = json!({ "url": url, "headers": [{ "name": "X-Key", "vault": other["id"] }] });
    let e = c.call("mcp.test", stolen.clone()).await.unwrap_err();
    assert!(e.message.contains("kept for https://api.example.com"), "{e:?}");
    let e = c
        .call(
            "library.mcp.add",
            json!({ "server": { "name": "x", "enabled": true, "url": url, "headers": [{ "name": "X-Key", "vault": other["id"] }] } }),
        )
        .await
        .unwrap_err();
    assert!(e.message.contains("Type the secret again"), "{e:?}");
    // A command server's secret is kept under its own made-up origin, and only it can use it.
    let env_key = c
        .call("vault.add", json!({ "kind": "api_key", "name": "notes token", "origin": bosund::mcp_ext::env_origin("notes"), "secret": "s3", "prefix": "" }))
        .await
        .unwrap();
    let with_env = |name: &str| json!({ "name": name, "command": "true", "enabled": true, "env": [{ "name": "T", "vault": env_key["id"] }] });
    c.call("library.mcp.add", json!({ "server": with_env("notes"), "bot_ids": [bot["id"]] })).await.unwrap();
    let e = c.call("library.mcp.add", json!({ "server": with_env("other") })).await.unwrap_err();
    assert!(e.message.contains("not for this server"), "{e:?}");

    // What a turn's agent gets: an address on this daemon, no header, no secret.
    let d = &h.daemon;
    let servers = d.bot_mcp(bot["id"].as_str().unwrap());
    assert_eq!(servers.len(), 2);
    let mut given = d.mcp_for_turn(&servers, "turn-tok");
    given.retain(|m| m.name == "nurb");
    assert_eq!(given[0].url, format!("http://{}/mcp-ext/turn-tok/nurb", h.addr));
    assert!(given[0].headers.is_empty());

    // Through that address, during the turn, the server gets the token.
    bosund::lock(&d.turns.mcp).insert(
        "turn-tok".into(),
        bosund::turns::TurnCtx {
            no_tools: false,
            bot_id: bot["id"].as_str().unwrap().into(),
            chat_id: bot["chat_id"].as_str().unwrap().into(),
            message_id: String::new(),
            unattended: false,
            approval_mode: None,
            run_id: None,
            from_owner: true,
        },
    );
    let http = reqwest::Client::new();
    let init = json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {} });
    let res = http.post(&given[0].url).json(&init).send().await.unwrap();
    assert_eq!(res.status(), 200);
    assert_eq!(res.json::<Value>().await.unwrap()["result"]["serverInfo"]["name"], "nurb");
    assert_eq!(seen.lock().unwrap().last().unwrap(), "Bearer good-token");
    // A token the agent might try to send is replaced, and an unknown turn gets nothing.
    let res = http.post(&given[0].url).bearer_auth("guess").json(&init).send().await.unwrap();
    assert_eq!(res.status(), 200);
    let res = http.post(given[0].url.replace("turn-tok", "other")).json(&init).send().await.unwrap();
    assert_eq!(res.status(), 401);
    h.stop().await;
}
