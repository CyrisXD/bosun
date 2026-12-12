//! Cards that something waits on: the wait outlives an agent's five-minute HTTP patience, and a
//! card nothing waits on any more closes instead of asking for the owner for good.

mod common;

use std::time::Duration;

use common::*;
use serde_json::{Value, json};

/// Send a prompt and give back the approval card it raises.
async fn ask(c: &bosun_cli::Client, chat: &str, prompt: &str) -> Value {
    c.call("chat.subscribe", json!({ "chat_id": chat })).await.unwrap();
    c.call("chat.send", json!({ "chat_id": chat, "text": prompt })).await.unwrap();
    let (_, p) = c
        .wait_note(WAIT, |m, p| m == "chat.event" && p["event"]["block"]["type"] == "approval")
        .await
        .expect("an approval card");
    p["event"]["block"].clone()
}

async fn status_of(c: &bosun_cli::Client, bot: &Value) -> String {
    let bots = c.call("bot.list", json!({})).await.unwrap();
    let found = bots.as_array().unwrap().iter().find(|b| b["id"] == bot["id"]).unwrap();
    found["status"].as_str().unwrap().to_string()
}

#[tokio::test]
async fn a_call_that_waits_for_the_owner_answers_as_a_stream_that_keeps_talking() {
    let home = tempfile::tempdir().unwrap();
    let h = start_with(home.path(), |c| c.mcp_keepalive_ms = 100).await;
    let c = client(&h).await;
    let bot = make_bot(&c, "Asker").await;
    let chat = bot["chat_id"].as_str().unwrap();

    // The owner takes a while. The agent hears "still here" meanwhile and gets the answer at the end.
    let card = ask(&c, chat, r#"[[permission-how:Bash {"command":"ls"}]]"#).await;
    tokio::time::sleep(Duration::from_millis(1600)).await;
    c.call("card.answer", json!({ "card_id": card["card_id"], "answer": "allow" })).await.unwrap();
    let done = wait_done(&c, chat).await;
    assert!(text_of(&done).contains("Bash allowed (stream)"), "{}", text_of(&done));

    // A call that is answered at once is plain JSON, as before.
    c.call("approval.rule.set", json!({ "bot_id": bot["id"], "tool": "Bash", "rule": "allow" }))
        .await
        .unwrap();
    let done = say(&c, chat, r#"[[permission-how:Bash {"command":"ls"}]]"#).await;
    assert!(text_of(&done).contains("Bash allowed (json)"), "{}", text_of(&done));
    h.stop().await;
}

#[tokio::test]
async fn with_the_stream_turned_off_every_answer_is_plain_json() {
    let home = tempfile::tempdir().unwrap();
    let h = start_with(home.path(), |c| c.mcp_keepalive_ms = 0).await;
    let c = client(&h).await;
    let bot = make_bot(&c, "Asker").await;
    let chat = bot["chat_id"].as_str().unwrap();
    let card = ask(&c, chat, r#"[[permission-how:Bash {"command":"ls"}]]"#).await;
    tokio::time::sleep(Duration::from_millis(1400)).await;
    c.call("card.answer", json!({ "card_id": card["card_id"], "answer": "allow" })).await.unwrap();
    let done = wait_done(&c, chat).await;
    assert!(text_of(&done).contains("Bash allowed (json)"), "{}", text_of(&done));
    h.stop().await;
}

#[tokio::test]
async fn a_card_closes_when_the_agent_that_asked_gives_up() {
    let home = tempfile::tempdir().unwrap();
    // The usual pace of "still here": the daemon must notice the hang-up without it.
    let h = start(home.path()).await;
    let c = client(&h).await;
    let bot = make_bot(&c, "Asker").await;
    let chat = bot["chat_id"].as_str().unwrap();

    let card = ask(&c, chat, r#"[[permission-quit:Bash {"command":"rm -rf build"}]]"#).await;
    assert_eq!(status_of(&c, &bot).await, "waiting");
    // Nobody answers. The agent hangs up and its turn ends.
    let done = wait_done(&c, chat).await;
    assert!(text_of(&done).contains("gave up"), "{}", text_of(&done));

    // The card is closed, says so, and the bot no longer asks for the owner.
    eventually(|| async {
        let pending = c.call("card.pending", json!({})).await.unwrap();
        pending.as_array().unwrap().is_empty().then_some(())
    })
    .await;
    let messages = c.call("chat.messages", json!({ "chat_id": chat, "limit": 10 })).await.unwrap();
    let shown = messages.as_array().unwrap().iter().find_map(|m| block(m, "approval").cloned()).unwrap();
    assert_eq!(shown["decision"], "gone");
    eventually(|| async { (status_of(&c, &bot).await != "waiting").then_some(()) }).await;
    // An answer now is refused rather than taken and lost.
    let late = c.call("card.answer", json!({ "card_id": card["card_id"], "answer": "allow" })).await;
    assert!(late.is_err(), "{late:?}");
    h.stop().await;
}

#[tokio::test]
async fn cards_nothing_waits_on_close_when_the_daemon_starts() {
    let home = tempfile::tempdir().unwrap();
    let h = start(home.path()).await;
    let c = client(&h).await;
    let bot = make_bot(&c, "Asker").await;
    let chat = bot["chat_id"].as_str().unwrap();

    // A question the owner may answer whenever: answering it starts a new turn, so it stays.
    say(&c, chat, r#"[[do:card_ask {"question":"Tea or coffee?","options":["Tea","Coffee"]}]]"#).await;
    // An approval a turn waits on. After a crash that turn is gone, and the card with it. It is
    // asked in another chat: writing in this one would close the question above.
    let other = make_bot(&c, "Runner").await;
    let other_chat = other["chat_id"].as_str().unwrap();
    let card = ask(&c, other_chat, r#"[[permission:Bash {"command":"ls"}]]"#).await;
    assert_eq!(c.call("card.pending", json!({})).await.unwrap().as_array().unwrap().len(), 2);

    // What a start does with the cards it finds.
    h.daemon.close_stale_waiting_cards();
    let pending = c.call("card.pending", json!({})).await.unwrap();
    let kinds: Vec<&str> = pending.as_array().unwrap().iter().filter_map(|p| p["kind"].as_str()).collect();
    assert_eq!(kinds, ["decision"]);
    let messages = c.call("chat.messages", json!({ "chat_id": other_chat, "limit": 10 })).await.unwrap();
    let shown = messages
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|m| block(m, "approval").cloned())
        .find(|b| b["card_id"] == card["card_id"])
        .unwrap();
    assert_eq!(shown["decision"], "gone");
    c.call("chat.cancel", json!({ "chat_id": other_chat })).await.unwrap();
    h.stop().await;
}

#[tokio::test]
async fn a_turn_that_ends_takes_its_waiting_cards_with_it() {
    let home = tempfile::tempdir().unwrap();
    let h = start(home.path()).await;
    let c = client(&h).await;
    let bot = make_bot(&c, "Asker").await;
    let chat = bot["chat_id"].as_str().unwrap();
    let card = ask(&c, chat, r#"[[permission:Bash {"command":"ls"}]]"#).await;
    let pending = c.call("card.pending", json!({})).await.unwrap();
    let message_id = pending[0]["message_id"].as_str().unwrap().to_string();

    // What the end of a turn does, here while its call is still held open.
    h.daemon.close_turn_cards(&message_id);
    assert!(c.call("card.pending", json!({})).await.unwrap().as_array().unwrap().is_empty());
    let late = c.call("card.answer", json!({ "card_id": card["card_id"], "answer": "always" })).await;
    assert!(late.is_err(), "an answer after the turn ended must be refused");
    // The held call is told no, and no rule was saved for the tool.
    let done = wait_done(&c, chat).await;
    assert!(!text_of(&done).contains("Bash allowed"), "{}", text_of(&done));
    let rules = c.call("approval.rules", json!({ "bot_id": bot["id"] })).await.unwrap();
    assert!(rules.as_array().unwrap().is_empty(), "{rules}");
    assert_ne!(status_of(&c, &bot).await, "waiting");
    h.stop().await;
}

#[tokio::test]
async fn a_card_answered_while_its_reply_streams_shows_the_answer_at_once() {
    let home = tempfile::tempdir().unwrap();
    let h = start(home.path()).await;
    let c = client(&h).await;
    let bot = make_bot(&c, "Streamer").await;
    let chat = bot["chat_id"].as_str().unwrap();

    let card = ask(&c, chat, r#"[[permission-how:Bash {"command":"ls"}]]"#).await;
    c.call("card.answer", json!({ "card_id": card["card_id"], "answer": "allow" })).await.unwrap();
    // Apps keep their own copy of a streaming message, so the answer comes as a block event.
    let (_, p) = c
        .wait_note(WAIT, |m, p| {
            m == "chat.event"
                && p["event"]["block"]["card_id"] == card["card_id"]
                && p["event"]["block"]["decision"] == "allow"
        })
        .await
        .expect("the answered card arrives as a block event");
    assert_eq!(p["event"]["type"], "block");
    wait_done(&c, chat).await;
    h.stop().await;
}
