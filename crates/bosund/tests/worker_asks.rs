//! What a worker needs from the owner shows in its agent's chat: a permission request is an
//! approval card, a question is a decision card, anything else is a note with the way to its
//! terminal. While one waits, the bot shows as needing the owner.

mod common;

use std::path::Path;
use std::process::Command;

use bosun_cli::Client;
use bosund::Handle;
use common::*;
use serde_json::{Value, json};

fn git(dir: &Path, args: &[&str]) {
    let out = Command::new("git").arg("-C").arg(dir).args(args).output().expect("git runs");
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
}

fn make_repo(dir: &Path) {
    git(dir, &["init", "-q", "-b", "main"]);
    std::fs::write(dir.join("README.md"), "# demo\n").unwrap();
    git(dir, &["add", "-A"]);
    git(
        dir,
        &["-c", "user.name=Test", "-c", "user.email=test@example.invalid", "commit", "-q", "-m", "first"],
    );
}

struct Rig {
    c: Client,
    bot: Value,
    chat: String,
}

impl Rig {
    async fn new(h: &Handle, repo: &Path) -> Rig {
        let c = client(h).await;
        let added =
            c.call("project.add", json!({ "path": repo, "name": "Deck", "hello": false })).await.unwrap();
        let bot = added["bot"].clone();
        c.call("bot.update", json!({ "id": bot["id"], "approval_mode": "ask" })).await.unwrap();
        let chat = bot["chat_id"].as_str().unwrap().to_string();
        Rig { c, bot, chat }
    }

    /// Start a worker called Rig with this task and wait until it runs.
    async fn worker(&self, task: &str) -> String {
        let ids = |all: Value| -> Vec<String> {
            all.as_array().unwrap().iter().map(|w| w["id"].as_str().unwrap().to_string()).collect()
        };
        let list = || self.c.call("worker.list", json!({ "bot_id": self.bot["id"] }));
        let before = ids(list().await.unwrap());
        let start = json!({ "name": "Rig", "task": task });
        say(&self.c, &self.chat, &format!("[[do:worker_start {start}]]")).await;
        eventually(|| async { ids(list().await.unwrap()).into_iter().find(|id| !before.contains(id)) }).await
    }

    async fn worker_now(&self, id: &str) -> Value {
        let all = self.c.call("worker.list", json!({ "bot_id": self.bot["id"] })).await.unwrap();
        all.as_array().unwrap().iter().find(|w| w["id"] == id).cloned().unwrap()
    }

    async fn worker_is(&self, id: &str, status: &str) -> Value {
        eventually(|| async { Some(self.worker_now(id).await).filter(|w| w["status"] == status) }).await
    }

    async fn bot_status(&self) -> String {
        let all = self.c.call("bot.list", Value::Null).await.unwrap();
        let me = all.as_array().unwrap().iter().find(|b| b["id"] == self.bot["id"]).unwrap();
        me["status"].as_str().unwrap().to_string()
    }

    async fn bot_is(&self, status: &str) {
        eventually(|| async { (self.bot_status().await == status).then_some(()) }).await
    }

    /// "Needs you" holds for this long, looked at many times.
    async fn stays_waiting(&self, ms: u64) {
        let until = std::time::Instant::now() + std::time::Duration::from_millis(ms);
        while std::time::Instant::now() < until {
            assert_eq!(self.bot_status().await, "waiting");
            tokio::time::sleep(std::time::Duration::from_millis(40)).await;
        }
    }

    async fn pending(&self) -> Vec<Value> {
        self.c.call("card.pending", Value::Null).await.unwrap().as_array().cloned().unwrap()
    }

    /// The one card that waits, once there is one.
    async fn card(&self) -> Value {
        eventually(|| async { self.pending().await.into_iter().next() }).await
    }

    async fn no_cards(&self) {
        eventually(|| async { self.pending().await.is_empty().then_some(()) }).await
    }

    async fn answer(&self, card: &Value, answer: &str) {
        self.c.call("card.answer", json!({ "card_id": card["card_id"], "answer": answer })).await.unwrap();
    }

    async fn screen_has(&self, id: &str, needle: &str) {
        eventually(|| async {
            let screen = self.c.call("worker.read", json!({ "id": id })).await.unwrap();
            screen.to_string().contains(needle).then_some(())
        })
        .await
    }

