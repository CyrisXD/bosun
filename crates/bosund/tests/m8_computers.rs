//! Computer checks. The rules (who gets a seat, the shell kept apart from the desktop, team and
//! private, idle stop, who may drive the screen) run against an in-memory sandbox in every test run. The checks that need a real
//! computer (a desktop, a live screen, a click that lands) need Docker and are ignored by default:
//!
//!     cargo test -p bosund --test m8_computers -- --ignored

mod common;

use std::sync::Arc;
use std::time::Duration;

use bosund::FakeClock;
use bosund::cdp::Cdp;
use bosund::sandbox::{DockerSandbox, MEMORY_GREETING, MemorySandbox, Sandbox, State, argv};
use bosund::vault::{Cookie, Secret};
use common::*;
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio_tungstenite::tungstenite::Message;

const MIN: i64 = 60_000;

type Ws = tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

/// A web server on this machine for the real desktop's browser, which opens web pages only:
/// `page(html)` is the address of a page with that body. The container reaches this machine by
/// Docker's own name for it (`BOSUN_TEST_DOCKER_HOST` names another, such as the bridge's
/// address on Linux).
async fn pages() -> impl Fn(&str) -> String {
    async fn show(
        q: axum::extract::Query<std::collections::HashMap<String, String>>,
    ) -> axum::response::Html<String> {
        axum::response::Html(q.get("h").cloned().unwrap_or_default())
    }
    let listener = tokio::net::TcpListener::bind("0.0.0.0:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        let _ = axum::serve(listener, axum::Router::new().route("/", axum::routing::get(show))).await;
    });
    let host = std::env::var("BOSUN_TEST_DOCKER_HOST").unwrap_or_else(|_| {
        if cfg!(target_os = "macos") { "host.docker.internal".into() } else { "172.17.0.1".into() }
    });
    move |html: &str| {
        reqwest::Url::parse_with_params(&format!("http://{host}:{port}/"), [("h", html)]).unwrap().to_string()
    }
}

async fn automation_bot(c: &bosun_cli::Client, name: &str) -> Value {
    c.call("bot.create", json!({ "name": name, "colour": "#2fd9c4", "kind": "automation" }))
        .await
        .expect("bot")
}

fn computer(bot: &Value) -> String {
    format!("bosun-{}", bot["id"].as_str().unwrap().replace('_', "-"))
}

/// The sandbox with the agent's screen and browser.
fn desk(bot: &Value) -> String {
    format!("{}-desk", computer(bot))
}

fn id(bot: &Value) -> &str {
    bot["id"].as_str().unwrap()
}

async fn row(c: &bosun_cli::Client, bot: &Value) -> Value {
    let list = c.call("computer.list", json!({})).await.unwrap();
    list.as_array().unwrap().iter().find(|r| r["bot_id"] == bot["id"]).cloned().expect("a row for the agent")
}

/// Open a screen address. `Err` when the daemon refuses the socket.
async fn open_screen(h: &bosund::Handle, screen: &Value) -> Result<Ws, String> {
    let url = format!("ws://{}{}", h.addr, screen["path"].as_str().unwrap());
    tokio_tungstenite::connect_async(url).await.map(|(ws, _)| ws).map_err(|e| e.to_string())
}

