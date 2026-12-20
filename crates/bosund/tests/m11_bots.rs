//! M11 checks with the fake harness: a agent's settings are stored, checked and reach the agent;
//! a manager's worker settings shape its next worker; the vault allow list, skills, memory files,
//! the cron preview, the MCP connection test, templates with a first hello, and a routine's own
//! approval mode.

mod common;

use std::path::Path;
use std::process::Command;

use common::*;
use serde_json::{Value, json};

fn git(dir: &Path, args: &[&str]) {
    let out = Command::new("git").arg("-C").arg(dir).args(args).output().expect("git runs");
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
}

fn make_repo(dir: &Path) {
    std::fs::create_dir_all(dir).unwrap();
    git(dir, &["init", "-q", "-b", "main"]);
    std::fs::write(dir.join("README.md"), "# demo\n").unwrap();
    git(dir, &["add", "-A"]);
    git(
        dir,
        &["-c", "user.name=Test", "-c", "user.email=test@example.invalid", "commit", "-q", "-m", "first"],
    );
}

fn fake_mcp() -> String {
    format!("{} --mcp-server", env!("CARGO_BIN_EXE_bosun-fake-harness"))
}

#[tokio::test]
async fn settings_are_stored_checked_and_reach_the_agent() {
    let home = tempfile::tempdir().unwrap();
    let h = start(home.path()).await;
    let c = client(&h).await;
    let bot = make_bot(&c, "Tuner").await;
    let chat = bot["chat_id"].as_str().unwrap();
    assert_eq!(bot["settings"]["max_workers"], 3);
    assert_eq!(bot["settings"]["vault_allow"], Value::Null);

    let settings = json!({
        "effort": "high",
        "max_workers": 99,
        "mcp_servers": [
            { "name": "notes", "command": fake_mcp(), "url": "", "enabled": true },
            { "name": "off", "command": "", "url": "http://127.0.0.1:9/mcp", "enabled": false },
        ],
    });
    let saved = c
        .call("bot.update", json!({ "id": bot["id"], "model": "fake-2", "settings": settings }))
        .await
        .unwrap();
    assert_eq!(saved["settings"]["effort"], "high");
    assert_eq!(saved["settings"]["max_workers"], 10, "the limit is clamped");

    // The agent is started with the model, the effort and the switched-on MCP server only.
    let args = text_of(&say(&c, chat, "[[args]]").await);
    assert!(args.contains("--model fake-2"), "{args}");
    assert!(args.contains("--effort high"), "{args}");
    assert!(args.contains("mcp__notes"), "{args}");
    assert!(!args.contains("mcp__off"), "{args}");
    let servers = text_of(&say(&c, chat, "[[mcp]]").await);
    assert!(servers.ends_with("bosun notes"), "{servers}");

    // Bad settings are refused with a reason and change nothing.
    for (bad, why) in [
        (json!({ "effort": "extreme" }), "effort"),
        (
            json!({ "mcp_servers": [{ "name": "bosun", "command": "x", "url": "", "enabled": true }] }),
            "bosun",
        ),
        (json!({ "mcp_servers": [{ "name": "a b", "command": "x", "url": "", "enabled": true }] }), "name"),
        (
            json!({ "mcp_servers": [{ "name": "x", "command": "", "url": "ftp://x", "enabled": true }] }),
            "http",
        ),
        (json!({ "worker_harness": "nope" }), "nope"),
    ] {
        let e = c.call("bot.update", json!({ "id": bot["id"], "settings": bad })).await.unwrap_err();
        assert!(e.message.to_lowercase().contains(why), "{why}: {}", e.message);
    }
    h.stop().await;

    // Settings survive a restart.
    let h = start(home.path()).await;
    let c = client(&h).await;
    let again = c.call("bot.get", json!({ "id": bot["id"] })).await.unwrap();
    assert_eq!(again["settings"], saved["settings"]);
    assert_eq!(again["model"], "fake-2");
    h.stop().await;
}

