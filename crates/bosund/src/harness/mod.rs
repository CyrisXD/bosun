//! Agent harnesses: the coding-agent CLIs that do a bot's thinking.
//!
//! A harness runs one chat turn in structured (non-interactive) mode and reports what happens as
//! [`HarnessEvent`]s. Interactive runs in a terminal (workers) live in the `workers` module.

pub mod antigravity;
pub mod claude;
pub mod codex;
pub mod pi;

use std::path::PathBuf;
use std::sync::Arc;

use async_trait::async_trait;
use bosun_proto::Usage;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use crate::Daemon;
use crate::error::{RpcErr, RpcResult};

/// Everything a harness needs to run one turn.
#[derive(Debug, Clone)]
pub struct TurnRequest {
    pub prompt: String,
    pub system_prompt: String,
    /// Session to resume, if this chat already has one with this harness and account.
    pub session_id: Option<String>,
    pub model: Option<String>,
    /// Thinking effort: "low", "medium" or "high".
    pub effort: Option<String>,
    /// More MCP servers for this bot, next to Bosun's own.
    pub extra_mcp: Vec<bosun_proto::McpServer>,
    pub cwd: PathBuf,
    /// Config dir of the account to run as (`CLAUDE_CONFIG_DIR` / `CODEX_HOME`). `None` = the user's default.
    pub account_dir: Option<PathBuf>,
    /// More environment for the CLI: where an API-key account's model calls go, and the turn's
    /// token for them.
    pub env: Vec<(String, String)>,
    /// The Bosun MCP endpoint for this turn (the turn's token is in the URL).
    pub mcp_url: String,
    /// Give the agent only Bosun's and the project's tools, not the user's global ones.
    pub isolated: bool,
    /// The bot is in Auto approval mode: the harness's own reviewer decides tool calls (Claude
    /// Code's auto mode, Codex's auto review). What it still asks about reaches `approver` or
    /// Bosun's permission tool and becomes a card.
    pub auto_review: bool,
    /// Tools on the bot's block list. Claude Code is told not to use them at all, so its own
    /// auto mode cannot allow them either.
    pub blocked_tools: Vec<String>,
    /// Folders outside `cwd` the agent may read (not write) without asking: the bot's own skills.
    pub read_dirs: Vec<PathBuf>,
    /// The bot's skills laid out as a Claude Code plugin (`.claude-plugin/` and `skills/<name>`):
    /// Claude Code loads it with `--plugin-dir`. `None`: no skills.
    pub skills_plugin: Option<PathBuf>,
    /// Each skill's folder in that layout, for agents that take them one by one (Pi's `--skill`).
    pub skills: Vec<PathBuf>,
    /// Scratch dir for config files the harness needs.
    pub scratch: PathBuf,
    pub cancel: CancellationToken,
    /// Asks whether the agent may use a tool, for harnesses that ask over their own protocol
    /// (Codex). Claude Code asks through Bosun's MCP server instead. `None` = say no.
    pub approver: Option<Approver>,
    /// Puts a question of the agent's to the owner as a card, for harnesses whose agent asks
    /// over their own protocol (Codex). `None` = nobody answers.
    pub asker: Option<Asker>,
    /// Pi on an API or local account: the provider its extension adds, through Bosun's proxy.
    pub pi_api: Option<pi::PiApi>,
    /// Codex on an API or local account: its provider settings as `-c key=value` pairs (values
    /// in TOML). A VM has no `CODEX_HOME` of the account's, so they go in the arguments too.
    pub codex_config: Vec<(String, String)>,
    /// Sandboxed: the wall the CLI runs inside. `None`: it runs on the host as the owner.
    pub fence: Option<Arc<crate::isolation::Fence>>,
}

impl TurnRequest {
    /// Put the command inside the run's fence, if it has one. Call it after the program,
    /// arguments and environment are set, before the folder and pipes.
    pub fn fence_in(&self, cmd: &mut tokio::process::Command) -> Result<(), HarnessError> {
        match &self.fence {
            Some(f) => f.apply(cmd).map_err(|e| HarnessError::new(FailKind::Other, e)),
            None => Ok(()),
        }
    }
}

pub type ApprovalFuture = std::pin::Pin<Box<dyn std::future::Future<Output = (bool, String)> + Send>>;

/// Decides one tool call: `(tool, input)` to `(allowed, reason when not)`. It may take as long as
/// the owner takes to answer a card.
#[derive(Clone)]
pub struct Approver(pub Arc<dyn Fn(String, serde_json::Value) -> ApprovalFuture + Send + Sync>);

impl std::fmt::Debug for Approver {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Approver")
    }
}

pub type AskFuture = std::pin::Pin<Box<dyn std::future::Future<Output = Option<String>> + Send>>;

/// Asks the owner one question: `(question, options)` to the option picked, or `None` when
/// nobody picked one. It may take as long as the owner takes to answer a card.
#[derive(Clone)]
pub struct Asker(pub Arc<dyn Fn(String, Vec<String>) -> AskFuture + Send + Sync>);

