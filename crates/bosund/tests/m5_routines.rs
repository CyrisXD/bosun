//! M5 checks with a fake clock: a cron routine fires once per period and survives a restart; a
//! webhook with a bad signature is rejected; a filtered-out event never starts a harness; a GitHub
//! trigger fires from recorded `gh` JSON.

mod common;

use std::path::Path;
use std::sync::Arc;

use bosun_cli::Client;
use bosund::routines::sign;
use bosund::{FakeClock, Handle};
use common::*;
use serde_json::{Value, json};

const T0: i64 = 1_796_947_200_000; // 2026-12-11 00:00 UTC
const MIN: i64 = 60_000;
const HOUR: i64 = 60 * MIN;

/// A daemon whose time and scheduler the test drives by hand.
async fn start_manual(home: &Path, clock: &Arc<FakeClock>, gh: Option<&Path>) -> Handle {
    let clock = clock.clone();
    let gh = gh.map(Path::to_path_buf);
    start_with(home, move |c| {
        c.clock = clock;
        c.background = false;
        if let Some(gh) = gh {
            c.gh_bin = gh;
        }
    })
    .await
}

async fn runs(c: &Client, routine: &Value) -> Vec<Value> {
    c.call("run.list", json!({ "routine_id": routine["id"] })).await.unwrap().as_array().cloned().unwrap()
}

/// Wait until no run of the routine is still running, then return them (newest first).
async fn settled(c: &Client, routine: &Value) -> Vec<Value> {
    eventually(|| async {
        let all = runs(c, routine).await;
        all.iter().all(|r| r["status"] != "running").then_some(all)
    })
    .await
}

async fn messages(c: &Client, chat: &str) -> Vec<Value> {
    c.call("chat.messages", json!({ "chat_id": chat })).await.unwrap().as_array().cloned().unwrap()
}

#[tokio::test]
async fn a_cron_routine_fires_once_per_period_and_survives_a_restart() {
    let home = tempfile::tempdir().unwrap();
    let clock = FakeClock::new(T0);
    let h = start_manual(home.path(), &clock, None).await;
    let c = client(&h).await;
    let bot = make_bot(&c, "Clockwork").await;
    let chat = bot["chat_id"].as_str().unwrap().to_string();
    let routine = c
        .call(
            "routine.create",
            json!({ "bot_id": bot["id"], "name": "Hourly", "prompt": "check the builds",
                "triggers": [{ "type": "cron", "expr": "0 * * * *" }], "timezone": "UTC" }),
        )
        .await
        .unwrap();
    assert_eq!(routine["next_run_at"], T0 + HOUR);

    // Not yet due: nothing happens, however often the scheduler looks.
    assert_eq!(h.daemon.scheduler_tick().await, 0);
    clock.set(T0 + 59 * MIN);
    assert_eq!(h.daemon.scheduler_tick().await, 0);

    // Due: it fires once for the period.
    clock.set(T0 + HOUR + 1000);
    assert_eq!(h.daemon.scheduler_tick().await, 1);
    assert_eq!(h.daemon.scheduler_tick().await, 0);
    let done = settled(&c, &routine).await;
    assert_eq!(done.len(), 1);
    assert_eq!((done[0]["status"].as_str(), done[0]["trigger"].as_str()), (Some("done"), Some("cron")));
    assert!(done[0]["summary"].as_str().unwrap().contains("[routine: Hourly] check the builds"));
    // The chat shows what started the turn, then the agent's reply.
    let msgs = messages(&c, &chat).await;
    assert_eq!(block(&msgs[0], "routine_event").unwrap()["name"], "Hourly");
    assert!(text_of(&msgs[1]).contains("check the builds"));
    let listed = c.call("routine.list", json!({ "bot_id": bot["id"] })).await.unwrap();
    assert_eq!(listed[0]["next_run_at"], T0 + 2 * HOUR);

    // The daemon is down when the next run is due. It starts again a minute late: the run happens once.
    drop(c);
    h.stop().await;
    clock.set(T0 + 2 * HOUR + MIN);
    let h = start_manual(home.path(), &clock, None).await;
    let c = client(&h).await;
    assert_eq!(h.daemon.scheduler_tick().await, 1);
    assert_eq!(h.daemon.scheduler_tick().await, 0);
    assert_eq!(settled(&c, &routine).await.len(), 2);

    // Down for five hours: the missed runs are not replayed, the next one is scheduled.
    drop(c);
    h.stop().await;
    clock.set(T0 + 7 * HOUR + 30 * MIN);
    let h = start_manual(home.path(), &clock, None).await;
    let c = client(&h).await;
    assert_eq!(h.daemon.scheduler_tick().await, 0);
    let all = runs(&c, &routine).await;
    assert_eq!(all.len(), 3);
    assert_eq!(all[0]["status"], "skipped");
    assert!(all[0]["summary"].as_str().unwrap().starts_with("Missed"));
    let listed = c.call("routine.list", json!({ "bot_id": bot["id"] })).await.unwrap();
    assert_eq!(listed[0]["next_run_at"], T0 + 8 * HOUR);

    // Paused routines do not fire.
    c.call("routine.update", json!({ "id": routine["id"], "active": false })).await.unwrap();
    clock.set(T0 + 8 * HOUR + 1000);
    assert_eq!(h.daemon.scheduler_tick().await, 0);
    h.stop().await;
}

