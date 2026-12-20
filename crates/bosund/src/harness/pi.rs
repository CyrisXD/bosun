//! Pi (`pi --mode json`): one process per turn, its JSON event stream read line by line.
//!
//! Pi has no MCP flag and asks no one before a tool call, so Bosun gives it a small extension for
//! the turn (`-e`): it registers Bosun's MCP server and the bot's others, sends Bash, Edit and
//! Write calls to Bosun's `approval_prompt` tool (the one Claude Code asks), and, on an API or
//! local account, adds a provider whose calls go through Bosun's proxy. What the extension needs
//! is in a 0600 file it reads, named by `BOSUN_PI_CONFIG`; nothing of it is in the arguments.

use std::path::PathBuf;
use std::process::Stdio;

use async_trait::async_trait;
use bosun_proto::Usage;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, BufReader};
use tokio::sync::mpsc;

use super::{FailKind, Harness, HarnessError, HarnessEvent, TurnRequest, summarize_input, tail};

pub struct PiHarness {
    bin: PathBuf,
}

impl PiHarness {
    pub fn new(bin: PathBuf) -> Self {
        Self { bin }
    }
}

/// Where an API or local account's model calls go for Pi: Bosun's proxy for that account.
#[derive(Debug, Clone)]
pub struct PiApi {
    /// The proxy's address for the account, without `/v1`.
    pub base: String,
    /// "anthropic-messages" or "openai-responses".
    pub api: &'static str,
    pub model: String,
    pub context: Option<i64>,
    /// The turn's token, the key Pi sends to the proxy.
    pub token: String,
    /// The model thinks: false for a local model whose server says it does not.
    pub reasoning: bool,
    /// The model takes pictures.
    pub images: bool,
}

/// The API Pi speaks to a provider: Anthropic's own, OpenAI's Responses, or chat completions
/// (OpenRouter, any compatible server, and the model servers on this computer).
pub fn api_for(provider: &str) -> &'static str {
    match provider {
        "anthropic" => "anthropic-messages",
        "openai" => "openai-responses",
        _ => "openai-completions",
    }
}

/// The extension Bosun loads into Pi for a turn. Plain JavaScript: Pi loads it as it is.
pub const EXTENSION: &str = include_str!("pi_extension.js");

/// Bosun's names for Pi's built-in tools (Claude Code's), and Pi's.
const BUILTIN: &[(&str, &str)] = &[
    ("Bash", "bash"),
    ("Edit", "edit"),
    ("Write", "write"),
    ("Read", "read"),
    ("Grep", "grep"),
    ("Glob", "find"),
    ("LS", "ls"),
];

/// A blocked tool as Pi names it: its own name for a built-in, `mcp__<server>__<tool>` with the
/// server's name the way Pi writes it (anything but letters, digits and `_` made `_`).
pub fn pi_tool_name(rule: &str) -> String {
    if let Some((_, pi)) = BUILTIN.iter().find(|(b, _)| *b == rule) {
        return pi.to_string();
    }
    if let Some(rest) = rule.strip_prefix("mcp__")
        && let Some((server, tool)) = rest.split_once("__")
    {
        let server: String =
            server.chars().map(|c| if c.is_ascii_alphanumeric() || c == '_' { c } else { '_' }).collect();
        return format!("mcp__{server}__{tool}");
    }
    rule.to_string()
}

/// Turns Pi's JSON lines into harness events.
#[derive(Default)]
pub struct JsonParser {
    any_text: bool,
    /// The text block being streamed got deltas, so its end is not sent again.
    streamed: bool,
    pub settled: bool,
    pub error: Option<String>,
}

