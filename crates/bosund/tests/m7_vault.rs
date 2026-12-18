//! M7 checks: a agent's vault request without approval gets nothing, and with approval the value is
//! added only on the entry's origin and never shown; approval modes (Auto, block list, unattended
//! expiry); cookie import from a fixture cookie database made here (never a real browser's).

mod common;

use std::net::SocketAddr;
use std::sync::{Arc, Mutex};

use axum::Router;
use axum::http::HeaderMap;
use axum::routing::any;
use bosun_cli::Client;
use bosund::FakeClock;
use bosund::cookies::encrypt_v10;
use bosund::vault::Secret;
use common::*;
use serde_json::{Value, json};

const KEY: &str = "sk-test-0123456789abcdef-not-real";

/// A site that says back the Authorization and Cookie headers it was sent, and remembers them.
async fn echo_site() -> (SocketAddr, Arc<Mutex<Vec<String>>>) {
    let seen = Arc::new(Mutex::new(vec![]));
    let log = seen.clone();
    let app = Router::new().fallback(any(move |headers: HeaderMap| {
        let log = log.clone();
        async move {
            let get = |k: &str| headers.get(k).and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
            let line = format!("auth={} cookie={}", get("authorization"), get("cookie"));
            log.lock().unwrap().push(line.clone());
            line
        }
    }));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (addr, seen)
}

/// Wait for a card of this kind in a chat and return its id.
async fn next_card(c: &Client, kind: &str) -> Value {
    let (_, p) = c
        .wait_note(WAIT, |m, p| m == "chat.event" && p["event"]["block"]["type"] == kind)
        .await
        .unwrap_or_else(|| panic!("a {kind} card"));
    p["event"]["block"]["card_id"].clone()
}

