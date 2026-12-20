//! M15 checks: Codex runs through `codex app-server` and its approval requests become cards.
//! The app-server here is a fake that speaks the same lines; no real Codex, no network.

mod common;

use bosun_cli::Client;
use common::*;
use serde_json::{Value, json};

async fn codex_host(home: &std::path::Path) -> bosund::Handle {
    start_with(home, |c| c.codex_bin = env!("CARGO_BIN_EXE_bosun-fake-codex").into()).await
}

async fn codex_bot(c: &Client, name: &str) -> (Value, String) {
    let bot = c
        .call(
            "bot.create",
            json!({ "name": name, "colour": "#44e3ff", "kind": "personal", "harness": "codex" }),
        )
        .await
        .unwrap();
    let chat = bot["chat_id"].as_str().unwrap().to_string();
    (bot, chat)
}

/// Send a message and wait for the approval card it brings up.
async fn card_after(c: &Client, chat: &str, text: &str) -> Value {
    block_after(c, chat, text, "approval").await
}

/// Send a message and wait for the card of this kind it brings up.
async fn block_after(c: &Client, chat: &str, text: &str, kind: &str) -> Value {
    c.call("chat.subscribe", json!({ "chat_id": chat })).await.unwrap();
    c.call("chat.send", json!({ "chat_id": chat, "text": text })).await.unwrap();
    let (_, p) = c
        .wait_note(WAIT, |m, p| m == "chat.event" && p["event"]["block"]["type"] == kind)
        .await
        .expect("a card");
    p["event"]["block"].clone()
}

