//! The Files mode's calls on a temp repo: a folder's entries with `.gitignore` held, reading
//! (text, binary, too large), writing (with a stale base refused), finding by name, the live
//! `files:<project>` signal, and every way a path could lead outside the project refused.

mod common;

use std::path::Path;
use std::process::Command;

use common::*;
use serde_json::{Value, json};

fn git(dir: &Path, args: &[&str]) {
    let ok = Command::new("git").arg("-C").arg(dir).args(args).status().expect("git runs").success();
    assert!(ok, "git {args:?}");
}

fn repo_at(dir: &Path) {
    std::fs::create_dir_all(dir.join("src/deep")).unwrap();
    git(dir, &["init", "-q", "-b", "main"]);
    git(dir, &["config", "user.name", "Test"]);
    git(dir, &["config", "user.email", "test@example.invalid"]);
    git(dir, &["config", "commit.gpgsign", "false"]);
    std::fs::write(dir.join("README.md"), "# demo\n").unwrap();
    std::fs::write(dir.join("src/app.ts"), "export const a = 1\n").unwrap();
    std::fs::write(dir.join("src/deep/util.rs"), "fn x() {}\n").unwrap();
    std::fs::write(dir.join(".gitignore"), "dist/\n*.log\n.bosun/\n").unwrap();
    git(dir, &["add", "-A"]);
    git(dir, &["commit", "-q", "-m", "first"]);
}

fn names(v: &Value) -> Vec<String> {
    v.as_array().unwrap().iter().map(|e| e["name"].as_str().unwrap().to_string()).collect()
}

#[tokio::test]
async fn files_are_listed_read_written_and_found() {
    let home = tempfile::tempdir().unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path().join("repo");
    repo_at(&repo);
    std::fs::create_dir_all(repo.join("dist")).unwrap();
    std::fs::write(repo.join("dist/out.js"), "built").unwrap();
    std::fs::write(repo.join("debug.log"), "noise").unwrap();
    std::fs::write(repo.join("NEW.md"), "new and untracked\n").unwrap();
    std::fs::write(repo.join("logo.png"), [0x89, b'P', b'N', b'G', 0, 0, 1, 2]).unwrap();
    std::fs::write(repo.join("big.txt"), "x".repeat(3 * 1024 * 1024)).unwrap();

    let h = start(home.path()).await;
    let c = client(&h).await;
    let added = c.call("project.add", json!({ "path": repo, "name": "Demo", "hello": false })).await.unwrap();
    let pid = added["project"]["id"].clone();
    let scope = |extra: Value| {
        let mut v = json!({ "project_id": pid });
        v.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        v
    };

    // The root: folders first, ignored files and folders left out, new files in.
    let root = c.call("file.tree", scope(json!({}))).await.unwrap();
    assert_eq!(names(&root), ["src", ".gitignore", "big.txt", "logo.png", "NEW.md", "README.md"]);
    assert_eq!(root[0]["dir"], json!(true));
    let src = c.call("file.tree", scope(json!({ "path": "src" }))).await.unwrap();
    assert_eq!(names(&src), ["deep", "app.ts"]);
    assert_eq!(src[1]["path"], json!("src/app.ts"));
    // The agent's id names the same folder.
    let by_bot =
        c.call("file.tree", json!({ "bot_id": added["bot"]["id"], "path": "src/deep" })).await.unwrap();
    assert_eq!(names(&by_bot), ["util.rs"]);

    // Reading: text, a binary file, one too large to edit.
    let app = c.call("file.read", scope(json!({ "path": "src/app.ts" }))).await.unwrap();
    assert_eq!(app["text"], json!("export const a = 1\n"));
    assert_eq!(app["binary"], json!(false));
    let png = c.call("file.read", scope(json!({ "path": "logo.png" }))).await.unwrap();
    assert_eq!((png["binary"].clone(), png["text"].clone()), (json!(true), json!("")));
    let big = c.call("file.read", scope(json!({ "path": "big.txt" }))).await.unwrap();
    assert_eq!((big["too_large"].clone(), big["text"].clone()), (json!(true), json!("")));

    // Writing: saved, the signal goes out, and a write from a stale version is refused.
    let topic = format!("files:{}", pid.as_str().unwrap());
    tokio::time::sleep(std::time::Duration::from_millis(400)).await;
    let fresh = client(&h).await;
    let saved = c
        .call(
            "file.write",
            scope(json!({ "path": "src/app.ts", "text": "export const a = 2\n", "base_hash": app["hash"] })),
        )
        .await
        .unwrap();
    assert!(wait_changed(&fresh, &topic).await, "files signal");
    assert_eq!(std::fs::read_to_string(repo.join("src/app.ts")).unwrap(), "export const a = 2\n");
    assert_ne!(saved["hash"], app["hash"]);
    let stale = c
        .call("file.write", scope(json!({ "path": "src/app.ts", "text": "x", "base_hash": app["hash"] })))
        .await;
    assert!(stale.is_err());
    // A new file in a folder that is there.
    c.call("file.write", scope(json!({ "path": "src/new.ts", "text": "hi" }))).await.unwrap();
    assert_eq!(std::fs::read_to_string(repo.join("src/new.ts")).unwrap(), "hi");

    // An edit made outside the app (a bot, a worker, another editor) is heard too.
    tokio::time::sleep(std::time::Duration::from_millis(400)).await;
    let fresh = client(&h).await;
    std::fs::write(repo.join("README.md"), "# changed by an agent\n").unwrap();
    assert!(wait_changed(&fresh, &topic).await, "files signal for an outside edit");

    // Finding by name, best first, ignored files left out.
    let found = c.call("file.find", scope(json!({ "query": "util" }))).await.unwrap();
    assert_eq!(found[0], json!("src/deep/util.rs"));
    let found = c.call("file.find", scope(json!({ "query": "out" }))).await.unwrap();
    assert!(!found.as_array().unwrap().iter().any(|f| f == "dist/out.js"), "{found}");
    h.stop().await;
}

