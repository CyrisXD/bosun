//! A stand-in for a coding agent CLI, for tests. It speaks Claude Code's stream-json format on
//! stdin/stdout and is scripted by directives in the prompt:
//!
//! - `[[do:TOOL {json}]]`    call a Bosun MCP tool, say nothing about the result
//! - `[[show:TOOL {json}]]`  call a tool and add its result to the reply
//! - `[[permission:TOOL {json}]]`  ask the permission-prompt tool, reply "allowed"/"denied"
//!   (with `--permission-mode auto` it decides like Claude Code's auto mode: ordinary calls are
//!   allowed, risky ones blocked, and only input with "needs-owner" reaches the tool)
//! - `[[permission-how:TOOL {json}]]`  the same, and say how the answer came: "(stream)" or "(json)"
//! - `[[permission-quit:TOOL {json}]]`  ask, then hang up after 1.5 s without an answer
//! - `[[say:TEXT]]`          reply with exactly TEXT instead of the echo
//! - `[[usage:{json}]]`      put these fields in the result event (`total_cost_usd`, `usage`, `modelUsage`)
//! - `[[call-context:N]]`    one model call (an assistant event) whose prompt was N tokens
//! - `[[api:MODEL]]`         make one model call to `$ANTHROPIC_BASE_URL/v1/messages` with
//!   `$ANTHROPIC_AUTH_TOKEN`, the way Claude Code does on an API-key account, and reply with the answer's text
//! - `[[env:NAME]]`          reply with that environment variable, or "(unset)"
//! - `[[read:PATH]]`, `[[write-file:PATH TEXT]]`, `[[move:FROM TO]]`, `[[link:TARGET PATH]]`,
//!   `[[mkdir:PATH]]`, `[[pwd]]`, `[[connect:IP:PORT]]` (a plain TCP connect),
//!   `[[fetch:URL]]` (a GET through the proxy variables): what happened, for sandbox tests
//! - `[[tools]]`             reply with the names of the tools Bosun lists for this turn
//! - A prompt that clears a chat runs `.fake-clear` in the turn's folder as its script (or writes
//!   a plain summary); a memory tidy-up replies with `.fake-tidy` word for word (or `[]`).
//! - `[[sleep:MS]]`, `[[error:MESSAGE]]`, `[[args]]` (reply with the CLI arguments), `[[mcp]]`
//!   (reply with the names of the MCP servers it was given),
//!   `[[context]]` (reply with what Bosun put before the owner's words)
//!
//! Started with `--worker [--oneshot] TASK` it plays a worker in a terminal instead: prints
//! "Model: M" and "Blocked: TOOLS" when given, then "Working on: TASK", runs `[[write:FILE TEXT]]`, `[[sleep:MS]]`, `[[notify:TEXT]]`,
//! `[[fail:TEXT]]` and `[[commit:MESSAGE]]`, prints "Done: TASK" and tells the daemon through
//! `$BOSUN_WORKER_HOOK`. Unless `--oneshot`, it then answers each typed line with "Got: LINE"
//! until it reads "exit". Started with `--mcp-server` it is a one-tool MCP server on stdin/stdout.
//!
//! Started with `--mode json` it plays Pi instead: it reads the extension's config from
//! `BOSUN_PI_CONFIG`, prints Pi's JSON events, and runs `[[say]]`, `[[args]]`, `[[env]]`,
//! `[[mcp]]` (the servers the extension registers), `[[do]]`/`[[show]]`, `[[error]]`,
//! `[[permission:TOOL {json}]]` (the extension's `tool_call` check: Pi's tool name, asked of
//! Bosun as Bash/Edit/Write or an MCP tool's name) and `[[api]]` (one call to the extension's
//! provider with `$BOSUN_API_TOKEN`).
//!
//! Started with `acp` it plays Antigravity's `agy acp` instead: ACP over stdin/stdout, with
//! `[[say]]`, `[[args]]`, `[[mcp]]` (the servers of the session), `[[do]]`/`[[show]]`, `[[error]]`,
//! `[[config]]` (the model, thinking level and mode set), `[[system]]` (the system prompt
//! appended), `[[permission:COMMAND]]` (asks the client to run a command, replies
//! "allowed"/"denied") and `[[limit]]` (the prompt fails as an exhausted quota does). A file
//! `agy-signed-out` in `BOSUN_FAKE_STATE` makes every session fail as agy does signed out.
//! `login --status` and `models` answer as agy does.
//!
//! With `BOSUN_FAKE_SCENES` set a few plain sentences are scripted too, so demos and app tests read like a real chat:
//! "status report" (table, chart and PR card), "should we ship" (a decision card), "track X" (an
//! item), "start a worker to X" and the answer to a card.
//!
//! Without `[[say]]` it replies "You said: <prompt>" and "(turn N)" from the second turn of a
//! resumed session. A config dir (`CLAUDE_CONFIG_DIR`) holding a file `usage-limited` makes every
//! turn fail with a usage-limit error; when the file holds a time (Unix seconds), only until
//! then, and the error says it resets then. A file `signed-out` there makes every turn fail as
//! Claude Code does when it is not signed in, until `auth login` signs the folder in again. A file
//! `sessions-lost` makes resuming any session fail as Claude Code does when it can't find it.

use std::io::{BufRead, Write};

use serde_json::{Value, json};

struct Args {
    resume: Option<String>,
    mcp_url: Option<String>,
    /// Names of every MCP server in the config, in order.
    mcp_servers: Vec<String>,
    permission_tool: Option<String>,
    /// Started with `--permission-mode auto`: plays Claude Code's auto mode.
    auto: bool,
    /// From `--disallowedTools=A,B`: tools it may not use at all.
    disallowed: Vec<String>,
    all: Vec<String>,
}

fn parse_args() -> Args {
    let all: Vec<String> = std::env::args().skip(1).collect();
    let value = |flag: &str| all.iter().position(|a| a == flag).and_then(|i| all.get(i + 1)).cloned();
    let config: Option<Value> = value("--mcp-config").and_then(|path| {
        let raw = std::fs::read_to_string(&path).unwrap_or(path);
        serde_json::from_str(&raw).ok()
    });
    let mcp_url = config.as_ref().and_then(|v| v["mcpServers"]["bosun"]["url"].as_str().map(str::to_string));
    let mcp_servers = config
        .as_ref()
        .and_then(|v| v["mcpServers"].as_object().map(|o| o.keys().cloned().collect()))
        .unwrap_or_default();
    Args {
        resume: value("--resume"),
        mcp_url,
        mcp_servers,
        permission_tool: value("--permission-prompt-tool"),
        auto: value("--permission-mode").as_deref() == Some("auto"),
        disallowed: all
            .iter()
            .find_map(|a| a.strip_prefix("--disallowedTools="))
            .map(|v| v.split(',').map(str::to_string).collect())
            .unwrap_or_default(),
        all,
    }
}

fn emit(v: Value) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{v}");
    let _ = out.flush();
}

async fn mcp_tools(url: &str) -> String {
    let body = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" });
    let res = reqwest::Client::new()
        .post(url)
        .header("accept", "application/json, text/event-stream")
        .json(&body)
        .send()
        .await;
    let Ok(res) = res else { return "(no answer)".into() };
    let v: Value = res.json().await.unwrap_or_default();
    let names: Vec<&str> =
        v["result"]["tools"].as_array().into_iter().flatten().filter_map(|t| t["name"].as_str()).collect();
    names.join(" ")
}

