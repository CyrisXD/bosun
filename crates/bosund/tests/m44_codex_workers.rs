//! Codex workers: `codex` in a terminal (or `codex exec` for one shot) with Bosun's hooks in its
//! own `hooks` setting, trusted for that run. The end of a turn reports what it said, a request
//! for permission is a card in its manager's chat, and its tokens come from Codex's session log.
//! The Codex here is the stand-in: it runs the hooks as Codex does and stops at Codex's own
//! "update?" and "trust this folder?" screens unless it is started past them.

mod common;

use std::path::Path;
use std::process::Command;

use bosun_cli::Client;
use common::*;
use serde_json::{Value, json};

fn make_repo(dir: &Path) {
    let git = |args: &[&str]| {
        let out = Command::new("git").arg("-C").arg(dir).args(args).output().expect("git runs");
        assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    };
    git(&["init", "-q", "-b", "main"]);
    std::fs::write(dir.join("README.md"), "# demo\n").unwrap();
    git(&["add", "-A"]);
    git(&["-c", "user.name=Test", "-c", "user.email=test@example.invalid", "commit", "-q", "-m", "first"]);
}

struct Rig {
    c: Client,
    bot: Value,
    chat: String,
}

impl Rig {
    async fn new(h: &bosund::Handle, repo: &Path) -> Rig {
        let c = client(h).await;
        let added =
            c.call("project.add", json!({ "path": repo, "name": "Deck", "hello": false })).await.unwrap();
        let bot = added["bot"].clone();
        c.call("bot.update", json!({ "id": bot["id"], "approval_mode": "ask" })).await.unwrap();
        let chat = bot["chat_id"].as_str().unwrap().to_string();
        Rig { c, bot, chat }
    }

    /// Start a Codex worker with this task and wait until it is listed.
    async fn worker(&self, task: &str, mode: &str) -> String {
        let list = || self.c.call("worker.list", json!({ "bot_id": self.bot["id"] }));
        let ids = |all: Value| -> Vec<String> {
            all.as_array().unwrap().iter().map(|w| w["id"].as_str().unwrap().to_string()).collect()
        };
        let before = ids(list().await.unwrap());
        let start = json!({ "name": "Rig", "task": task, "harness": "codex", "mode": mode });
        say(&self.c, &self.chat, &format!("[[do:worker_start {start}]]")).await;
        eventually(|| async { ids(list().await.unwrap()).into_iter().find(|id| !before.contains(id)) }).await
    }

    async fn worker_is(&self, id: &str, status: &str) -> Value {
        eventually(|| async {
            let all = self.c.call("worker.list", json!({ "bot_id": self.bot["id"] })).await.unwrap();
            all.as_array().unwrap().iter().find(|w| w["id"] == id && w["status"] == status).cloned()
        })
        .await
    }

    async fn screen_has(&self, id: &str, needle: &str) {
        eventually(|| async {
            let screen = self.c.call("worker.read", json!({ "id": id })).await.unwrap();
            screen.to_string().contains(needle).then_some(())
        })
        .await
    }

    async fn card(&self) -> Value {
        eventually(|| async {
            self.c.call("card.pending", Value::Null).await.unwrap().as_array().unwrap().first().cloned()
        })
        .await
    }

    async fn answer(&self, card: &Value, answer: &str) {
        self.c.call("card.answer", json!({ "card_id": card["card_id"], "answer": answer })).await.unwrap();
    }
}

async fn host(home: &Path) -> bosund::Handle {
    // Its own Codex folder: nothing of the owner's `~/.codex` is read or written.
    let codex = home.join("codex");
    start_with(home, |c| c.codex_home = Some(codex)).await
}

