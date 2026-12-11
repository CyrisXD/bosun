//! Workers: a coding agent in its own git worktree and branch, run in a PTY, started by a project
//! bot. The bot gets a report when the worker finishes. Also the terminal WebSocket and PR cards.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use axum::Router;
use axum::extract::ws::{Message as WsMessage, WebSocket, WebSocketUpgrade};
use axum::extract::{Path as UrlPath, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use bosun_proto::{Block, Bot, PrCheck, Role, Worker};
use serde_json::{Value, json};
use tokio::sync::broadcast::error::RecvError;

use crate::db::{Card, Db, WorkerRow, new_id};
use crate::error::{RpcErr, RpcResult};
use crate::term::{Frame, Spawn, Terminal};
use crate::turns::{TurnCtx, TurnSpec};
use crate::{Daemon, lock};

/// The task a worker is given: the manager's words plus the owner's rule about pull requests.
/// The fake agent gets the task as written, so tests read what they sent.
pub fn worker_task(task: &str, harness: &str, open_prs: bool) -> String {
    if harness == "fake" {
        return task.to_string();
    }
    let rule = if open_prs {
        "When you are done, commit your work on this branch. You may push the branch and open a pull request."
    } else {
        "When you are done, commit your work on this branch. Do not push and do not open a pull request."
    };
    format!("{task}\n\n{rule}")
}

/// What `.bosun/.gitignore` holds: memory and skills are shared with the repo, the rest is private.
const PROJECT_GITIGNORE: &str = "\
# Bosun project data. Memory and skills are meant to be committed; these are private.
worktrees/
chats/
*.local.*
";

/// How long a worker's permission request may wait for the owner, in seconds. After that Claude
/// Code drops the hook and only its own dialog in the terminal is left.
const ASK_TIMEOUT_SECS: u64 = 24 * 60 * 60;

/// Hooks that tell the daemon what an interactive Claude Code worker is doing.
fn claude_hook_settings() -> String {
    let hook = |event: &str| {
        json!([{ "hooks": [{ "type": "command", "command": format!(
            "curl -s -m 5 -X POST -H 'content-type: application/json' --data-binary @- \"$BOSUN_WORKER_HOOK/{event}\" >/dev/null 2>&1 || true"
        ) }] }])
    };
    // A tool ran: the worker is past whatever it waited for. Runs beside the agent, sends nothing.
    let moved = || {
        json!([{ "hooks": [{ "type": "command", "async": true, "command":
            "curl -s -m 5 -X POST \"$BOSUN_WORKER_HOOK/working\" >/dev/null 2>&1 || true" }] }])
    };
    // The agent is about to ask for permission. What the daemon answers is the decision; no
    // answer (the daemon is away, or leaves it open) leaves the agent's own dialog to decide.
    // `exec`: Claude Code stops the hook when its own dialog is answered, and only the hook's
    // own process gets that signal. With curl as that process the request ends there, which is
    // how the daemon learns to close the card (checked on Claude Code 2.1.345).
    let ask = json!([{ "hooks": [{ "type": "command", "timeout": ASK_TIMEOUT_SECS, "command": format!(
        "exec curl -s -m {ASK_TIMEOUT_SECS} -X POST -H 'content-type: application/json' --data-binary @- \"$BOSUN_WORKER_HOOK/permission\" 2>/dev/null"
    ) }] }]);
    json!({ "hooks": {
        "Stop": hook("stop"),
        "Notification": hook("notify"),
        "UserPromptSubmit": hook("working"),
        "PermissionRequest": ask,
        "PostToolUse": moved(),
        "PostToolUseFailure": moved(),
    } })
    .to_string()
}

/// What the daemon keeps in mind about a running worker's questions (not stored).
#[derive(Default)]
pub struct WorkerAsk {
    /// Permission requests being decided right now.
    pub deciding: usize,
    /// "Waiting in its terminal" notes posted for it, by message id.
    pub notes: Vec<String>,
}

/// Claude Code's own tools. "Always" and "never" on a worker's card can only make rules for these.
const WORKER_TOOLS: &[&str] =
    &["Bash", "Edit", "Write", "MultiEdit", "NotebookEdit", "Read", "Glob", "Grep", "WebFetch", "WebSearch"];
/// Cards one worker may have open at once. Past that its requests stay in its terminal.
const MAX_WORKER_CARDS: usize = 8;

fn clip(s: &str, max: usize) -> String {
    s.chars().take(max).collect()
}

/// A worker's permission request for the owner: one line, and exactly what was asked.
fn describe_request(worker: &str, tool: &str, input: &Value) -> (String, String) {
    let field = |k: &str| input[k].as_str().unwrap_or("").to_string();
    let (what, preview) = match tool {
        "Bash" => ("wants to run a command".to_string(), field("command")),
        "Edit" | "Write" | "MultiEdit" | "NotebookEdit" => {
            ("wants to change a file".into(), field("file_path"))
        }
        "Read" => ("wants to read a file".into(), field("file_path")),
        "WebFetch" => ("wants to open a web page".into(), field("url")),
        "WebSearch" => ("wants to search the web".into(), field("query")),
        other => (format!("wants to use {}", clip(other, 80)), String::new()),
    };
    let preview =
        if preview.is_empty() { serde_json::to_string_pretty(input).unwrap_or_default() } else { preview };
    (format!("Worker {worker} {what}"), clip(&preview, 4000))
}

/// The answer Claude Code's PermissionRequest hook reads.
fn hook_decision(decision: Value) -> Value {
    json!({ "hookSpecificOutput": { "hookEventName": "PermissionRequest", "decision": decision } })
}

/// Held while a worker's request is being decided. When it goes (answered, or the worker's hook
/// hung up because the owner answered in the terminal or the worker ended), a card still open
/// closes and the worker counts as moving again.
struct Asking {
    d: Arc<Daemon>,
    worker_id: String,
    card_id: Option<String>,
}

impl Drop for Asking {
    fn drop(&mut self) {
        if let Some(card) = self.card_id.take() {
            lock(&self.d.turns.waiters).remove(&card);
            let _ = self.d.retire_card(&card, "gone");
        }
        if let Some(a) = lock(&self.d.worker_asks).get_mut(&self.worker_id) {
            a.deciding = a.deciding.saturating_sub(1);
        }
        self.d.worker_goes_on(&self.worker_id);
    }
}

pub fn routes() -> Router<Arc<Daemon>> {
    Router::new().route("/term/{id}", get(term_ws)).route("/worker-hook/{token}/{event}", post(worker_hook))
}

/// Lowercase words joined by dashes, for branch and file names.
pub fn slug(name: &str) -> String {
    let mut out = String::new();
    for c in name.trim().chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    let out: String = out.trim_matches('-').chars().take(40).collect();
    if out.is_empty() { "work".into() } else { out.trim_matches('-').to_string() }
}

async fn git(repo: &Path, args: &[&str]) -> Result<String, String> {
    let out = tokio::process::Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(args)
        .output()
        .await
        .map_err(|e| format!("git did not run: {e}"))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
}

/// Create `.bosun/` in a project with its gitignore. Safe to call again.
pub fn ensure_project_dir(repo: &Path) -> std::io::Result<PathBuf> {
    let dir = repo.join(".bosun");
    std::fs::create_dir_all(dir.join("memory"))?;
    let ignore = dir.join(".gitignore");
    if !ignore.exists() {
        std::fs::write(ignore, PROJECT_GITIGNORE)?;
    }
    Ok(dir)
}

/// Files listed in `.bosun/worktree.toml` (`copy = [".env"]`) that a new worktree should get.
fn files_to_copy(repo: &Path) -> Vec<String> {
    #[derive(serde::Deserialize, Default)]
    struct Conf {
        #[serde(default)]
        copy: Vec<String>,
    }
    let conf: Conf = std::fs::read_to_string(repo.join(".bosun/worktree.toml"))
        .ok()
        .and_then(|s| toml::from_str(&s).ok())
        .unwrap_or_default();
    conf.copy.into_iter().filter(|p| plain_relative(p)).collect()
}

/// Only plain relative paths: nothing may reach outside the repo.
pub fn plain_relative(p: &str) -> bool {
    let path = Path::new(p);
    path.is_relative() && path.components().all(|c| matches!(c, std::path::Component::Normal(_)))
}

/// Run a project's setup script in a new worktree. Five minutes at most.
async fn run_setup(worktree: &Path, script: &str) -> Result<(), String> {
    let run = tokio::process::Command::new("sh")
        .arg("-c")
        .arg(script)
        .current_dir(worktree)
        .stdin(std::process::Stdio::null())
        .kill_on_drop(true)
        .output();
    match tokio::time::timeout(std::time::Duration::from_secs(300), run).await {
        Err(_) => Err("it ran for more than five minutes".into()),
        Ok(Err(e)) => Err(format!("it did not start: {e}")),
        Ok(Ok(out)) if out.status.success() => Ok(()),
        Ok(Ok(out)) => {
            let err = String::from_utf8_lossy(&out.stderr);
            let tail: String = err.trim().chars().rev().take(400).collect::<String>().chars().rev().collect();
            Err(if tail.is_empty() { format!("{}", out.status) } else { tail })
        }
    }
}

/// Workers left "working" by a daemon that stopped have no terminal any more.
pub fn close_stale_workers(db: &Db, now: i64) -> RpcResult<()> {
    for mut r in db.workers(None)? {
        if r.w.status == "working" || r.w.status == "waiting" {
            r.w.status = "stopped".into();
            r.w.status_line = "Bosun restarted".into();
            r.w.term_id = None;
            r.w.finished_at = Some(now);
            db.save_worker(&r)?;
        }
    }
    Ok(())
}

pub struct StartWorker {
    pub name: String,
    pub task: String,
    pub harness: Option<String>,
    /// "interactive" (default) keeps the agent open for follow-ups; "oneshot" runs the task and exits.
    pub mode: Option<String>,
    /// Another repo than the bot's project. Refused while the project's fence is on.
    pub repo: Option<String>,
}

impl Daemon {
    pub fn list_workers(&self, bot_id: Option<&str>) -> RpcResult<Vec<Worker>> {
        Ok(self.db.workers(bot_id)?.into_iter().map(|r| r.w).collect())
    }

    /// Find a bot's worker by id or name (the newest with that name).
    pub fn find_worker(&self, bot_id: &str, key: &str) -> RpcResult<WorkerRow> {
        let all = self.db.workers(Some(bot_id))?;
        all.iter()
            .rev()
            .find(|r| r.w.id == key || r.w.name.eq_ignore_ascii_case(key) || r.w.branch == key)
            .cloned()
            .ok_or_else(|| RpcErr::not_found(&format!("worker {key}")))
    }

    fn worker_command(
        &self,
        harness: &str,
        model: &str,
        oneshot: bool,
        task: &str,
        isolated: bool,
    ) -> RpcResult<(String, Vec<String>)> {
        let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        let (program, mut args) = self.worker_command_plain(harness, oneshot, task, isolated)?;
        if !model.is_empty() {
            // The task stays the last argument.
            let flag = if harness == "codex" { "-m" } else { "--model" };
            let at = args.len().saturating_sub(1);
            args.splice(at..at, s(&[flag, model]));
        }
        Ok((program, args))
    }

    fn worker_command_plain(
        &self,
        harness: &str,
        oneshot: bool,
        task: &str,
        isolated: bool,
    ) -> RpcResult<(String, Vec<String>)> {
        let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        match harness {
            "fake" => {
                let bin = self
                    .config
                    .fake_harness
                    .as_ref()
                    .ok_or_else(|| RpcErr::invalid("the fake harness is not configured"))?;
                let mut args = s(&["--worker"]);
                if oneshot {
                    args.push("--oneshot".into());
                }
                args.push(task.into());
                Ok((bin.to_string_lossy().into(), args))
            }
            "claude" => {
                let mut args = if oneshot {
                    s(&["-p", task, "--permission-mode", "acceptEdits"])
                } else {
                    let settings = claude_hook_settings();
                    s(&["--permission-mode", "acceptEdits", "--settings", &settings, task])
                };
                if isolated {
                    args.extend(s(&["--strict-mcp-config", "--setting-sources", "project,local"]));
                }
                Ok((self.config.claude_bin.to_string_lossy().into(), args))
            }
            "codex" => Ok((
                "codex".into(),
                if oneshot {
                    s(&["exec", "--full-auto", "--skip-git-repo-check", task])
                } else {
                    let notify = "notify=[\"sh\",\"-c\",\"curl -s -m 5 -X POST \\\"$BOSUN_WORKER_HOOK/stop\\\" >/dev/null 2>&1 || true\"]";
                    s(&["-c", notify, task])
                },
            )),
            other => Err(RpcErr::invalid(format!("no worker support for harness {other}"))),
        }
    }

    /// Create a worktree and branch, start the agent in a PTY there and post its card.
    pub async fn start_worker(self: &Arc<Self>, ctx: &TurnCtx, p: StartWorker) -> RpcResult<Worker> {
        let bot = self.db.bot(&ctx.bot_id)?;
        let project = match &bot.project_id {
            Some(id) => self.db.project(id)?,
            None => return Err(RpcErr::refused("this bot has no project, so it cannot start workers")),
        };
        let home = PathBuf::from(&project.path);
        let repo = match &p.repo {
            Some(r) if !r.trim().is_empty() => {
                std::fs::canonicalize(r).map_err(|_| RpcErr::invalid(format!("no folder at {r}")))?
            }
            _ => home.clone(),
        };
        // The repo fence: a manager's workers stay inside its project unless the owner says otherwise.
        if repo != home && project.fence {
            return Err(RpcErr::refused(format!(
                "workers of this bot only start inside its project ({}). The owner can allow other repos \
                 in the project's settings.",
                project.path
            )));
        }
        git(&repo, &["rev-parse", "--git-dir"])
            .await
            .map_err(|_| RpcErr::invalid(format!("{} is not a git repo", repo.display())))?;
        if p.task.trim().is_empty() {
            return Err(RpcErr::invalid("a worker needs a task"));
        }
        // A worker spends too: over budget, it waits for the owner like a turn does.
        self.budget_gate(ctx, &bot).await.map_err(RpcErr::refused)?;
        let running = self
            .db
            .workers(Some(&bot.id))?
            .iter()
            .filter(|r| r.w.status == "working" || r.w.status == "waiting")
            .count();
        if running >= bot.settings.max_workers as usize {
            return Err(RpcErr::refused(format!(
                "{running} workers are already running and the owner set the limit to {}. Wait for one to \
                 finish or stop one first.",
                bot.settings.max_workers
            )));
        }

        let base = slug(&p.name);
        let own_root = (repo == home && !project.worktree_root.is_empty())
            .then(|| PathBuf::from(crate::ops::expand_home(&project.worktree_root)));
        let dir = match own_root {
            Some(root) => {
                ensure_project_dir(&repo)?;
                std::fs::create_dir_all(&root)
                    .map_err(|e| RpcErr::invalid(format!("no worktree folder at {}: {e}", root.display())))?;
                root
            }
            None => ensure_project_dir(&repo)?.join("worktrees"),
        };
        let mut name = base.clone();
        let mut n = 1;
        while dir.join(&name).exists()
            || git(&repo, &["show-ref", "--verify", "--quiet", &format!("refs/heads/bosun/{name}")])
                .await
                .is_ok()
        {
            n += 1;
            name = format!("{base}-{n}");
        }
        let branch = format!("bosun/{name}");
        let worktree = dir.join(&name);
        git(&repo, &["worktree", "add", "-b", &branch, &worktree.to_string_lossy()])
            .await
            .map_err(|e| RpcErr::internal(format!("could not create the worktree: {e}")))?;
        let mut copy = files_to_copy(&repo);
        if repo == home {
            copy.extend(project.env_files.iter().filter(|f| plain_relative(f)).cloned());
        }
        for file in copy {
            let (from, to) = (repo.join(&file), worktree.join(&file));
            if from.is_file() {
                if let Some(parent) = to.parent() {
                    let _ = std::fs::create_dir_all(parent);
                }
                let _ = std::fs::copy(from, to);
            }
        }
        // The project's setup script runs in the new worktree before the agent starts.
        if repo == home
            && !project.setup_script.trim().is_empty()
            && let Err(e) = run_setup(&worktree, &project.setup_script).await
        {
            let _ = git(&repo, &["worktree", "remove", "--force", &worktree.to_string_lossy()]).await;
            let _ = git(&repo, &["branch", "-D", &branch]).await;
            return Err(RpcErr::refused(format!("the project's setup script failed: {e}")));
        }

        // The owner's worker settings on the manager win over the manager's own agent.
        let set = &bot.settings;
        let harness = p
            .harness
            .filter(|h| !h.is_empty())
            .or_else(|| (!set.worker_harness.is_empty()).then(|| set.worker_harness.clone()))
            .unwrap_or_else(|| bot.harness.clone());
        let model = set.worker_model.trim().to_string();
        let task = worker_task(p.task.trim(), &harness, set.workers_open_prs);
        let oneshot = p.mode.as_deref() == Some("oneshot");
        let id = new_id("wrk");
        let hook_token = format!("{}", uuid::Uuid::new_v4().simple());
        // Claude Code in a terminal stops at "trust this folder?" for a repository it has not
        // seen. The project is the owner's choice already: mark its repository trusted, which
        // covers this worktree.
        if harness == "claude"
            && let Err(e) = self.ensure_claude_trust(None, &repo)
        {
            let _ = git(&repo, &["worktree", "remove", "--force", &worktree.to_string_lossy()]).await;
            let _ = git(&repo, &["branch", "-D", &branch]).await;
            return Err(e);
        }
        let spawned =
            self.worker_command(&harness, &model, oneshot, &task, true).and_then(|(program, args)| {
                let mut env = vec![
                    (
                        "BOSUN_WORKER_HOOK".to_string(),
                        format!("http://127.0.0.1:{}/worker-hook/{hook_token}", self.port()),
                    ),
                    ("BOSUN_WORKER".to_string(), id.clone()),
                ];
                if let Some(dir) = &self.config.claude_config_dir {
                    env.push(("CLAUDE_CONFIG_DIR".to_string(), dir.to_string_lossy().into()));
                }
                Terminal::spawn(
                    &id,
                    Spawn {
                        program: &program,
                        args: &args,
                        cwd: &worktree,
                        env: &env,
                        env_remove: &["CLAUDECODE", "CLAUDE_CODE_ENTRYPOINT", "CLAUDE_CODE_SSE_PORT"],
                        cols: 110,
                        rows: 32,
                    },
                )
                .map_err(|e| RpcErr::internal(format!("could not start {harness}: {e}")))
            });
        let term = match spawned {
            Ok(t) => t,
            Err(e) => {
                let _ = git(&repo, &["worktree", "remove", "--force", &worktree.to_string_lossy()]).await;
                let _ = git(&repo, &["branch", "-D", &branch]).await;
                return Err(e);
            }
        };
        lock(&self.terms).insert(id.clone(), term.clone());

        let row = WorkerRow {
            w: Worker {
                id: id.clone(),
                bot_id: bot.id.clone(),
                project_id: project.id.clone(),
                name: p.name.trim().to_string(),
                branch,
                worktree: worktree.to_string_lossy().into(),
                harness,
                task: p.task.trim().to_string(),
                status: "working".into(),
                status_line: String::new(),
                summary: String::new(),
                term_id: Some(id.clone()),
                pr_url: None,
                created_at: self.now(),
                finished_at: None,
            },
            repo: repo.to_string_lossy().into(),
            mode: if oneshot { "oneshot" } else { "interactive" }.into(),
            pr_state: String::new(),
            chat_id: ctx.chat_id.clone(),
            message_id: ctx.message_id.clone(),
            hook_token,
        };
        self.db.insert_worker(&row)?;
        self.push_block(&ctx.chat_id, &ctx.message_id, worker_block(&row.w))?;
        self.hub.changed("workers");

        // When the program ends, the worker is over.
        let d = self.clone();
        tokio::spawn(async move {
            let code = term.wait().await;
            // Let the last output reach the screen state before reading it.
            tokio::time::sleep(std::time::Duration::from_millis(40)).await;
            let screen = term.text(14);
            lock(&d.terms).remove(&term.id);
            let _ = d.worker_exited(&term.id, code, &screen);
        });
        Ok(row.w)
    }

    fn save_and_show(&self, r: &WorkerRow) -> RpcResult<()> {
        self.db.save_worker(r)?;
        let w = r.w.clone();
        let notes = lock(&self.worker_asks).get(&w.id).map(|a| a.notes.clone()).unwrap_or_default();
        for message_id in std::iter::once(&r.message_id).chain(&notes) {
            let w = w.clone();
            let _ = self.edit_blocks(&r.chat_id, message_id, move |b| {
                if matches!(b, Block::Worker { worker_id, .. } if *worker_id == w.id) {
                    *b = worker_block(&w);
                }
            });
        }
        self.hub.changed("workers");
        // A waiting worker shows on its bot: the bot needs the owner until the worker moves on.
        self.refresh_waiting(&r.w.bot_id);
        Ok(())
    }

    /// A worker's cards that still wait for the owner.
    fn worker_cards(&self, worker_id: &str) -> Vec<Card> {
        let mut cards = self.db.pending_cards().unwrap_or_default();
        cards.retain(|c| c.payload["worker_id"].as_str() == Some(worker_id));
        cards
    }

    /// Close a worker's open cards: its turn or the worker itself ended, so nothing waits on them.
    fn close_worker_cards(&self, worker_id: &str) {
        for card in self.worker_cards(worker_id) {
            let waiter = lock(&self.turns.waiters).remove(&card.id);
            let _ = self.retire_card(&card.id, "gone");
            if let Some(tx) = waiter {
                let _ = tx.send("gone".into());
            }
        }
    }

    /// Cards of workers from before a restart: those workers are gone.
    pub fn close_stale_worker_cards(&self) {
        for card in self.db.pending_cards().unwrap_or_default() {
            if card.payload["worker_id"].is_string() {
                let _ = self.retire_card(&card.id, "gone");
            }
        }
    }

    /// A waiting worker with nothing left to wait for is working again.
    fn worker_goes_on(&self, id: &str) {
        let Ok(mut r) = self.db.worker(id) else { return };
        if r.w.status != "waiting" || r.w.term_id.is_none() || !self.worker_cards(id).is_empty() {
            return;
        }
        r.w.status = "working".into();
        r.w.status_line = String::new();
        let _ = self.save_and_show(&r);
    }

    /// Wait for the owner's answer to a worker's card. The card closes if the wait is dropped.
    async fn ask_owner(&self, asking: &mut Asking, r: &WorkerRow, line: &str, card_id: String) -> String {
        if let Ok(mut now) = self.db.worker(&r.w.id) {
            now.w.status = "waiting".into();
            now.w.status_line = clip(line, 160);
            let _ = self.save_and_show(&now);
        }
        asking.card_id = Some(card_id.clone());
        let answer = self.wait_card_as(&card_id, None, "gone").await;
        asking.card_id = None;
        answer
    }

    /// A Claude Code worker is about to ask for permission (its PermissionRequest hook). Returns
    /// what the hook should print: a decision, or nothing to leave it to the worker's terminal.
    ///
    /// The worker is its bot's hands, so the bot's block and allow lists and its approval mode
    /// apply. Whatever is left becomes a card in the bot's chat; the terminal's own dialog stays
    /// up beside it and whichever is answered first counts.
    pub async fn worker_permission(self: &Arc<Self>, token: &str, body: &Value) -> RpcResult<Option<Value>> {
        let r = self.db.worker_by_hook(token)?;
        let tool = body["tool_name"].as_str().unwrap_or("").to_string();
        if r.w.term_id.is_none() || tool.is_empty() {
            return Ok(None);
        }
        let input = body["tool_input"].clone();
        let bot = self.db.bot(&r.w.bot_id)?;
        lock(&self.worker_asks).entry(r.w.id.clone()).or_default().deciding += 1;
        let mut asking = Asking { d: self.clone(), worker_id: r.w.id.clone(), card_id: None };
        let allow = || Some(hook_decision(json!({ "behavior": "allow" })));
        let deny = |why: &str| Some(hook_decision(json!({ "behavior": "deny", "message": why })));

        if tool == "AskUserQuestion" {
            return self.worker_question(&mut asking, &r, &bot, &input).await;
        }
        // Leaving plan mode is the owner reading a plan: that stays in the terminal.
        if tool == "ExitPlanMode" {
            return Ok(None);
        }
        match self.db.approval_rule(&bot.id, &tool)?.as_deref() {
            Some("block") => return Ok(deny(&format!("{tool} is on this bot's block list."))),
            Some("allow") => return Ok(allow()),
            _ => {}
        }
        let ctx = TurnCtx {
            bot_id: bot.id.clone(),
            chat_id: r.chat_id.clone(),
            message_id: r.message_id.clone(),
            unattended: false,
            approval_mode: None,
            request: r.w.task.clone(),
            run_id: None,
        };
        if let Some((ok, why)) = self.approval_mode_verdict(&bot, &ctx, &tool, &input).await {
            return Ok(if ok { allow() } else { deny(&why) });
        }
        if self.worker_cards(&r.w.id).len() >= MAX_WORKER_CARDS {
            return Ok(None);
        }
        let known = WORKER_TOOLS.contains(&tool.as_str());
        let (intent, preview) = describe_request(&r.w.name, &tool, &input);
        let mut payload = json!({ "tool": clip(&tool, 80), "intent": intent, "worker_id": r.w.id });
        if known {
            payload["rule_key"] = json!(tool);
        }
        let card_id =
            self.post_card_message(&r.chat_id, &bot.id, "approval", payload, |id| Block::Approval {
                card_id: id.into(),
                // An empty tool means the card offers no "always" or "never".
                tool: if known { tool.clone() } else { String::new() },
                intent: intent.clone(),
                preview,
                decision: None,
                expires_at: None,
            })?;
        let line = intent.strip_prefix(&format!("Worker {} ", r.w.name)).unwrap_or(&intent).to_string();
        let answer = self.ask_owner(&mut asking, &r, &format!("Asks: {line}"), card_id).await;
        Ok(match answer.as_str() {
            "allow" | "always" => allow(),
            "deny" | "never" => deny("The owner denied this in Bosun."),
            _ => None,
        })
    }

    /// A worker asks the owner something with Claude Code's AskUserQuestion: each question
    /// becomes a decision card, one after another. Questions with several answers allowed stay
    /// in the terminal.
    async fn worker_question(
        &self,
        asking: &mut Asking,
        r: &WorkerRow,
        bot: &Bot,
        input: &Value,
    ) -> RpcResult<Option<Value>> {
        let questions = input["questions"].as_array().cloned().unwrap_or_default();
        let plain = |q: &Value| {
            q["question"].as_str().is_some_and(|t| !t.trim().is_empty())
                && q["multiSelect"].as_bool() != Some(true)
                && q["options"].as_array().is_some_and(|o| {
                    (1..=8).contains(&o.len())
                        && o.iter().all(|x| x["label"].as_str().is_some_and(|l| !l.is_empty()))
                })
        };
        if questions.is_empty() || questions.len() > 4 || !questions.iter().all(plain) {
            return Ok(None);
        }
        let mut answers = serde_json::Map::new();
        for q in &questions {
            if self.worker_cards(&r.w.id).len() >= MAX_WORKER_CARDS {
                return Ok(None);
            }
            let question = q["question"].as_str().unwrap_or_default();
            let options: Vec<String> = q["options"]
                .as_array()
                .map(|o| o.iter().filter_map(|x| x["label"].as_str()).map(|l| clip(l, 200)).collect())
                .unwrap_or_default();
            // What each option means, when the worker said so.
            let notes: Vec<String> = q["options"]
                .as_array()
                .map(|o| {
                    o.iter()
                        .filter_map(|x| {
                            let about = x["description"].as_str().filter(|d| !d.trim().is_empty())?;
                            Some(format!("{}: {}", clip(x["label"].as_str()?, 200), clip(about, 300)))
                        })
                        .collect()
                })
                .unwrap_or_default();
            let mut shown = format!("Worker {} asks: {}", r.w.name, clip(question, 600));
            for n in &notes {
                shown.push_str(&format!("\n{n}"));
            }
            let payload = json!({ "question": question, "options": options, "worker_id": r.w.id });
            let card_id =
                self.post_card_message(&r.chat_id, &bot.id, "decision", payload, |id| Block::Decision {
                    card_id: id.into(),
                    question: shown,
                    options: options.clone(),
                    answer: None,
                })?;
            let answer = self.ask_owner(asking, r, &format!("Asks: {}", clip(question, 120)), card_id).await;
            if !options.contains(&answer) {
                return Ok(None);
            }
            // Claude Code matches the answer to the option's own label.
            let label = q["options"]
                .as_array()
                .and_then(|o| o.iter().filter_map(|x| x["label"].as_str()).find(|l| clip(l, 200) == answer))
                .unwrap_or(&answer)
                .to_string();
            answers.insert(question.to_string(), json!(label));
        }
        let mut updated = input.clone();
        updated["answers"] = Value::Object(answers);
        Ok(Some(hook_decision(json!({ "behavior": "allow", "updatedInput": updated }))))
    }

    /// Tell the bot its worker finished. Starts a turn in the bot's chat.
    fn report(self: &Arc<Self>, r: &WorkerRow) {
        let what = match r.w.status.as_str() {
            "done" => "finished",
            "failed" => "failed",
            other => other,
        };
        let summary = if r.w.summary.trim().is_empty() { "(no output)" } else { r.w.summary.trim() };
        self.spawn_turn(TurnSpec {
            chat_id: r.chat_id.clone(),
            bot_id: r.w.bot_id.clone(),
            prompt: format!(
                "[worker report] Your worker \"{}\" on branch {} {what}. Its last output is below. Tell the owner the result in a line or two.\n---\n{summary}",
                r.w.name, r.w.branch
            ),
            unattended: false,
            approval_mode: None,
            extra_system: String::new(), run_id: None,
        });
    }

    fn worker_exited(self: &Arc<Self>, id: &str, code: i32, screen: &str) -> RpcResult<()> {
        let mut r = self.db.worker(id)?;
        r.w.term_id = None;
        let was = r.w.status.clone();
        if was == "working" || was == "waiting" {
            r.w.status = if code == 0 { "done" } else { "failed" }.into();
            r.w.status_line = if code == 0 { String::new() } else { format!("Exited with code {code}") };
            r.w.summary = screen.to_string();
        }
        r.w.finished_at.get_or_insert(self.now());
        self.save_and_show(&r)?;
        self.close_worker_cards(id);
        lock(&self.worker_asks).remove(id);
        self.record_worker_usage(&r.w.bot_id, &r.w.id, Path::new(&r.w.worktree));
        if was == "working" || was == "waiting" {
            self.report(&r);
            self.spawn_pr_check(id);
        }
        Ok(())
    }

    /// A hook from the agent: its turn ended, it wants attention, or it is working again.
    pub fn worker_event(self: &Arc<Self>, token: &str, event: &str, body: &Value) -> RpcResult<()> {
        let mut r = self.db.worker_by_hook(token)?;
        if r.w.term_id.is_none() {
            return Ok(());
        }
        match event {
            "stop" => {
                let said = body["last_assistant_message"].as_str().map(str::to_string);
                let screen = lock(&self.terms).get(&r.w.id).map(|t| t.text(14)).unwrap_or_default();
                r.w.status = "done".into();
                r.w.status_line = String::new();
                r.w.summary = said.filter(|s| !s.trim().is_empty()).unwrap_or(screen);
                r.w.finished_at = Some(self.now());
                self.save_and_show(&r)?;
                // Its turn is over: nothing it asked is still open.
                self.close_worker_cards(&r.w.id);
                self.record_worker_usage(&r.w.bot_id, &r.w.id, Path::new(&r.w.worktree));
                self.report(&r);
                self.spawn_pr_check(&r.w.id);
            }
            "notify" => {
                // Only notices that mean "waiting on a person". The idle notice comes a minute
                // after a finished turn, which Stop has reported already.
                let kind = body["notification_type"].as_str().unwrap_or("");
                if !matches!(kind, "" | "permission_prompt" | "elicitation_dialog" | "elicitation_url_dialog")
                {
                    return Ok(());
                }
                // The request behind this notice is being decided or has its card already.
                if lock(&self.worker_asks).get(&r.w.id).is_some_and(|a| a.deciding > 0)
                    || !self.worker_cards(&r.w.id).is_empty()
                {
                    return Ok(());
                }
                let first = r.w.status != "waiting";
                r.w.status = "waiting".into();
                r.w.status_line =
                    body["message"].as_str().unwrap_or("Waiting for input").chars().take(160).collect();
                if first {
                    // Nothing here can be answered from a card: say so in the chat, with the way in.
                    let note = self.post_message(
                        &r.chat_id,
                        Role::Bot,
                        Some(r.w.bot_id.clone()),
                        vec![
                            Block::Text {
                                text: format!("Worker {} is waiting for you in its terminal.", r.w.name),
                            },
                            worker_block(&r.w),
                        ],
                    )?;
                    lock(&self.worker_asks).entry(r.w.id.clone()).or_default().notes.push(note.id);
                }
                self.save_and_show(&r)?;
            }
            "working" => {
                // A tool ran or the owner typed. Open cards keep it waiting.
                if r.w.status == "working" || !self.worker_cards(&r.w.id).is_empty() {
                    return Ok(());
                }
                r.w.status = "working".into();
                r.w.status_line = String::new();
                r.w.finished_at = None;
                self.save_and_show(&r)?;
            }
            _ => return Err(RpcErr::invalid("unknown worker event")),
        }
        Ok(())
    }

    /// Type into a worker's terminal and press Enter.
    pub async fn send_to_worker(&self, id: &str, text: &str) -> RpcResult<()> {
        let mut r = self.db.worker(id)?;
        let term = lock(&self.terms)
            .get(id)
            .cloned()
            .ok_or_else(|| RpcErr::refused("this worker is no longer running"))?;
        term.write(text.as_bytes());
        // Agent TUIs treat text and Enter in one write as a paste: send Enter on its own.
        tokio::time::sleep(std::time::Duration::from_millis(60)).await;
        term.write(b"\r");
        r.w.status = "working".into();
        r.w.status_line = String::new();
        r.w.finished_at = None;
        self.save_and_show(&r)
    }

    /// The last lines on a worker's screen (or its last output once it has ended).
    pub fn read_worker(&self, id: &str, lines: usize) -> RpcResult<String> {
        let r = self.db.worker(id)?;
        Ok(match lock(&self.terms).get(id) {
            Some(t) => t.text(lines.clamp(1, 400)),
            None => r.w.summary,
        })
    }

    /// Stop a worker's program. Its worktree and branch stay.
    pub fn stop_worker(&self, id: &str) -> RpcResult<()> {
        let mut r = self.db.worker(id)?;
        if r.w.status == "working" || r.w.status == "waiting" {
            r.w.status = "stopped".into();
            r.w.status_line = String::new();
            r.w.finished_at = Some(self.now());
            self.save_and_show(&r)?;
        }
        self.close_worker_cards(id);
        if let Some(t) = lock(&self.terms).get(id) {
            t.kill();
        }
        Ok(())
    }

    /// Stop a worker and remove its worktree. The branch is deleted only if it is merged.
    pub async fn remove_worker(&self, id: &str) -> RpcResult<()> {
        self.stop_worker(id)?;
        let mut r = self.db.worker(id)?;
        let repo = PathBuf::from(&r.repo);
        if Path::new(&r.w.worktree).exists() {
            git(&repo, &["worktree", "remove", "--force", &r.w.worktree])
                .await
                .map_err(|e| RpcErr::internal(format!("could not remove the worktree: {e}")))?;
        }
        let _ = git(&repo, &["worktree", "prune"]).await;
        let _ = git(&repo, &["branch", "-d", &r.w.branch]).await;
        r.w.status = "stopped".into();
        r.w.status_line = "Removed".into();
        let _ = self.save_and_show(&r);
        self.db.delete_worker(id)?;
        self.hub.changed("workers");
        Ok(())
    }

    // ---- PR cards ----

    fn spawn_pr_check(self: &Arc<Self>, id: &str) {
        let (d, id) = (self.clone(), id.to_string());
        tokio::spawn(async move {
            let _ = d.refresh_pr(&id).await;
        });
    }

    /// Ask `gh` for the PR of a worker's branch and show or refresh its card. `false`: no PR.
    pub async fn refresh_pr(&self, id: &str) -> RpcResult<bool> {
        let mut r = self.db.worker(id)?;
        let cwd = if Path::new(&r.w.worktree).exists() { r.w.worktree.clone() } else { r.repo.clone() };
        let out = tokio::process::Command::new(&self.config.gh_bin)
            .args([
                "pr",
                "view",
                &r.w.branch,
                "--json",
                "number,title,url,state,headRefName,statusCheckRollup",
            ])
            .current_dir(cwd)
            .output()
            .await;
        let Ok(out) = out else { return Ok(false) };
        if !out.status.success() {
            return Ok(false);
        }
        let Some(block) = serde_json::from_slice::<Value>(&out.stdout).ok().and_then(|v| pr_block(&v)) else {
            return Ok(false);
        };
        let Block::Pr { url, state, .. } = &block else { return Ok(false) };
        let (url, state) = (url.clone(), state.clone());
        if r.w.pr_url.as_deref() == Some(url.as_str()) {
            let fresh = block.clone();
            self.edit_blocks(&r.chat_id, &r.message_id, move |b| {
                if matches!(b, Block::Pr { url: u, .. } if *u == url) {
                    *b = fresh.clone();
                }
            })?;
        } else {
            self.push_block(&r.chat_id, &r.message_id, block)?;
            r.w.pr_url = Some(url);
        }
        r.pr_state = state;
        self.db.save_worker(&r)?;
        self.hub.changed("workers");
        Ok(true)
    }
}

pub fn worker_block(w: &Worker) -> Block {
    Block::Worker {
        worker_id: w.id.clone(),
        name: w.name.clone(),
        harness: w.harness.clone(),
        branch: w.branch.clone(),
        status: w.status.clone(),
        status_line: w.status_line.clone(),
    }
}

/// Turn `gh pr view --json …` output into a PR card.
pub fn pr_block(v: &Value) -> Option<Block> {
    let checks = v["statusCheckRollup"]
        .as_array()
        .map(|list| {
            list.iter()
                .map(|c| {
                    let name = c["name"].as_str().or(c["context"].as_str()).unwrap_or("check").to_string();
                    let result = c["conclusion"]
                        .as_str()
                        .filter(|s| !s.is_empty())
                        .or(c["state"].as_str())
                        .unwrap_or("");
                    let status = match result.to_ascii_uppercase().as_str() {
                        "SUCCESS" | "NEUTRAL" | "SKIPPED" => "pass",
                        "FAILURE" | "ERROR" | "CANCELLED" | "TIMED_OUT" | "ACTION_REQUIRED"
                        | "STARTUP_FAILURE" => "fail",
                        _ => "pending",
                    };
                    PrCheck { name, status: status.into() }
                })
                .collect()
        })
        .unwrap_or_default();
    Some(Block::Pr {
        title: v["title"].as_str()?.to_string(),
        url: v["url"].as_str()?.to_string(),
        branch: v["headRefName"].as_str().unwrap_or("").to_string(),
        number: v["number"].as_u64()? as u32,
        state: v["state"].as_str().unwrap_or("open").to_ascii_lowercase(),
        checks,
    })
}

/// Every minute, look for PRs of finished workers and refresh the open ones.
pub fn spawn_pr_poller(d: Arc<Daemon>) {
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(std::time::Duration::from_secs(60));
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            tokio::select! {
                _ = d.shutdown.cancelled() => return,
                _ = tick.tick() => {}
            }
            let day = 24 * 3600 * 1000;
            for r in d.db.workers(None).unwrap_or_default() {
                let recent = r.w.finished_at.is_some_and(|t| d.now() - t < day);
                let watch = match r.pr_state.as_str() {
                    "open" => true,
                    "" => r.w.status == "done" && recent,
                    _ => false,
                };
                if watch {
                    let _ = d.refresh_pr(&r.w.id).await;
                }
            }
        }
    });
}