#[tokio::test]
async fn webhooks_need_a_good_signature_and_filters_run_before_any_model() {
    let home = tempfile::tempdir().unwrap();
    let h = start(home.path()).await;
    let c = client(&h).await;
    let bot = make_bot(&c, "Hooked").await;
    let chat = bot["chat_id"].as_str().unwrap().to_string();
    let routine = c
        .call(
            "routine.create",
            json!({ "bot_id": bot["id"], "name": "Deploys", "prompt": "say what was deployed",
                "triggers": [{ "type": "webhook", "secret": "" }], "filters": ["deploy"], "remember_items": true }),
        )
        .await
        .unwrap();
    let secret = routine["triggers"][0]["secret"].as_str().unwrap().to_string();
    assert!(secret.len() >= 32, "a signing secret is generated");
    let url = format!("http://{}/hooks/{}", h.addr, routine["id"].as_str().unwrap());
    let http = reqwest::Client::new();
    let post = |body: &'static str, signature: String| {
        let (http, url) = (http.clone(), url.clone());
        async move {
            let res = http.post(&url).header("x-bosun-signature", signature).body(body).send().await.unwrap();
            (
                res.status().as_u16(),
                res.json::<Value>().await.unwrap()["status"].as_str().unwrap().to_string(),
            )
        }
    };

    // A wrong or missing signature is rejected and leaves no trace.
    assert_eq!(post("deploy finished", sign("not-the-secret", b"deploy finished")).await.0, 401);
    assert_eq!(post("deploy finished", "sha256=00".into()).await.0, 401);
    assert_eq!(http.post(&url).body("deploy finished").send().await.unwrap().status(), 401);
    assert!(runs(&c, &routine).await.is_empty());

    // Signed, but no filter keyword: recorded as skipped. No turn starts, so no harness runs.
    assert_eq!(post("build finished", sign(&secret, b"build finished")).await, (202, "skipped".into()));
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    assert!(messages(&c, &chat).await.is_empty());
    assert_eq!(bosund::lock(&h.daemon.turns.live).len(), 0);

    // Signed and matching: the bot gets the event.
    assert_eq!(post("deploy finished", sign(&secret, b"deploy finished")).await, (202, "running".into()));
    let done = settled(&c, &routine).await;
    assert_eq!(done[0]["status"], "done");
    assert!(done[0]["summary"].as_str().unwrap().contains("deploy finished"));
    // GitHub's header name works too, and "remember items" drops a repeat.
    let again = http
        .post(&url)
        .header("x-hub-signature-256", sign(&secret, b"deploy finished"))
        .body("deploy finished")
        .send()
        .await
        .unwrap();
    assert_eq!(again.json::<Value>().await.unwrap()["status"], "skipped");
    assert_eq!(messages(&c, &chat).await.iter().filter(|m| m["role"] == "bot").count(), 1);
    h.stop().await;
}

