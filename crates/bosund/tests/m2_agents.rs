//! M2 checks with the fake harness: a turn streams text, posts a rich block, asks a card question
//! and resumes after the answer; permission prompts become approval cards that block nothing else.
//! Usage limits and sign-ins are in `m31_agents.rs`.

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
    let reply = say(&c, chat, "Just our current agents").await;
    assert!(text_of(&reply).contains("Just our current agents"));
    let msgs = c.call("chat.messages", json!({ "chat_id": chat })).await.unwrap();
    let stored = msgs.as_array().unwrap().iter().find(|m| m["id"] == done["id"]).unwrap();
    assert_eq!(block(stored, "decision").unwrap()["answer"], "skipped");
    assert!(c.call("card.pending", json!({})).await.unwrap().as_array().unwrap().is_empty());
    let late = c.call("card.answer", json!({ "card_id": card["card_id"], "answer": "Game Lead" })).await;
    assert!(late.is_err(), "a skipped question takes no answer");
    assert_eq!(c.call("bot.list", Value::Null).await.unwrap()[0]["status"], "idle");
    h.stop().await;
}

/// A trial (the app's "Try the first run"): Claude Code is a stand-in that starts out missing,
/// "installing" it only puts the stand-in in place, and nothing real is signed in to.
#[tokio::test]
async fn a_trial_installs_a_stand_in_and_signs_in_to_nothing_real() {
    let home = tempfile::tempdir().unwrap();
    let dir = home.path().to_path_buf();
    let h = start_with(home.path(), move |c| {
        c.fake_harness = None;
        c.claude_bin = dir.join("bin/claude");
        c.pi_bin = dir.join("bin/pi");
        c.codex_bin = dir.join("bin/codex");
        c.claude_config_dir = Some(dir.join("claude"));
        c.npm_registry = None;
        c.trial = Some(bosund::Trial {
            state: "missing".into(),
            agent: env!("CARGO_BIN_EXE_bosun-fake-harness").into(),
        });
    })
    .await;
    let c = client(&h).await;
    let state = |list: &Value, harness: &str| {
        list.as_array().unwrap().iter().find(|a| a["harness"] == harness).unwrap()["state"]
            .as_str()
            .unwrap()
            .to_string()
    };
    let list = c.call("agent.list", Value::Null).await.unwrap();
    assert_eq!(state(&list, "claude"), "missing");
    assert!(list.as_array().unwrap().iter().all(|a| a["harness"] != "fake"), "{list}");

    // Only Claude Code can be "installed", and it is the stand-in that lands there.
    let no = c.call("agent.install", json!({ "harness": "pi" })).await.unwrap_err();
    assert!(no.to_string().contains("Nothing is installed in a trial"), "{no}");
    c.call("agent.install", json!({ "harness": "claude" })).await.unwrap();
    let mut now = String::new();
    for _ in 0..100 {
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        now = state(&c.call("agent.list", Value::Null).await.unwrap(), "claude");
        if now != "missing" {
            break;
        }
    }
    assert_eq!(now, "signin");
    assert_eq!(
        std::fs::read(home.path().join("bin/claude")).unwrap().len(),
        std::fs::read(env!("CARGO_BIN_EXE_bosun-fake-harness")).unwrap().len()
    );
    // A new agent runs on it; OpenRouter's sign-in is off.
    let bot = c
        .call("bot.create", json!({ "name": "Bosun", "colour": "#44e3ff", "kind": "main", "isolation": "" }))
        .await
        .unwrap();
    assert_eq!(bot["harness"], "claude");
    let no = c.call("source.openrouter.signin", json!({ "paste": false })).await.unwrap_err();
    assert!(no.to_string().contains("This is a trial"), "{no}");
    h.stop().await;
}

/// A new agent or project can be walled from its first turn; a level this machine cannot run is
/// refused before anything is made.
#[tokio::test]
async fn an_agent_can_be_made_at_an_isolation_level() {
    let home = tempfile::tempdir().unwrap();
    let h = start(home.path()).await;
    let c = client(&h).await;
    // No microsandbox here (the test config points it nowhere): the VM level is refused.
    let no = c
        .call(
            "bot.create",
            json!({ "name": "Vee", "colour": "#44e3ff", "kind": "personal", "isolation": "vm" }),
        )
        .await
        .unwrap_err();
    assert!(no.to_string().contains("can't run here"), "{no}");
    assert!(c.call("bot.list", Value::Null).await.unwrap().as_array().unwrap().is_empty());
    let no = c
        .call(
            "bot.create",
            json!({ "name": "Odd", "colour": "#44e3ff", "kind": "personal", "isolation": "moon" }),
        )
        .await
        .unwrap_err();
    assert!(no.to_string().contains("isolation is"), "{no}");
    let support = c.call("host.isolation", Value::Null).await.unwrap();
    if support["sandboxed"].is_null() {
        let bot = c
            .call(
                "bot.create",
                json!({ "name": "Box", "colour": "#44e3ff", "kind": "personal", "isolation": "sandboxed" }),
            )
            .await
            .unwrap();
        assert_eq!(bot["settings"]["isolation"], "sandboxed");
        let repo = home.path().join("repo");
        std::fs::create_dir_all(&repo).unwrap();
        let added = c
            .call(
                "project.add",
                json!({ "path": repo, "init_git": true, "hello": false, "isolation": "sandboxed" }),
            )
            .await
            .unwrap();
        assert_eq!(added["bot"]["settings"]["isolation"], "sandboxed");
    }
    h.stop().await;
}
