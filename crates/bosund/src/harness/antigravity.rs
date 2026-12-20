//! Google's Antigravity CLI (`agy`) through `agy acp`: the Agent Client Protocol, JSON-RPC 2.0 over
//! the child's stdin and stdout, one JSON value per line. Learned from Rakazo's ACP adapter and
//! read from agy 1.6.
//!
//! A turn starts `agy acp` (with `--gemini-dir` for a Bosun-made sign-in), opens or resumes a
//! session with Bosun's MCP server and the bot's others, appends Bosun's system prompt through
//! `_meta.antigravity.systemPrompt`, picks the model, thinking level and mode with
//! `session/set_config_option`, then sends the prompt. agy's own tools stay on; what its
//! permission rules leave open comes back as `session/request_permission`, which Bosun answers
//! from the bot's approval rules or a card.
//!
//! The account runs on the owner's Google sign-in (a free, AI Pro or AI Ultra plan), a Gemini API
//! key set in agy's own settings, or Vertex: whatever `agy` itself was signed in with.

use std::path::PathBuf;
use std::process::Stdio;

use async_trait::async_trait;
use bosun_proto::Usage;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::sync::mpsc;

use super::{FailKind, Harness, HarnessError, HarnessEvent, TurnRequest, summarize_input, tail};

/// What Bosun's MCP server is called in the session: agy names its calls `bosun_<tool>`.
const SERVER: &str = "bosun";

pub struct AntigravityHarness {
    bin: PathBuf,
}

impl AntigravityHarness {
    pub fn new(bin: PathBuf) -> Self {
        Self { bin }
    }
}

/// The arguments of `agy acp` for a turn.
pub fn acp_args(req: &TurnRequest) -> Vec<String> {
    let mut args = vec!["acp".to_string()];
    if let Some(dir) = &req.account_dir {
        args.push("--gemini-dir".into());
        args.push(dir.display().to_string());
    }
    for dir in &req.read_dirs {
        args.push("--add-dir".into());
        args.push(dir.display().to_string());
    }
    args
}

/// The MCP servers a session gets, as ACP spells them: Bosun's first (over HTTP), then the bot's.
pub fn mcp_servers(req: &TurnRequest) -> Vec<Value> {
    let mut list = vec![json!({ "type": "http", "name": SERVER, "url": req.mcp_url, "headers": [] })];
    for m in &req.extra_mcp {
        if m.url.is_empty() {
            let env: Vec<Value> = m.env.iter().map(|v| json!({ "name": v.name, "value": v.value })).collect();
            // A command line as one shell string, as the bot's settings hold it.
            list.push(json!({ "name": m.name, "command": "sh", "args": ["-c", m.command], "env": env }));
        } else {
            // Its headers are added by Bosun on the way (the URL goes through Bosun).
            list.push(json!({ "type": "http", "name": m.name, "url": m.url, "headers": [] }));
        }
    }
    list
}

/// What a `session/request_permission` asks for, as a Bosun tool name and its input. Names follow
/// Codex's (`shell`, `edit`), so one approval rule covers both agents.
pub fn approval_request(params: &Value) -> (String, Value) {
    let call = &params["toolCall"];
    let raw = &call["rawInput"];
    let title = call["title"].as_str().unwrap_or("").to_string();
    let mut input = serde_json::Map::new();
    let text = |v: &Value, keys: &[&str]| {
        keys.iter().find_map(|k| v[*k].as_str().filter(|s| !s.is_empty()).map(str::to_string))
    };
    let tool = match call["kind"].as_str().unwrap_or("") {
        "execute" => {
            let command = text(raw, &["command", "CommandLine", "commandLine", "cmd"])
                .or_else(|| {
                    raw["command"]
                        .as_array()
                        .map(|a| a.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(" "))
                })
                .unwrap_or_else(|| title.clone());
            input.insert("command".into(), json!(command));
            "shell".to_string()
        }
        "edit" | "delete" | "move" => {
            let files: Vec<String> = call["locations"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|l| l["path"].as_str().map(str::to_string))
                .collect();
            if !files.is_empty() {
                input.insert("files".into(), json!(files));
            } else if let Some(p) = text(raw, &["path", "file_path", "TargetFile", "AbsolutePath"]) {
                input.insert("files".into(), json!([p]));
            }
            "edit".to_string()
        }
        "fetch" => {
            if let Some(url) = text(raw, &["url", "Url", "query"]) {
                input.insert("url".into(), json!(url));
            }
            "web_fetch".to_string()
        }
        // An MCP tool or one of agy's own others: its name, as agy reports it.
        _ => {
            if let Value::Object(m) = raw {
                input.extend(m.clone());
            }
            call["name"]
                .as_str()
                .map(str::to_string)
                .unwrap_or_else(|| if title.is_empty() { "tool".into() } else { title.clone() })
        }
    };
    if !title.is_empty() && !input.contains_key("description") {
        input.insert("description".into(), json!(title));
    }
    (tool, Value::Object(input))
}

