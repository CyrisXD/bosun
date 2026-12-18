//! Codex through `codex app-server`: JSON-RPC over the child's stdin and stdout, one JSON value
//! per line. Unlike `codex exec`, the app-server asks before it runs a command outside its
//! sandbox or changes a file it may not, and Bosun answers from the bot's approval rules or a
//! card. The shapes here follow the protocol the CLI itself documents (`codex app-server
//! generate-ts`, read from codex-cli 0.153).

use std::path::PathBuf;
use std::process::Stdio;

use async_trait::async_trait;
use bosun_proto::Usage;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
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

/// What an approval request from the app-server asks for, as a Bosun tool name and its input.
/// `None` for requests Bosun does not answer.
pub fn approval_request(method: &str, params: &Value) -> Option<(String, Value)> {
    let text = |k: &str| params[k].as_str().filter(|s| !s.is_empty());
    let mut input = serde_json::Map::new();
    let tool = match method {
        "item/commandExecution/requestApproval" => {
            input.insert("command".into(), json!(text("command").unwrap_or("(a command)")));
            if let Some(host) = params["networkApprovalContext"]["host"].as_str() {
                input.insert("network".into(), json!(host));
            }
            "shell"
        }
        // The older form of the same question: the command comes as its arguments.
        "execCommandApproval" => {
            let words: Vec<&str> =
                params["command"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
            input.insert("command".into(), json!(words.join(" ")));
            "shell"
        }
        "item/fileChange/requestApproval" => {
            if let Some(root) = text("grantRoot") {
                input.insert("write_under".into(), json!(root));
            }
            "edit"
        }
        "applyPatchApproval" => {
            let files: Vec<&String> =
                params["fileChanges"].as_object().map(|m| m.keys().collect()).unwrap_or_default();
            if !files.is_empty() {
                input.insert("files".into(), json!(files));
            }
            "edit"
        }
        _ => return None,
    };
    if let Some(cwd) = text("cwd") {
        input.insert("cwd".into(), json!(cwd));
    }
    if let Some(reason) = text("reason") {
        input.insert("reason".into(), json!(reason));
    }
    if tool == "edit" && input.is_empty() {
        input.insert("change".into(), json!("files outside what Codex may write by itself"));
    }
    Some((tool.into(), Value::Object(input)))
}

/// The answer the app-server expects to an approval request.
pub fn approval_response(method: &str, allowed: bool, reason: &str) -> Value {
    match method {
        "execCommandApproval" | "applyPatchApproval" => {
            if allowed {
                json!({ "decision": "approved" })
            } else {
                json!({ "decision": { "denied": { "rejection": reason } } })
            }
        }
        _ => json!({ "decision": if allowed { "accept" } else { "decline" } }),
    }
}

/// Turns the app-server's notifications into harness events.
#[derive(Default)]
pub struct CodexParser {
    any_text: bool,
    /// The agent message that streamed text last, so the next one starts a new paragraph.
    streaming: Option<String>,
    usage: Option<Usage>,
    /// An error the server reported and will not retry.
    last_error: Option<String>,
    pub result: Option<Result<(), HarnessError>>,
}

impl CodexParser {
    fn text(&mut self, item: &str, text: &str, out: &mut Vec<HarnessEvent>) {
        if text.is_empty() {
            return;
        }
        if self.any_text && self.streaming.as_deref() != Some(item) {
            out.push(HarnessEvent::Text("\n\n".into()));
        }
        self.any_text = true;
        self.streaming = Some(item.to_string());
        out.push(HarnessEvent::Text(text.to_string()));
    }

    pub fn note(&mut self, method: &str, p: &Value) -> Vec<HarnessEvent> {
        let mut out = vec![];
        match method {
            "item/agentMessage/delta" => {
                let (item, delta) = (p["itemId"].as_str().unwrap_or(""), p["delta"].as_str().unwrap_or(""));
                self.text(item, delta, &mut out);
            }
            "item/completed" => {
                let item = &p["item"];
                let id = item["id"].as_str().unwrap_or("");
                match item["type"].as_str().unwrap_or("") {
                    // Only if it did not stream: the text was sent as it came.
                    "agentMessage" if self.streaming.as_deref() != Some(id) => {
                        self.text(id, item["text"].as_str().unwrap_or(""), &mut out);
                    }
                    "commandExecution" => out.push(HarnessEvent::ToolStep {
                        name: "shell".into(),
                        summary: item["command"].as_str().unwrap_or("").chars().take(100).collect(),
                    }),
                    "mcpToolCall" => out.push(HarnessEvent::ToolStep {
                        name: format!(
                            "{}.{}",
                            item["server"].as_str().unwrap_or("mcp"),
                            item["tool"].as_str().unwrap_or("tool")
                        ),
                        summary: super::summarize_input(&item["arguments"]),
                    }),
                    "fileChange" => out.push(HarnessEvent::ToolStep {
                        name: "edit".into(),
                        summary: item["changes"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .filter_map(|c| c["path"].as_str())
                            .collect::<Vec<_>>()
                            .join(", ")
                            .chars()
                            .take(100)
                            .collect(),
                    }),
                    "webSearch" => out.push(HarnessEvent::ToolStep {
                        name: "web_search".into(),
                        summary: item["query"].as_str().unwrap_or("").to_string(),
                    }),
                    _ => {}
                }
            }
            // Sent after each model call of the turn: add them up.
            "thread/tokenUsage/updated" => {
                let last = &p["tokenUsage"]["last"];
                let n = |k: &str| last[k].as_i64().unwrap_or(0);
                let u = self.usage.get_or_insert_with(Usage::default);
                // Codex counts cached tokens inside the input tokens; they are stored apart.
                u.input_tokens +=
                    (n("inputTokens") - n("cachedInputTokens") - n("cacheWriteInputTokens")).max(0);
                u.output_tokens += n("outputTokens");
                u.cache_read_tokens += n("cachedInputTokens");
                u.cache_write_tokens += n("cacheWriteInputTokens");
            }
            // The account's usage limit as the service reports it (times are in seconds).
            "account/rateLimits/updated" => {
                let window = &p["rateLimits"]["primary"];
                if window.is_object() {
                    out.push(HarnessEvent::Limit {
                        used_percent: window["usedPercent"].as_f64(),
                        resets_at: window["resetsAt"].as_i64().map(|t| t * 1000),
                    });
                }
            }
            "error" if p["willRetry"] != true => {
                self.last_error = p["error"]["message"].as_str().map(str::to_string);
            }
            "turn/completed" => {
                if let Some(u) = self.usage.take() {
                    out.push(HarnessEvent::Usage(u));
                }
                let turn = &p["turn"];
                self.result = Some(match turn["status"].as_str().unwrap_or("") {
                    "completed" => Ok(()),
                    "interrupted" => Err(HarnessError::new(FailKind::Cancelled, "stopped")),
                    _ => Err(HarnessError::classify(
                        turn["error"]["message"]
                            .as_str()
                            .map(str::to_string)
                            .or_else(|| self.last_error.clone())
                            .unwrap_or_else(|| "the turn failed".into()),
                    )),
                });
            }
            _ => {}
        }
        out
    }
}

type Lines = tokio::io::Lines<BufReader<tokio::process::ChildStdout>>;

/// The child's two pipes and the id of the next request.
struct Wire {
    stdin: tokio::process::ChildStdin,
    lines: Lines,
    next_id: u64,
}

impl Wire {
    async fn send(&mut self, v: Value) -> Result<(), HarnessError> {
        let mut line = v.to_string();
        line.push('\n');
        self.stdin
            .write_all(line.as_bytes())
            .await
            .map_err(|e| HarnessError::new(FailKind::Other, format!("codex stopped listening: {e}")))
    }

    async fn next(&mut self) -> Option<Value> {
        loop {
            let line = self.lines.next_line().await.ok()??;
            if let Ok(v) = serde_json::from_str::<Value>(&line) {
                return Some(v);
            }
        }
    }

    /// Send a request and wait for its answer. Nothing else is expected before a turn starts;
    /// what arrives in between is dropped.
    async fn call(&mut self, method: &str, params: Value) -> Result<Value, HarnessError> {
        self.next_id += 1;
        let id = self.next_id;
        self.send(json!({ "id": id, "method": method, "params": params })).await?;
        loop {
            let Some(v) = self.next().await else {
                return Err(HarnessError::new(FailKind::Other, String::new()));
            };
            if v["id"].as_u64() == Some(id) && v.get("method").is_none() {
                return match v.get("error") {
                    Some(e) => Err(HarnessError::classify(
                        e["message"].as_str().unwrap_or("codex refused").to_string(),
                    )),
                    None => Ok(v["result"].clone()),
                };
            }
        }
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
        cmd.arg("app-server");
        cmd.arg("-c").arg(format!("mcp_servers.bosun.url=\"{}\"", req.mcp_url));
        // Codex gives a tool call a minute by default. One that waits for the owner needs longer.
        cmd.arg("-c").arg("mcp_servers.bosun.tool_timeout_sec=86400");
        for m in &req.extra_mcp {
            if m.url.is_empty() {
                cmd.arg("-c").arg(format!("mcp_servers.{}.command=\"sh\"", m.name));
                // Values never go in the arguments, where `ps` shows them: Codex gets them in its
                // own environment under names of this server's own, passes those names on
                // (`env_vars`), and the script sets the names the server reads.
                let mut script = String::new();
                let mut names = vec![];
                for (i, v) in m.env.iter().enumerate() {
                    let carry = format!("BOSUN_MCP_{n}_{i}", n = names_key(&m.name));
                    cmd.env(&carry, &v.value);
                    script.push_str(&format!("export {}=\"${carry}\"; ", v.name));
                    names.push(format!("\"{carry}\""));
                }
                script.push_str(&m.command);
                let script = serde_json::to_string(&script).unwrap_or_default();
                cmd.arg("-c").arg(format!("mcp_servers.{}.args=[\"-c\",{script}]", m.name));
                if !names.is_empty() {
                    cmd.arg("-c").arg(format!("mcp_servers.{}.env_vars=[{}]", m.name, names.join(",")));
                }
            } else {
                cmd.arg("-c").arg(format!("mcp_servers.{}.url=\"{}\"", m.name, m.url));
            }
        }
        for (k, v) in &req.codex_config {
            cmd.arg("-c").arg(format!("{k}={v}"));
        }
        if let Some(dir) = &req.account_dir {
            cmd.env("CODEX_HOME", dir);
        }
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
        let pipe = |what: &str| HarnessError::new(FailKind::Other, format!("no {what}"));
        let stdin = child.stdin.take().ok_or_else(|| pipe("stdin"))?;
        let stdout = child.stdout.take().ok_or_else(|| pipe("stdout"))?;
        let mut stderr = child.stderr.take().ok_or_else(|| pipe("stderr"))?;
        let stderr_task = tokio::spawn(async move {
            let mut buf = String::new();
            let _ = stderr.read_to_string(&mut buf).await;
            buf
        });
        let mut wire = Wire { stdin, lines: BufReader::new(stdout).lines(), next_id: 0 };

        let run = self.converse(&mut wire, &req, &events);
        let result = tokio::select! {
            r = run => r,
            _ = req.cancel.cancelled() => Err(HarnessError::new(FailKind::Cancelled, "stopped")),
        };
        let _ = child.kill().await;
        match result {
            // The server went away without saying why: its last words are on stderr.
            Err(e) if e.kind == FailKind::Other && e.message.is_empty() => {
                let err = tail(&stderr_task.await.unwrap_or_default(), 6);
                Err(HarnessError::classify(if err.is_empty() {
                    "codex stopped without a result".to_string()
                } else {
                    err
                }))
            }
            other => other,
        }
    }
}

impl CodexHarness {
    /// One turn: open or resume the thread, send the message, then follow what the server says
    /// until the turn is over, answering its approval requests on the way.
    async fn converse(
        &self,
        wire: &mut Wire,
        req: &TurnRequest,
        events: &mpsc::Sender<HarnessEvent>,
    ) -> Result<(), HarnessError> {
        let client = json!({ "name": "bosun", "title": "Bosun", "version": crate::VERSION });
        wire.call("initialize", json!({ "clientInfo": client, "capabilities": null })).await?;
        wire.send(json!({ "method": "initialized" })).await?;

        // Codex works in the folder and asks before it leaves its sandbox; Bosun answers.
        let mut thread = json!({
            "cwd": req.cwd,
            "approvalPolicy": "on-request",
            // Inside Bosun's sandbox, Codex's own would be a sandbox in a sandbox, which macOS
            // refuses: Bosun's wall is the one that holds.
            "sandbox": if req.fence.is_some() { "danger-full-access" } else { "workspace-write" },
        });
        if let Some(model) = &req.model {
            thread["model"] = json!(model);
        }
        if req.auto_review {
            // Codex's own reviewer decides what leaves the sandbox; what it escalates still comes
            // to Bosun as an approval request.
            thread["approvalsReviewer"] = json!("auto_review");
        }
        let opened = match &req.session_id {
            Some(id) => {
                thread["threadId"] = json!(id);
                wire.call("thread/resume", thread).await?
            }
            None => {
                thread["developerInstructions"] = json!(req.system_prompt);
                wire.call("thread/start", thread).await?
            }
        };
        let Some(thread_id) = opened["thread"]["id"].as_str().map(str::to_string) else {
            return Err(HarnessError::new(FailKind::Other, "codex did not open a thread"));
        };
        let _ = events.send(HarnessEvent::Session(thread_id.clone())).await;

        let mut turn = json!({
            "threadId": thread_id,
            "input": [{ "type": "text", "text": req.prompt, "text_elements": [] }],
        });
        if let Some(effort) = &req.effort {
            turn["effort"] = json!(effort);
        }
        wire.next_id += 1;
        let turn_request = wire.next_id;
        wire.send(json!({ "id": turn_request, "method": "turn/start", "params": turn })).await?;

        let mut parser = CodexParser::default();
        loop {
            let Some(v) = wire.next().await else {
                return Err(HarnessError::new(FailKind::Other, String::new()));
            };
            let method = v["method"].as_str();
            match (method, v.get("id")) {
                // The server asks something.
                (Some(method), Some(id)) if !id.is_null() => {
                    let answer = match approval_request(method, &v["params"]) {
                        Some((tool, input)) => {
                            let (allowed, reason) = match &req.approver {
                                Some(ask) => (ask.0)(tool, input).await,
                                None => (false, "Nobody is here to approve this.".into()),
                            };
                            json!({ "id": id, "result": approval_response(method, allowed, &reason) })
                        }
                        None => json!({
                            "id": id,
                            "error": { "code": -32601, "message": format!("Bosun does not answer {method}") },
                        }),
                    };
                    wire.send(answer).await?;
                }
                (Some(method), _) => {
                    for event in parser.note(method, &v["params"]) {
                        let _ = events.send(event).await;
                    }
                    if let Some(result) = parser.result.take() {
                        return result;
                    }
                }
                // The answer to `turn/start`: only a refusal matters.
                (None, Some(id)) if id.as_u64() == Some(turn_request) => {
                    if let Some(e) = v.get("error") {
                        return Err(HarnessError::classify(
                            e["message"].as_str().unwrap_or("codex refused the turn").to_string(),
                        ));
                    }
                }
                _ => {}
            }
        }
    }
}

/// A server name as part of a variable name: letters, digits and `_` only.
fn names_key(name: &str) -> String {
    name.chars().map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_uppercase() } else { '_' }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_turns_notifications_become_events() {
        let mut p = CodexParser::default();
        let mut events = vec![];
        for (method, params) in [
            ("turn/started", json!({ "threadId": "t", "turn": { "id": "u" } })),
            ("item/agentMessage/delta", json!({ "itemId": "m1", "delta": "Look" })),
            ("item/agentMessage/delta", json!({ "itemId": "m1", "delta": "ing." })),
            ("item/completed", json!({ "item": { "type": "agentMessage", "id": "m1", "text": "Looking." } })),
            (
                "item/completed",
                json!({ "item": { "type": "commandExecution", "id": "c1", "command": "ls -la" } }),
            ),
            (
                "item/completed",
                json!({ "item": { "type": "mcpToolCall", "id": "x1", "server": "bosun", "tool": "item_add", "arguments": { "title": "Ship" } } }),
            ),
            (
                "item/completed",
                json!({ "item": { "type": "fileChange", "id": "f1", "changes": [{ "path": "a.rs" }, { "path": "b.rs" }] } }),
            ),
            // A message that did not stream arrives whole.
            ("item/completed", json!({ "item": { "type": "agentMessage", "id": "m2", "text": "Done." } })),
            (
                "thread/tokenUsage/updated",
                json!({ "tokenUsage": { "last": { "inputTokens": 10, "outputTokens": 2 } } }),
            ),
            (
                "thread/tokenUsage/updated",
                json!({ "tokenUsage": { "last": { "totalTokens": 35, "inputTokens": 30, "cachedInputTokens": 20, "cacheWriteInputTokens": 0, "outputTokens": 5, "reasoningOutputTokens": 1 } } }),
            ),
            (
                "account/rateLimits/updated",
                json!({ "rateLimits": { "primary": { "usedPercent": 41.5, "windowDurationMins": 300, "resetsAt": 1765500000 }, "secondary": null } }),
            ),
            ("turn/completed", json!({ "turn": { "id": "u", "status": "completed", "error": null } })),
        ] {
            events.extend(p.note(method, &params));
        }
        let text: String = events
            .iter()
            .filter_map(|e| if let HarnessEvent::Text(t) = e { Some(t.as_str()) } else { None })
            .collect();
        assert_eq!(text, "Looking.\n\nDone.");
        let steps: Vec<(&str, &str)> = events
            .iter()
            .filter_map(|e| match e {
                HarnessEvent::ToolStep { name, summary } => Some((name.as_str(), summary.as_str())),
                _ => None,
            })
            .collect();
        assert_eq!(steps, [("shell", "ls -la"), ("bosun.item_add", "Ship"), ("edit", "a.rs, b.rs")]);
        // Cached tokens are taken out of the input count and kept apart.
        assert!(events.contains(&HarnessEvent::Usage(Usage {
            input_tokens: 20,
            output_tokens: 7,
            cache_read_tokens: 20,
            ..Usage::default()
        })));
        assert!(
            events.contains(&HarnessEvent::Limit {
                used_percent: Some(41.5),
                resets_at: Some(1_765_500_000_000)
            })
        );
        assert!(matches!(p.result, Some(Ok(()))));
    }

    #[test]
    fn a_failed_or_interrupted_turn_says_so() {
        let mut p = CodexParser::default();
        p.note("error", &json!({ "willRetry": true, "error": { "message": "retrying" } }));
        p.note(
            "error",
            &json!({ "willRetry": false, "error": { "message": "You've hit your usage limit." } }),
        );
        p.note("turn/completed", &json!({ "turn": { "status": "failed", "error": null } }));
        let Some(Err(e)) = p.result else { panic!("no failure") };
        assert_eq!((e.kind, e.message.as_str()), (FailKind::UsageLimit, "You've hit your usage limit."));
        let mut p = CodexParser::default();
        p.note("turn/completed", &json!({ "turn": { "status": "interrupted" } }));
        assert!(matches!(p.result, Some(Err(HarnessError { kind: FailKind::Cancelled, .. }))));
    }

    #[test]
    fn approval_requests_map_to_tools_and_answers() {
        let (tool, input) = approval_request(
            "item/commandExecution/requestApproval",
            &json!({ "threadId": "t", "command": "curl https://example.com", "cwd": "/work", "reason": "needs the network" }),
        )
        .unwrap();
        assert_eq!(tool, "shell");
        assert_eq!(
            input,
            json!({ "command": "curl https://example.com", "cwd": "/work", "reason": "needs the network" })
        );
        let (tool, input) = approval_request(
            "item/fileChange/requestApproval",
            &json!({ "reason": null, "grantRoot": "/etc" }),
        )
        .unwrap();
        assert_eq!((tool.as_str(), input), ("edit", json!({ "write_under": "/etc" })));
        let (tool, input) = approval_request("item/fileChange/requestApproval", &json!({})).unwrap();
        assert_eq!(tool, "edit");
        assert!(input["change"].is_string());
        let (tool, input) = approval_request(
            "execCommandApproval",
            &json!({ "command": ["rm", "-rf", "build"], "cwd": "/w" }),
        )
        .unwrap();
        assert_eq!((tool.as_str(), input), ("shell", json!({ "command": "rm -rf build", "cwd": "/w" })));
        assert!(approval_request("item/tool/requestUserInput", &json!({})).is_none());

        assert_eq!(
            approval_response("item/commandExecution/requestApproval", true, ""),
            json!({ "decision": "accept" })
        );
        assert_eq!(
            approval_response("item/fileChange/requestApproval", false, "no"),
            json!({ "decision": "decline" })
        );
        assert_eq!(approval_response("execCommandApproval", true, ""), json!({ "decision": "approved" }));
        assert_eq!(
            approval_response("applyPatchApproval", false, "The owner denied this."),
            json!({ "decision": { "denied": { "rejection": "The owner denied this." } } })
        );
    }
}