/// The next bytes from a screen, or `None` once it has closed.
async fn next_bytes(ws: &mut Ws) -> Option<Vec<u8>> {
    loop {
        match tokio::time::timeout(WAIT, ws.next()).await.expect("the screen answers in time") {
            Some(Ok(Message::Binary(b))) => return Some(b.to_vec()),
            Some(Ok(Message::Close(_))) | Some(Err(_)) | None => return None,
            Some(Ok(_)) => continue,
        }
    }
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

    // No computer until the bot needs one. Then a shell and a desktop are made and started: two
    // sandboxes, each with a disk of its own. The command runs in the shell, away from the screen.
    let list = c.call("computer.list", json!({})).await.unwrap();
    assert_eq!(list.as_array().unwrap().len(), 2, "a row per automation agent");
    assert!(list.as_array().unwrap().iter().all(|r| r["status"] == "none" && r["mode"] == "private"));
    assert!(log().is_empty());
    let done =
        say(&c, robo["chat_id"].as_str().unwrap(), r#"[[show:computer_exec {"command":"echo hi"}]]"#).await;
    assert!(text_of(&done).contains("computer_exec → ran: sh -lc echo hi"), "{}", text_of(&done));
    let (name, screen) = (computer(&robo), desk(&robo));
    assert_eq!(
        log(),
        [
            format!("create {name} /data"),
            format!("start {name}"),
            format!("create {screen} /seat"),
            format!("start {screen}"),
            format!("run [mkdir -p /data/work /data/shared] {name}"),
            format!("run [desktop-up 1 /seat/browser /seat] {screen}"),
            format!("run [sh -lc echo hi] {name}"),
        ]
    );
    let mine = row(&c, &robo).await;
    assert_eq!((mine["status"].as_str(), mine["computer"].as_str()), (Some("running"), Some(name.as_str())));

    // A bot without a computer cannot use one, and no tool takes another agent's computer.
    let done = say(
        &c,
        plain["chat_id"].as_str().unwrap(),
        r#"[[show:computer_exec {"command":"cat /data/secret"}]] [[show:browser_read {}]] [[show:computer_act {"actions":[{"type":"key","keys":"Return"}]}]]"#,
    )
    .await;
    assert_eq!(text_of(&done).matches("You have no computer").count(), 3, "{}", text_of(&done));
    assert_eq!(log().len(), 7, "nothing ran for it");
    assert!(c.call("computer.screen", json!({ "bot_id": plain["id"] })).await.is_err());
    // Another automation bot gets its own.
    say(&c, other["chat_id"].as_str().unwrap(), r#"[[do:computer_exec {"command":"pwd"}]]"#).await;
    assert!(log().contains(&format!("run [sh -lc pwd] {}", computer(&other))));
    assert!(log().contains(&format!("run [desktop-up 1 /seat/browser /seat] {}", desk(&other))));

    // Idle for less than the limit: it stays. Past it: it is stopped. Use starts it again.
    clock.advance(9 * MIN);
    assert_eq!(h.daemon.reap_idle_computers().await, 0);
    say(&c, other["chat_id"].as_str().unwrap(), r#"[[do:computer_exec {"command":"pwd"}]]"#).await;
    clock.advance(2 * MIN);
    assert_eq!(h.daemon.reap_idle_computers().await, 1, "only the one that sat idle");
    assert_eq!(boxes.state(&name).await.unwrap(), State::Stopped);
    assert_eq!(boxes.state(&screen).await.unwrap(), State::Stopped);
    assert_eq!(boxes.state(&computer(&other)).await.unwrap(), State::Running);
    assert_eq!(row(&c, &robo).await["status"], "stopped");
    assert!(
        c.call("computer.screen", json!({ "bot_id": robo["id"] })).await.is_err(),
        "watching does not wake it"
    );
    let count = |line: String| log().iter().filter(|l| **l == line).count();
    let done = say(&c, robo["chat_id"].as_str().unwrap(), r#"[[show:computer_exec {"command":"ls"}]]"#).await;
    assert!(text_of(&done).contains("sh -lc ls"));
    assert_eq!(count(format!("start {name}")), 2);
    assert_eq!(count(format!("run [desktop-up 1 /seat/browser /seat] {screen}")), 2, "the desktop came back");

    // A desktop that someone removed behind the daemon's back is made again on the next use.
    boxes.destroy(&screen, false).await.unwrap();
    say(&c, robo["chat_id"].as_str().unwrap(), r#"[[do:computer_exec {"command":"ls"}]]"#).await;
    assert_eq!(boxes.state(&screen).await.unwrap(), State::Running);
    assert_eq!(count(format!("run [desktop-up 1 /seat/browser /seat] {screen}")), 3);

    // A sandbox from an older image is made again when it next starts. Its disk stays.
    c.call("computer.stop", json!({ "bot_id": robo["id"] })).await.unwrap();
    boxes.old.lock().unwrap().insert(name.clone());
    say(&c, robo["chat_id"].as_str().unwrap(), r#"[[do:computer_exec {"command":"ls"}]]"#).await;
    assert_eq!(count(format!("create {name} /data")), 2);
    assert_eq!(boxes.state(&name).await.unwrap(), State::Running);

    // Deleting the bot removes its computer: both sandboxes.
    c.call("bot.delete", json!({ "id": robo["id"] })).await.unwrap();
    assert_eq!(boxes.state(&name).await.unwrap(), State::Missing);
    assert_eq!(boxes.state(&screen).await.unwrap(), State::Missing);
    assert_eq!(c.call("computer.list", json!({})).await.unwrap().as_array().unwrap().len(), 1);
    h.stop().await;
}

#[tokio::test]
async fn team_bots_share_a_shell_and_keep_their_own_desktops() {
    let home = tempfile::tempdir().unwrap();
    let boxes = Arc::new(MemorySandbox::default());
    let provider = boxes.clone();
    let h = start_with(home.path(), move |c| {
        c.background = false;
        c.sandbox = Some(provider);
    })
    .await;
    let c = client(&h).await;
    let (ada, ben, solo) =
        (automation_bot(&c, "Ada").await, automation_bot(&c, "Ben").await, automation_bot(&c, "Solo").await);
    let plain = make_bot(&c, "Plain").await;
    let log = || boxes.log.lock().unwrap().clone();
    let team = h.daemon.team_computer_name();

    // The owner chooses per bot, before the bot has a computer. Only automation bots have the choice.
    for bot in [&ada, &ben] {
        c.call("computer.set_mode", json!({ "bot_id": bot["id"], "mode": "team" })).await.unwrap();
    }
    assert!(c.call("computer.set_mode", json!({ "bot_id": ada["id"], "mode": "everyone" })).await.is_err());
    assert!(c.call("computer.set_mode", json!({ "bot_id": plain["id"], "mode": "team" })).await.is_err());
    assert_eq!(row(&c, &ada).await["mode"], "team");

    // Two team bots: one shell with a folder each. Their desktops are never shared.
    for bot in [&ada, &ben, &solo] {
        say(&c, bot["chat_id"].as_str().unwrap(), r#"[[do:computer_exec {"command":"pwd"}]]"#).await;
    }
    let (a, b, s) = (row(&c, &ada).await, row(&c, &ben).await, row(&c, &solo).await);
    assert_eq!((a["computer"].as_str(), b["computer"].as_str()), (Some(team.as_str()), Some(team.as_str())));
    assert_eq!(
        (s["computer"].as_str(), s["mode"].as_str()),
        (Some(computer(&solo).as_str()), Some("private"))
    );
    assert_eq!(log().iter().filter(|l| **l == format!("create {team} /data")).count(), 1);
    for bot in [&ada, &ben] {
        assert!(log().contains(&format!("run [mkdir -p /data/bots/{} /data/shared] {team}", id(bot))));
        assert!(log().contains(&format!("run [desktop-up 1 /seat/browser /seat] {}", desk(bot))));
        assert_eq!(boxes.state(&desk(bot)).await.unwrap(), State::Running);
    }
    assert_eq!(log().iter().filter(|l| **l == format!("run [sh -lc pwd] {team}")).count(), 2);
    // Nothing of a desktop is ever asked of the shared shell.
    assert!(!log().iter().any(|l| l.ends_with(&team) && (l.contains("desktop-") || l.contains("socat"))));
    // The choice is fixed while the seat exists.
    let err =
        c.call("computer.set_mode", json!({ "bot_id": ada["id"], "mode": "private" })).await.unwrap_err();
    assert!(err.message.contains("Remove this agent's computer first"), "{}", err.message);

    // Stopping one bot stops its desktop only; the shared shell stops with the last one.
    c.call("computer.stop", json!({ "bot_id": ada["id"] })).await.unwrap();
    assert_eq!(boxes.state(&desk(&ada)).await.unwrap(), State::Stopped);
    assert_eq!(boxes.state(&team).await.unwrap(), State::Running);
    assert_eq!(
        (row(&c, &ada).await["status"].as_str(), row(&c, &ben).await["status"].as_str()),
        (Some("stopped"), Some("running"))
    );
    c.call("computer.stop", json!({ "bot_id": ben["id"] })).await.unwrap();
    assert_eq!(boxes.state(&team).await.unwrap(), State::Stopped);

    // Removing a bot removes its desktop (with the browser's logins) and its folder, even while
    // the shared shell is asleep. The shell itself goes with its last bot.
    c.call("bot.delete", json!({ "id": ada["id"] })).await.unwrap();
    assert_eq!(boxes.state(&desk(&ada)).await.unwrap(), State::Missing);
    let tail: Vec<String> = log().iter().rev().take(4).rev().cloned().collect();
    assert_eq!(
        tail,
        [
            format!("destroy {}", desk(&ada)),
            format!("start {team}"),
            format!("run [rm -rf -- /data/bots/{}] {team}", id(&ada)),
            format!("stop {team}"),
        ]
    );
    assert_eq!(boxes.state(&team).await.unwrap(), State::Stopped);
    say(&c, ben["chat_id"].as_str().unwrap(), r#"[[do:computer_exec {"command":"pwd"}]]"#).await;
    let cy = automation_bot(&c, "Cy").await;
    c.call("computer.set_mode", json!({ "bot_id": cy["id"], "mode": "team" })).await.unwrap();
    c.call("computer.start", json!({ "bot_id": cy["id"] })).await.unwrap();
    assert_eq!(row(&c, &cy).await["computer"], team.as_str());
    c.call("computer.destroy", json!({ "bot_id": cy["id"] })).await.unwrap();
    assert_eq!(boxes.state(&team).await.unwrap(), State::Running, "Ben still uses it");
    assert_eq!(row(&c, &cy).await["status"], "none");
    c.call("bot.delete", json!({ "id": ben["id"] })).await.unwrap();
    assert_eq!(boxes.state(&team).await.unwrap(), State::Missing);
    assert_eq!(boxes.state(&desk(&ben)).await.unwrap(), State::Missing);
    assert_eq!(boxes.state(&computer(&solo)).await.unwrap(), State::Running);
    h.stop().await;
}

#[tokio::test]
async fn the_owner_watches_a_screen_and_only_one_side_drives_it() {
    let home = tempfile::tempdir().unwrap();
    let boxes = Arc::new(MemorySandbox::default());
    let provider = boxes.clone();
    let h = start_with(home.path(), move |c| {
        c.background = false;
        c.sandbox = Some(provider);
    })
    .await;
    let c = client(&h).await;
    let robo = automation_bot(&c, "Robo").await;
    let chat = robo["chat_id"].as_str().unwrap();
    let name = desk(&robo);
    let log = || boxes.log.lock().unwrap().clone();
    // What ran on the agent's desktop.
    let ran = |what: &str| log().iter().filter(|l| **l == format!("run [{what}] {name}")).count();

    // No screen before there is a computer.
    assert!(c.call("computer.screen", json!({ "bot_id": robo["id"] })).await.is_err());
    c.call("computer.start", json!({ "bot_id": robo["id"] })).await.unwrap();

    // Watching: a one-time address that carries the screen's bytes both ways.
    let screen = c.call("computer.screen", json!({ "bot_id": robo["id"] })).await.unwrap();
    assert_eq!(
        (screen["width"].as_i64(), screen["height"].as_i64(), screen["control"].as_bool()),
        (Some(1280), Some(800), Some(false))
    );
    let mut view = open_screen(&h, &screen).await.expect("the screen opens");
    assert_eq!(next_bytes(&mut view).await.as_deref(), Some(MEMORY_GREETING));
    view.send(Message::Binary(b"hello screen".to_vec().into())).await.unwrap();
    assert_eq!(next_bytes(&mut view).await.as_deref(), Some(&b"hello screen"[..]));
    assert!(log().contains(&format!("tunnel [socat - UNIX-CONNECT:/tmp/bosun/view-1.sock] {name}")));
    // The address works once, and a made-up one never.
    assert!(open_screen(&h, &screen).await.is_err(), "a used address is refused");
    assert!(open_screen(&h, &json!({ "path": format!("/screen/{}", "0".repeat(64)) })).await.is_err());
    assert!(open_screen(&h, &json!({ "path": "/screen/x" })).await.is_err());
    assert_eq!(row(&c, &robo).await["controlled"], false, "watching is not control");

    // While the bot is working, the owner cannot take the screen.
    c.call("chat.subscribe", json!({ "chat_id": chat })).await.unwrap();
    c.call("chat.send", json!({ "chat_id": chat, "text": "[[sleep:1200]] [[say:done]]" })).await.unwrap();
    eventually(|| async {
        let bots = c.call("bot.list", Value::Null).await.unwrap();
        let status =
            bots.as_array().unwrap().iter().find(|b| b["id"] == robo["id"]).unwrap()["status"].clone();
        (status == "thinking" || status == "working").then_some(())
    })
    .await;
    let err = c.call("computer.screen", json!({ "bot_id": robo["id"], "control": true })).await.unwrap_err();
    assert!(err.message.contains("Stop the agent first"), "{}", err.message);
    assert_eq!(ran("desktop-control 1 on"), 0);
    wait_done(&c, chat).await;

    // Once it is idle: control. The agent's shell still works, but it may neither act on the screen
    // nor look at it: what the owner types there is theirs.
    let screen = c.call("computer.screen", json!({ "bot_id": robo["id"], "control": true })).await.unwrap();
    assert_eq!(ran("desktop-control 1 on"), 1);
    let mut control = open_screen(&h, &screen).await.expect("control opens");
    assert_eq!(next_bytes(&mut control).await.as_deref(), Some(MEMORY_GREETING));
    assert!(log().contains(&format!("tunnel [socat - UNIX-CONNECT:/tmp/bosun/control-1.sock] {name}")));
    assert_eq!(row(&c, &robo).await["controlled"], true);
    let done = say(
        &c,
        chat,
        r#"[[show:computer_act {"actions":[{"type":"click","x":10,"y":10}]}]] [[show:browser_click {"target":"Go"}]] [[show:browser_read {}]] [[show:computer_observe {}]] [[show:browser_downloads {}]] [[show:computer_exec {"command":"ls"}]]"#,
    )
    .await;
    assert_eq!(text_of(&done).matches("Your owner is using your screen").count(), 5, "{}", text_of(&done));
    assert!(text_of(&done).contains("computer_exec → ran: sh -lc ls"), "{}", text_of(&done));
    assert!(log().contains(&format!("run [sh -lc ls] {}", computer(&robo))), "the shell is not the desktop");
    assert_eq!(ran("env DISPLAY=:1 xdotool mousemove -- 10 10 click 1"), 0);

    // Taking control again drops the earlier control connection.
    let again = c.call("computer.screen", json!({ "bot_id": robo["id"], "control": true })).await.unwrap();
    assert_eq!(next_bytes(&mut control).await, None, "the first control connection is closed");
    let mut second = open_screen(&h, &again).await.expect("the new control opens");
    assert_eq!(next_bytes(&mut second).await.as_deref(), Some(MEMORY_GREETING));
    assert_eq!(row(&c, &robo).await["controlled"], true);

    // Release: the control socket goes away and the bot can act again.
    c.call("computer.release", json!({ "bot_id": robo["id"] })).await.unwrap();
    assert_eq!(next_bytes(&mut second).await, None);
    assert_eq!(row(&c, &robo).await["controlled"], false);
    assert!(ran("desktop-control 1 off") >= 1);
    let done = say(
        &c,
        chat,
        r#"[[show:computer_act {"actions":[{"type":"click","x":10,"y":10},{"type":"type","text":"hi; rm -rf /"},{"type":"key","keys":"ctrl+enter"},{"type":"scroll","x":5,"y":5,"amount":-2}]}]]"#,
    )
    .await;
    assert!(text_of(&done).contains("Did 4 action(s)"), "{}", text_of(&done));
    assert_eq!(ran("env DISPLAY=:1 xdotool mousemove -- 10 10 click 1"), 1);
    // Typed text is one argument: nothing in it is run as a command.
    assert_eq!(ran("env DISPLAY=:1 xdotool type --clearmodifiers --delay 12 -- hi; rm -rf /"), 1);
    assert_eq!(ran("env DISPLAY=:1 xdotool key --clearmodifiers ctrl+Return"), 1);
    assert_eq!(ran("env DISPLAY=:1 xdotool mousemove -- 5 5 click --repeat 2 4"), 1);
    // A list with a bad action does nothing at all.
    let before = log().len();
    let done = say(
        &c,
        chat,
        r#"[[show:computer_act {"actions":[{"type":"click","x":10,"y":10},{"type":"click","x":5000,"y":10}]}]] [[show:computer_act {"actions":[{"type":"key","keys":"a b"}]}]]"#,
    )
    .await;
    assert!(text_of(&done).contains("must be on the screen"), "{}", text_of(&done));
    assert!(text_of(&done).contains("key names joined by +"), "{}", text_of(&done));
    assert_eq!(log().len(), before);

    // Closing the app's control connection gives control back by itself.
    let screen = c.call("computer.screen", json!({ "bot_id": robo["id"], "control": true })).await.unwrap();
    let mut third = open_screen(&h, &screen).await.unwrap();
    assert_eq!(row(&c, &robo).await["controlled"], true);
    third.close(None).await.unwrap();
    eventually(|| async { (row(&c, &robo).await["controlled"] == false).then_some(()) }).await;

    // Stopping the computer closes the screens that are open.
    c.call("computer.stop", json!({ "bot_id": robo["id"] })).await.unwrap();
    assert_eq!(next_bytes(&mut view).await, None);

    // The bot asks the owner to take over: a card in the chat.
    c.call(
        "chat.send",
        json!({ "chat_id": chat, "text": r#"[[do:request_takeover {"reason":"solve the CAPTCHA"}]]"# }),
    )
    .await
    .unwrap();
    let done = wait_done(&c, chat).await;
    let card = block(&done, "decision").expect("a card");
    assert_eq!(card["question"], "I need you on my computer's screen: solve the CAPTCHA");
    assert_eq!(row(&c, &robo).await["status"], "running", "asking starts the screen");
    h.stop().await;
}

/// Control stays with the owner until they give it back: time passing, the app re-reading the
/// computers after the change signal, and the bot trying to act all leave it where it is.
#[tokio::test]
async fn control_stays_with_the_owner_until_they_give_it_back() {
    let home = tempfile::tempdir().unwrap();
    let boxes = Arc::new(MemorySandbox::default());
    let provider = boxes.clone();
    let h = start_with(home.path(), move |c| {
        c.background = false;
        c.sandbox = Some(provider);
    })
    .await;
    let c = client(&h).await;
    let robo = automation_bot(&c, "Robo").await;
    let chat = robo["chat_id"].as_str().unwrap();
    c.call("computer.start", json!({ "bot_id": robo["id"] })).await.unwrap();

    let screen = c.call("computer.screen", json!({ "bot_id": robo["id"], "control": true })).await.unwrap();
    let mut control = open_screen(&h, &screen).await.expect("control opens");
    assert_eq!(next_bytes(&mut control).await.as_deref(), Some(MEMORY_GREETING));
    for _ in 0..4 {
        tokio::time::sleep(Duration::from_secs(1)).await;
        assert_eq!(row(&c, &robo).await["controlled"], true);
    }

    // The bot tries the screen and is told to wait; that ends nothing.
    let done = say(&c, chat, r#"[[show:computer_act {"actions":[{"type":"click","x":10,"y":10}]}]]"#).await;
    assert!(text_of(&done).contains("Your owner is using your screen"), "{}", text_of(&done));
    assert_eq!(row(&c, &robo).await["controlled"], true);
    control.send(Message::Binary(b"still mine".to_vec().into())).await.unwrap();
    assert_eq!(
        next_bytes(&mut control).await.as_deref(),
        Some(&b"still mine"[..]),
        "the connection is still open"
    );

    c.call("computer.release", json!({ "bot_id": robo["id"] })).await.unwrap();
    assert_eq!(next_bytes(&mut control).await, None);
    assert_eq!(row(&c, &robo).await["controlled"], false);
    h.stop().await;
}

/// Removes a test's containers, disks and snapshot even when the test fails.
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

/// A VNC client that knows just enough to shake hands, click and press keys.
struct Rfb {
    ws: Ws,
    buf: Vec<u8>,
}

impl Rfb {
    async fn take(&mut self, n: usize) -> Vec<u8> {
        while self.buf.len() < n {
            let more = next_bytes(&mut self.ws).await.expect("the screen keeps talking");
            self.buf.extend(more);
        }
        self.buf.drain(..n).collect()
    }
    async fn send(&mut self, bytes: &[u8]) {
        self.ws.send(Message::Binary(bytes.to_vec().into())).await.unwrap();
    }
    /// Shake hands and return the screen's width and height.
    async fn open(ws: Ws) -> (Self, u16, u16) {
        let mut rfb = Self { ws, buf: vec![] };
        assert_eq!(rfb.take(12).await, b"RFB 003.008\n");
        rfb.send(b"RFB 003.008\n").await;
        let kinds = rfb.take(1).await[0] as usize;
        assert!(rfb.take(kinds).await.contains(&1), "the socket needs no password");
        rfb.send(&[1]).await;
        assert_eq!(rfb.take(4).await, [0, 0, 0, 0], "accepted");
        rfb.send(&[1]).await;
        let init = rfb.take(24).await;
        let name_len = u32::from_be_bytes(init[20..24].try_into().unwrap()) as usize;
        rfb.take(name_len).await;
        (rfb, u16::from_be_bytes([init[0], init[1]]), u16::from_be_bytes([init[2], init[3]]))
    }
    async fn click(&mut self, x: u16, y: u16) {
        let (xb, yb) = (x.to_be_bytes(), y.to_be_bytes());
        for mask in [0u8, 1, 0] {
            self.send(&[5, mask, xb[0], xb[1], yb[0], yb[1]]).await;
            tokio::time::sleep(Duration::from_millis(60)).await;
        }
    }
}

#[tokio::test]
#[ignore = "needs Docker; builds the computer image on first run"]
async fn a_real_desktop_is_watched_driven_and_shared() {
    let docker = DockerSandbox::new("docker".into(), "test".into());
    assert!(docker.available().await, "Docker is not running");
    docker.ensure_image().await.expect("the computer image builds");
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
    let (name, screen_box) = (computer(&robo), desk(&robo));
    let team = h.daemon.team_computer_name();
    let mut cleanup = Cleanup(vec![name.clone(), screen_box.clone(), team.clone()]);
    let inspect = |format: &str, of: &str| {
        let out =
            std::process::Command::new("docker").args(["inspect", "--format", format, of]).output().unwrap();
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    };
    let title = |bot: &Value| {
        let (c, chat) = (&c, bot["chat_id"].as_str().unwrap().to_string());
        async move {
            let done = say(c, &chat, r#"[[show:browser_read {}]]"#).await;
            text_of(&done)
                .split("browser_read → ")
                .nth(1)
                .unwrap_or("")
                .split(" (")
                .next()
                .unwrap_or("")
                .to_string()
        }
    };

    // A shell in the computer; files under /data are on its disk. It has no display.
    let done = say(
        &c,
        chat,
        r#"[[show:computer_exec {"command":"echo kept > /data/note.txt && uname -s && whoami && echo \"display=[$DISPLAY]\""}]]"#,
    )
    .await;
    assert!(text_of(&done).contains("Linux\nbot\ndisplay=[]"), "{}", text_of(&done));

    // Both containers are locked down and publish no port: the screen and the browser's debug
    // port are only reachable from inside the desktop. Each has one disk and they share none.
    for (of, disk) in [(&name, "/data"), (&screen_box, "/seat")] {
        assert_eq!(inspect("{{.HostConfig.CapDrop}}", of), "[ALL]");
        assert!(inspect("{{.HostConfig.SecurityOpt}}", of).contains("no-new-privileges"));
        assert_eq!(inspect("{{.HostConfig.PidsLimit}} {{.HostConfig.Memory}}", of), "2048 2147483648");
        assert_eq!(inspect("{{.NetworkSettings.Ports}} {{.HostConfig.PortBindings}}", of), "map[] map[]");
        assert_eq!(inspect("{{.Config.User}}", of), "bot");
        assert_eq!(inspect("{{range .Mounts}}{{.Destination}} {{end}}", of), disk);
    }

    // Open a page with two buttons, read it, and post a screenshot.
    let web = pages().await;
    let page = web(
        "<title>Hello</title><h1>Hello from Bosun</h1><button id=a style='font-size:40px' onclick=\"document.title='A'\">Alpha</button> <button id=b style='font-size:40px' onclick=\"document.title='B'\">Beta</button>",
    );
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
    assert!(png.as_str().unwrap().starts_with("iVBORw0KGgo"), "a PNG");

    // With the browser running, the agent's shell still sees nothing of the desktop: no screen
    // sockets, no DevTools port, no browser profile, no browser process.
    let done = say(
        &c,
        chat,
        r#"[[show:computer_exec {"command":"ls /tmp/bosun | wc -l; curl -s -m 2 127.0.0.1:9223/json/version >/dev/null && echo devtools || echo no-devtools; ls -A /seat | wc -l; pgrep -c chromium; true"}]]"#,
    )
    .await;
    assert!(text_of(&done).contains("computer_exec → 0\nno-devtools\n0\n0"), "{}", text_of(&done));

    // Where the two buttons are on the screen (not just in the page).
    let seat = h.daemon.seat(id(&robo)).unwrap().expect("a seat");
    let mut cdp = Cdp::connect(h.daemon.sandbox.as_ref(), &screen_box, seat.cdp_port()).await.unwrap();
    let spots = cdp
        .eval("JSON.stringify(['a','b'].map((i) => { const r = document.getElementById(i).getBoundingClientRect(); return [Math.round(r.left + r.width / 2 + window.screenX), Math.round(r.top + r.height / 2 + window.screenY + window.outerHeight - window.innerHeight)] }))")
        .await
        .unwrap();
    let spots: Vec<(u16, u16)> = serde_json::from_str(spots.as_str().unwrap()).unwrap();
    drop(cdp);

    // The bot sees its whole screen as a picture, and the browser is on it.
    let png = h.daemon.computer_observe(id(&robo)).await.unwrap();
    assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
    assert_eq!(
        (
            u32::from_be_bytes(png[16..20].try_into().unwrap()),
            u32::from_be_bytes(png[20..24].try_into().unwrap())
        ),
        (1280, 800)
    );
    assert!(png.len() > 8000, "not an empty screen: {} bytes", png.len());
    let done = say(&c, chat, r#"[[show:computer_observe {}]]"#).await;
    assert!(text_of(&done).contains("Your screen right now"), "{}", text_of(&done));

    // Watching: a real VNC stream of the 1280x800 desktop. Clicks sent over it do nothing.
    let screen = c.call("computer.screen", json!({ "bot_id": robo["id"] })).await.unwrap();
    let (mut view, w, hgt) = Rfb::open(open_screen(&h, &screen).await.unwrap()).await;
    assert_eq!((w, hgt), (1280, 800));
    view.click(spots[0].0, spots[0].1).await;
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert_eq!(title(&robo).await, "Hello", "a watcher cannot click");

    // Control: the owner's click lands, and the bot is kept off the screen meanwhile.
    let screen = c.call("computer.screen", json!({ "bot_id": robo["id"], "control": true })).await.unwrap();
    let (mut control, _, _) = Rfb::open(open_screen(&h, &screen).await.unwrap()).await;
    control.click(spots[0].0, spots[0].1).await;
    // The bot may not even look now, so the test reads the page itself.
    let page_title = || async {
        let mut cdp = Cdp::connect(h.daemon.sandbox.as_ref(), &screen_box, seat.cdp_port()).await.unwrap();
        cdp.eval("document.title").await.unwrap().as_str().unwrap_or("").to_string()
    };
    eventually(|| async { (page_title().await == "A").then_some(()) }).await;
    assert!(
        title(&robo).await.contains("Your owner is using your screen"),
        "the agent cannot read the page now"
    );
    let act = format!(
        r#"[[show:computer_act {{"actions":[{{"type":"click","x":{},"y":{}}}]}}]]"#,
        spots[1].0, spots[1].1
    );
    let done = say(&c, chat, &act).await;
    assert!(text_of(&done).contains("Your owner is using your screen"), "{}", text_of(&done));
    assert_eq!(page_title().await, "A");

    // Released: the control socket is gone from the desktop and the agent's own click lands.
    c.call("computer.release", json!({ "bot_id": robo["id"] })).await.unwrap();
    let sockets = h
        .daemon
        .sandbox
        .run(&screen_box, "/", &argv(&["ls", "/tmp/bosun"]), Duration::from_secs(20))
        .await
        .unwrap()
        .text()
        .unwrap();
    assert!(sockets.contains("view-1.sock") && !sockets.contains("control-1.sock"), "{sockets}");
    let done = say(&c, chat, &act).await;
    assert!(text_of(&done).contains("Did 1 action(s)"), "{}", text_of(&done));
    eventually(|| async { (title(&robo).await == "B").then_some(()) }).await;

    // The browser will not show local files or its own settings, however it is asked.
    let done = say(
        &c,
        chat,
        r#"[[show:browser_open {"url":"file:///etc/passwd"}]] [[show:browser_open {"url":"chrome://settings/cookies"}]] [[show:browser_read {}]]"#,
    )
    .await;
    assert!(!text_of(&done).contains("root:"), "{}", text_of(&done));
    assert!(!text_of(&done).to_lowercase().contains("cookies and"), "{}", text_of(&done));

    // A file the browser downloads reaches the shell only when the daemon carries it across.
    let link = web(
        "<title>Files</title><a id=d download='report.txt' href='data:text/plain,hello-download'>get</a>",
    );
    say(
        &c,
        chat,
        &format!(r##"[[do:browser_open {{"url":"{link}"}}]] [[do:browser_click {{"target":"#d"}}]]"##),
    )
    .await;
    eventually(|| async {
        let done = say(&c, chat, r#"[[show:browser_downloads {}]]"#).await;
        text_of(&done).contains("Moved 1 file(s) into downloads/: report.txt").then_some(())
    })
    .await;
    let done = say(&c, chat, r#"[[show:computer_exec {"command":"cat downloads/report.txt"}]]"#).await;
    assert!(text_of(&done).contains("hello-download"), "{}", text_of(&done));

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
    let mut cdp = Cdp::connect(h.daemon.sandbox.as_ref(), &screen_box, seat.cdp_port()).await.unwrap();
    let jar = cdp.call("Network.getAllCookies", json!({})).await.unwrap();
    drop(cdp);
    let got = jar["cookies"]
        .as_array()
        .unwrap()
        .iter()
        .find(|k| k["name"] == "session")
        .expect("the cookie is in the browser");
    assert_eq!(got["value"], "fixture-cookie-value");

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

    // Idle: the computer stops and the open screen closes. Its files are there when it starts
    // again, and so is the page its browser was on (the browser writes that down every few seconds).
    let stays = web("<title>Stays</title>still here");
    let done = say(&c, chat, &format!(r#"[[show:browser_open {{"url":"{stays}"}}]]"#)).await;
    assert!(text_of(&done).contains("Opened: Stays"), "{}", text_of(&done));
    tokio::time::sleep(Duration::from_secs(8)).await;
    assert_eq!(h.daemon.reap_idle_computers().await, 1);
    assert_eq!(h.daemon.sandbox.state(&name).await.unwrap(), State::Stopped);
    assert_eq!(h.daemon.sandbox.state(&screen_box).await.unwrap(), State::Stopped);
    // Whatever was still on its way arrives, then the stream ends.
    while next_bytes(&mut view.ws).await.is_some() {}
    assert!(
        c.call("computer.screen", json!({ "bot_id": robo["id"] })).await.is_err(),
        "watching does not wake it"
    );
    let back = web("<title>Back</title>again");
    let done = say(
        &c,
        chat,
        &format!(
            r#"[[show:computer_exec {{"command":"cat /data/note.txt"}}]] [[show:browser_read {{}}]] [[show:browser_open {{"url":"{back}"}}]]"#
        ),
    )
    .await;
    assert!(text_of(&done).contains("computer_exec → kept"), "{}", text_of(&done));
    assert!(text_of(&done).contains("still here"), "{}", text_of(&done));
    assert!(text_of(&done).contains("Opened: Back"), "{}", text_of(&done));
    assert_eq!(h.daemon.sandbox.state(&name).await.unwrap(), State::Running);

    // Team: two bots share a shell with a folder each. Each keeps a desktop of its own.
    let (ada, ben) = (automation_bot(&c, "Ada").await, automation_bot(&c, "Ben").await);
    cleanup.0.extend([desk(&ada), desk(&ben)]);
    for (bot, word) in [(&ada, "Apple"), (&ben, "Banana")] {
        c.call("computer.set_mode", json!({ "bot_id": bot["id"], "mode": "team" })).await.unwrap();
        let open = format!(
            r#"[[show:browser_open {{"url":"{}"}}]] [[show:computer_exec {{"command":"pwd && echo {word} > mine.txt"}}]]"#,
            web(&format!("<title>{word}</title>{word}"))
        );
        let done = say(&c, bot["chat_id"].as_str().unwrap(), &open).await;
        assert!(text_of(&done).contains(&format!("Opened: {word}")), "{}", text_of(&done));
        assert!(text_of(&done).contains(&format!("/data/bots/{}", id(bot))), "{}", text_of(&done));
    }
    assert_eq!((title(&ada).await.as_str(), title(&ben).await.as_str()), ("Apple", "Banana"));
    let (a, b) = (row(&c, &ada).await, row(&c, &ben).await);
    assert_eq!((a["computer"].as_str(), b["computer"].as_str()), (Some(team.as_str()), Some(team.as_str())));
    assert_ne!(desk(&ada), desk(&ben));
    let screen = c.call("computer.screen", json!({ "bot_id": ben["id"] })).await.unwrap();
    let (_ben_view, w, _) = Rfb::open(open_screen(&h, &screen).await.unwrap()).await;
    assert_eq!(w, 1280);
    // Removing one bot leaves the other's desktop and files alone.
    c.call("bot.delete", json!({ "id": ada["id"] })).await.unwrap();
    let done = say(
        &c,
        ben["chat_id"].as_str().unwrap(),
        r#"[[show:computer_exec {"command":"cat mine.txt; ls /data/bots | wc -l"}]]"#,
    )
    .await;
    assert!(text_of(&done).contains("Banana\n1"), "{}", text_of(&done));
    assert_eq!(title(&ben).await, "Banana");
    c.call("bot.delete", json!({ "id": ben["id"] })).await.unwrap();
    assert_eq!(h.daemon.sandbox.state(&team).await.unwrap(), State::Missing);

    // Deleting the bot removes both containers and their disks.
    c.call("bot.delete", json!({ "id": robo["id"] })).await.unwrap();
    assert_eq!(h.daemon.sandbox.state(&name).await.unwrap(), State::Missing);
    assert_eq!(h.daemon.sandbox.state(&screen_box).await.unwrap(), State::Missing);
    let volumes = std::process::Command::new("docker").args(["volume", "ls", "-q"]).output().unwrap();
    let volumes = String::from_utf8_lossy(&volumes.stdout).to_string();
    assert!(!volumes.lines().any(|v| cleanup.0.iter().any(|n| n == v)), "{volumes}");
    h.stop().await;
}

#[tokio::test]
#[ignore = "needs Docker and the internet (example.com); builds the computer image on first run"]
async fn sign_in_codes_are_filled_without_the_bot_seeing_them() {
    let docker = DockerSandbox::new("docker".into(), "test".into());
    assert!(docker.available().await, "Docker is not running");
    docker.ensure_image().await.expect("the computer image builds");
    let home = tempfile::tempdir().unwrap();
    let h = start_with(home.path(), |c| c.background = false).await;
    let c = client(&h).await;
    let robo = automation_bot(&c, "Robo").await;
    let chat = robo["chat_id"].as_str().unwrap();
    let _cleanup = Cleanup(vec![computer(&robo), desk(&robo)]);
    // Fake credentials for a real, harmless site.
    const SEED: &str = "JBSWY3DPEHPK3PXP";
    for (name, seed) in [("Authed", Some(SEED.to_string())), ("Texted", None)] {
        h.daemon
            .vault_put(
                name,
                "example.com",
                Some("kit".into()),
                "",
                &Secret::Login { password: "fixture-password".into(), totp_seed: seed },
            )
            .unwrap();
    }

    // A sign-in page on the login's site, with a code field and a row of one-character boxes.
    let done = say(&c, chat, r#"[[show:browser_open {"url":"https://example.com/"}]]"#).await;
    assert!(text_of(&done).contains("Opened: Example Domain"), "{}", text_of(&done));
    let seat = h.daemon.seat(id(&robo)).unwrap().expect("a seat");
    let page = |html: &str| {
        let (h, desk, seat, html) = (&h, desk(&robo), seat.clone(), html.to_string());
        async move {
            let mut cdp = Cdp::connect(h.daemon.sandbox.as_ref(), &desk, seat.cdp_port()).await.unwrap();
            cdp.eval(&format!("document.body.innerHTML = {}; true", serde_json::to_string(&html).unwrap()))
                .await
                .unwrap();
        }
    };
    let value = |js: &str| {
        let (h, desk, seat, js) = (&h, desk(&robo), seat.clone(), js.to_string());
        async move {
            let mut cdp = Cdp::connect(h.daemon.sandbox.as_ref(), &desk, seat.cdp_port()).await.unwrap();
            cdp.eval(&js).await.unwrap().as_str().unwrap_or("").to_string()
        }
    };
    page("<form><input name=postcode><input name=otp autocomplete=one-time-code></form>").await;

    // Nothing is filled before the owner approves the login.
    let done = say(&c, chat, r#"[[show:browser_fill_code {"vault":"Authed"}]]"#).await;
    assert!(text_of(&done).contains("Not approved"), "{}", text_of(&done));

    // With a code secret, Bosun makes the code and fills it. The agent's chat never holds it.
    c.call("chat.send", json!({ "chat_id": chat, "text": r#"[[do:vault_request {"entry":"Authed"}]] [[show:browser_fill_code {"vault":"Authed"}]]"# })).await.unwrap();
    let (_, p) =
        c.wait_note(WAIT, |m, p| m == "chat.event" && p["event"]["block"]["type"] == "vault").await.unwrap();
    c.call("card.answer", json!({ "card_id": p["event"]["block"]["card_id"], "answer": "allow" }))
        .await
        .unwrap();
    let done = wait_done(&c, chat).await;
    assert!(text_of(&done).contains("Filled the one-time code"), "{}", text_of(&done));
    let code = value("document.querySelector('[name=otp]').value").await;
    let now = h.daemon.now() / 1000;
    assert!(
        [now - 30, now].iter().any(|t| bosund::vault::totp(SEED, *t).unwrap() == code),
        "the current code went in: {code}"
    );
    assert_eq!(value("document.querySelector('[name=postcode]').value").await, "", "not the postcode");
    let history = c.call("chat.messages", json!({ "chat_id": chat })).await.unwrap().to_string();
    assert!(!history.contains(&code) && !history.contains(SEED), "the code is not in the chat");

    // A row of boxes gets one character each.
    page(&format!("<form>{}</form>", "<input maxlength=1>".repeat(6))).await;
    let done = say(&c, chat, r#"[[show:browser_fill_code {"vault":"Authed"}]]"#).await;
    assert!(text_of(&done).contains("Filled the one-time code"), "{}", text_of(&done));
    let boxes = value("[...document.querySelectorAll('input')].map((i) => i.value).join('')").await;
    assert_eq!(boxes.len(), 6, "{boxes}");
    assert!(boxes.chars().all(|ch| ch.is_ascii_digit()), "{boxes}");

    // Without a secret the owner is asked for the code that came by text. The card takes it
    // straight to the page: it is stored as "given", never as the code.
    page("<form><input name=verification_code></form>").await;
    c.call("chat.send", json!({ "chat_id": chat, "text": r#"[[do:vault_request {"entry":"Texted"}]] [[show:browser_fill_code {"vault":"Texted"}]]"# })).await.unwrap();
    let (_, p) =
        c.wait_note(WAIT, |m, p| m == "chat.event" && p["event"]["block"]["type"] == "vault").await.unwrap();
    c.call("card.answer", json!({ "card_id": p["event"]["block"]["card_id"], "answer": "allow" }))
        .await
        .unwrap();
    let (_, p) =
        c.wait_note(WAIT, |m, p| m == "chat.event" && p["event"]["block"]["type"] == "code").await.unwrap();
    let card = p["event"]["block"]["card_id"].clone();
    assert_eq!(p["event"]["block"]["origin"], "https://example.com");
    assert_eq!(p["event"]["block"]["page"], "https://example.com/");
    assert!(
        c.call("card.answer", json!({ "card_id": card, "answer": "12<script>" })).await.is_err(),
        "not a code"
    );
    c.call("card.answer", json!({ "card_id": card, "answer": " 482 913 " })).await.unwrap();
    let done = wait_done(&c, chat).await;
    assert!(text_of(&done).contains("Filled the one-time code"), "{}", text_of(&done));
    assert_eq!(value("document.querySelector('[name=verification_code]').value").await, "482913");
    assert_eq!(h.daemon.db.card(card.as_str().unwrap()).unwrap().answer.as_deref(), Some("given"));
    let history = c.call("chat.messages", json!({ "chat_id": chat })).await.unwrap().to_string();
    assert!(!history.contains("482913") && !history.contains("482 913"), "the code is not in the chat");

    // The owner can decline.
    c.call(
        "chat.send",
        json!({ "chat_id": chat, "text": r#"[[show:browser_fill_code {"vault":"Texted"}]]"# }),
    )
    .await
    .unwrap();
    let (_, p) =
        c.wait_note(WAIT, |m, p| m == "chat.event" && p["event"]["block"]["type"] == "code").await.unwrap();
    c.call("card.answer", json!({ "card_id": p["event"]["block"]["card_id"], "answer": "" })).await.unwrap();
    let done = wait_done(&c, chat).await;
    assert!(text_of(&done).contains("declined"), "{}", text_of(&done));

    // Never on another site, and never where there is no code field.
    page("<form><input type=password></form>").await;
    let done = say(&c, chat, r#"[[show:browser_fill_code {"vault":"Authed"}]]"#).await;
    assert!(text_of(&done).contains("no one-time code field"), "{}", text_of(&done));
    let elsewhere = pages().await("<input name=otp>");
    let done = say(
        &c,
        chat,
        &format!(
            r#"[[do:browser_open {{"url":"{elsewhere}"}}]] [[show:browser_fill_code {{"vault":"Authed"}}]]"#
        ),
    )
    .await;
    assert!(text_of(&done).contains("may only be filled in on https://example.com"), "{}", text_of(&done));

    // A bot cannot read a filled value back through a selector that tests it.
    let done = say(&c, chat, r#"[[show:browser_click {"target":"input[name=otp][value^='1']"}]] [[show:browser_type {"selector":"input[ VALUE='x']","text":"y"}]]"#).await;
    assert_eq!(
        text_of(&done).matches("selectors may not test a field's value").count(),
        2,
        "{}",
        text_of(&done)
    );
    h.stop().await;
}
