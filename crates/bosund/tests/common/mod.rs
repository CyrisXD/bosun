//! Shared helpers for daemon integration tests.
#![allow(dead_code)]

use std::path::Path;
use std::time::Duration;

use bosun_cli::Client;
use bosund::{Config, Handle};
use serde_json::{Value, json};

pub const WAIT: Duration = Duration::from_secs(15);

/// Start a daemon on a temp home with a free port.
pub async fn start(home: &Path) -> Handle {
    start_with(home, |_| {}).await
}

pub async fn start_with(home: &Path, tweak: impl FnOnce(&mut Config)) -> Handle {
    let mut config = Config::for_home(home);
    config.fake_harness = Some(env!("CARGO_BIN_EXE_bosun-fake-harness").into());
    config.host_name = Some("test-host".into());
    tweak(&mut config);
    bosund::start(config).await.expect("daemon starts")
}

pub async fn client(h: &Handle) -> Client {
    Client::connect(&h.url(), h.token()).await.expect("client connects")
}

pub async fn make_bot(c: &Client, name: &str) -> Value {
    c.call("bot.create", json!({ "name": name, "colour": "#44e3ff", "kind": "project" })).await.expect("bot")
}

/// Wait for a `changed` signal on `topic`.
pub async fn wait_changed(c: &Client, topic: &str) -> bool {
    c.wait_note(WAIT, |m, p| m == "changed" && p["topic"] == topic).await.is_some()
}