/// The answer to a permission request: the option of the right kind, once (never "always": the
/// bot's own rules are where a standing answer lives).
pub fn approval_response(params: &Value, allowed: bool) -> Value {
    let options = params["options"].as_array().cloned().unwrap_or_default();
    let want: &[&str] =
        if allowed { &["allow_once", "allow_always"] } else { &["reject_once", "reject_always"] };
    let pick = want.iter().find_map(|k| options.iter().find(|o| o["kind"] == *k)).or_else(|| {
        // Options without kinds: by name.
        let word = if allowed { "allow" } else { "deny" };
        options.iter().find(|o| o["name"].as_str().is_some_and(|n| n.to_lowercase().contains(word)))
    });
    match pick.and_then(|o| o["optionId"].as_str()) {
        Some(id) => json!({ "outcome": { "outcome": "selected", "optionId": id } }),
        None => json!({ "outcome": { "outcome": "cancelled" } }),
    }
}

/// Usage as ACP reports it with a prompt's answer (Antigravity's `turnUsage`).
pub fn usage_of(v: &Value) -> Option<Usage> {
    let u = if v["usage"].is_object() {
        &v["usage"]
    } else if v["_meta"]["antigravity"]["usage"].is_object() {
        &v["_meta"]["antigravity"]["usage"]
    } else {
        return None;
    };
    let n = |keys: &[&str]| keys.iter().find_map(|k| u[*k].as_i64()).unwrap_or(0);
    let cache_read = n(&["cachedReadTokens", "cacheReadTokens", "cached_read_tokens"]);
    let cache_write = n(&["cachedWriteTokens", "cacheWriteTokens", "cached_write_tokens"]);
    let input = n(&["inputTokens", "input_tokens"]);
    Some(Usage {
        // Cached tokens are counted inside the input; Bosun keeps them apart.
        input_tokens: (input - cache_read - cache_write).max(0),
        output_tokens: n(&["outputTokens", "output_tokens"]) + n(&["thoughtTokens", "thought_tokens"]),
        cache_read_tokens: cache_read,
        cache_write_tokens: cache_write,
        ..Usage::default()
    })
}

/// Turns `session/update` notifications into harness events.
#[derive(Default)]
pub struct AcpParser {
    any_text: bool,
    /// Text came last: the next text after a tool step starts a new paragraph.
    in_text: bool,
    /// Tool calls already shown, by id.
    shown: std::collections::HashSet<String>,
}

