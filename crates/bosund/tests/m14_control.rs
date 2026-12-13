//! M14 checks: a project's run commands (start, log, ports, stop, failure, gone after a daemon
//! restart), its worktrees (ones git made by hand, stale ones pruned) and its pull requests read
//! from recorded `gh` output. Temp repos only; `gh` is a script that prints a fixture.

mod common;

use std::path::Path;
use std::process::Command;

use common::*;
use serde_json::{Value, json};

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["-c", "user.name=Test", "-c", "user.email=test@example.invalid"])
        .args(args)
        .output()
        .expect("git runs");
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

fn repo_at(dir: &Path) {
    std::fs::create_dir_all(dir).unwrap();
    git(dir, &["init", "-q", "-b", "main"]);
    std::fs::write(dir.join("README.md"), "# demo\n").unwrap();
    std::fs::write(dir.join(".gitignore"), ".bosun/\n").unwrap();
    git(dir, &["add", "-A"]);
    git(dir, &["commit", "-q", "-m", "first"]);
}

fn script(path: &Path, body: &str) {
    std::fs::write(path, format!("#!/bin/sh\n{body}\n")).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
}

fn command<'a>(list: &'a Value, name: &str) -> &'a Value {
    list.as_array().unwrap().iter().find(|c| c["name"] == name).expect("the command is listed")
}

