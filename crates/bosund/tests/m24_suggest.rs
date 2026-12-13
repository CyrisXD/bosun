//! What the app offers instead of a text box: repos in a stand-in home, a project's own setup,
//! files and scripts, the tools for approval rules, and the agents' sign-in folders.

mod common;

use common::*;
use serde_json::{Value, json};

#[tokio::test(flavor = "multi_thread")]
async fn the_app_gets_choices_from_the_host() {
    let home = tempfile::tempdir().unwrap();
    let fake_home = tempfile::tempdir().unwrap();
    let fh = fake_home.path().to_path_buf();
    let repo = fh.join("Code/harbor");
    std::fs::create_dir_all(repo.join(".git")).unwrap();
    std::fs::write(repo.join("Cargo.toml"), "[package]\n").unwrap();
    std::fs::write(repo.join(".env"), "").unwrap();
    for d in [".claude-work/.claude.json", ".claude-tool/log.txt", ".codex-alt/auth.json"] {
        let p = fh.join(d);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, "{}").unwrap();
    }
    let h = start_with(home.path(), move |c| c.suggest_home = Some(fh)).await;
    let c = client(&h).await;

    let repos = c.call("suggest.repos", Value::Null).await.unwrap();
    assert_eq!(repos.as_array().unwrap().len(), 1);
    assert_eq!((&repos[0]["name"], &repos[0]["short"]), (&json!("harbor"), &json!("~/Code/harbor")));

    // Signed-in folders only, not another tool's folder that shares the name.
    assert_eq!(
        c.call("suggest.config_dirs", json!({ "harness": "claude" })).await.unwrap(),
        json!(["~/.claude-work"])
    );
    assert_eq!(
        c.call("suggest.config_dirs", json!({ "harness": "codex" })).await.unwrap(),
        json!(["~/.codex-alt"])
    );

    let bot = make_bot(&c, "Atlas").await;
    let tools = c.call("suggest.tools", json!({ "bot_id": bot["id"] })).await.unwrap();
    assert_eq!(tools[0], json!({ "tool": "Bash", "note": "Run shell commands" }));

    // Once it is a project, it is no longer offered, and its settings get its own suggestions.
    std::fs::remove_dir_all(repo.join(".git")).unwrap();
    std::process::Command::new("git").args(["init", "-q"]).current_dir(&repo).status().unwrap();
    let added = c
        .call("project.add", json!({ "path": repo.to_string_lossy(), "name": "Harbor", "colour": "#44e3ff" }))
        .await
        .unwrap();
    assert_eq!(c.call("suggest.repos", Value::Null).await.unwrap(), json!([]));
    let s = c.call("suggest.project", json!({ "id": added["project"]["id"] })).await.unwrap();
    assert_eq!(s["setup"], json!(["cargo build"]));
    assert_eq!(s["env_files"], json!([".env"]));
    assert_eq!(
        s["commands"],
        json!([{ "name": "test", "command": "cargo test" }, { "name": "run", "command": "cargo run" }])
    );
    h.stop().await;
}
