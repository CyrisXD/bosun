//! `/` in the message box: a picked skill is sent as `chat.send`'s `skill` (checked against the
//! bots that answer, stored as a chip, and put in each agent's prompt its own way), `/remember`
//! adds a memory line with no model call, and an unknown `/word` is plain text.

mod common;

use bosun_cli::Client;
use common::*;
use serde_json::{Value, json};

fn skill_md(name: &str, desc: &str) -> String {
    format!("---\nname: {name}\ndescription: {desc}\n---\n# {name}\n")
}

async fn add_skill(c: &Client, name: &str, desc: &str) -> Value {
    c.call("library.skill.write", json!({ "text": skill_md(name, desc) })).await.unwrap()
}

async fn send_skill(c: &Client, chat: &str, skill: &str, text: &str) -> Value {
    c.call("chat.subscribe", json!({ "chat_id": chat })).await.unwrap();
    let sent = c.call("chat.send", json!({ "chat_id": chat, "text": text, "skill": skill })).await.unwrap();
    let reply = wait_done(c, chat).await;
    json!({ "sent": sent, "reply": reply })
}

#[tokio::test]
async fn a_picked_skill_is_checked_stored_and_put_in_each_agents_prompt() {
    let home = tempfile::tempdir().unwrap();
    let h = start(home.path()).await;
    let c = client(&h).await;
    let ada = make_bot(&c, "Ada").await;
    let chat = ada["chat_id"].as_str().unwrap();
    let deploy = add_skill(&c, "deploy", "Ship the app to the store.").await;

    // Not given to Ada yet: refused, and nothing is posted.
    let err = c.call("chat.send", json!({ "chat_id": chat, "text": "now", "skill": "deploy" })).await;
    assert!(err.unwrap_err().to_string().contains("no skill called"), "refused");
    assert!(
        c.call("chat.messages", json!({ "chat_id": chat })).await.unwrap().as_array().unwrap().is_empty()
    );

    c.call("library.toggle", json!({ "id": deploy["id"], "bot_id": ada["id"], "on": true })).await.unwrap();
    let skills = c.call("bot.skills", json!({ "bot_id": ada["id"] })).await.unwrap();
    assert!(
        skills
            .as_array()
            .unwrap()
            .iter()
            .any(|s| s["name"] == "deploy" && s["description"] == "Ship the app to the store."),
        "{skills}"
    );

    // Claude Code runs it as its own slash command from the plugin folder.
    let r = send_skill(&c, chat, "deploy", "to staging").await;
    let sent = &r["sent"];
    assert_eq!(sent["blocks"][0], json!({ "type": "skill_use", "name": "deploy" }));
    assert_eq!(text_of(sent), "to staging");
    assert_eq!(text_of(&r["reply"]), "You said: /bosun:deploy to staging");

    // A skill alone, with no words, is a message too.
    let r = send_skill(&c, chat, "deploy", "").await;
    assert_eq!(r["sent"]["blocks"], json!([{ "type": "skill_use", "name": "deploy" }]));

    // Pi (and any other agent) is told the skill and its file before the owner's words.
    let pi = c
        .call(
            "bot.create",
            json!({ "name": "Pip", "colour": "#44e3ff", "kind": "personal", "harness": "pi" }),
        )
        .await
        .unwrap();
    c.call("library.toggle", json!({ "id": deploy["id"], "bot_id": pi["id"], "on": true })).await.unwrap();
    let r = send_skill(&c, pi["chat_id"].as_str().unwrap(), "deploy", "to staging").await;
    let file = home.path().join("library/skills/deploy/SKILL.md");
    // (The fake agent folds the blank line.)
    let said = text_of(&r["reply"]);
    assert!(
        said.starts_with(&format!("You said: Use your skill `deploy` ({}) for this:", file.display())),
        "{said}"
    );
    assert!(said.ends_with("to staging"), "{said}");
    let mut cx = h.daemon.db.bot(pi["id"].as_str().unwrap()).unwrap();
    cx.harness = "codex".into();
    assert!(h.daemon.skill_prompt(&cx, "deploy", "go").starts_with("Use your skill `deploy` ("));

    // In a group every bot that answers must have it.
    let bo = make_bot(&c, "Bo").await;
    let g =
        c.call("group.create", json!({ "name": "Crew", "bot_ids": [ada["id"], bo["id"]] })).await.unwrap();
    let gid = g["id"].as_str().unwrap();
    let mention = |b: &Value| json!([{ "kind": "bot", "id": b["id"], "label": b["name"] }]);
    let err = c
        .call(
            "chat.send",
            json!({ "chat_id": gid, "text": "@Bo go", "mentions": mention(&bo), "skill": "deploy" }),
        )
        .await;
    assert!(err.unwrap_err().to_string().contains("Bo has no skill called"));
    c.call("chat.subscribe", json!({ "chat_id": gid })).await.unwrap();
    c.call(
        "chat.send",
        json!({ "chat_id": gid, "text": "@Ada go", "mentions": mention(&ada), "skill": "deploy" }),
    )
    .await
    .unwrap();
    let reply = wait_done(&c, gid).await;
    assert!(text_of(&reply).starts_with("You said: /bosun:deploy "), "{}", text_of(&reply));
    h.stop().await;
}

#[tokio::test]
async fn remember_adds_a_line_without_a_turn_and_an_unknown_slash_word_is_plain_text() {
    let home = tempfile::tempdir().unwrap();
    let h = start(home.path()).await;
    let c = client(&h).await;
    let bot = make_bot(&c, "Deck").await;
    let chat = bot["chat_id"].as_str().unwrap();

    let said =
        c.call("memory.add", json!({ "bot_id": bot["id"], "fact": "The owner likes tea." })).await.unwrap();
    assert_eq!(said, "Added.");
    let mem = c.call("memory.read", json!({ "bot_id": bot["id"] })).await.unwrap();
    assert!(mem.as_str().unwrap().contains("The owner likes tea. · from: owner"), "{mem}");
    let hist = c.call("memory.history", json!({ "bot_id": bot["id"] })).await.unwrap();
    assert_eq!(hist[0]["source"], "owner");
    // No turn ran: the chat is empty and nothing was spent.
    assert!(
        c.call("chat.messages", json!({ "chat_id": chat })).await.unwrap().as_array().unwrap().is_empty()
    );
    let usage = c.call("usage.bot", json!({ "id": bot["id"] })).await.unwrap();
    assert_eq!(usage["bot"]["month_usd"], 0.0);
    // The same line twice is refused, and an empty one.
    assert!(
        c.call("memory.add", json!({ "bot_id": bot["id"], "fact": "The owner likes tea." })).await.is_err()
    );
    assert!(c.call("memory.add", json!({ "bot_id": bot["id"], "fact": "  " })).await.is_err());

    // A group's `/remember` goes to the group's memory.
    let other = make_bot(&c, "Bo").await;
    let g =
        c.call("group.create", json!({ "name": "Crew", "bot_ids": [bot["id"], other["id"]] })).await.unwrap();
    c.call("memory.add", json!({ "chat_id": g["id"], "fact": "Ship on Fridays." })).await.unwrap();
    let gm = c.call("group.memory.get", json!({ "chat_id": g["id"] })).await.unwrap();
    assert!(gm.to_string().contains("Ship on Fridays."), "{gm}");

    // Bosun has no `/nope`: it is the owner's words as they are.
    let reply = say(&c, chat, "/nope keep this").await;
    assert_eq!(text_of(&reply), "You said: /nope keep this");
    h.stop().await;
}
