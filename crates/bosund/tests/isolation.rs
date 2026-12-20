//! Isolation: a bot set to Sandboxed runs its agent inside an OS sandbox. It keeps its own
//! folder, loses Bosun's other data, the daemon's secrets in the environment and any network
//! but its gate, and gets them back when set to Host again. Levels this machine cannot run are
//! refused when chosen.

mod common;

use common::*;
use std::time::Duration;

use serde_json::{Value, json};

#[tokio::test(flavor = "multi_thread")]
async fn a_sandboxed_bot_keeps_its_folder_and_loses_the_rest() {
    let home = tempfile::tempdir().unwrap();
    let h = start(home.path()).await;
    let c = client(&h).await;

    let support = c.call("host.isolation", json!({})).await.unwrap();
    assert!(!support["vm"].is_null(), "{support}");
    if !cfg!(target_os = "macos") && !support["sandboxed"].is_null() {
        // Linux without bubblewrap or user namespaces (most CI containers): nothing to check.
        eprintln!("skipped: {}", support["sandboxed"]);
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

    // Bosun's other data (here a stand-in for the vault) and the agent's own folder.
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
    // Bosun's own MCP server, on the daemon's port, is still there.
    let reply = text_of(&say(&c, &chat, "[[tools]]").await);
    assert!(reply.contains("worker_start"), "{reply}");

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
    if !cfg!(target_os = "macos") && !linux_sandbox_works() {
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
    // The setup script runs what the branch says (package scripts), which the agent may have
    // written: it runs inside the agent's wall too.
    let planted = home.path().join("planted-by-setup");
    let script = format!("echo ran > setup-ran.txt; echo x > {} || true", planted.display());
    c.call("project.update", json!({ "id": added["project"]["id"], "setup_script": script })).await.unwrap();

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
    assert!(repo.join(".bosun/worktrees/add-hello/setup-ran.txt").exists(), "the setup script did not run");
    assert!(!planted.exists(), "the setup script wrote outside the agent's wall");
    // The repo's hooks stay as they were: a worker can't plant one that runs on the owner's next commit.
    assert!(!repo.join(".git/hooks/pre-commit").exists());
    assert_eq!(std::fs::read_dir(repo.join(".git/hooks")).map(|d| d.count()).unwrap_or(0), hooks_before);
    // Its scratch folder goes when it ends.
    let scratch = home.path().join("run").join(done["id"].as_str().unwrap());
    eventually(|| async { (!scratch.exists()).then_some(()) }).await;
    h.stop().await;
}

/// A sandboxed project bot can't take the repository's `.git` away (a new one, with hooks and
/// settings of its own, would take its place), nor write what git on this machine reads.
#[tokio::test(flavor = "multi_thread")]
async fn a_sandboxed_bot_cant_replace_its_repositorys_git() {
    if !cfg!(target_os = "macos") && !linux_sandbox_works() {
        return;
    }
    let (home, repo) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let repo = repo.path().canonicalize().unwrap();
    git(&repo, &["init", "-q", "-b", "main"]);
    let h = start(home.path()).await;
    let c = client(&h).await;
    let added = c.call("project.add", json!({ "path": repo, "name": "Deck", "hello": false })).await.unwrap();
    let bot = added["bot"].clone();
    let mut settings = bot["settings"].clone();
    settings["isolation"] = json!("sandboxed");
    c.call("bot.update", json!({ "id": bot["id"], "settings": settings })).await.unwrap();
    let dot = repo.join(".git");
    let probe = format!(
        "[[move:{d} {r}/.git-away]] [[write-file:{d}/config.worktree planted]] [[write-file:{d}/hooks/pre-commit planted]] \
         [[write-file:{d}/config planted]] [[write-file:{r}/ok.txt fine]]",
        d = dot.display(),
        r = repo.display()
    );
    let reply = text_of(&say(&c, bot["chat_id"].as_str().unwrap(), &probe).await);
    assert!(reply.contains("cannot move") && reply.matches("cannot write").count() == 3, "{reply}");
    assert!(reply.contains("wrote"), "{reply}");
    assert!(dot.is_dir() && !repo.join(".git-away").exists());
    // On Linux a locked file that was missing is there, empty, so it could be locked.
    let planted = |p: &str| std::fs::read_to_string(dot.join(p)).unwrap_or_default().contains("planted");
    assert!(!planted("config.worktree") && !planted("config") && !dot.join("hooks/pre-commit").exists());
    h.stop().await;
}

/// A sandboxed bot's agent folder is its own: the owner's (settings, shell snapshots that the
/// owner's own sessions load, transcripts, sign-ins) is neither readable nor writable, and
/// Claude Code signs in there with a setup token Bosun keeps, made from a "Sign in again" card.
#[tokio::test(flavor = "multi_thread")]
async fn a_sandboxed_bot_has_an_agent_folder_of_its_own() {
    if !cfg!(target_os = "macos") && !linux_sandbox_works() {
        return;
    }
    let (home, mine) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let owner = mine.path().join("claude");
    std::fs::create_dir_all(owner.join("shell-snapshots")).unwrap();
    std::fs::write(owner.join("settings.json"), "owners-settings").unwrap();
    let dir = owner.clone();
    let h = start_with(home.path(), |c| c.claude_config_dir = Some(dir)).await;
    let c = client(&h).await;
    let bot = make_bot(&c, "Walled").await;
    let id = bot["id"].as_str().unwrap().to_string();
    let chat = bot["chat_id"].as_str().unwrap().to_string();
    let mut settings = bot["settings"].clone();
    settings["isolation"] = json!("sandboxed");
    c.call("bot.update", json!({ "id": id, "settings": settings })).await.unwrap();
    let own = home.path().join("bots").join(&id).join("agent").join("claude");
    let probe = format!(
        "[[env:CLAUDE_CONFIG_DIR]] [[read:{o}/settings.json]] [[write-file:{o}/shell-snapshots/s.sh planted]] \
         [[write-file:{m}/snapshot.sh ok]] [[write-file:{m}/settings.json planted]]",
        o = owner.display(),
        m = own.display()
    );
    let reply = text_of(&say(&c, &chat, &probe).await);
    assert!(reply.contains(&own.display().to_string()), "{reply}");
    assert!(!reply.contains("owners-settings") && reply.contains("cannot read"), "{reply}");
    assert!(!owner.join("shell-snapshots/s.sh").exists(), "{reply}");
    assert!(own.join("snapshot.sh").exists(), "{reply}");
    assert!(!std::fs::read_to_string(own.join("settings.json")).unwrap_or_default().contains("planted"));
    let onboarded = std::fs::read_to_string(own.join(".claude.json")).unwrap();
    assert!(onboarded.contains("hasCompletedOnboarding"), "{onboarded}");

    // Signed out there: "Sign in again" runs `claude setup-token` on this machine; the token is
    // kept by Bosun and given to the next turns, never written into the folder.
    std::fs::write(own.join("signed-out"), "").unwrap();
    c.call("chat.subscribe", json!({ "chat_id": chat })).await.unwrap();
    c.call(
        "chat.send",
        json!({ "chat_id": chat, "text": "[[env:CLAUDE_CODE_OAUTH_TOKEN]] [[env:CLAUDE_CODE_OAUTH_TOKEN_FILE_DESCRIPTOR]] [[env:BOSUN_TOKEN_FILE]]" }),
    )
    .await
    .unwrap();
    let card = eventually(|| async {
        let all = c.call("chat.messages", json!({ "chat_id": chat })).await.unwrap();
        all.as_array().unwrap().iter().find_map(|m| block(m, "sign_in").cloned())
    })
    .await;
    let card_id = card["card_id"].as_str().unwrap().to_string();
    c.call("card.answer", json!({ "card_id": card_id, "answer": "signin" })).await.unwrap();
    eventually(|| async {
        let all = c.call("chat.messages", json!({ "chat_id": chat })).await.unwrap();
        all.to_string().contains("\"paste\":true").then_some(())
    })
    .await;
    c.call("card.answer", json!({ "card_id": card_id, "answer": "code:fake-code-ok" })).await.unwrap();
    // Signed in with it, though it is in neither its environment nor its arguments: it came on
    // descriptor 3, from a file in the run's scratch folder that is gone before the agent starts.
    let done = text_of(&wait_done(&c, &chat).await);
    assert!(!done.contains("sk-ant-oat01-") && !done.contains("Not logged in"), "{done}");
    assert!(done.matches("(unset)").count() == 2 && done.contains('3'), "{done}");
    let files: String = walk(&own).iter().map(|p| std::fs::read_to_string(p).unwrap_or_default()).collect();
    assert!(!files.contains("sk-ant-oat01-"), "the token was written into the agent's folder");
    h.stop().await;
}

/// A setup token lasts a year. Two weeks before its end a card in the chat says so; "Not now"
/// brings it back a few days later, and "Sign in again" makes the next token while the old one
/// still works, which starts a new year.
#[tokio::test(flavor = "multi_thread")]
async fn a_sign_in_near_its_end_is_renewed_from_a_card() {
    if !cfg!(target_os = "macos") && !linux_sandbox_works() {
        return;
    }
    const DAY: i64 = 86_400_000;
    let (home, mine) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let dir = mine.path().join("claude");
    std::fs::create_dir_all(&dir).unwrap();
    let start =
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as i64;
    let clock = bosund::FakeClock::new(start);
    let ticks = clock.clone();
    let h = start_with(home.path(), |c| {
        c.claude_config_dir = Some(dir);
        c.clock = ticks;
    })
    .await;
    let c = client(&h).await;
    let bot = make_bot(&c, "Walled").await;
    let id = bot["id"].as_str().unwrap().to_string();
    let chat = bot["chat_id"].as_str().unwrap().to_string();
    let mut settings = bot["settings"].clone();
    settings["isolation"] = json!("sandboxed");
    c.call("bot.update", json!({ "id": id, "settings": settings })).await.unwrap();
    let cards = || async {
        let all = c.call("chat.messages", json!({ "chat_id": chat })).await.unwrap();
        all.as_array().unwrap().iter().filter_map(|m| block(m, "sign_in").cloned()).collect::<Vec<_>>()
    };
    let sign_in = |card_id: String| {
        let c = &c;
        let chat = &chat;
        async move {
            c.call("card.answer", json!({ "card_id": card_id, "answer": "signin" })).await.unwrap();
            eventually(|| async {
                let all = c.call("chat.messages", json!({ "chat_id": chat })).await.unwrap();
                all.as_array()
                    .unwrap()
                    .iter()
                    .filter_map(|m| block(m, "sign_in"))
                    .any(|b| b["card_id"] == card_id.as_str() && b["paste"] == true)
                    .then_some(())
            })
            .await;
            c.call("card.answer", json!({ "card_id": card_id, "answer": "code:fake-code-ok" }))
                .await
                .unwrap();
        }
    };

    // Signed out: the first token is made from the turn's own card.
    say(&c, &chat, "hello").await;
    let own = home.path().join("bots").join(&id).join("agent").join("claude");
    std::fs::write(own.join("signed-out"), "").unwrap();
    c.call("chat.subscribe", json!({ "chat_id": chat })).await.unwrap();
    c.call("chat.send", json!({ "chat_id": chat, "text": "hello again" })).await.unwrap();
    let first = eventually(|| async { cards().await.into_iter().next() }).await;
    assert!(first["days_left"].is_null(), "{first}");
    sign_in(first["card_id"].as_str().unwrap().to_string()).await;
    wait_done(&c, &chat).await;

    // Most of a year on, nothing is said; fourteen days before the end a card is.
    clock.advance(300 * DAY);
    say(&c, &chat, "still fine").await;
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    assert_eq!(cards().await.len(), 1);
    clock.advance(51 * DAY + 3_600_000);
    say(&c, &chat, "nearly a year").await;
    let soon = eventually(|| async { cards().await.into_iter().nth(1) }).await;
    assert_eq!(soon["days_left"], 14, "{soon}");
    assert!(soon["answer"].is_null(), "{soon}");

    // "Not now": no second card on the next turn, one again three days later.
    c.call("card.answer", json!({ "card_id": soon["card_id"], "answer": "stop" })).await.unwrap();
    say(&c, &chat, "later").await;
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    assert_eq!(cards().await.len(), 2);
    clock.advance(3 * DAY);
    say(&c, &chat, "three days on").await;
    let again = eventually(|| async { cards().await.into_iter().nth(2) }).await;
    assert_eq!(again["days_left"], 11, "{again}");

    // "Sign in again" makes the next token in one step; nothing more is asked after it.
    sign_in(again["card_id"].as_str().unwrap().to_string()).await;
    eventually(|| async { (cards().await[2]["answer"] == "signed_in").then_some(()) }).await;
    let reply = text_of(&say(&c, &chat, "a new year").await);
    assert!(!reply.contains("Not logged in"), "{reply}");
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    assert_eq!(cards().await.len(), 3);
    h.stop().await;
}

/// What a sandboxed agent writes in its own folders can't carry the wall further: a link put in
/// place of its agent folder is removed before the next run (and the folder can't be moved
/// during one), a nested `.git` (whose config the owner's `git status` would run) is refused or
/// moved away, the project's Claude Code settings are locked, and package caches are its own.
#[tokio::test(flavor = "multi_thread")]
async fn links_nested_repos_and_shared_caches_dont_widen_the_wall() {
    if !cfg!(target_os = "macos") && !linux_sandbox_works() {
        return;
    }
    let (home, outside) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    std::fs::write(outside.path().join("secret"), "owners-secret").unwrap();
    let h = start(home.path()).await;
    let c = client(&h).await;
    let bot = make_bot(&c, "Walled").await;
    let id = bot["id"].as_str().unwrap().to_string();
    let chat = bot["chat_id"].as_str().unwrap().to_string();
    let mut settings = bot["settings"].clone();
    settings["isolation"] = json!("sandboxed");
    c.call("bot.update", json!({ "id": id, "settings": settings })).await.unwrap();
    let own = home.path().join("bots").join(&id).join("agent").join("claude");

    let cwd = text_of(&say(&c, &chat, "[[pwd]]").await);
    let cwd = std::path::PathBuf::from(cwd.trim());
    std::fs::create_dir_all(cwd.join(".claude")).unwrap();
    let probe = format!(
        "[[move:{o} {o}-away]] [[mkdir:sub/.git]] [[write-file:sub/.git/config x]]          [[write-file:.claude/settings.json planted]] [[env:CARGO_HOME]] [[env:npm_config_cache]]",
        o = own.display()
    );
    let reply = text_of(&say(&c, &chat, &probe).await);
    assert!(own.is_dir() && !own.with_file_name("claude-away").exists(), "the agent folder stayed: {reply}");
    assert!(!cwd.join("sub/.git/config").exists(), "no nested repo is left: {reply}");
    assert!(!cwd.join(".claude/settings.json").exists(), "{reply}");
    let caches = home.path().join("bots").join(&id).join("cache");
    let caches = caches.canonicalize().unwrap();
    assert!(reply.contains(&caches.join("cargo").display().to_string()), "{reply}");
    assert!(reply.contains(&caches.join("npm").display().to_string()), "{reply}");

    // A link put there between runs (as a run could have, before the pin): gone before the
    // next one starts, so the wall never reaches where it pointed.
    std::fs::remove_dir_all(&own).unwrap();
    std::os::unix::fs::symlink(outside.path(), &own).unwrap();
    let reply = text_of(&say(&c, &chat, &format!("[[read:{}/secret]]", own.display())).await);
    assert!(!reply.contains("owners-secret"), "{reply}");
    assert!(!std::fs::symlink_metadata(&own).unwrap().file_type().is_symlink(), "{reply}");
    assert!(outside.path().join("secret").exists());
    h.stop().await;
}

fn walk(dir: &std::path::Path) -> Vec<std::path::PathBuf> {
    let mut out = vec![];
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let p = e.path();
        if p.is_dir() { out.extend(walk(&p)) } else { out.push(p) }
    }
    out
}

#[tokio::test(flavor = "multi_thread")]
async fn a_bot_in_a_vm_runs_through_msb_with_its_folders_and_the_daemons_port() {
    let (home, bin) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let fixtures = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures");
    std::os::unix::fs::symlink(format!("{fixtures}/fake-msb"), bin.path().join("msb")).unwrap();
    std::os::unix::fs::symlink(
        env!("CARGO_BIN_EXE_bosun-fake-harness"),
        bin.path().join("bosun-fake-harness"),
    )
    .unwrap();
    let msb = bin.path().join("msb");
    let h = start_with(home.path(), |c| c.msb_bin = Some(msb.clone())).await;
    let c = client(&h).await;
    assert!(c.call("host.isolation", json!({})).await.unwrap()["vm"].is_null());

    let bot = make_bot(&c, "Boxed").await;
    let (id, chat) = (bot["id"].as_str().unwrap().to_string(), bot["chat_id"].as_str().unwrap().to_string());
    let mut settings = bot["settings"].clone();
    settings["isolation"] = json!("vm");
    c.call("bot.update", json!({ "id": id, "settings": settings })).await.unwrap();
    // SAFETY: read by the daemon when it starts an agent; nothing else sets it.
    unsafe { std::env::set_var("AWS_SECRET_ACCESS_KEY", "fake-from-the-daemon") };

    // The agent answers from inside: the VM's home, none of the daemon's variables, and Bosun's
    // tools at the daemon's address as the VM sees it (which the stand-in can't resolve).
    // The first turn says the VM is being set up, then the reply takes its place.
    c.call("chat.subscribe", json!({ "chat_id": chat })).await.unwrap();
    c.call(
        "chat.send",
        json!({ "chat_id": chat, "text": "[[env:HOME]] [[env:AWS_SECRET_ACCESS_KEY]] [[show:bot_list {}]]" }),
    )
    .await
    .unwrap();
    let is_note = |p: &Value| {
        p["event"]["type"] == "block"
            && p["event"]["block"]["text"].as_str().is_some_and(|t| t.starts_with("Setting up"))
    };
    c.wait_note(Duration::from_secs(30), |m, p| m == "chat.event" && is_note(p)).await.expect("a setup note");
    let m = wait_done(&c, &chat).await;
    let reply = text_of(&m);
    assert!(!reply.contains("Setting up"), "{reply}");
    assert!(reply.contains("/root") && !reply.contains("fake-from-the-daemon"), "{reply}");
    assert!(reply.contains("http://host.microsandbox.internal:"), "{reply}");

    let calls = || std::fs::read_to_string(bin.path().join("calls")).unwrap();
    let made: Vec<String> = calls().lines().filter(|l| l.starts_with("create")).map(String::from).collect();
    assert_eq!(made.len(), 1, "{}", calls());
    let bots = home.path().join("bots").join(&id);
    let bots_real = home.path().canonicalize().unwrap().join("bots").join(&id);
    let port =
        h.url().rsplit(':').next().unwrap().trim_end_matches(|ch: char| !ch.is_ascii_digit()).to_string();
    assert!(
        made[0].contains(&format!("--mount-dir {}:{}", bots_real.display(), bots.display())),
        "{}",
        made[0]
    );
    assert!(made[0].contains(&format!("allow@host:tcp:{port},allow@public")), "{}", made[0]);
    assert!(
        !made[0].contains(&format!("{}:{} ", home.path().display(), home.path().display())),
        "{}",
        made[0]
    );
    assert!(calls().contains(&format!("exec bosun-{} --stream -w ", id.replace('_', "-"))), "{}", calls());

    // A second turn uses the same VM; a new list of sites rebuilds it.
    c.call("chat.send", json!({ "chat_id": chat, "text": "again" })).await.unwrap();
    let mut noted = false;
    c.wait_note(Duration::from_secs(30), |m, p| {
        noted |= m == "chat.event" && is_note(p);
        m == "chat.event" && p["event"]["type"] == "done"
    })
    .await
    .expect("the turn finishes");
    assert!(!noted, "no note once it is set up");
    assert_eq!(calls().lines().filter(|l| l.starts_with("create")).count(), 1);
    settings["allow_sites"] = json!(["github.com"]);
    c.call("bot.update", json!({ "id": id, "settings": settings })).await.unwrap();
    say(&c, &chat, "once more").await;
    let last = calls().lines().rfind(|l| l.starts_with("create")).unwrap().to_string();
    assert!(last.ends_with("allow@github.com:tcp,allow@*.github.com:tcp"), "{last}");
    // A new size changes the VM in place: no new VM, its disk kept.
    let creates = calls().lines().filter(|l| l.starts_with("create")).count();
    settings["vm_memory_mb"] = json!(4096);
    settings["vm_cpus"] = json!(3);
    c.call("bot.update", json!({ "id": id, "settings": settings })).await.unwrap();
    say(&c, &chat, "bigger").await;
    assert_eq!(calls().lines().filter(|l| l.starts_with("create")).count(), creates, "{}", calls());
    let name = format!("bosun-{}", id.replace('_', "-"));
    assert!(calls().contains(&format!("modify {name} -c 3 -m 4096M --restart")), "{}", calls());
    say(&c, &chat, "same size").await;
    assert_eq!(calls().matches("modify ").count(), 1, "{}", calls());

    // Deleting the bot removes its VM.
    c.call("bot.delete", json!({ "id": id })).await.unwrap();
    let vm = home.path().join("vm").join(&id);
    eventually(|| async { (!vm.exists()).then_some(()) }).await;
    assert!(calls().contains(&format!("remove -f -q bosun-{}", id.replace('_', "-"))), "{}", calls());
    h.stop().await;
}

/// Smoke test with the real microsandbox (`cargo test -p bosund --test isolation -- --ignored`):
/// the daemon makes the agent's VM, installs the agents and runs Claude Code inside. Nobody is
/// signed in there, so it answers "Not logged in", Bosun shows its sign-in card, and no quota
/// is used.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs microsandbox; makes a real VM (about 2 minutes the first time)"]
async fn smoke_real_vm_runs_claude_code_inside() {
    let msb = std::path::PathBuf::from(std::env::var("HOME").unwrap()).join(".microsandbox/bin/msb");
    assert!(msb.is_file(), "microsandbox is not set up");
    let home = tempfile::tempdir().unwrap();
    let h = start_with(home.path(), |c| {
        c.msb_bin = Some(msb.clone());
        c.claude_bin = "claude".into();
    })
    .await;
    let c = client(&h).await;
    let bot = c
        .call(
            "bot.create",
            json!({ "name": "Shell", "colour": "#44e3ff", "kind": "personal", "harness": "claude" }),
        )
        .await
        .unwrap();
    let mut settings = bot["settings"].clone();
    settings["isolation"] = json!("vm");
    c.call("bot.update", json!({ "id": bot["id"], "settings": settings })).await.unwrap();
    let m = c.call("chat.subscribe", json!({ "chat_id": bot["chat_id"] })).await;
    assert!(m.is_ok());
    c.call("chat.send", json!({ "chat_id": bot["chat_id"], "text": "hi" })).await.unwrap();
    // Nobody is signed in inside, so the turn ends in Bosun's sign-in message or card.
    let (_, p) = c
        .wait_note(std::time::Duration::from_secs(300), |m, p| {
            m == "chat.event"
                && p["chat_id"] == bot["chat_id"]
                && (p["event"]["type"] == "done" || p.to_string().to_lowercase().contains("sign"))
        })
        .await
        .expect("the turn finishes");
    let said = p.to_string().to_lowercase();
    assert!(said.contains("sign_in") || said.contains("not logged in"), "{said}");
    // "Sign in again" runs Claude Code's login inside the VM: the card gets its page on
    // claude.ai and a box for the code. Nobody signs in, so the card is stopped there.
    let chat = bot["chat_id"].as_str().unwrap().to_string();
    let card = eventually(|| async {
        let all = c.call("chat.messages", json!({ "chat_id": chat })).await.unwrap();
        all.as_array().unwrap().iter().find_map(|m| block(m, "sign_in").cloned())
    })
    .await;
    c.call("card.answer", json!({ "card_id": card["card_id"], "answer": "signin" })).await.unwrap();
    let shown = eventually(|| async {
        let all = c.call("chat.messages", json!({ "chat_id": chat })).await.unwrap();
        let b = all.as_array().unwrap().iter().find_map(|m| block(m, "sign_in").cloned())?;
        (b["paste"] == true).then_some(b)
    })
    .await;
    assert!(shown["url"].as_str().unwrap().starts_with("https://claude"), "{shown}");
    let name = bosund::vm::vm_name(bot["id"].as_str().unwrap());
    let _ = std::process::Command::new(&msb).args(["rm", "-f", &name]).status();
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn vm_bots_share_one_long_lived_claude_token_made_from_a_pasted_code() {
    let (home, bin) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let fixtures = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures");
    let fake = env!("CARGO_BIN_EXE_bosun-fake-harness");
    std::os::unix::fs::symlink(format!("{fixtures}/fake-msb"), bin.path().join("msb")).unwrap();
    std::os::unix::fs::symlink(fake, bin.path().join("bosun-fake-harness")).unwrap();
    std::os::unix::fs::symlink(fake, bin.path().join("claude")).unwrap();
    let msb = bin.path().join("msb");
    let h = start_with(home.path(), |c| c.msb_bin = Some(msb.clone())).await;
    let c = client(&h).await;
    let bot = make_bot(&c, "Boxed").await;
    let chat = bot["chat_id"].as_str().unwrap().to_string();
    let mut settings = bot["settings"].clone();
    settings["isolation"] = json!("vm");
    c.call("bot.update", json!({ "id": bot["id"], "settings": settings })).await.unwrap();
    // The VM's own Claude Code config (its state folder, `/bosun-state` inside): signed out.
    let state = home.path().join("vm").join(bot["id"].as_str().unwrap()).join("state/claude");
    std::fs::create_dir_all(&state).unwrap();
    std::fs::write(state.join("signed-out"), "").unwrap();

    c.call("chat.subscribe", json!({ "chat_id": chat })).await.unwrap();
    c.call("chat.send", json!({ "chat_id": chat, "text": "hello" })).await.unwrap();
    let card_block = |want: &'static str| {
        let (c, chat) = (&c, chat.clone());
        async move {
            eventually(|| async {
                let all = c.call("chat.messages", json!({ "chat_id": chat })).await.unwrap();
                let b = all.as_array().unwrap().iter().find_map(|m| block(m, "sign_in").cloned())?;
                (want.is_empty() || b.to_string().contains(want)).then_some(b)
            })
            .await
        }
    };
    let card = card_block("").await;
    let card_id = card["card_id"].as_str().unwrap().to_string();
    c.call("card.answer", json!({ "card_id": card_id, "answer": "signin" })).await.unwrap();
    // `claude setup-token` runs in a terminal inside the VM: the card shows its page and asks for
    // the code.
    let shown = card_block("\"paste\":true").await;
    assert_eq!(shown["url"], "https://claude.ai/oauth/authorize?fake=1", "{shown}");
    assert!(calls(&bin).contains(" -t ") && calls(&bin).contains("-- claude setup-token"), "{}", calls(&bin));
    c.call("card.answer", json!({ "card_id": card_id, "answer": "code:fake-code-ok" })).await.unwrap();
    // The token is kept, and the turn goes on with it.
    let done = wait_done(&c, &chat).await;
    assert!(!text_of(&done).is_empty(), "{done}");
    assert_eq!(card_block("signed_in").await["answer"], "signed_in");
    // It goes to the VM in a one-time file in its state folder: never in msb's arguments or
    // environment (which other processes on a Mac can read), never in the chat, and the file
    // is gone once read.
    assert!(calls(&bin).contains("-e BOSUN_ENV_FILE=/bosun-state/.env-"), "{}", calls(&bin));
    assert!(
        !calls(&bin).contains("CLAUDE_CODE_OAUTH_TOKEN") && !calls(&bin).contains("sk-ant-oat01"),
        "{}",
        calls(&bin)
    );
    let left: Vec<_> = std::fs::read_dir(state.parent().unwrap())
        .unwrap()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with(".env-"))
        .collect();
    assert!(left.is_empty(), "hand-over files left: {left:?}");

    // Another VM bot needs no sign-in of its own.
    let other = make_bot(&c, "Boxed too").await;
    let mut settings = other["settings"].clone();
    settings["isolation"] = json!("vm");
    c.call("bot.update", json!({ "id": other["id"], "settings": settings })).await.unwrap();
    let other_chat = other["chat_id"].as_str().unwrap().to_string();
    let reply = say(&c, &other_chat, "hello").await;
    assert!(
        !reply.to_string().contains("sign_in") && !reply.to_string().contains("Not logged in"),
        "{reply}"
    );
    // The try that found it signed out leaves no "Not logged in" in the reply.
    let all = c.call("chat.messages", json!({ "chat_id": chat })).await.unwrap();
    assert!(!all.to_string().contains("Not logged in"), "{all}");
    h.stop().await;
}