/// A tool's answer and whether it came as an event stream: plain JSON, or the message at the end
/// of a stream (a slow call).
async fn mcp_body(res: reqwest::Response) -> Result<(Value, bool), String> {
    let streamed = res
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .is_some_and(|t| t.starts_with("text/event-stream"));
    let text = res.text().await.map_err(|e| e.to_string())?;
    let json = if streamed {
        text.lines().rev().find_map(|l| l.strip_prefix("data:")).map(str::trim).unwrap_or("").to_string()
    } else {
        text
    };
    serde_json::from_str(&json).map(|v| (v, streamed)).map_err(|e| e.to_string())
}

async fn mcp_call(url: &str, tool: &str, args: Value) -> Result<String, String> {
    mcp_call_how(url, tool, args).await.map(|(text, _)| text)
}

/// A tool call's text, and whether the answer came as an event stream.
async fn mcp_call_how(url: &str, tool: &str, args: Value) -> Result<(String, bool), String> {
    let body = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": tool, "arguments": args } });
    let res = reqwest::Client::new()
        .post(url)
        .header("accept", "application/json, text/event-stream")
        .json(&body)
        .send()
        .await
        .map_err(|e| e.to_string())?;
    let (v, streamed) = mcp_body(res).await?;
    if let Some(e) = v.get("error") {
        return Err(e["message"].as_str().unwrap_or("error").to_string());
    }
    let text = v["result"]["content"][0]["text"].as_str().unwrap_or("").to_string();
    if v["result"]["isError"].as_bool() == Some(true) { Err(text) } else { Ok((text, streamed)) }
}

/// Split a prompt into plain text and `[[kind:body]]` directives, in order.
fn directives(prompt: &str) -> (String, Vec<(String, String)>) {
    let (mut text, mut found, mut rest) = (String::new(), vec![], prompt);
    while let Some(start) = rest.find("[[") {
        text.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        // JSON bodies can contain "]]": take the first closing that leaves valid JSON.
        let ends: Vec<usize> = after.match_indices("]]").map(|(i, _)| i).collect();
        let valid = |end: &&usize| {
            let inner = &after[..**end];
            let body = inner.split_once(':').map(|(_, b)| b.trim()).unwrap_or("");
            match body.split_once(' ') {
                Some((_, json)) if json.trim_start().starts_with(['{', '[']) => {
                    serde_json::from_str::<Value>(json).is_ok()
                }
                _ => true,
            }
        };
        let Some(end) = ends.iter().find(valid).or(ends.first()).copied() else { break };
        let inner = &after[..end];
        let (kind, body) = inner.split_once(':').unwrap_or((inner, ""));
        found.push((kind.trim().to_string(), body.trim().to_string()));
        rest = &after[end + 2..];
    }
    text.push_str(rest);
    (text.split_whitespace().collect::<Vec<_>>().join(" "), found)
}

/// Plain sentences that stand for a scripted turn. Returns the directives to run instead.
fn scene(prompt: &str) -> Option<String> {
    if prompt.contains("[[") || std::env::var_os("BOSUN_FAKE_SCENES").is_none() {
        return None;
    }
    let text = prompt.trim();
    let lower = text.to_lowercase();
    if lower.contains("status report") {
        let table = json!({ "block": { "type": "table", "title": "Open work", "columns": ["Task", "Owner", "State"],
            "rows": [["Sign-in flow", "worker-1", "In review"], ["Billing page", "worker-2", "Building"], ["Docs", "you", "Waiting"]] } });
        let chart = json!({ "block": { "type": "chart", "title": "Tests passing", "kind": "line",
            "labels": ["Mon", "Tue", "Wed", "Thu", "Fri"], "series": [{ "name": "Passing", "values": [212, 218, 231, 240, 252] }] } });
        let pr = json!({ "block": { "type": "pr", "title": "Add sign-in flow", "url": "https://github.com/example/app/pull/42",
            "branch": "bosun/sign-in", "number": 42, "state": "open",
            "checks": [{ "name": "build", "status": "pass" }, { "name": "test", "status": "pass" }, { "name": "lint", "status": "pending" }] } });
        return Some(format!(
            "[[say:Here is where the release stands. **Two of three** tasks are moving, and the sign-in PR is ready for you.]] \
             [[do:chat_block {table}]] [[do:chat_block {chart}]] [[do:chat_block {pr}]]"
        ));
    }
    if lower.contains("should we ship") {
        let card = json!({ "question": "Ship the sign-in flow today?", "options": ["Ship it", "Wait for lint", "Not yet"] });
        return Some(format!(
            "[[say:Lint is still running. Everything else passed.]] [[do:card_ask {card}]]"
        ));
    }
    if let Some(rest) = lower.strip_prefix("track ") {
        let title = &text[text.len() - rest.len()..];
        let item = json!({ "title": title.trim_end_matches('.') });
        return Some(format!("[[say:Tracking it.]] [[do:item_add {item}]]"));
    }
    if let Some(rest) = lower.strip_prefix("start a worker to ") {
        let job = text[text.len() - rest.len()..].trim_end_matches('.');
        let start = json!({ "name": job, "task": format!("{job} [[sleep:2500]] [[write:notes.txt done]]") });
        return Some(format!("[[say:On it. A worker has the job.]] [[do:worker_start {start}]]"));
    }
    if lower.starts_with("[routine: ") {
        return Some("[[say:All builds are green. Nothing needs you.]]".into());
    }
    if let Some(rest) = lower.strip_prefix("done: ") {
        let job = &text[text.len() - rest.len()..];
        return Some(format!("[[say:The worker finished: {job}.]]"));
    }
    if let Some(rest) = lower.strip_prefix("the owner chose: ") {
        let choice = &text[text.len() - rest.len()..];
        return Some(format!("[[say:Going with \"{choice}\".]]"));
    }
    None
}

fn split_tool(body: &str) -> (String, Value) {
    let (tool, raw) = body.split_once(' ').unwrap_or((body, "{}"));
    (tool.to_string(), serde_json::from_str(raw).unwrap_or_else(|_| json!({})))
}

fn state_dir() -> std::path::PathBuf {
    std::env::var_os("BOSUN_FAKE_STATE")
        .map(Into::into)
        .unwrap_or_else(|| std::env::temp_dir().join("bosun-fake-harness"))
}

fn stream_text(sid: &str, index: usize, text: &str) {
    emit(json!({ "type": "stream_event", "session_id": sid,
        "event": { "type": "content_block_start", "index": index, "content_block": { "type": "text", "text": "" } } }));
    let words: Vec<&str> = text.split_inclusive(' ').collect();
    for chunk in words.chunks(2) {
        emit(json!({ "type": "stream_event", "session_id": sid,
            "event": { "type": "content_block_delta", "index": index, "delta": { "type": "text_delta", "text": chunk.concat() } } }));
        std::thread::sleep(std::time::Duration::from_millis(4));
    }
    emit(json!({ "type": "assistant", "session_id": sid,
        "message": { "role": "assistant", "content": [{ "type": "text", "text": text }] } }));
}

