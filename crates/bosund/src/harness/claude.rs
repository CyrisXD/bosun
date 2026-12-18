//! Claude Code in structured mode: `claude -p --output-format stream-json --input-format stream-json`.
//! The fake harness speaks the same format, so tests exercise this code.

use std::path::PathBuf;
use std::process::Stdio;

use async_trait::async_trait;
use bosun_proto::Usage;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::sync::mpsc;

use super::{FailKind, Harness, HarnessError, HarnessEvent, TurnRequest, summarize_input, tail};

pub struct ClaudeHarness {
    name: &'static str,
    bin: PathBuf,
}

impl ClaudeHarness {
    pub fn new(name: &'static str, bin: PathBuf) -> Self {
        Self { name, bin }
    }
}

/// The tool Claude Code calls when it needs permission. Served by the Bosun MCP.
pub const PERMISSION_TOOL: &str = "mcp__bosun__approval_prompt";

/// Turns stream-json lines into harness events.
#[derive(Default)]
pub struct StreamParser {
    /// Text deltas were seen for the message being built, so its final text is not sent again.
    saw_delta: bool,
    any_text: bool,
    pub result: Option<Result<(), HarnessError>>,
}

impl StreamParser {
    pub fn line(&mut self, line: &str) -> Vec<HarnessEvent> {
        let Ok(v) = serde_json::from_str::<Value>(line) else { return vec![] };
        let mut out = vec![];
        match v["type"].as_str().unwrap_or("") {
            "system" => {
                if let Some(sid) = v["session_id"].as_str() {
                    out.push(HarnessEvent::Session(sid.to_string()));
                }
            }
            "stream_event" => {
                let e = &v["event"];
                match e["type"].as_str().unwrap_or("") {
                    "content_block_start" if e["content_block"]["type"] == "text" => {
                        self.saw_delta = true;
                        if self.any_text {
                            out.push(HarnessEvent::Text("\n\n".into()));
                        }
                    }
                    "content_block_delta" if e["delta"]["type"] == "text_delta" => {
                        if let Some(t) = e["delta"]["text"].as_str().filter(|t| !t.is_empty()) {
                            self.saw_delta = true;
                            self.any_text = true;
                            out.push(HarnessEvent::Text(t.to_string()));
                        }
                    }
                    _ => {}
                }
            }
            "assistant" => {
                // A subagent's calls have their own context; only the session's own count.
                let u = &v["message"]["usage"];
                if u.is_object() && v["parent_tool_use_id"].is_null() {
                    out.push(HarnessEvent::Context(
                        u["input_tokens"].as_i64().unwrap_or(0)
                            + u["cache_read_input_tokens"].as_i64().unwrap_or(0)
                            + u["cache_creation_input_tokens"].as_i64().unwrap_or(0),
                    ));
                }
                for part in v["message"]["content"].as_array().into_iter().flatten() {
                    match part["type"].as_str().unwrap_or("") {
                        "text" if !self.saw_delta => {
                            if let Some(t) = part["text"].as_str().filter(|t| !t.is_empty()) {
                                if self.any_text {
                                    out.push(HarnessEvent::Text("\n\n".into()));
                                }
                                self.any_text = true;
                                out.push(HarnessEvent::Text(t.to_string()));
                            }
                        }
                        "tool_use" => out.push(HarnessEvent::ToolStep {
                            name: part["name"].as_str().unwrap_or("tool").to_string(),
                            summary: summarize_input(&part["input"]),
                        }),
                        _ => {}
                    }
                }
                self.saw_delta = false;
            }
            "result" => {
                if let Some(sid) = v["session_id"].as_str() {
                    out.push(HarnessEvent::Session(sid.to_string()));
                }
                out.extend(result_usage(&v).into_iter().map(HarnessEvent::Usage));
                let text = v["result"].as_str().unwrap_or("").to_string();
                self.result = Some(if v["is_error"].as_bool() == Some(true) {
                    // Claude Code puts why in `errors` when there is no reply text.
                    let errors: Vec<&str> =
                        v["errors"].as_array().into_iter().flatten().filter_map(|e| e.as_str()).collect();
                    let msg = if !text.is_empty() {
                        text
                    } else if !errors.is_empty() {
                        errors.join("; ")
                    } else {
                        v["subtype"].as_str().unwrap_or("error").to_string()
                    };
                    Err(HarnessError::classify(msg))
                } else {
                    // A reply that never streamed (no partial messages) still reaches the chat.
                    if !self.any_text && !text.is_empty() {
                        out.push(HarnessEvent::Text(text));
                    }
                    Ok(())
                });
            }
            _ => {}
        }
        out
    }
}