impl AcpParser {
    pub fn update(&mut self, u: &Value) -> Vec<HarnessEvent> {
        let mut out = vec![];
        match u["sessionUpdate"].as_str().unwrap_or("") {
            "agent_message_chunk" => {
                let text = match &u["content"] {
                    Value::Object(c) if c.get("type").and_then(Value::as_str) == Some("text") => {
                        c.get("text").and_then(Value::as_str).unwrap_or("")
                    }
                    _ => "",
                };
                if text.is_empty() {
                    return out;
                }
                if self.any_text && !self.in_text {
                    out.push(HarnessEvent::Text("\n\n".into()));
                }
                self.any_text = true;
                self.in_text = true;
                out.push(HarnessEvent::Text(text.to_string()));
            }
            "tool_call" | "tool_call_update" => {
                let id = u["toolCallId"].as_str().unwrap_or("").to_string();
                // Shown once, when it starts (or when a late update first names it).
                if self.shown.contains(&id) || (u["title"].is_null() && u["kind"].is_null()) {
                    return out;
                }
                if matches!(u["status"].as_str(), Some("failed")) && u["sessionUpdate"] == "tool_call_update"
                {
                    return out;
                }
                self.shown.insert(id);
                self.in_text = false;
                out.push(tool_step(u));
            }
            // How big the session's context is now.
            "usage_update" => {
                if let Some(used) = u["used"].as_i64() {
                    out.push(HarnessEvent::Context(used));
                }
            }
            _ => {}
        }
        out
    }
}

/// One line for a tool call in the folded list.
fn tool_step(u: &Value) -> HarnessEvent {
    let title = u["title"].as_str().unwrap_or("").to_string();
    let raw = &u["rawInput"];
    let name = match u["kind"].as_str().unwrap_or("") {
        "execute" => "shell".to_string(),
        "edit" | "delete" | "move" => "edit".to_string(),
        "read" => "read".to_string(),
        "search" => "search".to_string(),
        "fetch" => "web_fetch".to_string(),
        "think" => "think".to_string(),
        _ => match u["name"].as_str() {
            Some(n) => n.to_string(),
            // agy names an MCP call `<server>_<tool>` in its title.
            None if title.starts_with(&format!("{SERVER}_")) => {
                format!("{SERVER}.{}", &title[SERVER.len() + 1..])
            }
            None => "tool".to_string(),
        },
    };
    let summary = {
        let s = summarize_input(raw);
        if s.is_empty() || raw.is_null() {
            let mut t: String = title.lines().next().unwrap_or("").chars().take(100).collect();
            if title.chars().count() > 100 {
                t.push('…');
            }
            t
        } else {
            s
        }
    };
    HarnessEvent::ToolStep { name, summary }
}

/// What a session was opened with: the config options it offers and the modes it has.
fn find_option<'a>(opened: &'a Value, id: &str) -> Option<&'a Value> {
    opened["configOptions"].as_array()?.iter().find(|o| {
        o["id"] == id || o["category"] == id || (id == "thought_level" && o["category"] == "thought_level")
    })
}

/// Every value an option offers (its options may be grouped).
fn option_values(option: &Value) -> Vec<(String, String)> {
    fn walk(v: &Value, out: &mut Vec<(String, String)>) {
        for o in v.as_array().into_iter().flatten() {
            if o["options"].is_array() {
                walk(&o["options"], out);
            } else if let Some(value) = o["value"].as_str() {
                out.push((value.to_string(), o["name"].as_str().unwrap_or(value).to_string()));
            }
        }
    }
    let mut out = vec![];
    walk(&option["options"], &mut out);
    out
}

/// The value of an option that means `want`: its id, or its name, ignoring case and spaces.
pub fn pick_value(option: &Value, want: &str) -> Option<String> {
    let norm = |s: &str| s.to_lowercase().replace([' ', '-', '_'], "");
    let w = norm(want);
    let values = option_values(option);
    values
        .iter()
        .find(|(v, _)| *v == want)
        .or_else(|| values.iter().find(|(v, n)| norm(v) == w || norm(n) == w))
        // "xhigh" is agy's "Extra".
        .or_else(|| (w == "xhigh").then(|| values.iter().find(|(_, n)| norm(n) == "extra")).flatten())
        .map(|(v, _)| v.clone())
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
            .map_err(|e| HarnessError::new(FailKind::Other, format!("agy stopped listening: {e}")))
    }

    async fn next(&mut self) -> Option<Value> {
        loop {
            let line = self.lines.next_line().await.ok()??;
            if let Ok(v) = serde_json::from_str::<Value>(&line) {
                return Some(v);
            }
        }
    }

    fn start(&mut self, method: &str, params: Value) -> (u64, Value) {
        self.next_id += 1;
        let id = self.next_id;
        (id, json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }))
    }
}

