//! The Bosun MCP server: how bots act on Bosun. Each turn gets its own URL (`/mcp/<turn token>`),
//! so a tool call always knows which bot, chat and message it belongs to.
//!
//! This is MCP's Streamable HTTP transport: `initialize`, `tools/list` and `tools/call`. An answer
//! that is ready within a second goes back as plain JSON. One that takes longer (a card the owner
//! has not answered yet) goes back as an event stream that says "still here" every few seconds,
//! because an agent's HTTP client gives up on a silent request after five minutes. Tool names use
//! `_` (agent CLIs don't accept dots): `memory_read`, not `memory.read`.

use std::sync::Arc;

use axum::Json;
use axum::Router;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use bosun_proto::*;
use serde_json::{Value, json};

use crate::turns::TurnCtx;
use crate::{Daemon, lock};

pub fn routes() -> Router<Arc<Daemon>> {
    Router::new().route("/mcp/{token}", post(handle).get(|| async { StatusCode::METHOD_NOT_ALLOWED }))
}

fn tool(name: &str, description: &str, properties: Value, required: &[&str]) -> Value {
    json!({
        "name": name,
        "description": description,
        "inputSchema": { "type": "object", "properties": properties, "required": required },
    })
}

fn s(desc: &str) -> Value {
    json!({ "type": "string", "description": desc })
}