// ---- project data in the repo ----

impl Daemon {
    /// Write `.bosun/chats/index.json`: which bots and chats belong to this project.
    pub fn write_chat_index(&self, project_id: &str) {
        let Ok(project) = self.db.project(project_id) else { return };
        let Ok(dir) = ensure_project_dir(Path::new(&project.path)) else { return };
        let bots: Vec<Value> = self
            .db
            .bots()
            .unwrap_or_default()
            .iter()
            .filter(|b| b.project_id.as_deref() == Some(project_id))
            .map(|b| json!({ "bot": b.name, "bot_id": b.id, "chat_id": b.chat_id, "host": self.host_info().name }))
            .collect();
        let _ = std::fs::create_dir_all(dir.join("chats"));
        let _ = std::fs::write(
            dir.join("chats/index.json"),
            serde_json::to_string_pretty(&bots).unwrap_or_default(),
        );
    }

    /// What a project bot is told about its project: where it is, its skills, how to use workers.
    pub fn project_context(&self, bot: &Bot) -> String {
        let Some(project) = bot.project_id.as_ref().and_then(|id| self.db.project(id).ok()) else {
            return String::new();
        };
        let mut out = format!(
            "## Your project\n{} at {}. Your memory is the file .bosun/memory/{}.md in the repo.\n\
             Hand code changes to workers: `worker_start` gives an agent its own git worktree and branch \
             (bosun/<name>). You get a report when it finishes; use `worker_read` and `worker_send` to follow up, \
             and `worker_stop` with remove=true when the branch is merged or dropped. Workers only run inside this project.",
            project.name,
            project.path,
            slug(&bot.name)
        );
        out.push_str(&format!(
            "\nAt most {} workers run at once. {}",
            bot.settings.max_workers,
            if bot.settings.workers_open_prs {
                "Workers may open pull requests."
            } else {
                "Workers do not open pull requests: you review their branches first."
            }
        ));
        out
    }
}