    async fn messages(&self) -> Vec<Value> {
        let all = self.c.call("chat.messages", json!({ "chat_id": self.chat })).await.unwrap();
        all.as_array().or(all["messages"].as_array()).cloned().unwrap()
    }

    /// A block of this type holding this card, wherever it is in the chat.
    async fn card_block(&self, card_id: &Value) -> Value {
        let all = self.messages().await;
        all.iter()
            .flat_map(|m| m["blocks"].as_array().cloned().unwrap_or_default())
            .find(|b| b["card_id"] == *card_id)
            .expect("the card's block is in the chat")
    }
}

#[tokio::test]
async fn a_workers_permission_request_is_a_card_the_owner_answers_in_the_chat() {
    let (home, repo) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let repo = repo.path().canonicalize().unwrap();
    make_repo(&repo);
    let h = start(home.path()).await;
    let rig = Rig::new(&h, &repo).await;
    let id = rig
        .worker("build [[permission:Bash cargo build --release]] [[permission:Bash rm -rf target]] [[sleep:60000]]")
        .await;

    // The request is a card in the manager's chat, in a message of its own after everything else.
    let card = rig.card().await;
    assert_eq!((card["kind"].as_str(), card["bot_id"].clone()), (Some("approval"), rig.bot["id"].clone()));
    assert_eq!(card["chat_id"].as_str(), Some(rig.chat.as_str()));
    assert_eq!(card["block"]["intent"], "Worker Rig wants to run a command");
    assert_eq!(card["block"]["preview"], "cargo build --release");
    // One request never becomes a rule: the card offers allow and deny, not "always".
    assert_eq!(card["block"]["tool"], "");
    let last = rig.messages().await.pop().unwrap();
    assert_eq!((last["id"].clone(), last["role"].as_str()), (card["message_id"].clone(), Some("bot")));
    assert_eq!(last["blocks"].as_array().unwrap().len(), 1, "{last}");

    // The worker waits and says for what; its bot needs the owner.
    let w = rig.worker_is(&id, "waiting").await;
    assert_eq!(w["status_line"], "Asks: wants to run a command");
    rig.bot_is("waiting").await;

    // Allow: the worker hears it and goes on to its next request, which gets its own card.
    rig.answer(&card, "allow").await;
    rig.screen_has(&id, "Permission Bash: allow").await;
    assert_eq!(rig.card_block(&card["card_id"]).await["decision"], "allow");
    let second =
        eventually(|| async { rig.pending().await.into_iter().find(|c| c["card_id"] != card["card_id"]) })
            .await;
    assert_eq!(second["block"]["preview"], "rm -rf target");

    // Deny: the worker is told who said no.
    rig.answer(&second, "deny").await;
    rig.screen_has(&id, "Permission Bash: deny (The owner denied this in Bosun.)").await;
    rig.no_cards().await;
    rig.worker_is(&id, "working").await;
    rig.bot_is("idle").await;
    assert_eq!(rig.c.call("approval.rules", json!({ "bot_id": rig.bot["id"] })).await.unwrap(), json!([]));
    h.stop().await;
}

#[tokio::test]
async fn a_request_answered_in_the_terminal_closes_its_card() {
    let (home, repo) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let repo = repo.path().canonicalize().unwrap();
    make_repo(&repo);
    let h = start(home.path()).await;
    let rig = Rig::new(&h, &repo).await;
    // The worker asks, then hangs up: the owner answered Claude Code's own dialog.
    let id = rig.worker("tidy [[permission-drop:Bash ls -la]] [[sleep:60000]]").await;
    let card = eventually(|| async {
        let all = rig.messages().await;
        all.iter()
            .flat_map(|m| m["blocks"].as_array().cloned().unwrap_or_default())
            .find(|b| b["type"] == "approval" && b["preview"] == "ls -la")
    })
    .await;
    rig.screen_has(&id, "Permission Bash: left to the terminal").await;
    eventually(|| async { (rig.card_block(&card["card_id"]).await["decision"] == "gone").then_some(()) })
        .await;
    rig.no_cards().await;
    rig.worker_is(&id, "working").await;
    rig.bot_is("idle").await;
    // A late answer is refused: the card is closed.
    let late = rig.c.call("card.answer", json!({ "card_id": card["card_id"], "answer": "allow" })).await;
    assert!(late.is_err(), "{late:?}");
    h.stop().await;
}

