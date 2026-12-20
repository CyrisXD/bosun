//! M13 checks: the `git.*` calls on temp repos. Reading (status, history as a graph, labels,
//! diffs, one commit) and writing (stage, unstage, commit, branches, stash, discard, push to a
//! bare repo in a temp folder), a worker's worktree, and the live signal when files change.
//! Nothing here touches a real project.

mod common;

use std::path::Path;
use std::process::Command;

use bosun_cli::Client;
use common::*;
use serde_json::{Value, json};

fn git_try(dir: &Path, args: &[&str], at: i64) -> (bool, String) {
    let date = format!("{} +0000", 1_800_000_000 + at);
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .env("GIT_AUTHOR_DATE", &date)
        .env("GIT_COMMITTER_DATE", &date)
        .output()
        .expect("git runs");
    (out.status.success(), String::from_utf8_lossy(&out.stdout).trim().to_string())
}

fn git(dir: &Path, args: &[&str]) -> String {
    let (ok, out) = git_try(dir, args, 0);
    assert!(ok, "git {args:?} failed");
    out
}

/// A repo with one commit and its own identity, so commits made by the daemon work anywhere.
fn repo_at(dir: &Path) {
    std::fs::create_dir_all(dir.join("src")).unwrap();
    git(dir, &["init", "-q", "-b", "main"]);
    git(dir, &["config", "user.name", "Test"]);
    git(dir, &["config", "user.email", "test@example.invalid"]);
    git(dir, &["config", "commit.gpgsign", "false"]);
    std::fs::write(dir.join("README.md"), "# demo\n\nline two\n").unwrap();
    std::fs::write(dir.join("src/app.rs"), "fn main() {\n    old();\n}\n").unwrap();
    std::fs::write(dir.join(".gitignore"), ".bosun/\n").unwrap();
    git(dir, &["add", "-A"]);
    git(dir, &["commit", "-q", "-m", "first"]);
}

/// Commit everything at a fixed time, so the history's order is known.
fn commit_at(dir: &Path, message: &str, at: i64) -> String {
    assert!(git_try(dir, &["add", "-A"], at).0);
    assert!(git_try(dir, &["commit", "-q", "-m", message], at).0, "commit {message}");
    git(dir, &["rev-parse", "HEAD"])
}

async fn project(c: &Client, repo: &Path) -> (Value, Value) {
    let added = c.call("project.add", json!({ "path": repo, "name": "Demo", "hello": false })).await.unwrap();
    (added["project"]["id"].clone(), added["bot"].clone())
}

fn file<'a>(status: &'a Value, path: &str) -> &'a Value {
    status["files"].as_array().unwrap().iter().find(|f| f["path"] == path).unwrap_or(&Value::Null)
}

