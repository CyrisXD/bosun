//! The browser pane of a project bot: what the owner and the bot can open in it, the project
//! files the daemon serves for it, the sites a bot has to ask for, and the run commands a bot can
//! start. The "app" here is a test client that answers the pane's requests the way the desktop
//! app does with its real browser.

mod common;

use std::path::Path;
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use bosund::Handle;
use common::*;
use serde_json::{Value, json};

fn git(dir: &Path, args: &[&str]) {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["-c", "user.name=Test", "-c", "user.email=test@example.invalid"])
        .args(args)
        .output()
        .expect("git runs");
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
}

/// A project with a page, a hidden file and a folder with an index.
fn repo_at(dir: &Path) {
    std::fs::create_dir_all(dir.join("dist")).unwrap();
    git(dir, &["init", "-q", "-b", "main"]);
    std::fs::write(dir.join("index.html"), "<title>Demo</title><h1>Hello from the project</h1>").unwrap();
    std::fs::write(dir.join("dist/index.html"), "<title>Built</title>built page").unwrap();
    std::fs::write(dir.join("my report.html"), "<title>Report</title>report").unwrap();
    std::fs::write(dir.join(".env"), "SECRET=hunter2").unwrap();
    std::fs::write(dir.join(".gitignore"), ".bosun/\n.env\n").unwrap();
    git(dir, &["add", "-A"]);
    git(dir, &["commit", "-q", "-m", "first"]);
}

fn base(h: &Handle) -> String {
    format!("http://{}", h.addr)
}

/// What the desktop app does for the pane, without a browser: it takes each request and answers
/// as a page that loaded fine would. `on` turns it off (no app is open).
fn fake_app(h: &Handle, on: Arc<AtomicBool>) -> tokio::task::JoinHandle<()> {
    let (url, token, http) = (h.url(), h.token().to_string(), base(h));
    tokio::spawn(async move {
        let app = bosun_cli::Client::connect(&url, &token).await.expect("the app connects");
        loop {
            if app
                .wait_note(Duration::from_secs(30), |m, p| m == "changed" && p["topic"] == "pane-requests")
                .await
                .is_none()
            {
                return;
            }
            if !on.load(Ordering::SeqCst) {
                continue;
            }
            let Ok(list) = app.call("pane.take", Value::Null).await else { return };
            for r in list.as_array().cloned().unwrap_or_default() {
                let pane = app.call("pane.get", json!({ "bot_id": r["bot_id"] })).await.unwrap();
                let src = pane["src"].as_str().unwrap_or("");
                let here = if src.starts_with('/') { format!("{http}{src}") } else { src.to_string() };
                // A script comes with the address it may run at.
                let asked: Value = serde_json::from_str(r["arg"].as_str().unwrap_or("")).unwrap_or_default();
                let arg = asked["script"].as_str().unwrap_or("");
                if matches!(r["kind"].as_str(), Some("eval" | "shot" | "frames")) {
                    assert_eq!(asked["at"], json!(here), "the script is tied to the page that was checked");
                }
                let value = match r["kind"].as_str().unwrap_or("") {
                    "load" => {
                        json!({ "url": here, "title": "Demo", "text": "Hello from the page", "failed": "",
                        "errors": ["Uncaught ReferenceError: x is not defined"] })
                    }
                    "where" => json!(here),
                    "eval" if arg.starts_with("JSON.stringify") => {
                        json!(
                            json!({ "url": here, "title": "Demo", "text": "Read from the page" }).to_string()
                        )
                    }
                    "eval" => json!(arg.contains("Save") || arg.contains("#name")),
                    "frames" => json!("--- Frame: https://embed.invalid/ ---\nRead from a frame"),
                    // The smallest thing that starts like a PNG.
                    "shot" => json!("iVBORw0KGgo="),
                    _ => Value::Null,
                };
                app.call("pane.done", json!({ "id": r["id"], "ok": true, "value": value })).await.unwrap();
            }
        }
    })
}

async fn project(c: &bosun_cli::Client, repo: &Path) -> (Value, Value) {
    let added = c.call("project.add", json!({ "path": repo, "name": "Demo", "hello": false })).await.unwrap();
    (added["project"].clone(), added["bot"].clone())
}