#[tokio::test]
async fn run_commands_start_log_stop_and_do_not_outlive_the_daemon() {
    let home = tempfile::tempdir().unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path().join("repo");
    repo_at(&repo);
    let h = start(home.path()).await;
    let c = client(&h).await;
    let added = c.call("project.add", json!({ "path": repo, "name": "Demo", "hello": false })).await.unwrap();
    let pid = added["project"]["id"].clone();
    let topic = format!("commands:{}", pid.as_str().unwrap());
    let commands = json!([
        { "name": "Dev server", "command": "echo \"in $(basename $PWD)\"; echo 'Local: http://localhost:4321/'; sleep 300" },
        { "name": "Broken", "command": "echo boom; exit 3" },
        { "name": "", "command": "echo quick" },
    ]);
    c.call("project.update", json!({ "id": pid, "run_commands": commands })).await.unwrap();
    let list = || async { c.call("command.list", json!({ "project_id": pid })).await.unwrap() };
    let on = |name: &str| json!({ "project_id": pid, "name": name });

    // Nothing has run yet. A command without a name goes by its command.
    let all = list().await;
    let names: Vec<(&str, &str)> = all
        .as_array()
        .unwrap()
        .iter()
        .map(|c| (c["name"].as_str().unwrap(), c["status"].as_str().unwrap()))
        .collect();
    assert_eq!(names, [("Dev server", "stopped"), ("Broken", "stopped"), ("echo quick", "stopped")]);
    assert!(command(&all, "Dev server")["term_id"].is_null());

    // Start: it runs in the project's folder, its output can be read, its port is found.
    let started = c.call("command.start", on("Dev server")).await.unwrap();
    assert_eq!(started["status"], "running");
    assert!(started["term_id"].as_str().unwrap().starts_with("cmd_"));
    assert!(wait_changed(&c, &topic).await);
    let state = eventually(|| async {
        let all = list().await;
        let s = command(&all, "Dev server").clone();
        (s["ports"] == json!([4321])).then_some(s)
    })
    .await;
    assert_eq!((state["status"].as_str(), state["exit_code"].is_null()), (Some("running"), true));
    let log = c.call("command.log", on("Dev server")).await.unwrap();
    let log = log.as_str().unwrap();
    assert!(log.contains("in repo") && log.contains("Local: http://localhost:4321/"), "{log}");
    // Its terminal can be attached to like a worker's (the app's log view does).
    let err = c.call("command.start", on("Dev server")).await.unwrap_err().to_string();
    assert!(err.contains("running already"), "{err}");

    // Stop: it ends, and being stopped by the owner is not a failure.
    c.call("command.stop", on("Dev server")).await.unwrap();
    let state = eventually(|| async {
        let all = list().await;
        let s = command(&all, "Dev server").clone();
        (s["status"] == "stopped" && !s["exit_code"].is_null()).then_some(s)
    })
    .await;
    assert!(state["term_id"].is_string(), "the log of the last run stays readable");
    assert!(c.call("command.log", on("Dev server")).await.unwrap().as_str().unwrap().contains("Local:"));

    // A command that exits with an error is marked failed, with its code and its output.
    c.call("command.start", on("Broken")).await.unwrap();
    let state = eventually(|| async {
        let all = list().await;
        let s = command(&all, "Broken").clone();
        (s["status"] == "failed").then_some(s)
    })
    .await;
    assert_eq!(state["exit_code"], 3);
    assert!(c.call("command.log", on("Broken")).await.unwrap().as_str().unwrap().contains("boom"));
    // One that ends cleanly is just stopped. It can be started again.
    c.call("command.start", on("echo quick")).await.unwrap();
    eventually(|| async { (command(&list().await, "echo quick")["exit_code"] == 0).then_some(()) }).await;
    assert_eq!(command(&list().await, "echo quick")["status"], "stopped");
    c.call("command.start", on("echo quick")).await.unwrap();

    assert!(c.call("command.start", on("Nope")).await.is_err());
    assert!(c.call("command.list", json!({ "project_id": "proj_nope" })).await.is_err());

    // The daemon stops: the program stops with it, and after a restart it is marked stopped.
    let pidfile = tmp.path().join("dev.pid");
    let long =
        json!([{ "name": "Dev server", "command": format!("echo $$ > '{}'; sleep 300", pidfile.display()) }]);
    c.call("project.update", json!({ "id": pid, "run_commands": long })).await.unwrap();
    c.call("command.start", on("Dev server")).await.unwrap();
    let child =
        eventually(|| async { std::fs::read_to_string(&pidfile).ok().filter(|s| !s.trim().is_empty()) })
            .await;
    drop(c);
    h.stop().await;
    let h = start(home.path()).await;
    let c = client(&h).await;
    let all = c.call("command.list", json!({ "project_id": pid })).await.unwrap();
    let s = command(&all, "Dev server");
    assert_eq!(
        (s["status"].as_str(), s["term_id"].is_null(), s["started_at"].is_null()),
        (Some("stopped"), true, true)
    );
    let alive = || Command::new("kill").args(["-0", child.trim()]).output().unwrap().status.success();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while alive() && std::time::Instant::now() < deadline {
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    assert!(!alive(), "the program did not outlive the daemon");

    // Removing the project stops its commands.
    c.call("command.start", json!({ "project_id": pid, "name": "Dev server" })).await.unwrap();
    c.call("project.remove", json!({ "id": pid })).await.unwrap();
    assert!(c.call("command.list", json!({ "project_id": pid })).await.is_err());
    h.stop().await;
}

#[tokio::test]
async fn worktrees_made_by_hand_are_listed_and_stale_ones_pruned() {
    let home = tempfile::tempdir().unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path().join("repo");
    repo_at(&repo);
    let (kept, gone) = (tmp.path().join("kept"), tmp.path().join("gone"));
    git(&repo, &["worktree", "add", "-q", "-b", "kept", kept.to_str().unwrap()]);
    git(&repo, &["worktree", "add", "-q", "-b", "gone", gone.to_str().unwrap()]);
    std::fs::remove_dir_all(&gone).unwrap();

    let h = start(home.path()).await;
    let c = client(&h).await;
    let added = c.call("project.add", json!({ "path": repo, "name": "Demo", "hello": false })).await.unwrap();
    let pid = added["project"]["id"].clone();
    let trees = || async {
        let s = c.call("project.status", json!({ "id": pid })).await.unwrap();
        s["worktrees"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| {
                (
                    t["branch"].as_str().unwrap().to_string(),
                    t["main"] == true,
                    t["stale"] == true,
                    t["worker_id"].is_null(),
                )
            })
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect::<Vec<_>>()
    };
    assert_eq!(
        trees().await,
        [
            ("gone".into(), false, true, true),
            ("kept".into(), false, false, true),
            ("main".into(), true, false, true)
        ]
    );
    assert_eq!(c.call("project.worktrees.prune", json!({ "id": pid })).await.unwrap(), 1);
    assert_eq!(trees().await, [("kept".into(), false, false, true), ("main".into(), true, false, true)]);
    assert_eq!(git(&repo, &["worktree", "list"]).lines().count(), 2);
    // Nothing stale: nothing happens, and the branch of the pruned worktree is kept.
    assert_eq!(c.call("project.worktrees.prune", json!({ "id": pid })).await.unwrap(), 0);
    assert!(git(&repo, &["branch", "--list", "gone"]).contains("gone"));
    h.stop().await;
}

#[tokio::test]
async fn pull_requests_come_from_recorded_gh_output() {
    let home = tempfile::tempdir().unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path().join("repo");
    repo_at(&repo);
    // A stand-in for `gh`: prints the recorded list and counts how often it was asked.
    let fixture = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/gh_pr_list.json");
    let (gh, calls, fail) = (tmp.path().join("gh"), tmp.path().join("calls"), tmp.path().join("fail"));
    script(
        &gh,
        &format!(
            "echo \"$*\" >> '{calls}'\nif [ -f '{fail}' ]; then echo 'To get started with GitHub CLI, please run:  gh auth login' >&2; exit 4; fi\ncat '{fixture}'",
            calls = calls.display(),
            fail = fail.display()
        ),
    );
    let h = start_with(home.path(), |c| c.gh_bin = gh.clone()).await;
    let c = client(&h).await;
    let added = c.call("project.add", json!({ "path": repo, "name": "Demo", "hello": false })).await.unwrap();
    let pid = added["project"]["id"].clone();
    let asked = || std::fs::read_to_string(&calls).unwrap_or_default().lines().count();

    let got = c.call("project.pulls", json!({ "id": pid })).await.unwrap();
    assert!(got["error"].is_null(), "{got}");
    let pulls = got["pulls"].as_array().unwrap();
    assert_eq!(pulls.len(), 3);
    assert_eq!(
        (
            pulls[0]["number"].as_u64(),
            pulls[0]["title"].as_str(),
            pulls[0]["checks_state"].as_str(),
            pulls[0]["review"].as_str(),
            pulls[0]["mergeable"].as_str()
        ),
        (Some(42), Some("Add a search box"), Some("passing"), Some("approved"), Some("yes"))
    );
    assert_eq!(pulls[0]["checks"].as_array().unwrap().len(), 3);
    assert_eq!(
        (pulls[1]["draft"].as_bool(), pulls[1]["checks_state"].as_str(), pulls[1]["mergeable"].as_str()),
        (Some(true), Some("failing"), Some("conflicts"))
    );
    // It only ever reads: one `pr list`, in the project's folder.
    let said = std::fs::read_to_string(&calls).unwrap();
    assert!(said.starts_with("pr list --state open"), "{said}");

    // The list is kept for five minutes; "refresh" asks again.
    c.call("project.pulls", json!({ "id": pid })).await.unwrap();
    assert_eq!(asked(), 1);
    c.call("project.pulls", json!({ "id": pid, "refresh": true })).await.unwrap();
    assert_eq!(asked(), 2);

    // gh refuses (not signed in, say): its own words, and an empty list.
    std::fs::write(&fail, "").unwrap();
    let got = c.call("project.pulls", json!({ "id": pid, "refresh": true })).await.unwrap();
    assert_eq!(got["pulls"], json!([]));
    assert_eq!(got["error"], "Not signed in to GitHub: run gh auth login on this host.");
    h.stop().await;

    // No gh at all.
    let h = start_with(home.path(), |c| c.gh_bin = tmp.path().join("no-such-gh")).await;
    let c = client(&h).await;
    let got = c.call("project.pulls", json!({ "id": pid })).await.unwrap();
    assert!(got["error"].as_str().unwrap().contains("not installed"), "{got}");
    h.stop().await;
}
