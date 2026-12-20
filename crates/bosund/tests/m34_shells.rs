//! The owner's shells: one opens in a project's folder (or a agent's own work folder), runs what is
//! typed, closes on `exit` or when asked, is capped, and goes with its bot.

mod common;

use common::*;
use serde_json::{Value, json};

fn type_into(h: &bosund::Handle, term_id: &str, text: &str) {
    let term = bosund::lock(&h.daemon.terms).get(term_id).cloned().expect("the shell's terminal is live");
    term.write(text.as_bytes());
}

async fn screen_has(c: &bosun_cli::Client, id: &str, want: &str) -> String {
    eventually(|| async {
        let text: Value = c.call("shell.read", json!({ "id": id })).await.ok()?;
        let text = text.as_str()?.to_string();
        text.contains(want).then_some(text)
    })
    .await
}

#[tokio::test]
async fn shells_open_in_the_bots_folder_run_commands_and_close() {
    // A plain shell, never the owner's own login shell and its startup files.
    // SAFETY: this test binary runs this one test; nothing else reads the environment meanwhile.
    unsafe {
        std::env::set_var("BOSUN_SHELL", "/bin/sh");
        // What the daemon has that a shell must not: its own settings, an agent's key, a proxy.
        std::env::set_var("BOSUN_LEAK_PROBE", "leak-one");
        std::env::set_var("ANTHROPIC_AUTH_TOKEN", "leak-two");
        std::env::set_var("HTTPS_PROXY", "http://leak-three");
        // As under launchd: no LANG. The shell gets a UTF-8 one.
        std::env::remove_var("LANG");
    }
    let home = tempfile::tempdir().unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path().join("harbor");
    std::fs::create_dir_all(&repo).unwrap();
    let ok =
        std::process::Command::new("git").args(["init", "-q", "-b", "main"]).arg(&repo).status().unwrap();
    assert!(ok.success());
    let repo = std::fs::canonicalize(&repo).unwrap();
    let h = start(home.path()).await;
    let c = client(&h).await;
    let added =
        c.call("project.add", json!({ "path": repo, "name": "Harbor", "hello": false })).await.unwrap();
    let manager = added["bot"]["id"].as_str().unwrap().to_string();

    // A project's shell starts in the project's folder and runs what is typed.
    let shell = c.call("shell.start", json!({ "bot_id": manager, "cols": 80, "rows": 20 })).await.unwrap();
    let id = shell["id"].as_str().unwrap().to_string();
    assert_eq!(shell["cwd"], repo.display().to_string());
    assert_eq!(shell["term_id"], shell["id"]);
    let listed = c.call("shell.list", json!({ "bot_id": manager })).await.unwrap();
    assert_eq!(listed.as_array().unwrap().len(), 1);
    type_into(&h, &id, "echo hi-from-shell; pwd\n");
    let text = screen_has(&c, &id, "hi-from-shell\n").await;
    assert!(text.contains(&repo.display().to_string()), "{text}");
    // Only an allowlist of the daemon's environment reaches it, and the test prompt is fixed.
    type_into(
        &h,
        &id,
        "echo \"env:[$BOSUN_LEAK_PROBE][$BOSUN_SHELL][$ANTHROPIC_AUTH_TOKEN][$HTTPS_PROXY] home:$HOME lang:$LANG\"\n",
    );
    let text = screen_has(&c, &id, "\nenv:[").await;
    let line = text.lines().find(|l| l.starts_with("env:[")).unwrap_or_default();
    assert!(line.starts_with("env:[][][][] home:/") && line.ends_with("lang:en_US.UTF-8"), "{text}");
    assert!(text.lines().any(|l| l.starts_with("$ echo hi-from-shell")), "{text}");

    // A bot without a project gets its own work folder.
    let bot = make_bot(&c, "Atlas").await;
    let bot_id = bot["id"].as_str().unwrap().to_string();
    let own = c.call("shell.start", json!({ "bot_id": bot_id })).await.unwrap();
    assert!(own["cwd"].as_str().unwrap().ends_with("/work"), "{own}");
    assert!(own["cwd"].as_str().unwrap().contains(&bot_id), "{own}");

    // `exit` in the shell closes it, and the list says so.
    let own_id = own["id"].as_str().unwrap().to_string();
    type_into(&h, &own_id, "exit\n");
    eventually(|| async {
        let list = c.call("shell.list", json!({ "bot_id": bot_id })).await.ok()?;
        list.as_array()?.is_empty().then_some(())
    })
    .await;
    assert!(bosund::lock(&h.daemon.terms).get(&own_id).is_none());

    // Closing one ends its program and forgets it.
    c.call("shell.close", json!({ "id": id })).await.unwrap();
    assert!(c.call("shell.list", json!({ "bot_id": manager })).await.unwrap().as_array().unwrap().is_empty());
    assert!(bosund::lock(&h.daemon.terms).get(&id).is_none());
    assert!(c.call("shell.close", json!({ "id": id })).await.is_err());
    assert!(c.call("shell.read", json!({ "id": id })).await.is_err());

    // At most eight at once.
    for _ in 0..bosund::shells::MAX_SHELLS {
        c.call("shell.start", json!({ "bot_id": bot_id })).await.unwrap();
    }
    let refused = c.call("shell.start", json!({ "bot_id": bot_id })).await.unwrap_err();
    assert!(refused.to_string().contains("Close one"), "{refused}");

    // Deleting the bot closes its shells.
    c.call("bot.delete", json!({ "id": bot_id })).await.unwrap();
    assert!(c.call("shell.list", json!({ "bot_id": bot_id })).await.unwrap().as_array().unwrap().is_empty());
    assert!(bosund::lock(&h.daemon.shells).is_empty());

    // A paired device gets no shell until the owner allows it on this computer, and cannot allow it.
    let got = c.call("host.pair_link", Value::Null).await.unwrap();
    let (url, code) = bosun_proto::parse_pair_link(got["link"].as_str().unwrap()).unwrap();
    let (phone, _) = bosun_cli::Client::pair(&url, &code, "Phone").await.unwrap();
    let refused = phone.call("shell.start", json!({ "bot_id": manager })).await.unwrap_err();
    assert!(refused.message.contains("Settings › Devices"), "{refused:?}");
    assert!(phone.call("shell.list", json!({ "bot_id": manager })).await.is_err());
    assert!(phone.call("settings.set", json!({ "device_shells": true })).await.is_err());
    assert_eq!(c.call("settings.get", Value::Null).await.unwrap()["device_shells"], false);
    c.call("settings.set", json!({ "device_shells": true })).await.unwrap();
    phone.call("shell.start", json!({ "bot_id": manager })).await.unwrap();
    h.stop().await;
}
