//! M6 checks with the fake agent: a message that mentions two bots gets two replies in order; bot A
//! asks bot B and B's answer reaches A's turn; group memory written by one member is read by another.

mod common;

use bosun_cli::Client;
use common::*;
use serde_json::{Value, json};

async fn group(c: &Client, name: &str, bots: &[&Value]) -> String {
    let ids: Vec<&str> = bots.iter().map(|b| b["id"].as_str().unwrap()).collect();
    let g = c.call("group.create", json!({ "name": name, "bot_ids": ids })).await.expect("group");
    g["id"].as_str().unwrap().to_string()
}

async fn messages(c: &Client, chat: &str) -> Vec<Value> {
    c.call("chat.messages", json!({ "chat_id": chat })).await.unwrap().as_array().cloned().unwrap()
}

/// Finished bot messages of a chat, oldest first, once there are `n` of them.
async fn replies(c: &Client, chat: &str, n: usize) -> Vec<Value> {
    eventually(|| async {
        let all: Vec<Value> = messages(c, chat).await.into_iter().filter(|m| m["role"] == "bot").collect();
        (all.len() >= n && all.iter().all(|m| m["status"] != "streaming")).then_some(all)
    })
    .await
}

async fn send(c: &Client, chat: &str, text: &str) {
    c.call("chat.send", json!({ "chat_id": chat, "text": text })).await.unwrap();
}

#[tokio::test]
async fn a_message_that_mentions_two_bots_gets_two_replies_in_order() {
    let home = tempfile::tempdir().unwrap();
    let h = start(home.path()).await;
    let c = client(&h).await;
    let (alpha, beta, gamma) =
        (make_bot(&c, "Alpha").await, make_bot(&c, "Beta").await, make_bot(&c, "Gamma").await);
    let chat = group(&c, "Launch", &[&alpha, &beta, &gamma]).await;

    // Mention order decides, not member order.
    send(&c, &chat, "@Beta and @Alpha: what is left?").await;
    let r = replies(&c, &chat, 2).await;
    assert_eq!(r.len(), 2, "only the mentioned agents answer");
    assert_eq!(r[0]["bot_id"], beta["id"]);
    assert_eq!(r[1]["bot_id"], alpha["id"]);
    assert!(r[0]["seq"].as_i64() < r[1]["seq"].as_i64());
    assert!(text_of(&r[0]).contains("what is left?"));

    // No mention: whoever spoke last answers.
    send(&c, &chat, "and after that?").await;
    let r = replies(&c, &chat, 3).await;
    assert_eq!(r[2]["bot_id"], alpha["id"]);

    // A bot is shown what the others said since it last spoke.
    send(&c, &chat, "@Gamma [[args]] [[context]]").await;
    let r = replies(&c, &chat, 4).await;
    assert_eq!(r[3]["bot_id"], gamma["id"]);
    let shown = text_of(&r[3]);
    assert!(
        shown.contains("Members: Alpha, Beta, Gamma (you)"),
        "the group is in the system prompt: {shown}"
    );
    assert!(
        shown.contains("Owner: @Beta and @Alpha: what is left?"),
        "the catch-up is in the prompt: {shown}"
    );
    assert!(shown.contains("Alpha: You said: and after that?"));

    // @all asks every member, in member order.
    send(&c, &chat, "@all ready?").await;
    let r = replies(&c, &chat, 7).await;
    let who: Vec<&Value> = r[4..].iter().map(|m| &m["bot_id"]).collect();
    assert_eq!(who, [&alpha["id"], &beta["id"], &gamma["id"]]);

    // The app's list shows the group with its last message.
    let groups = c.call("group.list", json!({})).await.unwrap();
    assert_eq!(groups[0]["name"], "Launch");
    assert_eq!(groups[0]["bot_ids"].as_array().unwrap().len(), 3);
    assert!(groups[0]["last_message"].as_str().unwrap().contains("ready?"));

    // A group needs two bots, and they must exist.
    assert!(c.call("group.create", json!({ "name": "Solo", "bot_ids": [alpha["id"]] })).await.is_err());
    assert!(
        c.call("group.create", json!({ "name": "Ghost", "bot_ids": [alpha["id"], "bot_nope"] }))
            .await
            .is_err()
    );
    h.stop().await;
}