#[tokio::test]
async fn changes_are_staged_committed_discarded_and_stashed() {
    let home = tempfile::tempdir().unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path().join("repo");
    repo_at(&repo);
    let h = start(home.path()).await;
    let c = client(&h).await;
    let (pid, _) = project(&c, &repo).await;
    let scope = json!({ "project_id": pid });
    let with = |extra: Value| {
        let mut v = scope.clone();
        v.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        v
    };
    let status = || async { c.call("git.status", scope.clone()).await.unwrap() };

    // An edit and two new files, one with a space and one with an accent in its name.
    std::fs::write(repo.join("README.md"), "# demo\n\nline 2\nline three\n").unwrap();
    std::fs::write(repo.join("my notes.txt"), "one\ntwo\n").unwrap();
    std::fs::write(repo.join("café.txt"), "olé\n").unwrap();
    let s = status().await;
    assert_eq!((s["branch"].as_str(), s["files"].as_array().unwrap().len()), (Some("main"), 3), "{s}");
    assert_eq!(
        (file(&s, "README.md")["unstaged"].as_str(), file(&s, "README.md")["staged"].as_str()),
        (Some("M"), Some(""))
    );
    assert_eq!(file(&s, "my notes.txt")["unstaged"], "?");
    assert_eq!(file(&s, "café.txt")["unstaged"], "?");

    // The edit's diff has both sides' line numbers; a new file is shown whole.
    let d = c.call("git.diff", with(json!({ "kind": "worktree", "path": "README.md" }))).await.unwrap();
    let f = &d["files"][0];
    assert_eq!(
        (f["path"].as_str(), f["status"].as_str(), f["insertions"].as_u64(), f["deletions"].as_u64()),
        (Some("README.md"), Some("M"), Some(2), Some(1))
    );
    let lines = f["hunks"][0]["lines"].as_array().unwrap();
    assert!(lines.iter().any(|l| l["kind"] == "-" && l["text"] == "line two" && l["old"] == 3));
    assert!(lines.iter().any(|l| l["kind"] == "+" && l["text"] == "line three" && l["new"] == 4));
    let d = c.call("git.diff", with(json!({ "kind": "worktree", "path": "my notes.txt" }))).await.unwrap();
    assert_eq!(
        (d["files"][0]["status"].as_str(), d["files"][0]["insertions"].as_u64()),
        (Some("A"), Some(2))
    );
    // All unstaged edits at once: only what git tracks.
    let d = c.call("git.diff", with(json!({ "kind": "worktree" }))).await.unwrap();
    assert_eq!(d["files"].as_array().unwrap().len(), 1);

    // Stage two, look at the staged diff, take one back.
    c.call("git.stage", with(json!({ "paths": ["README.md", "my notes.txt"] }))).await.unwrap();
    let s = status().await;
    assert_eq!(
        (file(&s, "README.md")["staged"].as_str(), file(&s, "README.md")["unstaged"].as_str()),
        (Some("M"), Some(""))
    );
    assert_eq!(file(&s, "my notes.txt")["staged"], "A");
    let d = c.call("git.diff", with(json!({ "kind": "index" }))).await.unwrap();
    let mut names: Vec<&str> =
        d["files"].as_array().unwrap().iter().filter_map(|f| f["path"].as_str()).collect();
    names.sort_unstable();
    assert_eq!(names, ["README.md", "my notes.txt"]);
    c.call("git.unstage", with(json!({ "paths": ["my notes.txt"] }))).await.unwrap();
    assert_eq!(file(&status().await, "my notes.txt")["unstaged"], "?");

    // Commit what is staged; the new commit is on top of the history.
    let id =
        c.call("git.commit", with(json!({ "message": "Update the readme\n\nWith a body." }))).await.unwrap();
    assert_eq!(id.as_str().unwrap(), git(&repo, &["rev-parse", "HEAD"]));
    let log = c.call("git.log", scope.clone()).await.unwrap();
    assert_eq!(
        (log["commits"][0]["subject"].as_str(), log["commits"][0]["id"].as_str()),
        (Some("Update the readme"), id.as_str())
    );
    assert_eq!(
        log["commits"][0]["refs"][0],
        json!({ "name": "main", "kind": "head", "worker_id": null, "worktree": false })
    );
    assert!(file(&status().await, "README.md").is_null());
    // Nothing staged, or no message: refused in git's words.
    assert!(c.call("git.commit", with(json!({ "message": "again" }))).await.is_err());
    assert!(c.call("git.commit", with(json!({ "message": "  " }))).await.is_err());

    // Discard: a tracked file goes back, a new file is deleted, nothing outside the repo is touched.
    std::fs::write(repo.join("src/app.rs"), "broken\n").unwrap();
    c.call("git.discard", with(json!({ "paths": ["src/app.rs", "café.txt"] }))).await.unwrap();
    assert_eq!(std::fs::read_to_string(repo.join("src/app.rs")).unwrap(), "fn main() {\n    old();\n}\n");
    assert!(!repo.join("café.txt").exists());
    std::fs::write(tmp.path().join("outside.txt"), "keep").unwrap();
    for bad in ["../outside.txt", "/etc/hosts", ""] {
        assert!(c.call("git.discard", with(json!({ "paths": [bad] }))).await.is_err(), "{bad}");
        assert!(c.call("git.stage", with(json!({ "paths": [bad] }))).await.is_err(), "{bad}");
    }
    assert!(tmp.path().join("outside.txt").exists());

    // Stash takes edits and new files; pop brings them back.
    std::fs::write(repo.join("README.md"), "# demo\n\nstashed\n").unwrap();
    c.call("git.stash.push", with(json!({ "message": "wip on the readme" }))).await.unwrap();
    let s = status().await;
    assert_eq!((s["files"].as_array().unwrap().len(), s["stashes"].as_u64()), (0, Some(1)), "{s}");
    let stashes = c.call("git.stashes", scope.clone()).await.unwrap();
    assert_eq!(stashes[0]["index"], 0);
    assert!(stashes[0]["message"].as_str().unwrap().contains("wip on the readme"));
    c.call("git.stash.pop", scope.clone()).await.unwrap();
    let s = status().await;
    assert_eq!((s["files"].as_array().unwrap().len(), s["stashes"].as_u64()), (2, Some(0)), "{s}");
    assert!(c.call("git.stash.pop", scope.clone()).await.is_err());

    // Branches: make one from here (edits come along), switch back, refuse bad names.
    c.call("git.branch.create", with(json!({ "name": "feature/x" }))).await.unwrap();
    assert_eq!(status().await["branch"], "feature/x");
    let refs = c.call("git.refs", scope.clone()).await.unwrap();
    assert_eq!(refs["head"], "feature/x");
    let names: Vec<(&str, bool)> = refs["branches"]
        .as_array()
        .unwrap()
        .iter()
        .map(|b| (b["name"].as_str().unwrap(), b["current"].as_bool().unwrap()))
        .collect();
    assert_eq!(names, [("feature/x", true), ("main", false)]);
    c.call("git.branch.switch", with(json!({ "name": "main" }))).await.unwrap();
    assert_eq!(status().await["branch"], "main");
    for bad in ["two words", "-x", "nope..x"] {
        assert!(c.call("git.branch.create", with(json!({ "name": bad }))).await.is_err(), "{bad}");
    }
    assert!(c.call("git.branch.switch", with(json!({ "name": "nope" }))).await.is_err());

    // A staged rename is one file with both names.
    c.call("git.discard", with(json!({ "paths": ["README.md", "my notes.txt"] }))).await.unwrap();
    git(&repo, &["mv", "src/app.rs", "src/main app.rs"]);
    let s = status().await;
    let renamed = file(&s, "src/main app.rs");
    assert_eq!(
        (renamed["staged"].as_str(), renamed["orig_path"].as_str()),
        (Some("R"), Some("src/app.rs")),
        "{s}"
    );
    let d = c.call("git.diff", with(json!({ "kind": "index", "path": "src/main app.rs" }))).await.unwrap();
    assert_eq!(
        (d["files"][0]["status"].as_str(), d["files"][0]["old_path"].as_str()),
        (Some("R"), Some("src/app.rs")),
        "{d}"
    );

    // A project that is not there, and a worker of no project.
    assert!(c.call("git.status", json!({ "project_id": "proj_nope" })).await.is_err());
    assert!(c.call("git.status", with(json!({ "worker_id": "w_nope" }))).await.is_err());
    h.stop().await;
}