/// Usage in a result event: one entry per model when Claude Code lists them (`modelUsage`, each
/// with its own cost), or else the turn's totals.
pub fn result_usage(v: &Value) -> Vec<Usage> {
    let per_model: Vec<Usage> = v["modelUsage"]
        .as_object()
        .into_iter()
        .flatten()
        .map(|(model, m)| Usage {
            input_tokens: m["inputTokens"].as_i64().unwrap_or(0),
            output_tokens: m["outputTokens"].as_i64().unwrap_or(0),
            cost_usd: m["costUSD"].as_f64(),
            cache_read_tokens: m["cacheReadInputTokens"].as_i64().unwrap_or(0),
            cache_write_tokens: m["cacheCreationInputTokens"].as_i64().unwrap_or(0),
            model: Some(model.clone()),
        })
        .collect();
    if !per_model.is_empty() {
        return per_model;
    }
    match v.get("usage").filter(|u| u.is_object()) {
        Some(u) => vec![Usage {
            input_tokens: u["input_tokens"].as_i64().unwrap_or(0),
            output_tokens: u["output_tokens"].as_i64().unwrap_or(0),
            cost_usd: v["total_cost_usd"].as_f64(),
            cache_read_tokens: u["cache_read_input_tokens"].as_i64().unwrap_or(0),
            cache_write_tokens: u["cache_creation_input_tokens"].as_i64().unwrap_or(0),
            model: None,
        }],
        None => vec![],
    }
}

#[async_trait]
impl Harness for ClaudeHarness {
    fn name(&self) -> &str {
        self.name
    }

