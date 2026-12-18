//! M10 checks: data from before M10 is migrated to one manager per project; `project.add` makes a
//! project and its manager together; a second project bot is refused every way; project settings
//! reach new worktrees; removing a project never touches its files and keeps the manager's memory.

mod common;

use std::path::Path;
use std::process::Command;

use common::*;
use serde_json::{Value, json};

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git").arg("-C").arg(dir).args(args).output().expect("git runs");
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

fn make_repo(dir: &Path) {
    git(dir, &["init", "-q", "-b", "trunk"]);
    std::fs::write(dir.join("README.md"), "# demo\n").unwrap();
    std::fs::write(dir.join(".gitignore"), ".env.local\nsetup-ran\n").unwrap();
    git(dir, &["add", "-A"]);
    git(
        dir,
        &["-c", "user.name=Test", "-c", "user.email=test@example.invalid", "commit", "-q", "-m", "first"],
    );
}

fn err(r: Result<Value, bosun_cli::ClientError>) -> String {
    r.expect_err("the call is refused").message
}

#[tokio::test]
async fn data_from_before_m10_gets_one_manager_per_project() {
    let (home, shared, lonely) =
        (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (shared, lonely) = (shared.path().canonicalize().unwrap(), lonely.path().canonicalize().unwrap());
    make_repo(&shared);
    make_repo(&lonely);
    std::fs::create_dir_all(shared.join(".bosun/memory")).unwrap();
    std::fs::write(shared.join(".bosun/memory/second.md"), "second remembers this\n").unwrap();

    // A database as M9 left it: two bots on one project, a project with no bot, a group bot and a
    // "project" bot that never had a project.
    {
        let db = rusqlite::Connection::open(home.path().join("bosun.db")).unwrap();
        for sql in [
            include_str!("../migrations/001_init.sql"),
            include_str!("../migrations/002_agents.sql"),
            include_str!("../migrations/003_workers.sql"),
            include_str!("../migrations/004_vault.sql"),
        ] {
            db.execute_batch(sql).unwrap();
        }
        db.execute_batch("PRAGMA user_version = 4").unwrap();
        let project = |id: &str, path: &Path, at: i64| {
            db.execute(
                "INSERT INTO projects (id, name, path, created_at) VALUES (?1, ?1, ?2, ?3)",
                rusqlite::params![id, path.to_string_lossy(), at],
            )
            .unwrap();
        };
        project("proj_shared", &shared, 1);
        project("proj_lonely", &lonely, 2);
        let bot = |id: &str, kind: &str, project: Option<&str>, at: i64| {
            db.execute(
                "INSERT INTO chats (id, kind, title, created_at) VALUES ('chat_' || ?1, 'bot', ?1, ?2)",
                rusqlite::params![id, at],
            )
            .unwrap();
            db.execute(
                "INSERT INTO bots (id, kind, name, colour, harness, project_id, chat_id, created_at)
                 VALUES (?1, ?2, ?1, '#ff9d5c', 'fake', ?3, 'chat_' || ?1, ?4)",
                rusqlite::params![id, kind, project, at],
            )
            .unwrap();
        };
        bot("first", "project", Some("proj_shared"), 10);
        bot("second", "project", Some("proj_shared"), 20);
        bot("grouper", "group-member", None, 30);
        bot("loose", "project", None, 40);
        db.execute("INSERT INTO kv (key, value) VALUES ('fence_open:first', '1')", []).unwrap();
    }

    let h = start(home.path()).await;
    let c = client(&h).await;
    let bots = c.call("bot.list", Value::Null).await.unwrap();
    let by = |name: &str| bots.as_array().unwrap().iter().find(|b| b["name"] == name).cloned().unwrap();
    // The oldest bot stays as the manager; the other becomes a personal bot and keeps its memory.
    assert_eq!(
        (by("first")["kind"].clone(), by("first")["project_id"].clone()),
        (json!("project"), json!("proj_shared"))
    );
    assert_eq!(
        (by("second")["kind"].clone(), by("second")["project_id"].clone()),
        (json!("personal"), Value::Null)
    );
    let memory = c.call("memory.read", json!({ "bot_id": "second" })).await.unwrap();
    assert_eq!(memory, "second remembers this\n");
    assert_eq!(by("grouper")["kind"], "personal");
    assert_eq!(by("loose")["kind"], "personal");
    // The project nobody looked after gets a manager named after it.
    let made = by("proj_lonely");
    assert_eq!((made["kind"].clone(), made["project_id"].clone()), (json!("project"), json!("proj_lonely")));
    assert_eq!(bots.as_array().unwrap().len(), 5);

    let projects = c.call("project.list", Value::Null).await.unwrap();
    let shared_p = projects.as_array().unwrap().iter().find(|p| p["id"] == "proj_shared").unwrap();
    assert_eq!(shared_p["fence"], false, "the first agent's open fence moved to the project");
    assert_eq!(shared_p["colour"], "#ff9d5c");
    assert_eq!(shared_p["default_branch"], "trunk");
    assert_eq!(projects[1]["fence"], true);
    drop(c);
    h.stop().await;

    // A second start changes nothing, and the database itself refuses a second bot on a project.
    let h = start(home.path()).await;
    let c = client(&h).await;
    assert_eq!(c.call("bot.list", Value::Null).await.unwrap().as_array().unwrap().len(), 5);
    drop(c);
    h.stop().await;
    let db = rusqlite::Connection::open(home.path().join("bosun.db")).unwrap();
    let second = db.execute("UPDATE bots SET project_id = 'proj_shared' WHERE id = 'second'", []);
    assert!(second.unwrap_err().to_string().contains("UNIQUE"), "one agent per project");
}

#[tokio::test]
async fn a_project_is_added_with_exactly_one_manager() {
    let (home, repo, plain) =
        (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let repo = repo.path().canonicalize().unwrap();
    make_repo(&repo);
    let h = start(home.path()).await;
    let c = client(&h).await;

    let check = c.call("project.check", json!({ "path": repo })).await.unwrap();
    assert_eq!(
        (check["exists"].clone(), check["is_git"].clone(), check["taken"].clone()),
        (json!(true), json!(true), json!(false))
    );
    assert_eq!(check["default_branch"], "trunk");
    assert_eq!(c.call("project.check", json!({ "path": "/no/such/folder" })).await.unwrap()["exists"], false);

    let added = c
        .call("project.add", json!({ "path": repo, "name": "Harbor", "colour": "#3d8bff", "icon": "anchor" }))
        .await
        .unwrap();
    let (project, pm) = (&added["project"], &added["bot"]);
    assert_eq!((project["name"].clone(), project["icon"].clone()), (json!("Harbor"), json!("anchor")));
    assert_eq!(project["default_branch"], "trunk");
    assert_eq!(project["fence"], true);
    assert_eq!((pm["kind"].clone(), pm["name"].clone()), (json!("project"), json!("Harbor")));
    assert_eq!(pm["project_id"], project["id"]);
    assert_eq!(pm["colour"], "#3d8bff");
    assert!(pm["instructions"].as_str().unwrap().contains("project manager"));
    // The manager says hello without being asked.
    let chat = pm["chat_id"].as_str().unwrap();
    eventually(|| async {
        let all = c.call("chat.messages", json!({ "chat_id": chat })).await.unwrap();
        all.to_string().contains("I'm the project manager for Harbor").then_some(())
    })
    .await;
    let bots = c.call("bot.list", Value::Null).await.unwrap();
    assert_eq!(bots.as_array().unwrap().len(), 1, "exactly one agent came with the project");
    assert_eq!(c.call("project.get", json!({ "id": project["id"] })).await.unwrap()["path"], project["path"]);
    assert!(c.call("project.check", json!({ "path": repo })).await.unwrap()["taken"].as_bool().unwrap());

    // The same folder twice is refused, and nothing half-made is left behind.
    assert!(err(c.call("project.add", json!({ "path": repo })).await).contains("a project already"));
    assert_eq!(c.call("bot.list", Value::Null).await.unwrap().as_array().unwrap().len(), 1);

    // No second project bot, whichever way it is tried.
    let refused =
        err(c.call("bot.create", json!({ "name": "Two", "colour": "#44e3ff", "kind": "project" })).await);
    assert!(refused.contains("made with its project"), "{refused}");
    let refused = err(c
        .call(
            "bot.create",
            json!({ "name": "Two", "colour": "#44e3ff", "kind": "personal", "project_id": project["id"] }),
        )
        .await);
    assert!(refused.contains("made with its project"), "{refused}");
    let helper = make_bot(&c, "Helper").await;
    assert_eq!((helper["kind"].clone(), helper["project_id"].clone()), (json!("personal"), Value::Null));
    let refused = err(c.call("bot.update", json!({ "id": helper["id"], "project_id": project["id"] })).await);
    assert!(refused.contains("add a project instead"), "{refused}");
    // The manager cannot be moved out or deleted on its own.
    let refused = err(c.call("bot.update", json!({ "id": pm["id"], "project_id": "" })).await);
    assert!(refused.contains("stays with its project"), "{refused}");
    let refused = err(c.call("bot.delete", json!({ "id": pm["id"] })).await);
    assert!(refused.contains("delete the project"), "{refused}");
    // Other changes to the manager still work.
    let renamed = c.call("bot.update", json!({ "id": pm["id"], "name": "Harbor PM" })).await.unwrap();
    assert_eq!(
        (renamed["name"].clone(), renamed["project_id"].clone()),
        (json!("Harbor PM"), project["id"].clone())
    );

    // A folder that is not a git repo is refused until the owner asks for `git init`.
    let plain = plain.path().canonicalize().unwrap();
    let check = c.call("project.check", json!({ "path": plain })).await.unwrap();
    assert_eq!((check["exists"].clone(), check["is_git"].clone()), (json!(true), json!(false)));
    let refused = err(c.call("project.add", json!({ "path": plain, "hello": false })).await);
    assert!(refused.contains("not a git repo"), "{refused}");
    assert!(!plain.join(".git").exists());
    let added =
        c.call("project.add", json!({ "path": plain, "init_git": true, "hello": false })).await.unwrap();
    assert!(plain.join(".git").exists());
    assert_eq!(added["bot"]["name"], added["project"]["name"], "the manager is named after the project");
    assert_eq!(c.call("project.list", Value::Null).await.unwrap().as_array().unwrap().len(), 2);
    h.stop().await;
}

#[tokio::test]
async fn project_settings_reach_new_worktrees() {
    let (home, repo, trees) =
        (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (repo, trees) = (repo.path().canonicalize().unwrap(), trees.path().canonicalize().unwrap());
    make_repo(&repo);
    std::fs::write(repo.join(".env.local"), "KEY=fake-value\n").unwrap();
    let h = start(home.path()).await;
    let c = client(&h).await;
    let added = c.call("project.add", json!({ "path": repo, "name": "Dock", "hello": false })).await.unwrap();
    let (id, pm) = (added["project"]["id"].clone(), added["bot"].clone());
    let chat = pm["chat_id"].as_str().unwrap();

    let saved = c
        .call(
            "project.update",
            json!({
                "id": id, "name": "Dockyard", "colour": "#ff9d5c", "icon": "ship", "default_branch": "release",
                "worktree_root": trees, "setup_script": "echo ready > setup-ran",
                "run_commands": [{ "name": "Dev server", "command": "pnpm dev" }, { "name": "", "command": "  " }],
                "env_files": [".env.local"],
            }),
        )
        .await
        .unwrap();
    assert_eq!(saved["name"], "Dockyard");
    assert_eq!(saved["default_branch"], "release");
    assert_eq!(saved["run_commands"], json!([{ "name": "Dev server", "command": "pnpm dev" }]));
    assert_eq!(saved["env_files"], json!([".env.local"]));
    assert_eq!(c.call("project.get", json!({ "id": id })).await.unwrap(), saved);
    // Files to copy stay inside the project; the worktree folder is a full path.
    let refused = err(c.call("project.update", json!({ "id": id, "env_files": ["../secrets"] })).await);
    assert!(refused.contains("inside the project"), "{refused}");
    let refused = err(c.call("project.update", json!({ "id": id, "worktree_root": "somewhere" })).await);
    assert!(refused.contains("full path"), "{refused}");

    let task = json!({ "name": "fix", "task": "do it", "mode": "oneshot" });
    say(&c, chat, &format!("[[do:worker_start {task}]]")).await;
    let worker = eventually(|| async {
        let all = c.call("worker.list", json!({ "bot_id": pm["id"] })).await.unwrap();
        all.as_array().unwrap().iter().find(|w| w["status"] == "done").cloned()
    })
    .await;
    let tree = trees.join("fix");
    assert_eq!(worker["worktree"], tree.to_string_lossy().as_ref());
    assert_eq!(std::fs::read_to_string(tree.join(".env.local")).unwrap(), "KEY=fake-value\n");
    assert_eq!(std::fs::read_to_string(tree.join("setup-ran")).unwrap(), "ready\n");

    // (The manager answers the worker's report first.)
    assert!(text_of(&wait_done(&c, chat).await).contains("Done: do it"));

    // A setup script that fails stops the worker before it starts and leaves no worktree behind.
    c.call("project.update", json!({ "id": id, "setup_script": "echo no good >&2; exit 3" })).await.unwrap();
    let task = json!({ "name": "broken", "task": "do it", "mode": "oneshot" });
    let reply = say(&c, chat, &format!("[[show:worker_start {task}]]")).await;
    assert!(text_of(&reply).contains("setup script failed: no good"), "{}", text_of(&reply));
    assert!(!trees.join("broken").exists());
    assert!(git(&repo, &["branch", "--list", "bosun/broken"]).is_empty());
    h.stop().await;
}

#[tokio::test]
async fn removing_a_project_keeps_its_files_and_its_managers_memory() {
    let (home, repo) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let repo = repo.path().canonicalize().unwrap();
    make_repo(&repo);
    let h = start(home.path()).await;
    let c = client(&h).await;
    let added = c.call("project.add", json!({ "path": repo, "name": "Pier", "hello": false })).await.unwrap();
    let (id, pm) = (added["project"]["id"].clone(), added["bot"].clone());
    let helper = make_bot(&c, "Helper").await;
    c.call("memory.write", json!({ "bot_id": pm["id"], "text": "ships on Fridays\n" })).await.unwrap();
    c.call("item.add", json!({ "bot_id": pm["id"], "title": "Review the plan", "status": "needs_you" }))
        .await
        .unwrap();
    let task = json!({ "name": "keep", "task": "do it", "mode": "oneshot" });
    say(&c, pm["chat_id"].as_str().unwrap(), &format!("[[do:worker_start {task}]]")).await;
    eventually(|| async {
        let all = c.call("worker.list", json!({ "bot_id": pm["id"] })).await.unwrap();
        all.as_array().unwrap().iter().any(|w| w["status"] == "done").then_some(())
    })
    .await;
    let before = git(&repo, &["rev-parse", "HEAD"]);

    c.call("project.remove", json!({ "id": id })).await.unwrap();
    assert!(c.call("project.list", Value::Null).await.unwrap().as_array().unwrap().is_empty());
    let bots = c.call("bot.list", Value::Null).await.unwrap();
    assert_eq!(bots.as_array().unwrap().len(), 1, "the manager went with its project");
    assert_eq!(bots[0]["id"], helper["id"]);
    assert!(c.call("item.list", json!({ "bot_id": pm["id"] })).await.unwrap().as_array().unwrap().is_empty());
    let left = c.call("chat.messages", json!({ "chat_id": pm["chat_id"] })).await;
    assert!(left.map(|m| m.as_array().unwrap().is_empty()).unwrap_or(true), "its chat went too");

    // Nothing in the folder was deleted: the repo, the worker's worktree and branch are all there.
    assert_eq!(std::fs::read_to_string(repo.join("README.md")).unwrap(), "# demo\n");
    assert_eq!(git(&repo, &["rev-parse", "HEAD"]), before);
    assert!(repo.join(".bosun/worktrees/keep").is_dir());
    assert!(!git(&repo, &["branch", "--list", "bosun/keep"]).is_empty());
    assert!(repo.join(".bosun/memory/pier.md").is_file());
    // The manager's memory was copied out first.
    let export: Vec<_> = std::fs::read_dir(repo.join(".bosun"))
        .unwrap()
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().to_string())
        .filter(|n| n.starts_with("pm-memory-") && n.ends_with(".md"))
        .collect();
    assert_eq!(export.len(), 1, "{export:?}");
    assert_eq!(export[0].len(), "pm-memory-2026-01-01.md".len());
    let text = std::fs::read_to_string(repo.join(".bosun").join(&export[0])).unwrap();
    assert!(text.contains("ships on Fridays") && text.contains("Pier"), "{text}");

    // The folder can be added again later.
    let again = c.call("project.add", json!({ "path": repo, "hello": false })).await.unwrap();
    assert_ne!(again["project"]["id"], id);
    h.stop().await;
}
