//! Isolation: a bot set to Sandboxed runs its agent inside an OS sandbox. It keeps its own
//! folder, loses Bosun's other data, the daemon's secrets in the environment and any network
//! but its gate, and gets them back when set to Host again. Levels this machine cannot run are
//! refused when chosen.

mod common;

use common::*;
use serde_json::json;

#[tokio::test(flavor = "multi_thread")]
async fn a_sandboxed_bot_keeps_its_folder_and_loses_the_rest() {
    let home = tempfile::tempdir().unwrap();
    let h = start(home.path()).await;
    let c = client(&h).await;

    let support = c.call("host.isolation", json!({})).await.unwrap();
    assert!(!support["vm"].is_null(), "{support}");
    if !cfg!(target_os = "macos") {
        // Linux CI may have no bubblewrap or user namespaces; the macOS run is the full check.
        return;
    }
    assert!(support["sandboxed"].is_null(), "{support}");

    let bot = make_bot(&c, "Fenced").await;
    let (id, chat) = (bot["id"].as_str().unwrap().to_string(), bot["chat_id"].as_str().unwrap().to_string());
    let set = |settings: serde_json::Value| {
        let mut s = bot["settings"].clone();
        for (k, v) in settings.as_object().unwrap() {
            s[k] = v.clone();
        }
        json!({ "id": id, "settings": s })
    };

    // Refused when chosen: unknown levels, a level not built here, a folder that is everything.
    let e = c.call("bot.update", set(json!({ "isolation": "jail" }))).await.unwrap_err();
    assert!(e.message.contains("isolation is"), "{e:?}");
    let e = c.call("bot.update", set(json!({ "isolation": "vm" }))).await.unwrap_err();
    assert!(e.message.contains("Isolated VM"), "{e:?}");
    let e = c
        .call("bot.update", set(json!({ "isolation": "sandboxed", "allow_dirs": ["~"] })))
        .await
        .unwrap_err();
    assert!(e.message.contains("change everything"), "{e:?}");

    // Bosun's other data (here a stand-in for the vault) and the bot's own folder.
    let secret = home.path().join("vault-stand-in.txt");
    std::fs::write(&secret, "s3cret").unwrap();
    let own = home.path().join("bots").join(&id).join("note.txt");
    std::fs::create_dir_all(own.parent().unwrap()).unwrap();
    std::fs::write(&own, "mine").unwrap();
    // SAFETY: the daemon reads its environment when it starts an agent; nothing else sets it.
    unsafe { std::env::set_var("GITHUB_TOKEN", "ghp_from_the_daemon") };
    let probe = format!("[[read:{}]] [[read:{}]] [[env:GITHUB_TOKEN]]", secret.display(), own.display());

    // On the host it sees everything.
    let reply = text_of(&say(&c, &chat, &probe).await);
    assert!(reply.contains("read: s3cret") && reply.contains("ghp_from_the_daemon"), "{reply}");

    let saved = c
        .call(
            "bot.update",
            set(json!({ "isolation": "sandboxed", "allow_sites": ["https://Example.com/docs"] })),
        )
        .await
        .unwrap();
    assert_eq!(saved["settings"]["isolation"], "sandboxed");
    assert_eq!(saved["settings"]["allow_sites"], json!(["example.com"]));

    let reply = text_of(&say(&c, &chat, &probe).await);
    assert!(!reply.contains("s3cret"), "{reply}");
    assert!(reply.contains("cannot read") && reply.contains("read: mine"), "{reply}");
    assert!(reply.contains("(unset)") && !reply.contains("ghp_"), "{reply}");

    // Writes: its own folder yes, Bosun's data no.
    let reply = text_of(
        &say(
            &c,
            &chat,
            &format!(
                "[[write-file:{} ok]] [[write-file:{} no]]",
                own.with_file_name("new.txt").display(),
                home.path().join("planted.txt").display()
            ),
        )
        .await,
    );
    assert!(reply.contains("wrote") && reply.contains("cannot write"), "{reply}");
    assert!(!home.path().join("planted.txt").exists());

    // Network: a direct connection is refused by the kernel; through the gate, only listed sites
    // on the public internet.
    let reply = text_of(&say(&c, &chat, "[[connect:1.1.1.1:80]] [[fetch:http://10.255.255.1/]]").await);
    assert!(reply.contains("cannot connect"), "{reply}");
    assert!(reply.contains("fetched 403") && reply.contains("Blocked by Bosun"), "{reply}");

    // Host again: as before.
    c.call("bot.update", set(json!({ "isolation": "" }))).await.unwrap();
    let reply = text_of(&say(&c, &chat, &probe).await);
    assert!(reply.contains("read: s3cret"), "{reply}");
}

fn git(dir: &std::path::Path, args: &[&str]) -> String {
    let out = std::process::Command::new("git").arg("-C").arg(dir).args(args).output().expect("git runs");
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_sandboxed_worker_still_commits_on_its_branch() {
    if !cfg!(target_os = "macos") {
        return;
    }
    let (home, repo) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let repo = repo.path().canonicalize().unwrap();
    git(&repo, &["init", "-q", "-b", "main"]);
    std::fs::write(repo.join("README.md"), "# demo\n").unwrap();
    git(&repo, &["add", "-A"]);
    git(
        &repo,
        &["-c", "user.name=Test", "-c", "user.email=test@example.invalid", "commit", "-q", "-m", "first"],
    );
    let hooks_before = std::fs::read_dir(repo.join(".git/hooks")).map(|d| d.count()).unwrap_or(0);

    let h = start(home.path()).await;
    let c = client(&h).await;
    let added = c.call("project.add", json!({ "path": repo, "name": "Deck", "hello": false })).await.unwrap();
    let bot = added["bot"].clone();
    let mut settings = bot["settings"].clone();
    settings["isolation"] = json!("sandboxed");
    c.call("bot.update", json!({ "id": bot["id"], "settings": settings })).await.unwrap();

    let task = json!({
        "name": "Add hello",
        "task": format!(
            "add it [[write:hello.txt hi]] [[commit:Add hello file]] [[write-file:{} x]]",
            repo.join(".git/hooks/pre-commit").display()
        ),
        "mode": "oneshot"
    });
    say(&c, bot["chat_id"].as_str().unwrap(), &format!("[[do:worker_start {task}]]")).await;
    let done = eventually(|| async {
        let all = c.call("worker.list", json!({ "bot_id": bot["id"] })).await.unwrap();
        all.as_array().unwrap().iter().find(|w| w["status"] == "done" || w["status"] == "failed").cloned()
    })
    .await;
    assert_eq!(done["status"], "done", "{done}");
    assert!(git(&repo, &["log", "--oneline", "bosun/add-hello"]).contains("Add hello file"));
    // The repo's hooks stay as they were: a worker can't plant one that runs on the owner's next commit.
    assert!(!repo.join(".git/hooks/pre-commit").exists());
    assert_eq!(std::fs::read_dir(repo.join(".git/hooks")).map(|d| d.count()).unwrap_or(0), hooks_before);
    h.stop().await;
}