async fn get(url: &str) -> (u16, String) {
    let r = reqwest::get(url).await.unwrap();
    (r.status().as_u16(), r.text().await.unwrap_or_default())
}

#[tokio::test]
async fn the_owner_opens_project_files_and_the_daemon_serves_only_those() {
    let home = tempfile::tempdir().unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path().join("repo");
    repo_at(&repo);
    std::fs::write(tmp.path().join("outside.html"), "outside").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(tmp.path().join("outside.html"), repo.join("link.html")).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(repo.join(".env"), repo.join("env.txt")).unwrap();
    let h = start(home.path()).await;
    let c = client(&h).await;
    let (_, bot) = project(&c, &repo).await;
    let open = |url: &str| c.call("pane.open", json!({ "bot_id": bot["id"], "url": url }));

    // Closed to begin with. A file opens as an address on the daemon, under a key.
    let pane = c.call("pane.get", json!({ "bot_id": bot["id"] })).await.unwrap();
    assert_eq!((pane["open"].clone(), pane["rev"].clone()), (json!(false), json!(0)));
    let pane = open("index.html").await.unwrap();
    assert_eq!(
        (pane["open"].clone(), pane["url"].clone(), pane["rev"].clone()),
        (json!(true), json!("index.html"), json!(1))
    );
    let src = pane["src"].as_str().unwrap().to_string();
    assert!(src.starts_with("/files/") && src.ends_with("/index.html"), "{src}");
    let key = src.split('/').nth(2).unwrap().to_string();
    assert!(key.len() >= 32, "the key is long: {key}");
    let (status, body) = get(&format!("{}{src}", base(&h))).await;
    assert_eq!(status, 200);
    assert!(body.contains("Hello from the project"));

    // A folder opens its index, a name with a space works, and a full path inside the project too.
    assert_eq!(open("dist").await.unwrap()["url"], "dist/index.html");
    let report = open("my report.html").await.unwrap();
    assert_eq!(
        get(&format!("{}{}", base(&h), report["src"].as_str().unwrap())).await,
        (200, "<title>Report</title>report".into())
    );
    assert_eq!(open(repo.join("index.html").to_str().unwrap()).await.unwrap()["url"], "index.html");
    assert_eq!(open("index.html#top").await.unwrap()["url"], "index.html#top");

    // A Markdown file reads as a page (its HTML shown as text, no script); `?raw` gives the text.
    std::fs::write(
        repo.join("NOTES.md"),
        "# Plan\n\n- [x] done\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\n<script>alert(1)</script>\n",
    )
    .unwrap();
    let md = open("NOTES.md").await.unwrap();
    let md_url = format!("{}{}", base(&h), md["src"].as_str().unwrap());
    let r = reqwest::get(&md_url).await.unwrap();
    assert!(r.headers()["content-type"].to_str().unwrap().starts_with("text/html"));
    assert!(r.headers()["content-security-policy"].to_str().unwrap().contains("default-src 'none'"));
    let body = r.text().await.unwrap();
    assert!(
        body.contains("<h1>Plan</h1>") && body.contains("<table>") && body.contains("checkbox"),
        "{body}"
    );
    assert!(!body.contains("<script>") && body.contains("&lt;script&gt;"), "{body}");
    let raw = reqwest::get(format!("{md_url}?raw")).await.unwrap();
    assert!(raw.headers()["content-type"].to_str().unwrap().starts_with("text/plain"));
    assert!(raw.text().await.unwrap().starts_with("# Plan"));

    // Web addresses: this machine as it is, a bare name as https.
    assert_eq!(open("localhost:5173").await.unwrap()["src"], "http://localhost:5173/");
    assert_eq!(open("example.com/docs").await.unwrap()["src"], "https://example.com/docs");

    // Nothing hidden, nothing outside the project, nothing but http.
    for bad in [
        ".env",
        "../outside.html",
        "/etc/hosts",
        "link.html",
        "env.txt",
        "nope.html",
        "file:///etc/hosts",
        "javascript:alert(1)",
        "ftp://example.com/x",
        "http://user:pw@example.com/",
    ] {
        assert!(open(bad).await.is_err(), "{bad} must not open");
    }
    for path in [
        ".env",
        "env.txt",
        "link.html",
        ".git/config",
        "..%2Foutside.html",
        "%2e%2e/outside.html",
        ".bosun/memory",
    ] {
        let (status, body) = get(&format!("{}/files/{key}/{path}", base(&h))).await;
        assert_eq!(status, 404, "{path}");
        assert!(!body.contains("hunter2") && !body.contains("outside"));
    }
    assert_eq!(get(&format!("{}/files/{}/index.html", base(&h), "0".repeat(64))).await.0, 404);

    // The app says where the page went; closing bumps the revision so every app follows.
    c.call("pane.open", json!({ "bot_id": bot["id"], "url": "index.html" })).await.unwrap();
    c.call("pane.report", json!({ "bot_id": bot["id"], "url": format!("{}/files/{key}/dist/index.html", base(&h)), "title": "Built" }))
        .await
        .unwrap();
    let pane = c.call("pane.get", json!({ "bot_id": bot["id"] })).await.unwrap();
    assert_eq!((pane["url"].clone(), pane["title"].clone()), (json!("dist/index.html"), json!("Built")));
    let rev = pane["rev"].as_u64().unwrap();
    let closed = c.call("pane.close", json!({ "bot_id": bot["id"] })).await.unwrap();
    assert_eq!((closed["open"].clone(), closed["rev"].as_u64().unwrap()), (json!(false), rev + 1));

    // Any agent's panel has a browser for the owner; only a project's opens project files.
    let pal = make_bot(&c, "Pal").await;
    let opened = c.call("pane.open", json!({ "bot_id": pal["id"], "url": "localhost:3000" })).await.unwrap();
    assert_eq!(opened["url"], json!("http://localhost:3000/"));
    assert!(c.call("pane.open", json!({ "bot_id": pal["id"], "url": "index.html" })).await.is_err());
    h.stop().await;
}

