//! A project's control page: its run commands (programs the owner starts and stops, each in a
//! hidden terminal), its open pull requests as `gh` reports them, and tidying its worktrees.

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use bosun_proto::{CommandState, ProjectPulls, PullCheck, PullRequest};
use serde::Deserialize;
use serde_json::Value;

use crate::error::{RpcErr, RpcResult};
use crate::term::{Spawn, Terminal};
use crate::{Daemon, lock};

/// A run command's latest run. Kept after it ends, so its log and exit code can still be read.
pub struct CommandRun {
    pub term: Arc<Terminal>,
    pub started_at: i64,
    /// The owner stopped it, so a non-zero exit is not a failure.
    pub stopped: AtomicBool,
}

#[derive(Deserialize)]
pub struct CommandP {
    pub project_id: String,
    pub name: String,
    #[serde(default)]
    pub lines: Option<usize>,
}

#[derive(Deserialize)]
pub struct PullsP {
    pub id: String,
    #[serde(default)]
    pub refresh: bool,
}

/// How long a list of pull requests is good for.
const PULLS_FRESH_MS: i64 = 5 * 60 * 1000;

fn key(project_id: &str, name: &str) -> String {
    format!("{project_id}\n{name}")
}

/// What a run command is called: its name, or the command itself when it has none.
fn label(c: &bosun_proto::RunCommand) -> &str {
    if c.name.trim().is_empty() { &c.command } else { &c.name }
}

/// Ports a program says it listens on, read from its output (`http://localhost:5173/`).
pub fn ports_in(text: &str) -> Vec<u16> {
    let mut out: Vec<u16> = vec![];
    for host in ["localhost:", "127.0.0.1:", "0.0.0.0:", "[::1]:", "[::]:"] {
        for (at, _) in text.match_indices(host) {
            let digits: String = text[at + host.len()..].chars().take_while(char::is_ascii_digit).collect();
            if let Ok(port) = digits.parse::<u16>()
                && port > 0
                && !out.contains(&port)
            {
                out.push(port);
            }
        }
    }
    out
}

/// One check of a pull request, from `statusCheckRollup`.
fn pull_check(c: &Value) -> PullCheck {
    let name = c["name"].as_str().or(c["context"].as_str()).unwrap_or("check").to_string();
    let result = c["conclusion"].as_str().filter(|s| !s.is_empty()).or(c["state"].as_str()).unwrap_or("");
    let state = match result.to_ascii_uppercase().as_str() {
        "SUCCESS" | "NEUTRAL" => "pass",
        "SKIPPED" => "skipped",
        "FAILURE" | "ERROR" | "CANCELLED" | "TIMED_OUT" | "ACTION_REQUIRED" | "STARTUP_FAILURE" => "fail",
        _ => "pending",
    };
    let url = c["detailsUrl"].as_str().or(c["targetUrl"].as_str()).filter(|u| !u.is_empty());
    PullCheck { name, state: state.into(), url: url.map(str::to_string) }
}

/// `gh pr list --json …` output as pull requests. `workers` maps a branch to its worker.
pub fn parse_pulls(v: &Value, workers: &[(String, String)]) -> Vec<PullRequest> {
    let Some(list) = v.as_array() else { return vec![] };
    list.iter()
        .filter_map(|p| {
            let checks: Vec<PullCheck> = p["statusCheckRollup"]
                .as_array()
                .map(|l| l.iter().map(pull_check).collect())
                .unwrap_or_default();
            let has = |s: &str| checks.iter().any(|c| c.state == s);
            let checks_state = if has("fail") {
                "failing"
            } else if has("pending") {
                "pending"
            } else if has("pass") {
                "passing"
            } else {
                "none"
            };
            let branch = p["headRefName"].as_str().unwrap_or("").to_string();
            let author = &p["author"];
            Some(PullRequest {
                number: p["number"].as_u64()? as u32,
                title: p["title"].as_str()?.to_string(),
                url: p["url"].as_str()?.to_string(),
                author: author["name"]
                    .as_str()
                    .filter(|n| !n.is_empty())
                    .or(author["login"].as_str())
                    .unwrap_or("")
                    .trim_start_matches("app/")
                    .to_string(),
                draft: p["isDraft"].as_bool().unwrap_or(false),
                checks_state: checks_state.into(),
                checks,
                review: match p["reviewDecision"].as_str().unwrap_or("") {
                    "APPROVED" => "approved",
                    "CHANGES_REQUESTED" => "changes_requested",
                    "REVIEW_REQUIRED" => "review_required",
                    _ => "",
                }
                .into(),
                mergeable: match p["mergeable"].as_str().unwrap_or("") {
                    "MERGEABLE" => "yes",
                    "CONFLICTING" => "conflicts",
                    _ => "unknown",
                }
                .into(),
                updated_at: p["updatedAt"]
                    .as_str()
                    .and_then(|t| chrono::DateTime::parse_from_rfc3339(t).ok())
                    .map(|t| t.timestamp_millis())
                    .unwrap_or(0),
                worker_id: workers.iter().find(|(b, _)| *b == branch).map(|(_, id)| id.clone()),
                branch,
            })
        })
        .collect()
}

