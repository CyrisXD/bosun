//! Clear chat and memory in three layers, with the fake agent: line tools for memory (dedupe,
//! where a line came from, the soft cap), history and restore, the memory note that keeps the
//! system prompt stable, clearing a agent's chat and a group, the archive and `chat_search`, the
//! journal, the tidy-up and the catch-up after a move to another account.

mod common;

use bosun_cli::Client;
use common::*;
use serde_json::{Value, json};

fn mem_dir(home: &std::path::Path, bot: &Value) -> std::path::PathBuf {
    home.join("bots").join(bot["id"].as_str().unwrap())
}

fn work_dir(home: &std::path::Path, bot: &Value) -> std::path::PathBuf {
    let d = mem_dir(home, bot).join("work");
    std::fs::create_dir_all(&d).unwrap();
    d
}

async fn memory(c: &Client, bot: &Value) -> String {
    c.call("memory.read", json!({ "bot_id": bot["id"] })).await.unwrap().as_str().unwrap().to_string()
}

async fn messages(c: &Client, chat: &str) -> Vec<Value> {
    c.call("chat.messages", json!({ "chat_id": chat })).await.unwrap().as_array().cloned().unwrap()
}

#[tokio::test]
async fn memory_lines_are_added_once_dated_and_traced_and_forgotten_by_their_words() {
    let home = tempfile::tempdir().unwrap();
    let h = start(home.path()).await;
    let c = client(&h).await;
    let bot = make_bot(&c, "Deck").await;
    let chat = bot["chat_id"].as_str().unwrap();

    let done = say(&c, chat, r#"[[show:memory_add {"fact":"The owner uses pnpm, not npm."}]]"#).await;
    assert!(text_of(&done).contains("memory_add → Added."), "{}", text_of(&done));
    let m = memory(&c, &bot).await;
    let line = m.lines().next().unwrap();
    assert!(line.starts_with("- 20") && line.ends_with(" The owner uses pnpm, not npm."), "{m}");

    // A near-copy is refused and the line already there is named.
    let done = say(&c, chat, r#"[[show:memory_add {"fact":"owner uses pnpm not npm"}]]"#).await;
    assert!(text_of(&done).contains("already has"), "{}", text_of(&done));
    assert_eq!(memory(&c, &bot).await.lines().count(), 1);

    // Replace and forget by words; ambiguous words are refused.
    say(&c, chat, r#"[[do:memory_add {"fact":"Releases go out on Tuesday."}]]"#).await;
    let done = say(&c, chat, r#"[[show:memory_forget {"words":"es"}]]"#).await;
    assert!(text_of(&done).contains("2 lines match"), "{}", text_of(&done));
    say(&c, chat, r#"[[do:memory_replace {"old":"Tuesday","fact":"Releases go out on Thursday."}]]"#).await;
    let m = memory(&c, &bot).await;
    assert!(m.contains("Thursday") && !m.contains("Tuesday"), "{m}");
    say(&c, chat, r#"[[do:memory_forget {"words":"pnpm"}]]"#).await;
    assert!(!memory(&c, &bot).await.contains("pnpm"));

    // A whole-file write cannot drop a line: it is put back.
    let done = say(&c, chat, r#"[[show:memory_write {"text":"- 2026-01-01 Something new."}]]"#).await;
    assert!(text_of(&done).contains("kept"), "{}", text_of(&done));
    let m = memory(&c, &bot).await;
    assert!(m.contains("Something new.") && m.contains("Thursday"), "{m}");

    // Past the soft cap a line is still added, and the bot is told to shrink.
    let big: String =
        (0..90).map(|i| format!("- 2026-01-01 Filler fact number {i} {}\n", "x".repeat(80))).collect();
    c.call("memory.write", json!({ "bot_id": bot["id"], "text": big })).await.unwrap();
    let done = say(&c, chat, r#"[[show:memory_add {"fact":"One more thing to keep."}]]"#).await;
    assert!(text_of(&done).contains("over the 8000 limit"), "{}", text_of(&done));

    // A line added from a group says so.
    let other = make_bot(&c, "Juno").await;
    let g = c
        .call("group.create", json!({ "name": "Launch", "bot_ids": [bot["id"], other["id"]] }))
        .await
        .unwrap();
    let gchat = g["id"].as_str().unwrap();
    say(&c, gchat, r#"@Deck [[do:memory_add {"fact":"Launch posts go out at 9."}]]"#).await;
    assert!(memory(&c, &bot).await.contains("Launch posts go out at 9. · from: group Launch"));
    h.stop().await;
}

#[tokio::test]
async fn memory_history_keeps_every_version_and_restores_one() {
    let home = tempfile::tempdir().unwrap();
    let h = start(home.path()).await;
    let c = client(&h).await;
    let bot = make_bot(&c, "Deck").await;
    c.call("memory.write", json!({ "bot_id": bot["id"], "text": "- first\n" })).await.unwrap();
    say(&c, bot["chat_id"].as_str().unwrap(), r#"[[do:memory_add {"fact":"second"}]]"#).await;
    let hist = c.call("memory.history", json!({ "bot_id": bot["id"] })).await.unwrap();
    let hist = hist.as_array().unwrap();
    assert_eq!(hist.len(), 2, "{hist:?}");
    assert_eq!(hist[0]["source"], "bot");
    assert_eq!(hist[1]["source"], "owner");
    c.call("memory.restore", json!({ "bot_id": bot["id"], "id": hist[1]["id"] })).await.unwrap();
    assert_eq!(memory(&c, &bot).await, "- first\n");
    let hist = c.call("memory.history", json!({ "bot_id": bot["id"] })).await.unwrap();
    assert_eq!(hist[0]["source"], "restore");
    h.stop().await;
}

#[tokio::test]
async fn a_memory_change_reaches_a_resumed_session_as_a_note_and_the_system_prompt_stays() {
    let home = tempfile::tempdir().unwrap();
    let h = start(home.path()).await;
    let c = client(&h).await;
    let bot = make_bot(&c, "Deck").await;
    let chat = bot["chat_id"].as_str().unwrap();
    say(&c, chat, "hello").await;
    c.call("memory.write", json!({ "bot_id": bot["id"], "text": "- likes green tea\n" })).await.unwrap();

    let done = say(&c, chat, "[[context]] [[args]]").await;
    let text = text_of(&done);
    assert!(text.contains("[Memory changed since we last spoke:\n+ - likes green tea"), "{text}");
    // The session's system prompt is as it started: the new line is not in it.
    let args = text.split("--append-system-prompt").nth(1).unwrap_or("");
    assert!(args.contains("## Your memory\n(empty)"), "{args}");
    assert!(!args.contains("green tea"), "{args}");

    // Told once: the next turn has no note. Nor after the agent's own write.
    let done = say(&c, chat, "[[context]]").await;
    assert!(!text_of(&done).contains("Memory changed"), "{}", text_of(&done));
    say(&c, chat, r#"[[do:memory_add {"fact":"ships on Thursdays"}]]"#).await;
    let done = say(&c, chat, "[[context]]").await;
    assert!(!text_of(&done).contains("Memory changed"), "{}", text_of(&done));
    // A quiet `/compact` is told nothing, so a change before it still reaches the next turn.
    c.call("memory.write", json!({ "bot_id": bot["id"], "text": "- likes black tea\n" })).await.unwrap();
    assert_eq!(c.call("chat.compact", json!({ "chat_id": chat })).await.unwrap(), 1);
    let done = say(&c, chat, "[[context]]").await;
    assert!(text_of(&done).contains("+ - likes black tea"), "{}", text_of(&done));
    h.stop().await;
}

#[tokio::test]
async fn clearing_a_chat_saves_a_summary_archives_the_messages_and_starts_fresh() {
    let home = tempfile::tempdir().unwrap();
    let h = start(home.path()).await;
    let c = client(&h).await;
    let bot = make_bot(&c, "Deck").await;
    let chat = bot["chat_id"].as_str().unwrap();
    let bot_id = bot["id"].as_str().unwrap();
    say(&c, chat, "I like green tea").await;
    let second = say(&c, chat, "and long walks").await;
    assert!(text_of(&second).contains("(turn 2)"), "one session so far");
    std::fs::write(
        work_dir(home.path(), &bot).join(".fake-clear"),
        r#"[[say:Tea and walks
Done: talked about tea.
Decided: green tea.
Still open: nothing.]] [[do:memory_add {"fact":"The owner likes green tea."}]]"#,
    )
    .unwrap();

    // Refused while a turn runs.
    c.call("chat.send", json!({ "chat_id": chat, "text": "[[sleep:1500]]" })).await.unwrap();
    eventually(|| async {
        messages(&c, chat).await.iter().any(|m| m["status"] == "streaming").then_some(())
    })
    .await;
    let e = c.call("chat.clear", json!({ "chat_id": chat })).await.unwrap_err();
    assert!(e.to_string().contains("turn is running"), "{e}");
    wait_done(&c, chat).await;

    let divider = c.call("chat.clear", json!({ "chat_id": chat })).await.unwrap();
    let b = block(&divider, "cleared").expect("a cleared block");
    assert_eq!(b["title"], "Tea and walks");
    assert_eq!(b["count"], 6);
    assert!(b["summary"].as_str().unwrap().contains("Decided: green tea."));
    let path = std::path::PathBuf::from(b["path"].as_str().unwrap());
    assert!(path.starts_with(mem_dir(home.path(), &bot).join("chats")), "{path:?}");
    assert!(std::fs::read_to_string(&path).unwrap().starts_with("Tea and walks"));
    assert!(memory(&c, &bot).await.contains("The owner likes green tea."));

    // Only the divider is left in the chat; the rest is in the archive; no session remains.
    let live = messages(&c, chat).await;
    assert_eq!(live.len(), 1, "{live:?}");
    assert_eq!(live[0]["role"], "system");
    let archived = c.call("chat.archive", json!({ "chat_id": chat })).await.unwrap();
    let archived = archived.as_array().unwrap();
    assert_eq!(archived.len(), 6);
    assert_eq!(text_of(&archived[0]), "I like green tea");
    assert_eq!(h.daemon.db.session_count(chat, bot_id).unwrap(), 0);

    // Cleared again with nothing said since: refused, no summary turn, no second file.
    let e = c.call("chat.clear", json!({ "chat_id": chat })).await.unwrap_err();
    assert!(e.to_string().contains("Nothing to clear"), "{e}");
    assert_eq!(std::fs::read_dir(mem_dir(home.path(), &bot).join("chats")).unwrap().count(), 1);
    assert_eq!(messages(&c, chat).await.len(), 1);

    // The next turn starts a new session and the prompt lists the summary.
    let done = say(&c, chat, "[[args]]").await;
    let text = text_of(&done);
    assert!(!text.contains("(turn"), "{text}");
    assert!(!text.contains("--resume"), "{text}");
    assert!(text.contains("## Earlier chats") && text.contains(": Tea and walks ("), "{text}");

    // The bot finds the exact words in the archive, and says so when there are none.
    let done = say(&c, chat, r#"[[show:chat_search {"query":"green tea"}]]"#).await;
    assert!(text_of(&done).contains("Owner: I like **green** **tea**"), "{}", text_of(&done));
    let done = say(&c, chat, r#"[[show:chat_search {"query":"zebra"}]]"#).await;
    assert!(text_of(&done).contains("I found no record"), "{}", text_of(&done));
    h.stop().await;
}

#[tokio::test]
async fn clearing_a_group_has_every_member_sum_up_in_order() {
    let home = tempfile::tempdir().unwrap();
    let h = start(home.path()).await;
    let c = client(&h).await;
    let (alpha, beta) = (make_bot(&c, "Alpha").await, make_bot(&c, "Beta").await);
    let g = c
        .call("group.create", json!({ "name": "Launch", "bot_ids": [alpha["id"], beta["id"]] }))
        .await
        .unwrap();
    let chat = g["id"].as_str().unwrap();
    say(&c, chat, "@Alpha hi").await;
    say(&c, chat, "@Beta hello").await;
    // Beta fails: nothing is cleared and Alpha's summary isn't left behind.
    let fails = work_dir(home.path(), &beta).join(".fake-clear");
    std::fs::write(&fails, "[[error:the disk is full]]").unwrap();
    assert!(c.call("chat.clear", json!({ "chat_id": chat })).await.is_err());
    assert!(
        !mem_dir(home.path(), &alpha).join("chats").exists()
            || std::fs::read_dir(mem_dir(home.path(), &alpha).join("chats")).unwrap().count() == 0
    );
    std::fs::remove_file(&fails).unwrap();
    // The group's own file can't be written: the members' files are taken back too.
    let group_chats = home.path().join("groups").join(chat).join("chats");
    std::fs::create_dir_all(group_chats.parent().unwrap()).unwrap();
    std::fs::write(&group_chats, "in the way").unwrap();
    assert!(c.call("chat.clear", json!({ "chat_id": chat })).await.is_err());
    for bot in [&alpha, &beta] {
        let dir = mem_dir(home.path(), bot).join("chats");
        assert!(!dir.exists() || std::fs::read_dir(&dir).unwrap().count() == 0, "{dir:?}");
    }
    std::fs::remove_file(&group_chats).unwrap();
    let divider = c.call("chat.clear", json!({ "chat_id": chat })).await.unwrap();
    let b = block(&divider, "cleared").unwrap();
    let summary = b["summary"].as_str().unwrap();
    let (a, z) = (summary.find("**Alpha**").unwrap(), summary.find("**Beta**").unwrap());
    assert!(a < z, "{summary}");
    for bot in [&alpha, &beta] {
        let files = std::fs::read_dir(mem_dir(home.path(), bot).join("chats")).unwrap().count();
        assert_eq!(files, 1);
        assert_eq!(h.daemon.db.session_count(chat, bot["id"].as_str().unwrap()).unwrap(), 0);
    }
    assert!(b["path"].as_str().unwrap().contains("/groups/"));
    assert_eq!(messages(&c, chat).await.len(), 1);
    // The group's catch-up after a clear only has what was said since.
    let done = say(&c, chat, "@Beta [[context]]").await;
    assert!(!text_of(&done).contains("hello"), "{}", text_of(&done));
    // A bot added later can't read what the group said before it joined; Beta still can.
    tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    let gamma = make_bot(&c, "Gamma").await;
    c.call("group.update", json!({ "chat_id": chat, "bot_ids": [alpha["id"], beta["id"], gamma["id"]] }))
        .await
        .unwrap();
    let done = say(&c, chat, r#"@Gamma [[show:chat_search {"query":"hello"}]]"#).await;
    assert!(text_of(&done).contains("I found no record"), "{}", text_of(&done));
    let done = say(&c, chat, r#"@Beta [[show:chat_search {"query":"hello"}]]"#).await;
    assert!(text_of(&done).contains("**hello**"), "{}", text_of(&done));
    h.stop().await;
}

#[tokio::test]
async fn the_journal_notes_closed_items_and_failed_routines() {
    let home = tempfile::tempdir().unwrap();
    let h = start(home.path()).await;
    let c = client(&h).await;
    let bot = make_bot(&c, "Deck").await;
    let chat = bot["chat_id"].as_str().unwrap();
    say(
        &c,
        chat,
        r#"[[do:item_add {"title":"Ship it"}]] [[do:item_set {"item":"Ship it","status":"done"}]]"#,
    )
    .await;
    let routine = c
        .call(
            "routine.create",
            json!({ "bot_id": bot["id"], "name": "Nightly", "prompt": "[[error:boom]]",
                "triggers": [{ "type": "cron", "expr": "0 3 * * *" }], "timezone": "UTC" }),
        )
        .await
        .unwrap();
    c.call("routine.run", json!({ "id": routine["id"] })).await.unwrap();
    let dir = mem_dir(home.path(), &bot).join("journal");
    let text = eventually(|| async {
        let f = std::fs::read_dir(&dir).ok()?.flatten().next()?.path();
        let t = std::fs::read_to_string(f).ok()?;
        t.contains("routine").then_some(t)
    })
    .await;
    assert!(text.contains("| item | done |  | Ship it"), "{text}");
    assert!(text.contains("| routine | failed |  | Nightly: "), "{text}");
    h.stop().await;
}

#[tokio::test]
async fn a_tidy_up_applies_a_checked_plan_and_keeps_what_it_took_out() {
    let home = tempfile::tempdir().unwrap();
    let h = start(home.path()).await;
    let c = client(&h).await;
    let bot = make_bot(&c, "Deck").await;
    let lines = ["- uses pnpm", "- uses pnpm for installs", "- b", "- c", "- d", "- e", "- f", "- old fact"];
    let text = format!("{}\n", lines.join("\n"));
    c.call("memory.write", json!({ "bot_id": bot["id"], "text": text })).await.unwrap();
    let id = |n: usize, l: &str| format!("L{n}#{}", bosund::memory::line_hash(l));
    let work = work_dir(home.path(), &bot);

    // A reply that is no plan at all is refused, and the nightly pass doesn't ask again until
    // memory changes.
    let deck = || h.daemon.db.bot(bot["id"].as_str().unwrap()).unwrap();
    assert!(h.daemon.memory_changed_since_tidy(&deck()));
    std::fs::write(work.join(".fake-tidy"), "Sure! Here is a tidier memory: ...").unwrap();
    assert!(c.call("memory.tidy", json!({ "bot_id": bot["id"] })).await.is_err());
    assert!(!h.daemon.memory_changed_since_tidy(&deck()));

    // A plan that names a line that is not there is refused, and nothing changes.
    std::fs::write(work.join(".fake-tidy"), r#"[{"op":"retire","ref":"L1#zzzz"}]"#).unwrap();
    assert!(c.call("memory.tidy", json!({ "bot_id": bot["id"] })).await.is_err());
    assert_eq!(memory(&c, &bot).await, text);

    let plan = json!([
        { "op": "merge", "refs": [id(1, lines[0]), id(2, lines[1])], "text": "uses pnpm for everything" },
        { "op": "retire", "ref": id(8, lines[7]) },
    ]);
    std::fs::write(work.join(".fake-tidy"), plan.to_string()).unwrap();
    let r = c.call("memory.tidy", json!({ "bot_id": bot["id"] })).await.unwrap();
    assert_eq!((r["merged"].as_u64(), r["retired"].as_u64()), (Some(1), Some(1)));
    let m = memory(&c, &bot).await;
    assert!(m.starts_with("- uses pnpm for everything\n- b\n") && !m.contains("old fact"), "{m}");
    let archive = std::fs::read_to_string(mem_dir(home.path(), &bot).join("archive.md")).unwrap();
    assert!(archive.contains("- old fact") && archive.contains("- uses pnpm for installs"), "{archive}");
    let hist = c.call("memory.history", json!({ "bot_id": bot["id"] })).await.unwrap();
    assert_eq!(hist[0]["source"], "tidy");
    // Nothing changed since: the nightly pass would skip it.
    assert!(!h.daemon.memory_changed_since_tidy(&h.daemon.db.bot(bot["id"].as_str().unwrap()).unwrap()));
    h.stop().await;
}

#[tokio::test]
async fn a_bot_moved_to_another_account_gets_a_catch_up() {
    let home = tempfile::tempdir().unwrap();
    let spare = tempfile::tempdir().unwrap();
    let h = start(home.path()).await;
    let c = client(&h).await;
    let bot = make_bot(&c, "Deck").await;
    let chat = bot["chat_id"].as_str().unwrap();
    say(&c, chat, "the deploy key lives in the vault").await;
    c.call("account.add", json!({ "name": "spare", "harness": "fake", "config_dir": spare.path() }))
        .await
        .unwrap();
    c.call("bot.update", json!({ "id": bot["id"], "account": "spare" })).await.unwrap();
    let done = say(&c, chat, "[[context]]").await;
    let text = text_of(&done);
    assert!(text.contains("another account or harness"), "{text}");
    assert!(text.contains("Owner: the deploy key lives in the vault"), "{text}");
    // Once: the new session has it now.
    let done = say(&c, chat, "[[context]]").await;
    assert!(!text_of(&done).contains("another account"), "{}", text_of(&done));
    h.stop().await;
}

#[tokio::test]
async fn the_ask_before_clearing_setting_is_kept_by_the_daemon() {
    let home = tempfile::tempdir().unwrap();
    let h = start(home.path()).await;
    let c = client(&h).await;
    assert_eq!(c.call("settings.get", json!({})).await.unwrap()["confirm_clear_chat"], true);
    c.call("settings.set", json!({ "confirm_clear_chat": false })).await.unwrap();
    assert_eq!(c.call("settings.get", json!({})).await.unwrap()["confirm_clear_chat"], false);
    h.stop().await;
}

/// A project agent's chat summaries and journal are its own (`.bosun/memory/<bot>/`), a project's
/// older shared folder moves in, and the journal stays out of git.
#[tokio::test]
async fn a_project_bot_keeps_its_summaries_in_its_own_folder() {
    let home = tempfile::tempdir().unwrap();
    let repo = home.path().join("repo");
    std::fs::create_dir_all(repo.join(".bosun/memory/chats")).unwrap();
    assert!(
        std::process::Command::new("git")
            .arg("-C")
            .arg(&repo)
            .args(["init", "-q"])
            .status()
            .unwrap()
            .success()
    );
    std::fs::write(repo.join(".bosun/memory/chats/2026-01-01-old-plans.md"), "Old plans\nDone.\n").unwrap();
    std::fs::write(repo.join(".bosun/.gitignore"), "worktrees/\nchats/\n").unwrap();
    let h = start(home.path()).await;
    let c = client(&h).await;
    let project =
        c.call("project.add", json!({ "path": repo, "name": "Harbor", "hello": false })).await.unwrap();
    let pm = project["bot"].clone();
    let other = make_bot(&c, "Deck").await;
    let bot = h.daemon.db.bot(pm["id"].as_str().unwrap()).unwrap();
    let own = h.daemon.memory_dir(&bot);
    assert!(own.parent().unwrap().ends_with(".bosun/memory") && own != own.parent().unwrap(), "{own:?}");
    // The old summary moved in and is in this agent's index, not another agent's.
    assert!(own.join("chats/2026-01-01-old-plans.md").is_file());
    assert!(!repo.join(".bosun/memory/chats").exists());
    let text = text_of(&say(&c, pm["chat_id"].as_str().unwrap(), "[[args]]").await);
    assert!(text.contains(": Old plans ("), "{text}");
    let text = text_of(&say(&c, other["chat_id"].as_str().unwrap(), "[[args]]").await);
    assert!(!text.contains("Old plans"), "{text}");
    // The journal is ignored by git.
    let ignore = std::fs::read_to_string(repo.join(".bosun/.gitignore")).unwrap();
    assert!(ignore.lines().any(|l| l == "memory/**/journal/"), "{ignore}");
    h.daemon.journal(&bot.id, "item", "done", "", "Ship it");
    let journal = std::fs::read_dir(own.join("journal")).unwrap().count();
    assert_eq!(journal, 1);
    let out = std::process::Command::new("git")
        .arg("-C")
        .arg(&repo)
        .args(["check-ignore", "-q"])
        .arg(own.join("journal"))
        .status()
        .unwrap();
    assert!(out.success(), "the journal is ignored");
    h.stop().await;
    // A repo that is gone at the next start is not made again.
    std::fs::remove_dir_all(&repo).unwrap();
    let h = start(home.path()).await;
    assert!(!repo.exists());
    h.stop().await;
}

/// The idle compaction goes by the last call's prompt, not the turn's summed usage: a turn of
/// many small calls adds up past the line without the session being big.
#[tokio::test]
async fn idle_compaction_goes_by_the_last_calls_context() {
    let home = tempfile::tempdir().unwrap();
    let h = start(home.path()).await;
    let c = client(&h).await;
    let bot = make_bot(&c, "Deck").await;
    let (chat, id) = (bot["chat_id"].as_str().unwrap(), bot["id"].as_str().unwrap());
    let summed = r#"[[usage:{"modelUsage":{"m":{"inputTokens":4000,"outputTokens":900,"cacheReadInputTokens":380000,"cacheCreationInputTokens":9000}}}]]"#;
    let calls = "[[call-context:18000]] ".repeat(20);
    say(&c, chat, &format!("{calls}{summed}")).await;
    assert!(!h.daemon.compact_waiting(chat, id), "a many-call turn with a small context");
    say(&c, chat, "[[call-context:20000]] [[call-context:160000]]").await;
    assert!(h.daemon.compact_waiting(chat, id), "the session is big now");
    // The agent's next turn calls it off.
    say(&c, chat, "[[call-context:1000]]").await;
    assert!(!h.daemon.compact_waiting(chat, id));
    // In a group each bot has its own: Beta talking doesn't call off Alpha's.
    let (alpha, beta) = (make_bot(&c, "Alpha").await, make_bot(&c, "Beta").await);
    let g = c
        .call("group.create", json!({ "name": "Launch", "bot_ids": [alpha["id"], beta["id"]] }))
        .await
        .unwrap();
    let g = g["id"].as_str().unwrap();
    say(&c, g, "@Alpha [[call-context:170000]]").await;
    say(&c, g, "@Beta [[call-context:170000]]").await;
    assert!(h.daemon.compact_waiting(g, alpha["id"].as_str().unwrap()));
    assert!(h.daemon.compact_waiting(g, beta["id"].as_str().unwrap()));
    h.stop().await;
}

/// A summary written by a clear elsewhere (here: a group) doesn't change the system prompt of a
/// session already running in another chat; the new entry comes as a note in the next turn.
#[tokio::test]
async fn a_new_chat_summary_keeps_other_sessions_prompts_stable() {
    let home = tempfile::tempdir().unwrap();
    let h = start(home.path()).await;
    let c = client(&h).await;
    let (deck, mate) = (make_bot(&c, "Deck").await, make_bot(&c, "Mate").await);
    let own = deck["chat_id"].as_str().unwrap();
    say(&c, own, "hello").await;
    let g =
        c.call("group.create", json!({ "name": "Crew", "bot_ids": [deck["id"], mate["id"]] })).await.unwrap();
    let g = g["id"].as_str().unwrap();
    say(&c, g, "@Deck ahoy").await;
    c.call("chat.clear", json!({ "chat_id": g })).await.unwrap();

    let text = text_of(&say(&c, own, "[[context]] [[args]]").await);
    let system = text.split("--append-system-prompt").nth(1).unwrap_or("");
    assert!(!system.contains("Earlier chats"), "the session's prompt is as it started: {system}");
    assert!(text.contains("+ (earlier chats) - "), "{text}");
    // Told once.
    let text = text_of(&say(&c, own, "[[context]]").await);
    assert!(!text.contains("earlier chats"), "{text}");
    h.stop().await;
}

/// A session from before the snapshot kept chats and skills is filled in once, on its next
/// turn, and keeps that: a summary written later doesn't reach its system prompt.
#[tokio::test]
async fn an_older_session_is_filled_in_once_and_stays_stable() {
    let home = tempfile::tempdir().unwrap();
    let h = start(home.path()).await;
    let c = client(&h).await;
    let (deck, mate) = (make_bot(&c, "Deck").await, make_bot(&c, "Mate").await);
    let own = deck["chat_id"].as_str().unwrap();
    say(&c, own, "hello").await;
    // As stored before the upgrade: only the memory.
    h.daemon
        .db
        .with(|c| c.execute("UPDATE sessions SET memory_seen = '{\"bot\":\"\"}', memory_told = NULL", []))
        .unwrap();
    say(&c, own, "again").await;
    let seen: String = h
        .daemon
        .db
        .with(|c| c.query_row("SELECT memory_seen FROM sessions WHERE chat_id = ?1", [own], |r| r.get(0)))
        .unwrap();
    assert!(seen.contains("\"chats\""), "filled in and kept: {seen}");

    let g =
        c.call("group.create", json!({ "name": "Crew", "bot_ids": [deck["id"], mate["id"]] })).await.unwrap();
    let g = g["id"].as_str().unwrap();
    say(&c, g, "@Deck ahoy").await;
    c.call("chat.clear", json!({ "chat_id": g })).await.unwrap();
    let text = text_of(&say(&c, own, "[[args]]").await);
    let system = text.split("--append-system-prompt").nth(1).unwrap_or("");
    assert!(!system.contains("Earlier chats"), "{system}");
    h.stop().await;
}
