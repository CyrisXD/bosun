//! A stand-in for `codex app-server` in tests: the same JSON-RPC lines over stdin and stdout, no
//! model and no network. The turn's text scripts it:
//!   [[approve:COMMAND]]  ask to run a command outside the sandbox, then say what happened
//!   [[patch:FILE]]       ask to change a file it may not, then say what happened
//!   [[old-approve:CMD]]  the same question in the protocol's older form
//!   [[ask:QUESTION|A|B]] ask the owner a question with options, then say what was picked
//!   [[access:FOLDER]]    ask for the network and to write under a folder, then say what was granted
//!   [[form:MESSAGE]]     an MCP server's form, which Bosun declines
//!   [[unknown:X]]        a server request Bosun does not answer
//!   [[skills]]           reply with the extra skills folders it was given
//!   [[input]]            reply with the kinds of the turn's input items
//!   [[fail:MESSAGE]]     the turn fails
//!   [[args]]             reply with the arguments and CODEX_HOME it was started with
//!   [[system]]           reply with the first line of the developer instructions
//!   [[reviewer]]         reply with the thread's approvalsReviewer ("user" when none is set)
//!   [[config]]           reply with `$CODEX_HOME/config.toml` and whether it got a token for the API proxy
//! Anything else is answered with "pong: <text>". `login` and `logout` play the sign-in.
//!
//! Started any other way it plays a worker: `codex [flags] TASK` in a terminal, or `codex exec
//! [flags] TASK` for one shot. Like Codex it stops at its "update?" and "trust this folder?"
//! screens unless its settings say otherwise, and runs the hooks of its `hooks` setting only
//! when they are trusted (`hooks.state`, with the hashes `hooks/list` gives) or
//! `--dangerously-bypass-hook-trust` is there. The task scripts it:
//!   [[permission:CMD]]   ask to run a command (the PermissionRequest hook), then say the answer
//!   [[patch:FILE]]       the same for a patch
//!   [[moved]]            a tool ran (the PostToolUse hook)
//!   [[log:IN,CACHED,OUT]] write the session log Codex keeps, with these token counts
//!   [[sleep:MS]]         wait
//! The end of a turn runs the Stop hook with what it said. In a terminal each line typed after
//! that is a new prompt.

use std::io::{BufRead, Write};

use serde_json::{Value, json};

fn send(v: Value) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{v}");
    let _ = out.flush();
}

fn note(method: &str, params: Value) {
    send(json!({ "method": method, "params": params }));
}

/// The directive `[[name:arg]]` in the text, if it is there.
fn directive(text: &str, name: &str) -> Option<String> {
    let start = text.find(&format!("[[{name}:"))? + name.len() + 3;
    let end = text[start..].find("]]")? + start;
    Some(text[start..end].to_string())
}

/// Ask the client something and wait for its answer.
fn ask(lines: &mut impl Iterator<Item = String>, id: u64, method: &str, params: Value) -> Value {
    send(json!({ "id": id, "method": method, "params": params }));
    for line in lines {
        let Ok(v) = serde_json::from_str::<Value>(&line) else { continue };
        if v["id"].as_u64() == Some(id) && v.get("method").is_none() {
            return v;
        }
    }
    Value::Null
}