#[tokio::test]
async fn a_managers_worker_settings_shape_its_next_worker() {
    let home = tempfile::tempdir().unwrap();
    let repo = tempfile::tempdir().unwrap();
    make_repo(repo.path());
    let h = start(home.path()).await;
    let c = client(&h).await;
    let added =
        c.call("project.add", json!({ "path": repo.path(), "name": "Demo", "hello": false })).await.unwrap();
    let bot = &added["bot"];
    let chat = bot["chat_id"].as_str().unwrap();
    assert!(bot["instructions"].as_str().unwrap().contains("small changes yourself"));

    c.call(
        "bot.update",
        json!({ "id": bot["id"], "settings": { "worker_harness": "fake", "worker_model": "fake-worker-9", "max_workers": 1 } }),
    )
    .await
    .unwrap();
    let context = text_of(&say(&c, chat, "[[args]]").await);
    assert!(context.contains("At most 1 workers run at once"), "{context}");
    assert!(context.contains("do not open pull requests"), "{context}");

    // The next worker gets the model; a second one is refused while the first runs.
    let first = json!({ "name": "one", "task": "hold on [[sleep:4000]]" });
    say(&c, chat, &format!("[[do:worker_start {first}]]")).await;
    let workers = c.call("worker.list", json!({ "bot_id": bot["id"] })).await.unwrap();
    let id = workers[0]["id"].clone();
    assert_eq!(workers[0]["harness"], "fake");
    eventually(|| async {
        let screen = c.call("worker.read", json!({ "id": id })).await.unwrap();
        screen.as_str().unwrap().contains("Model: fake-worker-9").then_some(())
    })
    .await;
    let second = json!({ "name": "two", "task": "wait" });
    let reply = text_of(&say(&c, chat, &format!("[[show:worker_start {second}]]")).await);
    assert!(reply.contains("the owner set the limit to 1"), "{reply}");
    assert_eq!(
        c.call("worker.list", json!({ "bot_id": bot["id"] })).await.unwrap().as_array().unwrap().len(),
        1
    );
    c.call("worker.stop", json!({ "id": id })).await.unwrap();
    h.stop().await;
}