/// What a refusal from agy means.
fn refusal(e: &Value) -> HarnessError {
    let message = e["message"].as_str().unwrap_or("agy refused").to_string();
    let detail = e["data"]["message"].as_str().or(e["data"]["details"].as_str()).unwrap_or("");
    let full = if detail.is_empty() || message.contains(detail) {
        message.clone()
    } else {
        format!("{message}: {detail}")
    };
    let m = full.to_lowercase();
    if m.contains("authentication required") || m.contains("not signed in") {
        return HarnessError::new(
            FailKind::Auth,
            "Antigravity is not signed in. Sign in from Bosun's Accounts, or run agy login.",
        );
    }
    if m.contains("session not found") || e["code"] == -32002 {
        return HarnessError::new(FailKind::LostSession, full);
    }
    if m.contains("resource_exhausted") || m.contains("resource exhausted") || m.contains("exhausted your") {
        return HarnessError::new(FailKind::UsageLimit, full);
    }
    HarnessError::classify(full)
}

#[async_trait]
impl Harness for AntigravityHarness {
    fn name(&self) -> &str {
        "antigravity"
    }

    async fn run_turn(
        &self,
        req: TurnRequest,
        events: mpsc::Sender<HarnessEvent>,
    ) -> Result<(), HarnessError> {
        let mut cmd = tokio::process::Command::new(&self.bin);
        cmd.args(acp_args(&req));
        // An update mid-turn would swap the program under a running session.
        cmd.env("AGY_CLI_DISABLE_AUTO_UPDATE", "true");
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
        let mut session: Option<String> = None;
        let result = {
            let run = converse(&mut wire, &req, &events, &mut session);
            tokio::select! {
                r = run => r,
                _ = req.cancel.cancelled() => Err(HarnessError::new(FailKind::Cancelled, "stopped")),
            }
        };
        if result.as_ref().is_err_and(|e| e.kind == FailKind::Cancelled)
            && let Some(sid) = &session
        {
            // Let agy stop the prompt and save the session before it goes.
            let _ = wire
                .send(json!({ "jsonrpc": "2.0", "method": "session/cancel", "params": { "sessionId": sid } }))
                .await;
            let _ = tokio::time::timeout(std::time::Duration::from_secs(2), async {
                while let Some(v) = wire.next().await {
                    if v.get("result").is_some_and(|r| r.get("stopReason").is_some()) {
                        break;
                    }
                }
            })
            .await;
        }
        let _ = child.kill().await;
        match result {
            // agy went away without saying why: its last words are on stderr.
            Err(e) if e.kind == FailKind::Other && e.message.is_empty() => {
                let err = tail(&stderr_task.await.unwrap_or_default(), 6);
                Err(HarnessError::classify(if err.is_empty() {
                    "agy stopped without a result".to_string()
                } else {
                    err
                }))
            }
            other => other,
        }
    }
}