#[tokio::test]
async fn github_events_fire_from_recorded_gh_output() {
    let home = tempfile::tempdir().unwrap();
    let dir = home.path().join("gh");
    std::fs::create_dir_all(&dir).unwrap();
    let gh = dir.join("gh");
    std::fs::write(&gh, format!("#!/bin/sh\ncat \"{}/$1.json\"\n", dir.display())).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&gh, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let write =
        |name: &str, v: Value| std::fs::write(dir.join(format!("{name}.json")), v.to_string()).unwrap();
    let pr = |n: u32, title: &str, state: &str| json!({ "number": n, "title": title, "state": state, "url": format!("https://github.com/example/app/pull/{n}") });
    let ci = |id: u32, conclusion: &str| json!({ "databaseId": id, "displayTitle": "Fix login", "name": "CI", "status": "completed", "conclusion": conclusion, "headBranch": "main", "url": "https://github.com/example/app/actions/runs/1" });
    write("pr", json!([pr(7, "Add hello file", "OPEN")]));
    write("run", json!([ci(100, "success")]));

    let clock = FakeClock::new(T0);
    let h = start_manual(home.path(), &clock, Some(&gh)).await;
    let c = client(&h).await;
    let bot = make_bot(&c, "Watcher").await;
    let routine = c
        .call(
            "routine.create",
            json!({ "bot_id": bot["id"], "name": "Repo events", "prompt": "tell me what changed",
                "triggers": [{ "type": "github", "repo": "example/app", "events": ["pr_merged", "ci_failed"] }] }),
        )
        .await
        .unwrap();

    // The first poll only records what is already there.
    assert_eq!(h.daemon.scheduler_tick().await, 0);
    assert!(runs(&c, &routine).await.is_empty());

    // A PR merges, another opens (not asked for), CI fails.
    write("pr", json!([pr(7, "Add hello file", "MERGED"), pr(8, "Tidy docs", "OPEN")]));
    write("run", json!([ci(100, "success"), ci(101, "failure"), ci(102, "success")]));
    // Polls are a minute apart.
    clock.advance(10_000);
    assert_eq!(h.daemon.scheduler_tick().await, 0);
    clock.advance(MIN);
    assert_eq!(h.daemon.scheduler_tick().await, 2);
    let done = settled(&c, &routine).await;
    let mut triggers: Vec<&str> = done.iter().map(|r| r["trigger"].as_str().unwrap()).collect();
    triggers.sort();
    assert_eq!(triggers, ["github:ci_failed", "github:pr_merged"]);
    let merged = done.iter().find(|r| r["trigger"] == "github:pr_merged").unwrap();
    assert!(merged["summary"].as_str().unwrap().contains("PR #7 merged: Add hello file"));

    // Nothing new: nothing fires.
    clock.advance(2 * MIN);
    assert_eq!(h.daemon.scheduler_tick().await, 0);
    h.stop().await;
}