#[tokio::test]
async fn history_is_a_graph_with_labels_diffs_and_worker_worktrees() {
    let home = tempfile::tempdir().unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path().join("repo");
    repo_at(&repo);
    // first - c2 ------- merge (main, v1.0)
    //      \- f1 (feature) -/          and "side" checked out in a second worktree.
    git(&repo, &["switch", "-q", "-c", "feature"]);
    std::fs::write(repo.join("feature.txt"), "feature\nwork\n").unwrap();
    let f1 = commit_at(&repo, "Add the feature", 10);
    git(&repo, &["switch", "-q", "main"]);
    std::fs::write(repo.join("README.md"), "# demo\n\nline two\nmain moved\n").unwrap();
    let c2 = commit_at(&repo, "Main moves on", 20);
    assert!(
        git_try(
            &repo,
            &["merge", "-q", "--no-ff", "-m", "Merge the feature\n\nIt adds feature.txt.", "feature"],
            30
        )
        .0
    );
    let merge = git(&repo, &["rev-parse", "HEAD"]);
    git(&repo, &["tag", "v1.0"]);
    let side = tmp.path().join("side");
    git(&repo, &["worktree", "add", "-q", "-b", "side", side.to_str().unwrap(), &f1]);

    let h = start(home.path()).await;
    let c = client(&h).await;
    let (pid, bot) = project(&c, &repo).await;
    let scope = json!({ "project_id": pid });
    let with = |extra: Value| {
        let mut v = scope.clone();
        v.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        v
    };

    let log = c.call("git.log", scope.clone()).await.unwrap();
    let rows = log["commits"].as_array().unwrap();
    let subjects: Vec<&str> = rows.iter().filter_map(|r| r["subject"].as_str()).collect();
    assert_eq!(subjects, ["Merge the feature", "Main moves on", "Add the feature", "first"]);
    assert_eq!((log["more"].as_bool(), log["total"].as_u64()), (Some(false), Some(4)));
    // The merge opens a second lane for the feature; it closes at "first".
    let lanes: Vec<u64> = rows.iter().filter_map(|r| r["lane"].as_u64()).collect();
    assert_eq!(lanes, [0, 0, 1, 0]);
    assert_eq!(rows[0]["outs"], json!([{ "lane": 0, "colour": 0 }, { "lane": 1, "colour": 1 }]));
    assert_eq!(rows[1]["pass"], json!([{ "lane": 1, "colour": 1 }]));
    assert_eq!(rows[2]["colour"], 1);
    assert_eq!(
        (rows[0]["parents"].as_array().unwrap().len(), rows[0]["short"].as_str().unwrap().len()),
        (2, 7)
    );
    assert_eq!(
        (rows[0]["author"].as_str(), rows[0]["time"].as_i64()),
        (Some("Test"), Some(1_800_000_030_000))
    );
    // Labels: the branch checked out, the tag, the feature branch, and "side" marked as living
    // in another worktree.
    let label =
        |row: &Value, name: &str| row["refs"].as_array().unwrap().iter().find(|r| r["name"] == name).cloned();
    assert_eq!(label(&rows[0], "main").unwrap()["kind"], "head");
    assert_eq!(label(&rows[0], "v1.0").unwrap()["kind"], "tag");
    assert_eq!(label(&rows[2], "feature").unwrap()["kind"], "branch");
    assert_eq!(label(&rows[2], "side").unwrap()["worktree"], true);

    // Pages are cut from one layout: the second page's rows are the same as in the full list.
    let one = c.call("git.log", with(json!({ "limit": 2 }))).await.unwrap();
    assert_eq!((one["commits"].as_array().unwrap().len(), one["more"].as_bool()), (2, Some(true)));
    let two = c.call("git.log", with(json!({ "limit": 2, "skip": 2 }))).await.unwrap();
    assert_eq!(
        (two["commits"].as_array().unwrap().as_slice(), two["more"].as_bool()),
        (&rows[2..], Some(false))
    );

    // Only the checked-out branch, seen from the "side" worktree's commit: the feature and first.
    git(&repo, &["switch", "-q", "--detach", &c2]);
    let current = c.call("git.log", with(json!({ "all": false }))).await.unwrap();
    assert_eq!(current["commits"].as_array().unwrap().len(), 2);
    assert_eq!(
        current["commits"][0]["refs"][0],
        json!({ "name": "HEAD", "kind": "head", "worker_id": null, "worktree": false })
    );
    git(&repo, &["switch", "-q", "main"]);

    // Search by words in the message, and by hash.
    let found = c.call("git.log", with(json!({ "search": "the FEATURE" }))).await.unwrap();
    let subjects: Vec<&str> =
        found["commits"].as_array().unwrap().iter().filter_map(|r| r["subject"].as_str()).collect();
    assert_eq!(subjects, ["Merge the feature", "Add the feature"]);
    assert!(found["commits"][0]["outs"].as_array().unwrap().is_empty());
    let found = c.call("git.log", with(json!({ "search": &c2[..8] }))).await.unwrap();
    assert_eq!(found["commits"][0]["id"].as_str(), Some(c2.as_str()));
    assert!(
        c.call("git.log", with(json!({ "search": "zzz-nothing" }))).await.unwrap()["commits"]
            .as_array()
            .unwrap()
            .is_empty()
    );

    // One commit: the merge is shown against its first parent, so it lists what the feature added.
    let shown = c.call("git.commit.show", with(json!({ "id": merge }))).await.unwrap();
    assert_eq!(
        (shown["commit"]["subject"].as_str(), shown["body"].as_str()),
        (Some("Merge the feature"), Some("It adds feature.txt."))
    );
    assert_eq!(
        shown["files"],
        json!([{ "path": "feature.txt", "old_path": null, "status": "A", "binary": false, "insertions": 2, "deletions": 0, "hunks": [] }])
    );
    let d = c.call("git.diff", with(json!({ "kind": "commit", "commit": c2 }))).await.unwrap();
    assert_eq!(
        (d["files"][0]["path"].as_str(), d["files"][0]["insertions"].as_u64(), d["truncated"].as_bool()),
        (Some("README.md"), Some(1), Some(false))
    );
    assert_eq!(d["files"][0]["hunks"][0]["lines"].as_array().unwrap().last().unwrap()["text"], "main moved");
    // The very first commit has a diff too (everything added).
    let first = rows[3]["id"].as_str().unwrap();
    let d = c.call("git.diff", with(json!({ "kind": "commit", "commit": first }))).await.unwrap();
    assert_eq!(d["files"].as_array().unwrap().len(), 3);
    // Between two commits, and only one file of it.
    let d = c.call("git.diff", with(json!({ "kind": "range", "from": first, "to": merge }))).await.unwrap();
    let mut names: Vec<&str> =
        d["files"].as_array().unwrap().iter().filter_map(|f| f["path"].as_str()).collect();
    names.sort_unstable();
    assert_eq!(names, ["README.md", "feature.txt"]);
    let d = c
        .call("git.diff", with(json!({ "kind": "range", "from": first, "to": merge, "path": "feature.txt" })))
        .await
        .unwrap();
    assert_eq!(d["files"].as_array().unwrap().len(), 1);
    for bad in [
        json!({ "kind": "commit", "commit": "--output=/tmp/x" }),
        json!({ "kind": "commit", "commit": "nope" }),
        json!({ "kind": "sideways" }),
    ] {
        assert!(c.call("git.diff", with(bad.clone())).await.is_err(), "{bad}");
    }

    // A file in conflict is marked, and its diff still reads.
    git(&repo, &["switch", "-q", "-c", "clash", &c2]);
    std::fs::write(repo.join("feature.txt"), "something else\n").unwrap();
    commit_at(&repo, "Clash", 40);
    assert!(!git_try(&repo, &["merge", "-q", "feature"], 50).0);
    let s = c.call("git.status", scope.clone()).await.unwrap();
    assert_eq!(file(&s, "feature.txt")["conflicted"], true, "{s}");
    let d = c.call("git.diff", with(json!({ "kind": "worktree", "path": "feature.txt" }))).await.unwrap();
    assert_eq!(d["files"][0]["path"], "feature.txt", "{d}");
    assert!(d["files"][0]["insertions"].as_u64().unwrap() > 0);
    git(&repo, &["merge", "--abort"]);
    git(&repo, &["switch", "-q", "main"]);

    // A worker's worktree has the same calls, scoped to it, and its branch carries the worker.
    let task = json!({ "name": "notes", "mode": "oneshot", "task": "add notes [[write:a.txt one]] [[commit:add notes]] [[write:c.txt three]]" });
    say(&c, bot["chat_id"].as_str().unwrap(), &format!("[[do:worker_start {task}]]")).await;
    let worker = eventually(|| async {
        let all = c.call("worker.list", json!({ "bot_id": bot["id"] })).await.unwrap();
        all.as_array().unwrap().iter().find(|w| w["status"] == "done").cloned()
    })
    .await;
    let mine = with(json!({ "worker_id": worker["id"] }));
    let s = c.call("git.status", mine.clone()).await.unwrap();
    assert_eq!(
        (s["branch"].as_str(), file(&s, "c.txt")["unstaged"].as_str()),
        (Some("bosun/notes"), Some("?")),
        "{s}"
    );
    let mut current = mine.clone();
    current["all"] = json!(false);
    let log = c.call("git.log", current).await.unwrap();
    assert_eq!(log["commits"][0]["subject"], "add notes");
    assert_eq!(
        log["commits"][0]["refs"][0],
        json!({ "name": "bosun/notes", "kind": "head", "worker_id": worker["id"], "worktree": false })
    );
    let log = c.call("git.log", scope.clone()).await.unwrap();
    let top = log["commits"].as_array().unwrap().iter().find(|r| r["subject"] == "add notes").unwrap();
    assert_eq!(
        top["refs"][0],
        json!({ "name": "bosun/notes", "kind": "branch", "worker_id": worker["id"], "worktree": true }),
        "{top}"
    );
    let refs = c.call("git.refs", scope.clone()).await.unwrap();
    let branch = refs["branches"].as_array().unwrap().iter().find(|b| b["name"] == "bosun/notes").unwrap();
    assert_eq!(branch["worker_id"], worker["id"]);
    assert_eq!(refs["tags"], json!([{ "name": "v1.0", "head": &merge[..7] }]));
    h.stop().await;
}

