//! M12 checks: `project.status` reads a project's branch, how far it is ahead of and behind its
//! upstream, its changed files, and its worktrees with what each worker's branch adds. All on
//! temp repos; the "remote" is a bare repo in a temp folder.

mod common;

use std::path::Path;
use std::process::Command;

use common::*;
use serde_json::json;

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

#[tokio::test]
async fn project_status_reads_branch_sync_changes_and_worktrees() {
    let home = tempfile::tempdir().unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let (repo, remote, other) =
        (tmp.path().join("repo"), tmp.path().join("remote.git"), tmp.path().join("other"));
    std::fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-q", "-b", "main"]);
    std::fs::write(repo.join("README.md"), "# demo\n").unwrap();
    std::fs::write(repo.join(".gitignore"), ".bosun/\n").unwrap();
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-q", "-m", "first"]);

    let h = start(home.path()).await;
    let c = client(&h).await;
    let added = c.call("project.add", json!({ "path": repo, "name": "Demo", "hello": false })).await.unwrap();
    let (pid, bot) = (added["project"]["id"].clone(), added["bot"].clone());
    let status = || async { c.call("project.status", json!({ "id": pid })).await.unwrap() };

    // No upstream yet: a branch, nothing ahead or behind, nothing changed.
    let s = status().await;
    assert_eq!((s["branch"].as_str(), s["upstream"].is_null()), (Some("main"), true));
    assert_eq!(
        (s["ahead"].as_u64(), s["behind"].as_u64(), s["changed"].as_u64()),
        (Some(0), Some(0), Some(0))
    );
    assert_eq!(s["worktrees"].as_array().unwrap().len(), 1);
    assert_eq!(s["worktrees"][0]["main"], true);

    // A bare "remote" in a temp folder; someone else pushes one commit, we make two.
    git(tmp.path(), &["init", "-q", "--bare", "-b", "main", remote.to_str().unwrap()]);
    git(&repo, &["remote", "add", "origin", remote.to_str().unwrap()]);
    git(&repo, &["push", "-q", "-u", "origin", "main"]);
    git(tmp.path(), &["clone", "-q", remote.to_str().unwrap(), other.to_str().unwrap()]);
    std::fs::write(other.join("theirs.txt"), "theirs\n").unwrap();
    git(&other, &["add", "-A"]);
    git(&other, &["commit", "-q", "-m", "theirs"]);
    git(&other, &["push", "-q"]);
    for n in ["one", "two"] {
        std::fs::write(repo.join(format!("{n}.txt")), n).unwrap();
        git(&repo, &["add", "-A"]);
        git(&repo, &["commit", "-q", "-m", n]);
    }
    git(&repo, &["fetch", "-q"]);
    // Uncommitted work: one edited file and one new file.
    std::fs::write(repo.join("README.md"), "# demo\nmore\n").unwrap();
    std::fs::write(repo.join("notes.txt"), "new\n").unwrap();
    let s = status().await;
    assert_eq!(s["upstream"], "origin/main");
    assert_eq!(
        (s["ahead"].as_u64(), s["behind"].as_u64(), s["changed"].as_u64()),
        (Some(2), Some(1), Some(2))
    );

    // A worker's worktree shows up with what its branch adds.
    let start = json!({ "name": "notes", "mode": "oneshot", "task": "add notes [[write:a.txt one]] [[write:b.txt two]] [[commit:add notes]] [[write:c.txt three]]" });
    say(&c, bot["chat_id"].as_str().unwrap(), &format!("[[do:worker_start {start}]]")).await;
    let worker = eventually(|| async {
        let all = c.call("worker.list", json!({ "bot_id": bot["id"] })).await.unwrap();
        all.as_array().unwrap().iter().find(|w| w["status"] == "done").cloned()
    })
    .await;
    let s = status().await;
    let trees = s["worktrees"].as_array().unwrap();
    assert_eq!(trees.len(), 2, "{s}");
    let wt = trees.iter().find(|t| t["main"] == false).unwrap();
    assert_eq!(wt["worker_id"], worker["id"]);
    assert_eq!(wt["branch"], "bosun/notes");
    // Two committed files of one line each; the third is new and uncommitted.
    assert_eq!(
        (wt["files"].as_u64(), wt["insertions"].as_u64(), wt["deletions"].as_u64()),
        (Some(2), Some(2), Some(0))
    );
    assert_eq!(wt["changed"], 1);
    assert_eq!(wt["head"].as_str().unwrap().len(), 7);

    assert!(c.call("project.status", json!({ "id": "prj_nope" })).await.is_err());
    h.stop().await;
}