impl Daemon {
    /// Every run command of a project and how its latest run stands.
    pub fn list_commands(&self, project_id: &str) -> RpcResult<Vec<CommandState>> {
        let project = self.db.project(project_id)?;
        let runs = lock(&self.commands);
        Ok(project
            .run_commands
            .iter()
            .map(|c| {
                let name = label(c).to_string();
                let run = runs.get(&key(project_id, &name));
                let exit_code = run.and_then(|r| r.term.exit_code());
                let status = match (run, exit_code) {
                    (Some(_), None) => "running",
                    (Some(r), Some(code)) if code != 0 && !r.stopped.load(Ordering::Relaxed) => "failed",
                    _ => "stopped",
                };
                CommandState {
                    name,
                    command: c.command.clone(),
                    status: status.into(),
                    term_id: run.map(|r| r.term.id.clone()),
                    started_at: run.map(|r| r.started_at),
                    exit_code,
                    // Only a running command has ports worth opening.
                    ports: run
                        .filter(|_| status == "running")
                        .map(|r| ports_in(&r.term.text(400)))
                        .unwrap_or_default(),
                }
            })
            .collect())
    }

    /// Start a run command in a hidden terminal, in the project's folder, through the owner's
    /// login shell (so their PATH is there).
    pub fn start_command(self: &Arc<Self>, p: CommandP) -> RpcResult<CommandState> {
        let project = self.db.project(&p.project_id)?;
        let command = project
            .run_commands
            .iter()
            .find(|c| label(c) == p.name)
            .ok_or_else(|| RpcErr::not_found("run command"))?;
        let k = key(&p.project_id, &p.name);
        if lock(&self.commands).get(&k).is_some_and(|r| r.term.exit_code().is_none()) {
            return Err(RpcErr::refused(format!("{} is running already", p.name)));
        }
        let shell = std::env::var("SHELL").ok().filter(|s| !s.is_empty()).unwrap_or_else(|| "/bin/sh".into());
        let id = crate::db::new_id("cmd");
        let term = Terminal::spawn(
            &id,
            Spawn {
                program: &shell,
                args: &["-lc".to_string(), command.command.clone()],
                cwd: Path::new(&project.path),
                env: &[],
                env_remove: &[],
                cols: 120,
                rows: 40,
            },
        )
        .map_err(|e| RpcErr::internal(format!("could not start {}: {e}", p.name)))?;
        lock(&self.terms).insert(id, term.clone());
        let run = CommandRun { term: term.clone(), started_at: self.now(), stopped: AtomicBool::new(false) };
        if let Some(old) = lock(&self.commands).insert(k, run) {
            lock(&self.terms).remove(&old.term.id);
        }
        let topic = format!("commands:{}", p.project_id);
        self.hub.changed(topic.clone());
        // Tell the app when it says where it listens (so "Open" appears by itself), and when it
        // ends, however it ends.
        let d = Arc::downgrade(self);
        tokio::spawn(async move {
            let ended = term.wait();
            tokio::pin!(ended);
            let mut ports: Vec<u16> = vec![];
            // Looked at often while it starts, then every few seconds for as long as it runs.
            let mut looks = 0u32;
            loop {
                let pause = if looks < 200 { 300 } else { 3000 };
                looks = looks.saturating_add(1);
                tokio::select! {
                    _ = &mut ended => break,
                    () = tokio::time::sleep(std::time::Duration::from_millis(pause)) => {}
                }
                let now = ports_in(&term.text(400));
                if now != ports {
                    ports = now;
                    match d.upgrade() {
                        Some(d) => d.hub.changed(topic.clone()),
                        None => return,
                    }
                }
            }
            if let Some(d) = d.upgrade() {
                d.hub.changed(topic);
            }
        });
        self.command_state(&p.project_id, &p.name)
    }