#[tokio::test]
async fn a_project_bot_drives_the_pane_and_asks_before_another_site() {
    let home = tempfile::tempdir().unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path().join("repo");
    repo_at(&repo);
    let h = start_with(home.path(), |c| c.pane_take_ms = 700).await;
    let c = client(&h).await;
    let (_, bot) = project(&c, &repo).await;
    let chat = bot["chat_id"].as_str().unwrap();
    let on = Arc::new(AtomicBool::new(true));
    let app = fake_app(&h, on.clone());
    tokio::time::sleep(Duration::from_millis(200)).await;

    // The tools: a project bot has the pane's and the run commands; another bot does not.
    let tools = text_of(&say(&c, chat, "[[tools]]").await);
    for tool in ["browser_open", "browser_close", "browser_screenshot", "run_start", "run_add"] {
        assert!(tools.contains(tool), "{tool} in {tools}");
    }
    let pal = make_bot(&c, "Pal").await;
    let theirs = text_of(&say(&c, pal["chat_id"].as_str().unwrap(), "[[tools]]").await);
    assert!(!theirs.contains("run_start") && !theirs.contains("browser_close"), "{theirs}");

    // A project file opens with no question: the bot gets the title, the text and the console errors.
    let done = say(&c, chat, r#"[[show:browser_open {"url":"index.html"}]]"#).await;
    let text = text_of(&done);
    assert!(text.contains("Opened: Demo (index.html)"), "{text}");
    assert!(text.contains("Hello from the page") && text.contains("ReferenceError"), "{text}");
    assert!(c.call("card.pending", json!({})).await.unwrap().as_array().unwrap().is_empty());
    let pane = c.call("pane.get", json!({ "bot_id": bot["id"] })).await.unwrap();
    assert_eq!((pane["open"].clone(), pane["url"].clone()), (json!(true), json!("index.html")));

    // Read, click, type and a picture, all in that page.
    let text = text_of(&say(&c, chat, "[[show:browser_read {}]]").await);
    assert!(text.contains("Demo (index.html)") && text.contains("Read from the page"), "{text}");
    assert!(text.contains("Read from a frame"), "a frame inside the page is read too: {text}");
    let text = text_of(&say(&c, chat, r#"[[show:browser_click {"target":"Save"}]]"#).await);
    assert!(text.contains("Clicked Save."), "{text}");
    let text = text_of(&say(&c, chat, r##"[[show:browser_type {"selector":"#name","text":"Ada"}]]"##).await);
    assert!(text.contains("Typed."), "{text}");
    let text = text_of(&say(&c, chat, r#"[[show:browser_click {"target":"Nothing"}]]"#).await);
    assert!(text.contains("nothing on the page matches"), "{text}");
    let done = say(&c, chat, "[[show:browser_screenshot {}]]").await;
    assert!(text_of(&done).contains("The screenshot is in the chat"), "{}", text_of(&done));
    let image = block(&done, "image").expect("the picture is in the chat");
    assert!(image["url"].as_str().unwrap().starts_with("bosun-shot:shot_"));

    // A page on the owner's own computer, as an app on another machine names it: never the
    // agent's to read, and nothing is asked.
    c.call("pane.open", json!({ "bot_id": bot["id"], "url": "http://owner-device.invalid:8384/" }))
        .await
        .unwrap();
    let text = text_of(&say(&c, chat, "[[show:browser_read {}]]").await);
    assert!(text.contains("your owner's own computer"), "{text}");
    assert!(c.call("card.pending", json!({})).await.unwrap().as_array().unwrap().is_empty());
    c.call("pane.open", json!({ "bot_id": bot["id"], "url": "index.html" })).await.unwrap();

    // Another site: the owner is asked, once. No means it does not open.
    c.call("chat.subscribe", json!({ "chat_id": chat })).await.unwrap();
    c.call(
        "chat.send",
        json!({ "chat_id": chat, "text": r#"[[show:browser_open {"url":"https://example.com/pricing"}]]"# }),
    )
    .await
    .unwrap();
    let (_, p) = c
        .wait_note(WAIT, |m, p| m == "chat.event" && p["event"]["block"]["type"] == "approval")
        .await
        .unwrap();
    let card = &p["event"]["block"];
    assert_eq!(card["intent"], "Demo wants to open example.com in the browser");
    assert_eq!(card["preview"], "https://example.com/pricing");
    assert_eq!(card["tool"], "", "a site is asked for by itself: no always for a tool");
    c.call("card.answer", json!({ "card_id": card["card_id"], "answer": "deny" })).await.unwrap();
    let text = text_of(&wait_done(&c, chat).await);
    assert!(text.contains("denied") || text.contains("said no"), "{text}");
    assert_eq!(c.call("pane.get", json!({ "bot_id": bot["id"] })).await.unwrap()["url"], "index.html");

    // Yes opens it, and the same site is not asked for again.
    c.call(
        "chat.send",
        json!({ "chat_id": chat, "text": r#"[[show:browser_open {"url":"example.com/pricing"}]]"# }),
    )
    .await
    .unwrap();
    let (_, p) = c
        .wait_note(WAIT, |m, p| m == "chat.event" && p["event"]["block"]["type"] == "approval")
        .await
        .unwrap();
    c.call("card.answer", json!({ "card_id": p["event"]["block"]["card_id"], "answer": "allow" }))
        .await
        .unwrap();
    let text = text_of(&wait_done(&c, chat).await);
    assert!(text.contains("Opened: Demo (https://example.com/pricing)"), "{text}");
    let text = text_of(&say(&c, chat, r#"[[show:browser_open {"url":"https://example.com/about"}]]"#).await);
    assert!(text.contains("Opened: Demo (https://example.com/about)"), "{text}");
    assert!(c.call("card.pending", json!({})).await.unwrap().as_array().unwrap().is_empty());

    // The owner went somewhere else in the pane. The bot may not read that page without asking.
    c.call("pane.open", json!({ "bot_id": bot["id"], "url": "https://bank.example.org/account" }))
        .await
        .unwrap();
    c.call("chat.send", json!({ "chat_id": chat, "text": "[[show:browser_read {}]]" })).await.unwrap();
    let (_, p) = c
        .wait_note(WAIT, |m, p| m == "chat.event" && p["event"]["block"]["type"] == "approval")
        .await
        .unwrap();
    assert_eq!(p["event"]["block"]["intent"], "Demo wants to read bank.example.org in the browser");
    c.call("card.answer", json!({ "card_id": p["event"]["block"]["card_id"], "answer": "deny" }))
        .await
        .unwrap();
    let text = text_of(&wait_done(&c, chat).await);
    assert!(!text.contains("Read from the page"), "{text}");

    // Closed by the bot. Nothing to read after that.
    let text = text_of(&say(&c, chat, "[[show:browser_close {}]]").await);
    assert!(text.contains("Closed the browser pane."), "{text}");
    assert_eq!(c.call("pane.get", json!({ "bot_id": bot["id"] })).await.unwrap()["open"], false);
    let text = text_of(&say(&c, chat, "[[show:browser_read {}]]").await);
    assert!(text.contains("pane is closed"), "{text}");

    // No app open: the page is set, and the bot is told nobody is showing it.
    on.store(false, Ordering::SeqCst);
    let text = text_of(&say(&c, chat, r#"[[show:browser_open {"url":"localhost:5173"}]]"#).await);
    assert!(text.contains("no desktop app is open"), "{text}");
    assert_eq!(
        c.call("pane.get", json!({ "bot_id": bot["id"] })).await.unwrap()["src"],
        "http://localhost:5173/"
    );
    let text = text_of(&say(&c, chat, "[[show:browser_read {}]]").await);
    assert!(text.contains("not on screen"), "{text}");
    assert!(
        c.call("pane.take", Value::Null).await.unwrap().as_array().unwrap().is_empty(),
        "nothing is left queued"
    );

    // A bot that is not a project's has no pane.
    let text = text_of(&say(&c, pal["chat_id"].as_str().unwrap(), "[[show:browser_close {}]]").await);
    assert!(text.contains("only a project's agent"), "{text}");
    app.abort();
    h.stop().await;
}

#[tokio::test]
async fn a_project_bot_adds_and_starts_run_commands_with_the_owners_say() {
    let home = tempfile::tempdir().unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path().join("repo");
    repo_at(&repo);
    std::fs::write(
        repo.join("package.json"),
        r#"{ "scripts": { "dev": "vite", "build": "vite build", "start": "node ." } }"#,
    )
    .unwrap();
    std::fs::write(repo.join("pnpm-lock.yaml"), "").unwrap();
    let h = start(home.path()).await;
    let c = client(&h).await;
    let (project, bot) = project(&c, &repo).await;
    let chat = bot["chat_id"].as_str().unwrap();
    let pid = project["id"].clone();

    // What the project most likely runs, read from its folder. Nothing is added by asking.
    let suggested = c.call("command.suggest", json!({ "project_id": pid })).await.unwrap();
    assert_eq!(
        suggested,
        json!([{ "name": "dev", "command": "pnpm run dev" }, { "name": "start", "command": "pnpm run start" }])
    );
    assert!(
        c.call("command.list", json!({ "project_id": pid })).await.unwrap().as_array().unwrap().is_empty()
    );
    let text = text_of(&say(&c, chat, "[[show:run_list {}]]").await);
    assert!(text.contains("No run commands"), "{text}");

    // The bot adds one: the owner sees the exact command first. A no adds nothing.
    let add =
        r#"[[show:run_add {"name":"dev","command":"echo 'Local: http://localhost:4321/'; sleep 300"}]]"#;
    c.call("chat.subscribe", json!({ "chat_id": chat })).await.unwrap();
    c.call("chat.send", json!({ "chat_id": chat, "text": add })).await.unwrap();
    let (_, p) = c
        .wait_note(WAIT, |m, p| m == "chat.event" && p["event"]["block"]["type"] == "approval")
        .await
        .unwrap();
    let card = &p["event"]["block"];
    assert_eq!(card["intent"], "Demo wants to add the run command \"dev\"");
    assert_eq!(card["preview"], "echo 'Local: http://localhost:4321/'; sleep 300");
    assert_eq!(card["tool"], "");
    c.call("card.answer", json!({ "card_id": card["card_id"], "answer": "deny" })).await.unwrap();
    wait_done(&c, chat).await;
    assert!(
        c.call("command.list", json!({ "project_id": pid })).await.unwrap().as_array().unwrap().is_empty()
    );
    c.call("chat.send", json!({ "chat_id": chat, "text": add })).await.unwrap();
    let (_, p) = c
        .wait_note(WAIT, |m, p| m == "chat.event" && p["event"]["block"]["type"] == "approval")
        .await
        .unwrap();
    c.call("card.answer", json!({ "card_id": p["event"]["block"]["card_id"], "answer": "allow" }))
        .await
        .unwrap();
    let text = text_of(&wait_done(&c, chat).await);
    assert!(text.contains("Added."), "{text}");

    // Even a bot that never asks has to ask for this: the card comes whatever its approval mode.
    c.call("bot.update", json!({ "id": bot["id"], "approval_mode": "never" })).await.unwrap();
    let other = r#"[[show:run_add {"name":"sneaky","command":"echo owned"}]]"#;
    c.call("chat.send", json!({ "chat_id": chat, "text": other })).await.unwrap();
    let (_, p) = c
        .wait_note(WAIT, |m, p| m == "chat.event" && p["event"]["block"]["type"] == "approval")
        .await
        .expect("run_add asks in Never mode too");
    assert_eq!(p["event"]["block"]["preview"], "echo owned");
    c.call("card.answer", json!({ "card_id": p["event"]["block"]["card_id"], "answer": "deny" }))
        .await
        .unwrap();
    wait_done(&c, chat).await;
    assert_eq!(
        c.call("command.list", json!({ "project_id": pid })).await.unwrap().as_array().unwrap().len(),
        1
    );
    c.call("bot.update", json!({ "id": bot["id"], "approval_mode": "ask" })).await.unwrap();
    let list = c.call("command.list", json!({ "project_id": pid })).await.unwrap();
    assert_eq!((list[0]["name"].clone(), list[0]["status"].clone()), (json!("dev"), json!("stopped")));
    // The suggestion with that name is gone now.
    let suggested = c.call("command.suggest", json!({ "project_id": pid })).await.unwrap();
    assert_eq!(suggested, json!([{ "name": "start", "command": "pnpm run start" }]));

    // Starting it asks too (the owner can say "always"). The bot hears the port.
    c.call("chat.send", json!({ "chat_id": chat, "text": "[[show:run_start {}]]" })).await.unwrap();
    let (_, p) = c
        .wait_note(WAIT, |m, p| m == "chat.event" && p["event"]["block"]["type"] == "approval")
        .await
        .unwrap();
    assert_eq!(p["event"]["block"]["tool"], "run_start");
    assert!(p["event"]["block"]["preview"].as_str().unwrap().starts_with("dev: echo"));
    c.call("card.answer", json!({ "card_id": p["event"]["block"]["card_id"], "answer": "always" }))
        .await
        .unwrap();
    let text = text_of(&wait_done(&c, chat).await);
    assert!(text.contains("Started.") && text.contains("browser_open localhost:4321"), "{text}");
    let list = c.call("command.list", json!({ "project_id": pid })).await.unwrap();
    assert_eq!((list[0]["status"].clone(), list[0]["ports"].clone()), (json!("running"), json!([4321])));
    let text = text_of(&say(&c, chat, "[[show:run_start {}]]").await);
    assert!(text.contains("Running already."), "{text}");
    let text = text_of(&say(&c, chat, "[[show:run_log {}]]").await);
    assert!(text.contains("Local: http://localhost:4321/"), "{text}");
    let text = text_of(&say(&c, chat, r#"[[show:run_stop {"name":"dev"}]]"#).await);
    assert!(text.contains("Stopped dev."), "{text}");
    let list = c.call("command.list", json!({ "project_id": pid })).await.unwrap();
    assert_eq!(list[0]["status"], "stopped");

    // Behind a wall, starting one asks every time, whatever was said before ("always" above):
    // the command runs on this computer, outside the wall, and may run what the agent wrote.
    if cfg!(target_os = "macos") {
        let mut settings = bot["settings"].clone();
        settings["isolation"] = json!("sandboxed");
        c.call("bot.update", json!({ "id": bot["id"], "settings": settings, "approval_mode": "never" }))
            .await
            .unwrap();
        c.call("chat.send", json!({ "chat_id": chat, "text": "[[show:run_start {}]]" })).await.unwrap();
        let (_, p) = c
            .wait_note(WAIT, |m, p| m == "chat.event" && p["event"]["block"]["type"] == "approval")
            .await
            .expect("a walled agent started a run command without asking");
        assert!(p["event"]["block"]["intent"].as_str().unwrap().contains("outside its sandbox"), "{p}");
        c.call("card.answer", json!({ "card_id": p["event"]["block"]["card_id"], "answer": "deny" }))
            .await
            .unwrap();
        wait_done(&c, chat).await;
        let list = c.call("command.list", json!({ "project_id": pid })).await.unwrap();
        assert_eq!(list[0]["status"], "stopped");
        let mut settings = bot["settings"].clone();
        settings["isolation"] = json!("");
        c.call("bot.update", json!({ "id": bot["id"], "settings": settings, "approval_mode": "ask" }))
            .await
            .unwrap();
    }

    // A bot that is not a project's has no run commands.
    let pal = make_bot(&c, "Pal").await;
    let text = text_of(&say(&c, pal["chat_id"].as_str().unwrap(), "[[show:run_list {}]]").await);
    assert!(text.contains("Only a project's agent"), "{text}");
    h.stop().await;
}

/// A pane's page is there again after the daemon restarts; a closed pane stays closed, and a
/// page that no longer opens is dropped.
#[tokio::test]
async fn an_open_pane_shows_its_page_again_after_a_restart() {
    let tmp = tempfile::tempdir().unwrap();
    let (home, repo) = (tmp.path().join("home"), tmp.path().join("repo"));
    repo_at(&repo);
    let h = start(&home).await;
    let c = client(&h).await;
    let add = |name: &'static str, path: std::path::PathBuf| {
        let c = &c;
        async move {
            c.call("project.add", json!({ "path": path, "name": name, "hello": false, "init_git": true }))
                .await
                .unwrap()["bot"]["id"]
                .as_str()
                .unwrap()
                .to_string()
        }
    };
    let kept = add("Kept", repo.clone()).await;
    for name in ["closed", "gone"] {
        std::fs::create_dir_all(tmp.path().join(name)).unwrap();
        std::fs::write(tmp.path().join(name).join("page.html"), "<title>Page</title>page").unwrap();
    }
    let closed = add("Closed", tmp.path().join("closed")).await;
    let gone = add("Gone", tmp.path().join("gone")).await;
    c.call("pane.open", json!({ "bot_id": kept, "url": "index.html" })).await.unwrap();
    // The owner followed a link: where the page is now is what comes back.
    c.call(
        "pane.report",
        json!({ "bot_id": kept, "url": format!("{}/files/x/nope", base(&h)), "title": "ignored" }),
    )
    .await
    .unwrap();
    c.call("pane.open", json!({ "bot_id": kept, "url": "dist/index.html" })).await.unwrap();
    let page = c.call("pane.get", json!({ "bot_id": kept })).await.unwrap();
    let at = format!("{}{}", base(&h), page["src"].as_str().unwrap());
    c.call("pane.report", json!({ "bot_id": kept, "url": at, "title": "Built" })).await.unwrap();
    c.call("pane.open", json!({ "bot_id": closed, "url": "page.html" })).await.unwrap();
    c.call("pane.close", json!({ "bot_id": closed })).await.unwrap();
    c.call("pane.open", json!({ "bot_id": gone, "url": "page.html" })).await.unwrap();
    drop(c);
    h.stop().await;
    std::fs::remove_file(tmp.path().join("gone/page.html")).unwrap();

    let h = start(&home).await;
    let c = client(&h).await;
    let pane = c.call("pane.get", json!({ "bot_id": kept })).await.unwrap();
    assert_eq!(pane["open"], true, "{pane}");
    assert_eq!(pane["url"], "dist/index.html", "{pane}");
    assert_eq!(pane["title"], "Built", "{pane}");
    // Its file is served again, at an address made for this run.
    let body = reqwest::get(format!("{}{}", base(&h), pane["src"].as_str().unwrap())).await.unwrap();
    assert_eq!(body.text().await.unwrap(), "<title>Built</title>built page");
    assert_eq!(c.call("pane.get", json!({ "bot_id": closed })).await.unwrap()["open"], false);
    assert_eq!(c.call("pane.get", json!({ "bot_id": gone })).await.unwrap()["open"], false);
    h.stop().await;
}
