//! The bot list's layout on the daemon: the starting sections, saving with a version, the change
//! signal, and rows of deleted bots dropping out.

mod common;

use common::*;
use serde_json::json;

#[tokio::test]
async fn sections_are_kept_on_the_host_with_a_version() {
    let home = tempfile::tempdir().unwrap();
    let h = start(home.path()).await;
    let c = client(&h).await;
    let bot = make_bot(&c, "Juno").await;
    let key = format!("bot:{}", bot["id"].as_str().unwrap());

    // Before the owner changes anything: one section a kind, rev 0.
    let l = c.call("side.get", json!({})).await.unwrap();
    assert_eq!(l["rev"], 0);
    let names: Vec<_> =
        l["sections"].as_array().unwrap().iter().map(|s| s["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["Projects", "Agents", "Automations", "Groups"]);

    // A new section with a folder holding the bot; everyone hears of it.
    let mut next = l.clone();
    next["sections"]
        .as_array_mut()
        .unwrap()
        .insert(0, json!({ "id": "s_personal", "name": "Personal", "kinds": [] }));
    next["folders"] = json!([{ "id": "f_home", "name": "Home", "section": "s_personal" }]);
    next["places"] = json!([{ "key": key, "section": "s_bots", "folder": "f_home" }]);
    let saved = c.call("side.set", next.clone()).await.unwrap();
    assert!(wait_changed(&c, "side").await);
    assert_eq!(saved["rev"], 1);
    // The place follows its folder's section.
    assert_eq!(saved["places"][0]["section"], "s_personal");
    assert_eq!(c.call("side.get", json!({})).await.unwrap(), saved);

    // A save based on an older version is refused, and nothing changes.
    let stale = c.call("side.set", next).await.unwrap_err();
    assert_eq!(stale.code, i64::from(bosun_proto::codes::CONFLICT), "{stale}");
    // Bad names are refused.
    let mut bad = saved.clone();
    bad["sections"][1]["name"] = json!("personal");
    assert!(c.call("side.set", bad).await.is_err());

    // A deleted agent's row drops out.
    c.call("bot.delete", json!({ "id": bot["id"] })).await.unwrap();
    let l = c.call("side.get", json!({})).await.unwrap();
    assert_eq!(l["places"], json!([]));
    assert_eq!(l["folders"][0]["name"], "Home");
    h.stop().await;
}