async fn turn(args: &Args, sid: &str, prompt: &str, context: &str) {
    let config = std::env::var_os("CLAUDE_CONFIG_DIR").map(std::path::PathBuf::from);
    // A setup token (`CLAUDE_CODE_OAUTH_TOKEN`) signs it in whatever the folder says; one with
    // "expired" in it no longer works.
    let token = std::env::var("CLAUDE_CODE_OAUTH_TOKEN")
        .ok()
        .or_else(|| {
            // As Claude Code does: the token on the descriptor this names.
            let fd = std::env::var("CLAUDE_CODE_OAUTH_TOKEN_FILE_DESCRIPTOR").ok()?;
            std::fs::read_to_string(format!("/dev/fd/{}", fd.trim())).ok().map(|t| t.trim().to_string())
        })
        .filter(|t| t.starts_with("sk-ant-oat01-"));
    let signed_out = match &token {
        Some(t) => t.contains("expired"),
        None => config.as_ref().is_some_and(|d| d.join("signed-out").exists()),
    };
    if signed_out {
        // Claude Code says it as a reply first, then as the result.
        emit(json!({ "type": "assistant", "session_id": sid,
            "message": { "role": "assistant", "content": [{ "type": "text", "text": "Not logged in · Please run /login" }] } }));
        emit(
            json!({ "type": "result", "subtype": "error_during_execution", "is_error": true, "session_id": sid,
            "result": "Not logged in · Please run /login" }),
        );
        return;
    }
    if let Some(id) =
        args.resume.as_ref().filter(|_| config.as_ref().is_some_and(|d| d.join("sessions-lost").exists()))
    {
        emit(
            json!({ "type": "result", "subtype": "error_during_execution", "is_error": true, "session_id": sid,
            "errors": [format!("No conversation found with session ID: {id}")] }),
        );
        return;
    }
    let limit = config.as_ref().and_then(|d| std::fs::read_to_string(d.join("usage-limited")).ok());
    if let Some(limit) = limit {
        let now =
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
        let until = limit.trim().parse::<u64>().ok();
        if until.is_none_or(|t| now < t) {
            emit(
                json!({ "type": "result", "subtype": "error_during_execution", "is_error": true, "session_id": sid,
                "result": format!("Claude AI usage limit reached|{}", until.unwrap_or(1765500000)) }),
            );
            return;
        }
    }
    let dir = state_dir();
    let _ = std::fs::create_dir_all(&dir);
    let count_file = dir.join(format!("{sid}.count"));
    let n: u32 =
        std::fs::read_to_string(&count_file).ok().and_then(|s| s.trim().parse().ok()).unwrap_or(0) + 1;
    let _ = std::fs::write(&count_file, n.to_string());

    // A memory tidy-up gets the plan in `.fake-tidy` in its folder, word for word (or none).
    if prompt.contains("Tidy this memory file") {
        let plan = std::fs::read_to_string(".fake-tidy").unwrap_or_else(|_| "[]".into());
        stream_text(sid, 0, plan.trim());
        emit(json!({ "type": "result", "subtype": "success", "is_error": false, "session_id": sid,
            "result": plan.trim(), "total_cost_usd": 0.0, "usage": { "input_tokens": 10, "output_tokens": 10 } }));
        return;
    }
    // Clearing a chat runs the script in `.fake-clear` in its folder, or writes a plain summary.
    let cleared = prompt.contains("The owner is clearing this chat").then(|| {
        std::fs::read_to_string(".fake-clear").unwrap_or_else(|_| {
            format!(
                "[[say:Fake summary (turn {n})\nDone: we talked.\nDecided: nothing.\nStill open: nothing.]]"
            )
        })
    });
    let scripted = cleared.or_else(|| scene(prompt));
    let (clean, found) = directives(scripted.as_deref().unwrap_or(prompt));
    let said = found.iter().find(|(k, _)| k == "say").map(|(_, b)| b.clone());
    let mut reply = match said {
        Some(s) => s,
        None if clean.to_lowercase().contains("reply with the word pong") => "pong".into(),
        None if clean.is_empty() => "Done.".into(),
        None => format!("You said: {clean}"),
    };
    if n > 1 && scripted.is_none() {
        reply.push_str(&format!(" (turn {n})"));
    }
    stream_text(sid, 0, &reply);
    let mut full = reply;
    let mut index = 1;

    for (i, (kind, body)) in found.iter().enumerate() {
        let extra = match kind.as_str() {
            "do" | "show" => {
                let (tool, input) = split_tool(body);
                let id = format!("toolu_fake_{i}");
                emit(json!({ "type": "assistant", "session_id": sid, "message": { "role": "assistant",
                    "content": [{ "type": "tool_use", "id": id, "name": format!("mcp__bosun__{tool}"), "input": input }] } }));
                let result = match &args.mcp_url {
                    Some(url) => mcp_call(url, &tool, input).await,
                    None => Err("no bosun MCP server configured".into()),
                };
                let text = match &result {
                    Ok(t) => t.clone(),
                    Err(e) => format!("error: {e}"),
                };
                emit(json!({ "type": "user", "session_id": sid, "message": { "role": "user",
                    "content": [{ "type": "tool_result", "tool_use_id": id, "content": text, "is_error": result.is_err() }] } }));
                (kind == "show" || result.is_err()).then(|| format!("{tool} → {text}"))
            }
            "permission" | "permission-how" | "permission-quit" => {
                let (tool, input) = split_tool(body);
                // Auto mode, as Claude Code's classifier does it: ordinary calls run, risky ones
                // are blocked with a reason, and only what it cannot decide ("needs-owner") goes
                // to the permission tool.
                let said = input.to_string().to_lowercase();
                let auto = args.auto && !said.contains("needs-owner");
                let risky = ["rm -rf", "/etc/", "drop table"].iter().any(|r| said.contains(r));
                let verdict = match (&args.mcp_url, &args.permission_tool) {
                    _ if args.disallowed.contains(&tool) => "denied: on the block list".to_string(),
                    _ if auto && risky => "denied: blocked by auto mode".to_string(),
                    _ if auto => "allowed".to_string(),
                    (Some(url), Some(ptool)) => {
                        let name = ptool.rsplit("__").next().unwrap_or(ptool).to_string();
                        let call = mcp_call_how(
                            url,
                            &name,
                            json!({ "tool_name": tool, "input": input, "tool_use_id": format!("toolu_fake_{i}") }),
                        );
                        let res = if kind == "permission-quit" {
                            // Dropping the call closes the connection, as an agent that gave up does.
                            tokio::time::timeout(std::time::Duration::from_millis(1500), call)
                                .await
                                .unwrap_or_else(|_| Err("gave up".into()))
                        } else {
                            call.await
                        };
                        let how = |streamed: bool| match (kind.as_str(), streamed) {
                            ("permission-how", true) => " (stream)",
                            ("permission-how", false) => " (json)",
                            _ => "",
                        };
                        match res.map(|(t, streamed)| {
                            (serde_json::from_str::<Value>(&t).unwrap_or(Value::Null), streamed)
                        }) {
                            Ok((v, streamed)) if v["behavior"] == "allow" => {
                                format!("allowed{}", how(streamed))
                            }
                            Ok((v, _)) => format!("denied: {}", v["message"].as_str().unwrap_or("no answer")),
                            Err(e) => format!("denied: error: {e}"),
                        }
                    }
                    _ => "denied: no permission tool".to_string(),
                };
                Some(format!("{tool} {verdict}"))
            }
            "sleep" => {
                tokio::time::sleep(std::time::Duration::from_millis(body.parse().unwrap_or(100))).await;
                None
            }
            "args" => Some(args.all.join(" ")),
            "env" => Some(std::env::var(body).unwrap_or_else(|_| "(unset)".into())),
            "read" => Some(match std::fs::read_to_string(body.trim()) {
                Ok(t) => format!("read: {}", t.trim()),
                Err(e) => format!("cannot read: {e}"),
            }),
            "write-file" => Some({
                let (path, text) = body.split_once(' ').unwrap_or((body, ""));
                match std::fs::write(path, text) {
                    Ok(()) => "wrote".to_string(),
                    Err(e) => format!("cannot write: {e}"),
                }
            }),
            "pwd" => Some(std::env::current_dir().map(|d| d.display().to_string()).unwrap_or_default()),
            "mkdir" => Some(match std::fs::create_dir_all(body.trim()) {
                Ok(()) => "made".to_string(),
                Err(e) => format!("cannot make: {e}"),
            }),
            "link" => Some({
                let (target, at) = body.split_once(' ').unwrap_or((body, ""));
                match std::os::unix::fs::symlink(target.trim(), at.trim()) {
                    Ok(()) => "linked".to_string(),
                    Err(e) => format!("cannot link: {e}"),
                }
            }),
            "move" => Some({
                let (from, to) = body.split_once(' ').unwrap_or((body, ""));
                match std::fs::rename(from.trim(), to.trim()) {
                    Ok(()) => "moved".to_string(),
                    Err(e) => format!("cannot move: {e}"),
                }
            }),
            "connect" => Some(
                match std::net::TcpStream::connect_timeout(
                    &body.trim().parse().unwrap_or_else(|_| "0.0.0.0:0".parse().unwrap()),
                    std::time::Duration::from_secs(3),
                ) {
                    Ok(_) => "connected".to_string(),
                    Err(e) => format!("cannot connect: {e}"),
                },
            ),
            "fetch" => Some(fetch(body.trim()).await),
            "api" => Some(api_call(body).await),
            "usage" => None,
            // `[[call-context:N]]`: one model call whose prompt was N tokens (an assistant event
            // with `message.usage`, as Claude Code sends after each call).
            "call-context" => {
                let n: i64 = body.trim().parse().unwrap_or(0);
                emit(json!({ "type": "assistant", "session_id": sid, "message": { "role": "assistant",
                    "content": [{ "type": "tool_use", "id": format!("toolu_ctx_{i}"), "name": "Read", "input": { "file_path": "x" } }],
                    "usage": { "input_tokens": n / 10, "cache_read_input_tokens": n - n / 10 - 100, "cache_creation_input_tokens": 100, "output_tokens": 20 } } }));
                None
            }
            "mcp" => Some(args.mcp_servers.join(" ")),
            // `[[tools]]`: reply with the names of the tools Bosun lists for this turn.
            "tools" => Some(match &args.mcp_url {
                Some(url) => mcp_tools(url).await,
                None => "(no bosun MCP server)".into(),
            }),
            "context" => Some(context.to_string()),
            "error" => {
                emit(
                    json!({ "type": "result", "subtype": "error_during_execution", "is_error": true, "session_id": sid, "result": body }),
                );
                return;
            }
            _ => None,
        };
        if let Some(extra) = extra {
            stream_text(sid, index, &extra);
            index += 1;
            full.push_str("\n\n");
            full.push_str(&extra);
        }
    }
    let mut result = json!({ "type": "result", "subtype": "success", "is_error": false, "session_id": sid, "result": full,
        "total_cost_usd": 0.0, "usage": { "input_tokens": prompt.len() / 4 + 1, "output_tokens": full.len() / 4 + 1 } });
    for (_, body) in found.iter().filter(|(k, _)| k == "usage") {
        if let (Some(into), Ok(Value::Object(from))) = (result.as_object_mut(), serde_json::from_str(body)) {
            into.extend(from);
        }
    }
    emit(result);
}

