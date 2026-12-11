//! M8 checks. The lifecycle rules run against an in-memory sandbox in every test run. The checks
//! that need a real computer (a page opened, a screenshot back, files kept across a stop) need
//! Docker and are ignored by default:
//!
//!     cargo test -p bosund --test m8_computers -- --ignored

mod common;

use std::sync::Arc;

use bosund::FakeClock;
use bosund::cdp::Cdp;
use bosund::sandbox::{CDP_PORT, DockerSandbox, MemorySandbox, Sandbox, State};
use bosund::vault::{Cookie, Secret};
use common::*;
use serde_json::{Value, json};

const MIN: i64 = 60_000;

async fn automation_bot(c: &bosun_cli::Client, name: &str) -> Value {
    c.call("bot.create", json!({ "name": name, "colour": "#2fd9c4", "kind": "automation" }))
        .await
        .expect("bot")
}

fn computer(bot: &Value) -> String {
    format!("bosun-{}", bot["id"].as_str().unwrap().replace('_', "-"))
}

#[tokio::test]
async fn computers_start_on_demand_stop_when_idle_and_belong_to_one_bot() {
    let home = tempfile::tempdir().unwrap();
    let clock = FakeClock::new(1_796_947_200_000);
    let boxes = Arc::new(MemorySandbox::default());
    let (fake, provider) = (clock.clone(), boxes.clone());
    let h = start_with(home.path(), move |c| {
        c.clock = fake;
        c.background = false;
        c.sandbox = Some(provider);
    })
    .await;
    let c = client(&h).await;
    let robo = automation_bot(&c, "Robo").await;
    let other = automation_bot(&c, "Other").await;
    let plain = make_bot(&c, "Plain").await;
    let log = || boxes.log.lock().unwrap().clone();

    // No computer until the bot needs one; then it is made and started.
    assert!(c.call("computer.list", json!({})).await.unwrap().as_array().unwrap().is_empty());
    let done =
        say(&c, robo["chat_id"].as_str().unwrap(), r#"[[show:computer_exec {"command":"echo hi"}]]"#).await;
    assert!(text_of(&done).contains("computer_exec → ran: echo hi"), "{}", text_of(&done));
    let name = computer(&robo);
    assert_eq!(log(), [format!("create {name}"), format!("start {name}"), format!("exec {name}")]);
    let list = c.call("computer.list", json!({})).await.unwrap();
    assert_eq!(list[0]["bot_id"], robo["id"]);
    assert_eq!(list[0]["status"], "running");

    // A bot without a computer cannot use one, and no tool takes another bot's computer.
    let done = say(
        &c,
        plain["chat_id"].as_str().unwrap(),
        r#"[[show:computer_exec {"command":"cat /data/secret"}]] [[show:browser_read {}]]"#,
    )
    .await;
    assert_eq!(text_of(&done).matches("You have no computer").count(), 2, "{}", text_of(&done));
    assert_eq!(log().len(), 3, "nothing ran for it");
    // Another automation bot gets its own.
    say(&c, other["chat_id"].as_str().unwrap(), r#"[[do:computer_exec {"command":"pwd"}]]"#).await;
    assert!(log().contains(&format!("exec {}", computer(&other))));
    assert_ne!(computer(&other), name);

    // Idle for less than the limit: it stays. Past it: it is stopped. Use starts it again.
    clock.advance(9 * MIN);
    assert_eq!(h.daemon.reap_idle_computers().await, 0);
    say(&c, other["chat_id"].as_str().unwrap(), r#"[[do:computer_exec {"command":"pwd"}]]"#).await;
    clock.advance(2 * MIN);
    assert_eq!(h.daemon.reap_idle_computers().await, 1, "only the one that sat idle");
    assert_eq!(boxes.state(&name).await.unwrap(), State::Stopped);
    assert_eq!(boxes.state(&computer(&other)).await.unwrap(), State::Running);
    let list = c.call("computer.list", json!({})).await.unwrap();
    assert_eq!(list[0]["status"], "stopped");
    let done = say(&c, robo["chat_id"].as_str().unwrap(), r#"[[show:computer_exec {"command":"ls"}]]"#).await;
    assert!(text_of(&done).contains("ran: ls"));
    assert_eq!(log().iter().filter(|l| **l == format!("start {name}")).count(), 2);

    // Deleting the bot removes its computer.
    c.call("bot.delete", json!({ "id": robo["id"] })).await.unwrap();
    assert_eq!(boxes.state(&name).await.unwrap(), State::Missing);
    assert_eq!(c.call("computer.list", json!({})).await.unwrap().as_array().unwrap().len(), 1);
    h.stop().await;
}

/// Removes a test's container, disk and snapshot even when the test fails.
struct Cleanup(Vec<String>);
impl Drop for Cleanup {
    fn drop(&mut self) {
        for name in &self.0 {
            let run = |args: &[&str]| {
                let _ = std::process::Command::new("docker").args(args).output();
            };
            run(&["rm", "-f", name]);
            run(&["volume", "rm", name]);
            run(&["rmi", &format!("bosun/snapshot:{name}-test")]);
        }
    }
}

#[tokio::test]
#[ignore = "needs Docker; builds the computer image on first run"]
async fn a_bot_opens_a_page_in_its_computer_and_returns_a_screenshot() {
    let docker = DockerSandbox::new("docker".into(), "test".into());
    assert!(docker.available().await, "Docker is not running");
    let home = tempfile::tempdir().unwrap();
    let h = start_with(home.path(), |c| {
        c.background = false;
        c.computer_idle_ms = 1;
    })
    .await;
    let c = client(&h).await;
    let robo = automation_bot(&c, "Robo").await;
    let plain = make_bot(&c, "Plain").await;
    let chat = robo["chat_id"].as_str().unwrap();
    let name = computer(&robo);
    let _cleanup = Cleanup(vec![name.clone()]);

    // A shell in the computer; files under /data are on its disk.
    let done = say(
        &c,
        chat,
        r#"[[show:computer_exec {"command":"echo kept > /data/note.txt && uname -s && whoami"}]]"#,
    )
    .await;
    assert!(text_of(&done).contains("Linux\nbot"), "{}", text_of(&done));

    // Open a page, read it, click, and post a screenshot.
    let page = "data:text/html,<title>Hello</title><h1>Hello from Bosun</h1><button id=go onclick=document.title=7>Go</button>";
    let done = say(
        &c,
        chat,
        &format!(r#"[[show:browser_open {{"url":"{page}"}}]] [[show:browser_screenshot {{}}]]"#),
    )
    .await;
    let text = text_of(&done);
    assert!(text.contains("Opened: Hello"), "{text}");
    assert!(text.contains("Hello from Bosun"), "{text}");
    let image = block(&done, "image").expect("a screenshot block");
    let shot = image["url"].as_str().unwrap().strip_prefix("bosun-shot:").expect("a stored shot").to_string();
    let png = c.call("shot.get", json!({ "id": shot })).await.unwrap();
    let png = png.as_str().unwrap();
    assert!(png.starts_with("iVBORw0KGgo"), "a PNG");
    assert!(png.len() > 4000, "not an empty picture: {} chars", png.len());
    let done = say(&c, chat, r#"[[show:browser_click {"target":"Go"}]] [[show:browser_read {}]]"#).await;
    assert!(text_of(&done).contains("Clicked Go."), "{}", text_of(&done));
    assert!(text_of(&done).contains("browser_read → 7 (data:text/html"), "{}", text_of(&done));

    // The app's live view and "take control".
    let view = c.call("computer.view", json!({ "bot_id": robo["id"] })).await.unwrap();
    assert!(view.as_str().unwrap().starts_with("iVBORw0KGgo"));
    c.call("computer.input", json!({ "bot_id": robo["id"], "x": 40.0, "y": 40.0 })).await.unwrap();

    // Vault cookies load into the browser only after the owner approved the entry.
    let cookie = Cookie {
        domain: ".example.com".into(),
        name: "session".into(),
        value: "fixture-cookie-value".into(),
        path: "/".into(),
        expires: 1_893_456_000,
        secure: true,
        http_only: true,
    };
    h.daemon
        .vault_put(
            "Example cookies",
            "example.com",
            None,
            "1 cookie",
            &Secret::Cookies { cookies: vec![cookie] },
        )
        .unwrap();
    let done = say(&c, chat, r#"[[show:browser_use_cookies {"vault":"Example cookies"}]]"#).await;
    assert!(text_of(&done).contains("Not approved"));
    c.call("chat.send", json!({ "chat_id": chat, "text": r#"[[do:vault_request {"entry":"Example cookies"}]] [[show:browser_use_cookies {"vault":"Example cookies"}]]"# })).await.unwrap();
    let (_, p) =
        c.wait_note(WAIT, |m, p| m == "chat.event" && p["event"]["block"]["type"] == "vault").await.unwrap();
    c.call("card.answer", json!({ "card_id": p["event"]["block"]["card_id"], "answer": "allow" }))
        .await
        .unwrap();
    let done = wait_done(&c, chat).await;
    assert!(text_of(&done).contains("Loaded 1 cookies for https://example.com"), "{}", text_of(&done));
    assert!(!done.to_string().contains("fixture-cookie-value"));
    let port = h.daemon.sandbox.forwarded_port(&name, CDP_PORT).await.unwrap();
    let jar = Cdp::connect(port).await.unwrap().call("Network.getAllCookies", json!({})).await.unwrap();
    let got = jar["cookies"]
        .as_array()
        .unwrap()
        .iter()
        .find(|k| k["name"] == "session")
        .expect("the cookie is in the browser");
    assert_eq!(got["value"], "fixture-cookie-value");
    assert_eq!(got["domain"], ".example.com");

    // A bot without a computer cannot reach this one.
    let done = say(
        &c,
        plain["chat_id"].as_str().unwrap(),
        r#"[[show:computer_exec {"command":"cat /data/note.txt"}]]"#,
    )
    .await;
    assert!(text_of(&done).contains("You have no computer"));

    // A snapshot of the system state.
    let snap = h.daemon.sandbox.snapshot(&name, "test").await.unwrap();
    assert_eq!(snap, format!("bosun/snapshot:{name}-test"));

    // Idle: the computer stops. Its files are still there when it starts again.
    tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    assert_eq!(h.daemon.reap_idle_computers().await, 1);
    assert_eq!(h.daemon.sandbox.state(&name).await.unwrap(), State::Stopped);
    assert!(
        c.call("computer.view", json!({ "bot_id": robo["id"] })).await.is_err(),
        "the view does not wake it"
    );
    let done = say(&c, chat, r#"[[show:computer_exec {"command":"cat /data/note.txt"}]] [[show:browser_open {"url":"data:text/html,<title>Back</title>again"}]]"#).await;
    assert!(text_of(&done).contains("computer_exec → kept"), "{}", text_of(&done));
    assert!(text_of(&done).contains("Opened: Back"), "{}", text_of(&done));
    assert_eq!(h.daemon.sandbox.state(&name).await.unwrap(), State::Running);

    // Deleting the bot removes the container and its disk.
    c.call("bot.delete", json!({ "id": robo["id"] })).await.unwrap();
    assert_eq!(h.daemon.sandbox.state(&name).await.unwrap(), State::Missing);
    let volumes = std::process::Command::new("docker").args(["volume", "ls", "-q"]).output().unwrap();
    assert!(!String::from_utf8_lossy(&volumes.stdout).lines().any(|v| v == name));
    h.stop().await;
}
