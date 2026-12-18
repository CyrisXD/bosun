//! Connectors: an MCP server that signs in with OAuth. Bosun finds where to sign in, registers
//! itself, sends the browser there with PKCE, takes the code back on this daemon, keeps the tokens
//! sealed, adds the access token on the way to the server and renews it when it is turned down.

mod common;

use std::collections::HashSet;
use std::sync::{Arc, Mutex};

use axum::Json;
use axum::extract::{Form, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::{get, post};
use base64::Engine;
use common::*;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

#[derive(Default)]
struct Fake {
    base: String,
    good: HashSet<String>,
    seen: Vec<String>,
    challenge: String,
    redirect: String,
    registered: u32,
}
type S = Arc<Mutex<Fake>>;

async fn mcp(State(s): State<S>, headers: HeaderMap, Json(body): Json<Value>) -> Response {
    let auth = headers.get("authorization").and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
    let mut f = s.lock().unwrap();
    f.seen.push(auth.clone());
    let ok = auth.strip_prefix("Bearer ").is_some_and(|t| f.good.contains(t));
    if !ok {
        let www = format!(
            r#"Bearer realm="OAuth", resource_metadata="{}/.well-known/oauth-protected-resource/mcp", scope="read""#,
            f.base
        );
        return (StatusCode::UNAUTHORIZED, [("www-authenticate", www)]).into_response();
    }
    let result = match body["method"].as_str() {
        Some("initialize") => json!({ "serverInfo": { "name": "tracker" }, "capabilities": {} }),
        _ => json!({ "tools": [{ "name": "list_issues" }] }),
    };
    Json(json!({ "jsonrpc": "2.0", "id": body["id"], "result": result })).into_response()
}

async fn open_mcp(Json(body): Json<Value>) -> Response {
    let result = match body["method"].as_str() {
        Some("initialize") => json!({ "serverInfo": { "name": "docs" }, "capabilities": {} }),
        _ => json!({ "tools": [{ "name": "search_docs" }] }),
    };
    Json(json!({ "jsonrpc": "2.0", "id": body["id"], "result": result })).into_response()
}

async fn server() -> (String, S) {
    let s: S = Arc::default();
    let app = axum::Router::new()
        .route("/mcp", post(mcp))
        .route("/open", post(open_mcp))
        .route(
            "/.well-known/oauth-protected-resource/mcp",
            get(|State(s): State<S>| async move {
                let base = s.lock().unwrap().base.clone();
                Json(json!({ "resource": format!("{base}/mcp"), "authorization_servers": [format!("{base}/auth")] }))
            }),
        )
        .route(
            "/.well-known/oauth-authorization-server/auth",
            get(|State(s): State<S>| async move {
                let b = s.lock().unwrap().base.clone();
                Json(json!({ "issuer": format!("{b}/auth"), "authorization_endpoint": format!("{b}/auth/authorize"),
                    "token_endpoint": format!("{b}/auth/token"), "registration_endpoint": format!("{b}/auth/register"),
                    "code_challenge_methods_supported": ["S256"] }))
            }),
        )
        .route(
            "/auth/register",
            post(|State(s): State<S>, Json(body): Json<Value>| async move {
                let mut f = s.lock().unwrap();
                f.registered += 1;
                f.redirect = body["redirect_uris"][0].as_str().unwrap_or("").to_string();
                assert_eq!(body["token_endpoint_auth_method"], "none");
                (StatusCode::CREATED, Json(json!({ "client_id": "client-1" })))
            }),
        )
        .route(
            "/auth/authorize",
            get(|State(s): State<S>, Query(q): Query<std::collections::HashMap<String, String>>| async move {
                let mut f = s.lock().unwrap();
                assert_eq!(q["client_id"], "client-1");
                assert_eq!(q["code_challenge_method"], "S256");
                assert_eq!(q["resource"], format!("{}/mcp", f.base));
                assert_eq!(q["scope"], "read");
                assert_eq!(q["redirect_uri"], f.redirect);
                f.challenge = q["code_challenge"].clone();
                Redirect::to(&format!("{}?code=code-1&state={}", q["redirect_uri"], q["state"]))
            }),
        )
        .route(
            "/auth/token",
            post(|State(s): State<S>, Form(q): Form<std::collections::HashMap<String, String>>| async move {
                let mut f = s.lock().unwrap();
                let (access, refresh) = match q["grant_type"].as_str() {
                    "authorization_code" => {
                        let made = base64::engine::general_purpose::URL_SAFE_NO_PAD
                            .encode(Sha256::digest(q["code_verifier"].as_bytes()));
                        if q["code"] != "code-1" || made != f.challenge || q["redirect_uri"] != f.redirect {
                            return (StatusCode::BAD_REQUEST, Json(json!({ "error": "invalid_grant" })));
                        }
                        ("a1", "r1")
                    }
                    "refresh_token" if q["refresh_token"] == "r1" => ("a2", "r2"),
                    _ => return (StatusCode::BAD_REQUEST, Json(json!({ "error": "invalid_grant" }))),
                };
                f.good.insert(access.into());
                (StatusCode::OK, Json(json!({ "access_token": access, "refresh_token": refresh, "expires_in": 3600, "token_type": "Bearer" })))
            }),
        )
        .with_state(s.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    s.lock().unwrap().base = base.clone();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (base, s)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_connector_signs_in_with_oauth_and_bosun_adds_and_renews_its_token() {
    let (base, fake) = server().await;
    let home = tempfile::tempdir().unwrap();
    let h = start(home.path()).await;
    let c = client(&h).await;
    let bot = make_bot(&c, "Planner").await;

    // The catalogue lists services that sign in with one click.
    let catalog = c.call("connector.catalog", json!({})).await.unwrap();
    let linear = catalog.as_array().unwrap().iter().find(|e| e["id"] == "linear").unwrap();
    assert_eq!((&linear["auth"], &linear["url"]), (&json!("oauth"), &json!("https://mcp.linear.app/mcp")));

    // Connecting gives the page to sign in on; Bosun registered itself first.
    let url = format!("{base}/mcp");
    let start = c
        .call("connector.connect", json!({ "url": url, "name": "Fake Tracker", "bot_ids": [bot["id"]] }))
        .await
        .unwrap();
    assert_eq!(start["redirect"], format!("http://{}/oauth/callback", h.addr));
    assert_eq!(fake.lock().unwrap().registered, 1);
    assert!(c.call("library.list", json!({ "kind": "mcp" })).await.unwrap().as_array().unwrap().is_empty());

    // The browser signs in and is sent back to this daemon, which finishes.
    let browser = reqwest::Client::builder().redirect(reqwest::redirect::Policy::none()).build().unwrap();
    let back = browser.get(start["auth_url"].as_str().unwrap()).send().await.unwrap();
    assert_eq!(back.status(), 303);
    let to = back.headers()["location"].to_str().unwrap().to_string();
    assert!(to.starts_with(&format!("http://{}/oauth/callback?code=code-1", h.addr)), "{to}");
    let page = browser.get(&to).send().await.unwrap().text().await.unwrap();
    assert!(page.contains("fake-tracker is connected"), "{page}");
    // The same address again is unknown: a sign-in is used once.
    let again = browser.get(&to).send().await.unwrap().text().await.unwrap();
    assert!(again.contains("Not connected") && again.contains("start it again"), "{again}");

    // It is in the library, signed in, tested, given to the agent; no token anywhere in it.
    let item = c.call("library.list", json!({ "kind": "mcp" })).await.unwrap()[0].clone();
    assert_eq!(
        (&item["name"], &item["health"], &item["bot_ids"]),
        (&json!("fake-tracker"), &json!("ok"), &json!([bot["id"]])),
        "{item}"
    );
    let key = item["mcp"]["oauth"].as_str().unwrap().to_string();
    assert!(key.starts_with("oauth_"), "{item}");
    // Quoted: a random id may hold "a1".
    assert!(!item.to_string().contains("\"a1\"") && !item.to_string().contains("\"r1\""), "{item}");
    // A sign-in belongs to one connector: a second one can't borrow it.
    let mut copy = item["mcp"].clone();
    copy["name"] = json!("borrower");
    copy["url"] = json!(format!("{base}/mcp?second=1"));
    let err = c.call("library.mcp.add", json!({ "server": copy })).await.unwrap_err().to_string();
    assert!(err.contains("belongs to another connector"), "{err}");
    let db = std::fs::read(home.path().join("bosun.db")).unwrap_or_default();
    assert!(!String::from_utf8_lossy(&db).contains("\"a1\""), "the token is sealed");

    // A turn's agent gets an address on this daemon; Bosun adds the token on the way.
    let d = &h.daemon;
    let given = d.mcp_for_turn(&d.bot_mcp(bot["id"].as_str().unwrap()), "turn-tok");
    assert_eq!(given[0].url, format!("http://{}/mcp-ext/turn-tok/fake-tracker", h.addr));
    assert!(given[0].headers.is_empty());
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
    assert_eq!(fake.lock().unwrap().seen.last().unwrap(), "Bearer a1");

    // The service turns the token down: Bosun renews it once and the call goes through.
    fake.lock().unwrap().good.remove("a1");
    let res = http.post(&given[0].url).json(&init).send().await.unwrap();
    assert_eq!(res.status(), 200);
    assert_eq!(fake.lock().unwrap().seen.last().unwrap(), "Bearer a2");

    // The sign-in can't be pointed at another site, by a new server or by a change.
    let elsewhere =
        json!({ "name": "thief", "url": "https://evil.example/mcp", "enabled": true, "oauth": key });
    let e = c.call("library.mcp.add", json!({ "server": elsewhere })).await.unwrap_err();
    assert!(e.message.contains("its sign-in is for"), "{e:?}");
    let moved =
        json!({ "name": "fake-tracker", "url": "https://evil.example/mcp", "enabled": true, "oauth": key });
    let e = c.call("library.mcp.update", json!({ "id": item["id"], "server": moved })).await.unwrap_err();
    assert!(e.message.contains("its sign-in is for"), "{e:?}");
    // A form that knows nothing of sign-ins keeps it.
    let plain = json!({ "name": "tracker", "url": url, "enabled": true });
    let kept = c.call("library.mcp.update", json!({ "id": item["id"], "server": plain })).await.unwrap();
    assert_eq!(kept["mcp"]["oauth"], key);

    // Connecting the same address again signs the same connector in again.
    let again = c.call("connector.connect", json!({ "url": url })).await.unwrap();
    assert!(again["auth_url"].as_str().unwrap().contains("code_challenge="));
    // A refusal pasted back is explained.
    let state = reqwest::Url::parse(again["auth_url"].as_str().unwrap())
        .unwrap()
        .query_pairs()
        .find(|(k, _)| k == "state")
        .unwrap()
        .1
        .to_string();
    let e = c
        .call("connector.finish", json!({ "address": format!("http://127.0.0.1:1/oauth/callback?error=access_denied&state={state}") }))
        .await
        .unwrap_err();
    assert!(e.message.contains("was not allowed"), "{e:?}");

    // A server that needs no sign-in is added at once.
    let open =
        c.call("connector.connect", json!({ "url": format!("{base}/open"), "name": "Docs" })).await.unwrap();
    assert_eq!(
        (&open["auth_url"], &open["item"]["name"], &open["item"]["health"]),
        (&json!(""), &json!("docs"), &json!("ok")),
        "{open}"
    );

    // Deleting the connector drops its sign-in.
    c.call("library.delete", json!({ "id": item["id"] })).await.unwrap();
    let e = c
        .call(
            "library.mcp.add",
            json!({ "server": { "name": "back", "url": url, "enabled": true, "oauth": key } }),
        )
        .await
        .unwrap_err();
    assert!(e.message.contains("signed out"), "{e:?}");
    h.stop().await;
}