    async fn run_turn(
        &self,
        req: TurnRequest,
        events: mpsc::Sender<HarnessEvent>,
    ) -> Result<(), HarnessError> {
        std::fs::create_dir_all(&req.scratch)
            .map_err(|e| HarnessError::new(FailKind::Other, e.to_string()))?;
        // A new name each try: a VM keeps a stale view of a file deleted and made again under
        // the same name in a shared folder, and would not find it.
        let mcp_file = req.scratch.join(format!("mcp-{}.json", uuid::Uuid::new_v4().simple()));
        let mut servers = serde_json::Map::new();
        servers.insert("bosun".into(), json!({ "type": "http", "url": req.mcp_url }));
        let mut allowed = String::from("mcp__bosun");
        for m in &req.extra_mcp {
            let server = if m.url.is_empty() {
                let env: serde_json::Map<String, Value> =
                    m.env.iter().map(|v| (v.name.clone(), Value::String(v.value.clone()))).collect();
                json!({ "command": "sh", "args": ["-c", m.command], "env": env })
            } else {
                json!({ "type": "http", "url": m.url })
            };
            servers.insert(m.name.clone(), server);
            allowed.push_str(&format!(",mcp__{}", m.name));
        }
        let mcp = json!({ "mcpServers": servers });
        // It may hold a command server's secret variables: readable by this user only.
        {
            use std::io::Write;
            use std::os::unix::fs::OpenOptionsExt;
            std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(&mcp_file)
                .and_then(|mut f| f.write_all(mcp.to_string().as_bytes()))
                .map_err(|e| HarnessError::new(FailKind::Other, e.to_string()))?;
        }

        // The bot's own skills, readable without asking (and only readable: `--add-dir` would let
        // it write there too). `//` starts an absolute path in a permission rule. A path with
        // characters the rule list splits on is left to ask.
        for dir in req.read_dirs.iter().filter(|d| d.is_dir() && !d.starts_with(&req.cwd)) {
            let dir = dir.display().to_string();
            if !dir.contains([',', '(', ')', ' ']) {
                allowed.push_str(&format!(",Read(/{dir}/**)"));
            }
        }
        let mut cmd = tokio::process::Command::new(&self.bin);
        cmd.args(["-p", "--output-format", "stream-json", "--input-format", "stream-json", "--verbose"])
            .arg("--include-partial-messages")
            .arg("--mcp-config")
            .arg(&mcp_file)
            .args(["--permission-prompt-tool", PERMISSION_TOOL])
            .args(["--allowedTools", &allowed])
            .args(["--append-system-prompt", &req.system_prompt])
            // The owner's own output style (like "Concise") is for their sessions, not a bot's:
            // its reminder each turn was echoed back as a whole reply.
            // Inside Bosun's sandbox its own would be a sandbox in a sandbox, which macOS refuses.
            .args([
                "--settings",
                if req.fence.is_some() {
                    r#"{"outputStyle":"default","sandbox":{"enabled":false}}"#
                } else {
                    r#"{"outputStyle":"default"}"#
                },
            ]);
        if let Some(sid) = &req.session_id {
            cmd.args(["--resume", sid]);
        }
        if let Some(model) = &req.model {
            cmd.args(["--model", model]);
        }
        if let Some(effort) = &req.effort {
            cmd.args(["--effort", effort]);
        }
        // The bot's skills, as a plugin for this run only: the owner's own config is untouched.
        if let Some(dir) = &req.skills_plugin {
            cmd.arg("--plugin-dir").arg(dir);
        }
        if req.auto_review {
            cmd.args(["--permission-mode", "auto"]);
        }
        if !req.blocked_tools.is_empty() {
            // One `=` argument: the flag takes a list and would swallow what follows it.
            cmd.arg(format!("--disallowedTools={}", req.blocked_tools.join(",")));
        }
        let in_vm = req.fence.as_ref().is_some_and(|f| f.vm.is_some());
        if req.isolated {
            // Project-only tools: no user-level MCP servers, settings or skills.
            cmd.arg("--strict-mcp-config").args(["--setting-sources", "project,local"]);
        } else if in_vm {
            // In a VM only the servers Bosun hands over: none from the account's claude.ai
            // connectors, which may be meant for the owner's own computer.
            cmd.arg("--strict-mcp-config");
        }
        if in_vm {
            cmd.env("ENABLE_CLAUDEAI_MCP_SERVERS", "false");
        }
        if let Some(dir) = &req.account_dir {
            cmd.env("CLAUDE_CONFIG_DIR", dir);
        }
        cmd.envs(req.env.iter().map(|(k, v)| (k.as_str(), v.as_str())));
        // Don't let a parent Claude Code session leak into the child.
        for var in ["CLAUDECODE", "CLAUDE_CODE_ENTRYPOINT", "CLAUDE_CODE_SSE_PORT"] {
            cmd.env_remove(var);
        }
        // A card may wait for the owner overnight.
        cmd.env("MCP_TOOL_TIMEOUT", "86400000");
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
        let mut stdin = child.stdin.take().ok_or_else(|| HarnessError::new(FailKind::Other, "no stdin"))?;
        let stdout = child.stdout.take().ok_or_else(|| HarnessError::new(FailKind::Other, "no stdout"))?;
        let mut stderr =
            child.stderr.take().ok_or_else(|| HarnessError::new(FailKind::Other, "no stderr"))?;
        let stderr_task = tokio::spawn(async move {
            let mut buf = String::new();
            let _ = stderr.read_to_string(&mut buf).await;
            buf
        });

        let user = json!({ "type": "user", "message": { "role": "user", "content": [{ "type": "text", "text": req.prompt }] } });
        stdin
            .write_all(format!("{user}\n").as_bytes())
            .await
            .map_err(|e| HarnessError::new(FailKind::Other, format!("write prompt: {e}")))?;

        let mut parser = StreamParser::default();
        let mut lines = BufReader::new(stdout).lines();
        loop {
            let line = tokio::select! {
                l = lines.next_line() => l,
                _ = req.cancel.cancelled() => {
                    let _ = child.kill().await;
                    return Err(HarnessError::new(FailKind::Cancelled, "stopped"));
                }
            };
            let Ok(Some(line)) = line else { break };
            for event in parser.line(&line) {
                let _ = events.send(event).await;
            }
            if parser.result.is_some() {
                break;
            }
        }
        // Closing stdin ends the session; the process then exits by itself.
        drop(stdin);
        let _ = tokio::time::timeout(std::time::Duration::from_secs(10), child.wait()).await;
        let _ = child.kill().await;
        match parser.result {
            Some(r) => r,
            None => {
                let err = stderr_task.await.unwrap_or_default();
                let msg = tail(&err, 6);
                Err(HarnessError::classify(if msg.is_empty() {
                    "Claude Code stopped without a result".to_string()
                } else {
                    msg
                }))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deltas_are_not_repeated_by_the_full_message() {
        let mut p = StreamParser::default();
        let mut text = String::new();
        for line in [
            r#"{"type":"system","subtype":"init","session_id":"s1"}"#,
            r#"{"type":"stream_event","event":{"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}}}"#,
            r#"{"type":"stream_event","event":{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"po"}}}"#,
            r#"{"type":"stream_event","event":{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"ng"}}}"#,
            r#"{"type":"assistant","message":{"content":[{"type":"text","text":"pong"}]}}"#,
            r#"{"type":"assistant","message":{"content":[{"type":"tool_use","id":"t","name":"Bash","input":{"command":"ls -la"}}]}}"#,
            r#"{"type":"assistant","message":{"content":[{"type":"text","text":"done"}]}}"#,
            r#"{"type":"result","subtype":"success","is_error":false,"result":"pong done","session_id":"s1","usage":{"input_tokens":3,"output_tokens":2}}"#,
        ] {
            for e in p.line(line) {
                if let HarnessEvent::Text(t) = e {
                    text.push_str(&t);
                }
            }
        }
        assert_eq!(text, "pong\n\ndone");
        assert!(matches!(p.result, Some(Ok(()))));
    }

    #[test]
    fn a_recorded_result_event_gives_usage_per_model() {
        let recorded: Value =
            serde_json::from_str(include_str!("../../tests/fixtures/claude_result.json")).unwrap();
        let found = result_usage(&recorded);
        assert_eq!(found.len(), 2);
        let main = found.iter().find(|u| u.model.as_deref() == Some("claude-test-1-20260101")).unwrap();
        assert_eq!(
            (main.input_tokens, main.output_tokens, main.cache_read_tokens, main.cache_write_tokens),
            (42, 910, 15200, 3100)
        );
        assert_eq!(main.cost_usd, Some(0.0301));
        let small = found.iter().find(|u| u.model.as_deref() == Some("claude-small-1")).unwrap();
        assert_eq!((small.input_tokens, small.cost_usd), (800, Some(0.0009)));
        // Without the per-model list the totals are used.
        let mut plain = recorded.clone();
        plain.as_object_mut().unwrap().remove("modelUsage");
        let found = result_usage(&plain);
        assert_eq!(found.len(), 1);
        assert_eq!(
            (found[0].input_tokens, found[0].cache_read_tokens, found[0].cost_usd),
            (842, 15200, Some(0.031))
        );
    }

    #[test]
    fn context_is_the_last_calls_prompt_not_the_turns_sum() {
        let mut p = StreamParser::default();
        let mut seen = vec![];
        for line in [
            r#"{"type":"assistant","message":{"content":[],"usage":{"input_tokens":5,"cache_read_input_tokens":20000,"cache_creation_input_tokens":300}}}"#,
            r#"{"type":"assistant","parent_tool_use_id":"t1","message":{"content":[],"usage":{"input_tokens":90000}}}"#,
            r#"{"type":"assistant","message":{"content":[{"type":"text","text":"x"}]}}"#,
        ] {
            for e in p.line(line) {
                if let HarnessEvent::Context(n) = e {
                    seen.push(n);
                }
            }
        }
        assert_eq!(seen, vec![20305]);
    }

    #[test]
    fn usage_limit_errors_are_classified() {
        let mut p = StreamParser::default();
        p.line(r#"{"type":"result","subtype":"error","is_error":true,"result":"Claude AI usage limit reached|1765500000"}"#);
        assert_eq!(p.result.unwrap().unwrap_err().kind, FailKind::UsageLimit);
    }

    #[test]
    fn a_missing_session_says_so() {
        let mut p = StreamParser::default();
        p.line(r#"{"type":"result","subtype":"error_during_execution","is_error":true,"errors":["No conversation found with session ID: x"]}"#);
        let e = p.result.unwrap().unwrap_err();
        assert_eq!(
            (e.kind, e.message.as_str()),
            (FailKind::LostSession, "No conversation found with session ID: x")
        );
    }
}