/// Every tool a bot can call.
pub fn tool_defs() -> Vec<Value> {
    let status = json!({ "type": "string", "enum": ["needs_you", "in_progress", "waiting", "done"] });
    vec![
        tool("memory_read", "Read your markdown memory.", json!({}), &[]),
        tool(
            "memory_add",
            "Remember one lasting fact: who the owner is, a choice made, how they like things done. Saved as one \
             dated line. A near-copy of a line already there is refused: change that line with memory_replace.",
            json!({ "fact": s("The fact, in one short line.") }),
            &["fact"],
        ),
        tool(
            "memory_replace",
            "Change one line of your memory: the line that has all of `old`'s words becomes `fact` (dated).",
            json!({ "old": s("Words of the line to change."), "fact": s("The new line.") }),
            &["old", "fact"],
        ),
        tool(
            "memory_forget",
            "Remove the one line of your memory that has all of these words.",
            json!({ "words": s("Words of the line to remove.") }),
            &["words"],
        ),
        tool(
            "memory_write",
            "Rewrite your whole memory file (to reorder or regroup it). Lines you leave out are put back: \
             remove a line with memory_forget. Prefer memory_add, memory_replace and memory_forget.",
            json!({ "text": s("The whole new memory.") }),
            &["text"],
        ),
        tool(
            "chat_search",
            "Search the archive of cleared chats you were in, for the exact words said. Returns snippets \
             with the date and who said them.",
            json!({ "query": s("Words to look for."), "limit": { "type": "number", "description": "At most this many (default 8)." } }),
            &["query"],
        ),
        tool(
            "item_add",
            "Add an item the owner can see in your panel (a piece of work or something you need from them).",
            json!({ "title": s("Short title."), "body": s("Optional detail."), "status": status }),
            &["title"],
        ),
        tool(
            "item_set",
            "Change an item's status, title or body.",
            json!({ "item": s("Item id or exact title."), "status": status, "title": s("New title."), "body": s("New body.") }),
            &["item"],
        ),
        tool(
            "item_comment",
            "Add a short note to an item.",
            json!({ "item": s("Item id or exact title."), "text": s("The note.") }),
            &["item", "text"],
        ),
        tool("item_list", "List your items.", json!({}), &[]),
        tool(
            "card_ask",
            "Ask the owner a question with option buttons. Does not block: end your turn after asking; the answer arrives as a new message.",
            json!({ "question": s("The question."), "options": { "type": "array", "items": { "type": "string" }, "description": "2 to 4 short options." } }),
            &["question", "options"],
        ),
        tool(
            "card_approve",
            "Ask the owner to approve something you want to do. Does not block: end your turn; the verdict arrives as a new message.",
            json!({ "action": s("One line: what you want to do."), "details": s("Exactly what will happen or be sent.") }),
            &["action"],
        ),
        tool(
            "chat_block",
            "Post a rich block in the chat. `block` is an object with a `type`: \
             table {title?, columns[], rows[][]}, chart {title?, kind: line|bar, labels[], series[{name, values[]}]}, \
             diff {files[{path, added, removed}]}, pr {title, url, branch, number, state, checks[{name, status}]}, \
             image {url, alt} (url: https, a file path in your folder, or http on localhost; \
             the picture is copied into the chat), text {text}.",
            json!({ "block": { "type": "object", "description": "The block." } }),
            &["block"],
        ),
        tool(
            "routine_create",
            "Create a routine: a prompt you will get whenever one of its triggers fires. Triggers are objects with a `type`: \
             cron {expr} (five fields, owner's timezone), at {at} (ms since 1970), deadline {at}, webhook {secret: \"\"}, \
             github {repo: \"owner/name\", events: [pr_opened|pr_merged|ci_passed|ci_failed|issue_opened]}, \
             watch {command or file, every_secs}. Filters are keywords: an event must contain one to start you.",
            json!({ "name": s("Short name."), "prompt": s("What to do when it fires."),
                "triggers": { "type": "array", "items": { "type": "object" } },
                "filters": { "type": "array", "items": { "type": "string" } },
                "in_chat": { "type": "boolean", "description": "Post results in the chat (default) or only in the run history." },
                "remember_items": { "type": "boolean", "description": "Never fire twice for the same event." } }),
            &["name", "prompt", "triggers"],
        ),
        tool("routine_list", "List your routines with their triggers and next run.", json!({}), &[]),
        tool(
            "usage_record",
            "Tell the owner about something you used that costs money outside your own model calls (an API you called, \
             a paid service). It shows on the Usage page and counts toward budgets.",
            json!({ "provider": s("Who charges for it, e.g. elevenlabs."), "what": s("What was used, e.g. speech synthesis."),
                "quantity": { "type": "number", "description": "How much." }, "unit": s("In what unit, e.g. characters."),
                "cost_usd": { "type": "number", "description": "What it cost in US dollars, if you know." } }),
            &["provider", "what"],
        ),
        tool(
            "worker_start",
            "Start a worker: a coding agent in its own git worktree and branch of your project. Does not block: \
             you get a report as a new message when it finishes.",
            json!({ "name": s("Short name; becomes the branch bosun/<name>."), "task": s("The whole brief: the goal, the files and functions involved, what you already found, and how to check the result. The worker starts knowing nothing."),
                "harness": s("claude or codex. Defaults to yours."),
                "mode": { "type": "string", "enum": ["interactive", "oneshot"], "description": "interactive (default) stays open for follow-ups; oneshot runs the task and exits." },
                "repo": s("Another repo folder. Only if the owner allowed it.") }),
            &["name", "task"],
        ),
        tool(
            "worker_send",
            "Type a message to a running worker. Use it for follow-ups to its task: it keeps its context and worktree.",
            json!({ "worker": s("Worker name or id."), "text": s("What to tell it.") }),
            &["worker", "text"],
        ),
        tool(
            "worker_read",
            "Read the last lines on a worker's terminal.",
            json!({ "worker": s("Worker name or id."), "lines": { "type": "integer", "description": "How many lines (default 40)." } }),
            &["worker"],
        ),
        tool(
            "worker_stop",
            "Stop a worker. With remove=true also delete its worktree (the branch stays unless merged).",
            json!({ "worker": s("Worker name or id."), "remove": { "type": "boolean" } }),
            &["worker"],
        ),
        tool("worker_list", "List your workers with their status.", json!({}), &[]),
        tool(
            "computer_exec",
            "Run a shell command in your computer (Linux, with curl, git, jq and python3). Your files stay between runs. The shell is apart from your screen and browser: it cannot open windows or see the browser's files. Files the browser downloads arrive with browser_downloads.",
            json!({ "command": s("The command."), "timeout_secs": { "type": "integer", "description": "Default 60, at most 600." } }),
            &["command"],
        ),
        tool(
            "browser_open",
            "Open a URL in the browser on your computer's screen. Returns the page's title and text. Your owner can watch the screen live.",
            json!({ "url": s("Full URL.") }),
            &["url"],
        ),
        tool("browser_read", "Read the page your browser is on: URL, title and text.", json!({}), &[]),
        tool(
            "browser_click",
            "Click something on the page: a CSS selector, or the exact text of a link or button.",
            json!({ "target": s("CSS selector or visible text.") }),
            &["target"],
        ),
        tool(
            "browser_type",
            "Type into a field on the page.",
            json!({ "selector": s("CSS selector of the field."), "text": s("What to type.") }),
            &["selector", "text"],
        ),
        tool("browser_screenshot", "Post a screenshot of your browser in the chat.", json!({}), &[]),
        tool(
            "browser_downloads",
            "Move the files your browser has downloaded into `downloads/` in your shell's folder, so your commands can use them.",
            json!({}),
            &[],
        ),
        tool(
            "sim_list",
            "List the iOS simulators and Android emulators on the owner's Mac, with their ids and whether each is booted. The owner watches them live in Bosun's Devices view.",
            json!({}),
            &[],
        ),
        tool(
            "sim_boot",
            "Boot a simulator or emulator (it stays on, without a window; the owner sees it in Bosun).",
            json!({ "device": s("Device id or name from sim_list.") }),
            &["device"],
        ),
        tool(
            "sim_shutdown",
            "Shut a simulator or emulator down when you are done with it.",
            json!({ "device": s("Device id or name.") }),
            &["device"],
        ),
        tool(
            "sim_screenshot",
            "Look at a booted device's screen: you get a picture. Use it for how things look; sim_inspect says what is on screen and where.",
            json!({ "device": s("Device id or name. Leave out when one device is booted.") }),
            &[],
        ),
        tool(
            "sim_inspect",
            "What is on a booted device's screen now, as text: every element with a ref (@e1, @e2…), its role, label and value, and where it is (0..1). Tap one with sim_act {\"type\":\"tap\",\"ref\":\"@e3\"}. Refs last until the next sim_inspect. Cheaper and more exact than a screenshot.",
            json!({ "device": s("Device id or name. Leave out when one device is booted.") }),
            &[],
        ),
        tool(
            "sim_act",
            "Use a booted device, in order. Tap an element by its ref from sim_inspect, or at coordinates 0..1 from the top left of the screen (x across, y down). iOS taps and typing need the helper set up in Settings, Tools.",
            json!({ "device": s("Device id or name. Leave out when one device is booted."),
                "actions": { "type": "array", "description": "Up to 20 actions: {\"type\":\"tap\",\"ref\":\"@e3\"}, {\"type\":\"tap\",\"x\":0.5,\"y\":0.5}, {\"type\":\"open\",\"url\":\"myapp://path\"} (a URL or deep link), {\"type\":\"swipe\",\"x\":0.5,\"y\":0.8,\"x2\":0.5,\"y2\":0.2} (to scroll down the page, swipe up), {\"type\":\"type\",\"text\":\"...\"}, {\"type\":\"button\",\"name\":\"home|back|lock|enter|delete|volume_up|volume_down\"} (back is Android only), {\"type\":\"wait\",\"ms\":500}.", "items": { "type": "object" } } }),
            &["actions"],
        ),
        tool(
            "sim_install",
            "Install an app on a booted device: the .app folder of a simulator build (xcodebuild -sdk iphonesimulator) or an .apk. Then open it with sim_launch.",
            json!({ "device": s("Device id or name. Leave out when one device is booted."), "path": s("Absolute path to the .app or .apk.") }),
            &["path"],
        ),
        tool(
            "sim_launch",
            "Open an installed app on a booted device by its bundle id (iOS) or package name (Android).",
            json!({ "device": s("Device id or name. Leave out when one device is booted."), "app": s("Bundle id or package name.") }),
            &["app"],
        ),
        tool(
            "computer_observe",
            "Look at your computer's whole screen (1280x800): you get a picture. Use it when page text is not enough, such as dialogs, pop-ups, canvases or other programs.",
            json!({}),
            &[],
        ),
        tool(
            "computer_act",
            "Use the mouse and keyboard on your computer's screen, in order. Coordinates are pixels from the top left of the 1280x800 screen. Prefer browser_click and browser_type for web pages; look with computer_observe before and after.",
            json!({ "actions": { "type": "array", "description": "Up to 20 actions: {\"type\":\"click\",\"x\":0,\"y\":0,\"button\":\"left|right|middle\",\"double\":false}, {\"type\":\"move\",\"x\":0,\"y\":0}, {\"type\":\"scroll\",\"x\":0,\"y\":0,\"amount\":3} (positive is down), {\"type\":\"type\",\"text\":\"...\"}, {\"type\":\"key\",\"keys\":\"ctrl+l\"}, {\"type\":\"wait\",\"ms\":500}.", "items": { "type": "object" } } }),
            &["actions"],
        ),
        tool(
            "request_takeover",
            "Ask your owner to take over your screen for something only a person can do: a CAPTCHA, a passkey, a password you may not see, a judgement call. They get a card, take control of your screen, and answer when done. While they hold it you can neither act on the screen nor look at it.",
            json!({ "reason": s("One line: what you need them to do on the screen.") }),
            &["reason"],
        ),
        tool(
            "browser_use_cookies",
            "Load a vault entry's cookies into your browser (after `vault_request` was approved), so sites see the owner as signed in.",
            json!({ "vault": s("Entry name.") }),
            &["vault"],
        ),
        tool(
            "browser_fill_login",
            "Fill a vault login into the sign-in form your browser is on (after `vault_request` was approved). Works only on the login's site. If the same page has a one-time code field and the login has a code secret, the code is filled too.",
            json!({ "vault": s("Entry name.") }),
            &["vault"],
        ),
        tool(
            "browser_fill_code",
            "Fill the sign-in code (2FA) a site asks for after the password, on the login's site (after `vault_request` was approved). Bosun makes the code from the login's code secret, or, for a code sent by text or email, asks the owner for it with a card and waits. You never see the code.",
            json!({ "vault": s("Entry name of the login.") }),
            &["vault"],
        ),
        tool(
            "vault_list",
            "List the vault's entries: names, kinds and the sites they are for. Never the values.",
            json!({}),
            &[],
        ),
        tool(
            "vault_request",
            "Ask the owner to let you use a vault entry (a login, API key or cookies). You never get the value: \
             once approved, `http_request` adds it for you on the entry's site only.",
            json!({ "entry": s("Entry name."), "reason": s("One line: what you need it for.") }),
            &["entry"],
        ),
        tool(
            "http_request",
            "Make an HTTP request with a vault entry's value added by Bosun (as a header or cookies). \
             Works only after `vault_request` was approved and only on the entry's site. Redirects are not followed.",
            json!({ "url": s("Full URL."), "vault": s("Entry name."), "method": s("GET (default), POST, ..."),
                "headers": { "type": "object", "description": "Extra headers." }, "body": s("Request body.") }),
            &["url", "vault"],
        ),
        tool(
            "bot_message",
            "Ask another agent something. Its answer comes back as this tool's result. Use it for a question, not for giving work away.",
            json!({ "to": s("The agent's name."), "message": s("What to ask, with everything it needs to answer.") }),
            &["to", "message"],
        ),
        tool(
            "hand_off",
            "Give a task to another agent. It gets an item for it and starts at once. Does not block; you do not get its result.",
            json!({ "to": s("The agent's name."), "task": s("The task, in full."), "item": s("One of your items to pass on (id or exact title). Leave out to make a new one.") }),
            &["to", "task"],
        ),
        tool(
            "group_memory_read",
            "Read the memory your group shares.",
            json!({ "group": s("Group name. Only needed if you are in several and not answering in one.") }),
            &[],
        ),
        tool(
            "group_memory_add",
            "Add one dated fact to the memory your group shares. A near-copy of a line already there is refused.",
            json!({ "fact": s("The fact, in one short line."), "group": s("Group name. Only needed if you are in several and not answering in one.") }),
            &["fact"],
        ),
        tool(
            "group_memory_replace",
            "Change one line of the group memory: the line that has all of `old`'s words becomes `fact`.",
            json!({ "old": s("Words of the line to change."), "fact": s("The new line."), "group": s("Group name, if you are in several.") }),
            &["old", "fact"],
        ),
        tool(
            "group_memory_forget",
            "Remove the one line of the group memory that has all of these words.",
            json!({ "words": s("Words of the line to remove."), "group": s("Group name, if you are in several.") }),
            &["words"],
        ),
        tool(
            "group_memory_write",
            "Rewrite the whole group memory. Lines you leave out are put back: remove one with group_memory_forget.",
            json!({ "text": s("The whole new group memory."), "group": s("Group name. Only needed if you are in several and not answering in one.") }),
            &["text"],
        ),
        tool(
            "approval_prompt",
            "Permission prompt for agent tools. Called by the agent runtime, not by you.",
            json!({ "tool_name": s("Tool asking for permission."), "input": { "type": "object" }, "tool_use_id": s("Id of the call.") }),
            &["tool_name", "input"],
        ),
    ]
}