impl JsonParser {
    pub fn line(&mut self, line: &str) -> Vec<HarnessEvent> {
        let Ok(v) = serde_json::from_str::<Value>(line) else { return vec![] };
        let mut out = vec![];
        match v["type"].as_str().unwrap_or("") {
            "session" => {
                if let Some(id) = v["id"].as_str() {
                    out.push(HarnessEvent::Session(id.to_string()));
                }
            }
            "message_update" => {
                let e = &v["assistantMessageEvent"];
                match e["type"].as_str().unwrap_or("") {
                    "text_start" => {
                        if self.any_text {
                            out.push(HarnessEvent::Text("\n\n".into()));
                        }
                        self.streamed = false;
                    }
                    "text_delta" => {
                        if let Some(t) = e["delta"].as_str().filter(|t| !t.is_empty()) {
                            self.any_text = true;
                            self.streamed = true;
                            out.push(HarnessEvent::Text(t.to_string()));
                        }
                    }
                    "text_end" if !self.streamed => {
                        if let Some(t) = e["content"].as_str().filter(|t| !t.is_empty()) {
                            self.any_text = true;
                            out.push(HarnessEvent::Text(t.to_string()));
                        }
                    }
                    _ => {}
                }
            }
            "tool_execution_start" => {
                let name = v["toolName"].as_str().unwrap_or("tool").to_string();
                out.push(HarnessEvent::ToolStep { summary: summarize_input(&v["args"]), name });
            }
            "message_end" if v["message"]["role"] == "assistant" => {
                let m = &v["message"];
                if let Some(u) = usage_of(m) {
                    out.push(HarnessEvent::Usage(u));
                }
                if matches!(m["stopReason"].as_str(), Some("error")) {
                    let msg = m["errorMessage"].as_str().unwrap_or("the model call failed");
                    self.error = Some(msg.to_string());
                }
            }
            "auto_retry_end" if v["success"] == false => {
                self.error = Some(v["finalError"].as_str().unwrap_or("the model call failed").to_string());
            }
            "agent_settled" => {
                self.settled = true;
                if v["aborted"] == true && self.error.is_none() {
                    self.error = Some("stopped".into());
                }
            }
            _ => {}
        }
        out
    }
}

/// An assistant message's tokens and cost, as Pi reports them.
fn usage_of(m: &Value) -> Option<Usage> {
    let u = &m["usage"];
    let n = |k: &str| u[k].as_i64().unwrap_or(0);
    let (input, output, cache_read, cache_write) = (n("input"), n("output"), n("cacheRead"), n("cacheWrite"));
    if input + output + cache_read + cache_write == 0 {
        return None;
    }
    let model = match (m["provider"].as_str(), m["model"].as_str()) {
        (Some(p), Some(id)) if p != "bosun" => Some(format!("{p}/{id}")),
        (_, Some(id)) => Some(id.to_string()),
        _ => None,
    };
    Some(Usage {
        input_tokens: input,
        output_tokens: output,
        cache_read_tokens: cache_read,
        cache_write_tokens: cache_write,
        // Pi prices a call from its own catalog; zero means it did not know.
        cost_usd: u["cost"]["total"].as_f64().filter(|c| *c > 0.0),
        model,
    })
}

/// Bosun's effort words as Pi's thinking levels.
fn thinking(effort: &str) -> &str {
    match effort {
        "low" | "medium" | "high" | "xhigh" | "max" | "minimal" | "off" => effort,
        _ => "medium",
    }
}

#[async_trait]
impl Harness for PiHarness {
    fn name(&self) -> &str {
        "pi"
    }

