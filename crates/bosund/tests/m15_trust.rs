//! Claude Code's "trust this folder?" never reaches a worker's terminal: a folder added as a
//! project is marked trusted in the Claude Code account's config, for its own repository (a
//! trusted folder above it does not count). Everything here uses temp config dirs and the fake
//! agent standing in for the `claude` program; the owner's real `~/.claude.json` is never touched.

mod common;

use std::path::Path;
use std::process::Command;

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

fn flags(config: &Path) -> Value {
    serde_json::from_str(&std::fs::read_to_string(config).unwrap()).unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_folder_added_as_a_project_is_trusted_for_claude_code_without_a_card() {
    let (home, tmp) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let root = tmp.path().canonicalize().unwrap();
    let (repo, quiet, default_dir, work_dir) =
        (root.join("harbor"), root.join("quiet"), root.join("claude"), root.join("claude-work"));
    repo_at(&repo);
    repo_at(&quiet);
    // The folder above the projects is trusted already, as `~/PROJECTS` often is. Claude Code
    // still asks for a repository inside it, so that must not count as trust.
    let config = default_dir.join(".claude.json");
    std::fs::create_dir_all(&default_dir).unwrap();
    let above = json!({ "numStartups": 5, "projects": { root.to_str().unwrap(): { "hasTrustDialogAccepted": true } } });
    std::fs::write(&config, above.to_string()).unwrap();
    assert!(!is_trusted(&config, &repo));
    let configure = |c: &mut bosund::Config| {
        c.claude_bin = c.fake_harness.clone().unwrap();
        c.claude_config_dir = Some(default_dir.clone());
    };
    let h = start_with(home.path(), configure).await;
    let c = client(&h).await;

    // Adding the project with a Claude Code manager writes the flag for its repository and keeps
    // the rest of the file.
    let added = c
        .call("project.add", json!({ "path": repo, "name": "Harbor", "hello": false, "harness": "claude" }))
        .await
        .unwrap();
    let (bot, chat) = (added["bot"]["id"].clone(), added["bot"]["chat_id"].as_str().unwrap().to_string());
    assert!(is_trusted(&config, &repo));
    assert_eq!(flags(&config)["numStartups"], 5);
    assert_eq!(flags(&config)["projects"][root.to_str().unwrap()]["hasTrustDialogAccepted"], true);

    // A project whose manager is not Claude Code writes nothing.
    c.call("project.add", json!({ "path": quiet, "name": "Quiet", "hello": false })).await.unwrap();
    assert!(!is_trusted(&config, &quiet));

    // The first message runs with no card.
    let done = say(&c, &chat, "[[say:hello from the harbor]]").await;
    assert!(block(&done, "approval").is_none(), "{done}");
    assert!(text_of(&done).contains("hello from the harbor"), "{done}");

    // Another account has its own config: it is marked before its first turn there, and its
    // file keeps what it had.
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
    let done = say(&c, &chat, "[[say:as work]]").await;
    assert!(block(&done, "approval").is_none() && text_of(&done).contains("as work"), "{done}");
    let work = flags(&work_dir.join(".claude.json"));
    assert_eq!(work["numStartups"], 3);
    assert_eq!(work["projects"]["/elsewhere"]["hasTrustDialogAccepted"], true);
    assert_eq!(work["projects"][repo.to_str().unwrap()]["hasTrustDialogAccepted"], true);

    // A bot without a project runs in a folder Bosun made: nothing is written for it.
    let before = std::fs::read_to_string(&config).unwrap();
    let loose = c
        .call(
            "bot.create",
            json!({ "name": "Loose", "colour": "#44e3ff", "kind": "personal", "harness": "claude" }),
        )
        .await
        .unwrap();
    let done = say(&c, loose["chat_id"].as_str().unwrap(), "[[say:no card]]").await;
    assert!(block(&done, "approval").is_none() && text_of(&done).contains("no card"), "{done}");
    assert_eq!(std::fs::read_to_string(&config).unwrap(), before);

    // A project from before this was written by Bosun (or a flag removed since) is put right
    // when the daemon starts.
    h.stop().await;
    std::fs::write(&config, above.to_string()).unwrap();
    let h = start_with(home.path(), configure).await;
    assert!(is_trusted(&config, &repo));
    assert!(!is_trusted(&config, &quiet));

    // A config file that cannot be read as JSON is left alone, and the turn says why it stopped.
    let c = client(&h).await;
    c.call("bot.update", json!({ "id": bot, "account": "" })).await.unwrap();
    std::fs::write(&config, "not json").unwrap();
    c.call("chat.subscribe", json!({ "chat_id": chat })).await.unwrap();
    c.call("chat.send", json!({ "chat_id": chat, "text": "[[say:should not run]]" })).await.unwrap();
    let done = wait_done(&c, &chat).await;
    assert_eq!(done["status"], "error");
    assert!(
        block(&done, "error").unwrap()["message"].as_str().unwrap().contains("as trusted for Claude Code")
    );
    assert_eq!(std::fs::read_to_string(&config).unwrap(), "not json");
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_claude_code_worker_starts_in_a_trusted_worktree_without_a_card() {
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
    // The manager itself runs on the fake agent, so adding the project writes nothing; its
    // worker is asked to be Claude Code.
    let added =
        c.call("project.add", json!({ "path": repo, "name": "Harbor", "hello": false })).await.unwrap();
    let (bot, chat) = (added["bot"]["id"].clone(), added["bot"]["chat_id"].as_str().unwrap().to_string());
    let config = default_dir.join(".claude.json");
    assert!(!config.exists());

    // The worker starts with no card; the repository is marked, which covers its worktree.
    let start = json!({ "name": "notes", "task": "write notes", "harness": "claude", "mode": "oneshot" });
    let done = say(&c, &chat, &format!("[[do:worker_start {start}]]")).await;
    assert!(block(&done, "approval").is_none() && block(&done, "worker").is_some(), "{done}");
    assert_eq!(c.call("worker.list", json!({ "bot_id": bot })).await.unwrap().as_array().unwrap().len(), 1);
    assert!(is_trusted(&config, &repo));
    assert_eq!(flags(&config)["projects"].as_object().unwrap().len(), 1);
    // A second worker finds the flag there and the file is not written again.
    let before = std::fs::metadata(&config).unwrap().modified().unwrap();
    let again = json!({ "name": "more", "task": "write more", "harness": "claude", "mode": "oneshot" });
    let done = say(&c, &chat, &format!("[[do:worker_start {again}]]")).await;
    assert!(block(&done, "worker").is_some(), "{done}");
    assert_eq!(std::fs::metadata(&config).unwrap().modified().unwrap(), before);
    h.stop().await;
}