/// How long an answer may take and still go back as plain JSON.
const PLAIN_WITHIN: std::time::Duration = std::time::Duration::from_secs(1);

async fn handle(
    State(d): State<Arc<Daemon>>,
    Path(token): Path<String>,
    axum::extract::ConnectInfo(peer): axum::extract::ConnectInfo<std::net::SocketAddr>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Response {
    if !d.caller_ok(&token, peer).await {
        return (StatusCode::UNAUTHORIZED, "unknown or finished turn").into_response();
    }
    let ctx = lock(&d.turns.mcp).get(&token).cloned();
    let Some(ctx) = ctx else {
        return (StatusCode::UNAUTHORIZED, "unknown or finished turn").into_response();
    };
    let Some(id) = body.get("id").cloned().filter(|v| !v.is_null()) else {
        // Notifications need no answer.
        return StatusCode::ACCEPTED.into_response();
    };
    let streams = d.config.mcp_keepalive_ms > 0
        && headers
            .get(header::ACCEPT)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|a| a.contains("text/event-stream"));
    let keepalive = std::time::Duration::from_millis(d.config.mcp_keepalive_ms);
    let mut work = Box::pin(answer(d, ctx, body, id));
    if !streams {
        return Json(work.await).into_response();
    }
    tokio::select! {
        v = &mut work => Json(v).into_response(),
        _ = tokio::time::sleep(PLAIN_WITHIN) => {
            // Still running, most often a card waiting for the owner. Dropping this stream (the
            // agent hung up) drops the work with it, which closes a card it was waiting on.
            let stream = futures_util::stream::once(async move {
                Ok::<_, std::convert::Infallible>(Event::default().event("message").data(work.await.to_string()))
            });
            Sse::new(stream).keep_alive(KeepAlive::new().interval(keepalive)).into_response()
        }
    }
}

