//! M15 checks: Claude Code's "trust this folder?" is asked by Bosun as one card, and Allow writes
//! the flag into that account's config. Everything here uses temp config dirs and the fake agent
//! standing in for the `claude` program; the owner's real `~/.claude.json` is never touched.

mod common;

use std::path::Path;
use std::process::Command;

use bosun_cli::Client;
use bosund::trust::is_trusted;
use common::*;
use serde_json::{Value, json};

fn repo_at(dir: &Path) {
    std::fs::create_dir_all(dir).unwrap();
    for args in [
        vec!["init", "-q", "-b", "main"],
        vec![
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.invalid",
            "commit",
            "-q",
            "--allow-empty",
            "-m",
            "first",
        ],
    ] {
        assert!(Command::new("git").arg("-C").arg(dir).args(&args).status().unwrap().success());
    }
}

/// Send a message and wait for the trust card it brings up.
async fn card_after(c: &Client, chat: &str, text: &str) -> Value {
    c.call("chat.subscribe", json!({ "chat_id": chat })).await.unwrap();
    c.call("chat.send", json!({ "chat_id": chat, "text": text })).await.unwrap();
    let (_, p) = c
        .wait_note(WAIT, |m, p| m == "chat.event" && p["event"]["block"]["type"] == "approval")
        .await
        .expect("a trust card");
    p["event"]["block"].clone()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_project_bot_asks_once_per_account_before_claude_code_runs_in_its_folder() {
    let (home, tmp) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let root = tmp.path().canonicalize().unwrap();
    let (repo, default_dir, work_dir) = (root.join("harbor"), root.join("claude"), root.join("claude-work"));
    repo_at(&repo);
    let h = start_with(home.path(), |c| {
        c.claude_bin = c.fake_harness.clone().unwrap();
        c.claude_config_dir = Some(default_dir.clone());
    })
    .await;
    let c = client(&h).await;
    let added =
        c.call("project.add", json!({ "path": repo, "name": "Harbor", "hello": false })).await.unwrap();
    let (bot, chat) = (added["bot"]["id"].clone(), added["bot"]["chat_id"].as_str().unwrap().to_string());
    c.call("bot.update", json!({ "id": bot, "harness": "claude" })).await.unwrap();
    let config = default_dir.join(".claude.json");

    // The first message brings up one card that names the folder and the bot. Deny: nothing runs
    // and nothing is written.
    let card = card_after(&c, &chat, "[[say:hello from the harbor]]").await;
    assert_eq!(card["intent"], json!(format!("Trust {} for Harbor's Claude Code?", repo.display())));
    assert_eq!(card["tool"], "");
    c.call("card.answer", json!({ "card_id": card["card_id"], "answer": "deny" })).await.unwrap();
    let done = wait_done(&c, &chat).await;
    assert_eq!(done["status"], "error");
    assert!(
        block(&done, "error").unwrap()["message"]
            .as_str()
            .unwrap()
            .contains("is not trusted for Claude Code")
    );
    assert!(!text_of(&done).contains("hello from the harbor"));
    assert!(!config.exists());

    // Allow writes the flag in the account's config and the turn goes on.
    let card = card_after(&c, &chat, "[[say:hello from the harbor]]").await;
    c.call("card.answer", json!({ "card_id": card["card_id"], "answer": "allow" })).await.unwrap();
    let done = wait_done(&c, &chat).await;
    assert!(text_of(&done).contains("hello from the harbor"), "{done}");
    assert!(is_trusted(&config, &repo));
    let written: Value = serde_json::from_str(&std::fs::read_to_string(&config).unwrap()).unwrap();
    assert_eq!(written["projects"][repo.to_str().unwrap()]["hasTrustDialogAccepted"], true);

    // Trusted now: no card the next time.
    let done = say(&c, &chat, "[[say:again]]").await;
    assert!(block(&done, "approval").is_none());
    assert!(text_of(&done).contains("again"));

    // Another account has its own config and is asked for itself. Its file keeps what it had.
    std::fs::create_dir_all(&work_dir).unwrap();
    std::fs::write(
        work_dir.join(".claude.json"),
        r#"{"numStartups":3,"projects":{"/elsewhere":{"hasTrustDialogAccepted":true}}}"#,
    )
    .unwrap();
    c.call("account.add", json!({ "name": "Work", "harness": "claude", "config_dir": work_dir }))
        .await
        .unwrap();
    c.call("bot.update", json!({ "id": bot, "account": "Work" })).await.unwrap();
    let card = card_after(&c, &chat, "[[say:as work]]").await;
    c.call("card.answer", json!({ "card_id": card["card_id"], "answer": "allow" })).await.unwrap();
    assert!(text_of(&wait_done(&c, &chat).await).contains("as work"));
    let work: Value =
        serde_json::from_str(&std::fs::read_to_string(work_dir.join(".claude.json")).unwrap()).unwrap();
    assert_eq!(work["numStartups"], 3);
    assert_eq!(work["projects"]["/elsewhere"]["hasTrustDialogAccepted"], true);
    assert_eq!(work["projects"][repo.to_str().unwrap()]["hasTrustDialogAccepted"], true);

    // A bot without a project runs in a folder Bosun made and is not asked.
    let loose = c
        .call(
            "bot.create",
            json!({ "name": "Loose", "colour": "#44e3ff", "kind": "personal", "harness": "claude" }),
        )
        .await
        .unwrap();
    let done = say(&c, loose["chat_id"].as_str().unwrap(), "[[say:no card]]").await;
    assert!(block(&done, "approval").is_none() && text_of(&done).contains("no card"), "{done}");
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_claude_code_worker_starts_only_after_its_project_is_trusted() {
    let (home, tmp) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let root = tmp.path().canonicalize().unwrap();
    let (repo, default_dir) = (root.join("harbor"), root.join("claude"));
    repo_at(&repo);
    let h = start_with(home.path(), |c| {
        c.claude_bin = c.fake_harness.clone().unwrap();
        c.claude_config_dir = Some(default_dir.clone());
    })
    .await;
    let c = client(&h).await;
    // The manager itself runs on the fake agent; its worker is asked to be Claude Code.
    let added =
        c.call("project.add", json!({ "path": repo, "name": "Harbor", "hello": false })).await.unwrap();
    let (bot, chat) = (added["bot"]["id"].clone(), added["bot"]["chat_id"].as_str().unwrap().to_string());
    let start = json!({ "name": "notes", "task": "write notes", "harness": "claude", "mode": "oneshot" });
    let config = default_dir.join(".claude.json");
    let workers =
        || async { c.call("worker.list", json!({ "bot_id": bot })).await.unwrap().as_array().unwrap().len() };

    // Deny: no worker, and its worktree and branch are taken away again.
    let card = card_after(&c, &chat, &format!("[[show:worker_start {start}]]")).await;
    assert_eq!(card["intent"], json!(format!("Trust {} for Harbor's Claude Code?", repo.display())));
    c.call("card.answer", json!({ "card_id": card["card_id"], "answer": "deny" })).await.unwrap();
    let done = wait_done(&c, &chat).await;
    assert!(text_of(&done).contains("is not trusted for Claude Code"), "{done}");
    assert_eq!(workers().await, 0);
    assert!(!repo.join(".bosun/worktrees/notes").exists());
    assert!(!config.exists());

    // Allow: the project and the worktree are trusted, then the worker starts.
    let card = card_after(&c, &chat, &format!("[[do:worker_start {start}]]")).await;
    c.call("card.answer", json!({ "card_id": card["card_id"], "answer": "allow" })).await.unwrap();
    let done = wait_done(&c, &chat).await;
    assert!(block(&done, "worker").is_some(), "{done}");
    assert_eq!(workers().await, 1);
    assert!(is_trusted(&config, &repo));
    let written: Value = serde_json::from_str(&std::fs::read_to_string(&config).unwrap()).unwrap();
    let tree = repo.join(".bosun/worktrees/notes");
    assert_eq!(written["projects"][tree.to_str().unwrap()]["hasTrustDialogAccepted"], true);

    // The next worker in the same project asks nothing.
    let second = json!({ "name": "more", "task": "write more", "harness": "claude", "mode": "oneshot" });
    let done = say(&c, &chat, &format!("[[do:worker_start {second}]]")).await;
    assert!(block(&done, "approval").is_none() && block(&done, "worker").is_some(), "{done}");
    h.stop().await;
}