// ---- HTTP: agent hooks and the terminal stream ----

async fn worker_hook(
    State(d): State<Arc<Daemon>>,
    UrlPath((token, event)): UrlPath<(String, String)>,
    axum::extract::ConnectInfo(peer): axum::extract::ConnectInfo<std::net::SocketAddr>,
    body: axum::body::Bytes,
) -> Response {
    // Workers run on this machine: nothing else has a reason to call this.
    if !peer.ip().is_loopback() {
        return StatusCode::NOT_FOUND.into_response();
    }
    let body: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    if event == "permission" {
        // The body is what the agent's hook prints: a decision, or nothing.
        return match d.worker_permission(&token, &body).await {
            Ok(Some(decision)) => axum::Json(decision).into_response(),
            Ok(None) => StatusCode::NO_CONTENT.into_response(),
            Err(_) => StatusCode::NOT_FOUND.into_response(),
        };
    }
    match d.worker_event(&token, &event, &body) {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(_) => StatusCode::NOT_FOUND.into_response(),
    }
}

async fn term_ws(
    ws: WebSocketUpgrade,
    State(d): State<Arc<Daemon>>,
    UrlPath(id): UrlPath<String>,
    axum::extract::ConnectInfo(peer): axum::extract::ConnectInfo<std::net::SocketAddr>,
    headers: HeaderMap,
) -> Response {
    let who = crate::rpc::bearer_who(&d, &headers, &peer);
    ws.on_upgrade(move |socket| term_socket(socket, d, id, who, peer.ip().is_loopback()))
}