/// One request's answer, as the whole JSON-RPC message.
async fn answer(d: Arc<Daemon>, ctx: TurnCtx, body: Value, id: Value) -> Value {
    let result = match body["method"].as_str().unwrap_or("") {
        "initialize" => {
            let version = body["params"]["protocolVersion"].as_str().unwrap_or("2025-06-18");
            Ok(json!({
                "protocolVersion": version,
                "capabilities": { "tools": { "listChanged": false } },
                "serverInfo": { "name": "bosun", "version": crate::VERSION },
            }))
        }
        "ping" => Ok(json!({})),
        "tools/list" if ctx.no_tools => Ok(json!({ "tools": [] })),
        "tools/list" => {
            // The tools that manage Bosun itself are shown to the main bot only (and refused to
            // every other bot when called).
            let mut tools = tool_defs();
            if d.db.bot(&ctx.bot_id).is_ok_and(|b| b.kind == BotKind::Main) {
                tools.extend(crate::manage::tool_defs());
            }
            // A project bot's browser is the pane in the owner's app, and it has the project's
            // run commands.
            if d.has_pane(&ctx.bot_id) {
                let own = crate::pane::tool_defs();
                // The rest of the computer's browser tools would act on another browser than
                // the one on screen.
                tools.retain(|t| {
                    !own.iter().any(|o| o["name"] == t["name"])
                        && !matches!(
                            t["name"].as_str(),
                            Some(
                                "browser_downloads"
                                    | "browser_use_cookies"
                                    | "browser_fill_login"
                                    | "browser_fill_code"
                            )
                        )
                });
                tools.extend(own);
            }
            // Bosun's own tool groups the owner switched off for this bot.
            if let Ok(bot) = d.db.bot(&ctx.bot_id) {
                tools.retain(|t| {
                    t["name"]
                        .as_str()
                        .and_then(crate::library::builtin_of)
                        .is_none_or(|g| crate::library::has_builtin(&bot, g))
                });
            }
            Ok(json!({ "tools": tools }))
        }
        "tools/call" => {
            let name = body["params"]["name"].as_str().unwrap_or("").to_string();
            let args = body["params"].get("arguments").cloned().unwrap_or_else(|| json!({}));
            let off = crate::library::builtin_of(&name)
                .filter(|g| d.db.bot(&ctx.bot_id).is_ok_and(|b| !crate::library::has_builtin(&b, g)));
            if let Some(g) = off {
                let text = format!(
                    "The owner switched off this agent's {g} tools (Settings, Tools). Tell them if you need them."
                );
                Ok(json!({ "content": [{ "type": "text", "text": text }], "isError": true }))
            } else if name == "browser_screenshot" && d.has_pane(&ctx.bot_id) {
                // The pane's picture goes to the chat and to the bot.
                Ok(match d.pane_browser_screenshot(&ctx).await {
                    Ok((text, png)) => {
                        use base64::Engine;
                        let data = base64::engine::general_purpose::STANDARD.encode(png);
                        json!({ "content": [
                            { "type": "text", "text": text },
                            { "type": "image", "data": data, "mimeType": "image/png" },
                        ], "isError": false })
                    }
                    Err(e) => {
                        json!({ "content": [{ "type": "text", "text": d.redact(&e) }], "isError": true })
                    }
                })
            } else if name == "sim_screenshot" {
                let shot = async {
                    let dev = d.sim_find(opt(&args, "device")).await?;
                    d.sim_used_by(&ctx.bot_id, &dev.id);
                    Ok::<_, String>((dev.name.clone(), d.sim_screenshot(&dev.id).await?))
                };
                Ok(match shot.await {
                    Ok((device, png)) => {
                        use base64::Engine;
                        let data = base64::engine::general_purpose::STANDARD.encode(png);
                        json!({ "content": [
                            { "type": "text", "text": format!("{device} right now.") },
                            { "type": "image", "data": data, "mimeType": "image/png" },
                        ], "isError": false })
                    }
                    Err(e) => json!({ "content": [{ "type": "text", "text": e }], "isError": true }),
                })
            } else if name == "computer_observe" {
                // The one tool that answers with a picture.
                Ok(match d.computer_observe(&ctx.bot_id).await {
                    Ok(png) => {
                        use base64::Engine;
                        let data = base64::engine::general_purpose::STANDARD.encode(png);
                        json!({ "content": [
                            { "type": "text", "text": "Your screen right now (1280x800)." },
                            { "type": "image", "data": data, "mimeType": "image/png" },
                        ], "isError": false })
                    }
                    Err(e) => {
                        json!({ "content": [{ "type": "text", "text": d.redact(&e) }], "isError": true })
                    }
                })
            } else {
                let (text, is_error) = match call_tool(&d, &ctx, &name, args).await {
                    Ok(t) => (t, false),
                    Err(t) => (t, true),
                };
                let text = d.redact(&text);
                Ok(json!({ "content": [{ "type": "text", "text": text }], "isError": is_error }))
            }
        }
        other => Err(json!({ "code": -32601, "message": format!("unknown method {other}") })),
    };
    match result {
        Ok(r) => json!({ "jsonrpc": "2.0", "id": id, "result": r }),
        Err(e) => json!({ "jsonrpc": "2.0", "id": id, "error": e }),
    }
}

