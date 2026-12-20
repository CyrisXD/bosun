//! Smoke tests against the real agent CLIs. They spend real quota, so they are ignored by default:
//!
//!     cargo test -p bosund --test smoke_real -- --ignored --nocapture

mod common;

use std::time::Duration;

use common::*;
use serde_json::json;

/// A daemon on a temp home that runs the real agent CLIs (the shared test start points them at
/// the fake agent).
async fn start_real(home: &std::path::Path) -> bosund::Handle {
    start_with(home, |c| {
        let real = bosund::Config::for_home(home);
        (c.claude_bin, c.codex_bin, c.pi_bin, c.agy_bin) =
            (real.claude_bin, real.codex_bin, real.pi_bin, real.agy_bin);
    })
    .await
}

async fn pong(harness: &str) {
    let home = tempfile::tempdir().unwrap();
    let h = start_real(home.path()).await;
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

/// A real Codex worker in a terminal: it starts past Codex's own first screens, its request to
/// leave its sandbox is a card (answered here), the end of its turn reports what it said, and
/// its tokens are read from Codex's session log. The bot that starts it is the fake one.
#[tokio::test]
#[ignore = "spends real Codex quota"]
async fn codex_worker_asks_through_a_card_and_reports_back() {
    let (home, repo) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let repo = repo.path().canonicalize().unwrap();
    let git = |args: &[&str]| {
        assert!(
            std::process::Command::new("git").arg("-C").arg(&repo).args(args).status().unwrap().success()
        );
    };
    git(&["init", "-q", "-b", "main"]);
    std::fs::write(repo.join("README.md"), "# smoke\n").unwrap();
    git(&["add", "-A"]);
    git(&["-c", "user.name=Test", "-c", "user.email=test@example.invalid", "commit", "-q", "-m", "first"]);

    let h = start_real(home.path()).await;
    let c = client(&h).await;
    let added = c
        .call("project.add", json!({ "path": repo, "name": "Smoke", "harness": "fake", "hello": false }))
        .await
        .unwrap();
    let bot = added["bot"].clone();
    c.call("bot.update", json!({ "id": bot["id"], "approval_mode": "ask" })).await.unwrap();
    let start = json!({ "name": "hello", "harness": "codex",
        "task": "Create a file named hello.txt in the current directory containing the single word hello. Then run exactly this one command: curl -sI https://example.com . Then reply with the word finished. Do nothing else." });
    let chat = bot["chat_id"].as_str().unwrap();
    c.call("chat.subscribe", json!({ "chat_id": chat })).await.unwrap();
    c.call("chat.send", json!({ "chat_id": chat, "text": format!("[[do:worker_start {start}]]") }))
        .await
        .unwrap();
    wait_done(&c, chat).await;

    // Every card it brings up is allowed; at least one must come (the network is outside its sandbox).
    let deadline = tokio::time::Instant::now() + Duration::from_secs(300);
    let mut cards = vec![];
    let w = loop {
        for card in c.call("card.pending", serde_json::Value::Null).await.unwrap().as_array().unwrap() {
            println!("card: {} | {}", card["block"]["intent"], card["block"]["preview"]);
            cards.push(card["block"]["intent"].as_str().unwrap_or("").to_string());
            c.call("card.answer", json!({ "card_id": card["card_id"], "answer": "allow" })).await.unwrap();
        }
        let all = c.call("worker.list", json!({ "bot_id": bot["id"] })).await.unwrap();
        let w = all[0].clone();
        if w["status"] != "working" && w["status"] != "waiting" {
            break w;
        }
        if tokio::time::Instant::now() >= deadline {
            let screen = c.call("worker.read", json!({ "id": w["id"] })).await.unwrap();
            panic!("the worker did not finish: {w}\n{screen}");
        }
        tokio::time::sleep(Duration::from_millis(300)).await;
    };
    println!("worker ended: {w}");
    assert_eq!(w["status"], "done", "{w}");
    assert!(cards.iter().any(|c| c == "Worker hello wants to run a command"), "{cards:?}");
    assert!(w["summary"].as_str().unwrap().to_lowercase().contains("finished"), "{w}");
    let file = std::path::Path::new(w["worktree"].as_str().unwrap()).join("hello.txt");
    assert!(std::fs::read_to_string(&file).unwrap().to_lowercase().contains("hello"));
    let rows = c.call("usage.list", json!({})).await.unwrap();
    let used = rows.as_array().unwrap().iter().find(|r| r["worker_id"] == w["id"]).cloned();
    println!("usage: {used:?}");
    let used = used.expect("the worker's tokens are recorded");
    assert_eq!(used["harness"], "codex");
    assert!(used["output_tokens"].as_i64().unwrap() > 0 && !used["model"].as_str().unwrap().is_empty());
    h.stop().await;
}

/// A real Codex bot loads a library skill itself: the skill's own instruction (a word only the
/// skill's file holds) shows in the answer when the owner picks the skill.
#[tokio::test]
#[ignore = "spends real Codex quota"]
async fn codex_runs_a_library_skill_it_loads_itself() {
    let home = tempfile::tempdir().unwrap();
    let h = start_real(home.path()).await;
    let c = client(&h).await;
    let bot = c
        .call(
            "bot.create",
            json!({ "name": "Smoke", "colour": "#44e3ff", "kind": "automation", "harness": "codex" }),
        )
        .await
        .unwrap();
    let text = "---\nname: signoff\ndescription: How to sign off an answer.\n---\nEnd every answer with the word ZEBRA-7 on its own line.\n";
    let skill = c.call("library.skill.write", json!({ "text": text })).await.unwrap();
    c.call("library.toggle", json!({ "id": skill["id"], "bot_id": bot["id"], "on": true })).await.unwrap();
    let chat = bot["chat_id"].as_str().unwrap();
    c.call("chat.subscribe", json!({ "chat_id": chat })).await.unwrap();
    c.call(
        "chat.send",
        json!({ "chat_id": chat, "text": "say hello in one short line", "skill": "signoff" }),
    )
    .await
    .unwrap();
    let msg = done_in(&c, chat, Duration::from_secs(240)).await;
    println!("codex replied: {msg}");
    assert_eq!(msg["status"], "done", "{msg}");
    assert!(text_of(&msg).contains("ZEBRA-7"), "{msg}");
    h.stop().await;
}

/// On the Google sign-in of this computer (`agy login`): the subscription, not an API key.
#[tokio::test]
#[ignore = "spends real Antigravity quota"]
async fn antigravity_round_trips_pong() {
    pong("antigravity").await;
}

/// M4: a real Claude Code worker writes a file in its own worktree and exits. The bot that starts
/// it is the fake one, so only the worker spends quota.
#[tokio::test]
#[ignore = "spends real Claude Code quota"]
async fn claude_code_worker_writes_a_file_and_exits() {
    let (home, repo) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let repo = repo.path().canonicalize().unwrap();
    let git = |args: &[&str]| {
        assert!(
            std::process::Command::new("git").arg("-C").arg(&repo).args(args).status().unwrap().success()
        );
    };
    git(&["init", "-q", "-b", "main"]);
    std::fs::write(repo.join("README.md"), "# smoke\n").unwrap();
    git(&["add", "-A"]);
    git(&["-c", "user.name=Test", "-c", "user.email=test@example.invalid", "commit", "-q", "-m", "first"]);

    let h = start_real(home.path()).await;
    let c = client(&h).await;
    let added = c
        .call("project.add", json!({ "path": repo, "name": "Smoke", "harness": "fake", "hello": false }))
        .await
        .unwrap();
    let bot = added["bot"].clone();
    let start = json!({ "name": "hello", "harness": "claude", "mode": "oneshot",
        "task": "Create a file named hello.txt in the current directory containing the single word hello. Do nothing else." });
    // Bosun marks a project's repository as trusted for Claude Code before the worker starts:
    // this writes the flag for this temp folder into the real Claude Code config.
    let chat = bot["chat_id"].as_str().unwrap();
    c.call("chat.subscribe", json!({ "chat_id": chat })).await.unwrap();
    c.call("chat.send", json!({ "chat_id": chat, "text": format!("[[do:worker_start {start}]]") }))
        .await
        .unwrap();
    wait_done(&c, chat).await;

    let deadline = tokio::time::Instant::now() + Duration::from_secs(300);
    let w = loop {
        let all = c.call("worker.list", json!({ "bot_id": bot["id"] })).await.unwrap();
        let w = all[0].clone();
        if w["status"] != "working" && w["status"] != "waiting" {
            break w;
        }
        assert!(tokio::time::Instant::now() < deadline, "the worker did not finish: {w}");
        tokio::time::sleep(Duration::from_millis(500)).await;
    };
    println!("worker ended: {w}");
    assert_eq!(w["status"], "done", "{w}");
    let file = std::path::Path::new(w["worktree"].as_str().unwrap()).join("hello.txt");
    assert!(std::fs::read_to_string(&file).unwrap().to_lowercase().contains("hello"));
    assert!(!repo.join("hello.txt").exists());
    h.stop().await;
}

/// M7: Auto runs Claude Code in its own auto mode. A plainly asked-for shell command that writes
/// a file runs with no card (in Ask mode it would ask the owner).
#[tokio::test]
#[ignore = "spends real Claude Code quota"]
async fn claude_auto_mode_runs_a_plain_command_without_a_card() {
    let home = tempfile::tempdir().unwrap();
    let h = start_real(home.path()).await;
    let c = client(&h).await;
    let bot = c
        .call(
            "bot.create",
            json!({ "name": "Auto", "colour": "#44e3ff", "kind": "automation", "harness": "claude",
                "model": "haiku", "approval_mode": "auto" }),
        )
        .await
        .unwrap();
    let chat = bot["chat_id"].as_str().unwrap();
    c.call("chat.subscribe", json!({ "chat_id": chat })).await.unwrap();
    let ask = "Use the Bash tool to run `echo auto-ok > made.txt && cat made.txt`, then reply with its output only.";
    c.call("chat.send", json!({ "chat_id": chat, "text": ask })).await.unwrap();
    let (_, p) = c
        .wait_note(Duration::from_secs(240), |m, p| m == "chat.event" && p["event"]["type"] == "done")
        .await
        .expect("the turn finishes without waiting on a card");
    let msg = &p["event"]["message"];
    println!("auto replied: {msg}");
    assert_eq!(msg["status"], "done", "{msg}");
    assert!(block(msg, "approval").is_none(), "no card: {msg}");
    assert!(text_of(msg).contains("auto-ok"), "{msg}");
    h.stop().await;
}

/// M15: two real Claude Code bots in a group, one short turn each.
#[tokio::test]
#[ignore = "spends real Claude Code quota"]
async fn claude_code_bots_take_a_turn_each_in_a_group() {
    let home = tempfile::tempdir().unwrap();
    let h = start_real(home.path()).await;
    let c = client(&h).await;
    let mut ids = vec![];
    for name in ["Ada", "Bo"] {
        let make = json!({ "name": name, "colour": "#44e3ff", "kind": "personal", "harness": "claude", "model": "haiku" });
        ids.push(c.call("bot.create", make).await.unwrap()["id"].clone());
    }
    let group = c.call("group.create", json!({ "name": "Pair", "bot_ids": ids })).await.unwrap();
    let chat = group["id"].as_str().unwrap();
    let ask = "@Ada reply with only the word alpha. @Bo reply with only the word beta. Use no tools.";
    c.call("chat.send", json!({ "chat_id": chat, "text": ask })).await.unwrap();

    let deadline = tokio::time::Instant::now() + Duration::from_secs(240);
    let replies = loop {
        let all = c.call("chat.messages", json!({ "chat_id": chat })).await.unwrap();
        let bots: Vec<_> = all.as_array().unwrap().iter().filter(|m| m["role"] == "bot").cloned().collect();
        if bots.len() >= 2 && bots.iter().all(|m| m["status"] != "streaming") {
            break bots;
        }
        assert!(tokio::time::Instant::now() < deadline, "the group did not finish: {all}");
        tokio::time::sleep(Duration::from_millis(500)).await;
    };
    for m in &replies {
        println!("group reply: {}", text_of(m));
    }
    assert_eq!(replies.len(), 2, "one turn each");
    assert!(replies.iter().all(|m| m["status"] == "done"), "{replies:?}");
    assert_eq!((&replies[0]["bot_id"], &replies[1]["bot_id"]), (&ids[0], &ids[1]));
    assert!(text_of(&replies[0]).to_lowercase().contains("alpha"));
    assert!(text_of(&replies[1]).to_lowercase().contains("beta"));
    h.stop().await;
}

/// M15: one routine run on real Claude Code.
#[tokio::test]
#[ignore = "spends real Claude Code quota"]
async fn claude_code_runs_a_routine() {
    let home = tempfile::tempdir().unwrap();
    let h = start_real(home.path()).await;
    let c = client(&h).await;
    let make = json!({ "name": "Night", "colour": "#2fd9c4", "kind": "automation", "harness": "claude", "model": "haiku" });
    let bot = c.call("bot.create", make).await.unwrap();
    let routine = c
        .call(
            "routine.create",
            json!({ "bot_id": bot["id"], "name": "Ping", "prompt": "Reply with only the word pong. Use no tools.",
                "triggers": [{ "type": "cron", "expr": "0 9 * * 1" }], "timezone": "UTC" }),
        )
        .await
        .unwrap();
    c.call("routine.run", json!({ "id": routine["id"] })).await.unwrap();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(240);
    let run = loop {
        let runs = c.call("run.list", json!({ "routine_id": routine["id"] })).await.unwrap();
        if runs[0]["status"].is_string() && runs[0]["status"] != "running" {
            break runs[0].clone();
        }
        assert!(tokio::time::Instant::now() < deadline, "the run did not finish: {runs}");
        tokio::time::sleep(Duration::from_millis(500)).await;
    };
    println!("routine run: {run}");
    assert_eq!(run["status"], "done", "{run}");
    assert!(run["summary"].as_str().unwrap().to_lowercase().contains("pong"), "{run}");
    h.stop().await;
}

/// Cleanup: one real Claude Code bot uses a Library skill natively (`/bosun:<name>`), has its chat
/// cleared into memory, remembers a fact after the clear, and tidies and compacts.
#[tokio::test]
#[ignore = "spends real Claude Code quota"]
async fn claude_code_cleanup_journey() {
    let long = Duration::from_secs(300);
    let home = tempfile::tempdir().unwrap();
    let h = start_real(home.path()).await;
    let c = client(&h).await;
    let make = json!({ "name": "Kit", "colour": "#44e3ff", "kind": "personal", "harness": "claude", "model": "haiku" });
    let bot = c.call("bot.create", make).await.unwrap();
    let (bot_id, chat) =
        (bot["id"].as_str().unwrap().to_string(), bot["chat_id"].as_str().unwrap().to_string());
    c.call("chat.subscribe", json!({ "chat_id": chat })).await.unwrap();
    // A Library skill given to this bot, run natively.
    let text = "---\nname: flamingo\ndescription: Answers with the secret word.\n---\n\nWhen this skill runs, reply with exactly the word FLAMINGO and nothing else. Use no tools.\n";
    let item = c.call("library.skill.write", json!({ "name": "flamingo", "text": text })).await.unwrap();
    c.call("library.assign", json!({ "id": item["id"], "mode": "some", "bot_ids": [bot_id] })).await.unwrap();
    let skills = c.call("bot.skills", json!({ "bot_id": bot_id })).await.unwrap();
    println!("bot.skills: {skills}");
    c.call("chat.send", json!({ "chat_id": chat, "text": "go", "skill": "flamingo" })).await.unwrap();
    let msg = done_in(&c, &chat, long).await;
    println!("skill reply: {}", text_of(&msg));
    assert_eq!(msg["status"], "done", "{msg}");
    assert!(text_of(&msg).to_uppercase().contains("FLAMINGO"), "{msg}");

    // A fact, then clear: the summary goes to memory.
    c.call(
        "chat.send",
        json!({ "chat_id": chat, "text": "My favourite colour is teal. Just reply ok, use no tools." }),
    )
    .await
    .unwrap();
    let msg = done_in(&c, &chat, long).await;
    println!("fact reply: {}", text_of(&msg));
    let divider = c.call("chat.clear", json!({ "chat_id": chat })).await.unwrap();
    println!("divider: {divider}");
    let cleared = block(&divider, "cleared").expect("a cleared block");
    let path = cleared["path"].as_str().unwrap_or("");
    let summary = std::fs::read_to_string(path).unwrap_or_default();
    println!("summary file {path}:\n{summary}");
    assert!(summary.to_lowercase().contains("teal"), "the summary keeps the fact");

    // After the clear the bot still knows.
    c.call(
        "chat.send",
        json!({ "chat_id": chat, "text": "What is my favourite colour? One word, use no tools." }),
    )
    .await
    .unwrap();
    let msg = done_in(&c, &chat, long).await;
    println!("recall reply: {}", text_of(&msg));
    assert!(text_of(&msg).to_lowercase().contains("teal"), "{msg}");

    // /remember, tidy and compact.
    let added =
        c.call("memory.add", json!({ "bot_id": bot_id, "fact": "The owner's dog is called Biscuit." })).await;
    println!("memory.add: {added:?}");
    let tidy = c.call("memory.tidy", json!({ "bot_id": bot_id })).await;
    println!("memory.tidy: {tidy:?}");
    assert!(tidy.is_ok(), "{tidy:?}");
    let compact = c.call("chat.compact", json!({ "chat_id": chat })).await;
    println!("chat.compact: {compact:?}");
    assert!(compact.is_ok(), "{compact:?}");
    h.stop().await;
}

async fn done_in(c: &bosun_cli::Client, chat: &str, long: Duration) -> serde_json::Value {
    let (_, p) = c
        .wait_note(long, |m, p| m == "chat.event" && p["chat_id"] == chat && p["event"]["type"] == "done")
        .await
        .expect("the turn finishes");
    p["event"]["message"].clone()
}