    async fn run_turn(
        &self,
        req: TurnRequest,
        events: mpsc::Sender<HarnessEvent>,
    ) -> Result<(), HarnessError> {
        let fail = |e: std::io::Error| HarnessError::new(FailKind::Other, e.to_string());
        std::fs::create_dir_all(&req.scratch).map_err(fail)?;
        // The extension and what it reads: the turn's MCP address (its token) and the bot's
        // servers with their variables, so readable by this user only.
        let servers: Vec<Value> = req
            .extra_mcp
            .iter()
            .map(|m| {
                let config = if m.url.is_empty() {
                    let env: serde_json::Map<String, Value> =
                        m.env.iter().map(|v| (v.name.clone(), Value::String(v.value.clone()))).collect();
                    json!({ "command": "sh", "args": ["-c", m.command], "env": env })
                } else {
                    let headers: serde_json::Map<String, Value> =
                        m.headers.iter().map(|v| (v.name.clone(), Value::String(v.value.clone()))).collect();
                    json!({ "url": m.url, "headers": headers })
                };
                json!({ "name": m.name, "config": config })
            })
            .collect();
        let provider = req.pi_api.as_ref().map(|a| {
            let base = if a.api.starts_with("openai") { format!("{}/v1", a.base) } else { a.base.clone() };
            json!({ "base_url": base, "api": a.api, "model": a.model, "context": a.context, "token": a.token, "images": a.images, "reasoning": a.reasoning })
        });
        let config = json!({
            "mcp_url": req.mcp_url,
            "servers": servers,
            "provider": provider,
            "isolated": req.isolated,
        });
        // In a VM this machine's addresses (Bosun's proxy) are reached by its name for the host.
        let in_vm = req.fence.as_ref().is_some_and(|f| f.vm.is_some());
        let config = if in_vm { crate::vm::to_guest(&config.to_string()) } else { config.to_string() };
        let ext_file = req.scratch.join("bosun-pi.js");
        let config_file = req.scratch.join("bosun-pi.json");
        let system_file = req.scratch.join("bosun-pi-system.md");
        write_private(&ext_file, EXTENSION).map_err(fail)?;
        write_private(&config_file, &config).map_err(fail)?;
        // A file, not the text: Pi reads a value that names a file as that file.
        let mut system = req.system_prompt.clone();
        if req.isolated {
            // Isolated: not the owner's own AGENTS.md, but still the project's.
            if let Ok(text) = std::fs::read_to_string(req.cwd.join("AGENTS.md")) {
                system.push_str("\n\n## The project's AGENTS.md\n");
                system.push_str(&text);
            }
        }
        write_private(&system_file, &system).map_err(fail)?;

        let mut cmd = tokio::process::Command::new(&self.bin);
        cmd.args(["--mode", "json"])
            .arg("-e")
            .arg(&ext_file)
            .arg("--append-system-prompt")
            .arg(&system_file)
            // No project-local extensions or MCP servers load without the owner's trust.
            .arg("--no-approve")
            .arg("--offline");
        if let Some(sid) = &req.session_id {
            cmd.args(["--session-id", sid]);
        }
        match (&req.pi_api, &req.model) {
            (Some(a), _) => {
                cmd.args(["--model", &format!("bosun/{}", a.model)]);
            }
            (None, Some(model)) => {
                cmd.args(["--model", model]);
            }
            _ => {}
        }
        if let Some(effort) = &req.effort {
            cmd.args(["--thinking", thinking(effort)]);
        }
        if !req.blocked_tools.is_empty() {
            let names: Vec<String> = req.blocked_tools.iter().map(|t| pi_tool_name(t)).collect();
            cmd.arg(format!("--exclude-tools={}", names.join(",")));
        }
        if req.isolated {
            // Only Bosun's extension: none of the owner's own, and no skills or prompts of theirs.
            // `--no-extensions` turns off the built-in MCP support too; Bosun's tools need it.
            cmd.args([
                "--no-extensions",
                "--no-skills",
                "--no-prompt-templates",
                "--no-context-files",
                "-e",
                "builtin:mcp",
            ]);
        }
        // The bot's skills (these load even with `--no-skills`, which only stops discovery).
        for skill in &req.skills {
            cmd.arg("--skill").arg(skill);
        }
        if in_vm {
            // Its own settings and sign-ins, kept with the VM's state.
            cmd.arg("--agent-dir").arg("/bosun-state/pi");
        } else if let Some(dir) = &req.account_dir {
            cmd.arg("--agent-dir").arg(dir);
        }
        cmd.env("BOSUN_PI_CONFIG", &config_file);
        cmd.envs(req.env.iter().map(|(k, v)| (k.as_str(), v.as_str())));
        req.fence_in(&mut cmd)?;
        cmd.current_dir(&req.cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);

        let mut child = cmd.spawn().map_err(|e| {
            let kind =
                if e.kind() == std::io::ErrorKind::NotFound { FailKind::Missing } else { FailKind::Other };
            HarnessError::new(kind, format!("could not start {}: {e}", self.bin.display()))
        })?;
        // The prompt on stdin: as an argument, one starting with "@" would be read as a file.
        if let Some(mut stdin) = child.stdin.take() {
            use tokio::io::AsyncWriteExt;
            let prompt = req.prompt.clone();
            tokio::spawn(async move {
                let _ = stdin.write_all(prompt.as_bytes()).await;
            });
        }
        let stdout = child.stdout.take().ok_or_else(|| HarnessError::new(FailKind::Other, "no stdout"))?;
        let mut stderr =
            child.stderr.take().ok_or_else(|| HarnessError::new(FailKind::Other, "no stderr"))?;
        let stderr_task = tokio::spawn(async move {
            let mut buf = String::new();
            let _ = stderr.read_to_string(&mut buf).await;
            buf
        });

        let mut parser = JsonParser::default();
        // Split on LF only: Pi's strings may hold Unicode line separators.
        let mut lines = BufReader::new(stdout).split(b'\n');
        loop {
            let line = tokio::select! {
                l = lines.next_segment() => l,
                _ = req.cancel.cancelled() => {
                    let _ = child.kill().await;
                    return Err(HarnessError::new(FailKind::Cancelled, "stopped"));
                }
            };
            let Ok(Some(bytes)) = line else { break };
            let text = String::from_utf8_lossy(&bytes);
            for event in parser.line(text.trim_end_matches('\r')) {
                let _ = events.send(event).await;
            }
            if parser.settled {
                break;
            }
        }
        let _ = tokio::time::timeout(std::time::Duration::from_secs(10), child.wait()).await;
        let _ = child.kill().await;
        match (parser.settled, parser.error) {
            (true, None) => Ok(()),
            (_, Some(e)) if e == "stopped" => Err(HarnessError::new(FailKind::Cancelled, e)),
            (_, Some(e)) => Err(HarnessError::classify(e)),
            (false, None) => {
                let err = stderr_task.await.unwrap_or_default();
                let msg = tail(&err, 6);
                Err(HarnessError::classify(if msg.is_empty() {
                    "Pi stopped without finishing the turn".to_string()
                } else {
                    msg
                }))
            }
        }
    }
}

