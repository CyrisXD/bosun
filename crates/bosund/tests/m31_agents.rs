//! Agents instead of accounts: a bot picks agent, model and thinking; where the model runs (its
//! source) follows from the pick. Sign-ins belong to the machine, one in use per agent, and a bot
//! may be pinned to one. A usage limit waits for its reset; a lost sign-in asks to sign in again.
//! Stand-ins only: the fake agent, a fake API and a fake Ollama. No real CLI, key or network.

mod common;

use std::sync::{Arc, Mutex};

use axum::Json;
use axum::http::HeaderMap;
use axum::routing::{get, post};
use bosun_cli::Client;
use common::*;
use serde_json::{Value, json};

const KEY: &str = "sk-ant-test-0123456789";

/// An Anthropic-style API that answers "pong" and notes the key and model of each call.
async fn fake_api(seen: Arc<Mutex<Vec<(String, String)>>>) -> String {
    let app = axum::Router::new().route(
        "/v1/messages",
        post(move |headers: HeaderMap, Json(body): Json<Value>| {
            let seen = seen.clone();
            async move {
                let key = headers.get("x-api-key").and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
                seen.lock().unwrap().push((key, body["model"].as_str().unwrap_or("").to_string()));
                Json(json!({
                    "id": "msg_1", "type": "message", "role": "assistant", "model": body["model"],
                    "content": [{ "type": "text", "text": "pong" }],
                    "usage": { "input_tokens": 10, "output_tokens": 2 }
                }))
            }
        }),
    );
    serve(app).await
}

/// A stand-in Ollama with one model that answers the Messages API.
async fn fake_ollama() -> String {
    let app = axum::Router::new()
        .route(
            "/v1/models",
            get(|| async { Json(json!({ "data": [{ "id": "qwen-small", "context_length": 32768 }] })) }),
        )
        .route(
            "/v1/messages",
            post(|Json(body): Json<Value>| async move {
                Json(json!({
                    "id": "msg_local", "type": "message", "role": "assistant", "model": body["model"],
                    "content": [{ "type": "text", "text": "local pong" }],
                    "usage": { "input_tokens": 5, "output_tokens": 2 }
                }))
            }),
        )
        .route("/api/show", post(|| async { Json(json!({ "capabilities": ["completion"] })) }));
    serve(app).await
}

async fn serve(app: axum::Router) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    format!("http://{addr}")
}

/// A sign-in folder of the fake agent, signed in as `email`.
fn signin_folder(email: &str) -> tempfile::TempDir {
    let d = tempfile::tempdir().unwrap();
    std::fs::write(d.path().join(".fake-login"), format!("{email}\nmax\n")).unwrap();
    d
}

async fn add_signin(c: &Client, name: &str, dir: &std::path::Path) -> Value {
    c.call("account.add", json!({ "name": name, "harness": "fake", "config_dir": dir })).await.unwrap()
}

async fn add_key(c: &Client, url: &str) -> Value {
    c.call("vault.add", json!({ "kind": "api_key", "name": "Work key", "origin": url, "secret": KEY }))
        .await
        .unwrap();
    c.call(
        "source.add_key",
        json!({ "provider": "anthropic", "vault_key": "Work key", "base_url": format!("{url}/v1") }),
    )
    .await
    .unwrap()
}

/// The first card block of `kind` in a chat that is still open.
async fn open_card(c: &Client, chat: &str, kind: &str) -> Value {
    eventually(|| async {
        let all = c.call("chat.messages", json!({ "chat_id": chat })).await.unwrap();
        all.as_array()
            .unwrap()
            .iter()
            .flat_map(|m| m["blocks"].as_array().cloned().unwrap_or_default())
            .find(|b| b["type"] == kind && b["answer"].is_null())
    })
    .await
}

/// What the fake agent said a variable is, in a turn of `chat`.
async fn env_in(c: &Client, chat: &str, var: &str) -> String {
    let text = text_of(&say(c, chat, &format!("[[env:{var}]]")).await);
    text.lines().last().unwrap_or("").to_string()
}

fn now_secs() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs()
}