impl std::fmt::Debug for Asker {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Asker")
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum HarnessEvent {
    Session(String),
    /// More reply text (append).
    Text(String),
    ToolStep {
        name: String,
        summary: String,
    },
    /// Tokens (and cost, if the CLI knows it) of the turn, or of one model within it.
    Usage(Usage),
    /// The prompt size of the latest model call (input + cache read + cache write): how big the
    /// session's context is now. A turn's `Usage` adds up every call, so it can't tell.
    Context(i64),
    /// What the CLI says about the account's usage limit.
    Limit {
        used_percent: Option<f64>,
        resets_at: Option<i64>,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub enum FailKind {
    /// The account is out of quota; another account may work.
    UsageLimit,
    /// The CLI is not signed in.
    Auth,
    /// The CLI is not installed.
    Missing,
    /// The session to resume is gone (it was made elsewhere, like before the bot moved into its VM).
    LostSession,
    Cancelled,
    Other,
}

#[derive(Debug, Clone)]
pub struct HarnessError {
    pub kind: FailKind,
    pub message: String,
}

impl HarnessError {
    pub fn new(kind: FailKind, message: impl Into<String>) -> Self {
        Self { kind, message: message.into() }
    }
    /// Classify an error message from a CLI.
    pub fn classify(message: impl Into<String>) -> Self {
        let message = message.into();
        let m = message.to_lowercase();
        let kind = if m.contains("usage limit")
            || m.contains("rate limit")
            || m.contains("hit your limit")
            || m.contains("quota")
        {
            FailKind::UsageLimit
        } else if m.contains("no conversation found") {
            FailKind::LostSession
        } else if m.contains("not logged in")
            || m.contains("please run /login")
            || m.contains("unauthorized")
            || m.contains("invalid api key")
            || m.contains("authentication")
        {
            FailKind::Auth
        } else {
            FailKind::Other
        };
        Self { kind, message }
    }
}

#[async_trait]
pub trait Harness: Send + Sync {
    fn name(&self) -> &str;
    /// Run one turn to the end, sending events as they happen.
    async fn run_turn(
        &self,
        req: TurnRequest,
        events: mpsc::Sender<HarnessEvent>,
    ) -> Result<(), HarnessError>;
}

/// Keep the last lines of a process's stderr for error messages.
pub(crate) fn tail(text: &str, lines: usize) -> String {
    let all: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    all[all.len().saturating_sub(lines)..].join("\n")
}

/// One line that says what a tool call does, for the folded tool list.
pub(crate) fn summarize_input(input: &serde_json::Value) -> String {
    let pick = [
        "command",
        "file_path",
        "path",
        "pattern",
        "url",
        "query",
        "description",
        "title",
        "question",
        "name",
    ];
    let s =
        pick.iter().find_map(|k| input.get(k).and_then(|v| v.as_str())).map(str::to_string).unwrap_or_else(
            || match input {
                serde_json::Value::Object(m) if m.is_empty() => String::new(),
                other => other.to_string(),
            },
        );
    let line = s.lines().next().unwrap_or("").to_string();
    if line.chars().count() > 100 { line.chars().take(99).collect::<String>() + "…" } else { line }
}

impl Daemon {
    /// The harness called `name`: "claude", "codex", "pi", "antigravity", or "fake" when a fake binary is configured.
    pub fn harness(&self, name: &str) -> RpcResult<Arc<dyn Harness>> {
        // A demo's bots say Claude Code or Codex, but every turn is the fake agent.
        let name = if self.config.demo { "fake" } else { name };
        match name {
            "claude" => Ok(Arc::new(claude::ClaudeHarness::new("claude", self.agent_bin("claude")))),
            "codex" => Ok(Arc::new(codex::CodexHarness::new(self.agent_bin("codex")))),
            "pi" => Ok(Arc::new(pi::PiHarness::new(self.agent_bin("pi")))),
            "antigravity" => {
                Ok(Arc::new(antigravity::AntigravityHarness::new(self.agent_bin("antigravity"))))
            }
            "fake" => match &self.config.fake_harness {
                Some(bin) => Ok(Arc::new(claude::ClaudeHarness::new("fake", bin.clone()))),
                None => Err(RpcErr::invalid("the fake harness is not configured")),
            },
            other => Err(RpcErr::invalid(format!("unknown harness {other}"))),
        }
    }

    /// The models an agent can run, from the agent itself. Pi lists what its sign-ins and keys
    /// allow; the others have no such list (the app offers the price table's). `None`: the agent
    /// is not installed. Kept five minutes (thirty seconds when empty); calls at the same time
    /// share one run.
    pub async fn harness_models(&self, harness: &str) -> Option<Vec<bosun_proto::ServedModel>> {
        if !matches!(harness, "pi" | "antigravity") || self.config.demo {
            return Some(vec![]);
        }
        type Kept = std::collections::HashMap<
            (String, PathBuf),
            (std::time::Instant, Option<Vec<bosun_proto::ServedModel>>),
        >;
        static KEPT: std::sync::LazyLock<tokio::sync::Mutex<Kept>> =
            std::sync::LazyLock::new(Default::default);
        let mut kept = KEPT.lock().await;
        let bin = self.agent_bin(harness);
        // By agent as well as program: one program can stand in for two agents (the tests' does).
        let key = (harness.to_string(), bin.clone());
        if let Some((at, list)) = kept.get(&key) {
            let full = list.as_ref().is_some_and(|l| !l.is_empty());
            let ttl = std::time::Duration::from_secs(if full { 300 } else { 30 });
            if at.elapsed() < ttl {
                return list.clone();
            }
        }
        let list = match harness {
            "antigravity" => antigravity::list_models(&bin, None).await,
            _ => pi::list_models(&bin, None).await,
        };
        kept.insert(key, (std::time::Instant::now(), list.clone()));
        list
    }

    pub fn harness_names(&self) -> Vec<&'static str> {
        let mut names = vec!["claude", "codex", "pi", "antigravity"];
        if self.config.fake_harness.is_some() {
            names.push("fake");
        }
        names
    }
}
