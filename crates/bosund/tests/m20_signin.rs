//! One-click sign-in for subscription accounts, played by the fake CLIs: the "browser" is the
//! test dropping `.fake-approve` in the account's folder.

mod common;

use std::path::{Path, PathBuf};

use bosun_cli::Client;
use common::*;
use serde_json::{Value, json};

struct Setup {
    home: tempfile::TempDir,
    own: tempfile::TempDir,
}

fn setup() -> Setup {
    let s = Setup { home: tempfile::tempdir().unwrap(), own: tempfile::tempdir().unwrap() };
    // The owner's own setup: shared parts, and a sign-in that must stay private.
    let claude = s.own.path().join("claude");
    std::fs::create_dir_all(claude.join("skills/hello")).unwrap();
    std::fs::write(claude.join("settings.json"), "{}").unwrap();
    std::fs::write(claude.join(".credentials.json"), "{\"fake\":true}").unwrap();
    std::fs::write(claude.join(".fake-login"), "owner@example.com\nmax\n").unwrap();
    let codex = s.own.path().join("codex");
    std::fs::create_dir_all(&codex).unwrap();
    std::fs::write(codex.join("config.toml"), "model = \"fake\"\n").unwrap();
    s
}

async fn start(s: &Setup) -> bosund::Handle {
    let own = s.own.path().to_path_buf();
    start_with(s.home.path(), move |c| {
        c.claude_bin = env!("CARGO_BIN_EXE_bosun-fake-harness").into();
        c.codex_bin = env!("CARGO_BIN_EXE_bosun-fake-codex").into();
        c.claude_config_dir = Some(own.join("claude"));
        c.codex_home = Some(own.join("codex"));
    })
    .await
}

fn folder(home: &Path, id: &str, harness: &str) -> PathBuf {
    home.join("accounts").join(id).join(harness)
}

async fn get(c: &Client, id: &str) -> Value {
    c.call("account.signin.get", json!({ "id": id })).await.unwrap()
}

/// Wait until the sign-in leaves "waiting".
async fn settled(c: &Client, id: &str) -> Value {
    eventually(|| async {
        let s = get(c, id).await;
        (s["state"] != "waiting").then_some(s)
    })
    .await
}

#[tokio::test]
async fn signing_in_to_claude_adds_an_account_with_its_own_folder() {
    let s = setup();
    let h = start(&s).await;
    let c = client(&h).await;

    let started = c.call("account.signin.start", json!({ "harness": "claude" })).await.unwrap();
    assert_eq!(started["state"], "waiting");
    let id = started["id"].as_str().unwrap().to_string();

    // The page the CLI gave its browser shows up, not the one it printed.
    let url = eventually(|| async {
        let s = get(&c, &id).await;
        (s["url"] == "https://claude.test/oauth/authorize?fake=1").then_some(s["url"].clone())
    })
    .await;
    assert_eq!(url, "https://claude.test/oauth/authorize?fake=1");

    let dir = folder(s.home.path(), &id, "claude");
    // The owner's settings and skills are shared; their sign-in is not.
    assert!(dir.join("settings.json").is_symlink());
    assert!(dir.join("skills/hello").is_dir());
    assert!(!dir.join(".credentials.json").exists());

    std::fs::write(dir.join(".fake-approve"), "work@example.com\nmax\n").unwrap();
    let done = settled(&c, &id).await;
    assert_eq!(done["state"], "done", "{done}");
    let account = &done["account"];
    assert_eq!(account["email"], "work@example.com");
    assert_eq!(account["plan"], "max");
    assert_eq!(account["name"], "work@example.com (Max)");
    assert_eq!(account["kind"], "login");
    assert_eq!(account["id"], id.as_str());
    let stored = PathBuf::from(account["config_dir"].as_str().unwrap());
    assert_eq!(stored, dir.canonicalize().unwrap(), "the path the login used, as it was used");

    let list = c.call("account.list", json!({})).await.unwrap();
    assert_eq!(list.as_array().unwrap().len(), 1);

    // The same account again is refused, and its folder is signed out and cleared.
    let again = c.call("account.signin.start", json!({ "harness": "claude" })).await.unwrap();
    let again_id = again["id"].as_str().unwrap().to_string();
    let again_dir = folder(s.home.path(), &again_id, "claude");
    eventually(|| async { again_dir.exists().then_some(()) }).await;
    std::fs::write(again_dir.join(".fake-approve"), "WORK@example.com\nmax\n").unwrap();
    let refused = settled(&c, &again_id).await;
    assert_eq!(refused["state"], "failed");
    assert!(refused["error"].as_str().unwrap().contains("already added"), "{refused}");
    assert!(!again_dir.exists());
    let logouts = std::fs::read_to_string(s.home.path().join("accounts/.fake-logouts")).unwrap_or_default();
    assert!(logouts.contains(&again_id), "the refused sign-in was signed out: {logouts}");

    // The owner's own default account is refused too.
    let own = c.call("account.signin.start", json!({ "harness": "claude" })).await.unwrap();
    let own_id = own["id"].as_str().unwrap().to_string();
    let own_dir = folder(s.home.path(), &own_id, "claude");
    eventually(|| async { own_dir.exists().then_some(()) }).await;
    std::fs::write(own_dir.join(".fake-approve"), "owner@example.com\nmax\n").unwrap();
    let refused = settled(&c, &own_id).await;
    assert!(refused["error"].as_str().unwrap().contains("it is the Default account"), "{refused}");
    // The default account is listed, so the owner sees why.
    let defaults = c.call("account.defaults", json!({})).await.unwrap();
    let claude =
        defaults.as_array().unwrap().iter().find(|d| d["harness"] == "claude").expect("a default for claude");
    assert_eq!(claude["email"], "owner@example.com", "{defaults}");

    // Removing the account signs it out and deletes its folder.
    c.call("account.remove", json!({ "id": id })).await.unwrap();
    assert!(!dir.exists());
    let logouts = std::fs::read_to_string(s.home.path().join("accounts/.fake-logouts")).unwrap();
    assert!(logouts.contains(&id));
    assert!(s.own.path().join("claude/settings.json").exists(), "the owner's own setup stays");
    assert!(c.call("account.list", json!({})).await.unwrap().as_array().unwrap().is_empty());
}

