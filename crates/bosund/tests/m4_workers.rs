//! M4 checks with the fake harness on a temp git repo: a project bot starts a worker; the worktree
//! and branch exist; the terminal streams; the worker finishes and its card updates; removing it
//! cleans the worktree; a start outside the project is refused; PR cards come from `gh` JSON.

mod common;

use std::path::Path;
use std::process::Command;

use bosun_cli::Client;
use common::*;
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio_tungstenite::tungstenite::Message;

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git").arg("-C").arg(dir).args(args).output().expect("git runs");
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

/// A git repo with one commit, a gitignored `.env` and a worktree config that copies it.
fn make_repo(dir: &Path) {
    std::fs::create_dir_all(dir.join(".bosun")).unwrap();
    git(dir, &["init", "-q", "-b", "main"]);
    std::fs::write(dir.join("README.md"), "# demo\n").unwrap();
    std::fs::write(dir.join(".gitignore"), ".env\n").unwrap();
    std::fs::write(dir.join(".env"), "KEY=fake-value\n").unwrap();
    std::fs::write(dir.join(".bosun/worktree.toml"), "copy = [\".env\", \"../outside\"]\n").unwrap();
    git(dir, &["add", "-A"]);
    git(
        dir,
        &["-c", "user.name=Test", "-c", "user.email=test@example.invalid", "commit", "-q", "-m", "first"],
    );
}

async fn project_bot(c: &Client, repo: &Path, name: &str) -> Value {
    let added = c.call("project.add", json!({ "path": repo, "name": name, "hello": false })).await.unwrap();
    added["bot"].clone()
}

async fn workers(c: &Client, bot: &Value) -> Vec<Value> {
    c.call("worker.list", json!({ "bot_id": bot["id"] })).await.unwrap().as_array().cloned().unwrap()
}

async fn worker_with(c: &Client, bot: &Value, status: &str) -> Value {
    eventually(|| async { workers(c, bot).await.into_iter().find(|w| w["status"] == status) }).await
}

async fn chat_has(c: &Client, chat: &str, needle: &str) {
    eventually(|| async {
        let all = c.call("chat.messages", json!({ "chat_id": chat })).await.unwrap();
        all.to_string().contains(needle).then_some(())
    })
    .await
}

#[tokio::test]
async fn a_project_bot_runs_a_worker_in_its_own_worktree() {
    let (home, repo) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let repo = repo.path().canonicalize().unwrap();
    make_repo(&repo);
    let h = start(home.path()).await;
    let c = client(&h).await;
    let bot = project_bot(&c, &repo, "Deck Hand").await;
    let chat = bot["chat_id"].as_str().unwrap();

    let start = json!({ "name": "Add hello", "task": "add the file [[write:hello.txt hi]] [[sleep:300]]" });
    let reply = say(&c, chat, &format!("[[do:worker_start {start}]]")).await;
    let card = block(&reply, "worker").expect("a worker card in the reply");
    assert_eq!(
        (card["name"].as_str(), card["branch"].as_str()),
        (Some("Add hello"), Some("bosun/add-hello"))
    );

    // The worktree and branch exist, with the configured gitignored file copied in.
    let w = workers(&c, &bot).await.remove(0);
    let id = w["id"].as_str().unwrap();
    let tree = Path::new(w["worktree"].as_str().unwrap()).to_path_buf();
    assert_eq!(tree, repo.join(".bosun/worktrees/add-hello"));
    assert!(tree.join("README.md").exists());
    assert_eq!(std::fs::read_to_string(tree.join(".env")).unwrap(), "KEY=fake-value\n");
    assert!(git(&repo, &["branch", "--list", "bosun/add-hello"]).contains("bosun/add-hello"));
    assert!(git(&repo, &["worktree", "list"]).contains("add-hello"));
    // Bosun's private project data is ignored by git; the worktree does not show up as changes.
    assert!(!git(&repo, &["status", "--porcelain"]).contains("worktrees"));

    // The terminal streams to a client: a snapshot first, then output.
    let url = format!("ws://{}/term/{id}", h.addr);
    let (mut ws, _) = tokio_tungstenite::connect_async(&url).await.unwrap();
    ws.send(Message::Text(json!({ "token": h.token() }).to_string().into())).await.unwrap();
    let mut seen = String::new();
    let mut kinds = vec![];
    while !seen.contains("Done: add the file") {
        let frame = tokio::time::timeout(WAIT, ws.next()).await.expect("terminal output").unwrap().unwrap();
        if let Message::Binary(b) = frame {
            kinds.push(b[0]);
            seen.push_str(&String::from_utf8_lossy(&b[9..]));
        }
    }
    assert_eq!(kinds[0], 0, "the first frame is a snapshot");
    assert!(seen.contains("Working on: add the file"), "{seen}");

    // The worker finishes: its card updates and the bot gets a report.
    let done = worker_with(&c, &bot, "done").await;
    assert_eq!(done["summary"], "Done: add the file");
    assert_eq!(std::fs::read_to_string(tree.join("hello.txt")).unwrap(), "hi\n");
    assert!(!repo.join("hello.txt").exists(), "the work happened in the worktree only");
    chat_has(&c, chat, "You said: Done: add the file").await;
    let stored = c.call("chat.messages", json!({ "chat_id": chat })).await.unwrap();
    let cards: Vec<&Value> = stored.as_array().unwrap().iter().filter_map(|m| block(m, "worker")).collect();
    assert_eq!(cards[0]["status"], "done");

    // The bot can read the terminal and send a follow-up; keys typed in the app reach it too.
    c.call(
        "chat.send",
        json!({ "chat_id": chat, "text": "[[show:worker_read {\"worker\":\"Add hello\"}]]" }),
    )
    .await
    .unwrap();
    chat_has(&c, chat, "worker_read → [done] bosun/add-hello").await;
    c.call("worker.send", json!({ "id": id, "text": "one more thing" })).await.unwrap();
    eventually(|| async {
        (c.call("worker.list", json!({})).await.unwrap()[0]["summary"] == "Got: one more thing").then_some(())
    })
    .await;
    ws.send(Message::Binary(b"typed in the app\r".to_vec().into())).await.unwrap();
    eventually(|| async {
        let text = c.call("worker.read", json!({ "id": id })).await.unwrap();
        text.as_str().unwrap().contains("Got: typed in the app").then_some(())
    })
    .await;

    // A project agent's memory and chat index live in the repo.
    // (Worker reports are turns too, so wait for the file rather than for the next reply.)
    c.call(
        "chat.send",
        json!({ "chat_id": chat, "text": "[[do:memory_write {\"text\":\"deploys go out on Fridays\"}]]" }),
    )
    .await
    .unwrap();
    let memory = repo.join(".bosun/memory/deck-hand.md");
    eventually(|| async {
        (std::fs::read_to_string(&memory).ok()? == "deploys go out on Fridays").then_some(())
    })
    .await;
    assert!(std::fs::read_to_string(repo.join(".bosun/chats/index.json")).unwrap().contains(chat));

    // Removing the worker ends its program and cleans the worktree.
    c.call("worker.remove", json!({ "id": id })).await.unwrap();
    assert!(!tree.exists());
    assert!(!git(&repo, &["worktree", "list"]).contains("add-hello"));
    assert!(workers(&c, &bot).await.is_empty());
    h.stop().await;
}

