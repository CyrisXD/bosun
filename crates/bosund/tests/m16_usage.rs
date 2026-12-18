//! M16 checks: usage rows from Claude Code, Codex and an OpenRouter-style API, estimates from a
//! fixture price table, `usage_record`, budgets with their card, a routine held over budget, and
//! an OpenRouter key's balance. A small server in this file stands in for OpenRouter; nothing
//! here touches the network or a real key.

mod common;

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use axum::Router;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::IntoResponse;
use axum::routing::{get, post};
use bosun_cli::Client;
use common::*;
use serde_json::{Value, json};

const KEY: &str = "sk-or-test-0123456789abcdef";
const PRICES: &str = include_str!("fixtures/prices.json");
/// 2026-12-12 10:00 UTC.
const NOW: i64 = 1_797_069_600_000;

/// What the stand-in for OpenRouter saw.
#[derive(Default)]
struct Seen {
    key_calls: AtomicUsize,
    model_calls: AtomicUsize,
    auth: std::sync::Mutex<Vec<String>>,
}

fn authed(headers: &HeaderMap, seen: &Seen) -> bool {
    let auth = headers.get("authorization").and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
    seen.auth.lock().unwrap().push(auth.clone());
    auth == format!("Bearer {KEY}")
}

/// An OpenAI-compatible API on a free port: `/v1/messages` and `/v1/chat/completions` answer
/// "pong" with usage (and a cost, unless the model is `openai/gpt-test-1`), `/v1/key` and
/// `/v1/models` answer recorded OpenRouter responses.
async fn fake_openrouter() -> (String, Arc<Seen>) {
    async fn chat(State(seen): State<Arc<Seen>>, headers: HeaderMap, body: String) -> impl IntoResponse {
        if !authed(&headers, &seen) {
            return (StatusCode::UNAUTHORIZED, axum::Json(json!({ "error": { "message": "bad key" } })));
        }
        let asked: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
        let model = asked["model"].as_str().unwrap_or("").to_string();
        let mut answer: Value = serde_json::from_str(include_str!("fixtures/openrouter_chat.json")).unwrap();
        answer["model"] = json!(model);
        answer["content"] = json!([{ "type": "text", "text": "pong" }]);
        if model == "openai/gpt-test-1" {
            answer["usage"].as_object_mut().unwrap().remove("cost");
            answer["id"] = json!("gen-no-cost");
        }
        (StatusCode::OK, axum::Json(answer))
    }
    async fn key(State(seen): State<Arc<Seen>>, headers: HeaderMap) -> impl IntoResponse {
        seen.key_calls.fetch_add(1, Ordering::SeqCst);
        if !authed(&headers, &seen) {
            return (StatusCode::UNAUTHORIZED, axum::Json(json!({ "error": { "message": "bad key" } })));
        }
        let recorded: Value = serde_json::from_str(include_str!("fixtures/openrouter_key.json")).unwrap();
        (StatusCode::OK, axum::Json(recorded))
    }
    async fn models(State(seen): State<Arc<Seen>>) -> impl IntoResponse {
        seen.model_calls.fetch_add(1, Ordering::SeqCst);
        let recorded: Value = serde_json::from_str(include_str!("fixtures/openrouter_models.json")).unwrap();
        axum::Json(recorded)
    }
    let seen = Arc::new(Seen::default());
    let app = Router::new()
        .route("/v1/messages", post(chat))
        .route("/v1/chat/completions", post(chat))
        .route("/v1/key", get(key))
        .route("/v1/models", get(models))
        .with_state(seen.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (url, seen)
}

fn fixture_prices(h: &bosund::Handle) {
    *bosund::lock(&h.daemon.usage.prices) = bosund::usage::Prices::parse(PRICES).unwrap();
}

async fn rows(c: &Client) -> Vec<Value> {
    c.call("usage.list", json!({ "from": 0 })).await.unwrap().as_array().cloned().unwrap()
}

fn close(a: &Value, b: f64) -> bool {
    a.as_f64().is_some_and(|a| (a - b).abs() < 1e-9)
}

/// Wait for a budget card in a chat and return its block.
async fn budget_card(c: &Client, chat: &str) -> Value {
    eventually(|| async {
        let all = c.call("chat.messages", json!({ "chat_id": chat })).await.unwrap();
        all.as_array()
            .unwrap()
            .iter()
            .flat_map(|m| m["blocks"].as_array().cloned().unwrap_or_default())
            .find(|b| b["type"] == "budget" && b["decision"].is_null())
    })
    .await
}

/// A vault key and an API account on the fake provider; returns the account.
async fn api_account(c: &Client, url: &str, harness: &str, provider: &str, model: &str) -> Value {
    let name = format!("{provider} key for {harness}");
    c.call("vault.add", json!({ "kind": "api_key", "name": name, "origin": url, "secret": KEY }))
        .await
        .unwrap();
    c.call(
        "account.add",
        json!({ "name": format!("{harness} on {provider}"), "harness": harness, "kind": "api",
            "provider": provider, "base_url": format!("{url}/v1"), "vault_key": name, "model": model }),
    )
    .await
    .unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn claude_code_and_codex_turns_leave_usage_rows() {
    let home = tempfile::tempdir().unwrap();
    let h = start_with(home.path(), |c| c.codex_bin = env!("CARGO_BIN_EXE_bosun-fake-codex").into()).await;
    fixture_prices(&h);
    let c = client(&h).await;

    // What a model picker offers: every id the price table has, and nothing else.
    let models = c.call("model.list", json!({})).await.unwrap();
    let models: Vec<&str> = models.as_array().unwrap().iter().filter_map(Value::as_str).collect();
    let table: Value = serde_json::from_str(PRICES).unwrap();
    assert!(!models.is_empty());
    assert_eq!(models.len(), table["models"].as_object().unwrap().len(), "{models:?}");
    assert!(models.iter().all(|m| m.contains('/')), "{models:?}");

    // Claude Code: the recorded result event, one row per model, each with the CLI's own cost.
    let bot = make_bot(&c, "Ada").await;
    let chat = bot["chat_id"].as_str().unwrap();
    let recorded: Value = serde_json::from_str(include_str!("fixtures/claude_result.json")).unwrap();
    let event = json!({ "total_cost_usd": recorded["total_cost_usd"], "usage": recorded["usage"], "modelUsage": recorded["modelUsage"] });
    let done = say(&c, chat, &format!("hello [[usage:{event}]]")).await;
    let all = rows(&c).await;
    assert_eq!(all.len(), 2, "{all:?}");
    let main = all.iter().find(|r| r["model"] == "claude-test-1-20260101").unwrap();
    assert_eq!(
        (main["input_tokens"].as_i64(), main["output_tokens"].as_i64(), main["cache_read_tokens"].as_i64()),
        (Some(42), Some(910), Some(15200))
    );
    // The default sign-in is a subscription: the cost is what the API would have charged.
    assert_eq!(
        (main["source"].as_str(), main["harness"].as_str(), main["provider"].as_str()),
        (Some("included"), Some("fake"), Some("anthropic"))
    );
    assert!(close(&main["cost_usd"], 0.0301));
    assert_eq!((main["bot_id"].clone(), main["message_id"].clone()), (bot["id"].clone(), done["id"].clone()));

    // The message's total, for the hover on its time.
    let by = c.call("usage.by", json!({ "key": "message", "chat_id": chat })).await.unwrap();
    let total = by.as_array().unwrap().iter().find(|t| t["id"] == done["id"]).unwrap();
    assert!(close(&total["cost_usd"], 0.031), "{total}");
    assert_eq!((total["input_tokens"].as_i64(), total["source"].as_str()), (Some(842), Some("included")));

    // Codex: token counts from its events, the cost estimated from the price table.
    let cody = c
        .call("bot.create", json!({ "name": "Cody", "colour": "#44e3ff", "kind": "personal", "harness": "codex", "model": "gpt-test-1" }))
        .await
        .unwrap();
    say(&c, cody["chat_id"].as_str().unwrap(), "hello").await;
    let all = rows(&c).await;
    let row = all.iter().find(|r| r["harness"] == "codex").expect("a codex row");
    assert_eq!((row["input_tokens"].as_i64(), row["output_tokens"].as_i64()), (Some(12), Some(3)));
    assert_eq!(
        (row["provider"].as_str(), row["model"].as_str(), row["source"].as_str()),
        (Some("openai"), Some("gpt-test-1"), Some("included"))
    );
    // 12 tokens in at $2 and 3 out at $8 per million.
    assert!(close(&row["cost_usd"], (12.0 * 2.0 + 3.0 * 8.0) / 1e6), "{row}");

    // The summary adds it up by bot, model and provider; subscription use is not charged money.
    let sum = c.call("usage.summary", json!({ "from": 0 })).await.unwrap();
    assert!(close(&sum["total"]["cost_usd"], 0.0));
    assert!(close(&sum["total"]["included_usd"], 0.031 + 48.0 / 1e6), "{}", sum["total"]);
    assert_eq!(sum["total"]["calls"], 3);
    let names: Vec<&str> =
        sum["bots"].as_array().unwrap().iter().filter_map(|b| b["name"].as_str()).collect();
    assert_eq!(names, ["Ada", "Cody"]);
    assert_eq!(sum["providers"].as_array().unwrap().len(), 2);
    assert_eq!(sum["models"].as_array().unwrap().len(), 3);
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_openrouter_account_runs_through_the_proxy_and_reports_its_cost() {
    let home = tempfile::tempdir().unwrap();
    let (url, seen) = fake_openrouter().await;
    let clock = bosund::FakeClock::new(NOW);
    let (tick, price_url) = (clock.clone(), format!("{url}/v1/models"));
    let h = start_with(home.path(), move |c| {
        c.clock = tick;
        c.price_url = Some(price_url);
        c.background = false;
    })
    .await;
    fixture_prices(&h);
    let c = client(&h).await;

    // An account needs a provider that fits the harness and a key that is in the vault.
    let no_key = c
        .call("account.add", json!({ "name": "x", "harness": "fake", "kind": "api", "provider": "openrouter", "vault_key": "nope" }))
        .await;
    assert!(no_key.is_err());
    let account = api_account(&c, &url, "fake", "openrouter", "anthropic/claude-test-1").await;
    assert_eq!(
        (account["kind"].as_str(), account["base_url"].as_str()),
        (Some("api"), Some(format!("{url}/v1").as_str()))
    );
    let wrong = c
        .call("account.add", json!({ "name": "y", "harness": "fake", "kind": "api", "provider": "openai", "vault_key": account["vault_key"] }))
        .await;
    assert!(wrong.unwrap_err().to_string().contains("cannot run on the provider"));

    let bot = make_bot(&c, "Rita").await;
    c.call("bot.update", json!({ "id": bot["id"], "account": account["name"] })).await.unwrap();
    let chat = bot["chat_id"].as_str().unwrap();

    // The agent calls the model through Bosun. It holds a token for this turn, never the key.
    let done = say(
        &c,
        chat,
        "[[api:anthropic/claude-test-1]] [[env:ANTHROPIC_BASE_URL]] [[env:ANTHROPIC_AUTH_TOKEN]] [[args]]",
    )
    .await;
    let text = text_of(&done);
    assert!(text.contains("api 200: pong"), "{text}");
    assert!(text.contains(&format!("/proxy/{}", account["id"].as_str().unwrap())), "{text}");
    assert!(text.contains("turn_") && !text.contains(KEY), "{text}");
    assert!(text.contains("--model anthropic/claude-test-1"), "the account's default model: {text}");
    assert_eq!(seen.auth.lock().unwrap().last().unwrap(), &format!("Bearer {KEY}"));

    // One row, with the cost the provider reported, not the price table's and not the CLI's.
    let all = rows(&c).await;
    assert_eq!(all.len(), 1, "{all:?}");
    let row = &all[0];
    assert_eq!(
        (row["source"].as_str(), row["provider"].as_str(), row["request_id"].as_str()),
        (Some("reported"), Some("openrouter"), Some("gen-1765500000-abc"))
    );
    assert!(close(&row["cost_usd"], 0.00417), "{row}");
    assert_eq!(
        (row["input_tokens"].as_i64(), row["cache_read_tokens"].as_i64(), row["output_tokens"].as_i64()),
        (Some(200), Some(1000), Some(85))
    );
    assert_eq!(
        (row["message_id"].clone(), row["account"].clone()),
        (done["id"].clone(), account["name"].clone())
    );

    // A provider that reports no cost: estimated from the price table.
    say(&c, chat, "[[api:openai/gpt-test-1]]").await;
    let all = rows(&c).await;
    let est = all.iter().find(|r| r["request_id"] == "gen-no-cost").expect("the second call's row");
    assert_eq!(est["source"], "estimated");
    assert!(close(&est["cost_usd"], (200.0 * 2.0 + 1000.0 * 0.5 + 85.0 * 8.0) / 1e6), "{est}");

    // The token dies with the turn, and the proxy takes no other.
    let http = reqwest::Client::new();
    let proxy = format!("http://{}/proxy/{}/v1/messages", h.addr, account["id"].as_str().unwrap());
    for token in [KEY, h.token(), "turn_gone"] {
        let res = http.post(&proxy).bearer_auth(token).json(&json!({ "model": "m" })).send().await.unwrap();
        assert_eq!(res.status().as_u16(), 401);
    }
    assert_eq!(rows(&c).await.len(), 2);

    // The key's balance comes from the recorded key response, asked at most every ten minutes.
    let balance = c.call("account.balance", json!({ "id": account["id"] })).await.unwrap();
    assert!(
        close(&balance["usage_usd"], 6.4)
            && close(&balance["limit_usd"], 25.0)
            && close(&balance["remaining_usd"], 18.6)
    );
    assert_eq!((balance["error"].as_str(), balance["is_free_tier"].as_bool()), (Some(""), Some(false)));
    c.call("account.balance", json!({ "id": account["id"] })).await.unwrap();
    assert_eq!(seen.key_calls.load(Ordering::SeqCst), 1);
    clock.advance(11 * 60 * 1000);
    c.call("account.balance", json!({ "id": account["id"] })).await.unwrap();
    assert_eq!(seen.key_calls.load(Ordering::SeqCst), 2);
    assert!(!c.call("account.list", json!({})).await.unwrap().to_string().contains(KEY));

    // Prices refresh from the models list: new models arrive, known ones change.
    let before = c.call("prices.info", json!({})).await.unwrap();
    let after = c.call("prices.refresh", json!({})).await.unwrap();
    assert_eq!(after["models"].as_u64().unwrap(), before["models"].as_u64().unwrap() + 1);
    assert_eq!((after["date"].as_str(), seen.model_calls.load(Ordering::SeqCst)), (Some("2026-12-12"), 1));
    say(&c, chat, "[[api:openai/gpt-test-1]]").await;
    let newest = rows(&c).await.into_iter().find(|r| r["request_id"] == "gen-no-cost").unwrap();
    assert!(close(&newest["cost_usd"], (200.0 * 1.0 + 1000.0 * 0.1 + 85.0 * 4.0) / 1e6), "{newest}");
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_codex_api_account_gets_a_provider_config_and_a_turn_token() {
    let home = tempfile::tempdir().unwrap();
    let (url, _seen) = fake_openrouter().await;
    let h = start_with(home.path(), |c| c.codex_bin = env!("CARGO_BIN_EXE_bosun-fake-codex").into()).await;
    let c = client(&h).await;
    let account = api_account(&c, &url, "codex", "openrouter", "openai/gpt-test-1").await;
    let bot = c
        .call("bot.create", json!({ "name": "Cody", "colour": "#44e3ff", "kind": "personal", "harness": "codex", "account": account["name"] }))
        .await
        .unwrap();
    let done = say(&c, bot["chat_id"].as_str().unwrap(), "[[config]] [[args]]").await;
    let text = text_of(&done);
    let id = account["id"].as_str().unwrap();
    assert!(text.contains("token: set"), "{text}");
    assert!(
        text.contains("model_provider = \"bosun\"") && text.contains("model = \"openai/gpt-test-1\""),
        "{text}"
    );
    assert!(
        text.contains(&format!("base_url = \"http://127.0.0.1:{}/proxy/{id}/v1\"", h.addr.port())),
        "{text}"
    );
    assert!(
        text.contains("env_key = \"BOSUN_API_TOKEN\"") && text.contains("wire_api = \"responses\""),
        "{text}"
    );
    assert!(text.contains(&format!("accounts/{id}/codex")), "its own CODEX_HOME: {text}");
    // The key is in the vault only: not in the config, the reply or the folder.
    let config =
        std::fs::read_to_string(home.path().join("accounts").join(id).join("codex/config.toml")).unwrap();
    assert!(!config.contains(KEY) && !text.contains(KEY));
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_budget_warns_at_80_percent_and_holds_at_100() {
    let home = tempfile::tempdir().unwrap();
    let clock = bosund::FakeClock::new(NOW);
    let tick = clock.clone();
    let h = start_with(home.path(), move |c| c.clock = tick).await;
    let c = client(&h).await;
    let bot = make_bot(&c, "Penny").await;
    let chat = bot["chat_id"].as_str().unwrap();
    let state = c
        .call(
            "budget.set",
            json!({ "scope": "bot", "scope_id": bot["id"], "daily_usd": 1.0, "monthly_usd": 20.0 }),
        )
        .await
        .unwrap();
    assert_eq!((state["state"].as_str(), state["budget"]["daily_usd"].as_f64()), (Some("ok"), Some(1.0)));

    // The bot reports something it used over MCP. It counts toward the budget.
    let spend = |usd: f64| {
        format!(
            r#"[[show:usage_record {{"provider":"speechco","what":"speech","quantity":1200,"unit":"characters","cost_usd":{usd}}}]]"#
        )
    };
    let done = say(&c, chat, &spend(0.85)).await;
    assert!(text_of(&done).contains("Recorded: speech from speechco, $0.8500."), "{}", text_of(&done));
    let row = rows(&c).await.into_iter().find(|r| r["source"] == "reported_by_bot").expect("the agent's row");
    assert_eq!(
        (row["what"].as_str(), row["unit"].as_str(), row["quantity"].as_f64()),
        (Some("speech"), Some("characters"), Some(1200.0))
    );
    assert_eq!(row["message_id"], done["id"]);

    // 85% of the day's budget: a warning, and turns still run.
    let usage = c.call("usage.bot", json!({ "id": bot["id"] })).await.unwrap();
    assert_eq!(
        (usage["bot"]["state"].as_str(), usage["bot"]["period"].as_str()),
        (Some("warn"), Some("daily"))
    );
    assert!(close(&usage["bot"]["today_usd"], 0.85));
    say(&c, chat, &spend(0.3)).await;
    assert_eq!(c.call("usage.bot", json!({ "id": bot["id"] })).await.unwrap()["bot"]["state"], "over");

    // Over: the next turn waits on a card. "Allow this once" lets this one turn run.
    c.call("chat.subscribe", json!({ "chat_id": chat })).await.unwrap();
    c.call("chat.send", json!({ "chat_id": chat, "text": "one more" })).await.unwrap();
    let card = budget_card(&c, chat).await;
    assert_eq!(
        (card["scope"].as_str(), card["name"].as_str(), card["period"].as_str()),
        (Some("bot"), Some("Penny"), Some("today"))
    );
    assert!(
        close(&card["spent_usd"], 1.15)
            && close(&card["limit_usd"], 1.0)
            && close(&card["raise_to_usd"], 2.0),
        "{card}"
    );
    assert_eq!(c.call("bot.list", Value::Null).await.unwrap()[0]["status"], "waiting");
    assert!(c.call("card.answer", json!({ "card_id": card["card_id"], "answer": "allow" })).await.is_err());
    c.call("card.answer", json!({ "card_id": card["card_id"], "answer": "once" })).await.unwrap();
    let done = wait_done(&c, chat).await;
    assert!(text_of(&done).starts_with("You said: one more"), "{}", text_of(&done));
    assert_eq!(block(&done, "budget").unwrap()["decision"], "once");

    // Once was once: the turn after it is held again. "Stop" ends it with the reason.
    c.call("chat.send", json!({ "chat_id": chat, "text": "and another" })).await.unwrap();
    let card = budget_card(&c, chat).await;
    c.call("card.answer", json!({ "card_id": card["card_id"], "answer": "stop" })).await.unwrap();
    let done = wait_done(&c, chat).await;
    assert_eq!(done["status"], "error");
    let why = block(&done, "error").unwrap()["message"].as_str().unwrap();
    assert!(why.contains("Over budget: Penny has spent $1.15 of $1.00 today"), "{why}");

    // "Raise budget" sets the limit that was hit to the card's amount; turns run again.
    c.call("chat.send", json!({ "chat_id": chat, "text": "third" })).await.unwrap();
    let card = budget_card(&c, chat).await;
    c.call("card.answer", json!({ "card_id": card["card_id"], "answer": "raise" })).await.unwrap();
    let done = wait_done(&c, chat).await;
    assert!(text_of(&done).starts_with("You said: third"));
    let state = c.call("budget.get", json!({ "scope": "bot", "scope_id": bot["id"] })).await.unwrap();
    assert_eq!(
        (
            state["budget"]["daily_usd"].as_f64(),
            state["budget"]["monthly_usd"].as_f64(),
            state["state"].as_str()
        ),
        (Some(2.0), Some(20.0), Some("ok"))
    );
    let done = say(&c, chat, "fourth").await;
    assert!(block(&done, "budget").is_none() && text_of(&done).starts_with("You said: fourth"));

    // Subscription use does not count: only money that is charged.
    say(&c, chat, r#"[[usage:{"total_cost_usd":50.0}]] big"#).await;
    let usage = c.call("usage.bot", json!({ "id": bot["id"] })).await.unwrap();
    assert!(
        close(&usage["bot"]["today_usd"], 1.15) && close(&usage["bot"]["today_included_usd"], 50.0),
        "{usage}"
    );
    assert_eq!(usage["bot"]["state"], "ok");

    // A new day starts the daily budget again; the month goes on.
    clock.advance(24 * 60 * 60 * 1000);
    let usage = c.call("usage.bot", json!({ "id": bot["id"] })).await.unwrap();
    assert!(close(&usage["bot"]["today_usd"], 0.0) && close(&usage["bot"]["month_usd"], 1.15), "{usage}");
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_routine_over_budget_is_held_until_the_owner_answers() {
    let home = tempfile::tempdir().unwrap();
    let h = start_with(home.path(), |c| c.background = false).await;
    let c = client(&h).await;
    let bot = make_bot(&c, "Nightly").await;
    let chat = bot["chat_id"].as_str().unwrap();
    say(&c, chat, r#"[[do:usage_record {"provider":"speechco","what":"speech","cost_usd":3.0}]]"#).await;
    c.call("budget.set", json!({ "scope": "bot", "scope_id": bot["id"], "monthly_usd": 2.0 })).await.unwrap();
    let routine = c
        .call(
            "routine.create",
            json!({ "bot_id": bot["id"], "name": "Digest", "prompt": "[[say:digest sent]]", "in_chat": false,
            "triggers": [{ "type": "cron", "expr": "0 7 * * *" }] }),
        )
        .await
        .unwrap();
    let runs_chat = format!("runs_{}", routine["id"].as_str().unwrap());
    let run_status = |id: Value| {
        let c = &c;
        async move {
            let runs = c.call("run.list", json!({ "routine_id": id })).await.unwrap();
            runs[0].clone()
        }
    };

    // The run starts but its turn waits on the card; nothing has reached a model.
    let run = c.call("routine.run", json!({ "id": routine["id"] })).await.unwrap();
    let card = budget_card(&c, &runs_chat).await;
    assert_eq!((card["period"].as_str(), card["limit_usd"].as_f64()), (Some("this month"), Some(2.0)));
    assert!(card["expires_at"].as_i64().is_some(), "nobody is watching, so the card expires");
    assert_eq!(run_status(routine["id"].clone()).await["status"], "running");
    let n = rows(&c).await.len();
    c.call("card.answer", json!({ "card_id": card["card_id"], "answer": "stop" })).await.unwrap();
    let ended = eventually(|| async {
        let r = run_status(routine["id"].clone()).await;
        (r["status"] != "running").then_some(r)
    })
    .await;
    assert_eq!((ended["id"].clone(), ended["status"].as_str()), (run["id"].clone(), Some("error")));
    assert!(
        ended["summary"]
            .as_str()
            .unwrap()
            .contains("Over budget: Nightly has spent $3.00 of $2.00 this month")
    );
    assert_eq!(rows(&c).await.len(), n, "a held run used nothing");

    // Allowed once, the next run goes through and its usage is counted for the run.
    let run = c.call("routine.run", json!({ "id": routine["id"] })).await.unwrap();
    let card = budget_card(&c, &runs_chat).await;
    c.call("card.answer", json!({ "card_id": card["card_id"], "answer": "once" })).await.unwrap();
    let ended = eventually(|| async {
        let r = run_status(routine["id"].clone()).await;
        (r["status"] != "running").then_some(r)
    })
    .await;
    assert_eq!((ended["status"].as_str(), ended["summary"].as_str()), (Some("done"), Some("digest sent")));
    let by = c.call("usage.by", json!({ "key": "run" })).await.unwrap();
    assert!(by.as_array().unwrap().iter().any(|t| t["id"] == run["id"]), "{by}");
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_usage_limit_the_cli_reports_is_remembered() {
    let (home, config) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let h = start(home.path()).await;
    let c = client(&h).await;
    c.call("account.add", json!({ "name": "main", "harness": "fake", "config_dir": config.path() }))
        .await
        .unwrap();
    let bot = make_bot(&c, "Lim").await;
    c.call("bot.update", json!({ "id": bot["id"], "account": "main" })).await.unwrap();
    let chat = bot["chat_id"].as_str().unwrap();
    std::fs::write(config.path().join("usage-limited"), "").unwrap();
    c.call("chat.subscribe", json!({ "chat_id": chat })).await.unwrap();
    c.call("chat.send", json!({ "chat_id": chat, "text": "hello" })).await.unwrap();
    // The turn waits for the limit (see m31_agents); here it is stopped by hand.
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
    let done = wait_done(&c, chat).await;
    assert_eq!(done["status"], "error");
    let limits = c.call("usage.limits", json!({})).await.unwrap();
    let l = &limits[0];
    assert_eq!(
        (l["harness"].as_str(), l["account"].as_str(), l["limited"].as_bool()),
        (Some("fake"), Some("main"), Some(true))
    );
    assert_eq!(
        (l["note"].as_str(), l["resets_at"].as_i64()),
        (Some("Claude AI usage limit reached"), Some(1_765_500_000_000))
    );

    // A turn that goes through clears it.
    std::fs::remove_file(config.path().join("usage-limited")).unwrap();
    say(&c, chat, "hello again").await;
    assert_eq!(c.call("usage.limits", json!({})).await.unwrap()[0]["limited"], false);
    h.stop().await;
}

/// A session the agent can't find (made before the bot moved into its VM) starts again, told the
/// chat so far, instead of failing the turn.
#[tokio::test(flavor = "multi_thread")]
async fn a_lost_session_starts_a_new_one() {
    let (home, config) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let h = start(home.path()).await;
    let c = client(&h).await;
    c.call("account.add", json!({ "name": "main", "harness": "fake", "config_dir": config.path() }))
        .await
        .unwrap();
    let bot = make_bot(&c, "Lost").await;
    c.call("bot.update", json!({ "id": bot["id"], "account": "main" })).await.unwrap();
    let chat = bot["chat_id"].as_str().unwrap();
    c.call("chat.subscribe", json!({ "chat_id": chat })).await.unwrap();
    say(&c, chat, "hello").await;
    std::fs::write(config.path().join("sessions-lost"), "").unwrap();
    let reply = say(&c, chat, "again").await;
    assert_eq!(reply["status"], "done", "{reply}");
    let text = reply["blocks"].to_string();
    assert!(text.contains("You said:") && text.contains("again"), "{text}");
    h.stop().await;
}

/// A reply's context is the prompt size of its last model call, as the agent reported it, not
/// the sum of the turn's tokens; unknown when the agent said nothing.
#[tokio::test(flavor = "multi_thread")]
async fn a_reply_keeps_how_full_the_context_was() {
    let home = tempfile::tempdir().unwrap();
    let h = start(home.path()).await;
    let c = client(&h).await;
    let bot = make_bot(&c, "Atlas").await;
    let chat = bot["chat_id"].as_str().unwrap();
    let with = say(&c, chat, "[[call-context:50000]] [[call-context:20000]] hi").await;
    let without = say(&c, chat, "plain").await;
    let rows = c.call("usage.by", json!({ "key": "message", "chat_id": chat })).await.unwrap();
    let of =
        |id: &serde_json::Value| rows.as_array().unwrap().iter().find(|r| r["id"] == *id).cloned().unwrap();
    assert_eq!(of(&with["id"])["context_tokens"], 20000, "{rows}");
    assert!(of(&without["id"])["context_tokens"].is_null(), "{rows}");
    h.stop().await;
}