/// `codex login | logout`, played in `$CODEX_HOME`. Login prints the page, then waits for the
/// "browser" (a test) to drop `.fake-approve` in the folder, or `FAKE_SIGNIN_WAIT_MS` to pass,
/// and writes an `auth.json` whose ID token names who the approve file says (email, then plan).
/// Logout notes the folder in `<home>/accounts/.fake-logouts`.
fn fake_login(cmd: &str) -> i32 {
    use base64::Engine;
    let Some(dir) = std::env::var_os("CODEX_HOME").map(std::path::PathBuf::from) else { return 2 };
    if cmd == "logout" {
        let _ = std::fs::remove_file(dir.join("auth.json"));
        if let Some(log) = dir.parent().and_then(|d| d.parent()).map(|a| a.join(".fake-logouts"))
            && let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(log)
        {
            let _ = writeln!(f, "{}", dir.display());
        }
        return 0;
    }
    println!("Starting local login server on http://localhost:1455.");
    println!(
        "If your browser did not open, navigate to this URL to authenticate:\n\nhttps://auth.codex.test/oauth/authorize?fake=1\n"
    );
    let wait = std::env::var("FAKE_SIGNIN_WAIT_MS").ok().and_then(|v| v.parse::<u128>().ok());
    let start = std::time::Instant::now();
    while !dir.join(".fake-approve").exists() && wait.is_none_or(|w| start.elapsed().as_millis() < w) {
        if start.elapsed().as_secs() > 60 {
            return 1;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    let said = std::fs::read_to_string(dir.join(".fake-approve")).unwrap_or_default();
    let mut said = said.lines().map(str::trim);
    let email = said.next().filter(|e| !e.is_empty()).unwrap_or("second@example.com").to_string();
    let plan = said.next().unwrap_or("pro").to_string();
    let b = base64::engine::general_purpose::URL_SAFE_NO_PAD;
    let claims = json!({ "email": email, "https://api.openai.com/auth": { "chatgpt_plan_type": plan } });
    let token = format!("{}.{}.fake-signature", b.encode("{\"alg\":\"none\"}"), b.encode(claims.to_string()));
    let auth = json!({ "OPENAI_API_KEY": null, "tokens": { "id_token": token, "access_token": "fake-access", "refresh_token": "fake-refresh" } });
    let _ = std::fs::write(dir.join("auth.json"), auth.to_string());
    println!("Successfully logged in");
    0
}

/// The hooks of a `-c hooks={…}` argument, as (event, key, hash, command): the key and hash are
/// the ones `hooks/list` reports and `hooks.state` must repeat for a hook to run.
fn hooks_of(args: &[String]) -> (Vec<(String, String, String, String)>, toml::Table) {
    let Some(table) =
        args.iter().find(|a| a.starts_with("hooks=")).and_then(|a| a.parse::<toml::Table>().ok())
    else {
        return (vec![], toml::Table::new());
    };
    let hooks = table["hooks"].as_table().cloned().unwrap_or_default();
    let mut all = vec![];
    for (event, groups) in &hooks {
        if event == "state" {
            continue;
        }
        let snake = event.chars().fold(String::new(), |mut out, c| {
            if c.is_ascii_uppercase() && !out.is_empty() {
                out.push('_');
            }
            out.push(c.to_ascii_lowercase());
            out
        });
        let command = groups[0]["hooks"][0]["command"].as_str().unwrap_or("").to_string();
        let key = format!("/<session-flags>/config.toml:{snake}:0:0");
        all.push((event.clone(), key, format!("sha256:fake-{snake}-{}", command.len()), command));
    }
    (all, hooks)
}

/// Run the hook of an event the way Codex does: its command in a shell, the event on stdin,
/// its output the answer. Nothing runs (and `None` comes back) for a hook that is not trusted.
fn run_hook(args: &[String], event: &str, mut body: Value) -> Option<String> {
    let (all, hooks) = hooks_of(args);
    let (_, key, hash, command) = all.into_iter().find(|h| h.0 == event)?;
    let trusted = hooks
        .get("state")
        .and_then(|s| s.get(&key))
        .and_then(|s| s.get("trusted_hash"))
        .and_then(|h| h.as_str())
        == Some(hash.as_str());
    if !trusted && !args.iter().any(|a| a == "--dangerously-bypass-hook-trust") {
        return None;
    }
    body["hook_event_name"] = json!(event);
    body["session_id"] = json!("fake-session-1");
    body["cwd"] = json!(std::env::current_dir().unwrap_or_default());
    let mut child = std::process::Command::new("sh")
        .args(["-c", &command])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .ok()?;
    let _ = child.stdin.take()?.write_all(body.to_string().as_bytes());
    let out = child.wait_with_output().ok()?;
    Some(String::from_utf8_lossy(&out.stdout).to_string())
}

/// `[[name]]` and `[[name:arg]]` in a task, in order, and the task without them.
fn script(task: &str) -> (String, Vec<(String, String)>) {
    let (mut clean, mut found, mut rest) = (String::new(), vec![], task);
    while let Some(start) = rest.find("[[") {
        let Some(end) = rest[start..].find("]]") else { break };
        clean.push_str(&rest[..start]);
        let inner = &rest[start + 2..start + end];
        let (name, arg) = inner.split_once(':').unwrap_or((inner, ""));
        found.push((name.to_string(), arg.to_string()));
        rest = &rest[start + end + 2..];
    }
    clean.push_str(rest);
    (clean.split_whitespace().collect::<Vec<_>>().join(" "), found)
}

/// One turn of a worker: what the task scripts, then the Stop hook with what it said.
fn worker_turn(args: &[String], task: &str) {
    let (clean, found) = script(task);
    run_hook(args, "UserPromptSubmit", json!({ "prompt": clean }));
    println!("Working on: {clean}");
    for (kind, arg) in &found {
        match kind.as_str() {
            "permission" | "patch" => {
                let (tool, input) = if kind == "patch" {
                    (
                        "apply_patch",
                        json!({ "command": format!("*** Begin Patch\n*** Update File: {arg}\n*** End Patch") }),
                    )
                } else {
                    ("Bash", json!({ "command": arg, "description": "May I run this outside the sandbox?" }))
                };
                let said =
                    run_hook(args, "PermissionRequest", json!({ "tool_name": tool, "tool_input": input }));
                let v: Value =
                    said.as_deref().and_then(|t| serde_json::from_str(t).ok()).unwrap_or(Value::Null);
                let decision = &v["hookSpecificOutput"]["decision"];
                match decision["behavior"].as_str() {
                    Some("allow") => println!("allowed: {arg}"),
                    Some("deny") => {
                        println!("denied: {arg} ({})", decision["message"].as_str().unwrap_or(""))
                    }
                    _ => println!("asked in the terminal: {arg}"),
                }
            }
            "moved" => {
                run_hook(args, "PostToolUse", json!({ "tool_name": "Bash" }));
            }
            "log" => {
                let n: Vec<i64> = arg.split(',').filter_map(|x| x.trim().parse().ok()).collect();
                let home = std::env::var("CODEX_HOME").unwrap_or_default();
                let day = std::path::Path::new(&home).join("sessions/2099/01/01");
                let _ = std::fs::create_dir_all(&day);
                let lines = [
                    json!({ "type": "session_meta", "payload": { "id": "fake-session-1", "cwd": std::env::current_dir().unwrap_or_default() } }),
                    json!({ "type": "turn_context", "payload": { "model": "fake-codex-big" } }),
                    json!({ "type": "event_msg", "payload": { "type": "token_count", "info": { "total_token_usage": {
                        "input_tokens": n.first().copied().unwrap_or(0), "cached_input_tokens": n.get(1).copied().unwrap_or(0),
                        "cache_write_input_tokens": 0, "output_tokens": n.get(2).copied().unwrap_or(0) } } } }),
                ];
                let text: Vec<String> = lines.iter().map(Value::to_string).collect();
                let _ = std::fs::write(
                    day.join("rollout-2099-01-01T00-00-00-fake-session-1.jsonl"),
                    text.join("\n"),
                );
            }
            "sleep" => std::thread::sleep(std::time::Duration::from_millis(arg.parse().unwrap_or(100))),
            _ => {}
        }
    }
    println!("Did: {clean}");
    run_hook(
        args,
        "Stop",
        json!({ "stop_hook_active": false, "last_assistant_message": format!("Did: {clean}") }),
    );
}

/// `codex [flags] TASK` or `codex exec [flags] TASK`.
fn worker(args: &[String]) -> i32 {
    if let Some(bad) = args.iter().find(|a| *a == "--full-auto") {
        eprintln!("error: unexpected argument '{bad}' found");
        return 2;
    }
    let oneshot = args.first().is_some_and(|a| a == "exec");
    let set = |text: &str| args.iter().any(|a| a.contains(text));
    let wait = || loop {
        std::thread::sleep(std::time::Duration::from_secs(3600));
    };
    if !oneshot {
        if !set("check_for_update_on_startup=false") {
            println!("Update available! Press enter to continue");
            wait();
        }
        let here = std::env::current_dir().unwrap_or_default();
        let trusted = args
            .iter()
            .filter(|a| a.starts_with("projects="))
            .filter_map(|a| a.parse::<toml::Table>().ok())
            .any(|t| {
                t["projects"]
                    .get(here.to_string_lossy().as_ref())
                    .is_some_and(|p| p["trust_level"].as_str() == Some("trusted"))
            });
        if !trusted {
            println!("Do you trust the contents of this directory?");
            wait();
        }
    }
    println!("args: {}", args[..args.len().saturating_sub(1)].join(" "));
    let Some(task) = args.last() else { return 2 };
    worker_turn(args, task);
    if oneshot {
        return 0;
    }
    // A terminal: what is typed next is the next prompt.
    for line in std::io::stdin().lock().lines().map_while(Result::ok) {
        if !line.trim().is_empty() {
            worker_turn(args, &line);
        }
    }
    0
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Some(cmd @ ("login" | "logout")) = args.first().map(String::as_str) {
        std::process::exit(fake_login(cmd));
    }
    if args.first().map(String::as_str) == Some("--version") {
        println!("codex-cli 0.199.0");
        return;
    }
    if args.first().map(String::as_str) != Some("app-server") {
        std::process::exit(worker(&args));
    }
    let stdin = std::io::stdin();
    let mut lines = stdin.lock().lines().map_while(Result::ok);
    let (mut system, mut resumed, mut asked) = (String::new(), false, 9000u64);
    let mut skill_roots: Vec<String> = vec![];
    let mut reviewer = String::from("user");
    let thread = "thr_fake_1";
    while let Some(line) = lines.next() {
        let Ok(v) = serde_json::from_str::<Value>(&line) else { continue };
        let (id, p) = (v["id"].clone(), &v["params"]);
        match v["method"].as_str().unwrap_or("") {
            "initialize" => send(json!({ "id": id, "result": {
                "userAgent": "fake-codex", "codexHome": "/nowhere", "platformFamily": "unix", "platformOs": "macos",
            } })),
            "model/list" => send(json!({ "id": id, "result": { "data": [
                { "id": "fake-codex-big", "model": "fake-codex-big", "displayName": "Fake Big", "description": "", "hidden": false, "isDefault": true,
                  "defaultReasoningEffort": "medium", "inputModalities": ["text", "image"],
                  "supportedReasoningEfforts": [
                    { "reasoningEffort": "low", "description": "" }, { "reasoningEffort": "medium", "description": "" }, { "reasoningEffort": "xhigh", "description": "" } ] },
                { "id": "fake-codex-hidden", "model": "fake-codex-hidden", "displayName": "", "description": "", "hidden": true, "isDefault": false,
                  "defaultReasoningEffort": "low", "supportedReasoningEfforts": [] },
            ], "nextCursor": null } })),
            "hooks/list" => {
                let hooks: Vec<Value> = hooks_of(&args)
                    .0
                    .iter()
                    .map(|(_, key, hash, command)| {
                        json!({ "key": key, "currentHash": hash, "command": command,
                        "source": "sessionFlags", "trustStatus": "untrusted" })
                    })
                    .collect();
                send(
                    json!({ "id": id, "result": { "data": [{ "cwd": p["cwds"][0], "hooks": hooks, "warnings": [], "errors": [] }] } }),
                );
            }
            "skills/extraRoots/set" => {
                skill_roots = p["extraRoots"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect();
                send(json!({ "id": id, "result": {} }));
            }
            "thread/start" => {
                reviewer = p["approvalsReviewer"].as_str().unwrap_or("user").to_string();
                system = p["developerInstructions"].as_str().unwrap_or("").to_string();
                send(json!({ "id": id, "result": { "thread": { "id": thread }, "model": "fake" } }));
            }
            "thread/resume" => {
                resumed = true;
                reviewer = p["approvalsReviewer"].as_str().unwrap_or("user").to_string();
                send(json!({ "id": id, "result": { "thread": { "id": p["threadId"] }, "model": "fake" } }));
            }
            "turn/start" => {
                let text = p["input"][0]["text"].as_str().unwrap_or("").to_string();
                let turn = "turn_1";
                send(
                    json!({ "id": id, "result": { "turn": { "id": turn, "status": "inProgress", "items": [], "error": null } } }),
                );
                note("turn/started", json!({ "threadId": thread, "turn": { "id": turn } }));
                let base =
                    json!({ "threadId": thread, "turnId": turn, "itemId": "item_1", "startedAtMs": 0 });
                let with = |extra: Value| {
                    let mut all = base.clone();
                    for (k, v) in extra.as_object().into_iter().flatten() {
                        all[k] = v.clone();
                    }
                    all
                };
                let mut reply = String::new();
                if let Some(message) = directive(&text, "fail") {
                    note(
                        "error",
                        json!({ "willRetry": false, "threadId": thread, "turnId": turn, "error": { "message": message } }),
                    );
                    note(
                        "turn/completed",
                        json!({ "threadId": thread, "turn": { "id": turn, "status": "failed", "error": null } }),
                    );
                    continue;
                }
                if let Some(command) = directive(&text, "approve") {
                    asked += 1;
                    let cwd = std::env::current_dir().unwrap_or_default();
                    let answer = ask(
                        &mut lines,
                        asked,
                        "item/commandExecution/requestApproval",
                        with(
                            json!({ "kind": "command", "command": command, "cwd": cwd, "reason": "needs the network" }),
                        ),
                    );
                    if matches!(answer["result"]["decision"].as_str(), Some("accept" | "acceptForSession")) {
                        note(
                            "item/completed",
                            with(
                                json!({ "item": { "type": "commandExecution", "id": "item_1", "command": command, "status": "completed" } }),
                            ),
                        );
                        reply.push_str(&format!("ran: {command}"));
                    } else {
                        reply.push_str(&format!("declined: {command}"));
                    }
                }
                if let Some(file) = directive(&text, "patch") {
                    asked += 1;
                    let answer = ask(
                        &mut lines,
                        asked,
                        "item/fileChange/requestApproval",
                        with(
                            json!({ "reason": format!("{file} is outside the project"), "grantRoot": null }),
                        ),
                    );
                    if answer["result"]["decision"] == "accept" {
                        note(
                            "item/completed",
                            with(
                                json!({ "item": { "type": "fileChange", "id": "item_1", "changes": [{ "path": file }], "status": "completed" } }),
                            ),
                        );
                        reply.push_str(&format!("patched: {file}"));
                    } else {
                        reply.push_str(&format!("patch declined: {file}"));
                    }
                }
                if let Some(command) = directive(&text, "old-approve") {
                    asked += 1;
                    let words: Vec<&str> = command.split(' ').collect();
                    let answer = ask(
                        &mut lines,
                        asked,
                        "execCommandApproval",
                        json!({ "conversationId": thread, "callId": "call_1", "approvalId": null, "command": words, "cwd": "/", "reason": null, "parsedCmd": [] }),
                    );
                    reply.push_str(if answer["result"]["decision"] == "approved" {
                        "old ran"
                    } else {
                        "old declined"
                    });
                }
                if let Some(what) = directive(&text, "ask") {
                    asked += 1;
                    let mut parts = what.split('|');
                    let question = parts.next().unwrap_or("");
                    let options: Vec<Value> =
                        parts.map(|o| json!({ "label": o, "description": format!("About {o}.") })).collect();
                    let answer = ask(
                        &mut lines,
                        asked,
                        "item/tool/requestUserInput",
                        with(json!({ "isBlocking": true, "autoResolutionMs": null, "questions": [
                            { "id": "q1", "header": "Pick", "question": question, "isOther": false, "isSecret": false, "options": options },
                        ] })),
                    );
                    reply.push_str(&match answer["result"]["answers"]["q1"]["answers"][0].as_str() {
                        Some(picked) => format!("answered: {picked}"),
                        None => "unanswered".to_string(),
                    });
                }
                if let Some(folder) = directive(&text, "access") {
                    asked += 1;
                    let answer = ask(
                        &mut lines,
                        asked,
                        "item/permissions/requestApproval",
                        with(
                            json!({ "environmentId": null, "cwd": "/", "reason": "to install", "permissions": {
                            "network": { "enabled": true }, "fileSystem": { "read": null, "write": [folder] } } }),
                        ),
                    );
                    let got = &answer["result"]["permissions"];
                    reply.push_str(&format!(
                        "granted: network {} write {} scope {}",
                        got["network"]["enabled"] == true,
                        got["fileSystem"]["write"][0].as_str().unwrap_or("none"),
                        answer["result"]["scope"].as_str().unwrap_or("?"),
                    ));
                }
                if let Some(message) = directive(&text, "form") {
                    asked += 1;
                    let answer = ask(
                        &mut lines,
                        asked,
                        "mcpServer/elicitation/request",
                        json!({ "threadId": thread, "turnId": turn, "serverName": "x", "mode": "form", "_meta": null,
                            "message": message, "requestedSchema": { "type": "object", "properties": {} } }),
                    );
                    reply.push_str(&format!("form: {}", answer["result"]["action"].as_str().unwrap_or("?")));
                }
                if let Some(what) = directive(&text, "unknown") {
                    asked += 1;
                    let answer = ask(&mut lines, asked, "item/tool/call", with(json!({ "tool": what })));
                    reply.push_str(&format!(
                        "unanswered: {}",
                        answer["error"]["message"].as_str().unwrap_or("?")
                    ));
                }
                if text.contains("[[skills]]") {
                    reply.push_str(&format!("skills: {}", skill_roots.join(" ")));
                }
                if text.contains("[[input]]") {
                    let kinds: Vec<String> = p["input"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .map(|i| match i["type"].as_str().unwrap_or("?") {
                            "skill" => format!(
                                "skill {} {}",
                                i["name"].as_str().unwrap_or(""),
                                i["path"].as_str().unwrap_or("")
                            ),
                            other => other.to_string(),
                        })
                        .collect();
                    reply.push_str(&format!("input: {}", kinds.join(", ")));
                }
                if text.contains("[[args]]") {
                    reply.push_str(&format!(
                        "args: {} | home: {}",
                        args.join(" "),
                        std::env::var("CODEX_HOME").unwrap_or_default()
                    ));
                }
                if text.contains("[[config]]") {
                    let home = std::env::var("CODEX_HOME").unwrap_or_default();
                    let config = std::fs::read_to_string(std::path::Path::new(&home).join("config.toml"));
                    reply.push_str(&format!(
                        "token: {}\n{}",
                        if std::env::var("BOSUN_API_TOKEN").is_ok_and(|t| t.starts_with("turn_")) {
                            "set"
                        } else {
                            "unset"
                        },
                        config.unwrap_or_else(|_| "(no config.toml)".into())
                    ));
                }
                if text.contains("[[reviewer]]") {
                    reply.push_str(&format!("reviewer: {reviewer}"));
                }
                if text.contains("[[system]]") {
                    reply.push_str(&format!("system: {}", system.lines().next().unwrap_or("")));
                }
                if reply.is_empty() {
                    reply = format!("pong: {text}");
                }
                if resumed {
                    reply.push_str(" (resumed)");
                }
                // The reply streams in two parts, then arrives whole.
                let half = reply.char_indices().nth(reply.chars().count() / 2).map(|(i, _)| i).unwrap_or(0);
                for part in [&reply[..half], &reply[half..]] {
                    note(
                        "item/agentMessage/delta",
                        json!({ "threadId": thread, "turnId": turn, "itemId": "msg_1", "delta": part }),
                    );
                }
                note(
                    "item/completed",
                    json!({ "threadId": thread, "turnId": turn, "item": { "type": "agentMessage", "id": "msg_1", "text": reply } }),
                );
                note(
                    "thread/tokenUsage/updated",
                    json!({ "threadId": thread, "turnId": turn, "tokenUsage": {
                    "last": { "totalTokens": 15, "inputTokens": 12, "cachedInputTokens": 0, "outputTokens": 3 },
                    "total": { "totalTokens": 15, "inputTokens": 12, "cachedInputTokens": 0, "outputTokens": 3 },
                } }),
                );
                note(
                    "turn/completed",
                    json!({ "threadId": thread, "turn": { "id": turn, "status": "completed", "items": [], "error": null } }),
                );
            }
            _ => {}
        }
    }
}
