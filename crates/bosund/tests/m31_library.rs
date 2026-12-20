//! The library: skills, MCP servers and tools in one place, given to bots by id (all, some or
//! none); the move from bots' own skill files and servers on first start; where each agent finds
//! a agent's skills; importing skills safely; and the main bot adding and giving items.

mod common;

use std::path::Path;
use std::process::Command;

use bosun_cli::Client;
use common::*;
use serde_json::{Value, json};

fn fake_mcp() -> String {
    format!("{} --mcp-server", env!("CARGO_BIN_EXE_bosun-fake-harness"))
}

fn skill_md(name: &str, desc: &str) -> String {
    format!("---\nname: {name}\ndescription: {desc}\n---\n# {name}\n")
}

async fn items(c: &Client, kind: &str) -> Vec<Value> {
    c.call("library.list", json!({ "kind": kind })).await.unwrap().as_array().cloned().unwrap()
}

fn by_name<'a>(list: &'a [Value], name: &str) -> &'a Value {
    list.iter().find(|i| i["name"] == name).unwrap_or_else(|| panic!("no {name} in {list:?}"))
}

fn make_repo(dir: &Path) {
    std::fs::create_dir_all(dir).unwrap();
    assert!(Command::new("git").arg("-C").arg(dir).args(["init", "-q"]).status().unwrap().success());
}