/// One model call, the way Claude Code makes it on an API-key account.
/// `[[fetch:URL]]`: a GET the way a CLI makes one, through `HTTP(S)_PROXY` when set.
async fn fetch(url: &str) -> String {
    match reqwest::get(url).await {
        Ok(r) => {
            let status = r.status().as_u16();
            format!("fetched {status}: {}", r.text().await.unwrap_or_default().trim())
        }
        Err(e) => format!("cannot fetch: {e}"),
    }
}

async fn api_call(model: &str) -> String {
    let base = std::env::var("ANTHROPIC_BASE_URL").unwrap_or_default();
    let token = std::env::var("ANTHROPIC_AUTH_TOKEN").unwrap_or_default();
    let body =
        json!({ "model": model, "max_tokens": 16, "messages": [{ "role": "user", "content": "ping" }] });
    let sent = reqwest::Client::new()
        .post(format!("{base}/v1/messages"))
        .bearer_auth(token)
        .header("anthropic-version", "2023-06-01")
        .json(&body)
        .send()
        .await;
    match sent {
        Err(e) => format!("api error: {e}"),
        Ok(res) => {
            let status = res.status().as_u16();
            let v: Value = res.json().await.unwrap_or(Value::Null);
            let text = v["content"][0]["text"].as_str().or(v["choices"][0]["message"]["content"].as_str());
            match text {
                Some(t) => format!("api {status}: {t}"),
                None => format!("api {status}: {}", v["error"]["message"].as_str().unwrap_or("no text")),
            }
        }
    }
}

async fn hook(event: &str, body: Value) {
    if let Ok(base) = std::env::var("BOSUN_WORKER_HOOK") {
        let _ = reqwest::Client::new().post(format!("{base}/{event}")).json(&body).send().await;
    }
}

/// Ask the daemon for a permission decision, the way Claude Code's PermissionRequest hook does.
/// Returns what came back; `None` when nothing did (or the wait was cut short).
async fn ask_hook(body: Value, give_up_ms: Option<u64>) -> Option<Value> {
    let base = std::env::var("BOSUN_WORKER_HOOK").ok()?;
    let mut req = reqwest::Client::new().post(format!("{base}/permission")).json(&body);
    if let Some(ms) = give_up_ms {
        req = req.timeout(std::time::Duration::from_millis(ms));
    }
    let text = req.send().await.ok()?.text().await.ok()?;
    serde_json::from_str(&text).ok()
}