#[tokio::test]
async fn paths_that_lead_outside_the_project_are_refused() {
    let home = tempfile::tempdir().unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path().join("repo");
    repo_at(&repo);
    let secret = tmp.path().join("secret.txt");
    std::fs::write(&secret, "not yours").unwrap();
    std::os::unix::fs::symlink(&secret, repo.join("link.txt")).unwrap();
    std::os::unix::fs::symlink(tmp.path(), repo.join("out")).unwrap();

    let h = start(home.path()).await;
    let c = client(&h).await;
    let added = c.call("project.add", json!({ "path": repo, "name": "Demo", "hello": false })).await.unwrap();
    let pid = added["project"]["id"].clone();

    for bad in [
        "../secret.txt",
        "src/../../secret.txt",
        secret.to_str().unwrap(),
        "/etc/passwd",
        "~/x",
        "link.txt",
        "out/secret.txt",
        ".git/config",
    ] {
        let read = c.call("file.read", json!({ "project_id": pid, "path": bad })).await;
        assert!(read.is_err(), "read {bad}");
        let write = c.call("file.write", json!({ "project_id": pid, "path": bad, "text": "x" })).await;
        assert!(write.is_err(), "write {bad}");
    }
    for bad in ["..", "out", ".git", "/tmp"] {
        assert!(c.call("file.tree", json!({ "project_id": pid, "path": bad })).await.is_err(), "tree {bad}");
    }
    // Nothing outside changed, and nothing was written through the links.
    assert_eq!(std::fs::read_to_string(&secret).unwrap(), "not yours");
    assert!(!tmp.path().join("secret.txt.bak").exists());
    // A bot that is not a project's has no files here.
    let pal = make_bot(&c, "Pal").await;
    assert!(c.call("file.tree", json!({ "bot_id": pal["id"] })).await.is_err());
    h.stop().await;
}