    pub fn stop_command(&self, p: CommandP) -> RpcResult<CommandState> {
        if let Some(run) = lock(&self.commands).get(&key(&p.project_id, &p.name)) {
            run.stopped.store(true, Ordering::Relaxed);
            run.term.kill();
        }
        self.command_state(&p.project_id, &p.name)
    }

    /// The end of a run command's output, as plain text.
    pub fn command_log(&self, p: CommandP) -> RpcResult<String> {
        self.db.project(&p.project_id)?;
        let runs = lock(&self.commands);
        Ok(runs
            .get(&key(&p.project_id, &p.name))
            .map(|r| r.term.text(p.lines.unwrap_or(200)))
            .unwrap_or_default())
    }

    fn command_state(&self, project_id: &str, name: &str) -> RpcResult<CommandState> {
        self.list_commands(project_id)?
            .into_iter()
            .find(|c| c.name == name)
            .ok_or_else(|| RpcErr::not_found("run command"))
    }

    /// Stop a project's run commands and forget them (the project is going away).
    pub fn drop_commands(&self, project_id: &str) {
        let prefix = key(project_id, "");
        let mut runs = lock(&self.commands);
        let gone: Vec<String> = runs.keys().filter(|k| k.starts_with(&prefix)).cloned().collect();
        for k in gone {
            if let Some(run) = runs.remove(&k) {
                run.term.kill();
                lock(&self.terms).remove(&run.term.id);
            }
        }
    }

    /// The project's open pull requests, as `gh` lists them. Kept for five minutes; `refresh`
    /// asks again now. Only reads.
    pub async fn project_pulls(&self, p: PullsP) -> RpcResult<ProjectPulls> {
        let project = self.db.project(&p.id)?;
        let now = self.now();
        if !p.refresh
            && let Some(kept) = lock(&self.pulls).get(&p.id)
            && now - kept.fetched_at < PULLS_FRESH_MS
        {
            // The pull requests are kept; which worker owns each branch is read fresh, so a worker
            // started after the last `gh` call still shows on its pull request.
            let mut kept = kept.clone();
            let workers = self.db.workers(None)?;
            for pull in &mut kept.pulls {
                pull.worker_id = workers
                    .iter()
                    .find(|r| r.w.project_id == project.id && r.w.branch == pull.branch)
                    .map(|r| r.w.id.clone());
            }
            return Ok(kept);
        }
        if self.config.demo {
            let workers: Vec<(String, String)> = self
                .db
                .workers(None)?
                .into_iter()
                .filter(|r| r.w.project_id == project.id)
                .map(|r| (r.w.branch, r.w.id))
                .collect();
            let v = crate::demo::pulls(&self.db, &project.id);
            return Ok(ProjectPulls { pulls: parse_pulls(&v, &workers), fetched_at: now, error: None });
        }
        let out = tokio::process::Command::new(&self.config.gh_bin)
            .args([
                "pr",
                "list",
                "--state",
                "open",
                "--limit",
                "50",
                "--json",
                "number,title,headRefName,author,url,isDraft,statusCheckRollup,reviewDecision,mergeable,updatedAt",
            ])
            .current_dir(&project.path)
            .env("GH_PROMPT_DISABLED", "1")
            .env("NO_COLOR", "1")
            .stdin(std::process::Stdio::null())
            .output()
            .await;
        let workers: Vec<(String, String)> = self
            .db
            .workers(None)?
            .into_iter()
            .filter(|r| r.w.project_id == project.id)
            .map(|r| (r.w.branch, r.w.id))
            .collect();
        let mut result = ProjectPulls { pulls: vec![], fetched_at: now, error: None };
        match out {
            Err(_) => result.error = Some("The gh program is not installed on this host.".into()),
            Ok(out) if !out.status.success() => {
                let said = String::from_utf8_lossy(&out.stderr);
                let line =
                    said.lines().find(|l| !l.trim().is_empty()).unwrap_or("gh could not list pull requests");
                // gh's usual refusals in plain words; anything else as gh said it.
                result.error = Some(if said.contains("auth login") {
                    "Not signed in to GitHub: run gh auth login on this host.".into()
                } else if said.contains("no git remotes") || said.contains("known GitHub host") {
                    "This project has no GitHub remote.".into()
                } else {
                    line.trim().to_string()
                });
            }
            Ok(out) => match serde_json::from_slice::<Value>(&out.stdout) {
                Ok(v) => result.pulls = parse_pulls(&v, &workers),
                Err(_) => result.error = Some("gh gave an answer Bosun could not read.".into()),
            },
        }
        lock(&self.pulls).insert(p.id, result.clone());
        Ok(result)
    }