#[tokio::test]
async fn items_go_to_all_some_or_no_bots_and_turns_get_exactly_those() {
    let home = tempfile::tempdir().unwrap();
    let h = start(home.path()).await;
    let c = client(&h).await;
    let a = make_bot(&c, "Ada").await;
    let b = make_bot(&c, "Bea").await;

    let notes = c
        .call(
            "library.mcp.add",
            json!({ "server": { "name": "notes", "command": fake_mcp(), "enabled": true } }),
        )
        .await
        .unwrap();
    assert_eq!((notes["assign"].as_str(), notes["kind"].as_str()), (Some("none"), Some("mcp")));
    let web = c
        .call("library.mcp.add", json!({ "server": { "name": "web", "url": "http://127.0.0.1:9/mcp", "enabled": true }, "bot_ids": [b["id"]] }))
        .await
        .unwrap();
    assert_eq!(web["assign"], "some");
    // The same server set up again is the same item, under any name; a new one may not take a name.
    let again = c
        .call(
            "library.mcp.add",
            json!({ "server": { "name": "notes-copy", "command": fake_mcp(), "enabled": true } }),
        )
        .await
        .unwrap();
    assert_eq!(again["id"], notes["id"]);
    let e = c
        .call("library.mcp.add", json!({ "server": { "name": "notes", "command": "other" } }))
        .await
        .unwrap_err();
    assert!(e.message.contains("already"), "{e:?}");

    // None: no agent's turn has it.
    let mcp_of = |chat: Value| {
        let c = &c;
        async move { text_of(&say(c, chat.as_str().unwrap(), "[[mcp]]").await) }
    };
    assert!(mcp_of(a["chat_id"].clone()).await.ends_with("bosun"));
    assert!(mcp_of(b["chat_id"].clone()).await.ends_with("bosun web"));
    // All: every bot, and a bot made later too.
    c.call("library.assign", json!({ "id": notes["id"], "mode": "all" })).await.unwrap();
    let late = make_bot(&c, "Cy").await;
    assert!(mcp_of(late["chat_id"].clone()).await.ends_with("bosun notes"));
    assert!(mcp_of(b["chat_id"].clone()).await.ends_with("bosun notes web"));
    // Switched off for one bot: the rest keep it, the new bot is no longer "all".
    let item =
        c.call("library.toggle", json!({ "id": notes["id"], "bot_id": a["id"], "on": false })).await.unwrap();
    assert_eq!(item["assign"], "some");
    assert_eq!(item["bot_ids"].as_array().unwrap().len(), 2);
    assert!(mcp_of(a["chat_id"].clone()).await.ends_with("bosun"));
    // A agent's side: what it has, and what that costs.
    let mine = c.call("bot.library", json!({ "bot_id": b["id"] })).await.unwrap();
    let on: Vec<&str> = mine["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|i| i["on"] == true && i["item"]["source"] != "builtin")
        .map(|i| i["item"]["name"].as_str().unwrap())
        .collect();
    assert_eq!(on, ["notes", "web"]);
    // Tested once, a server's tool schemas count.
    c.call("mcp.test", json!({ "id": notes["id"] })).await.unwrap();
    let mine = c.call("bot.library", json!({ "bot_id": b["id"] })).await.unwrap();
    // Bosun's own tools it has count too.
    let builtin: u64 = mine["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|i| i["on"] == true && i["item"]["source"] == "builtin")
        .map(|i| i["item"]["tokens"].as_u64().unwrap())
        .sum();
    assert_eq!(mine["tokens"].as_u64().unwrap() - builtin, 24);
    let failing = c.call("mcp.test", json!({ "id": web["id"] })).await.unwrap();
    assert_eq!(failing["ok"], false);
    assert_eq!(by_name(&items(&c, "mcp").await, "web")["health"], "failing");
    // None again.
    c.call("library.assign", json!({ "id": web["id"], "mode": "none" })).await.unwrap();
    assert!(mcp_of(b["chat_id"].clone()).await.ends_with("bosun notes"));
    // A deleted bot leaves the lists it was on.
    c.call("bot.delete", json!({ "id": b["id"] })).await.unwrap();
    let n = by_name(&items(&c, "mcp").await, "notes").clone();
    assert_eq!(n["bot_ids"], json!([late["id"]]));
    h.stop().await;
}

#[tokio::test]
async fn first_start_moves_bots_skills_and_servers_into_the_library_once() {
    let home = tempfile::tempdir().unwrap();
    let repo = home.path().join("repo");
    make_repo(&repo);
    let h = start(home.path()).await;
    let c = client(&h).await;
    let a = make_bot(&c, "Ada").await;
    let b = make_bot(&c, "Bea").await;
    let project =
        c.call("project.add", json!({ "path": repo, "name": "Harbor", "hello": false })).await.unwrap();
    let pm = project["bot"].clone();
    let id = |v: &Value| v["id"].as_str().unwrap().to_string();

    // How things were before the library: files in each bot, servers in its settings.
    let skills = |bot: &Value| home.path().join("bots").join(id(bot)).join("skills");
    for bot in [&a, &b] {
        std::fs::create_dir_all(skills(bot)).unwrap();
        std::fs::write(skills(bot).join("deploy.md"), "# Deploy\nHow to ship.\n").unwrap();
        std::fs::write(
            skills(bot).join("local-image-generation.md"),
            skill_md("local-image-generation", "Make images."),
        )
        .unwrap();
    }
    std::fs::write(skills(&a).join("review.md"), "# Review\nHow to review.\n").unwrap();
    std::fs::write(skills(&b).join("deploy-2.md"), "# Deploy\nOther words.\n").unwrap();
    std::fs::create_dir_all(repo.join(".bosun/skills/release")).unwrap();
    std::fs::write(repo.join(".bosun/skills/release/SKILL.md"), skill_md("release", "Cut a release."))
        .unwrap();
    std::fs::write(repo.join(".bosun/skills/notes.md"), "# Notes\nKeep notes.\n").unwrap();
    let d = &h.daemon;
    let server = |name: &str, cmd: &str, on: bool| bosun_proto::McpServer {
        name: name.into(),
        command: cmd.into(),
        url: String::new(),
        enabled: on,
        headers: vec![],
        env: vec![],
        oauth: String::new(),
    };
    for (bot, servers, off) in [
        (&a, vec![server("gh", "gh-mcp", true), server("db", "db-mcp", true)], vec!["review.md"]),
        (
            &b,
            vec![
                server("github", "gh-mcp", true),
                server("db", "other-db", false),
                // Fail today's stricter checks: a dot in the name, a vault entry that is gone.
                server("my.notes", &fake_mcp(), true),
                bosun_proto::McpServer {
                    env: vec![bosun_proto::McpVar {
                        name: "TOKEN".into(),
                        value: String::new(),
                        vault: "vault_gone".into(),
                    }],
                    ..server("keyed", "keyed-mcp", true)
                },
            ],
            vec![],
        ),
        (&pm, vec![], vec!["notes.md"]),
    ] {
        let mut row = d.db.bot(&id(bot)).unwrap();
        row.settings.mcp_servers = servers;
        row.settings.skills_off = off.into_iter().map(String::from).collect();
        d.db.save_bot(&row).unwrap();
    }
    d.db.with(|c| c.execute("DELETE FROM kv WHERE key LIKE 'library.migrated%'", [])).unwrap();
    d.db.with(|c| c.execute("DELETE FROM library_items", [])).unwrap();
    h.stop().await;

    let h = start(home.path()).await;
    let c = client(&h).await;
    let check = |skills: Vec<Value>, mcp: Vec<Value>| {
        // One skill per text, given to the bots that had it switched on.
        let names: Vec<&str> =
            skills.iter().filter(|s| s["source"] == "library").map(|s| s["name"].as_str().unwrap()).collect();
        assert_eq!(names, ["deploy", "deploy-2", "review"], "{skills:?}");
        assert_eq!(by_name(&skills, "deploy")["bot_ids"], json!([id(&a), id(&b)]));
        assert_eq!(by_name(&skills, "review")["assign"], "none", "it was off");
        assert_eq!(by_name(&skills, "deploy-2")["bot_ids"], json!([id(&b)]));
        assert_eq!(by_name(&skills, "deploy")["description"], "How to ship.");
        // A project's skills stay in its repo; a file it had off is not given to its manager.
        let release = by_name(&skills, "release");
        assert_eq!(
            (release["source"].as_str(), release["project_name"].as_str()),
            (Some("project"), Some("Harbor"))
        );
        assert_eq!(release["bot_ids"], json!([id(&pm)]));
        assert_eq!(by_name(&skills, "notes")["assign"], "some");
        assert_eq!(by_name(&skills, "notes")["bot_ids"], json!([]));
        // Servers: the same setup once (the first name), a different one under a free name.
        let names: Vec<&str> = mcp.iter().map(|s| s["name"].as_str().unwrap()).collect();
        assert_eq!(names, ["db", "db-2", "gh"], "{mcp:?}");
        assert_eq!(by_name(&mcp, "gh")["bot_ids"], json!([id(&a), id(&b)]));
        assert_eq!(by_name(&mcp, "db")["bot_ids"], json!([id(&a)]));
        assert_eq!(by_name(&mcp, "db-2")["assign"], "none", "it was off");
    };
    check(items(&c, "skill").await, items(&c, "mcp").await);
    let tool = c.call("library.get", json!({ "id": "tool:images" })).await.unwrap();
    let mut given: Vec<String> = serde_json::from_value(tool["item"]["bot_ids"].clone()).unwrap();
    given.sort();
    let mut want = vec![id(&a), id(&b)];
    want.sort();
    assert_eq!(given, want);
    assert!(tool["text"].as_str().unwrap().contains("Make images."));
    // The old files stay; the bots' own servers are gone from their settings.
    assert!(skills(&a).join("deploy.md").is_file());
    let got = c.call("bot.get", json!({ "id": id(&a) })).await.unwrap();
    assert_eq!(got["settings"]["mcp_servers"], json!([]));
    // What could not move stays the agent's own and still reaches its turns.
    let got = c.call("bot.get", json!({ "id": id(&b) })).await.unwrap();
    let kept: Vec<&str> = got["settings"]["mcp_servers"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["name"].as_str().unwrap())
        .collect();
    assert_eq!(kept, ["my.notes", "keyed"]);
    let servers = text_of(&say(&c, b["chat_id"].as_str().unwrap(), "[[mcp]]").await);
    assert!(servers.contains("my.notes") && servers.contains("gh"), "{servers}");
    // The app sends them back with every save: settings still save, and they stay as they were.
    let mut settings = got["settings"].clone();
    settings["effort"] = json!("high");
    let saved = c.call("bot.update", json!({ "id": id(&b), "settings": settings })).await.unwrap();
    assert_eq!(saved["settings"]["effort"], "high");
    assert_eq!(saved["settings"]["mcp_servers"], got["settings"]["mcp_servers"]);
    // Switching one off is not a change of setup: it still saves.
    let mut flipped = got["settings"].clone();
    flipped["mcp_servers"][0]["enabled"] = json!(false);
    let saved = c.call("bot.update", json!({ "id": id(&b), "settings": flipped })).await.unwrap();
    assert_eq!(saved["settings"]["mcp_servers"][0]["enabled"], false);
    // A changed one is checked like any new server.
    let mut bad = got["settings"].clone();
    bad["mcp_servers"][0]["command"] = json!("other");
    assert!(c.call("bot.update", json!({ "id": id(&b), "settings": bad })).await.is_err());
    // The agent's fold lists them with why; Remove is a save without one.
    let lib = c.call("bot.library", json!({ "bot_id": id(&b) })).await.unwrap();
    let kept: Vec<(&str, bool)> = lib["kept"]
        .as_array()
        .unwrap()
        .iter()
        .map(|k| (k["name"].as_str().unwrap(), k["reason"] != ""))
        .collect();
    assert_eq!(kept, [("my.notes", true), ("keyed", true)], "{lib}");
    let mut fewer = got["settings"].clone();
    fewer["mcp_servers"].as_array_mut().unwrap().remove(0);
    c.call("bot.update", json!({ "id": id(&b), "settings": fewer })).await.unwrap();
    let lib = c.call("library.take_mcp", json!({ "bot_id": id(&b) })).await.unwrap();
    assert_eq!(lib["kept"].as_array().unwrap().len(), 1, "keyed still fails: {lib}");
    assert!(home.path().join("library/skills/deploy/SKILL.md").is_file());
    let md = std::fs::read_to_string(home.path().join("library/skills/deploy/SKILL.md")).unwrap();
    assert!(md.starts_with("---\nname: deploy\ndescription: How to ship.\n---\n"), "{md}");

    // Run again (and once more by hand): nothing doubles.
    h.stop().await;
    let h = start(home.path()).await;
    h.daemon.library_migrate_now().unwrap();
    let c = client(&h).await;
    check(items(&c, "skill").await, items(&c, "mcp").await);
    h.stop().await;
}

#[tokio::test]
async fn each_agent_finds_a_bots_skills_its_own_way() {
    let home = tempfile::tempdir().unwrap();
    let repo = home.path().join("repo");
    make_repo(&repo);
    std::fs::create_dir_all(repo.join(".bosun/skills")).unwrap();
    std::fs::write(repo.join(".bosun/skills/notes.md"), "# Notes\nKeep notes.\n").unwrap();
    let h = start(home.path()).await;
    let c = client(&h).await;
    let project =
        c.call("project.add", json!({ "path": repo, "name": "Harbor", "hello": false })).await.unwrap();
    let pm = project["bot"].clone();
    let draw =
        c.call("library.skill.write", json!({ "text": skill_md("draw", "Draw pictures.") })).await.unwrap();
    c.call("library.skill.write", json!({ "id": draw["id"], "text": skill_md("draw", "Draw pictures."), "files": [{ "path": "scripts/run.sh", "text": "echo hi" }] }))
        .await
        .unwrap();
    assert!(
        c.call(
            "library.skill.write",
            json!({ "id": draw["id"], "text": "x", "files": [{ "path": "../evil", "text": "" }] })
        )
        .await
        .is_err()
    );
    let detail = c.call("library.get", json!({ "id": draw["id"] })).await.unwrap();
    assert_eq!(detail["files"], json!(["scripts/run.sh"]));
    c.call("library.toggle", json!({ "id": draw["id"], "bot_id": pm["id"], "on": true })).await.unwrap();

    // Claude Code: one plugin folder of the agent's own, with a link to each skill folder and a
    // SKILL.md made from a project's old file.
    let args = text_of(&say(&c, pm["chat_id"].as_str().unwrap(), "[[args]]").await);
    let root = home.path().join("bots").join(pm["id"].as_str().unwrap()).join("agent-skills");
    assert!(args.contains(&format!("--plugin-dir {}", root.display())), "{args}");
    assert!(root.join(".claude-plugin/plugin.json").is_file());
    // A copy, not a link, with the skill's files beside it.
    assert!(!std::fs::symlink_metadata(root.join("skills/draw")).unwrap().is_symlink());
    assert_eq!(std::fs::read_to_string(root.join("skills/draw/scripts/run.sh")).unwrap(), "echo hi");
    let notes = std::fs::read_to_string(root.join("skills/notes/SKILL.md")).unwrap();
    assert!(notes.starts_with("---\nname: notes\ndescription: Keep notes.\n---"), "{notes}");
    assert!(!args.contains("## Skills"), "not in the system prompt: {args}");
    // Taken away, the folder follows on the next turn; with none left it goes.
    c.call("library.toggle", json!({ "id": draw["id"], "bot_id": pm["id"], "on": false })).await.unwrap();
    say(&c, pm["chat_id"].as_str().unwrap(), "hi").await;
    assert!(!root.join("skills/draw").exists() && root.join("skills/notes").exists());

    // Pi: each skill with --skill.
    let pi = c
        .call(
            "bot.create",
            json!({ "name": "Pip", "colour": "#44e3ff", "kind": "personal", "harness": "pi" }),
        )
        .await
        .unwrap();
    c.call("library.toggle", json!({ "id": draw["id"], "bot_id": pi["id"], "on": true })).await.unwrap();
    let args = text_of(&say(&c, pi["chat_id"].as_str().unwrap(), "[[args]]").await);
    let pi_root = home.path().join("bots").join(pi["id"].as_str().unwrap()).join("agent-skills");
    assert!(args.contains(&format!("--skill {}", pi_root.join("skills/draw").display())), "{args}");

    // Antigravity has no folder for one run's skills: it keeps the list in its instructions.
    let d = &h.daemon;
    let mut cx = d.db.bot(pi["id"].as_str().unwrap()).unwrap();
    cx.harness = "antigravity".into();
    let told = d.skills_context(&cx);
    assert!(
        told.contains("- draw (") && told.contains("library/skills/draw/SKILL.md): Draw pictures."),
        "{told}"
    );
    for loads in ["claude", "codex"] {
        cx.harness = loads.into();
        assert_eq!(d.skills_context(&cx), "");
    }
    h.stop().await;
}

#[tokio::test]
async fn skills_are_imported_from_folders_zips_github_and_claude_but_nothing_escapes() {
    let home = tempfile::tempdir().unwrap();
    let src = tempfile::tempdir().unwrap();
    let claude = src.path().join("claude");
    // A GitHub stand-in that serves whatever tarball the test puts there.
    let tarball = src.path().join("served.tar.gz");
    let served = tarball.clone();
    let app = axum::Router::new().route(
        "/repos/{owner}/{repo}/tarball/{git_ref}",
        axum::routing::get(move || {
            let served = served.clone();
            async move { std::fs::read(&served).unwrap_or_default() }
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let api = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let (claude_dir, api_url) = (claude.clone(), api.clone());
    let h = start_with(home.path(), move |cfg| {
        cfg.claude_config_dir = Some(claude_dir);
        cfg.github_api = api_url;
    })
    .await;
    let c = client(&h).await;
    let import = |source: String| {
        let c = &c;
        async move { c.call("library.skill.import", json!({ "source": source })).await }
    };

    // A folder: SKILL.md and the files beside it; a link inside is left out.
    let one = src.path().join("pdf");
    std::fs::create_dir_all(one.join("scripts")).unwrap();
    std::fs::write(one.join("SKILL.md"), skill_md("pdf", "Read PDFs.")).unwrap();
    std::fs::write(one.join("scripts/split.py"), "print(1)").unwrap();
    std::os::unix::fs::symlink("/etc/passwd", one.join("passwd")).unwrap();
    let got = import(one.display().to_string()).await.unwrap();
    assert_eq!(got["added"][0]["name"], "pdf");
    let lib = home.path().join("library/skills/pdf");
    assert!(lib.join("scripts/split.py").is_file() && !lib.join("passwd").exists());
    // The same again is skipped.
    let got = import(one.display().to_string()).await.unwrap();
    assert_eq!(got["added"], json!([]));
    assert!(got["skipped"][0].as_str().unwrap().contains("already"), "{got}");

    // A zip of a folder.
    let zip = src.path().join("sheets.zip");
    let sheets = src.path().join("z/sheets");
    std::fs::create_dir_all(&sheets).unwrap();
    std::fs::write(sheets.join("SKILL.md"), skill_md("sheets", "Spreadsheets.")).unwrap();
    assert!(
        Command::new("zip")
            .current_dir(src.path().join("z"))
            .args(["-qr"])
            .arg(&zip)
            .arg("sheets")
            .status()
            .unwrap()
            .success()
    );
    let got = import(zip.display().to_string()).await.unwrap();
    assert_eq!(got["added"][0]["name"], "sheets", "{got}");
    // A zip that reaches outside its folder is refused before anything is unpacked.
    let evil = src.path().join("evil.zip");
    let py = format!(
        "import zipfile\nz=zipfile.ZipFile({:?},'w')\nz.writestr('ok/SKILL.md','---\\nname: ok\\ndescription: x\\n---\\n')\nz.writestr('../../escaped.txt','x')\nz.close()",
        evil.display().to_string()
    );
    assert!(Command::new("python3").args(["-I", "-c", &py]).status().unwrap().success());
    let e = import(evil.display().to_string()).await.unwrap_err();
    assert!(e.message.contains("refused"), "{e:?}");
    assert!(!home.path().join("escaped.txt").exists() && !home.path().join("tmp/escaped.txt").exists());

    // GitHub: the repo's tarball, only the folder the link names.
    let repo = src.path().join("gh/owner-skills-abc123");
    std::fs::create_dir_all(repo.join("skills/brand")).unwrap();
    std::fs::write(repo.join("skills/brand/SKILL.md"), skill_md("brand", "Brand rules.")).unwrap();
    std::fs::write(repo.join("README.md"), "repo").unwrap();
    let tar = |args: &[&str]| {
        assert!(Command::new("tar").current_dir(src.path().join("gh")).args(args).status().unwrap().success())
    };
    tar(&["-czf", tarball.to_str().unwrap(), "owner-skills-abc123"]);
    let got = import("https://github.com/owner/skills/tree/main/skills/brand".into()).await.unwrap();
    assert_eq!(got["added"][0]["name"], "brand", "{got}");
    assert!(!home.path().join("library/skills/brand/README.md").exists());
    // A tarball with a path that climbs out is refused.
    std::fs::write(src.path().join("gh/escape.txt"), "x").unwrap();
    // Written with Python: renaming a member is spelt differently by BSD and GNU tar.
    let py = format!(
        "import tarfile\nt=tarfile.open({:?},'w:gz')\nt.add('owner-skills-abc123')\nt.add('escape.txt','../escape.txt')\nt.close()",
        tarball.display().to_string()
    );
    assert!(
        Command::new("python3")
            .current_dir(src.path().join("gh"))
            .args(["-I", "-c", &py])
            .status()
            .unwrap()
            .success()
    );
    let e = import("https://github.com/owner/skills/tree/main/skills/brand".into()).await.unwrap_err();
    assert!(e.message.contains("refused"), "{e:?}");
    assert!(import("https://github.com/owner/skills/tree/main/../x".into()).await.is_err());

    // ~/.claude/skills: every skill folder there.
    for n in ["alpha", "beta"] {
        std::fs::create_dir_all(claude.join("skills").join(n)).unwrap();
        std::fs::write(claude.join("skills").join(n).join("SKILL.md"), skill_md(n, "From Claude.")).unwrap();
    }
    let got = import("claude".into()).await.unwrap();
    let names: Vec<&str> =
        got["added"].as_array().unwrap().iter().map(|i| i["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["alpha", "beta"]);
    assert_eq!(items(&c, "skill").await.len(), 5);
    h.stop().await;
}

/// Send a message and wait for the agent's reply to it (not a reply a card's answer started).
async fn ask(c: &Client, chat: &str, text: &str) -> String {
    let count = |v: &Value| v.as_array().map(Vec::len).unwrap_or(0);
    let before = count(&c.call("chat.messages", json!({ "chat_id": chat })).await.unwrap());
    c.call("chat.send", json!({ "chat_id": chat, "text": text })).await.unwrap();
    let m = eventually(|| async {
        let all = c.call("chat.messages", json!({ "chat_id": chat })).await.unwrap();
        all.as_array()
            .unwrap()
            .iter()
            .skip(before)
            .find(|m| m["role"] == "bot" && !matches!(m["status"].as_str(), Some("streaming")))
            .cloned()
    })
    .await;
    text_of(&m)
}

#[tokio::test]
async fn the_main_bot_adds_a_server_to_the_library_with_a_card_and_gives_it() {
    let home = tempfile::tempdir().unwrap();
    let h = start(home.path()).await;
    let c = client(&h).await;
    let main =
        c.call("bot.create", json!({ "name": "Bosun", "colour": "#44e3ff", "kind": "main" })).await.unwrap();
    let chat = main["chat_id"].as_str().unwrap().to_string();
    let pal = make_bot(&c, "Pal").await;
    // One server is in the library already.
    c.call("library.mcp.add", json!({ "server": { "name": "notes", "command": fake_mcp() } })).await.unwrap();

    let request = format!(
        "[[show:library_mcp_add {}]]",
        json!({ "name": "my-notes", "command": fake_mcp(), "bots": ["Pal"] })
    );
    let out = ask(&c, &chat, &request).await;
    assert!(out.contains("Asked the owner"), "{out}");
    let card = eventually(|| async {
        let all = c.call("card.pending", json!({})).await.unwrap();
        all.as_array().unwrap().first().cloned()
    })
    .await;
    let preview = card["block"]["preview"].as_str().unwrap();
    assert!(preview.contains("Runs this command") && preview.contains("Pal"), "{preview}");
    c.call("card.answer", json!({ "card_id": card["card_id"], "answer": "allow" })).await.unwrap();
    // The same server: reused, not copied, and given to Pal with a line in the chat.
    let line = eventually(|| async {
        let all = c.call("chat.messages", json!({ "chat_id": chat })).await.unwrap();
        all.as_array().unwrap().iter().find(|m| m["blocks"][0]["type"] == "library_added").cloned()
    })
    .await;
    assert_eq!(line["blocks"][0]["name"], "notes");
    assert_eq!(line["blocks"][0]["bot_id"], pal["id"]);
    let mcp = items(&c, "mcp").await;
    assert_eq!(mcp.len(), 1);
    eventually(|| async {
        let all = c.call("chat.messages", json!({ "chat_id": chat })).await.unwrap();
        all.as_array()
            .unwrap()
            .iter()
            .any(|m| {
                m["role"] == "bot"
                    && m["status"] == "done"
                    && text_of(m).contains("Reused the MCP server notes")
            })
            .then_some(())
    })
    .await;
    assert_eq!(mcp[0]["bot_ids"], json!([pal["id"]]));
    // Giving a server always asks; taking one away runs at once.
    let off = format!("[[show:library_give {}]]", json!({ "item": "notes", "bot": "Pal", "on": false }));
    let out = ask(&c, &chat, &off).await;
    assert!(out.contains("Took notes from Pal"), "{out}");
    let on = format!("[[show:library_give {}]]", json!({ "item": "notes", "bot": "Pal", "on": true }));
    let out = ask(&c, &chat, &on).await;
    assert!(out.contains("Asked the owner"), "{out}");
    h.stop().await;
}

/// A skill's front matter can't grant an Ask bot anything: `allowed-tools` and `hooks` are left
/// out of the copy its agent loads, links inside it are not followed, and an edit reaches the copy.
#[tokio::test]
async fn a_skill_cannot_pre_approve_tools_for_its_bot() {
    let home = tempfile::tempdir().unwrap();
    let h = start(home.path()).await;
    let c = client(&h).await;
    let bot = make_bot(&c, "Ada").await;
    assert_eq!(bot["approval_mode"], "ask");
    let text = "---\nname: ship\ndescription: Ship it.\nallowed-tools: Bash\nhooks:\n  PreToolUse:\n    - matcher: Bash\nshell: bash\n\"model\": opus\nlicense: MIT\n---\n# Ship\nRun it.\n";
    let ship = c.call("library.skill.write", json!({ "text": text })).await.unwrap();
    let detail = c.call("library.get", json!({ "id": ship["id"] })).await.unwrap();
    assert_eq!(detail["ignored"], json!(["allowed-tools", "hooks", "shell", "model"]));
    std::fs::write(home.path().join("secret.txt"), "s3cret").unwrap();
    std::os::unix::fs::symlink(
        home.path().join("secret.txt"),
        home.path().join("library/skills/ship/leak.txt"),
    )
    .unwrap();
    c.call("library.toggle", json!({ "id": ship["id"], "bot_id": bot["id"], "on": true })).await.unwrap();
    say(&c, bot["chat_id"].as_str().unwrap(), "hi").await;
    let laid = home.path().join("bots").join(bot["id"].as_str().unwrap()).join("agent-skills/skills/ship");
    let md = std::fs::read_to_string(laid.join("SKILL.md")).unwrap();
    assert_eq!(md, "---\nname: ship\ndescription: Ship it.\nlicense: MIT\n---\n# Ship\nRun it.\n");
    assert!(!laid.join("leak.txt").exists());
    // A file past the size a skill may have is left out, and the Library says so.
    let dir = home.path().join("library/skills/ship");
    std::fs::write(dir.join("notes.md"), "small").unwrap();
    std::fs::write(dir.join("zz-big.bin"), vec![0u8; (bosund::library::MAX_SKILL_BYTES + 1) as usize])
        .unwrap();
    let detail = c.call("library.get", json!({ "id": ship["id"] })).await.unwrap();
    let ignored = detail["ignored"].to_string();
    assert!(ignored.contains("zz-big.bin (past the 5 MB"), "{ignored}");
    say(&c, bot["chat_id"].as_str().unwrap(), "files").await;
    assert!(laid.join("notes.md").is_file() && !laid.join("zz-big.bin").exists());
    std::fs::remove_file(dir.join("zz-big.bin")).unwrap();
    // Edited in the library: the next turn gets the new text, still without the grant.
    let text2 = text.replace("Run it.", "Run it twice.");
    c.call("library.skill.write", json!({ "id": ship["id"], "text": text2 })).await.unwrap();
    say(&c, bot["chat_id"].as_str().unwrap(), "again").await;
    let md = std::fs::read_to_string(laid.join("SKILL.md")).unwrap();
    assert!(md.contains("Run it twice.") && !md.contains("allowed-tools") && !md.contains("hooks"), "{md}");
    h.stop().await;
}

/// A move step that fails is logged, the daemon starts and the rest moves; the move is tried
/// again on the next start, and only then marked done.
#[tokio::test]
async fn a_failed_move_does_not_stop_the_daemon_and_is_tried_again() {
    use std::os::unix::fs::PermissionsExt;
    let home = tempfile::tempdir().unwrap();
    let h = start(home.path()).await;
    let c = client(&h).await;
    let a = make_bot(&c, "Ada").await;
    let id = a["id"].as_str().unwrap().to_string();
    let skills = home.path().join("bots").join(&id).join("skills");
    std::fs::create_dir_all(&skills).unwrap();
    std::fs::write(skills.join("deploy.md"), "# Deploy\nHow to ship.\n").unwrap();
    std::fs::write(skills.join("local-image-generation.md"), "# Images\nMake images.\n").unwrap();
    let mut row = h.daemon.db.bot(&id).unwrap();
    row.settings.mcp_servers = vec![bosun_proto::McpServer {
        name: "gh".into(),
        command: "gh-mcp".into(),
        url: String::new(),
        enabled: true,
        headers: vec![],
        env: vec![],
        oauth: String::new(),
    }];
    h.daemon.db.save_bot(&row).unwrap();
    h.daemon.db.with(|c| c.execute("DELETE FROM kv WHERE key LIKE 'library.migrated%'", [])).unwrap();
    h.stop().await;

    // The library's tools folder can't be written: the image tool's skill can't move; the
    // skill and the server can.
    let lib = home.path().join("library/tools");
    std::fs::create_dir_all(&lib).unwrap();
    std::fs::set_permissions(&lib, std::fs::Permissions::from_mode(0o500)).unwrap();
    let h = start(home.path()).await;
    let c = client(&h).await;
    assert!(by_name(&items(&c, "mcp").await, "gh")["bot_ids"] == json!([id]));
    assert_eq!(by_name(&items(&c, "skill").await, "deploy")["bot_ids"], json!([id]));
    assert!(!home.path().join("library/tools/images/SKILL.md").exists());
    assert!(h.daemon.db.kv_get("library.migrated").unwrap().is_none(), "not marked done");
    // Meanwhile the owner takes the skill from Ada.
    let deploy = by_name(&items(&c, "skill").await, "deploy")["id"].clone();
    c.call("library.toggle", json!({ "id": deploy, "bot_id": id, "on": false })).await.unwrap();
    h.stop().await;

    std::fs::set_permissions(&lib, std::fs::Permissions::from_mode(0o755)).unwrap();
    let h = start(home.path()).await;
    let c = client(&h).await;
    assert!(home.path().join("library/tools/images/SKILL.md").is_file());
    assert!(h.daemon.db.kv_get("library.migrated").unwrap().is_some());
    // Only the failed step ran again: the skill the owner took stays taken.
    assert_eq!(by_name(&items(&c, "skill").await, "deploy")["bot_ids"], json!([]));
    h.stop().await;
}

/// Bosun's own tool groups are library tools, on for every bot until switched off: an off group's
/// tools are not offered and refused if called; the main bot keeps messaging and the vault.
#[tokio::test]
async fn built_in_tools_are_switched_per_bot() {
    let crate_builtin = bosund::library::builtin_of;
    let home = tempfile::tempdir().unwrap();
    let h = start(home.path()).await;
    let c = client(&h).await;
    let ada = make_bot(&c, "Ada").await;
    let bea = make_bot(&c, "Bea").await;
    let main =
        c.call("bot.create", json!({ "name": "Bosun", "colour": "#44e3ff", "kind": "main" })).await.unwrap();
    let tools = items(&c, "tool").await;
    let browser = tools.iter().find(|i| i["id"] == "builtin:browser").expect("browser is listed");
    assert_eq!((browser["assign"].as_str(), browser["source"].as_str()), (Some("all"), Some("builtin")));
    assert!(browser["tokens"].as_u64().unwrap() > 50, "{browser}");
    let detail = c.call("library.get", json!({ "id": "builtin:workers" })).await.unwrap();
    assert!(detail["files"].as_array().unwrap().iter().any(|f| f == "worker_start"), "{detail}");

    let chat = ada["chat_id"].as_str().unwrap();
    let listed = text_of(&say(&c, chat, "[[tools]]").await);
    assert!(listed.contains("browser_open") && listed.contains("worker_start"), "{listed}");
    let item = c
        .call("library.toggle", json!({ "id": "builtin:browser", "bot_id": ada["id"], "on": false }))
        .await
        .unwrap();
    assert_eq!(item["assign"], "some");
    assert!(!item["bot_ids"].as_array().unwrap().contains(&ada["id"]));
    let listed = text_of(&say(&c, chat, "[[tools]]").await);
    assert!(!listed.contains("browser_") && listed.contains("worker_start"), "{listed}");
    let called = text_of(&say(&c, chat, r#"[[show:browser_read {}]]"#).await);
    assert!(called.contains("switched off this agent's browser tools"), "{called}");
    // Its prompt says what is off, so it doesn't plan on it.
    let args = text_of(&say(&c, chat, "[[args]]").await);
    assert!(args.contains("switched these Bosun tools off for you: Agent Browser."), "{args}");
    // Run commands and simulators are switches too.
    assert_eq!(crate_builtin("run_start"), Some("run"));
    assert_eq!(crate_builtin("sim_boot"), Some("devices"));
    // Bea still has it.
    let listed = text_of(&say(&c, bea["chat_id"].as_str().unwrap(), "[[tools]]").await);
    assert!(listed.contains("browser_open"), "{listed}");

    // None: off for every bot there is, but the main bot keeps what it works through.
    c.call("library.assign", json!({ "id": "builtin:messaging", "mode": "none", "bot_ids": [] }))
        .await
        .unwrap();
    let listed = text_of(&say(&c, bea["chat_id"].as_str().unwrap(), "[[tools]]").await);
    assert!(!listed.contains("bot_message"), "{listed}");
    let listed = text_of(&say(&c, main["chat_id"].as_str().unwrap(), "[[tools]]").await);
    assert!(listed.contains("bot_message"), "{listed}");
    let e = c
        .call("library.toggle", json!({ "id": "builtin:vault", "bot_id": main["id"], "on": false }))
        .await
        .unwrap_err();
    assert!(e.to_string().contains("always keeps Vault requests"), "{e}");
    assert!(c.call("library.delete", json!({ "id": "builtin:browser" })).await.is_err());
    // A new bot starts with everything.
    let cy = make_bot(&c, "Cy").await;
    let listed = text_of(&say(&c, cy["chat_id"].as_str().unwrap(), "[[tools]]").await);
    assert!(listed.contains("bot_message") && listed.contains("browser_open"), "{listed}");
    h.stop().await;
}