/// Pi's `--list-models` table: the models it can run with the sign-ins and keys it has, as
/// `provider/id` with their context and whether they take pictures.
pub fn parse_model_list(text: &str) -> Vec<bosun_proto::ServedModel> {
    let size = |s: &str| -> Option<i64> {
        let (n, mul) = match s.chars().last()? {
            'K' => (&s[..s.len() - 1], 1e3),
            'M' => (&s[..s.len() - 1], 1e6),
            _ => (s, 1.0),
        };
        n.parse::<f64>().ok().map(|n| (n * mul).round() as i64).filter(|n| *n > 0)
    };
    text.lines()
        .filter_map(|line| {
            let cols: Vec<&str> = line.split_whitespace().collect();
            // provider, model, context, max-out, thinking, images
            // Only rows of the table: anything else Pi prints (a warning) is not a model.
            let yes_no = |c: &str| c == "yes" || c == "no";
            if cols.len() != 6
                || cols[0] == "provider"
                || cols[0].contains(':')
                || !yes_no(cols[4])
                || !yes_no(cols[5])
            {
                return None;
            }
            Some(bosun_proto::ServedModel {
                id: format!("{}/{}", cols[0], cols[1]),
                context: size(cols[2]),
                images: cols[5] == "yes",
                efforts: if cols[4] == "yes" { crate::choices::levels("pi") } else { vec![] },
                ..crate::choices::served("")
            })
        })
        .collect()
}

/// Ask Pi which models it can run, as the owner's own Pi or an account's folder. `None`: Pi is
/// not installed. Run outside any project, with project files untrusted, so nothing of a
/// folder's own Pi setup loads.
pub async fn list_models(
    bin: &std::path::Path,
    agent_dir: Option<&std::path::Path>,
) -> Option<Vec<bosun_proto::ServedModel>> {
    let mut cmd = tokio::process::Command::new(bin);
    cmd.args(["--list-models", "--offline", "--no-approve"])
        .current_dir(std::env::temp_dir())
        .stdin(Stdio::null())
        .kill_on_drop(true);
    if let Some(dir) = agent_dir {
        cmd.arg("--agent-dir").arg(dir);
    }
    match tokio::time::timeout(std::time::Duration::from_secs(20), cmd.output()).await {
        Ok(Ok(out)) if out.status.success() => Some(parse_model_list(&String::from_utf8_lossy(&out.stdout))),
        Ok(Err(e)) if e.kind() == std::io::ErrorKind::NotFound => None,
        _ => Some(vec![]),
    }
}