#[tokio::test]
async fn a_sign_in_can_be_cancelled_or_fail() {
    let s = setup();
    let h = start(&s).await;
    let c = client(&h).await;

    let started = c.call("account.signin.start", json!({ "harness": "claude" })).await.unwrap();
    let id = started["id"].as_str().unwrap().to_string();
    let dir = folder(s.home.path(), &id, "claude");
    c.call("account.signin.cancel", json!({ "id": id })).await.unwrap();
    let cancelled = settled(&c, &id).await;
    assert_eq!(cancelled["state"], "cancelled");
    assert_eq!(cancelled["error"], "");
    assert!(!dir.exists());

    let started = c.call("account.signin.start", json!({ "harness": "claude" })).await.unwrap();
    let id = started["id"].as_str().unwrap().to_string();
    let dir = folder(s.home.path(), &id, "claude");
    eventually(|| async { dir.exists().then_some(()) }).await;
    std::fs::write(dir.join(".fake-approve"), "fail").unwrap();
    let failed = settled(&c, &id).await;
    assert_eq!(failed["state"], "failed");
    assert_eq!(failed["error"], "Login failed: the browser said no");
    assert!(c.call("account.list", json!({})).await.unwrap().as_array().unwrap().is_empty());

    let bad = c.call("account.signin.start", json!({ "harness": "fake" })).await;
    assert!(bad.is_err());

    // One sign-in per agent at a time: a second start gets the one waiting.
    let one = c.call("account.signin.start", json!({ "harness": "claude" })).await.unwrap();
    let two = c.call("account.signin.start", json!({ "harness": "claude" })).await.unwrap();
    assert_eq!(one["id"], two["id"]);
    c.call("account.signin.cancel", json!({ "id": one["id"] })).await.unwrap();
}

#[tokio::test]
async fn a_folder_given_by_hand_is_never_deleted_or_signed_out() {
    let s = setup();
    let h = start(&s).await;
    let c = client(&h).await;
    let accounts = s.home.path().join("accounts");
    std::fs::create_dir_all(accounts.join("acct_keep/claude")).unwrap();
    // Bosun's own folders cannot be named by hand, however the path is spelled.
    for dir in [
        accounts.join("acct_keep/claude"),
        accounts.clone(),
        accounts.join("../../escape"),
        s.own.path().join("claude/../claude"),
    ] {
        let r = c.call("account.add", json!({ "name": "x", "harness": "claude", "config_dir": dir })).await;
        assert!(r.is_err(), "{} was taken", dir.display());
    }
    // A folder of the owner's own is added, and removing the account leaves it alone.
    let own = s.own.path().join("claude");
    let a = c
        .call("account.add", json!({ "name": "mine", "harness": "claude", "config_dir": own }))
        .await
        .unwrap();
    c.call("account.remove", json!({ "id": a["id"] })).await.unwrap();
    assert!(own.join(".fake-login").exists(), "not signed out");
    assert!(own.join("settings.json").exists());
    assert!(accounts.join("acct_keep/claude").exists());
}

#[tokio::test]
async fn signing_in_to_codex_reads_who_from_the_sign_in() {
    let s = setup();
    let h = start(&s).await;
    let c = client(&h).await;

    let started = c.call("account.signin.start", json!({ "harness": "codex" })).await.unwrap();
    let id = started["id"].as_str().unwrap().to_string();
    // Codex prints its page.
    eventually(|| async {
        (get(&c, &id).await["url"] == "https://auth.codex.test/oauth/authorize?fake=1").then_some(())
    })
    .await;
    let dir = folder(s.home.path(), &id, "codex");
    assert!(dir.join("config.toml").is_symlink());
    std::fs::write(dir.join(".fake-approve"), "chat@example.com\npro\n").unwrap();
    let done = settled(&c, &id).await;
    assert_eq!(done["state"], "done", "{done}");
    assert_eq!(done["account"]["email"], "chat@example.com");
    assert_eq!(done["account"]["plan"], "pro");
    assert_eq!(done["account"]["harness"], "codex");
}