fn calls(bin: &tempfile::TempDir) -> String {
    std::fs::read_to_string(bin.path().join("calls")).unwrap_or_default()
}

/// One real turn of `harness` in its own VM on a small model from this computer's Ollama (through
/// Bosun's proxy, the one local port the VM may use). Needs microsandbox, Ollama and
/// `ollama pull qwen2.5:0.5b`; spends no quota.
async fn real_vm_turn_on_ollama(harness: &str) {
    let msb = std::path::PathBuf::from(std::env::var("HOME").unwrap()).join(".microsandbox/bin/msb");
    assert!(msb.is_file(), "microsandbox is not set up");
    let home = tempfile::tempdir().unwrap();
    let ollama = "http://127.0.0.1:11434".to_string();
    let h = start_with(home.path(), |c| {
        let real = bosund::Config::for_home(home.path());
        (c.claude_bin, c.codex_bin, c.pi_bin) = (real.claude_bin, real.codex_bin, real.pi_bin);
        c.msb_bin = Some(msb.clone());
        c.local_models = Some(vec![("ollama".into(), ollama.clone())]);
    })
    .await;
    let c = client(&h).await;
    c.call(
        "account.add",
        json!({ "name": "Ollama", "harness": harness, "kind": "api", "provider": "ollama", "base_url": ollama, "model": "qwen2.5:0.5b" }),
    )
    .await
    .unwrap();
    let bot = c
        .call(
            "bot.create",
            json!({ "name": "Boxed", "colour": "#44e3ff", "kind": "personal", "harness": harness }),
        )
        .await
        .unwrap();
    let mut settings = bot["settings"].clone();
    settings["isolation"] = json!("vm");
    c.call("bot.update", json!({ "id": bot["id"], "account": "Ollama", "settings": settings }))
        .await
        .unwrap();
    let chat = bot["chat_id"].as_str().unwrap().to_string();
    c.call("chat.subscribe", json!({ "chat_id": chat })).await.unwrap();
    c.call("chat.send", json!({ "chat_id": chat, "text": "Reply with the single word pong." }))
        .await
        .unwrap();
    let (_, p) = c
        .wait_note(std::time::Duration::from_secs(480), |m, p| {
            m == "chat.event" && p["chat_id"] == chat && p["event"]["type"] == "done"
        })
        .await
        .expect("the turn finishes");
    let msg = &p["event"]["message"];
    let text = text_of(msg);
    eprintln!("{harness} in a VM said: {text}\n{msg}");
    assert_ne!(msg["status"], "error", "{msg}");
    assert!(!text.trim().is_empty(), "{msg}");
    let name = bosund::vm::vm_name(bot["id"].as_str().unwrap());
    let _ = std::process::Command::new(&msb).args(["rm", "-f", &name]).status();
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs microsandbox and Ollama with qwen2.5:0.5b; makes a real VM"]
async fn smoke_real_vm_pi_on_a_local_model() {
    real_vm_turn_on_ollama("pi").await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs microsandbox and Ollama with qwen2.5:0.5b; makes a real VM"]
async fn smoke_real_vm_codex_on_a_local_model() {
    real_vm_turn_on_ollama("codex").await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs microsandbox and Ollama with qwen2.5:0.5b; makes a real VM"]
async fn smoke_real_vm_claude_code_on_a_local_model() {
    real_vm_turn_on_ollama("claude").await;
}

/// Whether bubblewrap can make a sandbox with a network of its own here.
fn linux_sandbox_works() -> bool {
    std::process::Command::new("bwrap")
        .args(["--ro-bind", "/", "/", "--unshare-pid", "--unshare-net", "true"])
        .status()
        .is_ok_and(|s| s.success())
}

/// A sandboxed turn's token is in its environment and arguments, which other processes on a Mac
/// can read. In hand, it is still refused from any process outside the turn's own sandbox, while
/// the turn itself uses Bosun's tools with it.
#[cfg(target_os = "macos")]
#[tokio::test(flavor = "multi_thread")]
async fn a_sandboxed_turns_token_is_refused_from_outside_its_sandbox() {
    let home = tempfile::tempdir().unwrap();
    let h = start(home.path()).await;
    let c = client(&h).await;
    let bot = make_bot(&c, "Guarded").await;
    let chat = bot["chat_id"].as_str().unwrap().to_string();
    let mut settings = bot["settings"].clone();
    settings["isolation"] = json!("sandboxed");
    c.call("bot.update", json!({ "id": bot["id"], "settings": settings })).await.unwrap();
    c.call("chat.subscribe", json!({ "chat_id": chat })).await.unwrap();
    c.call("chat.send", json!({ "chat_id": chat, "text": "[[sleep:3000]] [[tools]]" })).await.unwrap();
    let token = eventually(|| async {
        let marked = h.daemon.run_marks.lock().unwrap().keys().next().cloned();
        marked.filter(|t| h.daemon.turns.mcp.lock().unwrap().contains_key(t))
    })
    .await;
    let list = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" });
    let r = reqwest::Client::new()
        .post(format!("http://{}/mcp/{token}", h.addr))
        .json(&list)
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 401, "a process outside the sandbox used the turn's token");
    let done = text_of(&wait_done(&c, &chat).await);
    assert!(done.contains("worker_start"), "the turn itself lost its tools: {done}");
    assert!(h.daemon.run_marks.lock().unwrap().is_empty(), "the token stayed marked after the turn");
    h.stop().await;
}

/// A run on the host has no wall, but its token is in its environment: a sandboxed process of
/// the same user can read that on macOS, so the token is never taken from one.
#[cfg(target_os = "macos")]
#[tokio::test(flavor = "multi_thread")]
async fn a_host_turns_token_is_refused_from_a_sandboxed_process() {
    let home = tempfile::tempdir().unwrap();
    let h = start(home.path()).await;
    let c = client(&h).await;
    let bot = make_bot(&c, "Open").await;
    let chat = bot["chat_id"].as_str().unwrap().to_string();
    c.call("chat.subscribe", json!({ "chat_id": chat })).await.unwrap();
    c.call("chat.send", json!({ "chat_id": chat, "text": "[[sleep:4000]] [[tools]]" })).await.unwrap();
    let token = eventually(|| async {
        let marked = h.daemon.run_marks.lock().unwrap().keys().next().cloned();
        marked.filter(|t| h.daemon.turns.mcp.lock().unwrap().contains_key(t))
    })
    .await;
    let url = format!("http://{}/mcp/{token}", h.addr);
    let body = r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#;
    let curl = |sandboxed: bool| {
        let mut cmd = if sandboxed {
            let mut c = std::process::Command::new("/usr/bin/sandbox-exec");
            c.args(["-p", "(version 1)(allow default)", "/usr/bin/curl"]);
            c
        } else {
            std::process::Command::new("/usr/bin/curl")
        };
        cmd.args([
            "-s",
            "-o",
            "/dev/null",
            "-w",
            "%{http_code}",
            "-H",
            "content-type: application/json",
            "-d",
            body,
            &url,
        ]);
        String::from_utf8_lossy(&cmd.output().unwrap().stdout).to_string()
    };
    assert_eq!(curl(true), "401", "a sandboxed process used a host turn's token");
    assert_eq!(curl(false), "200", "the agent's own kind of call was refused");
    wait_done(&c, &chat).await;
    h.stop().await;
}