#[tokio::test]
async fn push_goes_to_a_bare_repo_and_outside_edits_are_noticed() {
    let home = tempfile::tempdir().unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let (repo, remote) = (tmp.path().join("repo"), tmp.path().join("remote.git"));
    repo_at(&repo);
    let h = start(home.path()).await;
    let c = client(&h).await;
    let (pid, _) = project(&c, &repo).await;
    let scope = json!({ "project_id": pid });
    let topic = format!("git:{}", pid.as_str().unwrap());

    // No remote: refused in plain words.
    let err = c.call("git.push", scope.clone()).await.unwrap_err().to_string();
    assert!(err.contains("no remote"), "{err}");

    // The "remote" is a bare repo in the temp folder. The first push sets where the branch goes.
    git(tmp.path(), &["init", "-q", "--bare", "-b", "main", remote.to_str().unwrap()]);
    git(&repo, &["remote", "add", "origin", remote.to_str().unwrap()]);
    assert_eq!(c.call("git.push", scope.clone()).await.unwrap(), "main");
    assert_eq!(git(&remote, &["rev-parse", "main"]), git(&repo, &["rev-parse", "HEAD"]));
    let s = c.call("git.status", scope.clone()).await.unwrap();
    assert_eq!((s["upstream"].as_str(), s["ahead"].as_u64()), (Some("origin/main"), Some(0)));

    // Commit through the daemon: one ahead; push again: level.
    std::fs::write(repo.join("more.txt"), "more\n").unwrap();
    let mut paths = scope.clone();
    paths["paths"] = json!(["more.txt"]);
    c.call("git.stage", paths).await.unwrap();
    let mut msg = scope.clone();
    msg["message"] = json!("More");
    c.call("git.commit", msg).await.unwrap();
    assert_eq!(c.call("git.status", scope.clone()).await.unwrap()["ahead"], 1);
    let log = c.call("git.log", scope.clone()).await.unwrap();
    assert_eq!(log["commits"][1]["refs"][0]["name"], "origin/main");
    c.call("git.push", scope.clone()).await.unwrap();
    assert_eq!(c.call("git.status", scope.clone()).await.unwrap()["ahead"], 0);
    assert_eq!(git(&remote, &["rev-parse", "main"]), git(&repo, &["rev-parse", "HEAD"]));

    // Live: a file edited outside the app, and a commit made outside it, each send a signal.
    tokio::time::sleep(std::time::Duration::from_millis(400)).await;
    let fresh = client(&h).await;
    std::fs::write(repo.join("outside.txt"), "typed in an editor\n").unwrap();
    assert!(wait_changed(&fresh, &topic).await, "an edited file is noticed");
    tokio::time::sleep(std::time::Duration::from_millis(400)).await;
    let fresh = client(&h).await;
    commit_at(&repo, "Made in a terminal", 60);
    assert!(wait_changed(&fresh, &topic).await, "a commit made outside is noticed");
    let log = c.call("git.log", scope.clone()).await.unwrap();
    assert_eq!(log["commits"][0]["subject"], "Made in a terminal");

    // Build output and git's own objects do not: nothing arrives.
    tokio::time::sleep(std::time::Duration::from_millis(400)).await;
    let fresh = client(&h).await;
    std::fs::create_dir_all(repo.join("target/debug")).unwrap();
    std::fs::write(repo.join("target/debug/app"), "binary").unwrap();
    std::fs::create_dir_all(repo.join("node_modules/x")).unwrap();
    std::fs::write(repo.join("node_modules/x/index.js"), "x").unwrap();
    let heard = fresh
        .wait_note(std::time::Duration::from_millis(1500), |m, p| {
            m == "changed" && p["topic"] == topic.as_str()
        })
        .await;
    assert!(heard.is_none(), "{heard:?}");

    // A removed project is no longer watched.
    c.call("project.remove", json!({ "id": pid })).await.unwrap();
    let fresh = client(&h).await;
    std::fs::write(repo.join("later.txt"), "later\n").unwrap();
    let heard = fresh
        .wait_note(std::time::Duration::from_millis(1200), |m, p| {
            m == "changed" && p["topic"] == topic.as_str()
        })
        .await;
    assert!(heard.is_none(), "{heard:?}");
    h.stop().await;
}