#[tokio::test]
async fn the_repo_fence_keeps_workers_inside_the_project() {
    let (home, repo, other) =
        (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (repo, other) = (repo.path().canonicalize().unwrap(), other.path().canonicalize().unwrap());
    make_repo(&repo);
    make_repo(&other);
    let h = start(home.path()).await;
    let c = client(&h).await;
    let bot = project_bot(&c, &repo, "Fenced").await;
    let chat = bot["chat_id"].as_str().unwrap();

    let outside = json!({ "name": "sneak", "task": "touch things", "repo": other, "mode": "oneshot" });
    let reply = say(&c, chat, &format!("[[show:worker_start {outside}]]")).await;
    assert!(text_of(&reply).contains("only start inside its project"), "{}", text_of(&reply));
    assert!(block(&reply, "worker").is_none());
    assert!(!other.join(".bosun/worktrees").exists());
    assert!(workers(&c, &bot).await.is_empty());

    // The owner can open the fence in the project's settings.
    let project = c.call("project.update", json!({ "id": bot["project_id"], "fence": false })).await.unwrap();
    assert_eq!(project["fence"], false);
    say(&c, chat, &format!("[[do:worker_start {outside}]]")).await;
    worker_with(&c, &bot, "done").await;
    assert!(other.join(".bosun/worktrees/sneak").exists());

    // A bot without a project cannot start workers at all.
    let loose = make_bot(&c, "Loose").await;
    let reply =
        say(&c, loose["chat_id"].as_str().unwrap(), "[[show:worker_start {\"name\":\"x\",\"task\":\"y\"}]]")
            .await;
    assert!(text_of(&reply).contains("has no project"), "{}", text_of(&reply));
    h.stop().await;
}

#[tokio::test]
async fn a_failed_worker_says_so_and_a_pr_gets_a_card() {
    let (home, repo) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let repo = repo.path().canonicalize().unwrap();
    make_repo(&repo);
    // A stand-in for `gh` that prints a recorded `gh pr view --json` answer.
    let gh = home.path().join("fake-gh");
    let fixture = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/gh_pr_view.json");
    std::fs::write(&gh, format!("#!/bin/sh\ncat '{fixture}'\n")).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&gh, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let h = start_with(home.path(), |c| c.gh_bin = gh.clone()).await;
    let c = client(&h).await;
    let bot = project_bot(&c, &repo, "Deck").await;
    let chat = bot["chat_id"].as_str().unwrap();

    let bad = json!({ "name": "Break it", "task": "try [[fail:the build is broken]]", "mode": "oneshot" });
    say(&c, chat, &format!("[[do:worker_start {bad}]]")).await;
    let failed = worker_with(&c, &bot, "failed").await;
    assert_eq!(failed["status_line"], "Exited with code 2");
    assert!(failed["summary"].as_str().unwrap().contains("Failed: the build is broken"));
    chat_has(&c, chat, "Failed: the build is broken").await;

    let good = json!({ "name": "Add hello", "task": "add it [[write:hello.txt hi]] [[commit:Add hello file]]", "mode": "oneshot" });
    say(&c, chat, &format!("[[do:worker_start {good}]]")).await;
    let done = worker_with(&c, &bot, "done").await;
    assert!(git(&repo, &["log", "--oneline", "bosun/add-hello"]).contains("Add hello file"));
    // The PR card appears with its checks, and refreshing keeps one card.
    let pr = eventually(|| async {
        let all = c.call("chat.messages", json!({ "chat_id": chat })).await.unwrap();
        all.as_array().unwrap().iter().find_map(|m| block(m, "pr").cloned())
    })
    .await;
    assert_eq!((pr["number"].as_u64(), pr["state"].as_str()), (Some(7), Some("open")));
    assert_eq!(pr["checks"][1], json!({ "name": "test", "status": "fail" }));
    assert_eq!(c.call("worker.pr.refresh", json!({ "id": done["id"] })).await.unwrap(), true);
    let all = c.call("chat.messages", json!({ "chat_id": chat })).await.unwrap();
    let cards = all
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|m| m["blocks"].as_array().unwrap())
        .filter(|b| b["type"] == "pr")
        .count();
    assert_eq!(cards, 2, "one card per worker with a PR (the stand-in answers for every branch)");
    h.stop().await;
}

