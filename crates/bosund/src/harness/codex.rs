//! Codex through `codex app-server`: JSON-RPC over the child's stdin and stdout, one JSON value
//! per line. Unlike `codex exec`, the app-server asks before it runs a command outside its
//! sandbox or changes a file it may not, and Bosun answers from the bot's approval rules or a
//! card. Its questions (`item/tool/requestUserInput`) become decision cards, and the bot's library
//! skills are given to Codex itself as an extra skills folder for this one process. The shapes
//! here follow the protocol the CLI itself documents (`codex app-server generate-ts`, read from
//! codex-cli 0.153 and checked against 0.179).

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
        // More access for the rest of the turn: the network, or folders outside its sandbox.
        "item/permissions/requestApproval" => {
            let asked = &params["permissions"];
            let paths = |k: &str| -> Vec<&str> {
                asked["fileSystem"][k].as_array().into_iter().flatten().filter_map(Value::as_str).collect()
            };
            let (write, read) = (paths("write"), paths("read"));
            let network = asked["network"]["enabled"] == true;
            if !write.is_empty() {
                input.insert("write_under".into(), json!(write.join(", ")));
            }
            if !read.is_empty() {
                input.insert("read_under".into(), json!(read.join(", ")));
            }
            if network {
                input.insert("network".into(), json!("any host"));
            }
            // What is asked beyond these lists is shown as it came, so nothing is granted unseen.
            if asked["fileSystem"]["entries"].as_array().is_some_and(|e| !e.is_empty()) {
                input.insert("entries".into(), asked["fileSystem"]["entries"].clone());
            }
            match (write.is_empty(), network) {
                (false, _) => "edit",
                (true, true) => "network",
                (true, false) => "read",
            }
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

/// The answer the app-server expects to an approval request. `params` is the request: a grant of
/// more access names what is granted, which is what was asked or nothing.
pub fn approval_response(method: &str, params: &Value, allowed: bool, reason: &str) -> Value {
    match method {
        "item/permissions/requestApproval" => {
            let mut granted = serde_json::Map::new();
            for k in ["network", "fileSystem"] {
                if allowed && params["permissions"][k].is_object() {
                    granted.insert(k.into(), params["permissions"][k].clone());
                }
            }
            json!({ "permissions": granted, "scope": "turn" })
        }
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

/// One question of `item/tool/requestUserInput` as a card: its id, the text shown (the question,
/// then what each option means) and the options. `None` for a question a card cannot carry: a
/// secret, free text, or options that would read the same.
pub fn card_question(q: &Value) -> Option<(String, String, Vec<String>)> {
    let line = |s: &str, max: usize| -> String {
        s.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(max).collect()
    };
    let (id, question) = (q["id"].as_str()?, line(q["question"].as_str()?, 600));
    let asked = q["options"].as_array()?;
    let options: Vec<String> =
        asked.iter().filter_map(|o| o["label"].as_str()).map(|l| line(l, 200)).collect();
    let distinct = options.iter().collect::<std::collections::HashSet<_>>().len() == options.len();
    if q["isSecret"] == true
        || question.is_empty()
        || !(1..=8).contains(&options.len())
        || options.len() != asked.len()
        || options.iter().any(String::is_empty)
        || !distinct
    {
        return None;
    }
    let mut shown = question;
    for o in asked {
        if let Some(about) = o["description"].as_str().filter(|d| !d.trim().is_empty()) {
            shown.push_str(&format!(
                "\n{}: {}",
                line(o["label"].as_str().unwrap_or(""), 200),
                line(about, 300)
            ));
        }
    }
    Some((id.to_string(), shown, options))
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
                // The prompt of the latest model call, cached parts included: the context's size.
                if n("inputTokens") > 0 {
                    out.push(HarnessEvent::Context(n("inputTokens")));
                }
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

/// The key and hash Codex gives each hook of `table` (the value of its `hooks` setting, in TOML)
/// when the table comes from the command line. Codex runs a hook only once it is trusted, and
/// trust is the hook's hash stored under its key: with these, exactly Bosun's own hooks can be
/// marked trusted for one run. Asks `codex app-server` (`hooks/list`), with a `CODEX_HOME` of its
/// own in `scratch`, so the owner's Codex folder is neither read nor written.
pub async fn hook_trust(
    bin: &std::path::Path,
    table: &str,
    scratch: &std::path::Path,
) -> Option<Vec<(String, String)>> {
    let home = scratch.join("codex-hooks");
    std::fs::create_dir_all(&home).ok()?;
    let mut cmd = tokio::process::Command::new(bin);
    cmd.arg("app-server")
        .arg("-c")
        .arg(format!("hooks={{{table}}}"))
        .env("CODEX_HOME", &home)
        .current_dir(&home)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    let mut child = cmd.spawn().ok()?;
    let mut wire =
        Wire { stdin: child.stdin.take()?, lines: BufReader::new(child.stdout.take()?).lines(), next_id: 0 };
    let listed = tokio::time::timeout(std::time::Duration::from_secs(20), async {
        let client = json!({ "name": "bosun", "title": "Bosun", "version": crate::VERSION });
        wire.call("initialize", json!({ "clientInfo": client, "capabilities": null })).await?;
        wire.send(json!({ "method": "initialized" })).await?;
        wire.call("hooks/list", json!({ "cwds": [home] })).await
    })
    .await;
    let _ = child.kill().await;
    let _ = std::fs::remove_dir_all(&home);
    let listed = listed.ok()?.ok()?;
    let found: Vec<(String, String)> = listed["data"]
        .as_array()?
        .iter()
        .flat_map(|at| at["hooks"].as_array().into_iter().flatten())
        .filter(|h| h["source"] == "sessionFlags")
        .filter_map(|h| Some((h["key"].as_str()?.to_string(), h["currentHash"].as_str()?.to_string())))
        .collect();
    (!found.is_empty()).then_some(found)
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
        // The bot's library skills, loaded by Codex itself: an extra skills folder that lasts as
        // long as this process (nothing is written to `CODEX_HOME`).
        if let Some(root) = &req.skills_plugin {
            wire.call("skills/extraRoots/set", json!({ "extraRoots": [root.join("skills")] }))
                .await
                .map_err(|e| match e.kind {
                    // An answer that says no: a Codex from before it took skill folders.
                    FailKind::Other if !e.message.is_empty() => HarnessError::new(
                        FailKind::Other,
                        format!(
                            "This Codex is too old to load the agent's skills ({}). Update Codex.",
                            e.message
                        ),
                    ),
                    _ => e,
                })?;
        }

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

        let mut input = vec![json!({ "type": "text", "text": req.prompt, "text_elements": [] })];
        // The owner picked a skill (`$<name> …`): name it to Codex outright, so it is not left
        // to the model to find.
        if let Some(skill) = picked_skill(&req.prompt, &req.skills) {
            input.push(skill);
        }
        let mut turn = json!({ "threadId": thread_id, "input": input });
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
                            let said = approval_response(method, &v["params"], allowed, &reason);
                            json!({ "id": id, "result": said })
                        }
                        // The agent asks the owner something: a card per question. One a card
                        // cannot carry, or that nobody answers, goes back without an answer.
                        None if method == "item/tool/requestUserInput" => {
                            let mut answers = serde_json::Map::new();
                            for q in v["params"]["questions"].as_array().into_iter().flatten() {
                                let (Some((qid, shown, options)), Some(ask)) = (card_question(q), &req.asker)
                                else {
                                    continue;
                                };
                                let Some(picked) = (ask.0)(shown, options).await else { break };
                                // Codex matches the answer to the option's own label.
                                let label = q["options"]
                                    .as_array()
                                    .into_iter()
                                    .flatten()
                                    .filter_map(|o| o["label"].as_str())
                                    .find(|l| l.split_whitespace().collect::<Vec<_>>().join(" ") == picked)
                                    .unwrap_or(&picked)
                                    .to_string();
                                answers.insert(qid, json!({ "answers": [label] }));
                            }
                            json!({ "id": id, "result": { "answers": answers } })
                        }
                        // A form or a page of an MCP server's own: nothing in a chat fills it in.
                        None if method == "mcpServer/elicitation/request" => {
                            json!({ "id": id, "result": { "action": "decline", "content": null, "_meta": null } })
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

/// The skill a prompt starts with (`$<name> …`), as the turn's input item, when it is one of the
/// bot's own skill folders.
fn picked_skill(prompt: &str, skills: &[PathBuf]) -> Option<Value> {
    let name = prompt.strip_prefix('$')?.split_whitespace().next()?;
    let dir = skills.iter().find(|d| d.file_name().is_some_and(|n| n == name))?;
    Some(json!({ "type": "skill", "name": name, "path": dir.join("SKILL.md") }))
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
        // The size of the context is the latest call's prompt, cached parts included.
        let sizes: Vec<i64> = events
            .iter()
            .filter_map(|e| if let HarnessEvent::Context(n) = e { Some(*n) } else { None })
            .collect();
        assert_eq!(sizes, [10, 30]);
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

        // More access for the turn: what is granted is what was asked, or nothing.
        let more = json!({ "cwd": "/w", "reason": "to install", "permissions": {
            "network": { "enabled": true }, "fileSystem": { "read": null, "write": ["/opt/tools"] } } });
        let (tool, input) = approval_request("item/permissions/requestApproval", &more).unwrap();
        assert_eq!(tool, "edit");
        assert_eq!(
            input,
            json!({ "write_under": "/opt/tools", "network": "any host", "cwd": "/w", "reason": "to install" })
        );
        assert_eq!(
            approval_response("item/permissions/requestApproval", &more, true, ""),
            json!({ "permissions": more["permissions"], "scope": "turn" })
        );
        assert_eq!(
            approval_response("item/permissions/requestApproval", &more, false, "no"),
            json!({ "permissions": {}, "scope": "turn" })
        );
        let net = json!({ "permissions": { "network": { "enabled": true }, "fileSystem": null } });
        assert_eq!(approval_request("item/permissions/requestApproval", &net).unwrap().0, "network");
        assert_eq!(
            approval_response("item/permissions/requestApproval", &net, true, ""),
            json!({ "permissions": { "network": { "enabled": true } }, "scope": "turn" })
        );
    }

    #[test]
    fn a_question_becomes_a_card_only_when_a_card_can_carry_it() {
        let q = json!({ "id": "q1", "header": "Drink", "question": "Tea or\ncoffee?", "isOther": false, "isSecret": false,
            "options": [{ "label": "Tea", "description": "Green." }, { "label": "Coffee", "description": "" }] });
        let (id, shown, options) = card_question(&q).unwrap();
        assert_eq!((id.as_str(), shown.as_str()), ("q1", "Tea or coffee?\nTea: Green."));
        assert_eq!(options, ["Tea", "Coffee"]);
        let mut secret = q.clone();
        secret["isSecret"] = json!(true);
        assert!(card_question(&secret).is_none());
        let mut open = q.clone();
        open["options"] = Value::Null;
        assert!(card_question(&open).is_none());
        let mut same = q.clone();
        same["options"][1]["label"] = json!("Tea");
        assert!(card_question(&same).is_none());

        assert_eq!(
            approval_response("item/commandExecution/requestApproval", &json!({}), true, ""),
            json!({ "decision": "accept" })
        );
        assert_eq!(
            approval_response("item/fileChange/requestApproval", &json!({}), false, "no"),
            json!({ "decision": "decline" })
        );
        assert_eq!(
            approval_response("execCommandApproval", &json!({}), true, ""),
            json!({ "decision": "approved" })
        );
        assert_eq!(
            approval_response("applyPatchApproval", &json!({}), false, "The owner denied this."),
            json!({ "decision": { "denied": { "rejection": "The owner denied this." } } })
        );
    }
}
