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
                if let Some(u) = v.get("usage").filter(|u| u.is_object()) {
                    out.push(HarnessEvent::Usage(Usage {
                        input_tokens: u["input_tokens"].as_i64().unwrap_or(0),
                        output_tokens: u["output_tokens"].as_i64().unwrap_or(0),
                        cost_usd: v["total_cost_usd"].as_f64(),
                    }));
                }
                let text = v["result"].as_str().unwrap_or("").to_string();
                self.result = Some(if v["is_error"].as_bool() == Some(true) {
                    let msg = if text.is_empty() {
                        v["subtype"].as_str().unwrap_or("error").to_string()
                    } else {
                        text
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
        let mcp_file = req.scratch.join("mcp.json");
        let mut servers = serde_json::Map::new();
        servers.insert("bosun".into(), json!({ "type": "http", "url": req.mcp_url }));
        let mut allowed = String::from("mcp__bosun");
        for m in &req.extra_mcp {
            let server = if m.url.is_empty() {
                json!({ "command": "sh", "args": ["-c", m.command] })
            } else {
                json!({ "type": "http", "url": m.url })
            };
            servers.insert(m.name.clone(), server);
            allowed.push_str(&format!(",mcp__{}", m.name));
        }
        let mcp = json!({ "mcpServers": servers });
        std::fs::write(&mcp_file, mcp.to_string())
            .map_err(|e| HarnessError::new(FailKind::Other, e.to_string()))?;

        let mut cmd = tokio::process::Command::new(&self.bin);
        cmd.args(["-p", "--output-format", "stream-json", "--input-format", "stream-json", "--verbose"])
            .arg("--include-partial-messages")
            .arg("--mcp-config")
            .arg(&mcp_file)
            .args(["--permission-prompt-tool", PERMISSION_TOOL])
            .args(["--allowedTools", &allowed])
            .args(["--append-system-prompt", &req.system_prompt]);
        if let Some(sid) = &req.session_id {
            cmd.args(["--resume", sid]);
        }
        if let Some(model) = &req.model {
            cmd.args(["--model", model]);
        }
        if let Some(effort) = &req.effort {
            cmd.args(["--effort", effort]);
        }
        if req.isolated {
            // Project-only tools: no user-level MCP servers, settings or skills.
            cmd.arg("--strict-mcp-config").args(["--setting-sources", "project,local"]);
        }
        if let Some(dir) = &req.account_dir {
            cmd.env("CLAUDE_CONFIG_DIR", dir);
        }
        // Don't let a parent Claude Code session leak into the child.
        for var in ["CLAUDECODE", "CLAUDE_CODE_ENTRYPOINT", "CLAUDE_CODE_SSE_PORT"] {
            cmd.env_remove(var);
        }
        cmd.env("MCP_TOOL_TIMEOUT", "3600000");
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
                    "the agent stopped without a result".to_string()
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
    fn usage_limit_errors_are_classified() {
        let mut p = StreamParser::default();
        p.line(r#"{"type":"result","subtype":"error","is_error":true,"result":"Claude AI usage limit reached|1765500000"}"#);
        assert_eq!(p.result.unwrap().unwrap_err().kind, FailKind::UsageLimit);
    }
}