fn data_frame(kind: u8, seq: u64, bytes: &[u8]) -> WsMessage {
    let mut out = Vec::with_capacity(9 + bytes.len());
    out.push(kind);
    out.extend_from_slice(&seq.to_be_bytes());
    out.extend_from_slice(bytes);
    WsMessage::Binary(out.into())
}

/// The terminal stream. Client first sends `{"token": …}` (unless it sent a bearer header). Then:
/// server → client binary frames `[kind][seq u64 BE][bytes]` with kind 0 = snapshot, 1 = output,
/// 2 = exited (bytes = exit code as text); client → server binary = keys, text = `{"resize":[cols,rows]}`.
async fn term_socket(
    mut socket: WebSocket,
    d: Arc<Daemon>,
    id: String,
    mut who: Option<crate::devices::Who>,
    local_peer: bool,
) {
    // The first message may also carry the client's size, so the snapshot fits its screen.
    let mut size: Option<(u16, u16)> = None;
    if who.is_none() {
        let first = tokio::time::timeout(std::time::Duration::from_secs(10), socket.recv()).await;
        if let Ok(Some(Ok(WsMessage::Text(text)))) = first {
            let v = serde_json::from_str::<Value>(&text).unwrap_or(Value::Null);
            who = v["token"].as_str().and_then(|t| d.check_token(t, local_peer).ok());
            let n = |i: usize| v["resize"][i].as_u64().unwrap_or(0).min(500) as u16;
            size = Some((n(0), n(1))).filter(|(c, r)| *c > 1 && *r > 1);
        }
    }
    let Some(who) = who else {
        let _ = socket.send(WsMessage::Close(None)).await;
        return;
    };
    // A paired device's stream ends when the device is revoked.
    let device = match &who {
        crate::devices::Who::Device(device) => Some((device.clone(), d.device_joined(device))),
        crate::devices::Who::Local => None,
    };
    let revoked = device.as_ref().map(|(_, kick)| kick.clone()).unwrap_or_default();
    term_stream(&mut socket, &d, &id, size, &revoked).await;
    if let Some((device, kick)) = device {
        d.device_left(&device, &kick);
    }
}