#[tokio::test]
async fn one_bot_asks_another_and_the_answer_reaches_its_turn() {
    let home = tempfile::tempdir().unwrap();
    let h = start(home.path()).await;
    let c = client(&h).await;
    let (alpha, beta) = (make_bot(&c, "Alpha").await, make_bot(&c, "Beta").await);
    let chat = group(&c, "Pair", &[&alpha, &beta]).await;

    send(&c, &chat, r#"@Alpha [[show:bot_message {"to":"Beta","message":"which port does staging use?"}]]"#)
        .await;
    let r = replies(&c, &chat, 1).await;
    assert_eq!(r.len(), 1, "Beta answers Alpha, not the group");
    let text = text_of(&r[0]);
    assert!(text.contains("Beta answered:"), "{text}");
    assert!(text.contains("You said: [message from Alpha] which port does staging use?"), "{text}");
    let sent = block(&r[0], "bot_message").expect("a Messaged X block");
    assert_eq!(sent["direction"], "sent");
    assert_eq!(sent["peer_name"], "Beta");

    // The exchange is kept in a side chat of the two; Beta's own chat stays empty.
    let chats = c.call("chat.list", json!({})).await.unwrap();
    let direct = chats.as_array().unwrap().iter().find(|c| c["kind"] == "direct").expect("a direct chat");
    let side = messages(&c, direct["id"].as_str().unwrap()).await;
    assert_eq!(side.len(), 2);
    assert_eq!(side[0]["blocks"][0]["peer_name"], "Alpha");
    assert_eq!(side[1]["bot_id"], beta["id"]);
    assert!(messages(&c, beta["chat_id"].as_str().unwrap()).await.is_empty());

    // A bot that is answering another bot cannot ask on (no loops).
    send(
        &c,
        &chat,
        r#"@Alpha [[show:bot_message {"to":"Beta","message":"[[show:bot_message {\"to\":\"Alpha\",\"message\":\"hi\"}]]"}]]"#,
    )
    .await;
    let r = replies(&c, &chat, 2).await;
    assert!(text_of(&r[1]).contains("you are answering another agent"), "{}", text_of(&r[1]));

    // Unknown bots and yourself are refused.
    send(&c, &chat, r#"@Alpha [[show:bot_message {"to":"Nobody","message":"hi"}]]"#).await;
    let r = replies(&c, &chat, 3).await;
    assert!(text_of(&r[2]).contains("no agent called"));
    h.stop().await;
}

#[tokio::test]
async fn who_a_bot_may_message_is_the_owners_choice() {
    let home = tempfile::tempdir().unwrap();
    let h = start(home.path()).await;
    let c = client(&h).await;
    let (alpha, beta, gamma) =
        (make_bot(&c, "Alpha").await, make_bot(&c, "Beta").await, make_bot(&c, "Gamma").await);
    let chat = group(&c, "Trio", &[&alpha, &beta, &gamma]).await;
    // Alpha may reach Beta only (named twice: kept once).
    let mut settings = alpha["settings"].clone();
    settings["message_allow"] = json!([beta["id"], beta["id"]]);
    let saved = c.call("bot.update", json!({ "id": alpha["id"], "settings": settings })).await.unwrap();
    assert_eq!(saved["settings"]["message_allow"], json!([beta["id"]]));

    send(&c, &chat, r#"@Alpha [[show:bot_message {"to":"Beta","message":"hi"}]]"#).await;
    let r = replies(&c, &chat, 1).await;
    assert!(text_of(&r[0]).contains("Beta answered:"), "{}", text_of(&r[0]));
    send(&c, &chat, r#"@Alpha [[show:bot_message {"to":"Gamma","message":"hi"}]]"#).await;
    let r = replies(&c, &chat, 2).await;
    let t = text_of(&r[1]);
    assert!(t.contains("has not let you message Gamma; you may message Beta"), "{t}");
    send(&c, &chat, r#"@Alpha [[show:hand_off {"to":"Gamma","task":"tidy up"}]]"#).await;
    let r = replies(&c, &chat, 3).await;
    assert!(text_of(&r[2]).contains("has not let you message Gamma"), "{}", text_of(&r[2]));
    // Gamma, with no list, may still reach anyone.
    send(&c, &chat, r#"@Gamma [[show:bot_message {"to":"Alpha","message":"hi"}]]"#).await;
    let r = replies(&c, &chat, 4).await;
    assert!(text_of(&r[3]).contains("Alpha answered:"), "{}", text_of(&r[3]));
    // An empty list: nobody.
    settings["message_allow"] = json!([]);
    c.call("bot.update", json!({ "id": alpha["id"], "settings": settings })).await.unwrap();
    send(&c, &chat, r#"@Alpha [[show:bot_message {"to":"Beta","message":"hi"}]]"#).await;
    let r = replies(&c, &chat, 5).await;
    assert!(text_of(&r[4]).contains("has not let you message other agents"), "{}", text_of(&r[4]));
    h.stop().await;
}

#[tokio::test]
async fn group_memory_is_shared_and_a_task_can_be_handed_off() {
    let home = tempfile::tempdir().unwrap();
    let h = start(home.path()).await;
    let c = client(&h).await;
    let (alpha, beta, loner) =
        (make_bot(&c, "Alpha").await, make_bot(&c, "Beta").await, make_bot(&c, "Loner").await);
    let chat = group(&c, "Ops", &[&alpha, &beta]).await;

    // One member writes the group memory; another reads it, and gets it in its system prompt.
    send(&c, &chat, r#"@Alpha [[do:group_memory_write {"text":"Deploys go out on Fridays."}]]"#).await;
    replies(&c, &chat, 1).await;
    send(&c, &chat, "@Beta [[show:group_memory_read {}]] [[args]]").await;
    let r = replies(&c, &chat, 2).await;
    let text = text_of(&r[1]);
    assert!(text.contains("group_memory_read → Deploys go out on Fridays."), "{text}");
    assert!(text.contains("## Group memory\nDeploys go out on Fridays."), "{text}");
    assert_eq!(
        c.call("group.memory.get", json!({ "chat_id": chat })).await.unwrap(),
        "Deploys go out on Fridays."
    );

    // Each agent's own memory stays its own.
    send(&c, &chat, r#"@Alpha [[do:memory_write {"text":"Alpha only."}]]"#).await;
    replies(&c, &chat, 3).await;
    assert_eq!(c.call("memory.read", json!({ "bot_id": beta["id"] })).await.unwrap(), "");

    // A bot outside the group has no group memory.
    let lone = say(&c, loner["chat_id"].as_str().unwrap(), "[[show:group_memory_read {}]]").await;
    assert!(text_of(&lone).contains("you are not in a group"));

    // Hand-off: Beta gets an item and starts a turn on it in the group.
    send(&c, &chat, r#"@Alpha [[do:hand_off {"to":"Beta","task":"Rotate the staging keys"}]]"#).await;
    let r = replies(&c, &chat, 5).await;
    assert_eq!(r[3]["bot_id"], alpha["id"]);
    assert_eq!(block(&r[3], "bot_message").expect("a hand-off block")["direction"], "handoff");
    assert_eq!(r[4]["bot_id"], beta["id"]);
    assert!(text_of(&r[4]).contains("[hand-off from Alpha] Rotate the staging keys"), "{}", text_of(&r[4]));
    let items = c.call("item.list", json!({ "bot_id": beta["id"] })).await.unwrap();
    assert_eq!(items[0]["title"], "Rotate the staging keys");
    assert_eq!(items[0]["comments"][0]["text"], "Handed off by Alpha.");

    // Handing on an existing item moves it.
    send(
        &c,
        &chat,
        r#"@Beta [[do:hand_off {"to":"Alpha","task":"You take it back","item":"Rotate the staging keys"}]]"#,
    )
    .await;
    replies(&c, &chat, 7).await;
    let mine = c.call("item.list", json!({ "bot_id": alpha["id"] })).await.unwrap();
    assert_eq!(mine[0]["title"], "Rotate the staging keys");
    assert!(
        c.call("item.list", json!({ "bot_id": beta["id"] })).await.unwrap().as_array().unwrap().is_empty()
    );

    // Membership can change; deleting the group removes its chat and memory.
    let g = c
        .call(
            "group.update",
            json!({ "chat_id": chat, "name": "Ops team", "bot_ids": [alpha["id"], beta["id"], loner["id"]] }),
        )
        .await
        .unwrap();
    assert_eq!(g["name"], "Ops team");
    assert_eq!(g["bot_ids"].as_array().unwrap().len(), 3);
    c.call("group.delete", json!({ "chat_id": chat })).await.unwrap();
    assert!(c.call("group.list", json!({})).await.unwrap().as_array().unwrap().is_empty());
    assert!(c.call("group.memory.get", json!({ "chat_id": chat })).await.is_err());
    h.stop().await;
}
