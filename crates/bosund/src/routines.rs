//! Routines: a prompt plus triggers. Time triggers (cron, one-off, deadline), webhooks, GitHub
//! events read by polling `gh`, and watching a command or file. Filters and de-duplication run
//! before any model is called.

use std::str::FromStr;
use std::sync::Arc;

use axum::Router;
use axum::extract::{Path as UrlPath, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::post;
use bosun_proto::{Block, ChatKind, Role, Routine, RoutineCreate, Run, Trigger};
use chrono::TimeZone;
use hmac::{Hmac, KeyInit, Mac};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::Daemon;
use crate::db::new_id;
use crate::error::{RpcErr, RpcResult};
use crate::turns::TurnSpec;

/// A time trigger that is later than this is not run; the next one is scheduled instead.
pub const GRACE_MS: i64 = 10 * 60 * 1000;
const GH_POLL_MS: i64 = 60 * 1000;
const SEEN_CAP: usize = 500;
pub const GITHUB_EVENTS: &[&str] = &["pr_opened", "pr_merged", "ci_passed", "ci_failed", "issue_opened"];

pub fn routes() -> Router<Arc<Daemon>> {
    Router::new().route("/hooks/{id}", post(webhook))
}

/// Something that may start a routine.
#[derive(Debug, Clone)]
pub struct Event {
    /// "cron", "at", "deadline", "webhook", "github:pr_opened", "watch", "manual" or "test".
    pub trigger: String,
    /// What happened, for filters and for the bot. Empty for time triggers.
    pub text: String,
    /// Identity of the event, for "remember items".
    pub key: Option<String>,
}

impl Event {
    pub fn time(trigger: &str) -> Self {
        Self { trigger: trigger.into(), text: String::new(), key: None }
    }
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

/// `sha256=<hex>` signature of a webhook body.
pub fn sign(secret: &str, body: &[u8]) -> String {
    let mut mac = Hmac::<Sha256>::new_from_slice(secret.as_bytes()).expect("any key length works");
    mac.update(body);
    format!("sha256={}", hex::encode(mac.finalize().into_bytes()))
}

fn signature_ok(secret: &str, body: &[u8], header: &str) -> bool {
    let Some(given) = header.trim().strip_prefix("sha256=").and_then(|h| hex::decode(h).ok()) else {
        return false;
    };
    let mut mac = Hmac::<Sha256>::new_from_slice(secret.as_bytes()).expect("any key length works");
    mac.update(body);
    mac.verify_slice(&given).is_ok()
}

/// This machine's IANA timezone, from where `/etc/localtime` points.
pub fn host_timezone() -> String {
    std::env::var("TZ")
        .ok()
        .filter(|tz| chrono_tz::Tz::from_str(tz).is_ok())
        .or_else(|| {
            let link = std::fs::read_link("/etc/localtime").ok()?;
            let path = link.to_string_lossy();
            let name = path.split("zoneinfo/").nth(1)?;
            chrono_tz::Tz::from_str(name).ok().map(|_| name.to_string())
        })
        .unwrap_or_else(|| "UTC".into())
}

/// The next time a cron expression matches after `after_ms`, in a timezone.
pub fn cron_next(expr: &str, timezone: &str, after_ms: i64) -> Result<i64, String> {
    let tz = chrono_tz::Tz::from_str(timezone).map_err(|_| format!("unknown timezone {timezone}"))?;
    let cron = croner::Cron::from_str(expr).map_err(|e| format!("bad cron expression `{expr}`: {e}"))?;
    let after = tz.timestamp_millis_opt(after_ms).single().ok_or("time out of range")?;
    cron.find_next_occurrence(&after, false).map(|t| t.timestamp_millis()).map_err(|e| e.to_string())
}

fn fired(state: &Value, at: i64) -> bool {
    state["fired"].as_array().is_some_and(|a| a.iter().any(|v| v.as_i64() == Some(at)))
}

/// When a routine's time triggers next fire after `after`.
pub fn next_run(r: &Routine, state: &Value, after: i64) -> Option<i64> {
    r.triggers
        .iter()
        .filter_map(|t| match t {
            Trigger::Cron { expr } => cron_next(expr, &r.timezone, after).ok(),
            Trigger::At { at } | Trigger::Deadline { at } => (!fired(state, *at)).then_some(*at),
            _ => None,
        })
        .min()
}

fn validate(triggers: &mut [Trigger], timezone: &str) -> RpcResult<()> {
    chrono_tz::Tz::from_str(timezone).map_err(|_| RpcErr::invalid(format!("unknown timezone {timezone}")))?;
    for t in triggers {
        match t {
            Trigger::Cron { expr } => {
                cron_next(expr, timezone, 0).map_err(RpcErr::invalid)?;
            }
            // A webhook always has a signing secret.
            Trigger::Webhook { secret } if secret.trim().is_empty() => {
                *secret = format!("{}", uuid::Uuid::new_v4().simple());
            }
            Trigger::Github { events, .. } => {
                if let Some(bad) = events.iter().find(|e| !GITHUB_EVENTS.contains(&e.as_str())) {
                    return Err(RpcErr::invalid(format!(
                        "unknown GitHub event {bad}; use one of {GITHUB_EVENTS:?}"
                    )));
                }
            }
            Trigger::Watch { command, file, every_secs } => {
                if command.as_deref().unwrap_or("").is_empty() && file.as_deref().unwrap_or("").is_empty() {
                    return Err(RpcErr::invalid("a watch trigger needs a command or a file"));
                }
                *every_secs = (*every_secs).max(5);
            }
            _ => {}
        }
    }
    Ok(())
}

impl Daemon {
    pub fn create_routine(&self, mut p: RoutineCreate) -> RpcResult<Routine> {
        self.db.bot(&p.bot_id)?;
        if p.name.trim().is_empty() || p.prompt.trim().is_empty() {
            return Err(RpcErr::invalid("a routine needs a name and a prompt"));
        }
        let timezone = p.timezone.filter(|t| !t.is_empty()).unwrap_or_else(host_timezone);
        validate(&mut p.triggers, &timezone)?;
        let now = self.now();
        let mut r = Routine {
            id: new_id("rtn"),
            bot_id: p.bot_id,
            name: p.name.trim().into(),
            prompt: p.prompt.trim().into(),
            triggers: p.triggers,
            filters: p.filters.into_iter().filter(|f| !f.trim().is_empty()).collect(),
            active: p.active.unwrap_or(true),
            timezone,
            in_chat: p.in_chat.unwrap_or(true),
            remember_items: p.remember_items.unwrap_or(false),
            approval_mode: p.approval_mode,
            next_run_at: None,
            last_run_at: None,
            created_at: now,
        };
        r.next_run_at = next_run(&r, &json!({}), now);
        self.db.insert_routine(&r)?;
        self.hub.changed("routines");
        Ok(r)
    }

    /// Change a routine. `patch` holds only the fields to change.
    pub fn update_routine(&self, id: &str, patch: &Value) -> RpcResult<Routine> {
        let mut r = self.db.routine(id)?;
        let text = |k: &str| patch.get(k).and_then(Value::as_str).map(str::to_string);
        let flag = |k: &str| patch.get(k).and_then(Value::as_bool);
        if let Some(v) = text("name").filter(|v| !v.trim().is_empty()) {
            r.name = v.trim().into();
        }
        if let Some(v) = text("prompt").filter(|v| !v.trim().is_empty()) {
            r.prompt = v.trim().into();
        }
        if let Some(v) = text("timezone").filter(|v| !v.is_empty()) {
            r.timezone = v;
        }
        if let Some(v) = patch.get("triggers") {
            r.triggers = serde_json::from_value(v.clone())
                .map_err(|e| RpcErr::invalid(format!("bad triggers: {e}")))?;
        }
        if let Some(v) = patch.get("filters") {
            r.filters = serde_json::from_value(v.clone())
                .map_err(|e| RpcErr::invalid(format!("bad filters: {e}")))?;
        }
        r.active = flag("active").unwrap_or(r.active);
        r.in_chat = flag("in_chat").unwrap_or(r.in_chat);
        r.remember_items = flag("remember_items").unwrap_or(r.remember_items);
        // `null` or "" goes back to the bot's own mode.
        if let Some(v) = patch.get("approval_mode") {
            r.approval_mode = match v.as_str() {
                None | Some("") => None,
                Some(_) => Some(
                    serde_json::from_value(v.clone())
                        .map_err(|_| RpcErr::invalid("approval_mode is ask, auto or never"))?,
                ),
            };
        }
        validate(&mut r.triggers, &r.timezone)?;
        r.next_run_at = next_run(&r, &self.db.routine_state(id)?, self.now());
        self.db.save_routine(&r)?;
        self.hub.changed("routines");
        Ok(r)
    }

    pub fn delete_routine(&self, id: &str) -> RpcResult<()> {
        self.db.delete_routine(id)?;
        self.hub.changed("routines");
        Ok(())
    }

    fn record_skip(&self, r: &Routine, trigger: &str, why: &str) -> RpcResult<Run> {
        let now = self.now();
        let run = Run {
            id: new_id("run"),
            routine_id: r.id.clone(),
            bot_id: r.bot_id.clone(),
            trigger: trigger.into(),
            status: "skipped".into(),
            summary: why.into(),
            test: false,
            started_at: now,
            finished_at: Some(now),
        };
        self.db.insert_run(&run)?;
        self.hub.changed("runs");
        Ok(run)
    }

    /// Start a routine for an event, unless a filter or "remember items" says no. Only a run with
    /// status "running" has started a bot turn.
    pub fn fire(self: &Arc<Self>, r: &Routine, ev: Event, test: bool) -> RpcResult<Run> {
        if !test {
            // Filters first: an event that matches no keyword never reaches a model.
            if !r.filters.is_empty() && !ev.text.is_empty() {
                let hay = ev.text.to_lowercase();
                if !r.filters.iter().any(|f| hay.contains(&f.to_lowercase())) {
                    return self.record_skip(r, &ev.trigger, "Filtered out: no keyword matched");
                }
            }
            if let (true, Some(key)) = (r.remember_items, &ev.key) {
                let mut state = self.db.routine_state(&r.id)?;
                let mut seen: Vec<String> = serde_json::from_value(state["seen"].clone()).unwrap_or_default();
                if seen.iter().any(|k| k == key) {
                    return self.record_skip(r, &ev.trigger, "Already handled");
                }
                seen.push(key.clone());
                let extra = seen.len().saturating_sub(SEEN_CAP);
                seen.drain(..extra);
                state["seen"] = json!(seen);
                self.db.set_routine_state(&r.id, &state)?;
            }
        }
        let bot = self.db.bot(&r.bot_id)?;
        let now = self.now();
        let run = Run {
            id: new_id("run"),
            routine_id: r.id.clone(),
            bot_id: bot.id.clone(),
            trigger: if test { "test".into() } else { ev.trigger.clone() },
            status: "running".into(),
            summary: String::new(),
            test,
            started_at: now,
            finished_at: None,
        };
        self.db.insert_run(&run)?;
        self.hub.changed("runs");

        // Results go in the bot's chat, or in a report chat only the run history shows.
        let chat_id = if r.in_chat && !test {
            let block = Block::RoutineEvent {
                routine_id: r.id.clone(),
                name: r.name.clone(),
                trigger: ev.trigger.clone(),
            };
            self.post_message(&bot.chat_id, Role::System, None, vec![block])?;
            bot.chat_id.clone()
        } else {
            let id = format!("runs_{}", r.id);
            self.db.ensure_chat(&id, &ChatKind::Runs, &r.name, now)?;
            id
        };
        let mut prompt = format!("[routine: {}] {}", r.name, r.prompt);
        if !ev.text.is_empty() {
            prompt.push_str(&format!("\n\nWhat happened ({}):\n{}", ev.trigger, ev.text));
        }
        let spec = TurnSpec {
            opts: Default::default(),
            chat_id,
            bot_id: bot.id.clone(),
            prompt,
            unattended: true,
            approval_mode: r.approval_mode.clone(),
            extra_system: "This turn was started by one of your routines; nobody is watching right now. \
                           Do the work, then report the result in a few lines. Cards you post expire after 30 minutes."
                .into(),
            run_id: Some(run.id.clone()),
            from_owner: false,
        };
        let (d, run_id) = (self.clone(), run.id.clone());
        let (bot_id, name) = (bot.id.clone(), r.name.clone());
        let done = self.start_turn(spec);
        tokio::spawn(async move {
            let (status, summary) = match done.await {
                Ok(res) => match res.error {
                    Some(e) => ("error", e),
                    None => ("done", res.text.chars().take(4000).collect()),
                },
                Err(_) => ("error", "the turn was dropped".to_string()),
            };
            let _ = d.db.finish_run(&run_id, status, &summary, d.now());
            if status == "error" {
                let first: String = summary.lines().next().unwrap_or("").chars().take(200).collect();
                d.journal(&bot_id, "routine", "failed", "", &format!("{name}: {first}"));
            }
            d.hub.changed("runs");
        });
        Ok(run)
    }

    /// Run now (or a test run, which leaves no trace in the chat or in the routine's memory).
    pub fn run_routine_now(self: &Arc<Self>, id: &str, test: bool) -> RpcResult<Run> {
        let r = self.db.routine(id)?;
        self.fire(&r, Event::time("manual"), test)
    }

    /// One pass of the scheduler: fire due time triggers, poll GitHub and watches. Returns how many
    /// runs started a bot turn.
    pub async fn scheduler_tick(self: &Arc<Self>) -> usize {
        let mut started = 0;
        for mut r in self.db.routines(None).unwrap_or_default() {
            if !r.active {
                continue;
            }
            let now = self.now();
            let mut state = self.db.routine_state(&r.id).unwrap_or_else(|_| json!({}));
            let mut events: Vec<Event> = vec![];

            if let Some(due) = r.next_run_at.filter(|t| *t <= now) {
                // Which trigger is this? A one-off that is due wins; it is then spent.
                let one_off = r.triggers.iter().find_map(|t| match t {
                    Trigger::At { at } if *at <= now && !fired(&state, *at) => Some(("at", *at)),
                    Trigger::Deadline { at } if *at <= now && !fired(&state, *at) => Some(("deadline", *at)),
                    _ => None,
                });
                let label = one_off.map(|(l, _)| l).unwrap_or("cron");
                if let Some((_, at)) = one_off {
                    let mut list = state["fired"].as_array().cloned().unwrap_or_default();
                    list.push(json!(at));
                    state["fired"] = json!(list);
                }
                if now - due > GRACE_MS {
                    let _ = self.record_skip(&r, label, "Missed: Bosun was not running at the time");
                } else {
                    events.push(Event::time(label));
                }
                r.last_run_at = Some(now);
                r.next_run_at = next_run(&r, &state, now);
                let _ = self.db.save_routine(&r);
                self.hub.changed("routines");
            }

            for (i, t) in r.triggers.iter().enumerate() {
                match t {
                    Trigger::Github { repo, events: wanted } if !repo.is_empty() => {
                        if now - state["gh_poll"][repo].as_i64().unwrap_or(0) < GH_POLL_MS {
                            continue;
                        }
                        state["gh_poll"][repo] = json!(now);
                        let Some(found) = self.github_events(repo, wanted).await else { continue };
                        let baseline = state["gh_seen"].get(repo).is_none();
                        let mut seen: Vec<String> =
                            serde_json::from_value(state["gh_seen"][repo].clone()).unwrap_or_default();
                        for (kind, key, text) in found {
                            if seen.contains(&key) {
                                continue;
                            }
                            seen.push(key.clone());
                            // The first poll only records what is already there.
                            if !baseline && wanted.contains(&kind) {
                                events.push(Event {
                                    trigger: format!("github:{kind}"),
                                    text,
                                    key: Some(key),
                                });
                            }
                        }
                        let extra = seen.len().saturating_sub(SEEN_CAP);
                        seen.drain(..extra);
                        state["gh_seen"][repo] = json!(seen);
                    }
                    Trigger::Watch { command, file, every_secs } => {
                        let slot = i.to_string();
                        if now - state["watch"][&slot]["at"].as_i64().unwrap_or(0) < *every_secs as i64 * 1000
                        {
                            continue;
                        }
                        let Some(value) =
                            self.watch_value(&r.bot_id, command.as_deref(), file.as_deref()).await
                        else {
                            continue;
                        };
                        let hash = sha256_hex(value.as_bytes());
                        let before = state["watch"][&slot]["hash"].as_str().map(str::to_string);
                        state["watch"][&slot] = json!({ "at": now, "hash": hash });
                        if before.is_some_and(|b| b != hash) {
                            let text: String = value.chars().take(4000).collect();
                            events.push(Event {
                                trigger: "watch".into(),
                                text,
                                key: Some(format!("watch:{hash}")),
                            });
                        }
                    }
                    _ => {}
                }
            }
            let _ = self.db.set_routine_state(&r.id, &state);
            for ev in events {
                if self.fire(&r, ev, false).is_ok_and(|run| run.status == "running") {
                    started += 1;
                }
            }
        }
        started
    }

    async fn gh_json(&self, args: &[&str]) -> Option<Vec<Value>> {
        let out = tokio::process::Command::new(&self.config.gh_bin).args(args).output().await.ok()?;
        if !out.status.success() {
            return None;
        }
        serde_json::from_slice::<Value>(&out.stdout).ok()?.as_array().cloned()
    }

    /// What `gh` shows for a repo, as `(event kind, key, text)`.
    async fn github_events(&self, repo: &str, wanted: &[String]) -> Option<Vec<(String, String, String)>> {
        let want = |k: &str| wanted.iter().any(|w| w == k);
        let mut out = vec![];
        if want("pr_opened") || want("pr_merged") {
            let prs = self
                .gh_json(&[
                    "pr",
                    "list",
                    "--repo",
                    repo,
                    "--state",
                    "all",
                    "--limit",
                    "30",
                    "--json",
                    "number,title,state,url",
                ])
                .await?;
            for pr in prs {
                let (n, title, url) = (
                    pr["number"].as_i64()?,
                    pr["title"].as_str().unwrap_or(""),
                    pr["url"].as_str().unwrap_or(""),
                );
                out.push((
                    "pr_opened".to_string(),
                    format!("pr_opened:{n}"),
                    format!("PR #{n} opened: {title}\n{url}"),
                ));
                if pr["state"].as_str().is_some_and(|s| s.eq_ignore_ascii_case("merged")) {
                    out.push((
                        "pr_merged".to_string(),
                        format!("pr_merged:{n}"),
                        format!("PR #{n} merged: {title}\n{url}"),
                    ));
                }
            }
        }
        if want("issue_opened") {
            let issues = self
                .gh_json(&[
                    "issue",
                    "list",
                    "--repo",
                    repo,
                    "--state",
                    "all",
                    "--limit",
                    "30",
                    "--json",
                    "number,title,url",
                ])
                .await?;
            for issue in issues {
                let (n, title, url) = (
                    issue["number"].as_i64()?,
                    issue["title"].as_str().unwrap_or(""),
                    issue["url"].as_str().unwrap_or(""),
                );
                out.push((
                    "issue_opened".to_string(),
                    format!("issue_opened:{n}"),
                    format!("Issue #{n} opened: {title}\n{url}"),
                ));
            }
        }
        if want("ci_passed") || want("ci_failed") {
            let runs = self
                .gh_json(&[
                    "run",
                    "list",
                    "--repo",
                    repo,
                    "--limit",
                    "20",
                    "--json",
                    "databaseId,displayTitle,name,status,conclusion,headBranch,url",
                ])
                .await?;
            for run in runs {
                if !run["status"].as_str().is_some_and(|s| s.eq_ignore_ascii_case("completed")) {
                    continue;
                }
                let kind = match run["conclusion"].as_str().unwrap_or("").to_ascii_lowercase().as_str() {
                    "success" => "ci_passed",
                    "failure" | "timed_out" | "startup_failure" => "ci_failed",
                    _ => continue,
                };
                let id = run["databaseId"].as_i64()?;
                let text = format!(
                    "CI {} on {}: {} ({})\n{}",
                    if kind == "ci_passed" { "passed" } else { "failed" },
                    run["headBranch"].as_str().unwrap_or("?"),
                    run["displayTitle"].as_str().unwrap_or(""),
                    run["name"].as_str().unwrap_or(""),
                    run["url"].as_str().unwrap_or("")
                );
                out.push((kind.to_string(), format!("{kind}:{id}"), text));
            }
        }
        Some(out)
    }

    async fn watch_value(&self, bot_id: &str, command: Option<&str>, file: Option<&str>) -> Option<String> {
        if let Some(file) = file.filter(|f| !f.is_empty()) {
            return Some(std::fs::read_to_string(file).unwrap_or_default());
        }
        let command = command.filter(|c| !c.is_empty())?;
        let cwd = self.bot_cwd(&self.db.bot(bot_id).ok()?);
        let run = tokio::process::Command::new("sh")
            .arg("-c")
            .arg(command)
            .current_dir(cwd)
            .kill_on_drop(true)
            .output();
        let out = tokio::time::timeout(std::time::Duration::from_secs(30), run).await.ok()?.ok()?;
        Some(String::from_utf8_lossy(&out.stdout).to_string())
    }

    /// Default routines of the project-manager template. GitHub ones start paused when the project
    /// has no GitHub remote.
    pub fn add_project_manager_routines(&self, bot_id: &str, repo: Option<String>) {
        let repo_slug = repo.clone().unwrap_or_default();
        let gh =
            |event: &str| vec![Trigger::Github { repo: repo_slug.clone(), events: vec![event.to_string()] }];
        let defaults: [(&str, &str, Vec<Trigger>, bool); 4] = [
            (
                "Issue opened",
                "A new issue came in. Read it, say in one line what it is, and update STATUS.md if it changes the plan.",
                gh("issue_opened"),
                repo.is_some(),
            ),
            (
                "PR merged",
                "A PR merged. Update STATUS.md and any docs it made stale, and close the issues it fixed.",
                gh("pr_merged"),
                repo.is_some(),
            ),
            (
                "CI failed",
                "CI failed. Find the failing step and say what broke in one line. If the fix is clear, start a worker to fix it.",
                gh("ci_failed"),
                repo.is_some(),
            ),
            (
                "Weekly digest",
                "Post a short digest: what shipped this week, what is open, what needs the owner.",
                vec![Trigger::Cron { expr: "0 9 * * 1".into() }],
                true,
            ),
        ];
        for (name, prompt, triggers, active) in defaults {
            let _ = self.create_routine(RoutineCreate {
                bot_id: bot_id.into(),
                name: name.into(),
                prompt: prompt.into(),
                triggers,
                filters: vec![],
                timezone: None,
                in_chat: Some(true),
                remember_items: Some(true),
                active: Some(active),
                approval_mode: None,
            });
        }
    }
}

/// `owner/name` of a repo's GitHub remote, if it has one.
pub fn github_slug(repo: &std::path::Path) -> Option<String> {
    let out = std::process::Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(["remote", "get-url", "origin"])
        .output()
        .ok()?;
    let url = String::from_utf8_lossy(&out.stdout).trim().to_string();
    let rest = url.split("github.com").nth(1)?.trim_start_matches([':', '/']);
    let slug = rest.trim_end_matches('/').trim_end_matches(".git");
    (slug.split('/').count() == 2 && !slug.contains(' ')).then(|| slug.to_string())
}

/// Every second, run the scheduler.
pub fn spawn_scheduler(d: Arc<Daemon>) {
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(std::time::Duration::from_secs(1));
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            tokio::select! {
                _ = d.shutdown.cancelled() => return,
                _ = tick.tick() => {}
            }
            // One pass at a time: a slow `gh` must not stack up ticks.
            let Ok(_guard) = d.scheduler_lock.try_lock() else { continue };
            d.scheduler_tick().await;
            let _ = d.expire_due_cards();
        }
    });
}