#[tokio::test(flavor = "multi_thread")]
async fn a_codex_worker_starts_asks_through_cards_and_reports_what_it_said_and_used() {
    let (home, repo) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let repo = repo.path().canonicalize().unwrap();
    make_repo(&repo);
    let h = host(home.path()).await;
    let rig = Rig::new(&h, &repo).await;
    let id = rig
        .worker("Fix the build [[permission:curl https://example.com]] [[moved]] [[patch:/etc/hosts]] [[log:300,100,20]]", "interactive")
        .await;

    // It got past Codex's own first screens, with Bosun's hooks trusted for this run and asking
    // before it leaves its worktree.
    rig.screen_has(&id, "Working on: Fix the build").await;
    let screen = rig.c.call("worker.read", json!({ "id": id })).await.unwrap().to_string();
    assert!(!screen.contains("Update available") && !screen.contains("Do you trust"), "{screen}");
    for flag in ["check_for_update_on_startup=false", "trusted_hash", "-a on-request -s workspace-write"] {
        assert!(
            screen.split_whitespace().collect::<Vec<_>>().join(" ").contains(flag) || screen.contains(flag),
            "{flag}: {screen}"
        );
    }

    // Its request to run a command outside its sandbox is a card in its manager's chat.
    let card = rig.card().await;
    assert_eq!(card["kind"], "approval");
    assert_eq!(card["block"]["intent"], "Worker Rig wants to run a command");
    assert_eq!(card["block"]["preview"], "curl https://example.com");
    let w = rig.worker_is(&id, "waiting").await;
    assert_eq!(w["status_line"], "Asks: wants to run a command");
    rig.answer(&card, "allow").await;
    rig.screen_has(&id, "allowed: curl https://example.com").await;

    // A patch outside it is asked the same way; Deny reaches Codex with who said no.
    let second = eventually(|| async {
        let all = rig.c.call("card.pending", Value::Null).await.unwrap();
        all.as_array().unwrap().iter().find(|c| c["card_id"] != card["card_id"]).cloned()
    })
    .await;
    assert_eq!(second["block"]["intent"], "Worker Rig wants to change files");
    assert!(second["block"]["preview"].as_str().unwrap().contains("*** Update File: /etc/hosts"));
    rig.answer(&second, "deny").await;
    rig.screen_has(&id, "denied: /etc/hosts (The owner denied this in Bosun.)").await;

    // The end of its turn: done, with what it said (not a cut of its screen), and its manager
    // is told.
    let w = rig.worker_is(&id, "done").await;
    assert!(w["summary"].as_str().unwrap().starts_with("Did: Fix the build"), "{w}");
    let report = wait_done(&rig.c, &rig.chat).await;
    assert!(text_of(&report).contains("Did: Fix the build"), "{report}");

    // Its tokens, from Codex's session log of the worktree: cached ones apart, cost as a
    // subscription's.
    let used = eventually(|| async {
        let rows = rig.c.call("usage.list", json!({})).await.unwrap();
        rows.as_array().unwrap().iter().find(|r| r["worker_id"] == id.as_str()).cloned()
    })
    .await;
    assert_eq!((used["harness"].as_str(), used["provider"].as_str()), (Some("codex"), Some("openai")));
    assert_eq!(used["model"], "fake-codex-big");
    assert_eq!(
        (used["input_tokens"].as_i64(), used["cache_read_tokens"].as_i64(), used["output_tokens"].as_i64()),
        (Some(200), Some(100), Some(20))
    );
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_codex_workers_requests_follow_its_agents_rules_and_one_shots_run() {
    let (home, repo) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let repo = repo.path().canonicalize().unwrap();
    make_repo(&repo);
    let h = host(home.path()).await;
    let rig = Rig::new(&h, &repo).await;
    // The agent's rules name Codex's tools as its chats do: `shell` and `edit`.
    for (tool, rule) in [("shell", "allow"), ("edit", "block")] {
        rig.c
            .call("approval.rule.set", json!({ "bot_id": rig.bot["id"], "tool": tool, "rule": rule }))
            .await
            .unwrap();
    }
    let id = rig.worker("Tidy [[permission:git fetch]] [[patch:a.txt]]", "interactive").await;
    rig.screen_has(&id, "allowed: git fetch").await;
    rig.screen_has(&id, "denied: a.txt (apply_patch is on this agent's block list.)").await;
    rig.worker_is(&id, "done").await;
    assert!(rig.c.call("card.pending", Value::Null).await.unwrap().as_array().unwrap().is_empty());
    wait_done(&rig.c, &rig.chat).await;

    // One shot: `codex exec`, which Codex still takes (its old `--full-auto` is gone), and the
    // same report when it ends.
    let once = rig.worker("Say hello", "oneshot").await;
    let w = rig.worker_is(&once, "done").await;
    assert!(w["summary"].as_str().unwrap().starts_with("Did: Say hello"), "{w}");
    h.stop().await;
}