/// One turn: initialize, open or resume the session, set it up, send the prompt, then follow
/// what agy says until the prompt is answered, answering its permission requests on the way.
async fn converse(
    wire: &mut Wire,
    req: &TurnRequest,
    events: &mpsc::Sender<HarnessEvent>,
    session: &mut Option<String>,
) -> Result<(), HarnessError> {
    let mut parser = AcpParser::default();
    // Updates of a session being loaded replay its history: not this turn's.
    let mut replaying = false;

    // Send a request and wait for its answer, handling what comes in between.
    macro_rules! call {
        ($method:expr, $params:expr) => {{
            let (id, msg) = wire.start($method, $params);
            wire.send(msg).await?;
            loop {
                let Some(v) = wire.next().await else {
                    break Err(HarnessError::new(FailKind::Other, String::new()));
                };
                if v["id"].as_u64() == Some(id) && v.get("method").is_none() {
                    break match v.get("error") {
                        Some(e) => Err(refusal(e)),
                        None => Ok(v["result"].clone()),
                    };
                }
                handle(wire, req, events, &mut parser, replaying, &v).await?;
            }
        }};
    }

    let init = call!(
        "initialize",
        json!({
            "protocolVersion": 1,
            "clientCapabilities": { "fs": { "readTextFile": false, "writeTextFile": false }, "terminal": false },
            "clientInfo": { "name": "bosun", "title": "Bosun", "version": crate::VERSION },
        })
    )?;
    let caps = &init["agentCapabilities"];
    let can_resume = caps["sessionCapabilities"]["resume"].is_object();
    let can_load = caps["loadSession"] == true;

    let meta = json!({ "antigravity": { "systemPrompt": { "append": req.system_prompt } } });
    let servers = mcp_servers(req);
    let opened = match &req.session_id {
        Some(id) if can_resume || can_load => {
            let params = json!({ "sessionId": id, "cwd": req.cwd, "mcpServers": servers, "_meta": meta });
            let method = if can_resume { "session/resume" } else { "session/load" };
            replaying = !can_resume;
            let r = call!(method, params);
            replaying = false;
            let mut r = r?;
            if r.is_null() {
                r = json!({});
            }
            r["sessionId"] = json!(id);
            r
        }
        Some(_) => return Err(HarnessError::new(FailKind::LostSession, "agy cannot resume sessions")),
        None => call!("session/new", json!({ "cwd": req.cwd, "mcpServers": servers, "_meta": meta }))?,
    };
    let Some(sid) = opened["sessionId"].as_str().map(str::to_string) else {
        return Err(HarnessError::new(FailKind::Other, "agy did not open a session"));
    };
    *session = Some(sid.clone());
    let _ = events.send(HarnessEvent::Session(sid.clone())).await;

    // The exact model, thinking level and mode the bot runs on: never left to agy's defaults.
    let mode = if req.auto_review { "auto" } else { "default" };
    let mut picks: Vec<(&str, String)> = vec![];
    if let Some(model) = &req.model {
        picks.push(("model", model.clone()));
    }
    if let Some(effort) = &req.effort {
        picks.push(("thought_level", effort.clone()));
    }
    picks.push(("mode", mode.to_string()));
    let mut options = opened.clone();
    for (id, want) in picks {
        let Some(option) = find_option(&options, id) else {
            if id == "model" {
                return Err(HarnessError::new(
                    FailKind::Other,
                    "agy offers no model choice for this session",
                ));
            }
            if id == "mode" && opened["modes"]["availableModes"].is_array() {
                let _ = call!("session/set_mode", json!({ "sessionId": sid, "modeId": want }));
            }
            continue;
        };
        let Some(value) = pick_value(option, &want) else {
            if id == "model" {
                let names: Vec<String> = option_values(option).into_iter().map(|(v, _)| v).collect();
                return Err(HarnessError::new(
                    FailKind::Other,
                    format!(
                        "Antigravity has no model \"{want}\" on this sign-in. It has: {}",
                        names.join(", ")
                    ),
                ));
            }
            // A mode it does not offer (Auto needs its sandbox): it asks Bosun as usual.
            continue;
        };
        if option["currentValue"].as_str() == Some(value.as_str()) {
            continue;
        }
        let r = call!(
            "session/set_config_option",
            json!({ "sessionId": sid, "configId": option["id"], "value": value })
        )?;
        // The options can change with the model (its thinking levels).
        if r["configOptions"].is_array() {
            options = r;
        }
    }

    let prompt = json!({ "sessionId": sid, "prompt": [{ "type": "text", "text": req.prompt }] });
    let answer = call!("session/prompt", prompt)?;
    if let Some(u) = usage_of(&answer) {
        let _ = events.send(HarnessEvent::Usage(u)).await;
    }
    match answer["stopReason"].as_str().unwrap_or("end_turn") {
        "end_turn" => Ok(()),
        "cancelled" => Err(HarnessError::new(FailKind::Cancelled, "stopped")),
        "refusal" => Err(HarnessError::new(FailKind::Other, "Antigravity refused to answer.")),
        "max_tokens" => {
            Err(HarnessError::new(FailKind::Other, "Antigravity ran out of room for its answer."))
        }
        "max_turn_requests" => {
            Err(HarnessError::new(FailKind::Other, "Antigravity reached its limit of steps for one turn."))
        }
        other => Err(HarnessError::new(FailKind::Other, format!("Antigravity stopped: {other}"))),
    }
}

