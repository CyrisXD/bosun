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
//! Anything else is answered with "pong: <text>". `login` and `logout` play the sign-in.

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

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Some(cmd @ ("login" | "logout")) = args.first().map(String::as_str) {
        std::process::exit(fake_login(cmd));
    }
    if args.first().map(String::as_str) == Some("--version") {
        println!("codex-cli 0.99.0");
        return;
    }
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
            "model/list" => send(json!({ "id": id, "result": { "data": [
                { "id": "fake-codex-big", "model": "fake-codex-big", "displayName": "Fake Big", "description": "", "hidden": false, "isDefault": true,
                  "defaultReasoningEffort": "medium", "inputModalities": ["text", "image"],
                  "supportedReasoningEfforts": [
                    { "reasoningEffort": "low", "description": "" }, { "reasoningEffort": "medium", "description": "" }, { "reasoningEffort": "xhigh", "description": "" } ] },
                { "id": "fake-codex-hidden", "model": "fake-codex-hidden", "displayName": "", "description": "", "hidden": true, "isDefault": false,
                  "defaultReasoningEffort": "low", "supportedReasoningEfforts": [] },
            ], "nextCursor": null } })),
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
