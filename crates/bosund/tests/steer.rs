//! The owner is never stuck behind a turn: messages sent while a bot works wait in a queue the
//! daemon owns, and each can be sent now (the running turn stops) or taken back. A bot asked by
//! another bot puts its card in its own chat, and the bot that asked stops waiting on it.

mod common;

use bosun_cli::Client;
use common::*;
use serde_json::{Value, json};

async fn messages(c: &Client, chat: &str) -> Vec<Value> {
    c.call("chat.messages", json!({ "chat_id": chat })).await.unwrap().as_array().cloned().unwrap()
}

async fn queued(c: &Client, chat: &str) -> Vec<String> {
    let all = c.call("chat.queued", json!({})).await.unwrap();
    all[chat]
        .as_array()
        .map(|a| a.iter().map(|v| v.as_str().unwrap().to_string()).collect())
        .unwrap_or_default()
}

async fn send(c: &Client, chat: &str, text: &str) -> String {
    let m = c.call("chat.send", json!({ "chat_id": chat, "text": text })).await.unwrap();
    m["id"].as_str().unwrap().to_string()
}

/// The newest finished bot message whose text has `needle`.
async fn reply_with(c: &Client, chat: &str, needle: &str) -> String {
    eventually(|| async {
        messages(c, chat)
            .await
            .iter()
            .rev()
            .filter(|m| m["role"] == "bot" && m["status"] != "streaming")
            .map(text_of)
            .find(|t| t.contains(needle))
    })
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn queued_messages_can_be_sent_now_or_taken_back() {
    let home = tempfile::tempdir().unwrap();
    let h = start(home.path()).await;
    let c = client(&h).await;
    let bot = make_bot(&c, "Slow").await;
    let chat = bot["chat_id"].as_str().unwrap();

    send(&c, chat, "[[sleep:20000]] long job").await;
    eventually(|| async {
        messages(&c, chat).await.iter().any(|m| m["status"] == "streaming").then_some(())
    })
    .await;
    let second = send(&c, chat, "second").await;
    let third = send(&c, chat, "third").await;
    assert_eq!(queued(&c, chat).await, [second.clone(), third.clone()]);
    // Not sent yet, so not the chat's last line in the list.
    let listed = c.call("bot.get", json!({ "id": bot["id"] })).await.unwrap();
    assert!(!["second", "third"].contains(&listed["last_message"].as_str().unwrap()), "{listed}");

    // Taken back: it leaves the chat and the queue, and its words come back to edit.
    let back = c.call("chat.unqueue", json!({ "chat_id": chat, "message_id": third })).await.unwrap();
    assert_eq!(back["text"], "third");
    assert_eq!(queued(&c, chat).await, [second.as_str()]);
    assert!(!messages(&c, chat).await.iter().any(|m| m["id"] == third.as_str()));

    // Sent now: the long turn stops and this one runs next, long before the sleep would end.
    let started = std::time::Instant::now();
    c.call("chat.steer", json!({ "chat_id": chat, "message_id": second })).await.unwrap();
    reply_with(&c, chat, "You said: second").await;
    assert!(started.elapsed().as_secs() < 15, "it did not wait for the long turn");
    assert!(queued(&c, chat).await.is_empty());
    assert!(
        c.call("chat.steer", json!({ "chat_id": chat, "message_id": second })).await.is_err(),
        "it ran already"
    );
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_turn_waiting_on_a_card_does_not_leave_the_chat_dead() {
    let home = tempfile::tempdir().unwrap();
    let h = start(home.path()).await;
    let c = client(&h).await;
    let bot = make_bot(&c, "Asker").await;
    let chat = bot["chat_id"].as_str().unwrap();

    send(&c, chat, r#"[[permission:Bash {"command":"ls"}]]"#).await;
    eventually(|| async {
        (!c.call("card.pending", json!({})).await.unwrap().as_array().unwrap().is_empty()).then_some(())
    })
    .await;
    let next = send(&c, chat, "never mind, do this instead").await;
    assert_eq!(queued(&c, chat).await, [next.as_str()]);

    c.call("chat.steer", json!({ "chat_id": chat, "message_id": next })).await.unwrap();
    reply_with(&c, chat, "You said: never mind").await;
    // The card the stopped turn waited on is closed, not left asking. The stopped turn closes it
    // as it ends, which may be just after the new reply.
    eventually(|| async {
        let pending = c.call("card.pending", json!({})).await.unwrap();
        let card = messages(&c, chat).await.iter().find_map(|m| block(m, "approval").cloned())?;
        (pending.as_array().unwrap().is_empty() && card["decision"] == "gone").then_some(())
    })
    .await;
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_bot_asked_by_another_shows_its_card_in_its_own_chat_and_the_asker_does_not_hang() {
    let home = tempfile::tempdir().unwrap();
    let h = start(home.path()).await;
    let c = client(&h).await;
    let main =
        c.call("bot.create", json!({ "name": "Bosun", "colour": "#44e3ff", "kind": "main" })).await.unwrap();
    let main_chat = main["chat_id"].as_str().unwrap();
    let qwen = make_bot(&c, "Qwen").await;
    let qwen_chat = qwen["chat_id"].as_str().unwrap();

    send(
        &c,
        main_chat,
        r#"[[show:bot_message {"to":"Qwen","message":"[[permission:Bash {\"command\":\"ls\"}]]"}]]"#,
    )
    .await;
    // The main agent's turn ends at once and says why, instead of waiting ten minutes.
    let said = reply_with(&c, main_chat, "is waiting on the owner").await;
    assert!(said.contains("Qwen is waiting on the owner") && said.contains("Qwen's own chat"), "{said}");

    // The card is in Qwen's own chat, which the owner can open, with a line saying who asked.
    let pending = c.call("card.pending", json!({})).await.unwrap();
    let card = &pending[0];
    assert_eq!(card["chat_id"], qwen_chat, "{pending}");
    let own = messages(&c, qwen_chat).await;
    let with_card = own.iter().find(|m| block(m, "approval").is_some()).expect("the card in Qwen's chat");
    assert!(text_of(with_card).contains("Bosun asked me something"), "{}", text_of(with_card));

    // Answered: Qwen finishes, and its answer comes back to the main bot as a new message.
    c.call("card.answer", json!({ "card_id": card["card_id"], "answer": "allow" })).await.unwrap();
    let later = reply_with(&c, main_chat, "[message from Qwen]").await;
    assert!(later.contains("Bash allowed"), "{later}");
    h.stop().await;
}

/// Send now in a group: the message running stops, and its other responders do not run before
/// the steered message; they answer after it, and that message can no longer be taken back.
#[tokio::test(flavor = "multi_thread")]
async fn send_now_in_a_group_goes_before_the_other_responders() {
    let home = tempfile::tempdir().unwrap();
    let h = start(home.path()).await;
    let c = client(&h).await;
    let alpha = make_bot(&c, "Alpha").await;
    let beta = make_bot(&c, "Beta").await;
    let g = c
        .call("group.create", json!({ "name": "Pair", "bot_ids": [alpha["id"], beta["id"]] }))
        .await
        .unwrap();
    let chat = g["id"].as_str().unwrap();

    let long = send(&c, chat, "@Alpha @Beta [[sleep:4000]] long job").await;
    // (Beta sleeps too, after the quick one.)
    eventually(|| async {
        messages(&c, chat).await.iter().any(|m| m["status"] == "streaming").then_some(())
    })
    .await;
    let now = send(&c, chat, "@Alpha quick one [[sleep:1500]]").await;
    assert_eq!(queued(&c, chat).await, [now.as_str()]);
    c.call("chat.steer", json!({ "chat_id": chat, "message_id": now })).await.unwrap();

    // Beta still owes the older message an answer: it waits behind. That message is in the chat
    // with answers, so it is not listed as waiting to be sent and cannot be taken back.
    eventually(|| async { queued(&c, chat).await.is_empty().then_some(()) }).await;
    assert!(c.call("chat.unqueue", json!({ "chat_id": chat, "message_id": long })).await.is_err());

    reply_with(&c, chat, "quick one").await;
    reply_with(&c, chat, "long job").await;
    let all = messages(&c, chat).await;
    let seq = |who: &Value, needle: &str| {
        all.iter()
            .find(|m| m["bot_id"] == who["id"] && text_of(m).contains(needle))
            .map(|m| m["seq"].as_i64().unwrap())
            .unwrap()
    };
    assert!(
        seq(&beta, "long job") > seq(&alpha, "quick one"),
        "Beta answered the older message after: {all:?}"
    );
    assert!(queued(&c, chat).await.is_empty());
    h.stop().await;
}

/// The queue lives in memory: after a restart, a waiting message under an hour old is queued
/// again and answered; an older one is marked not sent and runs only when the owner sends it again.
#[tokio::test(flavor = "multi_thread")]
async fn waiting_messages_survive_a_restart_and_old_ones_wait_for_send_again() {
    let home = tempfile::tempdir().unwrap();
    let clock = bosund::FakeClock::new(1_796_947_200_000);
    let ck = clock.clone();
    let h = start_with(home.path(), move |c| c.clock = ck.clone()).await;
    let c = client(&h).await;
    let bot = make_bot(&c, "Slow").await;
    let chat = bot["chat_id"].as_str().unwrap().to_string();
    let chat = chat.as_str();
    // Waiting when the daemon stops, and started again two hours later: not sent.
    busy(&c, chat).await;
    let old = send(&c, chat, "old request").await;
    h.stop().await;
    clock.advance(2 * 60 * 60 * 1000);
    let ck = clock.clone();
    let h = start_with(home.path(), move |c| c.clock = ck.clone()).await;
    let c = client(&h).await;
    let m = messages(&c, chat).await.into_iter().find(|m| m["id"] == old.as_str()).unwrap();
    assert_eq!(m["status"], "error", "marked not sent: {m}");
    assert!(queued(&c, chat).await.is_empty());
    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    assert!(!messages(&c, chat).await.iter().any(|m| text_of(m).contains("You said: old request")));
    // Send again runs it, once: of two at the same moment, one is told it was sent.
    let (a, b) = tokio::join!(
        c.call("chat.resend", json!({ "message_id": old })),
        c.call("chat.resend", json!({ "message_id": old }))
    );
    assert!(a.is_ok() != b.is_ok(), "exactly one sends it: {a:?} {b:?}");
    reply_with(&c, chat, "You said: old request").await;
    assert!(c.call("chat.resend", json!({ "message_id": old })).await.is_err(), "sent already");

    // Waiting when the daemon stops, started again at once: it runs by itself.
    busy(&c, chat).await;
    let fresh = send(&c, chat, "fresh request").await;
    h.stop().await;
    let ck = clock.clone();
    let h = start_with(home.path(), move |c| c.clock = ck.clone()).await;
    let c = client(&h).await;
    reply_with(&c, chat, "You said: fresh request").await;
    let m = messages(&c, chat).await.into_iter().find(|m| m["id"] == fresh.as_str()).unwrap();
    assert_eq!(m["status"], "done");
    h.stop().await;
}

/// A long turn runs in the chat.
async fn busy(c: &Client, chat: &str) {
    send(c, chat, "[[sleep:20000]] long job").await;
    eventually(|| async { messages(c, chat).await.iter().any(|m| m["status"] == "streaming").then_some(()) })
        .await;
}

/// A group message some bots answered when the daemon stopped: after the restart the others
/// answer it; the bot that was cut off is not asked again.
#[tokio::test(flavor = "multi_thread")]
async fn a_group_message_half_answered_at_a_stop_is_finished_after_the_restart() {
    let home = tempfile::tempdir().unwrap();
    let h = start(home.path()).await;
    let c = client(&h).await;
    let alpha = make_bot(&c, "Alpha").await;
    let beta = make_bot(&c, "Beta").await;
    let g = c
        .call("group.create", json!({ "name": "Pair", "bot_ids": [alpha["id"], beta["id"]] }))
        .await
        .unwrap();
    let chat = g["id"].as_str().unwrap().to_string();
    let chat = chat.as_str();
    send(&c, chat, "@Alpha @Beta [[sleep:20000]] both of you").await;
    eventually(|| async {
        messages(&c, chat).await.iter().any(|m| m["status"] == "streaming").then_some(())
    })
    .await;
    h.stop().await;

    let h = start(home.path()).await;
    let c = client(&h).await;
    let all = eventually(|| async {
        let all = messages(&c, chat).await;
        all.iter().any(|m| m["bot_id"] == beta["id"] && m["status"] == "streaming").then_some(all)
    })
    .await;
    let from = |b: &Value| all.iter().filter(|m| m["bot_id"] == b["id"]).count();
    assert_eq!((from(&alpha), from(&beta)), (1, 1), "Alpha's cut-off reply stands; Beta answers: {all:?}");
    assert!(queued(&c, chat).await.is_empty(), "not a message waiting to be sent");
    h.stop().await;
}
