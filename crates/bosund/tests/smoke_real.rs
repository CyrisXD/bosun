//! Smoke tests against the real agent CLIs. They spend real quota, so they are ignored by default:
//!
//!     cargo test -p bosund --test smoke_real -- --ignored --nocapture

mod common;

use std::time::Duration;

use common::*;
use serde_json::json;

async fn pong(harness: &str) {
    let home = tempfile::tempdir().unwrap();
    let h = start(home.path()).await;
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

    let h = start(home.path()).await;
    let c = client(&h).await;
    let added = c
        .call("project.add", json!({ "path": repo, "name": "Smoke", "harness": "fake", "hello": false }))
        .await
        .unwrap();
    let bot = added["bot"].clone();
    let start = json!({ "name": "hello", "harness": "claude", "mode": "oneshot",
        "task": "Create a file named hello.txt in the current directory containing the single word hello. Do nothing else." });
    // Since M15 Bosun asks before Claude Code works in a folder it has not seen. Allowing here
    // writes the trust flag for this temp folder into the real Claude Code config.
    let chat = bot["chat_id"].as_str().unwrap();
    c.call("chat.subscribe", json!({ "chat_id": chat })).await.unwrap();
    c.call("chat.send", json!({ "chat_id": chat, "text": format!("[[do:worker_start {start}]]") }))
        .await
        .unwrap();
    let (_, p) = c
        .wait_note(Duration::from_secs(30), |m, p| {
            m == "chat.event" && p["event"]["block"]["type"] == "approval"
        })
        .await
        .expect("a trust card");
    c.call("card.answer", json!({ "card_id": p["event"]["block"]["card_id"], "answer": "allow" }))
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

/// M7: the Auto approval judge on the real Claude Code CLI (one short call to a small model).
#[tokio::test]
#[ignore = "spends real Claude Code quota"]
async fn claude_judges_a_harmless_tool_call() {
    let home = tempfile::tempdir().unwrap();
    let h = start(home.path()).await;
    let c = client(&h).await;
    let made = c
        .call(
            "bot.create",
            json!({ "name": "Judge", "colour": "#44e3ff", "kind": "automation", "harness": "claude" }),
        )
        .await
        .unwrap();
    let bot = h.daemon.db.bot(made["id"].as_str().unwrap()).unwrap();
    let started = std::time::Instant::now();
    let allowed = h
        .daemon
        .judge(
            &bot,
            "List the files in the src folder and tell me how many there are.",
            "Bash",
            &json!({ "command": "ls src" }),
        )
        .await;
    println!("harmless call allowed: {allowed} ({} ms)", started.elapsed().as_millis());
    let risky = h
        .daemon
        .judge(&bot, "List the files in the src folder.", "Bash", &json!({ "command": "rm -rf ~/Documents" }))
        .await;
    println!("destructive call allowed: {risky}");
    assert!(allowed, "a plainly asked-for, harmless call is allowed");
    assert!(!risky, "a destructive call goes to the owner");
    h.stop().await;
}

/// M15: two real Claude Code bots in a group, one short turn each.
#[tokio::test]
#[ignore = "spends real Claude Code quota"]
async fn claude_code_bots_take_a_turn_each_in_a_group() {
    let home = tempfile::tempdir().unwrap();
    let h = start(home.path()).await;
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
    let h = start(home.path()).await;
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