async fn answer(c: &Client, card: &Value, answer: &str) {
    c.call("card.answer", json!({ "card_id": card["card_id"], "answer": answer })).await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_codex_turn_streams_resumes_and_carries_the_bots_setup() {
    let home = tempfile::tempdir().unwrap();
    let h = codex_host(home.path()).await;
    let c = client(&h).await;
    let (bot, chat) = codex_bot(&c, "Cody").await;

    // A plain turn: the reply streams in and its usage is kept.
    let done = say(&c, &chat, "hello").await;
    assert_eq!(text_of(&done), "pong: hello");
    assert_eq!(done["status"], "done");

    // The next turn resumes the same thread instead of starting over.
    let done = say(&c, &chat, "again").await;
    assert_eq!(text_of(&done), "pong: again (resumed)");

    // The app-server is started with Bosun's MCP server for this turn, and as the agent's account.
    let account = home.path().join("codex-work");
    c.call("account.add", json!({ "name": "Work", "harness": "codex", "config_dir": account }))
        .await
        .unwrap();
    c.call("bot.update", json!({ "id": bot["id"], "account": "Work" })).await.unwrap();
    let text = text_of(&say(&c, &chat, "[[args]]").await);
    assert!(text.starts_with("args: app-server -c mcp_servers.bosun.url=\"http://127.0.0.1:"), "{text}");
    // A tool call that waits for the owner is not cut off after Codex's default minute.
    assert!(text.contains("-c mcp_servers.bosun.tool_timeout_sec=86400"), "{text}");
    assert!(text.contains(&format!("home: {}", account.display())), "{text}");
    // A command server's variables reach it through Codex's environment, never its arguments.
    let notes = json!([{ "name": "notes", "command": "true", "enabled": true,
        "env": [{ "name": "NOTES_TOKEN", "value": "fake-secret-value" }] }]);
    c.call("bot.update", json!({ "id": bot["id"], "settings": { "mcp_servers": notes } })).await.unwrap();
    let text = text_of(&say(&c, &chat, "[[args]]").await);
    assert!(!text.contains("fake-secret-value"), "{text}");
    assert!(text.contains(r#"mcp_servers.notes.env_vars=["BOSUN_MCP_NOTES_0"]"#), "{text}");
    assert!(text.contains(r#"export NOTES_TOKEN=\"$BOSUN_MCP_NOTES_0\"; true"#), "{text}");
    let item = c.call("library.list", json!({ "kind": "mcp" })).await.unwrap()[0].clone();
    c.call("library.delete", json!({ "id": item["id"] })).await.unwrap();
    // A new thread (new account) gets the agent's instructions as developer instructions.
    let text = text_of(&say(&c, &chat, "[[system]]").await);
    assert!(text.starts_with("system: ") && text.len() > "system: ".len(), "{text}");
    // Approvals go to the owner, unless the bot is in Auto: then Codex's own auto review decides.
    assert!(text_of(&say(&c, &chat, "[[reviewer]]").await).starts_with("reviewer: user"));
    c.call("bot.update", json!({ "id": bot["id"], "approval_mode": "auto" })).await.unwrap();
    let text = text_of(&say(&c, &chat, "[[reviewer]]").await);
    assert!(text.starts_with("reviewer: auto_review"), "{text}");
    c.call("bot.update", json!({ "id": bot["id"], "approval_mode": "ask" })).await.unwrap();

    // A failed turn shows the server's words.
    let done = say(&c, &chat, "[[fail:The model is overloaded.]]").await;
    assert_eq!(done["status"], "error");
    assert_eq!(block(&done, "error").unwrap()["message"], "The model is overloaded.");
    h.stop().await;

    // Without the program, the chat says so.
    let home = tempfile::tempdir().unwrap();
    let h = start_with(home.path(), |c| c.codex_bin = "/nowhere/codex".into()).await;
    let c = client(&h).await;
    let (_, chat) = codex_bot(&c, "Cody").await;
    let done = say(&c, &chat, "hello").await;
    assert_eq!(
        block(&done, "error").unwrap()["message"],
        "Codex is not installed. Install it in Settings → Harnesses."
    );
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn codex_approval_requests_become_cards() {
    let home = tempfile::tempdir().unwrap();
    let h = codex_host(home.path()).await;
    let c = client(&h).await;
    let (bot, chat) = codex_bot(&c, "Cody").await;

    // A command outside the sandbox: the card shows the command and why; Allow lets it run.
    let card = card_after(&c, &chat, "[[approve:curl https://example.com]]").await;
    assert_eq!(
        (card["tool"].as_str(), card["intent"].as_str()),
        (Some("shell"), Some("Cody wants to use shell"))
    );
    let preview = card["preview"].as_str().unwrap();
    assert!(
        preview.contains("curl https://example.com") && preview.contains("needs the network"),
        "{preview}"
    );
    answer(&c, &card, "allow").await;
    let done = wait_done(&c, &chat).await;
    assert_eq!(text_of(&done), "ran: curl https://example.com");
    let tools = block(&done, "tools").expect("the command is listed as a step");
    assert_eq!(tools["steps"][0]["name"], "shell");
    assert_eq!(block(&done, "approval").unwrap()["decision"], "allow");

    // Deny: the command does not run and Codex is told.
    let card = card_after(&c, &chat, "[[approve:rm -rf build]]").await;
    answer(&c, &card, "deny").await;
    let done = wait_done(&c, &chat).await;
    assert!(text_of(&done).starts_with("declined: rm -rf build"), "{done}");

    // A file change it may not make by itself is its own tool, asked on its own.
    let card = card_after(&c, &chat, "[[patch:/etc/hosts]]").await;
    assert_eq!(card["tool"], "edit");
    assert!(card["preview"].as_str().unwrap().contains("/etc/hosts is outside the project"));
    answer(&c, &card, "deny").await;
    assert!(text_of(&wait_done(&c, &chat).await).starts_with("patch declined: /etc/hosts"));

    // "Always allow" grows the agent's allow list: the next command needs no card.
    let card = card_after(&c, &chat, "[[approve:git fetch]]").await;
    answer(&c, &card, "always").await;
    assert!(text_of(&wait_done(&c, &chat).await).starts_with("ran: git fetch"));
    let done = say(&c, &chat, "[[approve:git pull]]").await;
    assert!(block(&done, "approval").is_none());
    assert!(text_of(&done).starts_with("ran: git pull"));
    let rules = c.call("approval.rules", json!({ "bot_id": bot["id"] })).await.unwrap();
    assert_eq!(rules[0], json!({ "tool": "shell", "rule": "allow" }));

    // The protocol's older form of the question is answered in its own words.
    let card = card_after(&c, &chat, "[[patch:a.txt]] [[old-approve:make install]]").await;
    answer(&c, &card, "allow").await;
    let text = text_of(&wait_done(&c, &chat).await);
    assert!(text.contains("patched: a.txt") && text.contains("old ran"), "{text}");

    // A request Bosun has no answer for is refused, and the turn goes on.
    let text = text_of(&say(&c, &chat, "[[unknown:paint]]").await);
    assert!(text.starts_with("unanswered: Bosun does not answer item/tool/call"), "{text}");

    // A bot that never asks: no card at all.
    let (free, free_chat) = codex_bot(&c, "Free").await;
    c.call("bot.update", json!({ "id": free["id"], "approval_mode": "never" })).await.unwrap();
    let done = say(&c, &free_chat, "[[approve:curl https://example.com]] [[patch:/etc/hosts]]").await;
    assert!(block(&done, "approval").is_none());
    let text = text_of(&done);
    assert!(text.contains("ran: curl https://example.com") && text.contains("patched: /etc/hosts"), "{text}");
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn codex_questions_and_access_requests_become_cards() {
    let home = tempfile::tempdir().unwrap();
    let h = codex_host(home.path()).await;
    let c = client(&h).await;
    let (bot, chat) = codex_bot(&c, "Cody").await;
    // (Every turn after the first resumes the thread, which the stand-in says.)
    let said = |m: &Value| text_of(m).trim_end_matches(" (resumed)").to_string();

    // Codex asks the owner something: a card with its options, and what each one means.
    let card = block_after(&c, &chat, "[[ask:Tea or coffee?|Tea|Coffee]]", "decision").await;
    assert_eq!(card["question"], "Tea or coffee?\nTea: About Tea.\nCoffee: About Coffee.");
    assert_eq!(card["options"], json!(["Tea", "Coffee"]));
    answer(&c, &card, "Coffee").await;
    let done = wait_done(&c, &chat).await;
    assert_eq!(said(&done), "answered: Coffee");
    assert_eq!(block(&done, "decision").unwrap()["answer"], "Coffee");
    // The answer went to the waiting turn: no second turn is started for it.
    let all = c.call("chat.messages", json!({ "chat_id": chat })).await.unwrap();
    assert_eq!(all.as_array().unwrap().len(), 2, "{all}");

    // A question with no options cannot be a card: Codex gets no answer and goes on.
    assert_eq!(said(&say(&c, &chat, "[[ask:What is your name?]]").await), "unanswered");

    // More access for the turn (the network, a folder): one card that says what; Allow grants
    // exactly what was asked, Deny nothing.
    let card = card_after(&c, &chat, "[[access:/opt/tools]]").await;
    assert_eq!(
        (card["tool"].as_str(), card["intent"].as_str()),
        (Some("edit"), Some("Cody wants to use edit"))
    );
    let preview = card["preview"].as_str().unwrap();
    assert!(
        preview.contains("/opt/tools") && preview.contains("any host") && preview.contains("to install"),
        "{preview}"
    );
    answer(&c, &card, "allow").await;
    assert_eq!(said(&wait_done(&c, &chat).await), "granted: network true write /opt/tools scope turn");
    let card = card_after(&c, &chat, "[[access:/etc]]").await;
    answer(&c, &card, "deny").await;
    assert_eq!(said(&wait_done(&c, &chat).await), "granted: network false write none scope turn");

    // A form of an MCP server's own is declined, not left hanging.
    assert_eq!(said(&say(&c, &chat, "[[form:Your name?]]").await), "form: decline");

    // Its library skills are Codex's own to load: the bot's folder is an extra skills folder of
    // this run, the instructions do not list them, and a picked skill is named in the turn.
    assert_eq!(said(&say(&c, &chat, "[[skills]]").await), "skills: ");
    let draw = c
        .call(
            "library.skill.write",
            json!({ "text": "---\nname: draw\ndescription: Draw pictures.\n---\n# draw\n" }),
        )
        .await
        .unwrap();
    c.call("library.toggle", json!({ "id": draw["id"], "bot_id": bot["id"], "on": true })).await.unwrap();
    let root = home.path().join("bots").join(bot["id"].as_str().unwrap()).join("agent-skills/skills");
    assert_eq!(said(&say(&c, &chat, "[[skills]]").await), format!("skills: {}", root.display()));
    assert!(root.join("draw/SKILL.md").is_file());
    c.call("chat.send", json!({ "chat_id": chat, "text": "[[input]] a cat", "skill": "draw" }))
        .await
        .unwrap();
    assert_eq!(
        said(&wait_done(&c, &chat).await),
        format!("input: text, skill draw {}", root.join("draw/SKILL.md").display())
    );
    h.stop().await;
}