async fn term_stream(
    socket: &mut WebSocket,
    d: &Arc<Daemon>,
    id: &str,
    size: Option<(u16, u16)>,
    revoked: &tokio_util::sync::CancellationToken,
) {
    let Some(term) = lock(&d.terms).get(id).cloned() else {
        // Not running: show what it last printed, then say it has ended.
        let last = d.db.worker(id).map(|r| r.w.summary).unwrap_or_default().replace('\n', "\r\n");
        let _ = socket.send(data_frame(0, 0, last.as_bytes())).await;
        let _ = socket.send(data_frame(2, 0, b"0")).await;
        return;
    };
    if let Some((cols, rows)) = size {
        term.resize(cols, rows);
    }
    let (snapshot, mut seq, mut rx) = term.attach();
    if socket.send(data_frame(0, seq, &snapshot)).await.is_err() {
        return;
    }
    loop {
        tokio::select! {
            _ = revoked.cancelled() => return,
            frame = rx.recv() => match frame {
                Ok(Frame::Data { seq: s, bytes }) => {
                    // Frames from before the snapshot are already in it.
                    if s <= seq { continue; }
                    seq = s;
                    if socket.send(data_frame(1, s, &bytes)).await.is_err() { return; }
                }
                Ok(Frame::Exit(code)) => {
                    let _ = socket.send(data_frame(2, seq, code.to_string().as_bytes())).await;
                    return;
                }
                Err(RecvError::Lagged(_)) => {
                    // Too far behind: start again from a fresh snapshot.
                    let (snapshot, s, fresh) = term.attach();
                    seq = s;
                    rx = fresh;
                    if socket.send(data_frame(0, s, &snapshot)).await.is_err() { return; }
                }
                Err(RecvError::Closed) => return,
            },
            msg = socket.recv() => match msg {
                Some(Ok(WsMessage::Binary(bytes))) => term.write(&bytes),
                Some(Ok(WsMessage::Text(text))) => {
                    if let Some(size) = serde_json::from_str::<Value>(&text).ok().and_then(|v| v["resize"].as_array().cloned()) {
                        let n = |i: usize| size.get(i).and_then(Value::as_u64).unwrap_or(0).min(500) as u16;
                        term.resize(n(0), n(1));
                    }
                }
                Some(Ok(_)) => {}
                _ => return,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_claude_workers_permission_hook_is_curl_itself_and_prints_the_answer() {
        let v: Value = serde_json::from_str(&claude_hook_settings()).unwrap();
        let ask = &v["hooks"]["PermissionRequest"][0]["hooks"][0];
        let command = ask["command"].as_str().unwrap();
        // curl must be the hook's own process, or an answer in the terminal leaves the card open.
        assert!(command.starts_with("exec curl "), "{command}");
        assert!(command.contains("\"$BOSUN_WORKER_HOOK/permission\""), "{command}");
        assert!(
            !command.contains(">/dev/null 2>&1") && !command.contains("||"),
            "the answer is its output: {command}"
        );
        assert_eq!(ask["timeout"], ASK_TIMEOUT_SECS);
        assert!(ask.get("async").is_none(), "a decision cannot come from a background hook");
        // The "a tool ran" hooks never hold the agent up.
        for event in ["PostToolUse", "PostToolUseFailure"] {
            assert_eq!(v["hooks"][event][0]["hooks"][0]["async"], true);
        }
    }

    #[test]
    fn a_workers_request_is_described_by_what_it_would_do() {
        let (line, shown) =
            describe_request("Paint", "Bash", &json!({ "command": "npm test", "description": "x" }));
        assert_eq!((line.as_str(), shown.as_str()), ("Worker Paint wants to run a command", "npm test"));
        let (line, shown) =
            describe_request("Paint", "Write", &json!({ "file_path": "/etc/hosts", "content": "x" }));
        assert_eq!((line.as_str(), shown.as_str()), ("Worker Paint wants to change a file", "/etc/hosts"));
        // An unknown tool is named, and its whole input is shown, cut to a size a card can hold.
        let (line, shown) = describe_request("Paint", "mcp__x__send", &json!({ "to": "a".repeat(9000) }));
        assert_eq!(line, "Worker Paint wants to use mcp__x__send");
        assert!(shown.starts_with("{") && shown.chars().count() == 4000);
    }

    #[test]
    fn worker_tasks_carry_the_pull_request_rule() {
        assert_eq!(worker_task("Fix it", "fake", false), "Fix it");
        assert!(worker_task("Fix it", "claude", false).ends_with("do not open a pull request."));
        assert!(worker_task("Fix it", "codex", true).contains("You may push"));
    }

    #[test]
    fn slugs_are_branch_safe() {
        assert_eq!(slug("Fix the Login page!"), "fix-the-login-page");
        assert_eq!(slug("  ../../etc  "), "etc");
        assert_eq!(slug("???"), "work");
    }

    #[test]
    fn gh_json_becomes_a_pr_card() {
        let v: Value = serde_json::from_str(include_str!("../tests/fixtures/gh_pr_view.json")).unwrap();
        let Some(Block::Pr { title, number, state, checks, branch, .. }) = pr_block(&v) else {
            panic!("no card")
        };
        assert_eq!(
            (title.as_str(), number, state.as_str(), branch.as_str()),
            ("Add hello file", 7, "open", "bosun/add-hello")
        );
        let got: Vec<(&str, &str)> = checks.iter().map(|c| (c.name.as_str(), c.status.as_str())).collect();
        assert_eq!(got, [("build", "pass"), ("test", "fail"), ("lint", "pending"), ("ci/deploy", "pass")]);
    }
}