    /// Forget worktrees whose folders are gone (`git worktree prune`). Gives how many.
    pub async fn prune_worktrees(&self, project_id: &str) -> RpcResult<u32> {
        let project = self.db.project(project_id)?;
        let dir = Path::new(&project.path);
        let stale =
            self.project_status(project_id).await?.worktrees.iter().filter(|t| t.stale).count() as u32;
        crate::git::git(dir, &["worktree", "prune"]).await.map_err(RpcErr::refused)?;
        self.hub.changed(format!("git:{project_id}"));
        Ok(stale)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ports_are_read_from_output() {
        let text = "  VITE v8 ready\n  ➜  Local:   http://localhost:5173/\n  ➜  Network: http://0.0.0.0:5173/\nAPI on 127.0.0.1:8080, metrics [::1]:9090\nlocalhost:notaport localhost:0 localhost:99999";
        assert_eq!(ports_in(text), [5173, 8080, 9090]);
        assert!(ports_in("nothing here").is_empty());
    }

    #[test]
    fn recorded_gh_output_becomes_pull_requests() {
        let v: Value = serde_json::from_str(include_str!("../tests/fixtures/gh_pr_list.json")).unwrap();
        let pulls = parse_pulls(&v, &[("bosun/search".into(), "wrk_1".into())]);
        type Row<'a> = (u32, &'a str, &'a str, &'a str, bool, &'a str, &'a str, &'a str);
        let got: Vec<Row> = pulls
            .iter()
            .map(|p| {
                (
                    p.number,
                    p.branch.as_str(),
                    p.author.as_str(),
                    p.checks_state.as_str(),
                    p.draft,
                    p.review.as_str(),
                    p.mergeable.as_str(),
                    p.worker_id.as_deref().unwrap_or(""),
                )
            })
            .collect();
        assert_eq!(
            got,
            [
                (42, "bosun/search", "Mira Chen", "passing", false, "approved", "yes", "wrk_1"),
                (41, "feature/export", "dependabot", "failing", true, "changes_requested", "conflicts", ""),
                (40, "docs/readme", "sam", "none", false, "", "unknown", ""),
            ]
        );
        let checks: Vec<(&str, &str, Option<&str>)> =
            pulls[0].checks.iter().map(|c| (c.name.as_str(), c.state.as_str(), c.url.as_deref())).collect();
        assert_eq!(
            checks,
            [
                ("test", "pass", Some("https://github.com/example/harbor/actions/runs/1")),
                ("lint", "skipped", None),
                ("deploy/preview", "pass", Some("https://preview.example.invalid/42")),
            ]
        );
        assert_eq!(pulls[1].checks[1].state, "pending");
        assert_eq!(pulls[0].updated_at, 1_796_895_000_000);
        assert!(parse_pulls(&serde_json::json!({"message": "nope"}), &[]).is_empty());
    }
}
