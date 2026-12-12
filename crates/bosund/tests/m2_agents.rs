//! M2 checks with the fake harness: a turn streams text, posts a rich block, asks a card question
//! and resumes after the answer; permission prompts become approval cards that block nothing else;
//! a usage-limit error falls back to the next account.

mod common;

use common::*;
use serde_json::{Value, json};

#[tokio::test]
async fn turn_streams_posts_a_block_asks_and_resumes() {
    let home = tempfile::tempdir().unwrap();
    let h = start(home.path()).await;
    let c = client(&h).await;
    let bot = make_bot(&c, "Deck").await;
    let chat = bot["chat_id"].as_str().unwrap();
    c.call("chat.subscribe", json!({ "chat_id": chat })).await.unwrap();

    let table = json!({ "block": { "type": "table", "title": "Tests", "columns": ["suite", "passed"], "rows": [["core", "12"]] } });
    let ask = json!({ "question": "Ship it?", "options": ["Yes", "No"] });
    let prompt = format!("please check the build status now [[do:chat_block {table}]] [[do:card_ask {ask}]]");
    c.call("chat.send", json!({ "chat_id": chat, "text": prompt })).await.unwrap();

    // The reply streams: a start, several text events, a block event, then done.
    let (mut started, mut text_events, mut block_events, mut streamed) = (false, 0, 0, String::new());
    let done = loop {
        let (_, p) = c.wait_note(WAIT, |m, _| m == "chat.event").await.expect("events arrive");
        let e = &p["event"];
        match e["type"].as_str().unwrap() {
            "turn_started" => started = true,
            "text" => {
                text_events += 1;
                streamed.push_str(e["text"].as_str().unwrap());
            }
            "block" => block_events += 1,
            "done" => break e["message"].clone(),
            _ => {}
        }
    };
    assert!(started);
    assert!(text_events >= 2, "text arrives in more than one piece ({text_events})");
    assert_eq!(block_events, 2, "the table and the card");
    assert_eq!(streamed, "You said: please check the build status now");
    assert_eq!(text_of(&done), streamed);
    assert_eq!(done["status"], "done");
    assert_eq!(block(&done, "table").unwrap()["rows"][0][1], "12");
    let tools = block(&done, "tools").expect("tool steps are kept, folded");
    assert_eq!(tools["steps"].as_array().unwrap().len(), 2);

    // The card waits without blocking; the bot shows as waiting on the owner.
    let card = block(&done, "decision").unwrap();
    assert_eq!(card["answer"], Value::Null);
    let bots = c.call("bot.list", Value::Null).await.unwrap();
    assert_eq!(bots[0]["status"], "waiting");

    // Answering resumes the same session in a new turn.
    c.call("card.answer", json!({ "card_id": card["card_id"], "answer": "Yes" })).await.unwrap();
    let resumed = wait_done(&c, chat).await;
    let text = text_of(&resumed);
    assert!(text.contains("The owner chose: Yes"), "{text}");
    assert!(text.contains("(turn 2)"), "the session was resumed: {text}");

    let msgs = c.call("chat.messages", json!({ "chat_id": chat })).await.unwrap();
    let stored = msgs.as_array().unwrap().iter().find(|m| m["id"] == done["id"]).unwrap();
    assert_eq!(block(stored, "decision").unwrap()["answer"], "Yes");
    assert_eq!(c.call("bot.list", Value::Null).await.unwrap()[0]["status"], "idle");

    // A card can only be answered once.
    let again = c.call("card.answer", json!({ "card_id": card["card_id"], "answer": "No" })).await;
    assert_eq!(again.unwrap_err().code, bosun_proto::codes::REFUSED as i64);
    h.stop().await;
}