/// Play a worker in a terminal.
async fn worker(task: &str, oneshot: bool) -> i32 {
    let (clean, found) = directives(task);
    if found.is_empty() && std::env::var("BOSUN_DEMO").is_ok_and(|v| v == "1") {
        return demo_worker(&clean).await;
    }
    println!("Working on: {clean}");
    for (kind, body) in &found {
        match kind.as_str() {
            "write" => {
                let (file, text) = body.split_once(' ').unwrap_or((body, ""));
                if let Err(e) = std::fs::write(file, format!("{text}\n")) {
                    println!("could not write {file}: {e}");
                    return 2;
                }
                println!("Wrote {file}");
            }
            "commit" => {
                let run = |args: &[&str]| {
                    std::process::Command::new("git").args(args).output().map(|o| o.status.success())
                };
                let _ = run(&["add", "-A"]);
                let ok = run(&[
                    "-c",
                    "user.name=Bosun",
                    "-c",
                    "user.email=bosun@example.invalid",
                    "commit",
                    "-q",
                    "-m",
                    body,
                ]);
                println!("Commit {}", if ok.unwrap_or(false) { "made" } else { "failed" });
            }
            "sleep" => {
                tokio::time::sleep(std::time::Duration::from_millis(body.parse().unwrap_or(100))).await
            }
            "notify" => hook("notify", json!({ "message": body })).await,
            // `[[moved]]`: a tool ran (Claude Code's PostToolUse hook).
            "moved" => hook("moved", json!({})).await,
            // `[[notice:TYPE words]]`: a notification of one of Claude Code's types.
            "notice" => {
                let (kind, words) = body.split_once(' ').unwrap_or((body, ""));
                hook("notify", json!({ "message": words, "notification_type": kind })).await
            }
            // `[[permission:TOOL what]]`: ask to use a tool and wait for the answer.
            // `[[permission-drop:TOOL what]]`: ask, then hang up after 400 ms (answered in the terminal).
            "permission" | "permission-drop" => {
                let (tool, what) = body.split_once(' ').unwrap_or((body, ""));
                let input = match tool {
                    "Bash" => json!({ "command": what, "description": "A test command" }),
                    _ => json!({ "what": what }),
                };
                let asked =
                    json!({ "hook_event_name": "PermissionRequest", "tool_name": tool, "tool_input": input });
                let answer = ask_hook(asked, (kind == "permission-drop").then_some(400)).await;
                let decision =
                    &answer.as_ref().map(|a| &a["hookSpecificOutput"]["decision"]).unwrap_or(&Value::Null);
                match decision["behavior"].as_str() {
                    Some("allow") => println!("Permission {tool}: allow"),
                    Some(other) => println!(
                        "Permission {tool}: {other} ({})",
                        decision["message"].as_str().unwrap_or("")
                    ),
                    None => println!("Permission {tool}: left to the terminal"),
                }
            }
            // `[[ask:Question?|A|B]]`: Claude Code's AskUserQuestion, one question.
            "ask" => {
                let mut parts = body.split('|').map(str::trim);
                let question = parts.next().unwrap_or("");
                let options: Vec<Value> =
                    parts.map(|o| json!({ "label": o, "description": format!("Pick {o}") })).collect();
                let input = json!({ "questions": [{ "question": question, "header": "Test", "options": options, "multiSelect": false }] });
                let asked = json!({ "hook_event_name": "PermissionRequest", "tool_name": "AskUserQuestion", "tool_input": input });
                let answer = ask_hook(asked, None).await;
                let said = answer
                    .as_ref()
                    .and_then(|a| {
                        a["hookSpecificOutput"]["decision"]["updatedInput"]["answers"][question].as_str()
                    })
                    .unwrap_or("left to the terminal");
                println!("Answer: {said}");
            }
            "fail" => {
                println!("Failed: {body}");
                return 2;
            }
            _ => {}
        }
    }
    println!("Done: {clean}");
    if oneshot {
        return 0;
    }
    hook("stop", json!({ "last_assistant_message": format!("Done: {clean}") })).await;
    for line in std::io::stdin().lock().lines().map_while(Result::ok) {
        let line = line.trim().to_string();
        if line == "exit" {
            break;
        }
        if line.is_empty() {
            continue;
        }
        hook("working", json!({})).await;
        println!("Got: {line}");
        hook("stop", json!({ "last_assistant_message": format!("Got: {line}") })).await;
    }
    0
}

/// A demo daemon's worker: it reads like a coding agent at work, changes a few files in its
/// worktree and keeps working until it is stopped.
async fn demo_worker(task: &str) -> i32 {
    let pause = |ms: u64| tokio::time::sleep(std::time::Duration::from_millis(ms));
    let slug: String = task
        .split_whitespace()
        .take(4)
        .map(|w| w.chars().filter(|c| c.is_ascii_alphanumeric()).collect::<String>().to_lowercase())
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join("-");
    let file = format!("src/{}.ts", if slug.is_empty() { "change" } else { &slug });
    let (dim, bold, green, cyan, off) = ("\x1b[2m", "\x1b[1m", "\x1b[32m", "\x1b[36m", "\x1b[0m");
    println!("{bold}╭─ Claude Code{off}");
    println!(
        "{dim}│ cwd: {}{off}",
        std::env::current_dir().map(|d| d.display().to_string()).unwrap_or_default()
    );
    println!("{bold}╰─ > {off}{task}\n");
    pause(400).await;
    for (tool, what) in [
        ("Read", "README.md"),
        ("Grep", "\"export function\" in src/"),
        ("Read", "src/app.ts"),
        ("Bash", "pnpm test --filter core"),
    ] {
        println!("{cyan}●{off} {bold}{tool}{off}({what})");
        pause(250).await;
        println!("  {dim}⎿  done{off}");
    }
    pause(300).await;
    println!("\n{cyan}●{off} I'll add this in {file} and wire it into the app.\n");
    let body: String = (1..=12)
        .map(|i| {
            format!(
                "export function step{i}(input: string): string {{\n  // {task} ({i}/12)\n  return input.trim()\n}}\n\n"
            )
        })
        .collect();
    let _ = std::fs::create_dir_all("src");
    let _ = std::fs::write(&file, format!("// {task}\n\n{body}"));
    println!("{cyan}●{off} {bold}Write{off}({file})");
    println!("  {dim}⎿  Wrote {} lines{off}", body.lines().count() + 2);
    pause(300).await;
    if let Ok(readme) = std::fs::read_to_string("README.md") {
        let mut lines: Vec<&str> = readme.lines().collect();
        lines.truncate(lines.len().saturating_sub(2));
        let note = format!("\n## {task}\n\nSee `{file}`. Covered by the core tests.\n");
        let _ = std::fs::write("README.md", format!("{}\n{note}", lines.join("\n")));
        println!("{cyan}●{off} {bold}Update{off}(README.md)");
        println!("  {dim}⎿  Updated README.md with 4 additions and 2 removals{off}");
    }
    pause(300).await;
    println!("{cyan}●{off} {bold}Bash{off}(pnpm test)");
    println!("  {dim}⎿  {green}✓{off}{dim} 128 passed (3.4s){off}");
    println!("\n{dim}✻ Thinking… (esc to interrupt){off}");
    // Stays at work until the worker is stopped; a typed line gets a short answer.
    for line in std::io::stdin().lock().lines().map_while(Result::ok) {
        if line.trim() == "exit" {
            break;
        }
        if !line.trim().is_empty() {
            println!("{cyan}●{off} Noted: {}", line.trim());
        }
    }
    0
}

/// A tiny MCP server on stdin/stdout, for testing "test connection": one tool, `ping`.
fn mcp_server() {
    for line in std::io::stdin().lock().lines() {
        let Ok(line) = line else { break };
        let Ok(v) = serde_json::from_str::<Value>(&line) else { continue };
        let id = v["id"].clone();
        if id.is_null() {
            continue;
        }
        let result = match v["method"].as_str() {
            Some("initialize") => json!({ "protocolVersion": "2025-03-26", "capabilities": { "tools": {} },
                "serverInfo": { "name": "fake-mcp", "version": "0.0.0" } }),
            Some("tools/list") => json!({ "tools": [{ "name": "ping", "description": "Answers pong.",
                "inputSchema": { "type": "object", "properties": {} } }] }),
            _ => json!({}),
        };
        emit(json!({ "jsonrpc": "2.0", "id": id, "result": result }));
    }
}