fn arg<'a>(args: &'a Value, key: &str) -> Result<&'a str, String> {
    args.get(key).and_then(Value::as_str).filter(|s| !s.is_empty()).ok_or_else(|| format!("missing `{key}`"))
}

fn opt<'a>(args: &'a Value, key: &str) -> Option<&'a str> {
    args.get(key).and_then(Value::as_str)
}

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

/// Find one of the bot's items by id or exact title.
fn find_item(d: &Daemon, bot_id: &str, key: &str) -> Result<Item, String> {
    let items = d.db.items(Some(bot_id)).map_err(err)?;
    items
        .into_iter()
        .find(|i| i.id == key || i.title.eq_ignore_ascii_case(key))
        .ok_or_else(|| format!("no item called {key:?}"))
}

/// Run a tool for the bot behind `ctx`. `Err` is a message the agent sees as a tool error.
pub async fn call_tool(d: &Arc<Daemon>, ctx: &TurnCtx, name: &str, args: Value) -> Result<String, String> {
    if ctx.no_tools {
        if name == "approval_prompt" {
            return Ok(json!({ "behavior": "deny", "message": "This run has no tools." }).to_string());
        }
        return Err("This run has no tools.".into());
    }
    let me = || d.db.bot(&ctx.bot_id).map(|b| crate::memory::Owner::Bot(Box::new(b))).map_err(err);
    let group =
        |args: &Value| d.group_for(ctx, opt(args, "group")).map(|g| crate::memory::Owner::Group(g.id));
    match name {
        name if crate::manage::is_manage_tool(name) => d.manage_tool(ctx, name, &args).await,
        "computer_exec" => {
            let secs = args.get("timeout_secs").and_then(Value::as_u64).unwrap_or(60);
            d.computer_exec(&ctx.bot_id, arg(&args, "command")?, secs).await
        }
        name if crate::pane::is_run_tool(name) => d.run_tool(ctx, name, &args).await,
        // A project bot's browser is the pane: the tools for a computer's browser are not its.
        "browser_downloads" | "browser_use_cookies" | "browser_fill_login" | "browser_fill_code"
            if d.has_pane(&ctx.bot_id) =>
        {
            Err(format!("unknown tool {name}"))
        }
        "browser_open" if d.has_pane(&ctx.bot_id) => d.pane_browser_open(ctx, arg(&args, "url")?).await,
        "browser_read" if d.has_pane(&ctx.bot_id) => d.pane_browser_read(ctx).await,
        "browser_click" if d.has_pane(&ctx.bot_id) => d.pane_browser_click(ctx, arg(&args, "target")?).await,
        "browser_type" if d.has_pane(&ctx.bot_id) => {
            d.pane_browser_type(ctx, arg(&args, "selector")?, arg(&args, "text")?).await
        }
        "browser_close" => d.pane_browser_close(ctx),
        "browser_open" => d.browser_open(&ctx.bot_id, arg(&args, "url")?).await,
        "browser_read" => d.browser_read(&ctx.bot_id).await,
        "browser_click" => d.browser_click(&ctx.bot_id, arg(&args, "target")?).await,
        "browser_type" => d.browser_type(&ctx.bot_id, arg(&args, "selector")?, arg(&args, "text")?).await,
        "browser_screenshot" => d.browser_screenshot(ctx).await,
        "browser_downloads" => d.browser_downloads(&ctx.bot_id).await,
        "sim_list" => {
            let st = d.sim_status().await;
            let mut out = String::new();
            for p in [&st.ios, &st.android] {
                let label = if p.platform == "ios" { "iOS simulators" } else { "Android emulators" };
                if p.state == "absent" {
                    out.push_str(&format!("{label}: not on this computer. {}\n", p.reason));
                    continue;
                }
                if p.state == "unavailable" || (p.state == "setup" && p.devices.is_empty()) {
                    out.push_str(&format!(
                        "{label}: not available. {} The owner can set it up in Settings, Tools.\n",
                        p.reason
                    ));
                    continue;
                }
                out.push_str(&format!(
                    "{label}:{}\n",
                    if p.state == "setup" {
                        " (view only until the owner sets up the helper in Settings, Tools)"
                    } else {
                        ""
                    }
                ));
                for dv in &p.devices {
                    out.push_str(&format!("- {} ({}), {}, id {}\n", dv.name, dv.os, dv.state, dv.id));
                }
            }
            Ok(out)
        }
        "sim_boot" => {
            let dev = d.sim_find(Some(arg(&args, "device")?)).await?;
            d.sim_boot(&dev.id).await?;
            d.sim_used_by(&ctx.bot_id, &dev.id);
            Ok(format!("{} is booted.", dev.name))
        }
        "sim_shutdown" => {
            let dev = d.sim_find(Some(arg(&args, "device")?)).await?;
            d.sim_shutdown(&dev.id).await?;
            Ok(format!("{} is shut down.", dev.name))
        }
        "sim_install" => {
            let dev = d.sim_find(opt(&args, "device")).await?;
            d.sim_install(&dev.id, arg(&args, "path")?).await?;
            d.sim_used_by(&ctx.bot_id, &dev.id);
            Ok(format!("Installed on {}.", dev.name))
        }
        "sim_launch" => {
            let dev = d.sim_find(opt(&args, "device")).await?;
            d.sim_launch(&dev.id, arg(&args, "app")?).await?;
            d.sim_used_by(&ctx.bot_id, &dev.id);
            Ok(format!("Opened {} on {}.", arg(&args, "app")?, dev.name))
        }
        "sim_inspect" => {
            let dev = d.sim_find(opt(&args, "device")).await?;
            let nodes = d.sim_inspect(&dev.id).await?;
            d.sim_used_by(&ctx.bot_id, &dev.id);
            if nodes.is_empty() {
                return Ok(format!(
                    "{}: nothing on screen has a label yet (still loading?). Look with sim_screenshot.",
                    dev.name
                ));
            }
            Ok(format!("{} ({} elements):\n{}", dev.name, nodes.len(), crate::simulators::node_lines(&nodes)))
        }
        "sim_act" => {
            let dev = d.sim_find(opt(&args, "device")).await?;
            d.sim_used_by(&ctx.bot_id, &dev.id);
            let actions = args.get("actions").and_then(Value::as_array).ok_or("missing `actions`")?;
            if actions.len() > 20 {
                return Err("at most 20 actions at once".into());
            }
            let num =
                |a: &Value, k: &str| a.get(k).and_then(Value::as_f64).ok_or_else(|| format!("missing `{k}`"));
            for (i, a) in actions.iter().enumerate() {
                let done = match a["type"].as_str().unwrap_or_default() {
                    "tap" => match a["ref"].as_str() {
                        Some(r) => d.sim_tap_ref(&dev.id, r).await,
                        None => d.sim_tap(&dev.id, num(a, "x")?, num(a, "y")?).await,
                    },
                    "open" => d.sim_open(&dev.id, a["url"].as_str().unwrap_or_default()).await,
                    "swipe" => {
                        d.sim_swipe(&dev.id, (num(a, "x")?, num(a, "y")?), (num(a, "x2")?, num(a, "y2")?))
                            .await
                    }
                    "type" => d.sim_type(&dev.id, a["text"].as_str().unwrap_or_default()).await,
                    "button" => d.sim_button(&dev.id, a["name"].as_str().unwrap_or_default()).await,
                    "wait" => {
                        let ms = a["ms"].as_u64().unwrap_or(500).min(10_000);
                        tokio::time::sleep(std::time::Duration::from_millis(ms)).await;
                        Ok(())
                    }
                    other => Err(format!("unknown action {other:?}")),
                };
                done.map_err(|e| format!("action {} failed: {e}", i + 1))?;
            }
            Ok(format!("Done on {}. Look with sim_inspect (or sim_screenshot).", dev.name))
        }
        "computer_act" => d.computer_act(&ctx.bot_id, args.get("actions").unwrap_or(&Value::Null)).await,
        "request_takeover" => {
            let reason = arg(&args, "reason")?.to_string();
            // Make sure there is a screen to take over before asking.
            d.computer_up(&ctx.bot_id).await?;
            let question = format!("I need you on my computer's screen: {reason}");
            let options = vec!["Done".to_string(), "I can't do that".to_string()];
            let payload = json!({ "question": question, "options": options, "takeover": true });
            d.post_card(ctx, "decision", payload, |id, _| Block::Decision {
                card_id: id.into(),
                question,
                options,
                answer: None,
            })
            .map_err(err)?;
            Ok("Asked. Your owner will take control of your screen and answer when done; the answer arrives as a new message. Do not touch the screen until then. End your turn.".into())
        }
        "browser_use_cookies" => d.browser_use_cookies(&ctx.bot_id, arg(&args, "vault")?).await,
        "browser_fill_login" => d.browser_fill_login(&ctx.bot_id, arg(&args, "vault")?).await,
        "browser_fill_code" => d.browser_fill_code(ctx, arg(&args, "vault")?).await,
        "vault_list" => {
            let mut entries = d.vault_list().map_err(err)?;
            entries.retain(|e| d.vault_open_to(&ctx.bot_id, e));
            if entries.is_empty() {
                return Ok("The vault is empty.".into());
            }
            Ok(entries
                .iter()
                .map(|e| {
                    let user = e.username.as_deref().map(|u| format!(", user {u}")).unwrap_or_default();
                    format!("- {} ({}{user}) for {}", e.name, e.kind, e.origin)
                })
                .collect::<Vec<_>>()
                .join("\n"))
        }
        "vault_request" => {
            d.vault_request(ctx, arg(&args, "entry")?, opt(&args, "reason").unwrap_or("")).await
        }
        "http_request" => d.vault_http(ctx, &args).await,
        "usage_record" => d.usage_record_tool(ctx, &args),
        "bot_message" => {
            let answer = d.bot_message(ctx, arg(&args, "to")?, arg(&args, "message")?).await;
            // Another bot's words are now in this turn. From here on it is no longer only the
            // owner speaking: what the main bot changes next asks first.
            for c in lock(&d.turns.mcp).values_mut().filter(|c| c.message_id == ctx.message_id) {
                c.from_owner = false;
            }
            answer
        }
        "hand_off" => d.hand_off(ctx, arg(&args, "to")?, arg(&args, "task")?, opt(&args, "item")),
        "group_memory_read" => {
            let group = d.group_for(ctx, opt(&args, "group"))?;
            let text = d.group_memory_read(&group.id).map_err(err)?;
            Ok(if text.trim().is_empty() { "(empty)".into() } else { text })
        }
        "group_memory_write" => d.memory_put_whole(&group(&args)?, arg(&args, "text")?),
        "group_memory_add" => d.memory_add(&group(&args)?, arg(&args, "fact")?, None),
        "group_memory_replace" => {
            d.memory_replace(&group(&args)?, arg(&args, "old")?, arg(&args, "fact")?, None)
        }
        "group_memory_forget" => d.memory_forget(&group(&args)?, arg(&args, "words")?),
        "memory_read" => d.memory_read(&ctx.bot_id).map_err(err),
        "memory_write" => d.memory_put_whole(&me()?, arg(&args, "text")?),
        "memory_add" => d.memory_add(&me()?, arg(&args, "fact")?, d.provenance(ctx).as_deref()),
        "memory_replace" => {
            d.memory_replace(&me()?, arg(&args, "old")?, arg(&args, "fact")?, d.provenance(ctx).as_deref())
        }
        "memory_forget" => d.memory_forget(&me()?, arg(&args, "words")?),
        "chat_search" => {
            let limit = args.get("limit").and_then(Value::as_i64).unwrap_or(8).clamp(1, 30);
            d.chat_search(&ctx.bot_id, arg(&args, "query")?, limit)
        }
        "item_add" => {
            let status = match args.get("status") {
                Some(v) if !v.is_null() => serde_json::from_value(v.clone()).map_err(err)?,
                _ => ItemStatus::InProgress,
            };
            let item = d
                .add_item(&ctx.bot_id, arg(&args, "title")?, opt(&args, "body").unwrap_or(""), status)
                .map_err(err)?;
            Ok(format!("Added item {} ({}).", item.title, item.id))
        }
        "item_set" => {
            let item = find_item(d, &ctx.bot_id, arg(&args, "item")?)?;
            let status = match args.get("status") {
                Some(v) if !v.is_null() => Some(serde_json::from_value(v.clone()).map_err(err)?),
                _ => None,
            };
            let item = d
                .set_item(
                    &item.id,
                    status,
                    opt(&args, "title").map(str::to_string),
                    opt(&args, "body").map(str::to_string),
                )
                .map_err(err)?;
            Ok(format!("Item {} updated.", item.title))
        }
        "item_comment" => {
            let item = find_item(d, &ctx.bot_id, arg(&args, "item")?)?;
            d.comment_item(&item.id, arg(&args, "text")?).map_err(err)?;
            Ok("Note added.".into())
        }
        "item_list" => {
            let items = d.db.items(Some(&ctx.bot_id)).map_err(err)?;
            if items.is_empty() {
                return Ok("No items.".into());
            }
            Ok(items
                .iter()
                .map(|i| {
                    format!(
                        "- [{}] {} ({})",
                        serde_json::to_value(&i.status)
                            .ok()
                            .and_then(|v| v.as_str().map(str::to_string))
                            .unwrap_or_default(),
                        i.title,
                        i.id
                    )
                })
                .collect::<Vec<_>>()
                .join("\n"))
        }
        "card_ask" => {
            let question = arg(&args, "question")?.to_string();
            let options: Vec<String> =
                serde_json::from_value(args.get("options").cloned().unwrap_or(Value::Null))
                    .map_err(|_| "`options` must be a list of strings".to_string())?;
            if options.len() < 2 {
                return Err("give at least two options".into());
            }
            let payload = json!({ "question": question, "options": options });
            d.post_card(ctx, "decision", payload, |id, _| Block::Decision {
                card_id: id.into(),
                question,
                options,
                answer: None,
            })
            .map_err(err)?;
            Ok("Asked. The owner's answer will arrive as a new message. End your turn unless you have other work.".into())
        }
        "card_approve" => {
            let action = arg(&args, "action")?.to_string();
            let details = opt(&args, "details").unwrap_or("").to_string();
            let payload = json!({ "intent": action });
            d.post_card(ctx, "approve", payload, |id, expires_at| Block::Approval {
                card_id: id.into(),
                tool: String::new(),
                intent: action,
                preview: details,
                decision: None,
                expires_at,
            })
            .map_err(err)?;
            Ok("Approval requested. The verdict will arrive as a new message. End your turn unless you have other work.".into())
        }
        "chat_block" => {
            let block: Block = serde_json::from_value(args.get("block").cloned().unwrap_or(Value::Null))
                .map_err(|e| format!("not a valid block: {e}"))?;
            // Only the kinds an agent shows work with. Cards, and the notes Bosun itself posts
            // (signed out, over budget, cleared), are never an agent's to draw: a made-up one
            // would read as Bosun's word.
            if !matches!(
                block,
                Block::Text { .. }
                    | Block::Table { .. }
                    | Block::Chart { .. }
                    | Block::Diff { .. }
                    | Block::Pr { .. }
                    | Block::Image { .. }
            ) {
                return Err("chat_block takes a table, chart, diff, pr, image or text. \
                            Use card_ask or card_approve for cards."
                    .into());
            }
            let block = d.settle_image(&ctx.bot_id, block).await?;
            d.push_block(&ctx.chat_id, &ctx.message_id, block).map_err(err)?;
            Ok("Posted.".into())
        }
        "approval_prompt" => {
            let tool = arg(&args, "tool_name")?;
            let input = args.get("input").cloned().unwrap_or_else(|| json!({}));
            let (allowed, reason) = d.ask_permission(ctx, tool, &input).await.map_err(err)?;
            Ok(if allowed {
                json!({ "behavior": "allow", "updatedInput": input }).to_string()
            } else {
                json!({ "behavior": "deny", "message": reason }).to_string()
            })
        }
        "routine_create" => {
            let mut p = args.clone();
            p["bot_id"] = json!(ctx.bot_id);
            // A routine's own approval mode is the owner's to set, never the bot's.
            if let Some(o) = p.as_object_mut() {
                o.remove("approval_mode");
            }
            let p: bosun_proto::RoutineCreate =
                serde_json::from_value(p).map_err(|e| format!("not a valid routine: {e}"))?;
            let is_main = d.db.bot(&ctx.bot_id).is_ok_and(|b| b.kind == BotKind::Main);
            for t in &p.triggers {
                match t {
                    // The main bot's routines start from the clock or from GitHub only: a watch
                    // runs a command on this computer, a webhook lets anyone with its address in.
                    bosun_proto::Trigger::Watch { .. } | bosun_proto::Trigger::Webhook { .. } if is_main => {
                        return Err("your routines can use cron, at, deadline and github triggers only; \
                                    the owner adds any other kind in your Settings tab"
                            .into());
                    }
                    // A watch runs a command (or reads a file) on the owner's computer itself,
                    // outside any agent and any wall: the owner sees exactly what, whatever the
                    // agent's approval mode.
                    bosun_proto::Trigger::Watch { command, file, every_secs } => {
                        let what = match (command.as_deref().filter(|c| !c.is_empty()), file.as_deref()) {
                            (Some(c), _) => format!("Run on this computer every {every_secs} s:\n{c}"),
                            (None, f) => format!("Read every {every_secs} s: {}", f.unwrap_or("")),
                        };
                        let name = d.db.bot(&ctx.bot_id).map(|b| b.name).map_err(err)?;
                        let intent = format!("{name} wants a routine that watches this computer");
                        let (ok, why) = d.ask_card(ctx, intent, what).await.map_err(err)?;
                        if !ok {
                            return Err(format!("The watch was not added. {why}"));
                        }
                    }
                    _ => {}
                }
            }
            let r = d.create_routine(p).map_err(err)?;
            let has_hook = r.triggers.iter().any(|t| matches!(t, bosun_proto::Trigger::Webhook { .. }));
            let hook = if has_hook {
                format!(
                    " Webhook: POST http://127.0.0.1:{}/hooks/{} (the owner can see the signing secret).",
                    d.port(),
                    r.id
                )
            } else {
                String::new()
            };
            Ok(format!("Created routine {} ({}).{hook}", r.name, r.id))
        }
        "routine_list" => {
            let all = d.db.routines(Some(&ctx.bot_id)).map_err(err)?;
            if all.is_empty() {
                return Ok("No routines.".into());
            }
            let line = |r: &bosun_proto::Routine| {
                let kinds: Vec<String> = r
                    .triggers
                    .iter()
                    .map(|t| {
                        serde_json::to_value(t)
                            .ok()
                            .and_then(|v| v["type"].as_str().map(str::to_string))
                            .unwrap_or_default()
                    })
                    .collect();
                format!(
                    "{} [{}] {}{}",
                    r.name,
                    kinds.join(", "),
                    if r.active { "" } else { "(paused) " },
                    r.next_run_at.map(|t| format!("next at {t}")).unwrap_or_default()
                )
            };
            Ok(all.iter().map(line).collect::<Vec<_>>().join("\n"))
        }
        "worker_start" => {
            let w = d
                .start_worker(
                    ctx,
                    crate::workers::StartWorker {
                        name: arg(&args, "name")?.to_string(),
                        task: arg(&args, "task")?.to_string(),
                        harness: opt(&args, "harness").map(str::to_string),
                        mode: opt(&args, "mode").map(str::to_string),
                        repo: opt(&args, "repo").map(str::to_string),
                    },
                )
                .await
                .map_err(err)?;
            Ok(format!(
                "Started worker {} ({}) on branch {}. You will get a report when it finishes.",
                w.name, w.id, w.branch
            ))
        }
        "worker_send" => {
            let w = d.find_worker(&ctx.bot_id, arg(&args, "worker")?).map_err(err)?;
            d.send_to_worker(&w.w.id, arg(&args, "text")?).await.map_err(err)?;
            Ok("Sent.".into())
        }
        "worker_read" => {
            let w = d.find_worker(&ctx.bot_id, arg(&args, "worker")?).map_err(err)?;
            let lines = args.get("lines").and_then(Value::as_u64).unwrap_or(40) as usize;
            let text = d.read_worker(&w.w.id, lines).map_err(err)?;
            Ok(format!("[{}] {}\n{}", w.w.status, w.w.branch, text))
        }
        "worker_stop" => {
            let w = d.find_worker(&ctx.bot_id, arg(&args, "worker")?).map_err(err)?;
            if args.get("remove").and_then(Value::as_bool) == Some(true) {
                d.remove_worker(&w.w.id).await.map_err(err)?;
                Ok("Stopped and removed.".into())
            } else {
                d.stop_worker(&w.w.id).map_err(err)?;
                Ok("Stopped.".into())
            }
        }
        "worker_list" => {
            let all = d.list_workers(Some(&ctx.bot_id)).map_err(err)?;
            if all.is_empty() {
                return Ok("No workers.".into());
            }
            Ok(all
                .iter()
                .map(|w| format!("{} [{}] {} {}", w.name, w.status, w.branch, w.status_line))
                .collect::<Vec<_>>()
                .join("\n"))
        }
        other => Err(format!("unknown tool {other}")),
    }
}