#[tokio::test]
async fn permission_prompt_becomes_a_card_and_blocks_nothing_else() {
    let home = tempfile::tempdir().unwrap();
    let h = start(home.path()).await;
    let c = client(&h).await;
    let asker = make_bot(&c, "Asker").await;
    let other = make_bot(&c, "Other").await;
    let (chat, other_chat) = (asker["chat_id"].as_str().unwrap(), other["chat_id"].as_str().unwrap());
    c.call("chat.subscribe", json!({ "chat_id": chat })).await.unwrap();

    c.call(
        "chat.send",
        json!({ "chat_id": chat, "text": r#"[[permission:Bash {"command":"rm -rf build"}]]"# }),
    )
    .await
    .unwrap();
    // The approval card shows up while the turn is still running.
    let (_, p) = c
        .wait_note(WAIT, |m, p| m == "chat.event" && p["event"]["block"]["type"] == "approval")
        .await
        .expect("an approval card");
    let card = p["event"]["block"].clone();
    assert_eq!(card["tool"], "Bash");
    assert_eq!(card["preview"], "rm -rf build");

    // Another chat keeps working while the card waits.
    let reply = say(&c, other_chat, "still there?").await;
    assert_eq!(text_of(&reply), "You said: still there?");

    c.call("card.answer", json!({ "card_id": card["card_id"], "answer": "always" })).await.unwrap();
    let done = wait_done(&c, chat).await;
    assert!(text_of(&done).contains("Bash allowed"), "{}", text_of(&done));
    assert_eq!(block(&done, "approval").unwrap()["decision"], "always");

    // "Always allow" grew the allow list: the next call needs no card.
    let done = say(&c, chat, r#"[[permission:Bash {"command":"ls"}]]"#).await;
    assert!(text_of(&done).contains("Bash allowed"));
    assert!(block(&done, "approval").is_none());
    let rules = c.call("approval.rules", json!({ "bot_id": asker["id"] })).await.unwrap();
    assert_eq!(rules[0], json!({ "tool": "Bash", "rule": "allow" }));

    // A denied tool is not run.
    c.call(
        "chat.send",
        json!({ "chat_id": chat, "text": r#"[[permission:Write {"file_path":"/etc/hosts"}]]"# }),
    )
    .await
    .unwrap();
    let (_, p) = c
        .wait_note(WAIT, |m, p| m == "chat.event" && p["event"]["block"]["type"] == "approval")
        .await
        .unwrap();
    c.call("card.answer", json!({ "card_id": p["event"]["block"]["card_id"], "answer": "deny" }))
        .await
        .unwrap();
    assert!(text_of(&wait_done(&c, chat).await).contains("Write denied"));
    h.stop().await;
}

#[tokio::test]
async fn bots_use_memory_and_items_through_mcp() {
    let home = tempfile::tempdir().unwrap();
    let h = start(home.path()).await;
    let c = client(&h).await;
    let bot = make_bot(&c, "Deck").await;
    let chat = bot["chat_id"].as_str().unwrap();

    let prompt = r#"[[do:memory_write {"text":"owner likes tea"}]] [[do:item_add {"title":"Fix login","status":"needs_you"}]] [[show:memory_read {}]]"#;
    let done = say(&c, chat, prompt).await;
    assert!(text_of(&done).contains("memory_read → owner likes tea"), "{}", text_of(&done));
    assert_eq!(c.call("memory.read", json!({ "bot_id": bot["id"] })).await.unwrap(), "owner likes tea");
    let items = c.call("item.list", json!({ "bot_id": bot["id"] })).await.unwrap();
    assert_eq!(items[0]["title"], "Fix login");
    assert_eq!(items[0]["status"], "needs_you");

    let done = say(&c, chat, r#"[[do:item_set {"item":"Fix login","status":"done"}]]"#).await;
    assert_eq!(done["status"], "done");
    assert_eq!(c.call("item.list", json!({ "bot_id": bot["id"] })).await.unwrap()[0]["status"], "done");

    // A harness error ends the turn as an error message, and the bot shows it.
    let done = say(&c, chat, "[[error:the model fell over]]").await;
    assert_eq!(done["status"], "error");
    assert_eq!(block(&done, "error").unwrap()["message"], "the model fell over");
    assert_eq!(c.call("bot.list", Value::Null).await.unwrap()[0]["status"], "error");
    h.stop().await;
}

#[tokio::test]
async fn usage_limit_falls_back_to_the_next_account() {
    let home = tempfile::tempdir().unwrap();
    let limited = tempfile::tempdir().unwrap();
    let spare = tempfile::tempdir().unwrap();
    std::fs::write(limited.path().join("usage-limited"), "").unwrap();
    let h = start(home.path()).await;
    let c = client(&h).await;
    c.call(
        "account.add",
        json!({ "name": "main", "harness": "fake", "config_dir": limited.path(), "fallback_order": 0 }),
    )
    .await
    .unwrap();
    let bot = make_bot(&c, "Deck").await;
    c.call("bot.update", json!({ "id": bot["id"], "account": "main" })).await.unwrap();
    let chat = bot["chat_id"].as_str().unwrap();

    // With no fallback the usage-limit error reaches the chat.
    let done = say(&c, chat, "hello").await;
    assert_eq!(done["status"], "error");
    assert!(block(&done, "error").unwrap()["message"].as_str().unwrap().contains("usage limit"));

    // With a second account the turn moves on to it.
    c.call(
        "account.add",
        json!({ "name": "spare", "harness": "fake", "config_dir": spare.path(), "fallback_order": 1 }),
    )
    .await
    .unwrap();
    let done = say(&c, chat, "hello again").await;
    assert_eq!(done["status"], "done");
    assert_eq!(text_of(&done), "You said: hello again");
    h.stop().await;
}

#[tokio::test]
async fn a_reply_below_a_question_closes_it() {
    let home = tempfile::tempdir().unwrap();
    let h = start(home.path()).await;
    let c = client(&h).await;
    let bot = make_bot(&c, "Asker").await;
    let chat = bot["chat_id"].as_str().unwrap();
    let ask = json!({ "question": "Who gets the skills?", "options": ["Game Lead", "Concept Artist"] });
    let done = say(&c, chat, &format!("[[do:card_ask {ask}]]")).await;
    let card = block(&done, "decision").unwrap().clone();
    assert_eq!(c.call("card.pending", json!({})).await.unwrap().as_array().unwrap().len(), 1);

    // The owner writes their own answer instead of pressing a button.
    let reply = say(&c, chat, "Just our current bots").await;
    assert!(text_of(&reply).contains("Just our current bots"));
    let msgs = c.call("chat.messages", json!({ "chat_id": chat })).await.unwrap();
    let stored = msgs.as_array().unwrap().iter().find(|m| m["id"] == done["id"]).unwrap();
    assert_eq!(block(stored, "decision").unwrap()["answer"], "skipped");
    assert!(c.call("card.pending", json!({})).await.unwrap().as_array().unwrap().is_empty());
    let late = c.call("card.answer", json!({ "card_id": card["card_id"], "answer": "Game Lead" })).await;
    assert!(late.is_err(), "a skipped question takes no answer");
    assert_eq!(c.call("bot.list", Value::Null).await.unwrap()[0]["status"], "idle");
    h.stop().await;
}