#[tokio::test]
async fn the_bots_lists_and_approval_mode_decide_before_a_card() {
    let (home, repo) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let repo = repo.path().canonicalize().unwrap();
    make_repo(&repo);
    let h = start(home.path()).await;
    let rig = Rig::new(&h, &repo).await;
    let rule = |tool: &str, rule: &str| json!({ "bot_id": rig.bot["id"], "tool": tool, "rule": rule });

    // On the block list: denied, no card. On the allow list: allowed, no card.
    rig.c.call("approval.rule.set", rule("WebFetch", "block")).await.unwrap();
    rig.c.call("approval.rule.set", rule("Read", "allow")).await.unwrap();
    let id = rig
        .worker(
            "look [[permission:WebFetch https://example.com]] [[permission:Read /etc/hosts]] [[sleep:60000]]",
        )
        .await;
    rig.screen_has(&id, "Permission WebFetch: deny (WebFetch is on this agent's block list.)").await;
    rig.screen_has(&id, "Permission Read: allow").await;
    assert!(rig.pending().await.is_empty());
    assert_eq!(rig.worker_now(&id).await["status"], "working");
    rig.c.call("worker.stop", json!({ "id": id })).await.unwrap();

    // A worker's card makes no rule, whatever is answered: the next request asks again.
    let id =
        rig.worker("build [[permission:Bash make]] [[permission:mcp__x__send hello]] [[sleep:60000]]").await;
    let card = rig.card().await;
    rig.answer(&card, "always").await;
    rig.screen_has(&id, "Permission Bash: allow").await;
    let next =
        eventually(|| async { rig.pending().await.into_iter().find(|c| c["card_id"] != card["card_id"]) })
            .await;
    assert_eq!(next["block"]["intent"], "Worker Rig wants to use mcp__x__send");
    assert_eq!(next["block"]["tool"], "");
    rig.answer(&next, "never").await;
    rig.screen_has(&id, "Permission mcp__x__send: deny").await;
    let rules = rig.c.call("approval.rules", json!({ "bot_id": rig.bot["id"] })).await.unwrap();
    assert!(!rules.to_string().contains("Bash") && !rules.to_string().contains("mcp__x__send"), "{rules}");
    rig.c.call("worker.stop", json!({ "id": id })).await.unwrap();

    // "Never ask" on the bot: its workers are not asked either.
    rig.c.call("bot.update", json!({ "id": rig.bot["id"], "approval_mode": "never" })).await.unwrap();
    let id = rig.worker("free [[permission:Edit /tmp/outside.txt]] [[sleep:60000]]").await;
    rig.screen_has(&id, "Permission Edit: allow").await;
    assert!(rig.pending().await.is_empty());
    h.stop().await;
}

#[tokio::test]
async fn a_workers_question_is_a_decision_card_and_the_answer_goes_to_the_worker() {
    let (home, repo) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let repo = repo.path().canonicalize().unwrap();
    make_repo(&repo);
    let h = start(home.path()).await;
    let rig = Rig::new(&h, &repo).await;
    let id = rig.worker("pick [[ask:Tea or coffee?|Tea|Coffee]] [[sleep:60000]]").await;
    let card = rig.card().await;
    assert_eq!(card["kind"], "decision");
    assert_eq!(
        card["block"]["question"],
        "Worker Rig asks: Tea or coffee?\nTea: Pick Tea\nCoffee: Pick Coffee"
    );
    assert_eq!(card["block"]["options"], json!(["Tea", "Coffee"]));
    rig.bot_is("waiting").await;
    // Only the options count.
    assert!(
        rig.c.call("card.answer", json!({ "card_id": card["card_id"], "answer": "Milk" })).await.is_err()
    );

    rig.answer(&card, "Coffee").await;
    rig.screen_has(&id, "Answer: Coffee").await;
    rig.worker_is(&id, "working").await;
    rig.bot_is("idle").await;
    // The answer went to the worker: the bot got no turn out of it.
    let last = rig.messages().await.pop().unwrap();
    assert_eq!(last["id"], card["message_id"]);
    h.stop().await;
}