/// `claude auth login | status --json | logout`, played in `$CLAUDE_CONFIG_DIR`. Login gives
/// `$BROWSER` a page, then waits for the "browser" (a test) to drop `.fake-approve` in the folder,
/// for a pasted `fake-code-ok` on its input, or for `FAKE_SIGNIN_WAIT_MS` to pass. The approve file says who signs in: an email line, then a
/// plan line; "fail" makes it fail. Logout notes the folder in `<home>/accounts/.fake-logouts`.
fn fake_auth(args: &[String]) -> i32 {
    let dir = std::env::var_os("CLAUDE_CONFIG_DIR").map(std::path::PathBuf::from);
    let login_file = dir.as_ref().map(|d| d.join(".fake-login"));
    match args.first().map(String::as_str) {
        Some("login") => {
            let Some(dir) = dir else { return 2 };
            if let Some(browser) = std::env::var_os("BROWSER") {
                let _ = std::process::Command::new(browser)
                    .arg("https://claude.test/oauth/authorize?fake=1")
                    .status();
            }
            println!("Opening browser to sign in…");
            println!("If the browser didn't open, visit: https://claude.test/oauth/manual?fake=1");
            // As Claude Code does: the manual page ends with a code to paste here.
            // `fake-code-ok` signs in; anything else fails.
            println!("Paste code here if prompted > ");
            {
                let dir = dir.clone();
                std::thread::spawn(move || {
                    let mut line = String::new();
                    if std::io::stdin().read_line(&mut line).is_ok() && !line.trim().is_empty() {
                        let said = if line.trim() == "fake-code-ok" { "" } else { "fail" };
                        let _ = std::fs::write(dir.join(".fake-approve"), said);
                    }
                });
            }
            let wait = std::env::var("FAKE_SIGNIN_WAIT_MS").ok().and_then(|v| v.parse::<u128>().ok());
            let start = std::time::Instant::now();
            while !dir.join(".fake-approve").exists() && wait.is_none_or(|w| start.elapsed().as_millis() < w)
            {
                if start.elapsed().as_secs() > 60 {
                    eprintln!("Login timed out");
                    return 1;
                }
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            if std::fs::read_to_string(dir.join(".fake-approve")).is_ok_and(|t| t.trim() == "fail") {
                eprintln!("Login failed: the browser said no");
                return 1;
            }
            let said = std::fs::read_to_string(dir.join(".fake-approve")).unwrap_or_default();
            let mut said = said.lines().map(str::trim);
            let email = said.next().filter(|e| !e.is_empty()).unwrap_or("second@example.com").to_string();
            let plan = said.next().unwrap_or("max").to_string();
            let _ = std::fs::write(dir.join(".fake-login"), format!("{email}\n{plan}\n"));
            let _ = std::fs::remove_file(dir.join("signed-out"));
            println!("Login successful.");
            0
        }
        Some("status") => {
            match login_file.and_then(|f| std::fs::read_to_string(f).ok()) {
                Some(text) => {
                    let mut l = text.lines();
                    let (email, plan) = (l.next().unwrap_or(""), l.next().unwrap_or(""));
                    println!(
                        "{}",
                        json!({ "loggedIn": true, "authMethod": "claude.ai", "email": email, "subscriptionType": plan })
                    );
                }
                None => println!("{}", json!({ "loggedIn": false })),
            }
            0
        }
        Some("logout") => {
            if let Some(f) = login_file {
                let _ = std::fs::remove_file(f);
            }
            if let (Some(log), Some(dir)) =
                (dir.as_ref().and_then(|d| d.parent()?.parent()).map(|a| a.join(".fake-logouts")), dir)
            {
                use std::io::Write;
                if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(log) {
                    let _ = writeln!(f, "{}", dir.display());
                }
            }
            0
        }
        _ => 2,
    }
}

/// `claude setup-token`, played: the page, a prompt for its code, then (for `fake-code-ok`) a
/// token. `FAKE_SETUP_TOKEN` picks the token (to play one that has expired).
fn fake_setup_token() -> i32 {
    print!("\u{1b}[2J\u{1b}[1;1HWelcome\u{1b}[1Cto\u{1b}[1CClaude\u{1b}[1CCode\r\n");
    print!("Browser didn't open? Use the url below to sign in\r\n");
    print!("https://claude.ai/oauth/authorize?fake=1\r\n");
    print!("Paste code here if prompted > ");
    let _ = std::io::stdout().flush();
    let mut line = String::new();
    let _ = std::io::stdin().read_line(&mut line);
    if line.trim() != "fake-code-ok" {
        print!("\r\nOAuth error: Invalid code\r\n");
        return 1;
    }
    let token = std::env::var("FAKE_SETUP_TOKEN")
        .unwrap_or_else(|_| format!("sk-ant-oat01-{}", "fakeTOKEN0123456789_-".repeat(3)));
    print!(
        "\r\n✓ Long-lived authentication token created successfully!\r\n\r\nYour OAuth token (valid for 1 year):\r\n\r\n{token}\r\n\r\nStore this token securely.\r\n"
    );
    let _ = std::io::stdout().flush();
    0
}

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    if argv.first().map(String::as_str) == Some("auth") {
        std::process::exit(fake_auth(&argv[1..]));
    }
    if argv.first().map(String::as_str) == Some("setup-token") {
        std::process::exit(fake_setup_token());
    }
    if argv.first().map(String::as_str) == Some("acp") {
        return acp_server(&argv).await;
    }
    if argv.first().map(String::as_str) == Some("login") && argv.iter().any(|a| a == "--status") {
        if state_dir().join("agy-signed-out").exists() {
            eprintln!("Error: not signed in; run 'agy login' to sign in");
            std::process::exit(1);
        }
        println!("Signed in as owner@example.com (Google AI Pro)");
        return;
    }
    if argv.first().map(String::as_str) == Some("models") {
        println!("Fetching available models...");
        println!("fake-gemini       Fake Gemini");
        println!("fake-gemini-mini  Fake Gemini Mini");
        return;
    }
    if argv.first().map(String::as_str) == Some("--mcp-server") {
        return mcp_server();
    }
    if argv.first().map(String::as_str) == Some("--worker") {
        if let Some(model) = argv.iter().position(|a| a == "--model").and_then(|i| argv.get(i + 1)) {
            println!("Model: {model}");
        }
        if let Some(b) = argv.iter().find_map(|a| a.strip_prefix("--disallowedTools=")) {
            println!("Blocked: {b}");
        }
        let oneshot = argv.iter().any(|a| a == "--oneshot");
        let task = argv.last().cloned().unwrap_or_default();
        std::process::exit(worker(&task, oneshot).await);
    }
    if argv.iter().any(|a| a == "--list-models") {
        // Pi's table of the models it can run.
        println!("provider    model         context  max-out  thinking  images");
        println!("fake        fake-pi-1     200K     32K      yes       yes");
        println!("fake        fake-pi-mini  32.8K    8K       no        no");
        return;
    }
    if argv.windows(2).any(|w| w[0] == "--mode" && w[1] == "json") {
        return pi_turn(&argv).await;
    }
    let args = parse_args();
    if args.all.iter().any(|a| a == "--version") {
        println!("9.9.9 (bosun fake harness)");
        return;
    }
    let sid = args.resume.clone().unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
    emit(json!({ "type": "system", "subtype": "init", "session_id": sid, "model": "fake-1", "tools": [],
        "mcp_servers": [{ "name": "bosun", "status": if args.mcp_url.is_some() { "connected" } else { "missing" } }] }));
    let stdin = std::io::stdin();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        let Ok(v) = serde_json::from_str::<Value>(&line) else { continue };
        if v["type"] == "control_request" && v["request"]["subtype"] == "initialize" {
            // Claude Code's models, with the effort levels each takes.
            emit(
                json!({ "type": "control_response", "response": { "subtype": "success", "request_id": v["request_id"], "response": { "models": [
                { "value": "default", "resolvedModel": "fake-deep", "displayName": "Default", "description": "", "supportsEffort": true, "supportedEffortLevels": ["low", "high"] },
                { "value": "fake-deep", "displayName": "Fake Deep", "description": "Thinks hard", "supportsEffort": true, "supportedEffortLevels": ["low", "medium", "high", "max"] },
                { "value": "fake-quick", "displayName": "Fake Quick", "description": "No thinking", "supportsEffort": false },
            ] } } }),
            );
            continue;
        }
        if v["type"] != "user" {
            continue;
        }
        let content = &v["message"]["content"];
        let prompt = match content {
            Value::String(s) => s.clone(),
            Value::Array(parts) => {
                parts.iter().filter_map(|p| p["text"].as_str()).collect::<Vec<_>>().join("\n")
            }
            _ => String::new(),
        };
        // Only the owner's words script the fake: skip the context Bosun adds before a marker line.
        let (context, prompt) = match prompt.rsplit_once("\n---\n") {
            Some((before, after)) => (before.to_string(), after.to_string()),
            None => (String::new(), prompt),
        };
        turn(&args, &sid, &prompt, &context).await;
    }
}

