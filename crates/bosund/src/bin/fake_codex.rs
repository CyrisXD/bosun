//! A stand-in for `codex app-server` in tests: the same JSON-RPC lines over stdin and stdout, no
//! model and no network. The turn's text scripts it:
//!   [[approve:COMMAND]]  ask to run a command outside the sandbox, then say what happened
//!   [[patch:FILE]]       ask to change a file it may not, then say what happened
//!   [[old-approve:CMD]]  the same question in the protocol's older form
//!   [[ask:SOMETHING]]    a server request Bosun does not answer
//!   [[fail:MESSAGE]]     the turn fails
//!   [[args]]             reply with the arguments and CODEX_HOME it was started with
//!   [[system]]           reply with the first line of the developer instructions
//!   [[reviewer]]         reply with the thread's approvalsReviewer ("user" when none is set)
//!   [[config]]           reply with `$CODEX_HOME/config.toml` and whether it got a token for the API proxy
//! Anything else is answered with "pong: <text>".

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

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) != Some("app-server") {
        eprintln!("fake codex: only `app-server` is played here");
        std::process::exit(2);
    }
    let stdin = std::io::stdin();
    let mut lines = stdin.lock().lines().map_while(Result::ok);
    let (mut system, mut resumed, mut asked) = (String::new(), false, 9000u64);
    let mut reviewer = String::from("user");
    let thread = "thr_fake_1";
    while let Some(line) = lines.next() {
        let Ok(v) = serde_json::from_str::<Value>(&line) else { continue };
        let (id, p) = (v["id"].clone(), &v["params"]);
        match v["method"].as_str().unwrap_or("") {
            "initialize" => send(json!({ "id": id, "result": {
                "userAgent": "fake-codex", "codexHome": "/nowhere", "platformFamily": "unix", "platformOs": "macos",
            } })),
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
                    let answer = ask(
                        &mut lines,
                        asked,
                        "item/tool/requestUserInput",
                        with(json!({ "questions": [what] })),
                    );
                    reply.push_str(&format!(
                        "unanswered: {}",
                        answer["error"]["message"].as_str().unwrap_or("?")
                    ));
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