#[tokio::test]
async fn the_vault_allow_list_narrows_what_a_bot_may_ask_for() {
    let home = tempfile::tempdir().unwrap();
    let h = start(home.path()).await;
    let c = client(&h).await;
    let bot = make_bot(&c, "Courier").await;
    let chat = bot["chat_id"].as_str().unwrap();
    let mut ids = vec![];
    for name in ["Open key", "Shut key"] {
        let e = c
            .call("vault.add", json!({ "kind": "api_key", "name": name, "origin": "http://127.0.0.1:9", "secret": "fake-secret" }))
            .await
            .unwrap();
        ids.push(e["id"].clone());
    }
    c.call("bot.update", json!({ "id": bot["id"], "settings": { "vault_allow": [ids[0]] } })).await.unwrap();
    let listed = text_of(&say(&c, chat, "[[show:vault_list {}]]").await);
    assert!(listed.contains("Open key") && !listed.contains("Shut key"), "{listed}");
    let asked =
        text_of(&say(&c, chat, r#"[[show:vault_request {"entry":"Shut key","reason":"try"}]]"#).await);
    assert!(asked.contains("has not given you access to Shut key"), "{asked}");
    h.stop().await;
}

#[tokio::test]
async fn skills_and_memory_files_are_listed_edited_and_switched() {
    let home = tempfile::tempdir().unwrap();
    let h = start(home.path()).await;
    let c = client(&h).await;
    let bot = make_bot(&c, "Reader").await;
    let chat = bot["chat_id"].as_str().unwrap();
    let id = &bot["id"];

    // Skills: two in the library, given to the bot; one taken away again. Its agent loads them
    // itself, so they are not in the system prompt.
    let mut ids = vec![];
    for (name, text) in [
        ("deploy", "---\nname: deploy\ndescription: How to ship.\n---\n# Deploy\n"),
        ("review", "---\nname: review\ndescription: How to review.\n---\n# Review\n"),
    ] {
        let item = c.call("library.skill.write", json!({ "name": name, "text": text })).await.unwrap();
        assert_eq!(item["assign"], "none");
        c.call("library.toggle", json!({ "id": item["id"], "bot_id": id, "on": true })).await.unwrap();
        ids.push(item["id"].clone());
    }
    c.call("library.toggle", json!({ "id": ids[1], "bot_id": id, "on": false })).await.unwrap();
    let mine = c.call("bot.library", json!({ "bot_id": id })).await.unwrap();
    let on: Vec<&str> = mine["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|i| i["on"] == true && i["item"]["source"] != "builtin")
        .map(|i| i["item"]["name"].as_str().unwrap())
        .collect();
    assert_eq!(on, ["deploy"]);
    let got = c.call("library.get", json!({ "id": ids[0] })).await.unwrap();
    assert_eq!(got["text"], "---\nname: deploy\ndescription: How to ship.\n---\n# Deploy\n");
    assert_eq!(got["item"]["description"], "How to ship.");
    let args = text_of(&say(&c, chat, "[[args]]").await);
    let laid = home.path().join("bots").join(id.as_str().unwrap()).join("agent-skills");
    assert!(args.contains(&format!("--plugin-dir {}", laid.display())), "{args}");
    assert!(laid.join("skills/deploy/SKILL.md").is_file() && !laid.join("skills/review").exists());
    assert!(!args.contains("## Skills"), "{args}");
    assert!(c.call("library.skill.write", json!({ "name": "../x", "text": "" })).await.is_err());
    assert!(c.call("library.skill.write", json!({ "name": "deploy", "text": "x" })).await.is_err(), "taken");

    // Delete: the folder goes, and the bot no longer has it.
    c.call("library.delete", json!({ "id": ids[1] })).await.unwrap();
    assert!(!home.path().join("library/skills/review").exists());
    assert!(c.call("library.get", json!({ "id": ids[1] })).await.is_err());

    // Memory: the main file plus others next to it.
    c.call("memory.write", json!({ "bot_id": id, "text": "- likes tea\n- lives in Lisbon\n" }))
        .await
        .unwrap();
    c.call("memory.write", json!({ "bot_id": id, "name": "people.md", "text": "Ana: sister\n" }))
        .await
        .unwrap();
    let files = c.call("memory.files", json!({ "bot_id": id })).await.unwrap();
    assert_eq!(files.as_array().unwrap().len(), 2);
    assert_eq!((files[0]["main"].as_bool(), files[1]["name"].as_str()), (Some(true), Some("people.md")));
    assert_eq!(
        c.call("memory.read", json!({ "bot_id": id, "name": "people.md" })).await.unwrap(),
        "Ana: sister\n"
    );
    assert_eq!(
        c.call("memory.read", json!({ "bot_id": id })).await.unwrap(),
        "- likes tea\n- lives in Lisbon\n"
    );
    c.call("memory.delete", json!({ "bot_id": id, "name": "people.md" })).await.unwrap();
    assert_eq!(c.call("memory.files", json!({ "bot_id": id })).await.unwrap().as_array().unwrap().len(), 1);
    assert!(c.call("memory.read", json!({ "bot_id": id, "name": "../../etc/passwd" })).await.is_err());
    h.stop().await;
}

#[tokio::test]
async fn cron_preview_and_mcp_test_answer_plainly() {
    let home = tempfile::tempdir().unwrap();
    let h = start(home.path()).await;
    let c = client(&h).await;

    let p = c.call("routine.preview", json!({ "expr": "0 9 * * 1-5", "timezone": "UTC" })).await.unwrap();
    assert_eq!(p["valid"], true);
    assert_eq!(p["words"], "Weekdays at 09:00");
    let next: Vec<i64> = p["next"].as_array().unwrap().iter().map(|v| v.as_i64().unwrap()).collect();
    assert_eq!(next.len(), 3);
    assert!(next[0] < next[1] && next[1] < next[2]);
    let bad = c.call("routine.preview", json!({ "expr": "every day" })).await.unwrap();
    assert_eq!((bad["valid"].as_bool(), bad["next"].as_array().unwrap().len()), (Some(false), 0));

    let ok = c.call("mcp.test", json!({ "command": fake_mcp() })).await.unwrap();
    assert_eq!(ok, json!({ "ok": true, "server": "fake-mcp", "tools": ["ping"], "error": "", "tokens": 24 }));
    let dead = c.call("mcp.test", json!({ "command": "exit 3" })).await.unwrap();
    assert_eq!(dead["ok"], false);
    assert!(!dead["error"].as_str().unwrap().is_empty());
    let nowhere = c.call("mcp.test", json!({ "url": "http://127.0.0.1:9/mcp" })).await.unwrap();
    assert_eq!(nowhere["ok"], false);
    h.stop().await;
}

#[tokio::test]
async fn templates_fill_a_new_bot_and_it_says_hello() {
    let home = tempfile::tempdir().unwrap();
    let h = start(home.path()).await;
    let c = client(&h).await;

    let made = c
        .call(
            "bot.create",
            json!({ "name": "Lookout", "colour": "#ffc857", "kind": "automation", "template": "watcher",
                "approval_mode": "auto", "hello": true }),
        )
        .await
        .unwrap();
    let chat = made["chat_id"].as_str().unwrap();
    assert_eq!(made["approval_mode"], "auto");
    assert!(made["instructions"].as_str().unwrap().contains("only when something changed"));
    // Its routine exists and is paused until the owner switches it on.
    let routines = c.call("routine.list", json!({ "bot_id": made["id"] })).await.unwrap();
    assert_eq!(routines.as_array().unwrap().len(), 1);
    assert_eq!((routines[0]["name"].as_str(), routines[0]["active"].as_bool()), (Some("Check"), Some(false)));
    // The first message in the chat is the agent's hello; the owner said nothing.
    let hello = eventually(|| async {
        let all = c.call("chat.messages", json!({ "chat_id": chat })).await.unwrap();
        let all = all.as_array().cloned().unwrap();
        all.iter().find(|m| m["role"] == "bot" && m["status"] == "done").cloned()
    })
    .await;
    assert_eq!(text_of(&hello), "Hello. I'm ready when you are.");

    // Without `hello` nothing is said; a project manager cannot be made this way.
    let quiet = c
        .call(
            "bot.create",
            json!({ "name": "Quiet", "colour": "#44e3ff", "kind": "personal", "template": "researcher" }),
        )
        .await
        .unwrap();
    assert!(quiet["instructions"].as_str().unwrap().contains("researcher"));
    let none = c.call("chat.messages", json!({ "chat_id": quiet["chat_id"] })).await.unwrap();
    assert!(none.as_array().unwrap().is_empty());
    assert!(
        c.call("bot.create", json!({ "name": "PM", "colour": "#44e3ff", "kind": "project" })).await.is_err()
    );
    h.stop().await;
}

#[tokio::test]
async fn a_routine_can_carry_its_own_approval_mode() {
    let home = tempfile::tempdir().unwrap();
    let h = start(home.path()).await;
    let c = client(&h).await;
    let bot = make_bot(&c, "Nightly").await;
    let chat = bot["chat_id"].as_str().unwrap();
    c.call("chat.subscribe", json!({ "chat_id": chat })).await.unwrap();
    // The bot asks; this routine never does.
    let routine = c
        .call(
            "routine.create",
            json!({ "bot_id": bot["id"], "name": "Tidy", "prompt": r#"[[permission:Write {"file_path":"notes.md"}]]"#,
                "triggers": [{ "type": "cron", "expr": "0 3 * * *" }], "timezone": "UTC", "approval_mode": "never" }),
        )
        .await
        .unwrap();
    assert_eq!(routine["approval_mode"], "never");
    c.call("routine.run", json!({ "id": routine["id"] })).await.unwrap();
    let done = wait_done(&c, chat).await;
    assert!(text_of(&done).contains("Write allowed"), "{}", text_of(&done));
    assert!(block(&done, "approval").is_none());

    // Back to the agent's own mode with null.
    let cleared =
        c.call("routine.update", json!({ "id": routine["id"], "approval_mode": null })).await.unwrap();
    assert_eq!(cleared["approval_mode"], Value::Null);
    assert!(
        c.call("routine.update", json!({ "id": routine["id"], "approval_mode": "sometimes" })).await.is_err()
    );
    h.stop().await;
}

#[tokio::test]
async fn any_hex_colour_is_kept_and_anything_else_is_refused() {
    let home = tempfile::tempdir().unwrap();
    let repo = home.path().join("tint");
    make_repo(&repo);
    let h = start(home.path()).await;
    let c = client(&h).await;
    let bot = c
        .call("bot.create", json!({ "name": "Tint", "colour": "#12AB9f", "kind": "personal" }))
        .await
        .unwrap();
    assert_eq!(bot["colour"], "#12ab9f", "stored in lower case");
    let bot = c.call("bot.update", json!({ "id": bot["id"], "colour": "#f80" })).await.unwrap();
    assert_eq!(bot["colour"], "#ff8800", "the short form is spelled out");
    for bad in ["red", "#12345", "#ggg000", "url(x)", "#123456;background:red"] {
        let e = c.call("bot.update", json!({ "id": bot["id"], "colour": bad })).await.unwrap_err();
        assert!(format!("{e:?}").contains("not a colour"), "{bad}: {e:?}");
        let e = c
            .call("bot.create", json!({ "name": "Bad", "colour": bad, "kind": "personal" }))
            .await
            .unwrap_err();
        assert!(format!("{e:?}").contains("not a colour"), "{bad}: {e:?}");
    }
    let added =
        c.call("project.add", json!({ "path": repo, "colour": "#A1B2C3", "hello": false })).await.unwrap();
    let pid = added["project"]["id"].clone();
    assert_eq!(added["project"]["colour"], "#a1b2c3");
    let p = c.call("project.update", json!({ "id": pid, "colour": "#0f0f0f" })).await.unwrap();
    assert_eq!(p["colour"], "#0f0f0f");
    assert!(c.call("project.update", json!({ "id": pid, "colour": "blue" })).await.is_err());

    // Both survive a restart of the daemon.
    h.stop().await;
    let h = start(home.path()).await;
    let c = client(&h).await;
    let bots = c.call("bot.list", json!({})).await.unwrap();
    let tint = bots.as_array().unwrap().iter().find(|b| b["name"] == "Tint").unwrap();
    assert_eq!(tint["colour"], "#ff8800");
    let projects = c.call("project.list", json!({})).await.unwrap();
    assert_eq!(projects.as_array().unwrap()[0]["colour"], "#0f0f0f");
    h.stop().await;
}

#[tokio::test]
async fn a_bot_reads_its_own_skills_without_asking() {
    let home = tempfile::tempdir().unwrap();
    let h = start(home.path()).await;
    let c = client(&h).await;
    let bot = make_bot(&c, "Reader").await;
    let chat = bot["chat_id"].as_str().unwrap();
    let item = c
        .call(
            "library.skill.write",
            json!({ "text": "---\nname: draw\ndescription: Draw pictures on this computer.\n---\n# Draw\n" }),
        )
        .await
        .unwrap();
    c.call("library.toggle", json!({ "id": item["id"], "bot_id": bot["id"], "on": true })).await.unwrap();
    let args = text_of(&say(&c, chat, "[[args]]").await);
    let skill = home.path().join("library/skills/draw");
    assert!(args.contains(&format!("Read(/{}/**)", skill.display())), "{args}");
    assert!(!args.contains("--add-dir"), "read only: {args}");
    // The owner's own output style is not the agent's.
    assert!(args.contains(r#"--settings {"outputStyle":"default"}"#), "{args}");
    h.stop().await;
}

/// The tools a `--disallowedTools=` argument blocks.
fn blocked(args: &str) -> Vec<String> {
    args.split_whitespace()
        .find_map(|a| a.strip_prefix("--disallowedTools="))
        .map(|l| l.split(',').map(String::from).collect())
        .unwrap_or_default()
}

#[tokio::test]
async fn who_does_the_work_shapes_the_managers_rules_and_tools() {
    let home = tempfile::tempdir().unwrap();
    let repo = tempfile::tempdir().unwrap();
    make_repo(repo.path());
    let h = start(home.path()).await;
    let c = client(&h).await;
    let added =
        c.call("project.add", json!({ "path": repo.path(), "name": "Demo", "hello": false })).await.unwrap();
    let bot = &added["bot"];
    let chat = bot["chat_id"].as_str().unwrap();
    let mode = |m: &str| json!({ "id": bot["id"], "settings": { "work_mode": m } });

    // Auto (the default): small changes itself, workers for the rest, a full brief, follow-ups to the same worker.
    assert_eq!(bot["settings"]["work_mode"], "");
    let args = text_of(&say(&c, chat, "[[args]]").await);
    assert!(args.contains("the owner's setting: you decide"), "{args}");
    assert!(args.contains("Do small, clear changes yourself"), "{args}");
    assert!(args.contains("worker_send"), "{args}");
    assert!(text_of(&say(&c, chat, "[[tools]]").await).contains("worker_start"));
    assert!(!blocked(&args).contains(&"Edit".to_string()), "{args}");

    // Model: no worker tools at all.
    let saved = c.call("bot.update", mode("self")).await.unwrap();
    assert_eq!(saved["settings"]["work_mode"], "self");
    let args = text_of(&say(&c, chat, "[[args]]").await);
    assert!(args.contains("you do it yourself"), "{args}");
    assert!(!args.contains("worker_start"), "{args}");
    assert!(!text_of(&say(&c, chat, "[[tools]]").await).contains("worker_start"));
    let reply = text_of(&say(&c, chat, "[[show:worker_start {\"name\":\"x\",\"task\":\"y\"}]]").await);
    assert!(
        c.call("worker.list", json!({ "bot_id": bot["id"] })).await.unwrap().as_array().unwrap().is_empty(),
        "{reply}"
    );

    // Workers: the manager can't edit files; its workers can.
    c.call("bot.update", mode("workers")).await.unwrap();
    let args = text_of(&say(&c, chat, "[[args]]").await);
    assert!(args.contains("always workers"), "{args}");
    assert!(text_of(&say(&c, chat, "[[tools]]").await).contains("worker_start"));
    for tool in ["Edit", "Write", "MultiEdit", "NotebookEdit"] {
        assert!(blocked(&args).contains(&tool.to_string()), "{tool} blocked: {args}");
    }
    let start = json!({ "name": "w", "task": "[[sleep:3000]]" });
    say(&c, chat, &format!("[[do:worker_start {start}]]")).await;
    let id = c.call("worker.list", json!({ "bot_id": bot["id"] })).await.unwrap()[0]["id"].clone();
    let screen = eventually(|| async {
        let s = c.call("worker.read", json!({ "id": id })).await.unwrap();
        let s = s.as_str().unwrap().to_string();
        s.contains("Working on").then_some(s)
    })
    .await;
    assert!(
        !screen.lines().any(|l| l.starts_with("Blocked:") && l.contains("Edit")),
        "the worker may edit: {screen}"
    );
    c.call("worker.stop", json!({ "id": id })).await.unwrap();

    // Auto again clears the setting; anything else is refused.
    assert_eq!(c.call("bot.update", mode("auto")).await.unwrap()["settings"]["work_mode"], "");
    let e = c.call("bot.update", mode("sometimes")).await.unwrap_err();
    assert!(e.message.contains("work"), "{}", e.message);
    h.stop().await;
}

#[tokio::test]
async fn a_manager_on_the_old_default_instructions_moves_to_the_new_ones() {
    let home = tempfile::tempdir().unwrap();
    let repo = tempfile::tempdir().unwrap();
    make_repo(repo.path());
    let h = start(home.path()).await;
    let c = client(&h).await;
    let added =
        c.call("project.add", json!({ "path": repo.path(), "name": "Demo", "hello": false })).await.unwrap();
    let id = added["bot"]["id"].clone();
    let old = bosund::prompt::PROJECT_MANAGER_BEFORE_WORK_MODE;
    c.call("bot.update", json!({ "id": id, "instructions": old })).await.unwrap();
    let own = make_bot(&c, "Own words").await;
    c.call("bot.update", json!({ "id": own["id"], "instructions": "never write code yourself, ever" }))
        .await
        .unwrap();
    h.stop().await;

    let h = start(home.path()).await;
    let c = client(&h).await;
    let bot = c.call("bot.get", json!({ "id": id })).await.unwrap();
    assert_eq!(bot["instructions"], bosund::prompt::PROJECT_MANAGER);
    let kept = c.call("bot.get", json!({ "id": own["id"] })).await.unwrap();
    assert_eq!(kept["instructions"], "never write code yourself, ever", "the owner's own words stay");
    h.stop().await;
}