#[tokio::test]
async fn a_vault_value_is_used_only_after_approval_and_only_on_its_origin() {
    let home = tempfile::tempdir().unwrap();
    let h = start(home.path()).await;
    let c = client(&h).await;
    let bot = make_bot(&c, "Courier").await;
    let chat = bot["chat_id"].as_str().unwrap();
    let (site, seen) = echo_site().await;
    let (other, seen_other) = echo_site().await;

    let entry = c
        .call("vault.add", json!({ "kind": "api_key", "name": "Echo key", "origin": format!("http://{site}"), "secret": KEY }))
        .await
        .unwrap();
    assert_eq!(entry["origin"], format!("http://{site}"));
    // Clients get names and sites, never values; the database holds no plain text.
    let listed = c.call("vault.list", json!({})).await.unwrap();
    assert!(!listed.to_string().contains(KEY));
    let db = std::fs::read(home.path().join("bosun.db")).unwrap();
    assert!(!db.windows(KEY.len()).any(|w| w == KEY.as_bytes()), "the key is not stored in the clear");
    assert!(
        c.call(
            "vault.add",
            json!({ "kind": "api_key", "name": "Echo key", "origin": "x.test", "secret": "k" })
        )
        .await
        .is_err()
    );

    // The bot can see that the entry exists.
    let done = say(&c, chat, "[[show:vault_list {}]]").await;
    assert!(text_of(&done).contains(&format!("Echo key (api_key) for http://{site}")));
    assert!(!text_of(&done).contains(KEY));

    // Without approval: nothing comes back and nothing is sent.
    let use_it = format!(r#"[[show:http_request {{"url":"http://{site}/me","vault":"Echo key"}}]]"#);
    let done = say(&c, chat, &use_it).await;
    assert!(text_of(&done).contains("Not approved"), "{}", text_of(&done));
    assert!(seen.lock().unwrap().is_empty());

    // Denied: still nothing.
    c.call("chat.send", json!({ "chat_id": chat, "text": format!(r#"[[show:vault_request {{"entry":"Echo key","reason":"check the account"}}]] {use_it}"#) }))
        .await
        .unwrap();
    let card = next_card(&c, "vault").await;
    c.call("card.answer", json!({ "card_id": card, "answer": "deny" })).await.unwrap();
    let done = wait_done(&c, chat).await;
    assert!(text_of(&done).contains("The owner said no."), "{}", text_of(&done));
    assert_eq!(block(&done, "vault").unwrap()["decision"], "deny");
    assert!(seen.lock().unwrap().is_empty());

    // Approved: the daemon adds the key on the entry's site, and only there. The agent's text
    // shows the answer with the key blanked out.
    let elsewhere = format!(r#"[[show:http_request {{"url":"http://{other}/me","vault":"Echo key"}}]]"#);
    c.call("chat.send", json!({ "chat_id": chat, "text": format!(r#"[[do:vault_request {{"entry":"Echo key"}}]] {use_it} {elsewhere}"#) }))
        .await
        .unwrap();
    let card = next_card(&c, "vault").await;
    c.call("card.answer", json!({ "card_id": card, "answer": "allow" })).await.unwrap();
    let done = wait_done(&c, chat).await;
    let text = text_of(&done);
    assert_eq!(seen.lock().unwrap().as_slice(), [format!("auth=Bearer {KEY} cookie=")]);
    assert!(text.contains("HTTP 200\nauth=Bearer [redacted]"), "{text}");
    assert!(!done.to_string().contains(KEY), "the value never reaches the chat");
    assert!(
        text.contains(&format!("Echo key may only be used on http://{site}. Nothing was sent.")),
        "{text}"
    );
    assert!(seen_other.lock().unwrap().is_empty(), "another origin gets nothing");

    // Another bot has no approval.
    let stranger = make_bot(&c, "Stranger").await;
    let done = say(&c, stranger["chat_id"].as_str().unwrap(), &use_it).await;
    assert!(text_of(&done).contains("Not approved"));
    assert_eq!(seen.lock().unwrap().len(), 1);

    // A login is sent as HTTP Basic, and its echo is hidden too.
    c.call("vault.add", json!({ "kind": "login", "name": "Echo login", "origin": format!("http://{site}"), "username": "kit", "secret": "correct-horse-battery" }))
        .await
        .unwrap();
    c.call("chat.send", json!({ "chat_id": chat, "text": format!(r#"[[do:vault_request {{"entry":"Echo login"}}]] [[show:http_request {{"url":"http://{site}/","vault":"Echo login"}}]]"#) }))
        .await
        .unwrap();
    let card = next_card(&c, "vault").await;
    c.call("card.answer", json!({ "card_id": card, "answer": "always" })).await.unwrap();
    let done = wait_done(&c, chat).await;
    assert!(seen.lock().unwrap()[1].starts_with("auth=Basic "));
    assert!(text_of(&done).contains("auth=Basic [redacted]"), "{}", text_of(&done));
    // "Always" needs no card next time.
    let done = say(&c, chat, r#"[[show:vault_request {"entry":"Echo login"}]]"#).await;
    assert!(text_of(&done).contains("Already approved"));
    assert!(block(&done, "vault").is_none());

    // Deleting an entry ends its use.
    c.call("vault.delete", json!({ "id": entry["id"] })).await.unwrap();
    let done = say(&c, chat, &use_it).await;
    assert!(text_of(&done).contains("no vault entry called"));
    h.stop().await;

    // The key file is private, and the entries still open after a restart.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(home.path().join("vault.key")).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }
    let h = start(home.path()).await;
    let rows = h.daemon.db.vault_rows().unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(
        h.daemon.vault_secret(&rows[0]).unwrap(),
        Secret::Login { password: "correct-horse-battery".into(), totp_seed: None }
    );
    h.stop().await;
}

#[tokio::test]
async fn a_login_keeps_a_sealed_one_time_code_secret() {
    let home = tempfile::tempdir().unwrap();
    let h = start(home.path()).await;
    let c = client(&h).await;
    // Fake secrets for a fake site.
    const SEED: &str = "JBSWY3DPEHPK3PXP";
    let link = format!("otpauth://totp/Example:kit?secret={SEED}&issuer=Example&digits=8");

    // A secret that is not one is refused, and nothing is stored.
    let bad = c
        .call("vault.add", json!({ "kind": "login", "name": "Site", "origin": "example.test", "username": "kit", "secret": "fixture-password", "totp_seed": "not base32!" }))
        .await;
    assert!(bad.is_err());
    assert!(h.daemon.db.vault_rows().unwrap().is_empty());

    // An otpauth link from a QR code is taken as it is. Only a safe note comes back.
    let entry = c
        .call("vault.add", json!({ "kind": "login", "name": "Site", "origin": "example.test", "username": "kit", "secret": "fixture-password", "totp_seed": link }))
        .await
        .unwrap();
    assert_eq!(entry["detail"], "with one-time codes");
    let listed = c.call("vault.list", json!({})).await.unwrap().to_string();
    assert!(!listed.contains(SEED) && !listed.contains("fixture-password"), "{listed}");
    for file in ["bosun.db", "bosun.db-wal"] {
        let raw = std::fs::read(home.path().join(file)).unwrap_or_default();
        assert!(!raw.windows(SEED.len()).any(|w| w == SEED.as_bytes()), "the secret is sealed in {file}");
    }

    // The secret can be changed and removed later; the password stays.
    let id = entry["id"].clone();
    let changed = c.call("vault.set_totp", json!({ "id": id, "totp_seed": SEED })).await.unwrap();
    assert_eq!(changed["detail"], "with one-time codes");
    assert!(
        c.call("vault.set_totp", json!({ "id": id, "totp_seed": "otpauth://hotp/x?secret=AAAA" }))
            .await
            .is_err()
    );
    let row = h.daemon.db.vault_rows().unwrap().remove(0);
    assert_eq!(
        h.daemon.vault_secret(&row).unwrap(),
        Secret::Login { password: "fixture-password".into(), totp_seed: Some(SEED.into()) }
    );
    let cleared = c.call("vault.set_totp", json!({ "id": id, "totp_seed": null })).await.unwrap();
    assert_eq!(cleared["detail"], "");
    let row = h.daemon.db.vault_rows().unwrap().remove(0);
    assert_eq!(
        h.daemon.vault_secret(&row).unwrap(),
        Secret::Login { password: "fixture-password".into(), totp_seed: None }
    );

    // Only logins have codes.
    let key = c
        .call(
            "vault.add",
            json!({ "kind": "api_key", "name": "Key", "origin": "example.test", "secret": "fixture-key" }),
        )
        .await
        .unwrap();
    assert!(c.call("vault.set_totp", json!({ "id": key["id"], "totp_seed": SEED })).await.is_err());
    assert!(c.call("vault.set_totp", json!({ "id": "vault_nope", "totp_seed": SEED })).await.is_err());
    h.stop().await;
}

#[tokio::test]
async fn approval_modes_auto_block_list_and_unattended_expiry() {
    let home = tempfile::tempdir().unwrap();
    let clock = FakeClock::new(1_796_947_200_000);
    let fake = clock.clone();
    let h = start_with(home.path(), move |c| {
        c.clock = fake;
        c.background = false;
    })
    .await;
    let c = client(&h).await;
    let bot = make_bot(&c, "Auto").await;
    let chat = bot["chat_id"].as_str().unwrap();
    c.call("bot.update", json!({ "id": bot["id"], "approval_mode": "auto" })).await.unwrap();

    // Auto: Claude Code's own auto mode decides. An ordinary call runs with no card.
    let done = say(&c, chat, r#"[[permission:Bash {"command":"ls src"}]]"#).await;
    assert!(text_of(&done).contains("Bash allowed"), "{}", text_of(&done));
    assert!(block(&done, "approval").is_none());
    // A risky one is blocked by the harness itself, also with no card.
    let done = say(&c, chat, r#"[[permission:Bash {"command":"rm -rf build"}]]"#).await;
    assert!(text_of(&done).contains("blocked by auto mode"), "{}", text_of(&done));
    assert!(block(&done, "approval").is_none());

    // What the harness still asks about goes to the owner. "Never" blocks the tool.
    c.call(
        "chat.send",
        json!({ "chat_id": chat, "text": r#"[[permission:Bash {"command":"needs-owner"}]]"# }),
    )
    .await
    .unwrap();
    let card = next_card(&c, "approval").await;
    c.call("card.answer", json!({ "card_id": card, "answer": "never" })).await.unwrap();
    let done = wait_done(&c, chat).await;
    assert!(text_of(&done).contains("Bash denied"), "{}", text_of(&done));
    let rules = c.call("approval.rules", json!({ "bot_id": bot["id"] })).await.unwrap();
    assert_eq!(rules[0], json!({ "tool": "Bash", "rule": "block" }));
    let done = say(&c, chat, r#"[[permission:Bash {"command":"ls"}]]"#).await;
    assert!(text_of(&done).contains("block list"), "{}", text_of(&done));
    assert!(block(&done, "approval").is_none());

    // Never ask: everything not blocked runs.
    c.call("bot.update", json!({ "id": bot["id"], "approval_mode": "never" })).await.unwrap();
    let done = say(&c, chat, r#"[[permission:Write {"file_path":"/etc/hosts"}]]"#).await;
    assert!(text_of(&done).contains("Write allowed"));

    // A card from a routine (nobody watching) expires after 30 minutes; the action is not done.
    c.call("bot.update", json!({ "id": bot["id"], "approval_mode": "ask" })).await.unwrap();
    let routine = c
        .call(
            "routine.create",
            json!({ "bot_id": bot["id"], "name": "Nightly", "prompt": r#"[[permission:Write {"file_path":"notes.md"}]]"#,
                "triggers": [{ "type": "cron", "expr": "0 3 * * *" }], "timezone": "UTC" }),
        )
        .await
        .unwrap();
    c.call("routine.run", json!({ "id": routine["id"] })).await.unwrap();
    let card = next_card(&c, "approval").await;
    clock.advance(29 * 60_000);
    assert_eq!(h.daemon.expire_due_cards().unwrap(), 0);
    clock.advance(2 * 60_000);
    assert_eq!(h.daemon.expire_due_cards().unwrap(), 1);
    let done = wait_done(&c, chat).await;
    assert!(text_of(&done).contains("Nobody answered in time"), "{}", text_of(&done));
    assert_eq!(block(&done, "approval").unwrap()["decision"], "expired");
    assert!(c.call("card.answer", json!({ "card_id": card, "answer": "allow" })).await.is_err());
    h.stop().await;
}

/// A Chromium cookie database like the browser writes it, with made-up cookies.
fn fixture_cookie_db(path: &std::path::Path, password: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let db = rusqlite::Connection::open(path).unwrap();
    db.execute_batch(
        "CREATE TABLE meta (key LONGVARCHAR NOT NULL UNIQUE PRIMARY KEY, value LONGVARCHAR);
         INSERT INTO meta VALUES ('version', '24');
         CREATE TABLE cookies (creation_utc INTEGER NOT NULL, host_key TEXT NOT NULL, top_frame_site_key TEXT NOT NULL,
           name TEXT NOT NULL, value TEXT NOT NULL, encrypted_value BLOB NOT NULL, path TEXT NOT NULL,
           expires_utc INTEGER NOT NULL, is_secure INTEGER NOT NULL, is_httponly INTEGER NOT NULL,
           last_access_utc INTEGER NOT NULL, has_expires INTEGER NOT NULL, is_persistent INTEGER NOT NULL,
           priority INTEGER NOT NULL, samesite INTEGER NOT NULL, source_scheme INTEGER NOT NULL,
           source_port INTEGER NOT NULL, last_update_utc INTEGER NOT NULL, source_type INTEGER NOT NULL,
           has_cross_site_ancestor INTEGER NOT NULL);",
    )
    .unwrap();
    // 2030-01-01 in Chromium time (microseconds since 1601).
    let expires: i64 = (1_893_456_000 + 11_644_473_600) * 1_000_000;
    for (host, name, value) in [
        (".example.com", "session", "fixture-session-token-1"),
        ("app.example.com", "theme", "dark"),
        (".other.test", "session", "fixture-other-token"),
    ] {
        db.execute(
            "INSERT INTO cookies VALUES (0, ?1, '', ?2, '', ?3, '/', ?4, 1, 1, 0, 1, 1, 1, 0, 2, 443, 0, 0, 0)",
            rusqlite::params![host, name, encrypt_v10(password, value, host, true), expires],
        )
        .unwrap();
    }
}

#[tokio::test]
async fn cookies_are_imported_from_a_fixture_browser_profile() {
    let home = tempfile::tempdir().unwrap();
    let browsers = tempfile::tempdir().unwrap();
    fixture_cookie_db(&browsers.path().join("Google/Chrome/Default/Network/Cookies"), "fixture-password");
    let root = browsers.path().to_path_buf();
    let h = start_with(home.path(), move |c| {
        c.browser_root = root;
        c.safe_storage_password = Some("fixture-password".into());
    })
    .await;
    let c = client(&h).await;

    let found = c.call("cookies.browsers", json!({})).await.unwrap();
    assert_eq!(found, json!([{ "browser": "Chrome", "profiles": ["Default"] }]));

    // Only the sites the owner names are taken.
    let made = c
        .call("cookies.import", json!({ "browser": "Chrome", "profile": "Default", "domains": ["https://example.com/", "nothing.test"] }))
        .await
        .unwrap();
    assert_eq!(made.as_array().unwrap().len(), 1);
    assert_eq!(made[0]["name"], "Chrome cookies for example.com");
    assert_eq!(made[0]["kind"], "cookies");
    assert_eq!(made[0]["origin"], "https://example.com");
    assert_eq!(made[0]["detail"], "2 cookies");
    assert!(!made.to_string().contains("fixture-session-token-1"), "no values over RPC");

    // Inside the daemon the values are the browser's, with their flags and expiry.
    let rows = h.daemon.db.vault_rows().unwrap();
    let Secret::Cookies { cookies } = h.daemon.vault_secret(&rows[0]).unwrap() else { panic!("cookies") };
    let session = cookies.iter().find(|k| k.name == "session").unwrap();
    assert_eq!(session.value, "fixture-session-token-1");
    assert_eq!((session.domain.as_str(), session.secure, session.http_only), (".example.com", true, true));
    assert_eq!(session.expires, 1_893_456_000);
    assert!(cookies.iter().any(|k| k.domain == "app.example.com" && k.value == "dark"));
    assert!(!cookies.iter().any(|k| k.value == "fixture-other-token"));

    // Importing again replaces the entry; the working copy of the database is gone.
    c.call(
        "cookies.import",
        json!({ "browser": "Chrome", "profile": "Default", "domains": ["example.com"] }),
    )
    .await
    .unwrap();
    assert_eq!(c.call("vault.list", json!({})).await.unwrap().as_array().unwrap().len(), 1);
    let left: Vec<_> = std::fs::read_dir(home.path().join("run")).unwrap().flatten().collect();
    assert!(left.iter().all(|f| !f.file_name().to_string_lossy().ends_with(".cookies")));

    // Bad input is refused.
    assert!(
        c.call(
            "cookies.import",
            json!({ "browser": "Chrome", "profile": "../Default", "domains": ["example.com"] })
        )
        .await
        .is_err()
    );
    assert!(
        c.call(
            "cookies.import",
            json!({ "browser": "Netscape", "profile": "Default", "domains": ["example.com"] })
        )
        .await
        .is_err()
    );
    assert!(
        c.call("cookies.import", json!({ "browser": "Chrome", "profile": "Default", "domains": [] }))
            .await
            .is_err()
    );
    h.stop().await;

    // A wrong cookie password imports nothing.
    let home2 = tempfile::tempdir().unwrap();
    let root = browsers.path().to_path_buf();
    let h = start_with(home2.path(), move |c| {
        c.browser_root = root;
        c.safe_storage_password = Some("not-the-password".into());
    })
    .await;
    let c = client(&h).await;
    assert!(
        c.call(
            "cookies.import",
            json!({ "browser": "Chrome", "profile": "Default", "domains": ["example.com"] })
        )
        .await
        .is_err()
    );
    assert!(c.call("vault.list", json!({})).await.unwrap().as_array().unwrap().is_empty());
    h.stop().await;
}