/// A message from agy that is not the answer awaited: an update, or a request of its own.
async fn handle(
    wire: &mut Wire,
    req: &TurnRequest,
    events: &mpsc::Sender<HarnessEvent>,
    parser: &mut AcpParser,
    replaying: bool,
    v: &Value,
) -> Result<(), HarnessError> {
    let Some(method) = v["method"].as_str() else { return Ok(()) };
    let id = v.get("id").filter(|id| !id.is_null());
    match (method, id) {
        ("session/update", None) => {
            if !replaying {
                for e in parser.update(&v["params"]["update"]) {
                    let _ = events.send(e).await;
                }
            }
        }
        ("session/request_permission", Some(id)) => {
            let params = &v["params"];
            let (tool, input) = approval_request(params);
            let (allowed, _reason) = match &req.approver {
                Some(ask) => (ask.0)(tool, input).await,
                None => (false, "Nobody is here to approve this.".into()),
            };
            wire.send(json!({ "jsonrpc": "2.0", "id": id, "result": approval_response(params, allowed) }))
                .await?;
        }
        // Bosun offers agy neither its files nor a terminal: agy uses its own.
        (_, Some(id)) => {
            wire.send(json!({
                "jsonrpc": "2.0",
                "id": id,
                "error": { "code": -32601, "message": format!("Bosun does not answer {method}") },
            }))
            .await?;
        }
        _ => {}
    }
    Ok(())
}

/// The models agy can run on a sign-in, from `agy models`. `None`: agy is not installed.
pub async fn list_models(
    bin: &std::path::Path,
    gemini_dir: Option<&std::path::Path>,
) -> Option<Vec<bosun_proto::ServedModel>> {
    // `agy models` reads the default profile only; a Bosun-made sign-in is asked over ACP.
    if let Some(dir) = gemini_dir {
        return acp_models(bin, dir).await;
    }
    let mut cmd = tokio::process::Command::new(bin);
    cmd.arg("models")
        .env("AGY_CLI_DISABLE_AUTO_UPDATE", "true")
        .current_dir(std::env::temp_dir())
        .stdin(Stdio::null())
        .kill_on_drop(true);
    match tokio::time::timeout(std::time::Duration::from_secs(20), cmd.output()).await {
        Ok(Ok(out)) if out.status.success() => Some(parse_model_list(&String::from_utf8_lossy(&out.stdout))),
        Ok(Err(e)) if e.kind() == std::io::ErrorKind::NotFound => None,
        _ => Some(vec![]),
    }
}

/// `agy models`: one model per line, its id first (a table's header and blank lines skipped).
pub fn parse_model_list(text: &str) -> Vec<bosun_proto::ServedModel> {
    let mut out: Vec<bosun_proto::ServedModel> = vec![];
    for line in text.lines() {
        let line = line.trim().trim_start_matches(['*', '-', '•', '>']).trim();
        if line.is_empty() {
            continue;
        }
        let first = line.split_whitespace().next().unwrap_or("");
        let lower = first.to_lowercase();
        if matches!(lower.as_str(), "model" | "models" | "id" | "slug" | "available") || first.ends_with(':')
        {
            continue;
        }
        // A slug: letters, digits, dots and dashes, with a dash or digit in it ("gemini-4-neon"),
        // not a word of a status line ("Fetching available models...").
        if line.ends_with("...")
            || line.ends_with('…')
            || !first.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '.' | '_' | '/'))
            || !first.chars().any(|c| c == '-' || c.is_ascii_digit())
        {
            continue;
        }
        let rest = line[first.len()..].trim().trim_start_matches(['-', '–', '—', '(', ':']).trim();
        let name = rest.trim_end_matches(')').trim();
        if out.iter().any(|m| m.id == first) {
            continue;
        }
        out.push(bosun_proto::ServedModel {
            name: if name.is_empty() { first.to_string() } else { name.to_string() },
            images: true,
            efforts: crate::choices::levels("antigravity"),
            ..crate::choices::served(first)
        });
    }
    out
}