#[tokio::test(flavor = "multi_thread")]
async fn old_pins_to_api_and_local_accounts_become_sources_and_sign_in_pins_stay() {
    let seen = Arc::new(Mutex::new(vec![]));
    let url = fake_api(seen.clone()).await;
    let ollama = fake_ollama().await;
    let home = tempfile::tempdir().unwrap();
    let places = vec![("ollama".to_string(), ollama.clone())];
    let h = start_with(home.path(), move |c| c.local_models = Some(places)).await;
    let c = client(&h).await;
    let team = signin_folder("team@example.com");

    c.call("vault.add", json!({ "kind": "api_key", "name": "Router key", "origin": url, "secret": KEY }))
        .await
        .unwrap();
    let router = c
        .call(
            "account.add",
            json!({ "name": "Router", "harness": "fake", "kind": "api", "provider": "anthropic",
                "base_url": format!("{url}/v1"), "vault_key": "Router key", "model": "router-model" }),
        )
        .await
        .unwrap();
    let local = c
        .call(
            "account.add",
            json!({ "name": "Splashy", "harness": "fake", "kind": "api", "provider": "ollama", "base_url": ollama, "model": "qwen-small" }),
        )
        .await
        .unwrap();
    let login = add_signin(&c, "Claude Team", team.path()).await;

    // Bots as they were stored before: pinned by account name or id.
    let (on_router, on_local, on_team, plain) = (
        make_bot(&c, "Fetch").await,
        make_bot(&c, "Mac").await,
        make_bot(&c, "Client").await,
        make_bot(&c, "Plain").await,
    );
    let d = &h.daemon;
    for (bot, pin, model) in [
        (&on_router, router["name"].as_str().unwrap(), None),
        (&on_local, local["id"].as_str().unwrap(), Some("qwen-small")),
        (&on_team, login["id"].as_str().unwrap(), Some("fake-deep")),
    ] {
        let mut b = d.db.bot(bot["id"].as_str().unwrap()).unwrap();
        b.account = Some(pin.into());
        b.model = model.map(str::to_string);
        d.db.save_bot(&b).unwrap();
    }

    assert_eq!(d.migrate_agents().unwrap(), 2);
    assert_eq!(d.migrate_agents().unwrap(), 0, "running it again changes nothing");
    let get = |b: &Value| d.db.bot(b["id"].as_str().unwrap()).unwrap();
    let b = get(&on_router);
    assert_eq!(
        (b.source.as_deref(), b.model.as_deref(), b.account),
        (router["id"].as_str(), Some("router-model"), None)
    );
    let b = get(&on_local);
    assert_eq!(
        (b.source.as_deref(), b.model.as_deref(), b.account),
        (Some("ollama"), Some("qwen-small"), None)
    );
    let b = get(&on_team);
    assert_eq!((b.source, b.account.as_deref()), (None, login["id"].as_str()), "a sign-in pin stays a pin");
    assert_eq!((get(&plain).source, get(&plain).account), (None, None));
    // Nothing was signed out or removed.
    assert_eq!(c.call("account.list", json!({})).await.unwrap().as_array().unwrap().len(), 3);
    assert!(team.path().join(".fake-login").exists());

    // The same route as before: the model through the proxy with the account's key.
    let chat = on_router["chat_id"].as_str().unwrap();
    let text = text_of(&say(&c, chat, "[[api:router-model]] [[env:ANTHROPIC_BASE_URL]] [[args]]").await);
    assert!(text.contains("api 200: pong"), "{text}");
    assert!(text.contains(&format!("/proxy/{}", router["id"].as_str().unwrap())), "{text}");
    assert!(text.contains("--model router-model"), "{text}");
    assert_eq!(seen.lock().unwrap().last().unwrap(), &(KEY.to_string(), "router-model".to_string()));
    // The local bot runs on the account it had, not a new one.
    let chat = on_local["chat_id"].as_str().unwrap();
    let text = text_of(&say(&c, chat, "[[api:qwen-small]] [[env:ANTHROPIC_BASE_URL]]").await);
    assert!(text.contains("api 200: local pong") && text.contains(local["id"].as_str().unwrap()), "{text}");
    // The sign-in pin runs in its folder.
    let chat = on_team["chat_id"].as_str().unwrap();
    assert_eq!(env_in(&c, chat, "CLAUDE_CONFIG_DIR").await, team.path().to_string_lossy());
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn models_are_grouped_by_where_they_run() {
    let ollama = fake_ollama().await;
    let seen = Arc::new(Mutex::new(vec![]));
    let url = fake_api(seen.clone()).await;
    let home = tempfile::tempdir().unwrap();
    let places = vec![
        ("ollama".to_string(), ollama.clone()),
        ("splash".to_string(), "http://127.0.0.1:9".to_string()),
    ];
    let h = start_with(home.path(), move |c| c.local_models = Some(places)).await;
    let c = client(&h).await;

    // Only the agent's own sign-in, and the server that runs: nothing to set up.
    let groups = c.call("model.choices", json!({ "harness": "fake" })).await.unwrap();
    let kinds: Vec<(&str, &str, &str)> = groups
        .as_array()
        .unwrap()
        .iter()
        .map(|g| (g["source"].as_str().unwrap(), g["kind"].as_str().unwrap(), g["label"].as_str().unwrap()))
        .collect();
    assert_eq!(
        kinds,
        [("", "signin", "Claude subscription"), ("ollama", "local", "On this computer · Ollama")]
    );
    assert_eq!(groups[0]["models"][0]["id"], "fake-deep");
    assert_eq!(groups[1]["models"][0]["id"], "qwen-small");
    assert_eq!(groups[1]["models"][0]["efforts"], json!([]), "Ollama says it does not think");
    assert_eq!(groups[1]["models"][0]["default"], true);

    // An API key is a source for every agent it fits, once.
    let key = add_key(&c, &url).await;
    assert_eq!((key["harness"].as_str(), key["name"].as_str()), (Some(""), Some("Anthropic API key")));
    let groups = c.call("model.choices", json!({ "harness": "fake" })).await.unwrap();
    let last = groups.as_array().unwrap().last().unwrap();
    assert_eq!(
        (last["source"].clone(), last["kind"].clone(), last["label"].clone()),
        (key["id"].clone(), json!("key"), json!("Anthropic API key"))
    );
    assert!(last["models"].as_array().unwrap().iter().any(|m| m["id"] == "sonnet"), "{last}");
    let codex = c.call("model.choices", json!({ "harness": "codex" })).await.unwrap();
    assert!(
        !codex.as_array().unwrap().iter().any(|g| g["kind"] == "key"),
        "Codex does not speak Anthropic's API: {codex}"
    );

    // Settings lists the sources: the servers (running or not) and the key, with who uses them.
    let bot = make_bot(&c, "Keyed").await;
    c.call("bot.update", json!({ "id": bot["id"], "source": key["id"], "model": "sonnet" })).await.unwrap();
    let sources = c.call("source.list", json!({})).await.unwrap();
    let find = |id: &str| sources.as_array().unwrap().iter().find(|s| s["id"] == id).cloned().unwrap();
    assert_eq!(
        (find("ollama")["ready"].clone(), find("ollama")["detail"].clone()),
        (json!(true), json!("Running · 1 model"))
    );
    assert_eq!(find("splash")["ready"], false);
    let k = find(key["id"].as_str().unwrap());
    assert_eq!((k["detail"].clone(), k["bots"].clone()), (json!("key: Work key"), json!(["Keyed"])));

    // Removing a source sends its bots back to the sign-in.
    c.call("source.remove", json!({ "id": key["id"] })).await.unwrap();
    let b = c.call("bot.get", json!({ "id": bot["id"] })).await.unwrap();
    assert_eq!((b["source"].clone(), b["model"].clone()), (Value::Null, Value::Null));
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_pick_runs_through_the_proxy_on_its_source() {
    let seen = Arc::new(Mutex::new(vec![]));
    let url = fake_api(seen.clone()).await;
    let ollama = fake_ollama().await;
    let home = tempfile::tempdir().unwrap();
    let places = vec![("ollama".to_string(), ollama.clone())];
    let h = start_with(home.path(), move |c| c.local_models = Some(places)).await;
    let c = client(&h).await;
    let key = add_key(&c, &url).await;
    let bot = make_bot(&c, "Picker").await;
    let chat = bot["chat_id"].as_str().unwrap();

    // An API key: the agent gets a turn token and the proxy, never the key.
    c.call("bot.update", json!({ "id": bot["id"], "source": key["id"], "model": "claude-test" }))
        .await
        .unwrap();
    let text = text_of(
        &say(
            &c,
            chat,
            "[[api:claude-test]] [[env:ANTHROPIC_BASE_URL]] [[env:ANTHROPIC_AUTH_TOKEN]] [[args]]",
        )
        .await,
    );
    assert!(
        text.contains("api 200: pong") && text.contains(&format!("/proxy/{}", key["id"].as_str().unwrap())),
        "{text}"
    );
    assert!(text.contains("turn_") && !text.contains(KEY), "{text}");
    assert!(text.contains("--model claude-test"), "{text}");
    assert_eq!(seen.lock().unwrap().last().unwrap(), &(KEY.to_string(), "claude-test".to_string()));
    let rows = c.call("usage.list", json!({ "from": 0 })).await.unwrap();
    assert_eq!(rows[0]["account"], "Anthropic API key");

    // A server on this computer: picked by its kind, its account made the first time.
    c.call("bot.update", json!({ "id": bot["id"], "source": "ollama", "model": "qwen-small" }))
        .await
        .unwrap();
    let text = text_of(&say(&c, chat, "[[api:qwen-small]] [[env:ANTHROPIC_DEFAULT_HAIKU_MODEL]]").await);
    assert!(text.contains("api 200: local pong") && text.contains("qwen-small"), "{text}");
    let made: Vec<Value> = c.call("account.list", json!({})).await.unwrap().as_array().unwrap().clone();
    let mac: Vec<&Value> = made.iter().filter(|a| a["provider"] == "ollama").collect();
    assert_eq!((mac.len(), mac[0]["name"].as_str()), (1, Some("Ollama on this computer")));
    // Picked again: the same account.
    say(&c, chat, "again").await;
    assert_eq!(c.call("account.list", json!({})).await.unwrap().as_array().unwrap().len(), made.len());

    // Back to the sign-in: no proxy.
    c.call("bot.update", json!({ "id": bot["id"], "source": "", "model": "" })).await.unwrap();
    assert!(!env_in(&c, chat, "ANTHROPIC_BASE_URL").await.contains("/proxy/"));
    // An `account` naming an API account (an older app, the CLI) is taken as the source.
    let b = c.call("bot.update", json!({ "id": bot["id"], "account": key["name"] })).await.unwrap();
    assert_eq!((b["account"].clone(), b["source"].clone()), (Value::Null, key["id"].clone()));
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn one_sign_in_is_in_use_per_agent_and_a_bot_can_be_pinned_to_another() {
    let home = tempfile::tempdir().unwrap();
    let own = signin_folder("owner@example.com");
    let own_dir = own.path().to_path_buf();
    let h = start_with(home.path(), move |c| c.claude_config_dir = Some(own_dir)).await;
    // The agent's own: whatever this process runs with (nothing set here, or the owner's shell).
    let own_path = std::env::var("CLAUDE_CONFIG_DIR").unwrap_or_else(|_| "(unset)".into());
    let c = client(&h).await;
    let (work, client_dir) = (signin_folder("work@example.com"), signin_folder("client@example.com"));
    let work_acct = add_signin(&c, "Work", work.path()).await;
    let client_acct = add_signin(&c, "Client", client_dir.path()).await;
    let bot = make_bot(&c, "Deck").await;
    let pinned = make_bot(&c, "Billing").await;
    let (chat, pchat) = (bot["chat_id"].as_str().unwrap(), pinned["chat_id"].as_str().unwrap());

    // The agent's own sign-in is in use until another is picked; nothing is set on the bot.
    let list = c.call("agent.list", json!({})).await.unwrap();
    let fake = list.as_array().unwrap().iter().find(|a| a["harness"] == "fake").unwrap().clone();
    assert_eq!(fake["state"], "ready");
    let names: Vec<(&str, &str, bool)> = fake["signins"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| (s["name"].as_str().unwrap(), s["email"].as_str().unwrap(), s["in_use"].as_bool().unwrap()))
        .collect();
    assert_eq!(
        names,
        [
            ("System default", "owner@example.com", true),
            ("Client", "client@example.com", false),
            ("Work", "work@example.com", false)
        ]
    );
    assert_eq!(env_in(&c, chat, "CLAUDE_CONFIG_DIR").await, own_path);

    // Work in use: every bot on the agent runs there from its next turn.
    c.call("agent.signin.use", json!({ "harness": "fake", "id": work_acct["id"] })).await.unwrap();
    assert_eq!(env_in(&c, chat, "CLAUDE_CONFIG_DIR").await, work.path().to_string_lossy());
    // A pin wins over the one in use.
    c.call("bot.update", json!({ "id": pinned["id"], "account": client_acct["id"] })).await.unwrap();
    assert_eq!(env_in(&c, pchat, "CLAUDE_CONFIG_DIR").await, client_dir.path().to_string_lossy());
    let fake = c
        .call("agent.list", json!({}))
        .await
        .unwrap()
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["harness"] == "fake")
        .unwrap()
        .clone();
    assert_eq!(fake["signins"][2]["in_use"], true);
    assert_eq!(fake["signins"][1]["pinned"], json!(["Billing"]));
    // Unpinned, it follows the agent again.
    c.call("bot.update", json!({ "id": pinned["id"], "account": "" })).await.unwrap();
    assert_eq!(env_in(&c, pchat, "CLAUDE_CONFIG_DIR").await, work.path().to_string_lossy());

    // Removing the sign-in in use goes back to the system default; its folder is the owner's
    // own (not one Bosun made), so it stays signed in.
    c.call("agent.signin.remove", json!({ "id": work_acct["id"] })).await.unwrap();
    assert_eq!(env_in(&c, chat, "CLAUDE_CONFIG_DIR").await, own_path);
    assert!(work.path().join(".fake-login").exists());
    // A model source is not a sign-in.
    assert!(c.call("agent.signin.use", json!({ "harness": "fake", "id": "nope" })).await.is_err());
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_usage_limit_waits_for_its_reset_and_the_turn_carries_on() {
    let home = tempfile::tempdir().unwrap();
    // Limited for two more seconds (as the agent sees it). The daemon's clock stands just before
    // the reset, so its wait is the margin it adds past the reset, not the two seconds as well.
    let reset = now_secs() + 2;
    let clock = bosund::FakeClock::new(reset as i64 * 1000 - 100);
    let h = start_with(home.path(), move |c| c.clock = clock).await;
    let c = client(&h).await;
    let main = signin_folder("main@example.com");
    std::fs::write(main.path().join("usage-limited"), reset.to_string()).unwrap();
    let acct = add_signin(&c, "Main", main.path()).await;
    c.call("agent.signin.use", json!({ "harness": "fake", "id": acct["id"] })).await.unwrap();
    let bot = make_bot(&c, "Deck").await;
    let chat = bot["chat_id"].as_str().unwrap();
    c.call("chat.subscribe", json!({ "chat_id": chat })).await.unwrap();
    c.call("chat.send", json!({ "chat_id": chat, "text": "hello" })).await.unwrap();

    // Not a failed turn: a card says it waits, and the bot shows when the limit resets.
    let card = open_card(&c, chat, "limit").await;
    assert_eq!((card["harness"].as_str(), card["signin"].as_str()), (Some("fake"), Some("Main")));
    assert!(card["resets_at"].as_i64().unwrap() > 0);
    let waiting = c.call("bot.get", json!({ "id": bot["id"] })).await.unwrap();
    assert_eq!((waiting["limited"].clone(), waiting["status"].clone()), (json!(true), json!("waiting")));
    assert_eq!(waiting["limit_resets_at"], card["resets_at"]);

    // After the reset it carries on by itself.
    let done = wait_done(&c, chat).await;
    assert_eq!((done["status"].as_str(), text_of(&done).as_str()), (Some("done"), "You said: hello"));
    let shown = block(&done, "limit").unwrap();
    assert_eq!(shown["answer"], "resumed");
    assert_eq!(c.call("bot.get", json!({ "id": bot["id"] })).await.unwrap()["limited"], false);
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn switching_sign_ins_by_hand_ends_the_wait_at_once() {
    let home = tempfile::tempdir().unwrap();
    let h = start(home.path()).await;
    let c = client(&h).await;
    let (main, spare) = (signin_folder("main@example.com"), signin_folder("spare@example.com"));
    std::fs::write(main.path().join("usage-limited"), (now_secs() + 3600).to_string()).unwrap();
    let acct = add_signin(&c, "Main", main.path()).await;
    let spare_acct = add_signin(&c, "Spare", spare.path()).await;
    c.call("agent.signin.use", json!({ "harness": "fake", "id": acct["id"] })).await.unwrap();
    let bot = make_bot(&c, "Deck").await;
    let chat = bot["chat_id"].as_str().unwrap();
    c.call("chat.subscribe", json!({ "chat_id": chat })).await.unwrap();
    c.call("chat.send", json!({ "chat_id": chat, "text": "[[env:CLAUDE_CONFIG_DIR]]" })).await.unwrap();
    let card = open_card(&c, chat, "limit").await;
    // The agent's limit is noted for the sign-in, with when it resets.
    let fake = c
        .call("agent.list", json!({}))
        .await
        .unwrap()
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["harness"] == "fake")
        .unwrap()
        .clone();
    assert_eq!(fake["signins"][1]["limit"]["limited"], true);

    // Nothing switches by itself: the owner picks the spare sign-in on the Agents page.
    c.call("agent.signin.use", json!({ "harness": "fake", "id": spare_acct["id"] })).await.unwrap();
    let done = wait_done(&c, chat).await;
    assert_eq!(done["status"], "done");
    assert!(text_of(&done).ends_with(&*spare.path().to_string_lossy()), "{done}");
    assert_eq!(block(&done, "limit").unwrap()["answer"], "switched");

    // Waiting again, the owner can stop it.
    c.call("agent.signin.use", json!({ "harness": "fake", "id": acct["id"] })).await.unwrap();
    c.call("chat.send", json!({ "chat_id": chat, "text": "again" })).await.unwrap();
    let card2 = open_card(&c, chat, "limit").await;
    assert_ne!(card2["card_id"], card["card_id"]);
    c.call("card.answer", json!({ "card_id": card2["card_id"], "answer": "stop" })).await.unwrap();
    let done = wait_done(&c, chat).await;
    assert_eq!(done["status"], "error");
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_lost_sign_in_is_a_card_to_sign_in_again_and_the_turn_carries_on() {
    let home = tempfile::tempdir().unwrap();
    let h = start(home.path()).await;
    let c = client(&h).await;
    let main = signin_folder("main@example.com");
    std::fs::write(main.path().join("signed-out"), "").unwrap();
    let acct = add_signin(&c, "Main", main.path()).await;
    c.call("agent.signin.use", json!({ "harness": "fake", "id": acct["id"] })).await.unwrap();
    let bot = make_bot(&c, "Deck").await;
    let chat = bot["chat_id"].as_str().unwrap();
    c.call("chat.subscribe", json!({ "chat_id": chat })).await.unwrap();
    c.call("chat.send", json!({ "chat_id": chat, "text": "hello" })).await.unwrap();

    let card = open_card(&c, chat, "sign_in").await;
    assert_eq!(
        (card["harness"].as_str(), card["signin_id"].clone(), card["name"].as_str()),
        (Some("fake"), acct["id"].clone(), Some("Main"))
    );
    // "Sign in again" runs the agent's login in that very folder; the browser says yes.
    c.call("card.answer", json!({ "card_id": card["card_id"], "answer": "signin" })).await.unwrap();
    eventually(|| async { main.path().join("signed-out").exists().then_some(()) }).await;
    std::fs::write(main.path().join(".fake-approve"), "main@example.com\nmax\n").unwrap();

    let done = wait_done(&c, chat).await;
    assert_eq!((done["status"].as_str(), text_of(&done).as_str()), (Some("done"), "You said: hello"));
    assert_eq!(block(&done, "sign_in").unwrap()["answer"], "signed_in");
    // Nothing new was added: it was the same sign-in.
    assert_eq!(c.call("account.list", json!({})).await.unwrap().as_array().unwrap().len(), 1);
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn agents_say_what_they_need_and_install_with_one_click() {
    let home = tempfile::tempdir().unwrap();
    let (claude_own, codex_own, bin) =
        (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    // An installer stand-in: it puts a `codex` that prints a version where the daemon looks.
    let codex = bin.path().join("codex");
    let installer = bin.path().join("installer");
    std::fs::write(
        &installer,
        format!("#!/bin/sh\necho \"installing $2\"\nprintf '#!/bin/sh\\necho codex-cli 0.199.0\\n' > {codex:?}\nchmod +x {codex:?}\necho done\n"),
    )
    .unwrap();
    // A Claude Code too old for Bosun.
    let old_claude = bin.path().join("claude-old");
    std::fs::write(&old_claude, "#!/bin/sh\necho '1.0.3 (Claude Code)'\n").unwrap();
    for f in [&installer, &old_claude] {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(f, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let (cl, cx, inst, codex_bin, old) = (
        claude_own.path().to_path_buf(),
        codex_own.path().to_path_buf(),
        installer.clone(),
        codex.clone(),
        old_claude.clone(),
    );
    let h = start_with(home.path(), move |c| {
        c.claude_config_dir = Some(cl);
        c.codex_home = Some(cx);
        c.agent_installer = Some(inst);
        c.codex_bin = codex_bin;
        c.claude_bin = old;
    })
    .await;
    let c = client(&h).await;
    let state =
        |list: &Value, h: &str| list.as_array().unwrap().iter().find(|a| a["harness"] == h).unwrap().clone();

    let list = c.call("agent.list", json!({})).await.unwrap();
    let names: Vec<&str> = list.as_array().unwrap().iter().map(|a| a["harness"].as_str().unwrap()).collect();
    assert_eq!(names, ["claude", "codex", "pi", "antigravity", "fake"]);
    let claude = state(&list, "claude");
    assert_eq!((claude["state"].as_str(), claude["version"].as_str()), (Some("old"), Some("1.0.3")));
    assert!(claude["hint"].as_str().unwrap().contains("2.0.0"), "{claude}");
    let codex_now = state(&list, "codex");
    assert_eq!(
        (codex_now["state"].as_str(), codex_now["can_install"].as_bool()),
        (Some("missing"), Some(true))
    );
    let pi = state(&list, "pi");
    assert_eq!((pi["state"].as_str(), pi["version"].as_str()), (Some("ready"), Some("9.9.9")));
    // Antigravity installs with Google's own installer, not npm, and signs in with Google.
    let agy = state(&list, "antigravity");
    assert_eq!((agy["can_install"].as_bool(), agy["can_sign_in"].as_bool()), (Some(true), Some(true)));

    // One click installs it, in the background, with what it printed.
    let job = c.call("agent.install", json!({ "harness": "codex" })).await.unwrap();
    assert_eq!((job["action"].as_str(), job["state"].as_str()), (Some("install"), Some("running")));
    let done = eventually(|| async {
        let s = state(&c.call("agent.list", json!({})).await.unwrap(), "codex");
        (s["job"]["state"] == "done").then_some(s)
    })
    .await;
    assert!(done["job"]["log"].as_str().unwrap().contains("installing codex"), "{done}");
    // Installed now, and not signed in: the next step is to sign in.
    assert_eq!((done["state"].as_str(), done["version"].as_str()), (Some("signin"), Some("0.199.0")));
    // Signed in (the CLI's own file): ready.
    std::fs::write(claude_own.path().join("unused"), "").unwrap();
    std::fs::write(
        h.daemon.config.codex_home.as_ref().unwrap().join("auth.json"),
        r#"{"OPENAI_API_KEY":"sk-fake"}"#,
    )
    .unwrap();
    h.daemon.agents_changed();
    assert_eq!(state(&c.call("agent.list", json!({})).await.unwrap(), "codex")["state"], "ready");
    assert!(c.call("agent.install", json!({ "harness": "fake" })).await.is_err());
    h.stop().await;
}

/// Hidden turns nobody watches (a clear's summary, a quiet compaction) don't wait on a limit
/// card: the clear archives without a summary and says so, the compaction just fails.
#[tokio::test(flavor = "multi_thread")]
async fn hidden_unattended_turns_do_not_wait_on_cards() {
    let home = tempfile::tempdir().unwrap();
    let h = start(home.path()).await;
    let c = client(&h).await;
    let main = signin_folder("main@example.com");
    let acct = add_signin(&c, "Main", main.path()).await;
    c.call("agent.signin.use", json!({ "harness": "fake", "id": acct["id"] })).await.unwrap();
    let bot = make_bot(&c, "Deck").await;
    let chat = bot["chat_id"].as_str().unwrap();
    say(&c, chat, "hello").await;
    std::fs::write(main.path().join("usage-limited"), (now_secs() + 3600).to_string()).unwrap();

    let started = std::time::Instant::now();
    let e = c.call("chat.compact", json!({ "chat_id": chat })).await.unwrap_err();
    assert!(e.to_string().contains("usage limit"), "{e}");
    let divider = tokio::time::timeout(
        std::time::Duration::from_secs(10),
        c.call("chat.clear", json!({ "chat_id": chat })),
    )
    .await
    .expect("does not hang")
    .unwrap();
    assert!(started.elapsed() < std::time::Duration::from_secs(10));
    let b = block(&divider, "cleared").unwrap();
    assert_eq!(b["title"], "Not saved to memory");
    assert!(b["summary"].as_str().unwrap().contains("Deck: Hit the usage limit"), "{b}");
    assert_eq!(b["path"], "");
    assert_eq!(b["count"], 2);
    // No limit card was posted for it.
    let msgs = c.call("chat.messages", json!({ "chat_id": chat })).await.unwrap();
    assert_eq!(msgs.as_array().unwrap().len(), 1, "{msgs}");
    h.stop().await;
}

/// A restart while a turn waits for a usage limit says so on the message, with the reset.
#[tokio::test(flavor = "multi_thread")]
async fn a_restart_during_a_limit_wait_says_what_it_waited_for() {
    let home = tempfile::tempdir().unwrap();
    let h = start(home.path()).await;
    let c = client(&h).await;
    let main = signin_folder("main@example.com");
    std::fs::write(main.path().join("usage-limited"), (now_secs() + 3600).to_string()).unwrap();
    let acct = add_signin(&c, "Main", main.path()).await;
    c.call("agent.signin.use", json!({ "harness": "fake", "id": acct["id"] })).await.unwrap();
    let bot = make_bot(&c, "Deck").await;
    let chat = bot["chat_id"].as_str().unwrap();
    c.call("chat.subscribe", json!({ "chat_id": chat })).await.unwrap();
    c.call("chat.send", json!({ "chat_id": chat, "text": "hello" })).await.unwrap();
    open_card(&c, chat, "limit").await;
    h.stop().await;

    let h = start(home.path()).await;
    let c = client(&h).await;
    let msgs = c.call("chat.messages", json!({ "chat_id": chat })).await.unwrap();
    let last = msgs.as_array().unwrap().last().unwrap().clone();
    let err = block(&last, "error").unwrap_or_else(|| panic!("no error on the message: {msgs}"));
    let text = err["message"].as_str().unwrap();
    assert!(
        text.contains("waited for the usage limit (resets ") && text.ends_with("Send it again."),
        "{text}"
    );
    h.stop().await;
}

/// The main bot makes a bot on the place the owner named. A model two places serve, with no place
/// named, is a question for the owner, never a silent pick; the reply says where the bot runs.
#[tokio::test(flavor = "multi_thread")]
async fn the_main_bot_puts_a_bot_on_the_source_the_owner_named() {
    let (ollama, splash) = (fake_ollama().await, fake_ollama().await);
    let home = tempfile::tempdir().unwrap();
    let places = vec![("ollama".to_string(), ollama), ("splash".to_string(), splash)];
    let h = start_with(home.path(), move |c| c.local_models = Some(places)).await;
    let c = client(&h).await;
    let main =
        c.call("bot.create", json!({ "name": "Bosun", "colour": "#44e3ff", "kind": "main" })).await.unwrap();
    let chat = main["chat_id"].as_str().unwrap();
    let bot_named = |name: &'static str| {
        let c = &c;
        async move {
            let all = c.call("bot.list", json!({})).await.unwrap();
            all.as_array().unwrap().iter().find(|b| b["name"] == name).cloned()
        }
    };

    // It can see where each model runs.
    let list = text_of(&say(&c, chat, r#"[[show:model_list {"harness":"fake","search":"qwen"}]]"#).await);
    assert!(list.contains("On this computer · Ollama (source: ollama): qwen-small"), "{list}");
    assert!(list.contains("On this computer · Splash (source: splash): qwen-small"), "{list}");

    // Both servers have the model and no place is named: nothing is made, it is told to ask.
    let text = text_of(
        &say(
            &c,
            chat,
            r#"[[show:bot_create {"name":"Qwen","kind":"personal","harness":"fake","model":"qwen-small"}]]"#,
        )
        .await,
    );
    assert!(text.contains("several places") && text.contains("card_ask"), "{text}");
    assert!(bot_named("Qwen").await.is_none(), "no silent pick");

    // The place named is the place it runs, and the reply says so.
    let text = text_of(
        &say(
            &c,
            chat,
            r#"[[show:bot_create {"name":"Qwen","kind":"personal","harness":"fake","model":"qwen-small","source":"Ollama"}]]"#,
        )
        .await,
    );
    assert!(text.contains("It runs qwen-small from On this computer · Ollama"), "{text}");
    let b = bot_named("Qwen").await.unwrap();
    assert_eq!((b["source"].as_str(), b["model"].as_str()), (Some("ollama"), Some("qwen-small")));

    // Moving it names the new place; a place without the model is refused.
    let text = text_of(&say(&c, chat, r#"[[show:bot_update {"bot":"Qwen","source":"splash"}]]"#).await);
    assert!(text.contains("from On this computer · Splash"), "{text}");
    assert_eq!(bot_named("Qwen").await.unwrap()["source"], "splash");
    let text = text_of(
        &say(&c, chat, r#"[[show:bot_update {"bot":"Qwen","model":"qwen-small","source":"signin"}]]"#).await,
    );
    assert!(text.contains("has no model called"), "{text}");
    assert_eq!(bot_named("Qwen").await.unwrap()["source"], "splash");
    h.stop().await;
}

/// A paid API key is never switched on without the owner: naming it, or a model only it has, asks
/// with a card, for a new bot and a changed one. A bot already on that key changes freely.
#[tokio::test(flavor = "multi_thread")]
async fn the_main_bot_asks_before_a_bot_runs_on_a_paid_key() {
    let seen = Arc::new(Mutex::new(vec![]));
    let url = fake_api(seen).await;
    let home = tempfile::tempdir().unwrap();
    let h = start(home.path()).await;
    let c = client(&h).await;
    let key = add_key(&c, &url).await;
    let key_id = key["id"].as_str().unwrap();
    let main =
        c.call("bot.create", json!({ "name": "Bosun", "colour": "#44e3ff", "kind": "main" })).await.unwrap();
    let chat = main["chat_id"].as_str().unwrap();
    let plain = make_bot(&c, "Plain").await;
    let source_of = |id: Value| {
        let c = &c;
        async move { c.call("bot.get", json!({ "id": id })).await.unwrap()["source"].clone() }
    };

    // The key named as the place.
    let text = text_of(
        &say(&c, chat, &format!(r#"[[show:bot_update {{"bot":"Plain","source":"{key_id}"}}]]"#)).await,
    );
    assert!(text.contains("Asked the owner to approve"), "{text}");
    assert_eq!(source_of(plain["id"].clone()).await, Value::Null, "nothing changed yet");
    // Only a model, which only the key has: the pick lands on the key, and that asks too.
    let text = text_of(&say(&c, chat, r#"[[show:bot_update {"bot":"Plain","model":"sonnet"}]]"#).await);
    assert!(text.contains("Asked the owner to approve"), "{text}");
    assert_eq!(source_of(plain["id"].clone()).await, Value::Null);
    let card = open_card(&c, chat, "approval").await;
    assert!(card["preview"].as_str().unwrap().contains("paid per use"), "{card}");
    // A new bot on the key.
    let text = text_of(
        &say(
            &c,
            chat,
            &format!(r#"[[show:bot_create {{"name":"Keyed","kind":"personal","harness":"fake","model":"sonnet","source":"{key_id}"}}]]"#),
        )
        .await,
    );
    assert!(text.contains("Asked the owner to approve"), "{text}");
    let all = c.call("bot.list", json!({})).await.unwrap();
    assert!(!all.as_array().unwrap().iter().any(|b| b["name"] == "Keyed"), "{all}");

    // Already on the key (the owner put it there): a new model there is not a new spend.
    c.call("bot.update", json!({ "id": plain["id"], "source": key_id, "model": "sonnet" })).await.unwrap();
    let text = text_of(&say(&c, chat, r#"[[show:bot_update {"bot":"Plain","model":"opus"}]]"#).await);
    assert!(text.contains("is changed"), "{text}");
    assert_eq!(source_of(plain["id"].clone()).await, json!(key_id));
    h.stop().await;
}