#[tokio::test]
async fn one_off_watch_test_runs_and_bot_made_routines() {
    let home = tempfile::tempdir().unwrap();
    let clock = FakeClock::new(T0);
    let h = start_manual(home.path(), &clock, None).await;
    let c = client(&h).await;
    let bot = make_bot(&c, "Tasks").await;
    let chat = bot["chat_id"].as_str().unwrap().to_string();
    let watched = home.path().join("status.txt");
    std::fs::write(&watched, "all green\n").unwrap();

    // A one-off time fires once and then has no next run.
    let once = c
        .call(
            "routine.create",
            json!({ "bot_id": bot["id"], "name": "Reminder", "prompt": "remind me", "in_chat": false,
            "triggers": [{ "type": "at", "at": T0 + 5 * MIN }] }),
        )
        .await
        .unwrap();
    clock.set(T0 + 5 * MIN);
    assert_eq!(h.daemon.scheduler_tick().await, 1);
    let done = settled(&c, &once).await;
    assert_eq!((done[0]["trigger"].as_str(), done[0]["status"].as_str()), (Some("at"), Some("done")));
    // Its result went to the run report, not the chat.
    assert!(done[0]["summary"].as_str().unwrap().contains("remind me"));
    assert!(messages(&c, &chat).await.is_empty());
    clock.advance(HOUR);
    assert_eq!(h.daemon.scheduler_tick().await, 0);
    assert_eq!(c.call("routine.list", json!({})).await.unwrap()[0]["next_run_at"], Value::Null);

    // A watched file: the first look is the baseline, a change fires.
    let watch = c
        .call("routine.create", json!({ "bot_id": bot["id"], "name": "Status file", "prompt": "the status changed", "in_chat": false,
            "triggers": [{ "type": "watch", "command": null, "file": watched, "every_secs": 30 }] }))
        .await
        .unwrap();
    assert_eq!(h.daemon.scheduler_tick().await, 0);
    std::fs::write(&watched, "build is red\n").unwrap();
    clock.advance(10_000);
    assert_eq!(h.daemon.scheduler_tick().await, 0, "not looked at again before 30 s");
    clock.advance(30_000);
    assert_eq!(h.daemon.scheduler_tick().await, 1);
    assert!(settled(&c, &watch).await[0]["summary"].as_str().unwrap().contains("build is red"));

    // A test run and "run now".
    let test = c.call("routine.run", json!({ "id": watch["id"], "test": true })).await.unwrap();
    assert_eq!((test["test"].as_bool(), test["trigger"].as_str()), (Some(true), Some("test")));
    c.call("routine.run", json!({ "id": watch["id"] })).await.unwrap();
    assert_eq!(settled(&c, &watch).await.len(), 3);
    assert!(messages(&c, &chat).await.is_empty());

    // Bad input is refused with a reason.
    let bad = c
        .call("routine.create", json!({ "bot_id": bot["id"], "name": "x", "prompt": "y", "triggers": [{ "type": "cron", "expr": "every day" }] }))
        .await
        .unwrap_err();
    assert!(bad.message.contains("bad cron expression"), "{}", bad.message);

    // A bot can make its own routine.
    let make = json!({ "name": "Morning", "prompt": "post the plan", "triggers": [{ "type": "cron", "expr": "0 9 * * 1-5" }] });
    let reply = say(&c, &chat, &format!("[[show:routine_create {make}]] [[show:routine_list {{}}]]")).await;
    assert!(text_of(&reply).contains("Created routine Morning"), "{}", text_of(&reply));
    assert!(text_of(&reply).contains("Morning [cron]"), "{}", text_of(&reply));

    // A project can be added with its manager's standard routines; GitHub ones wait for a GitHub remote.
    let repo = tempfile::tempdir().unwrap();
    let added = c
        .call(
            "project.add",
            json!({ "path": repo.path(), "name": "PM", "init_git": true, "routines": true, "hello": false }),
        )
        .await
        .unwrap();
    let pm = &added["bot"];
    assert!(pm["instructions"].as_str().unwrap().contains("project manager"));
    let defaults = c.call("routine.list", json!({ "bot_id": pm["id"] })).await.unwrap();
    let names: Vec<(&str, bool)> = defaults
        .as_array()
        .unwrap()
        .iter()
        .map(|r| (r["name"].as_str().unwrap(), r["active"].as_bool().unwrap()))
        .collect();
    assert_eq!(
        names,
        [("Issue opened", false), ("PR merged", false), ("CI failed", false), ("Weekly digest", true)]
    );
    h.stop().await;
}