/// Fetch, pull (merged in, or rebased), merge and rebase a branch, and a stop on conflicts that
/// is settled and gone on with, or given up. The "remote" is a bare repo in the temp folder and
/// "someone else" is a second clone of it.
#[tokio::test]
async fn fetch_pull_merge_rebase_and_conflicts_settled_or_given_up() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("home");
    let repo = tmp.path().join("repo");
    let remote = tmp.path().join("remote.git");
    let other = tmp.path().join("other");
    repo_at(&repo);
    let h = start(&home).await;
    let c = client(&h).await;
    let (pid, _) = project(&c, &repo).await;
    let scope = json!({ "project_id": pid });
    let with = |extra: Value| {
        let mut v = scope.clone();
        v.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        v
    };
    let words = |e: bosun_cli::ClientError| e.to_string();

    // No remote yet: fetch and pull say so in plain words.
    assert!(words(c.call("git.fetch", scope.clone()).await.unwrap_err()).contains("no remote"));
    assert!(words(c.call("git.pull", scope.clone()).await.unwrap_err()).contains("follows no remote branch"));

    git(tmp.path(), &["init", "-q", "--bare", "-b", "main", remote.to_str().unwrap()]);
    git(&repo, &["remote", "add", "origin", remote.to_str().unwrap()]);
    c.call("git.push", scope.clone()).await.unwrap();
    git(tmp.path(), &["clone", "-q", remote.to_str().unwrap(), other.to_str().unwrap()]);
    for (k, v) in
        [("user.name", "Other"), ("user.email", "other@example.invalid"), ("commit.gpgsign", "false")]
    {
        git(&other, &["config", k, v]);
    }
    let theirs = |file: &str, text: &str, message: &str, at: i64| {
        std::fs::write(other.join(file), text).unwrap();
        commit_at(&other, message, at);
        git(&other, &["push", "-q"]);
    };

    // Someone pushes. Nothing here knows until a fetch; then the branch is one behind.
    theirs("NOTES.md", "notes\n", "add notes", 10);
    assert_eq!(c.call("git.status", scope.clone()).await.unwrap()["behind"], 0);
    c.call("git.fetch", scope.clone()).await.unwrap();
    assert_eq!(c.call("git.status", scope.clone()).await.unwrap()["behind"], 1);
    let out = c.call("git.pull", scope.clone()).await.unwrap();
    assert_eq!((out["state"].as_str(), out["commits"].as_u64()), (Some("done"), Some(1)), "{out}");
    assert!(repo.join("NOTES.md").exists());
    assert_eq!(c.call("git.pull", scope.clone()).await.unwrap()["state"], "nothing");
    let no = words(c.call("git.pull", with(json!({ "mode": "squash" }))).await.unwrap_err());
    assert!(no.contains("mode is"), "{no}");

    // Both sides change the same line. A pull with rebase stops; the status says where.
    theirs("README.md", "# demo\n\nline two, theirs\n", "theirs on line two", 20);
    std::fs::write(repo.join("README.md"), "# demo\n\nline two, mine\n").unwrap();
    commit_at(&repo, "mine on line two", 21);
    let out = c.call("git.pull", with(json!({ "mode": "rebase" }))).await.unwrap();
    assert_eq!((out["state"].as_str(), out["conflicts"].as_u64()), (Some("conflicts"), Some(1)), "{out}");
    let st = c.call("git.status", scope.clone()).await.unwrap();
    assert_eq!(st["op"]["kind"], "rebase", "{st}");
    assert_eq!(st["op"]["with"], "origin/main", "{st}");
    assert_eq!(st["branch"], "main", "{st}");
    assert_eq!((st["op"]["step"].as_u64(), st["op"]["steps"].as_u64()), (Some(1), Some(1)), "{st}");
    assert_eq!(file(&st, "README.md")["conflicted"], true);
    // Nothing else starts meanwhile, and it does not go on with a conflict left.
    let no = words(c.call("git.merge", with(json!({ "name": "main" }))).await.unwrap_err());
    assert!(no.contains("a rebase is under way"), "{no}");
    let no = words(c.call("git.op.continue", scope.clone()).await.unwrap_err());
    assert!(no.contains("1 file is still in conflict"), "{no}");
    // In a rebase "theirs" is the commit being put on top: this branch's own.
    let no = words(
        c.call("git.resolve", with(json!({ "paths": ["README.md"], "side": "left" }))).await.unwrap_err(),
    );
    assert!(no.contains("side is"), "{no}");
    let no = words(
        c.call("git.resolve", with(json!({ "paths": ["NOTES.md"], "side": "ours" }))).await.unwrap_err(),
    );
    assert!(no.contains("not in conflict"), "{no}");
    c.call("git.resolve", with(json!({ "paths": ["README.md"], "side": "theirs" }))).await.unwrap();
    assert_eq!(c.call("git.status", scope.clone()).await.unwrap()["op"]["conflicts"], 0);
    let out = c.call("git.op.continue", scope.clone()).await.unwrap();
    assert_eq!(out["state"], "done", "{out}");
    let st = c.call("git.status", scope.clone()).await.unwrap();
    assert!(st["op"].is_null(), "{st}");
    assert_eq!((st["ahead"].as_u64(), st["behind"].as_u64()), (Some(1), Some(0)), "{st}");
    assert_eq!(std::fs::read_to_string(repo.join("README.md")).unwrap(), "# demo\n\nline two, mine\n");
    assert_eq!(git(&repo, &["log", "--format=%s", "-2"]), "mine on line two\ntheirs on line two");

    // A branch that changes the same line as main: merging it stops.
    git(&repo, &["switch", "-q", "-c", "feature"]);
    std::fs::write(repo.join("src/app.rs"), "fn main() {\n    feature();\n}\n").unwrap();
    std::fs::write(repo.join("src/extra.rs"), "pub fn extra() {}\n").unwrap();
    commit_at(&repo, "feature work", 30);
    git(&repo, &["switch", "-q", "main"]);
    std::fs::write(repo.join("src/app.rs"), "fn main() {\n    newer();\n}\n").unwrap();
    let main_tip = commit_at(&repo, "main work", 31);
    assert!(
        words(c.call("git.merge", with(json!({ "name": "nope" }))).await.unwrap_err()).contains("branch")
    );
    let out = c.call("git.merge", with(json!({ "name": "feature" }))).await.unwrap();
    assert_eq!(out["state"], "conflicts", "{out}");
    let st = c.call("git.status", scope.clone()).await.unwrap();
    assert_eq!(
        (st["op"]["kind"].as_str(), st["op"]["with"].as_str()),
        (Some("merge"), Some("feature")),
        "{st}"
    );
    // The diff of a file in conflict opens (against our side).
    let diff = c.call("git.diff", with(json!({ "kind": "worktree", "path": "src/app.rs" }))).await.unwrap();
    assert_eq!(diff["files"].as_array().unwrap().len(), 1, "{diff}");
    // Given up: the branch is where it was, with nothing left over.
    c.call("git.op.abort", scope.clone()).await.unwrap();
    let st = c.call("git.status", scope.clone()).await.unwrap();
    assert!(st["op"].is_null() && st["files"].as_array().unwrap().is_empty(), "{st}");
    assert_eq!(git(&repo, &["rev-parse", "HEAD"]), main_tip);
    assert!(words(c.call("git.op.abort", scope.clone()).await.unwrap_err()).contains("nothing is under way"));

    // Again, settled by hand this time: the file is edited, marked, and the merge is finished.
    c.call("git.merge", with(json!({ "name": "feature" }))).await.unwrap();
    std::fs::write(repo.join("src/app.rs"), "fn main() {\n    newer();\n    feature();\n}\n").unwrap();
    c.call("git.resolve", with(json!({ "paths": ["src/app.rs"] }))).await.unwrap();
    let out = c.call("git.op.continue", scope.clone()).await.unwrap();
    assert_eq!(out["state"], "done", "{out}");
    assert_eq!(git(&repo, &["log", "-1", "--format=%p"]).split(' ').count(), 2, "a merge commit");
    assert!(repo.join("src/extra.rs").exists());
    assert_eq!(c.call("git.merge", with(json!({ "name": "feature" }))).await.unwrap()["state"], "nothing");

    // One side deleted the file, the other changed it: taking the deleting side removes it.
    git(&repo, &["switch", "-q", "-c", "tidy"]);
    std::fs::remove_file(repo.join("src/extra.rs")).unwrap();
    commit_at(&repo, "drop extra", 40);
    git(&repo, &["switch", "-q", "main"]);
    std::fs::write(repo.join("src/extra.rs"), "pub fn extra() { more() }\n").unwrap();
    commit_at(&repo, "more in extra", 41);
    assert_eq!(c.call("git.merge", with(json!({ "name": "tidy" }))).await.unwrap()["state"], "conflicts");
    c.call("git.resolve", with(json!({ "paths": ["src/extra.rs"], "side": "theirs" }))).await.unwrap();
    assert_eq!(c.call("git.op.continue", scope.clone()).await.unwrap()["state"], "done");
    assert!(!repo.join("src/extra.rs").exists());

    // Rebase onto a branch, with an edit not committed yet: it is kept through it.
    git(&repo, &["switch", "-q", "-c", "topic", "HEAD~1"]);
    std::fs::write(repo.join("topic.txt"), "topic\n").unwrap();
    commit_at(&repo, "topic work", 50);
    std::fs::write(repo.join("NOTES.md"), "notes, being edited\n").unwrap();
    let out = c.call("git.rebase", with(json!({ "name": "main" }))).await.unwrap();
    // It now sits on two more commits: the merge and what it brought in.
    assert_eq!((out["state"].as_str(), out["commits"].as_u64()), (Some("done"), Some(2)), "{out}");
    assert_eq!(git(&repo, &["log", "--format=%s", "-1"]), "topic work");
    assert_eq!(git(&repo, &["merge-base", "main", "HEAD"]), git(&repo, &["rev-parse", "main"]));
    assert_eq!(std::fs::read_to_string(repo.join("NOTES.md")).unwrap(), "notes, being edited\n");
    assert_eq!(c.call("git.rebase", with(json!({ "name": "main" }))).await.unwrap()["state"], "nothing");
    // A remote's branch works too, by its full name.
    assert_eq!(
        c.call("git.merge", with(json!({ "name": "origin/main" }))).await.unwrap()["state"],
        "nothing"
    );
    h.stop().await;
}
