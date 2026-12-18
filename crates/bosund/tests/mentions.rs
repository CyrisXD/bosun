//! Tags in the owner's messages, with the fake agent: a tagged bot or project is kept in the
//! message as a `mention` block and reaches the answering agent's turn context with its id and
//! name; in the main agent's chat a tagged project points the main bot at its manager; group
//! members a message names still pick who answers; unknown tags are refused.

mod common;

use bosun_cli::Client;
use common::*;
use serde_json::{Value, json};

/// Send a message with tags and wait for the agent's finished reply.
async fn say_tagged(c: &Client, chat: &str, text: &str, mentions: Value) -> (Value, Value) {
    c.call("chat.subscribe", json!({ "chat_id": chat })).await.unwrap();
    let sent =
        c.call("chat.send", json!({ "chat_id": chat, "text": text, "mentions": mentions })).await.unwrap();
    (sent, wait_done(c, chat).await)
}

#[tokio::test]
async fn a_tagged_bot_reaches_the_turn_context() {
    let home = tempfile::tempdir().unwrap();
    let h = start(home.path()).await;
    let c = client(&h).await;
    let helper = make_bot(&c, "Helper").await;
    let researcher = make_bot(&c, "Researcher").await;
    let chat = helper["chat_id"].as_str().unwrap();
    let rid = researcher["id"].as_str().unwrap();

    let tags = json!([{ "kind": "bot", "id": rid, "label": "Researcher" }]);
    let (sent, reply) = say_tagged(&c, chat, "ask @Researcher [[args]]", tags).await;
    let mention = block(&sent, "mention").expect("the message keeps the tag");
    assert_eq!(
        *mention,
        json!({ "type": "mention", "kind": "bot", "id": rid, "name": "Researcher", "label": "Researcher" })
    );
    let args = text_of(&reply);
    assert!(args.contains("## Tagged in the owner's message"), "{args}");
    assert!(args.contains(&format!("the agent Researcher (id {rid})")), "{args}");
    assert!(args.contains("`bot_message`"), "{args}");

    // Stored, so the app draws the chip after a reload too.
    let all = c.call("chat.messages", json!({ "chat_id": chat })).await.unwrap();
    assert!(all.as_array().unwrap().iter().any(|m| block(m, "mention").is_some()));

    // A message without tags gets no such section.
    let plain = text_of(&say(&c, chat, "[[args]]").await);
    assert!(!plain.contains("Tagged in the owner's message"), "{plain}");

    // A bot or project that is not there, or something else, is refused.
    for bad in [
        json!({ "kind": "bot", "id": "bot_nope", "label": "Nope" }),
        json!({ "kind": "folder", "id": rid, "label": "x" }),
    ] {
        let r = c.call("chat.send", json!({ "chat_id": chat, "text": "hi", "mentions": [bad] })).await;
        assert!(r.is_err(), "refused: {bad}");
    }
    h.stop().await;
}

#[tokio::test]
async fn a_tagged_project_goes_to_its_manager_from_the_main_bot() {
    let (home, repo) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let h = start(home.path()).await;
    let c = client(&h).await;
    let main =
        c.call("bot.create", json!({ "name": "Bosun", "colour": "#44e3ff", "kind": "main" })).await.unwrap();
    let added = c
        .call(
            "project.add",
            json!({ "path": repo.path(), "name": "Harbor", "init_git": true, "hello": false }),
        )
        .await
        .unwrap();
    let (pid, pm) = (added["project"]["id"].as_str().unwrap(), &added["bot"]);
    let chat = main["chat_id"].as_str().unwrap();

    let tags = json!([{ "kind": "project", "id": pid, "label": "Harbor" }]);
    let (_, reply) = say_tagged(&c, chat, "@Harbor needs a README [[args]]", tags.clone()).await;
    let args = text_of(&reply);
    assert!(args.contains(&format!("the project Harbor (id {pid}")), "{args}");
    assert!(
        args.contains(&format!("Its manager is the agent Harbor (id {})", pm["id"].as_str().unwrap())),
        "{args}"
    );
    assert!(args.contains("this goes to its manager (Harbor)"), "{args}");

    // The main bot hands it over; the manager starts on it in its own chat.
    let pm_chat = pm["chat_id"].as_str().unwrap();
    c.call("chat.subscribe", json!({ "chat_id": pm_chat })).await.unwrap();
    let hand = json!({ "to": "Harbor", "task": "Add a README [[say:On it.]]" });
    say_tagged(&c, chat, &format!("@Harbor add a README [[do:hand_off {hand}]]"), tags).await;
    let got = wait_done(&c, pm_chat).await;
    assert_eq!(text_of(&got), "On it.");

    // The manager itself, tagged with its own project, is told it is its own.
    let tags = json!([{ "kind": "project", "id": pid, "label": "Harbor" }]);
    let (_, reply) = say_tagged(&c, pm_chat, "@Harbor [[args]]", tags).await;
    assert!(text_of(&reply).contains("your own project Harbor"), "{}", text_of(&reply));
    h.stop().await;
}

#[tokio::test]
async fn in_a_group_members_still_pick_who_answers_and_others_are_context() {
    let home = tempfile::tempdir().unwrap();
    let h = start(home.path()).await;
    let c = client(&h).await;
    let a = make_bot(&c, "Atlas").await;
    let j = make_bot(&c, "Juno").await;
    let r = make_bot(&c, "Researcher").await;
    let group =
        c.call("group.create", json!({ "name": "Launch", "bot_ids": [a["id"], j["id"]] })).await.unwrap();
    let chat = group["id"].as_str().unwrap();
    let tags = json!([
        { "kind": "bot", "id": j["id"], "label": "Juno" },
        { "kind": "bot", "id": r["id"], "label": "Researcher" }
    ]);
    let (_, reply) = say_tagged(&c, chat, "@Juno check with @Researcher [[args]]", tags).await;
    assert_eq!(reply["bot_id"], j["id"], "the named member answers");
    let args = text_of(&reply);
    assert!(args.contains("- @Juno is you."), "{args}");
    assert!(args.contains("the agent Researcher"), "{args}");
    h.stop().await;
}