#[tokio::test]
async fn workers_do_not_outlive_the_daemon() {
    let (home, repo) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let repo = repo.path().canonicalize().unwrap();
    make_repo(&repo);
    let h = start(home.path()).await;
    let c = client(&h).await;
    let bot = project_bot(&c, &repo, "Deck").await;
    let slow = json!({ "name": "Slow", "task": "wait [[sleep:60000]]" });
    say(&c, bot["chat_id"].as_str().unwrap(), &format!("[[do:worker_start {slow}]]")).await;
    worker_with(&c, &bot, "working").await;
    drop(c);
    h.stop().await;

    let h = start(home.path()).await;
    let c = client(&h).await;
    let w = workers(&c, &bot).await.remove(0);
    assert_eq!((w["status"].as_str(), w["status_line"].as_str()), (Some("stopped"), Some("Bosun restarted")));
    assert!(Path::new(w["worktree"].as_str().unwrap()).exists(), "the work is kept");
    h.stop().await;
}

#[tokio::test]
async fn a_new_worktree_gets_the_installed_packages_when_the_lock_files_match() {
    let (home, repo) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let repo = repo.path().canonicalize().unwrap();
    make_repo(&repo);
    std::fs::create_dir_all(repo.join("apps/web")).unwrap();
    std::fs::write(repo.join("package.json"), "{}\n").unwrap();
    std::fs::write(repo.join("apps/web/package.json"), "{}\n").unwrap();
    std::fs::write(repo.join("pnpm-lock.yaml"), "lockfileVersion: 9\n").unwrap();
    std::fs::write(repo.join(".gitignore"), ".env\nnode_modules\n").unwrap();
    git(&repo, &["add", "-A"]);
    git(
        &repo,
        &["-c", "user.name=Test", "-c", "user.email=test@example.invalid", "commit", "-q", "-m", "pkgs"],
    );
    // Installed packages, which git does not track: at the top, in a package, and one nested inside.
    for dir in ["node_modules/left-pad", "apps/web/node_modules/vue", "node_modules/left-pad/node_modules/x"]
    {
        std::fs::create_dir_all(repo.join(dir)).unwrap();
        std::fs::write(repo.join(dir).join("index.js"), "module.exports = 1\n").unwrap();
    }
    let h = start(home.path()).await;
    let c = client(&h).await;
    let bot = project_bot(&c, &repo, "Deck Hand").await;
    let chat = bot["chat_id"].as_str().unwrap();

    let start = json!({ "name": "same", "task": "[[sleep:300]]" });
    say(&c, chat, &format!("[[do:worker_start {start}]]")).await;
    let w = worker_with(&c, &bot, "done").await;
    let tree = Path::new(w["worktree"].as_str().unwrap()).to_path_buf();
    for file in [
        "node_modules/left-pad/index.js",
        "apps/web/node_modules/vue/index.js",
        "node_modules/left-pad/node_modules/x/index.js",
    ] {
        assert!(tree.join(file).is_file(), "{file} cloned in");
    }
    assert!(!git(&repo, &["status", "--porcelain"]).contains("node_modules"));

    // A lock file changed on the main checkout since: the packages may be wrong, so none are cloned.
    std::fs::write(repo.join("pnpm-lock.yaml"), "lockfileVersion: 9\n# changed\n").unwrap();
    let start = json!({ "name": "changed", "task": "[[sleep:300]]" });
    say(&c, chat, &format!("[[do:worker_start {start}]]")).await;
    let w = eventually(|| async {
        workers(&c, &bot).await.into_iter().find(|w| w["name"] == "changed" && w["status"] == "done")
    })
    .await;
    assert!(!Path::new(w["worktree"].as_str().unwrap()).join("node_modules").exists());
    h.stop().await;
}
