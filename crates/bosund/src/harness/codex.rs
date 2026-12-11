//! Codex in structured mode: `codex exec --json`, resumed with `codex exec resume <id>`.
//!
//! Codex approvals are not mapped to cards yet: `exec` is non-interactive, so commands outside the
//! sandbox fail instead of asking. Mapping them needs `codex app-server` (see docs/DECISIONS.md).

use std::path::PathBuf;
use std::process::Stdio;

use async_trait::async_trait;
use bosun_proto::Usage;
use serde_json::Value;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, BufReader};
use tokio::sync::mpsc;

use super::{FailKind, Harness, HarnessError, HarnessEvent, TurnRequest, tail};

pub struct CodexHarness {
    bin: PathBuf,
}

impl CodexHarness {
    pub fn new(bin: PathBuf) -> Self {
        Self { bin }
    }
}

/// Turns `codex exec --json` lines into harness events.
#[derive(Default)]
pub struct CodexParser {
    any_text: bool,
    pub result: Option<Result<(), HarnessError>>,
}

impl CodexParser {
    pub fn line(&mut self, line: &str) -> Vec<HarnessEvent> {
        let Ok(v) = serde_json::from_str::<Value>(line) else { return vec![] };
        let mut out = vec![];
        match v["type"].as_str().unwrap_or("") {
            "thread.started" => {
                if let Some(id) = v["thread_id"].as_str() {
                    out.push(HarnessEvent::Session(id.to_string()));
                }
            }
            "item.completed" => {
                let item = &v["item"];
                match item["type"].as_str().unwrap_or("") {
                    "agent_message" => {
                        if let Some(t) = item["text"].as_str().filter(|t| !t.is_empty()) {
                            if self.any_text {
                                out.push(HarnessEvent::Text("\n\n".into()));
                            }
                            self.any_text = true;
                            out.push(HarnessEvent::Text(t.to_string()));
                        }
                    }
                    "command_execution" => out.push(HarnessEvent::ToolStep {
                        name: "shell".into(),
                        summary: item["command"].as_str().unwrap_or("").chars().take(100).collect(),
                    }),
                    "mcp_tool_call" => out.push(HarnessEvent::ToolStep {
                        name: format!(
                            "{}.{}",
                            item["server"].as_str().unwrap_or("mcp"),
                            item["tool"].as_str().unwrap_or("tool")
                        ),
                        summary: String::new(),
                    }),
                    "file_change" => {
                        out.push(HarnessEvent::ToolStep { name: "edit".into(), summary: String::new() })
                    }
                    "web_search" => out.push(HarnessEvent::ToolStep {
                        name: "web_search".into(),
                        summary: item["query"].as_str().unwrap_or("").to_string(),
                    }),
                    _ => {}
                }
            }
            "turn.completed" => {
                let u = &v["usage"];
                out.push(HarnessEvent::Usage(Usage {
                    input_tokens: u["input_tokens"].as_i64().unwrap_or(0),
                    output_tokens: u["output_tokens"].as_i64().unwrap_or(0),
                    cost_usd: None,
                }));
                self.result = Some(Ok(()));
            }
            "turn.failed" => {
                let msg = v["error"]["message"].as_str().unwrap_or("the turn failed").to_string();
                self.result = Some(Err(HarnessError::classify(msg)));
            }
            "error" => {
                let msg = v["message"].as_str().unwrap_or("error").to_string();
                // Codex also reports retries as errors; only keep it if nothing better arrives.
                if self.result.is_none() {
                    self.result = Some(Err(HarnessError::classify(msg)));
                }
            }
            _ => {}
        }
        out
    }
}

#[async_trait]
impl Harness for CodexHarness {
    fn name(&self) -> &str {
        "codex"
    }

    async fn run_turn(
        &self,
        req: TurnRequest,
        events: mpsc::Sender<HarnessEvent>,
    ) -> Result<(), HarnessError> {
        let mut cmd = tokio::process::Command::new(&self.bin);
        cmd.arg("exec");
        // Codex has no system-prompt flag: a new session gets the bot's prompt as a preface.
        let prompt = match &req.session_id {
            Some(sid) => {
                cmd.args(["resume", sid]);
                req.prompt.clone()
            }
            None => format!("{}\n\n---\n{}", req.system_prompt, req.prompt),
        };
        cmd.args(["--json", "--skip-git-repo-check"]);
        cmd.arg("-c").arg(format!("mcp_servers.bosun.url=\"{}\"", req.mcp_url));
        for m in &req.extra_mcp {
            if m.url.is_empty() {
                cmd.arg("-c").arg(format!("mcp_servers.{}.command=\"sh\"", m.name));
                let script = serde_json::to_string(&m.command).unwrap_or_default();
                cmd.arg("-c").arg(format!("mcp_servers.{}.args=[\"-c\",{script}]", m.name));
            } else {
                cmd.arg("-c").arg(format!("mcp_servers.{}.url=\"{}\"", m.name, m.url));
            }
        }
        if let Some(model) = &req.model {
            cmd.args(["-m", model]);
        }
        if let Some(effort) = &req.effort {
            cmd.arg("-c").arg(format!("model_reasoning_effort=\"{effort}\""));
        }
        if req.isolated {
            cmd.arg("--ignore-user-config");
        }
        cmd.arg(prompt);
        if let Some(dir) = &req.account_dir {
            cmd.env("CODEX_HOME", dir);
        }
        cmd.current_dir(&req.cwd)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);

        let mut child = cmd.spawn().map_err(|e| {
            let kind =
                if e.kind() == std::io::ErrorKind::NotFound { FailKind::Missing } else { FailKind::Other };
            HarnessError::new(kind, format!("could not start {}: {e}", self.bin.display()))
        })?;
        let stdout = child.stdout.take().ok_or_else(|| HarnessError::new(FailKind::Other, "no stdout"))?;
        let mut stderr =
            child.stderr.take().ok_or_else(|| HarnessError::new(FailKind::Other, "no stderr"))?;
        let stderr_task = tokio::spawn(async move {
            let mut buf = String::new();
            let _ = stderr.read_to_string(&mut buf).await;
            buf
        });

        let mut parser = CodexParser::default();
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
        }
        let status = child.wait().await.ok();
        match parser.result {
            Some(r) => r,
            None => {
                let err = tail(&stderr_task.await.unwrap_or_default(), 6);
                let msg =
                    if err.is_empty() { format!("codex stopped without a result ({status:?})") } else { err };
                Err(HarnessError::classify(msg))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_a_codex_turn() {
        let mut p = CodexParser::default();
        let mut events = vec![];
        for line in [
            r#"{"type":"thread.started","thread_id":"0199-abc"}"#,
            r#"{"type":"turn.started"}"#,
            r#"{"type":"item.completed","item":{"id":"item_0","type":"command_execution","command":"bash -lc ls","status":"completed"}}"#,
            r#"{"type":"item.completed","item":{"id":"item_1","type":"agent_message","text":"pong"}}"#,
            r#"{"type":"turn.completed","usage":{"input_tokens":10,"cached_input_tokens":0,"output_tokens":2}}"#,
        ] {
            events.extend(p.line(line));
        }
        assert_eq!(events[0], HarnessEvent::Session("0199-abc".into()));
        assert!(events.contains(&HarnessEvent::Text("pong".into())));
        assert!(matches!(p.result, Some(Ok(()))));
    }
}