/// One Pi turn in JSON mode, the way Bosun's extension and Pi would run it.
async fn pi_turn(argv: &[String]) {
    let value = |flag: &str| argv.iter().position(|a| a == flag).and_then(|i| argv.get(i + 1)).cloned();
    let config: Value = std::env::var("BOSUN_PI_CONFIG")
        .ok()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or(Value::Null);
    let mcp_url = config["mcp_url"].as_str().unwrap_or("").to_string();
    let mut prompt = String::new();
    let _ = std::io::Read::read_to_string(&mut std::io::stdin(), &mut prompt);
    let prompt = match prompt.rsplit_once("\n---\n") {
        Some((_, after)) => after.to_string(),
        None => prompt,
    };
    let sid = value("--session-id").unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
    emit(
        json!({ "type": "session", "version": 3, "id": sid, "timestamp": "2026-01-01T00:00:00Z", "cwd": "." }),
    );
    emit(json!({ "type": "agent_start" }));
    let (plain, found) = directives(&prompt);
    let mut parts: Vec<String> = vec![];
    let mut failed: Option<String> = None;
    for (kind, body) in &found {
        let part = match kind.as_str() {
            "say" => Some(body.clone()),
            "args" => Some(argv.join(" ")),
            "env" => Some(std::env::var(body).unwrap_or_else(|_| "(unset)".into())),
            "mcp" => {
                let mut names = vec!["bosun".to_string()];
                for s in config["servers"].as_array().into_iter().flatten() {
                    names.push(s["name"].as_str().unwrap_or("").to_string());
                }
                Some(names.join(" "))
            }
            "do" | "show" => {
                let (tool, args) = split_tool(body);
                emit(
                    json!({ "type": "tool_execution_start", "toolCallId": "t1", "toolName": format!("mcp__bosun__{tool}"), "args": args }),
                );
                let result = mcp_call(&mcp_url, &tool, args).await;
                let text = match &result {
                    Ok(t) | Err(t) => t.clone(),
                };
                (kind == "show" || result.is_err()).then(|| format!("{tool} → {text}"))
            }
            "permission" => {
                let (tool, input) = split_tool(body);
                // The extension's allowlist: reading tools and Bosun's own pass, the rest is asked.
                let builtin = [("bash", "Bash"), ("edit", "Edit"), ("write", "Write")];
                let free = ["read", "grep", "find", "ls"].contains(&tool.as_str())
                    || tool.starts_with("mcp__bosun__");
                let rule = (!free).then(|| {
                    builtin
                        .iter()
                        .find(|(p, _)| *p == tool)
                        .map(|(_, b)| b.to_string())
                        .unwrap_or_else(|| tool.clone())
                });
                let verdict = match rule {
                    None => "allowed".to_string(),
                    Some(rule) => {
                        let asked = mcp_call(
                            &mcp_url,
                            "approval_prompt",
                            json!({ "tool_name": rule, "input": input }),
                        )
                        .await;
                        match asked.ok().and_then(|t| serde_json::from_str::<Value>(&t).ok()) {
                            Some(v) if v["behavior"] == "allow" => "allowed".into(),
                            _ => "denied".into(),
                        }
                    }
                };
                if verdict == "allowed" {
                    emit(
                        json!({ "type": "tool_execution_start", "toolCallId": "t2", "toolName": tool, "args": input }),
                    );
                }
                Some(verdict)
            }
            "api" => {
                let p = &config["provider"];
                let base = p["base_url"].as_str().unwrap_or("");
                let token = p["token"].as_str().unwrap_or("").to_string();
                let body = json!({ "model": p["model"], "max_tokens": 16, "messages": [{ "role": "user", "content": "ping" }] });
                let path =
                    if p["api"] == "anthropic-messages" { "/v1/messages" } else { "/chat/completions" };
                let sent = reqwest::Client::new()
                    .post(format!("{base}{path}"))
                    .bearer_auth(&token)
                    .header("x-api-key", &token)
                    .header("anthropic-version", "2023-06-01")
                    .json(&body)
                    .send()
                    .await;
                Some(match sent {
                    Err(e) => format!("api error: {e}"),
                    Ok(res) => {
                        let status = res.status().as_u16();
                        let v: Value = res.json().await.unwrap_or(Value::Null);
                        let text = v["content"][0]["text"]
                            .as_str()
                            .or(v["choices"][0]["message"]["content"].as_str());
                        format!("api {status}: {}", text.unwrap_or("no text"))
                    }
                })
            }
            "error" => {
                failed = Some(body.clone());
                None
            }
            _ => None,
        };
        if let Some(p) = part {
            parts.push(p);
        }
    }
    let full = if parts.is_empty() { format!("You said: {plain}") } else { parts.join("\n") };
    if failed.is_none() {
        emit(
            json!({ "type": "message_update", "usage": {}, "assistantMessageEvent": { "type": "text_start", "contentIndex": 0 } }),
        );
        emit(
            json!({ "type": "message_update", "usage": {}, "assistantMessageEvent": { "type": "text_delta", "contentIndex": 0, "delta": full } }),
        );
    }
    emit(json!({ "type": "message_end", "message": {
        "role": "assistant", "provider": "fake", "model": "fake-pi-1",
        "stopReason": if failed.is_some() { "error" } else { "stop" },
        "errorMessage": failed,
        "usage": { "input": prompt.len() / 4 + 1, "output": full.len() / 4 + 1, "cacheRead": 0, "cacheWrite": 0, "cost": { "total": 0.0 } } } }));
    emit(json!({ "type": "agent_end" }));
    emit(json!({ "type": "agent_settled", "aborted": false }));
}