fn write_private(path: &std::path::Path, text: &str) -> std::io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let _ = std::fs::remove_file(path);
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)?
        .write_all(text.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_json_run_gives_session_text_tools_and_usage() {
        let mut p = JsonParser::default();
        let mut text = String::new();
        let mut seen = vec![];
        for line in [
            r#"{"type":"session","version":3,"id":"s-1","timestamp":"2026-12-13T00:00:00Z","cwd":"/x"}"#,
            r#"{"type":"agent_start"}"#,
            r#"{"type":"message_update","usage":{},"assistantMessageEvent":{"type":"text_start","contentIndex":0}}"#,
            r#"{"type":"message_update","usage":{},"assistantMessageEvent":{"type":"text_delta","contentIndex":0,"delta":"po"}}"#,
            r#"{"type":"message_update","usage":{},"assistantMessageEvent":{"type":"text_delta","contentIndex":0,"delta":"ng"}}"#,
            r#"{"type":"message_update","usage":{},"assistantMessageEvent":{"type":"text_end","contentIndex":0,"content":"pong"}}"#,
            r#"{"type":"tool_execution_start","toolCallId":"c1","toolName":"bash","args":{"command":"ls -la"}}"#,
            r#"{"type":"message_end","message":{"role":"assistant","provider":"anthropic","model":"claude-x","stopReason":"stop","usage":{"input":10,"output":2,"cacheRead":5,"cacheWrite":0,"cost":{"total":0.001}}}}"#,
            r#"{"type":"message_update","usage":{},"assistantMessageEvent":{"type":"text_start","contentIndex":0}}"#,
            r#"{"type":"message_update","usage":{},"assistantMessageEvent":{"type":"text_end","contentIndex":0,"content":"done"}}"#,
            r#"{"type":"agent_settled","aborted":false}"#,
        ] {
            for e in p.line(line) {
                match e {
                    HarnessEvent::Text(t) => text.push_str(&t),
                    other => seen.push(other),
                }
            }
        }
        assert_eq!(text, "pong\n\ndone");
        assert!(p.settled && p.error.is_none());
        assert_eq!(seen[0], HarnessEvent::Session("s-1".into()));
        assert_eq!(seen[1], HarnessEvent::ToolStep { name: "bash".into(), summary: "ls -la".into() });
        let HarnessEvent::Usage(u) = &seen[2] else { panic!("{seen:?}") };
        assert_eq!((u.input_tokens, u.cache_read_tokens, u.cost_usd), (10, 5, Some(0.001)));
        assert_eq!(u.model.as_deref(), Some("anthropic/claude-x"));
    }

    #[test]
    fn pis_model_list_is_read() {
        let text = "Warning: could not load extension foo from bar now\n\
                    provider    model                         context  max-out  thinking  images\n\
                    ollama      qwen4:35b-a3b                 262.1K   32.8K    yes       yes\n\
                    openrouter  ~anthropic/claude-opus-latest 1M       128K     yes       no\n";
        let m = parse_model_list(text);
        assert_eq!(m.len(), 2);
        assert_eq!(
            (m[0].id.as_str(), m[0].context, m[0].images),
            ("ollama/qwen4:35b-a3b", Some(262_100), true)
        );
        assert_eq!(
            (m[1].id.as_str(), m[1].context, m[1].images),
            ("openrouter/~anthropic/claude-opus-latest", Some(1_000_000), false)
        );
    }

    #[test]
    fn blocked_tools_get_pis_names() {
        assert_eq!(pi_tool_name("Bash"), "bash");
        assert_eq!(pi_tool_name("Glob"), "find");
        assert_eq!(pi_tool_name("mcp__my-server.x__Do_It"), "mcp__my_server_x__Do_It");
        assert_eq!(pi_tool_name("WebSearch"), "WebSearch");
    }

    #[test]
    fn the_extension_files_are_private() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let f = dir.path().join("bosun-pi.json");
        std::fs::write(&f, "old").unwrap();
        write_private(&f, "{}").unwrap();
        assert_eq!(std::fs::metadata(&f).unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(std::fs::read_to_string(&f).unwrap(), "{}");
    }

    #[test]
    fn a_failed_call_is_an_error() {
        let mut p = JsonParser::default();
        p.line(r#"{"type":"message_end","message":{"role":"assistant","stopReason":"error","errorMessage":"429 rate limit exceeded","usage":{}}}"#);
        p.line(r#"{"type":"agent_settled","aborted":false}"#);
        assert_eq!(HarnessError::classify(p.error.unwrap()).kind, FailKind::UsageLimit);
    }
}