#[tokio::test]
async fn a_wait_with_no_card_is_a_note_in_the_chat_with_the_way_to_the_terminal() {
    let (home, repo) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let repo = repo.path().canonicalize().unwrap();
    make_repo(&repo);
    let h = start(home.path()).await;
    let rig = Rig::new(&h, &repo).await;
    let notes = |all: &[Value]| -> Vec<Value> {
        all.iter().filter(|m| m.to_string().contains("is waiting for you in its terminal")).cloned().collect()
    };
    // The idle notice (a minute after a finished turn) is not a wait: nothing is said.
    let id = rig.worker("rest [[notice:idle_prompt Claude is waiting for your input]] [[write:seen.txt x]] [[sleep:60000]]").await;
    rig.screen_has(&id, "Wrote seen.txt").await;
    assert_eq!(rig.worker_now(&id).await["status"], "working");
    assert!(notes(&rig.messages().await).is_empty());
    rig.bot_is("idle").await;
    rig.c.call("worker.stop", json!({ "id": id })).await.unwrap();

    // The permission notice is a wait, and is said once.
    let id = rig
        .worker(
            "wait [[notice:permission_prompt Claude needs your permission]] \
             [[notice:permission_prompt Claude needs your permission]] [[sleep:1500]]",
        )
        .await;
    let w = rig.worker_is(&id, "waiting").await;
    assert_eq!(w["status_line"], "Claude needs your permission");
    rig.bot_is("waiting").await;
    let said = notes(&rig.messages().await);
    assert_eq!(said.len(), 1, "{said:?}");
    assert_eq!(text_of(&said[0]), "Worker Rig is waiting for you in its terminal.");
    let shown = block(&said[0], "worker").unwrap();
    assert_eq!((shown["worker_id"].as_str(), shown["status"].as_str()), (Some(id.as_str()), Some("waiting")));
    assert!(rig.pending().await.is_empty(), "a note is not a card");

    // A tool ran (the dialog was answered in the terminal): the wait is over.
    let moving = rig
        .worker("go [[notice:permission_prompt Claude needs your permission]] [[sleep:300]] [[moved]] [[write:on.txt x]] [[sleep:60000]]")
        .await;
    rig.screen_has(&moving, "Wrote on.txt").await;
    rig.worker_is(&moving, "working").await;
    rig.c.call("worker.stop", json!({ "id": moving })).await.unwrap();

    // The worker moves on: the note's worker card follows, and the bot stops waiting.
    rig.worker_is(&id, "done").await;
    eventually(|| async {
        let said = notes(&rig.messages().await);
        (block(&said[0], "worker").unwrap()["status"] == "done").then_some(())
    })
    .await;
    wait_done(&rig.c, &rig.chat).await;
    rig.bot_is("idle").await;
    h.stop().await;
}

#[tokio::test]
async fn cards_of_a_worker_that_ended_close() {
    let (home, repo) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let repo = repo.path().canonicalize().unwrap();
    make_repo(&repo);
    let h = start(home.path()).await;
    let rig = Rig::new(&h, &repo).await;

    // Stopped by the owner.
    let id = rig.worker("one [[permission:Bash make]] [[sleep:60000]]").await;
    let card = rig.card().await;
    rig.c.call("worker.stop", json!({ "id": id })).await.unwrap();
    rig.no_cards().await;
    assert_eq!(rig.card_block(&card["card_id"]).await["decision"], "gone");
    rig.bot_is("idle").await;

    // The daemon restarted: its workers are gone, and so is what they asked.
    let id = rig.worker("two [[permission:Bash make test]] [[sleep:60000]]").await;
    let card = eventually(|| async {
        rig.pending().await.into_iter().find(|c| c["block"]["preview"] == "make test")
    })
    .await;
    rig.worker_is(&id, "waiting").await;
    let (bot, chat) = (rig.bot.clone(), rig.chat.clone());
    drop(rig);
    h.stop().await;
    let h = start(home.path()).await;
    let rig = Rig { c: client(&h).await, bot, chat };
    assert!(rig.pending().await.is_empty());
    assert_eq!(rig.card_block(&card["card_id"]).await["decision"], "gone");
    assert_eq!(rig.bot_status().await, "idle");
    h.stop().await;
}