/// The models of a sign-in folder, from the model option of a session agy opens (and closes).
async fn acp_models(bin: &std::path::Path, dir: &std::path::Path) -> Option<Vec<bosun_proto::ServedModel>> {
    let mut cmd = tokio::process::Command::new(bin);
    cmd.arg("acp")
        .arg("--gemini-dir")
        .arg(dir)
        .env("AGY_CLI_DISABLE_AUTO_UPDATE", "true")
        .current_dir(std::env::temp_dir())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return None,
        Err(_) => return Some(vec![]),
    };
    let (Some(stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else { return Some(vec![]) };
    let mut wire = Wire { stdin, lines: BufReader::new(stdout).lines(), next_id: 0 };
    let ask = async {
        let mut answer = None;
        for (method, params) in [
            ("initialize", json!({ "protocolVersion": 1, "clientCapabilities": {} })),
            ("session/new", json!({ "cwd": std::env::temp_dir(), "mcpServers": [] })),
        ] {
            let (id, msg) = wire.start(method, params);
            wire.send(msg).await.ok()?;
            answer = loop {
                let v = wire.next().await?;
                if v["id"].as_u64() == Some(id) && v.get("method").is_none() {
                    break Some(v);
                }
            };
        }
        answer
    };
    let opened = tokio::time::timeout(std::time::Duration::from_secs(20), ask).await.ok().flatten();
    let _ = child.kill().await;
    let opened = opened?;
    let option = find_option(&opened["result"], "model")?;
    Some(
        option_values(option)
            .into_iter()
            .map(|(id, name)| bosun_proto::ServedModel {
                name,
                images: true,
                efforts: crate::choices::levels("antigravity"),
                ..crate::choices::served(&id)
            })
            .collect(),
    )
    .or(Some(vec![]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn updates_become_text_tools_and_context() {
        let mut p = AcpParser::default();
        let mut events = vec![];
        for u in [
            json!({ "sessionUpdate": "agent_thought_chunk", "content": { "type": "text", "text": "hmm" } }),
            json!({ "sessionUpdate": "agent_message_chunk", "content": { "type": "text", "text": "Look" } }),
            json!({ "sessionUpdate": "agent_message_chunk", "content": { "type": "text", "text": "ing." } }),
            json!({ "sessionUpdate": "tool_call", "toolCallId": "c1", "title": "ls -la", "kind": "execute", "status": "pending", "rawInput": { "command": "ls -la" } }),
            json!({ "sessionUpdate": "tool_call_update", "toolCallId": "c1", "status": "completed" }),
            json!({ "sessionUpdate": "tool_call", "toolCallId": "c2", "title": "bosun_item_add", "kind": "other", "rawInput": { "title": "Ship" } }),
            json!({ "sessionUpdate": "tool_call", "toolCallId": "c3", "title": "Edit src/a.rs", "kind": "edit", "locations": [{ "path": "src/a.rs" }] }),
            json!({ "sessionUpdate": "usage_update", "used": 5120, "size": 1000000 }),
            json!({ "sessionUpdate": "agent_message_chunk", "content": { "type": "text", "text": "Done." } }),
        ] {
            events.extend(p.update(&u));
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
        assert_eq!(steps, [("shell", "ls -la"), ("bosun.item_add", "Ship"), ("edit", "Edit src/a.rs")]);
        assert!(events.contains(&HarnessEvent::Context(5120)));
    }

    #[test]
    fn permission_requests_map_to_tools_and_options() {
        let params = json!({
            "sessionId": "s",
            "toolCall": { "toolCallId": "c1", "title": "Run npm test", "kind": "execute", "rawInput": { "command": "npm test" } },
            "options": [
                { "optionId": "a1", "name": "Allow", "kind": "allow_once" },
                { "optionId": "a2", "name": "Always allow", "kind": "allow_always" },
                { "optionId": "r1", "name": "Deny", "kind": "reject_once" },
            ],
        });
        let (tool, input) = approval_request(&params);
        assert_eq!(tool, "shell");
        assert_eq!(input, json!({ "command": "npm test", "description": "Run npm test" }));
        assert_eq!(
            approval_response(&params, true),
            json!({ "outcome": { "outcome": "selected", "optionId": "a1" } })
        );
        assert_eq!(
            approval_response(&params, false),
            json!({ "outcome": { "outcome": "selected", "optionId": "r1" } })
        );
        // Options named only: by name; none at all: cancelled.
        let named =
            json!({ "options": [{ "optionId": "x", "name": "Allow" }, { "optionId": "y", "name": "Deny" }] });
        assert_eq!(approval_response(&named, false)["outcome"]["optionId"], "y");
        assert_eq!(approval_response(&json!({}), true), json!({ "outcome": { "outcome": "cancelled" } }));

        let (tool, input) = approval_request(
            &json!({ "toolCall": { "kind": "edit", "title": "Write a.rs", "locations": [{ "path": "/w/a.rs" }] } }),
        );
        assert_eq!((tool.as_str(), &input["files"]), ("edit", &json!(["/w/a.rs"])));
        let (tool, _) = approval_request(
            &json!({ "toolCall": { "kind": "other", "title": "github_create_issue", "rawInput": {} } }),
        );
        assert_eq!(tool, "github_create_issue");
    }

    #[test]
    fn usage_takes_cached_tokens_out_of_the_input() {
        let u = usage_of(&json!({ "stopReason": "end_turn", "usage": { "inputTokens": 30, "outputTokens": 5, "thoughtTokens": 2, "cachedReadTokens": 20, "totalTokens": 37 } })).unwrap();
        assert_eq!((u.input_tokens, u.output_tokens, u.cache_read_tokens), (10, 7, 20));
        assert!(usage_of(&json!({ "stopReason": "end_turn" })).is_none());
    }

    #[test]
    fn values_are_found_by_id_or_name() {
        let option = json!({ "id": "thought_level", "options": [
            { "value": "none", "name": "None" }, { "value": "low", "name": "Low" },
            { "value": "extra", "name": "Extra" }, { "value": "max", "name": "Max" } ] });
        assert_eq!(pick_value(&option, "low").as_deref(), Some("low"));
        assert_eq!(pick_value(&option, "xhigh").as_deref(), Some("extra"));
        assert_eq!(pick_value(&option, "medium"), None);
        let grouped = json!({ "id": "model", "options": [{ "group": "Gemini", "options": [{ "value": "gemini-4-neon", "name": "Gemini 4 Neon" }] }] });
        assert_eq!(pick_value(&grouped, "Gemini 4 Neon").as_deref(), Some("gemini-4-neon"));
    }

    #[test]
    fn a_model_list_is_read_line_by_line() {
        let list = parse_model_list(
            "Fetching available models...\nAvailable models:\n\n  gemini-4-neon     Gemini 4 Neon\n* gemini-4-hydrogen  (default)\nclaude-sonnet-5-5 - Claude Sonnet 5.5\n",
        );
        let ids: Vec<&str> = list.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(ids, ["gemini-4-neon", "gemini-4-hydrogen", "claude-sonnet-5-5"]);
        assert_eq!(list[0].name, "Gemini 4 Neon");
    }

    #[test]
    fn refusals_say_what_went_wrong() {
        assert_eq!(
            refusal(&json!({ "code": -32000, "message": "Authentication required" })).kind,
            FailKind::Auth
        );
        assert_eq!(
            refusal(&json!({ "code": -32002, "message": "Session not found: x" })).kind,
            FailKind::LostSession
        );
        assert_eq!(
            refusal(&json!({ "code": -32603, "message": "RESOURCE_EXHAUSTED: quota" })).kind,
            FailKind::UsageLimit
        );
    }
}