/// `POST /hooks/<routine id>` with `X-Bosun-Signature: sha256=<hmac of the body>` (GitHub's
/// `X-Hub-Signature-256` works too).
async fn webhook(
    State(d): State<Arc<Daemon>>,
    UrlPath(id): UrlPath<String>,
    headers: HeaderMap,
    body: axum::body::Bytes,
) -> (StatusCode, axum::Json<Value>) {
    let reply = |code: StatusCode, status: &str| (code, axum::Json(json!({ "status": status })));
    let Ok(r) = d.db.routine(&id) else { return reply(StatusCode::NOT_FOUND, "unknown routine") };
    let secrets: Vec<&str> = r
        .triggers
        .iter()
        .filter_map(|t| match t {
            Trigger::Webhook { secret } => Some(secret.as_str()),
            _ => None,
        })
        .collect();
    if secrets.is_empty() || !r.active {
        return reply(StatusCode::NOT_FOUND, "unknown routine");
    }
    let given =
        ["x-bosun-signature", "x-hub-signature-256"].iter().find_map(|h| headers.get(*h)?.to_str().ok());
    if !given.is_some_and(|sig| secrets.iter().any(|s| signature_ok(s, &body, sig))) {
        return reply(StatusCode::UNAUTHORIZED, "bad signature");
    }
    let text: String = String::from_utf8_lossy(&body).chars().take(20_000).collect();
    let ev = Event { trigger: "webhook".into(), key: Some(format!("webhook:{}", sha256_hex(&body))), text };
    match d.fire(&r, ev, false) {
        Ok(run) => reply(StatusCode::ACCEPTED, &run.status),
        Err(e) => reply(StatusCode::INTERNAL_SERVER_ERROR, &e.message),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cron_follows_the_timezone() {
        // 2026-12-11 00:00 UTC is 13:00 in Auckland (NZDT, +13). Next 09:00 there is 20:00 UTC.
        let midnight_utc = 1_796_947_200_000;
        let next = cron_next("0 9 * * *", "Pacific/Auckland", midnight_utc).unwrap();
        assert_eq!(next - midnight_utc, 20 * 3600 * 1000);
        assert_eq!(cron_next("0 9 * * *", "UTC", midnight_utc).unwrap() - midnight_utc, 9 * 3600 * 1000);
        assert!(cron_next("not cron", "UTC", 0).is_err());
        assert!(cron_next("0 9 * * *", "Mars/Olympus", 0).is_err());
    }

    #[test]
    fn signatures_must_match_the_body_and_secret() {
        let sig = sign("s3", b"{\"a\":1}");
        assert!(signature_ok("s3", b"{\"a\":1}", &sig));
        assert!(!signature_ok("other", b"{\"a\":1}", &sig));
        assert!(!signature_ok("s3", b"{\"a\":2}", &sig));
        assert!(!signature_ok("s3", b"{\"a\":1}", "sha256=zz"));
    }

    #[test]
    fn github_remotes_give_a_slug() {
        let dir = tempfile::tempdir().unwrap();
        let git = |args: &[&str]| {
            std::process::Command::new("git").arg("-C").arg(dir.path()).args(args).output().unwrap()
        };
        git(&["init", "-q"]);
        assert_eq!(github_slug(dir.path()), None);
        git(&["remote", "add", "origin", "git@github.com:example/app.git"]);
        assert_eq!(github_slug(dir.path()).as_deref(), Some("example/app"));
    }
}