/// `agy acp`: one ACP connection on stdin and stdout.
async fn acp_server(argv: &[String]) {
    use tokio::io::AsyncBufReadExt;
    let mut lines = tokio::io::BufReader::new(tokio::io::stdin()).lines();
    let send = |v: Value| emit(v);
    let options = |model: &str, level: &str, mode: &str| {
        json!([
            { "id": "model", "name": "Model", "category": "model", "type": "select", "currentValue": model,
              "options": [{ "value": "fake-gemini", "name": "Fake Gemini" }, { "value": "fake-gemini-mini", "name": "Fake Gemini Mini" }] },
            { "id": "thought_level", "name": "Thinking", "category": "thought_level", "type": "select", "currentValue": level,
              "options": [{ "value": "low", "name": "Low" }, { "value": "high", "name": "High" }, { "value": "extra", "name": "Extra" }] },
            { "id": "mode", "name": "Mode", "category": "mode", "type": "select", "currentValue": mode,
              "options": [{ "value": "default", "name": "Default" }, { "value": "auto", "name": "Auto" }] },
        ])
    };
    let (mut model, mut level, mut mode) =
        ("fake-gemini".to_string(), "low".to_string(), "default".to_string());
    let mut servers: Vec<Value> = vec![];
    let mut system = String::new();
    let mut next_id = 1000u64;
    while let Ok(Some(line)) = lines.next_line().await {
        let Ok(v) = serde_json::from_str::<Value>(&line) else { continue };
        let id = v["id"].clone();
        let p = &v["params"];
        match v["method"].as_str().unwrap_or("") {
            "initialize" => send(json!({ "jsonrpc": "2.0", "id": id, "result": {
                "protocolVersion": 1,
                "agentCapabilities": { "loadSession": true, "sessionCapabilities": { "resume": {} }, "mcpCapabilities": { "http": true },
                    "_meta": { "antigravity": { "systemPrompt": { "append": true }, "turnUsage": true } } },
                "agentInfo": { "name": "Antigravity ACP Server", "version": "9.9.9" },
                "authMethods": [{ "id": "oauth-personal", "name": "Continue with Google" }] } })),
            m @ ("session/new" | "session/resume") => {
                if state_dir().join("agy-signed-out").exists() {
                    send(
                        json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32000, "message": "Authentication required" } }),
                    );
                    continue;
                }
                servers = p["mcpServers"].as_array().cloned().unwrap_or_default();
                system =
                    p["_meta"]["antigravity"]["systemPrompt"]["append"].as_str().unwrap_or("").to_string();
                let sid = if m == "session/new" {
                    uuid::Uuid::new_v4().to_string()
                } else {
                    p["sessionId"].as_str().unwrap_or("").to_string()
                };
                send(
                    json!({ "jsonrpc": "2.0", "id": id, "result": { "sessionId": sid, "configOptions": options(&model, &level, &mode) } }),
                );
            }
            "session/set_config_option" => {
                let value = p["value"].as_str().unwrap_or("").to_string();
                match p["configId"].as_str().unwrap_or("") {
                    "model" => model = value,
                    "thought_level" => level = value,
                    "mode" => mode = value,
                    _ => {}
                }
                send(
                    json!({ "jsonrpc": "2.0", "id": id, "result": { "configOptions": options(&model, &level, &mode) } }),
                );
            }
            "session/prompt" => {
                let sid = p["sessionId"].as_str().unwrap_or("").to_string();
                let prompt: String =
                    p["prompt"].as_array().into_iter().flatten().filter_map(|b| b["text"].as_str()).collect();
                let prompt = match prompt.rsplit_once("\n---\n") {
                    Some((_, after)) => after.to_string(),
                    None => prompt,
                };
                let update = |u: Value| {
                    emit(
                        json!({ "jsonrpc": "2.0", "method": "session/update", "params": { "sessionId": sid, "update": u } }),
                    )
                };
                let bosun = servers
                    .iter()
                    .find(|s| s["name"] == "bosun")
                    .and_then(|s| s["url"].as_str())
                    .unwrap_or("")
                    .to_string();
                let (plain, found) = directives(&prompt);
                let mut parts: Vec<String> = vec![];
                let mut failed: Option<(i64, String)> = None;
                for (kind, body) in &found {
                    let part = match kind.as_str() {
                        "say" => Some(body.clone()),
                        "args" => Some(argv.join(" ")),
                        "mcp" => Some(
                            servers.iter().filter_map(|s| s["name"].as_str()).collect::<Vec<_>>().join(" "),
                        ),
                        "config" => Some(format!("model={model} thinking={level} mode={mode}")),
                        "system" => Some(system.clone()),
                        "do" | "show" => {
                            let (tool, args) = split_tool(body);
                            update(
                                json!({ "sessionUpdate": "tool_call", "toolCallId": "t1", "title": format!("bosun_{tool}"), "kind": "other", "status": "in_progress", "rawInput": args }),
                            );
                            let result = mcp_call(&bosun, &tool, args).await;
                            update(
                                json!({ "sessionUpdate": "tool_call_update", "toolCallId": "t1", "status": "completed" }),
                            );
                            let text = match &result {
                                Ok(t) | Err(t) => t.clone(),
                            };
                            (kind == "show" || result.is_err()).then(|| format!("{tool} → {text}"))
                        }
                        "permission" => {
                            next_id += 1;
                            let call = json!({ "toolCallId": "t2", "title": body, "kind": "execute", "rawInput": { "command": body } });
                            emit(
                                json!({ "jsonrpc": "2.0", "id": next_id, "method": "session/request_permission", "params": {
                                "sessionId": sid, "toolCall": call,
                                "options": [{ "optionId": "allow", "name": "Allow", "kind": "allow_once" }, { "optionId": "deny", "name": "Deny", "kind": "reject_once" }] } }),
                            );
                            // Wait for the client's answer to this request.
                            let mut verdict = "denied".to_string();
                            while let Ok(Some(l)) = lines.next_line().await {
                                let Ok(a) = serde_json::from_str::<Value>(&l) else { continue };
                                if a["id"].as_u64() == Some(next_id) && a.get("method").is_none() {
                                    if a["result"]["outcome"]["optionId"] == "allow" {
                                        verdict = "allowed".into();
                                        update(
                                            json!({ "sessionUpdate": "tool_call", "toolCallId": "t2", "title": body, "kind": "execute", "rawInput": { "command": body } }),
                                        );
                                    }
                                    break;
                                }
                            }
                            Some(verdict)
                        }
                        "limit" => {
                            failed = Some((
                                -32603,
                                "RESOURCE_EXHAUSTED: You have exhausted your capacity on this model.".into(),
                            ));
                            None
                        }
                        "error" => {
                            failed = Some((-32603, body.clone()));
                            None
                        }
                        _ => None,
                    };
                    if let Some(p) = part {
                        parts.push(p);
                    }
                }
                if let Some((code, message)) = failed {
                    send(
                        json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } }),
                    );
                    continue;
                }
                let full = if parts.is_empty() { format!("You said: {plain}") } else { parts.join("\n") };
                update(
                    json!({ "sessionUpdate": "agent_thought_chunk", "content": { "type": "text", "text": "thinking" } }),
                );
                update(
                    json!({ "sessionUpdate": "agent_message_chunk", "content": { "type": "text", "text": full } }),
                );
                update(json!({ "sessionUpdate": "usage_update", "used": 4096, "size": 1000000 }));
                let input = (prompt.len() / 4 + 1) as i64;
                send(json!({ "jsonrpc": "2.0", "id": id, "result": { "stopReason": "end_turn",
                    "usage": { "inputTokens": input + 100, "cachedReadTokens": 100, "outputTokens": (full.len() / 4 + 1) as i64, "thoughtTokens": 3 } } }));
            }
            "session/cancel" => {}
            _ if !id.is_null() => send(
                json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32601, "message": "Method not found" } }),
            ),
            _ => {}
        }
    }
}