#[tokio::test]
async fn a_worker_is_judged_by_the_turn_that_started_it() {
    let (home, repo) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let repo = repo.path().canonicalize().unwrap();
    make_repo(&repo);
    let h = start(home.path()).await;
    let rig = Rig::new(&h, &repo).await;
    // The bot never asks, but this routine does (its input is not the owner's): a worker the
    // routine's run starts asks too, and its card runs out like any card nobody is there for.
    rig.c.call("bot.update", json!({ "id": rig.bot["id"], "approval_mode": "never" })).await.unwrap();
    let start = json!({ "name": "Rig", "task": "night [[permission:Bash make deploy]] [[sleep:60000]]" });
    let routine = rig
        .c
        .call(
            "routine.create",
            json!({ "bot_id": rig.bot["id"], "name": "Nightly", "prompt": format!("[[do:worker_start {start}]]"),
                "triggers": [{ "type": "cron", "expr": "0 3 * * *" }], "timezone": "UTC", "approval_mode": "ask" }),
        )
        .await
        .unwrap();
    rig.c.call("routine.run", json!({ "id": routine["id"] })).await.unwrap();
    let card = rig.card().await;
    assert_eq!(card["block"]["preview"], "make deploy");
    assert!(card["expires_at"].as_i64().is_some(), "{card}");
    assert_eq!(card["block"]["expires_at"], card["expires_at"]);

    // A worker the owner starts by hand under the same bot is not asked.
    for w in rig.c.call("worker.list", json!({ "bot_id": rig.bot["id"] })).await.unwrap().as_array().unwrap()
    {
        rig.c.call("worker.stop", json!({ "id": w["id"] })).await.unwrap();
    }
    rig.no_cards().await;
    let id = rig.worker("day [[permission:Bash make deploy]] [[sleep:60000]]").await;
    rig.screen_has(&id, "Permission Bash: allow").await;
    assert!(rig.pending().await.is_empty());
    h.stop().await;
}

#[tokio::test]
async fn a_manager_in_the_middle_of_a_turn_still_shows_it_needs_the_owner() {
    let (home, repo) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let repo = repo.path().canonicalize().unwrap();
    make_repo(&repo);
    let h = start(home.path()).await;
    let rig = Rig::new(&h, &repo).await;
    // The manager starts a worker and goes on with its turn: more text, another tool call.
    let start = json!({ "name": "Rig", "task": "ship [[permission:Bash make deploy]] [[sleep:60000]]" });
    let step = "[[sleep:300]] [[show:worker_list {}]] ";
    let turn = format!("[[do:worker_start {start}]] {}[[sleep:2500]]", step.repeat(4));
    rig.c.call("chat.subscribe", json!({ "chat_id": rig.chat })).await.unwrap();
    rig.c.call("chat.send", json!({ "chat_id": rig.chat, "text": turn })).await.unwrap();
    let card = rig.card().await;
    rig.bot_is("waiting").await;
    // Its own turn going on (the four tool calls) does not take "needs you" away.
    rig.stays_waiting(1300).await;
    // Answered while the turn still runs: back to work, and to rest when the turn ends.
    rig.answer(&card, "allow").await;
    rig.bot_is("working").await;
    wait_done(&rig.c, &rig.chat).await;
    rig.bot_is("idle").await;
    h.stop().await;
}

#[tokio::test]
async fn a_daemon_that_listens_on_one_address_is_reached_there_by_its_workers() {
    let (home, repo) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let repo = repo.path().canonicalize().unwrap();
    make_repo(&repo);
    // Not 127.0.0.1: what the hooks and the agent's tools are told must follow the address.
    let h = start_with(home.path(), |c| c.bind = std::net::Ipv6Addr::LOCALHOST.into()).await;
    let rig = Rig::new(&h, &repo).await;
    rig.worker("ship [[permission:Bash make deploy]] [[sleep:60000]]").await;
    let card = rig.card().await;
    assert_eq!(card["block"]["preview"], "make deploy");
    h.stop().await;
}

#[tokio::test]
async fn a_new_turn_of_the_manager_does_not_hide_a_workers_card() {
    let (home, repo) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let repo = repo.path().canonicalize().unwrap();
    make_repo(&repo);
    let h = start(home.path()).await;
    let rig = Rig::new(&h, &repo).await;
    rig.worker("ship [[permission:Bash make deploy]] [[sleep:60000]]").await;
    let card = rig.card().await;
    rig.bot_is("waiting").await;
    // The owner writes to the manager instead of answering: the card still waits, and it shows.
    rig.c
        .call("chat.send", json!({ "chat_id": rig.chat, "text": "[[sleep:1200]] [[show:worker_list {}]]" }))
        .await
        .unwrap();
    rig.stays_waiting(900).await;
    wait_done(&rig.c, &rig.chat).await;
    rig.stays_waiting(200).await;
    rig.answer(&card, "deny").await;
    rig.bot_is("idle").await;
    h.stop().await;
}
