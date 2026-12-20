//! The main bot: one bot per host that looks after Bosun itself for the owner. It has tools no
//! other bot has: list everything, and add, change and remove projects, bots and groups.
//!
//! The rules are kept here, in the daemon, not in the bot's prompt:
//! - Only the main bot has these tools, and only in its own chat with the owner.
//! - Making and changing bots and groups runs at once in a turn the owner's own message started
//!   (or their answer to a card asked in such a turn). A turn anything else started (a routine)
//!   asks with a card first.
//! - Removing anything, and adding a project, always asks with a card that says exactly what
//!   happens. So does changing what a bot does (its instructions, agent, model, a new routine)
//!   when that bot does not ask before it acts. Nothing remembers a yes.
//! - A routine it gives a bot starts from the clock or from GitHub only: never from a command
//!   that runs on this computer, never from a webhook.
//! - No other bot can message it or hand it work, and it cannot be in a group.
//! - What is asked for is resolved to ids before the card is shown, and the card runs exactly
//!   that: a rename in between cannot point it at something else.
//! - What widens what a bot may do, or spends, always asks with a card: an approval mode, an
//!   account, an "always allow" (or clearing a rule), an MCP server, a budget. So does deleting a
//!   library item or a routine. Skills, memory and a routine's prompt steer a bot like its
//!   instructions do. Skills and MCP servers go into the library first (an equal one is reused),
//!   then to the bot, and each one given leaves a line in its chat with Undo.
//! - It cannot touch vault access or a project's scripts, and it cannot change or delete itself.
//!   More tools are in `manage_fleet.rs`.

use std::sync::Arc;

use bosun_proto::*;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::Daemon;
use crate::db::Card;
use crate::turns::{TurnCtx, TurnSpec};

#[path = "manage_fleet.rs"]
mod fleet;

/// The bot colours the apps offer (`BOT_COLORS` in `packages/ui`), by name.
pub const PALETTE: [(&str, &str); 8] = [
    ("cyan", "#44e3ff"),
    ("teal", "#2fd9c4"),
    ("blue", "#3d8bff"),
    ("violet", "#9a6bff"),
    ("lavender", "#c58cff"),
    ("pink", "#ff7ab6"),
    ("indigo", "#6f74ff"),
    ("coral", "#ff7a6e"),
];

/// A colour as `#rrggbb` in lower case, from `#rgb` or `#rrggbb` in any case. None for anything else,
/// so a colour can only ever be a plain hex value where the apps paint it.
pub fn hex_colour(raw: &str) -> Option<String> {
    let digits = raw.trim().strip_prefix('#')?;
    if !digits.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let full: String = match digits.len() {
        3 => digits.chars().flat_map(|c| [c, c]).collect(),
        6 => digits.to_string(),
        _ => return None,
    };
    Some(format!("#{}", full.to_ascii_lowercase()))
}

/// Longest instructions the main bot may give a bot.
const MAX_INSTRUCTIONS: usize = 20_000;
/// Longest name it may give anything. A name is one line.
const MAX_NAME: usize = 60;

/// One change, with every target already resolved to its id.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Op {
    ProjectAdd {
        path: String,
        name: Option<String>,
        init_git: bool,
    },
    ProjectUpdate {
        id: String,
        name: Option<String>,
        colour: Option<String>,
        default_branch: Option<String>,
    },
    ProjectRemove {
        id: String,
    },
    BotCreate {
        name: String,
        kind: BotKind,
        instructions: Option<String>,
        template: Option<String>,
        harness: Option<String>,
        model: Option<String>,
        /// Where the model runs: "" the sign-in, a local server's kind or a source's id.
        #[serde(default)]
        source: Option<String>,
        colour: Option<String>,
        /// How it is walled in: "" (host), "sandboxed" or "vm".
        #[serde(default)]
        isolation: Option<String>,
    },
    BotUpdate {
        id: String,
        name: Option<String>,
        instructions: Option<String>,
        colour: Option<String>,
        harness: Option<String>,
        model: Option<String>,
        /// Where the model runs, as for `BotCreate`.
        #[serde(default)]
        source: Option<String>,
        /// "", "low", "medium" or "high".
        #[serde(default)]
        effort: Option<String>,
        /// An account's name; "" for the default sign-in.
        #[serde(default)]
        account: Option<String>,
        #[serde(default)]
        approval_mode: Option<ApprovalMode>,
        /// As for `BotCreate`.
        #[serde(default)]
        isolation: Option<String>,
    },
    BotDelete {
        id: String,
    },
    GroupCreate {
        name: String,
        bot_ids: Vec<String>,
    },
    GroupUpdate {
        id: String,
        name: Option<String>,
        bot_ids: Option<Vec<String>>,
    },
    GroupDelete {
        id: String,
    },
    RoutineAdd {
        routine: RoutineCreate,
    },
    /// Add a skill to the library (or replace the text of `item_id`), and give it to bots.
    LibrarySkill {
        item_id: Option<String>,
        name: String,
        text: String,
        bot_ids: Vec<String>,
    },
    /// Add an MCP server to the library (one set up the same way is reused), and give it to bots.
    LibraryMcp {
        server: McpServer,
        bot_ids: Vec<String>,
    },
    /// Give a bot a library item, or take it away. `kind`: "skill", "mcp" or "tool".
    LibraryGive {
        item_id: String,
        kind: String,
        bot_id: String,
        on: bool,
    },
    LibraryDelete {
        item_id: String,
    },
    /// "allow", "block" or "clear".
    ToolRule {
        bot_id: String,
        tool: String,
        rule: String,
    },
    RoutineUpdate {
        id: String,
        name: Option<String>,
        prompt: Option<String>,
        triggers: Option<Vec<Trigger>>,
        active: Option<bool>,
    },
    RoutineRun {
        id: String,
    },
    RoutineDelete {
        id: String,
    },
    BudgetSet {
        scope: String,
        scope_id: String,
        daily_usd: Option<f64>,
        monthly_usd: Option<f64>,
    },
    WorkerStop {
        id: String,
    },
    MemoryWrite {
        bot_id: String,
        file: Option<String>,
        text: String,
    },
}

impl Op {
    /// What always waits for the owner, whoever started the turn: removing (it cannot be undone)
    /// and adding a project (it lets agents work in a folder and trusts it for Claude Code).
    /// So does what widens what a bot may do or spend: an approval mode, an account, an "always
    /// allow" or clearing a rule, an MCP server (a command on this computer), a budget.
    fn always_asks(&self) -> bool {
        match self {
            Op::BotUpdate { account, approval_mode, .. } => account.is_some() || approval_mode.is_some(),
            Op::ToolRule { rule, .. } => rule != "block",
            // A server, or one of Bosun's own tools the owner switched off, is always a card.
            Op::LibraryGive { kind, on, item_id, .. } => {
                *on && (kind == "mcp" || item_id.starts_with("builtin:"))
            }
            _ => matches!(
                self,
                Op::ProjectAdd { .. }
                    | Op::ProjectRemove { .. }
                    | Op::BotDelete { .. }
                    | Op::GroupDelete { .. }
                    | Op::LibraryDelete { .. }
                    | Op::LibraryMcp { .. }
                    | Op::RoutineDelete { .. }
                    | Op::BudgetSet { .. }
            ),
        }
    }
}

const TOOLS: [&str; 13] = [
    "fleet_list",
    "server_list",
    "server_message",
    "project_add",
    "project_update",
    "project_remove",
    "bot_create",
    "bot_update",
    "bot_delete",
    "group_create",
    "group_update",
    "group_delete",
    "bot_routine_add",
];

pub fn is_manage_tool(name: &str) -> bool {
    TOOLS.contains(&name) || fleet::READ_TOOLS.contains(&name) || fleet::CHANGE_TOOLS.contains(&name)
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

/// How the main bot names where a model runs.
static ISOLATION_ARG: std::sync::LazyLock<Value> = std::sync::LazyLock::new(|| {
    json!({ "type": "string", "enum": ["host", "sandboxed", "vm"],
        "description": "How the agent is walled in. host: runs as the owner on this computer (the default). sandboxed: an OS \
            sandbox here; it changes only its own folders and reaches only the public internet. vm: its own small virtual \
            machine. When the owner asks for one, set it here: saying it in the instructions does not wall it in." })
});

/// "host", "sandboxed" or "vm" as the stored level ("" for host).
fn isolation_of(args: &Value) -> Result<Option<String>, String> {
    let Some(v) = text_opt(args, "isolation", true) else { return Ok(None) };
    Ok(Some(match v.to_lowercase().as_str() {
        "" | "host" | "none" | "local" => String::new(),
        "sandboxed" | "sandbox" => crate::isolation::SANDBOXED.to_string(),
        "vm" | "isolated vm" => crate::isolation::VM.to_string(),
        other => return Err(format!("no isolation {other:?}; use host, sandboxed or vm")),
    }))
}

fn isolation_line(level: &str) -> String {
    format!(
        "Isolation: {}",
        match level {
            crate::isolation::SANDBOXED => "Sandboxed",
            crate::isolation::VM => "Isolated VM",
            _ => "none, runs on this computer as you",
        }
    )
}

const SOURCE_ARG: &str = "Where the model runs, as model_list names it: signin, openrouter, a server on this computer \
     (ollama, splash, lmstudio) or a key source's id. Give it whenever the owner named a place. A model that runs \
     from several places needs it: ask the owner which, never guess.";

/// The tools only the main bot is given.
pub fn tool_defs() -> Vec<Value> {
    let colour =
        s("cyan, teal, blue, violet, lavender, pink, indigo or coral, or a hex colour like #ff8800.");
    let names = json!({ "type": "array", "items": { "type": "string" }, "description": "Agent names or ids, 2 to 10." });
    vec![
        tool(
            "fleet_list",
            "List everything in Bosun on this computer: projects with their managers and workers, agents, automations \
             and groups, with ids, status and what needs the owner. Call it before you change anything; never guess a name.",
            json!({}),
            &[],
        ),
        tool(
            "project_add",
            "Add a folder on this computer as a project. It gets a project manager agent of its own. Always asks the owner \
             with a card first: call it, then end your turn; what happened arrives as a new message.",
            json!({ "path": s("The folder's full path (~ is fine)."), "name": s("Project name. Defaults to the folder's name."),
                "init_git": { "type": "boolean", "description": "Start a git repo there if it is not one yet." } }),
            &["path"],
        ),
        tool(
            "project_update",
            "Change a project's name, colour or default branch.",
            json!({ "project": s("Project name or id."), "name": s("New name."), "colour": colour, "default_branch": s("Branch new work starts from.") }),
            &["project"],
        ),
        tool(
            "project_remove",
            "Remove a project and its manager from Bosun. The files stay on disk. Always asks the owner with a card first: \
             call it, then end your turn; what happened arrives as a new message.",
            json!({ "project": s("Project name or id.") }),
            &["project"],
        ),
        tool(
            "bot_create",
            "Create an agent: `personal` (a general assistant) or `automation` (runs routines on schedules and events, has a \
             computer of its own). Give an automation its routines with bot_routine_add.",
            json!({ "name": s("The agent's name."), "kind": { "type": "string", "enum": ["personal", "automation"] },
                "instructions": s("What the agent is for and how it should work, in full."),
                "template": s("Instead of instructions: researcher, assistant, watcher or daily-report."),
                "harness": s("claude, codex or pi. Defaults to the owner's default."),
                "model": s("Model id as model_list shows it. Leave out for the default."),
                "source": s(SOURCE_ARG),
                "colour": colour,
                "isolation": ISOLATION_ARG.clone() }),
            &["name", "kind"],
        ),
        tool(
            "bot_update",
            "Change an agent's name, instructions, colour, harness, model, thinking effort, account, approval mode or isolation. \
             Works on project managers too. Not on yourself. Asks the owner first when it changes what an agent does and that \
             agent acts without asking; a new account or approval mode, or a weaker isolation, always asks with a card.",
            json!({ "bot": s("Agent name or id."), "name": s("New name."), "instructions": s("The whole new instructions."),
                "colour": colour, "harness": s("claude, codex or pi."), "model": s("Model id as model_list shows it; empty for the default."),
                "source": s(SOURCE_ARG),
                "effort": { "type": "string", "enum": ["", "low", "medium", "high"], "description": "Thinking effort; empty for the default." },
                "account": s("Account name (see account_limits); empty for the default sign-in."),
                "approval_mode": { "type": "string", "enum": ["ask", "auto", "never"],
                    "description": "ask: every tool call asks the owner. auto: the harness's own auto mode decides. never: it never asks." },
                "isolation": ISOLATION_ARG.clone() }),
            &["bot"],
        ),
        tool(
            "bot_delete",
            "Delete a personal or automation agent with its chat, memory, items and routines. Always asks the owner with a \
             card first: call it, then end your turn; what happened arrives as a new message.",
            json!({ "bot": s("Agent name or id.") }),
            &["bot"],
        ),
        tool(
            "group_create",
            "Create a group chat of several agents.",
            json!({ "name": s("The group's name."), "members": names }),
            &["name", "members"],
        ),
        tool(
            "group_update",
            "Rename a group or set who is in it.",
            json!({ "group": s("Group name or id."), "name": s("New name."), "members": names }),
            &["group"],
        ),
        tool(
            "group_delete",
            "Delete a group chat and its shared memory. The agents stay. Always asks the owner with a card first: call it, \
             then end your turn; what happened arrives as a new message.",
            json!({ "group": s("Group name or id.") }),
            &["group"],
        ),
        tool(
            "bot_routine_add",
            "Give another agent a routine: a prompt it gets whenever a trigger fires. Triggers are objects with a `type`: \
             cron {expr} (five fields), at {at} (ms since 1970), deadline {at}, github {repo, events}. No watch, no webhook: \
             the owner adds those. Asks the owner first when that agent acts without asking.",
            json!({ "bot": s("Agent name or id."), "name": s("Short name."), "prompt": s("What the agent should do when it fires."),
                "triggers": { "type": "array", "items": { "type": "object" } },
                "filters": { "type": "array", "items": { "type": "string" } },
                "in_chat": { "type": "boolean" }, "remember_items": { "type": "boolean" },
                "active": { "type": "boolean", "description": "Start it running (default) or paused." } }),
            &["bot", "name", "prompt", "triggers"],
        ),
        tool(
            "server_list",
            "List the other servers Bosun looks after for the owner, and whether each can be reached now. Every other \
             tool takes `server` to act on one of them instead of this computer.",
            json!({}),
            &[],
        ),
        tool(
            "server_message",
            "Send work or a question to an agent on another server, as a message in its chat. It answers there; the owner \
             sees it in the app. Asks the owner first when that agent acts without asking.",
            json!({ "bot": s("Agent name or id on that server."), "text": s("The whole message.") }),
            &["server", "bot", "text"],
        ),
    ]
    .into_iter()
    .chain(fleet::tool_defs())
    .map(|mut t| {
        // Every tool but server_list works on another server too.
        if t["name"] != "server_list" {
            t["inputSchema"]["properties"]["server"] = s(SERVER_ARG);
        }
        t
    })
    .collect()
}

/// How the main bot names another server.
const SERVER_ARG: &str =
    "Another server's name, as server_list shows it, to act there. Leave out for this computer.";

/// What the main bot asked for, once this host's rules have looked at it.
pub enum Decided {
    Done(String),
    /// Needs the owner: what the card says, and the change to make on their yes.
    Ask {
        intent: String,
        details: String,
        change: Value,
    },
}

fn msg(e: crate::error::RpcErr) -> String {
    e.message
}

fn text_arg(args: &Value, key: &str) -> Result<String, String> {
    args.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .ok_or_else(|| format!("missing `{key}`"))
}

/// A name: one short line, so a card that shows it cannot be made to say something else.
fn name_of(text: String) -> Result<String, String> {
    if text.chars().any(char::is_control) {
        return Err("a name is one line of plain text".into());
    }
    if text.chars().count() > MAX_NAME {
        return Err(format!("a name is at most {MAX_NAME} characters"));
    }
    Ok(text)
}

fn name_arg(args: &Value, key: &str) -> Result<String, String> {
    name_of(text_arg(args, key)?)
}

fn name_opt(args: &Value) -> Result<Option<String>, String> {
    text_opt(args, "name", false).map(name_of).transpose()
}

/// Text for a card with nothing in it that breaks the line.
fn one_line(text: &str) -> String {
    text.chars().map(|c| if c.is_control() { ' ' } else { c }).collect()
}

/// A name that was not made here (a folder's, an older bot's), made safe to show on a card.
fn shown(name: &str) -> String {
    let name = one_line(name);
    if name.chars().count() > MAX_NAME {
        format!("{}…", name.chars().take(MAX_NAME).collect::<String>())
    } else {
        name
    }
}

/// An optional text field. `keep_empty` lets "" through (it clears a model).
fn text_opt(args: &Value, key: &str, keep_empty: bool) -> Option<String> {
    let v = args.get(key)?.as_str()?.trim().to_string();
    (keep_empty || !v.is_empty()).then_some(v)
}

fn colour_of(args: &Value) -> Result<Option<String>, String> {
    let Some(raw) = text_opt(args, "colour", false) else { return Ok(None) };
    let key = raw.to_lowercase();
    PALETTE
        .iter()
        .find(|(name, _)| *name == key)
        .map(|(_, hex)| hex.to_string())
        .or_else(|| hex_colour(&key))
        .map(Some)
        .ok_or_else(|| {
            format!(
                "no colour {raw:?}; pick one of: {}, or a hex colour like #ff8800",
                PALETTE.map(|(n, _)| n).join(", ")
            )
        })
}

/// Pick one thing by id or by name, and say so when a name fits several.
fn pick<T>(
    what: &str,
    key: &str,
    all: Vec<T>,
    id: impl Fn(&T) -> &str,
    name: impl Fn(&T) -> &str,
) -> Result<T, String> {
    let key = key.trim().trim_start_matches('@');
    let mut hits: Vec<T> =
        all.into_iter().filter(|x| id(x) == key || name(x).eq_ignore_ascii_case(key)).collect();
    match hits.len() {
        0 => Err(format!("no {what} called {key:?}; call fleet_list to see what there is")),
        1 => Ok(hits.remove(0)),
        _ => {
            if let Some(i) = hits.iter().position(|x| id(x) == key) {
                return Ok(hits.remove(i));
            }
            let ids: Vec<String> = hits.iter().map(|x| id(x).to_string()).collect();
            Err(format!("several {what}s are called {key:?}; use an id: {}", ids.join(", ")))
        }
    }
}

impl Daemon {
    /// The main bot of this host, if the owner has made it.
    pub fn main_bot(&self) -> Option<Bot> {
        self.db.bots().ok()?.into_iter().find(|b| b.kind == BotKind::Main)
    }

    fn find_project(&self, key: &str) -> Result<Project, String> {
        pick("project", key, self.db.projects().map_err(msg)?, |p| &p.id, |p| &p.name)
    }

    fn find_bot(&self, key: &str) -> Result<Bot, String> {
        pick("agent", key, self.db.bots().map_err(msg)?, |b| &b.id, |b| &b.name)
    }

    fn find_group(&self, key: &str) -> Result<Group, String> {
        pick("group", key, self.list_groups().map_err(msg)?, |g| &g.id, |g| &g.name)
    }

    fn member_ids(&self, args: &Value) -> Result<Vec<String>, String> {
        let names: Vec<String> = serde_json::from_value(args.get("members").cloned().unwrap_or(Value::Null))
            .map_err(|_| "`members` must be a list of agent names".to_string())?;
        names.iter().map(|n| self.find_bot(n).map(|b| b.id)).collect()
    }

    /// The colour the fewest bots and projects use, so a new one is easy to tell apart.
    fn spare_colour(&self) -> String {
        let mut used: Vec<String> =
            self.db.bots().unwrap_or_default().into_iter().map(|b| b.colour).collect();
        used.extend(self.db.projects().unwrap_or_default().into_iter().map(|p| p.colour));
        PALETTE
            .iter()
            .min_by_key(|(_, hex)| used.iter().filter(|c| c.eq_ignore_ascii_case(hex)).count())
            .map(|(_, hex)| hex.to_string())
            .unwrap_or_default()
    }

    /// One of the main bot's tools was called.
    pub async fn manage_tool(
        self: &Arc<Self>,
        ctx: &TurnCtx,
        name: &str,
        args: &Value,
    ) -> Result<String, String> {
        let me = self.db.bot(&ctx.bot_id).map_err(msg)?;
        if me.kind != BotKind::Main {
            return Err("only the owner's main agent has this tool".into());
        }
        if ctx.chat_id != me.chat_id {
            return Err("this works only in your own chat with the owner".into());
        }
        if let Some(server) =
            args.get("server").and_then(Value::as_str).map(str::trim).filter(|v| !v.is_empty())
        {
            return self.manage_on_peer(ctx, server, name, args).await;
        }
        match name {
            "server_list" => return Ok(self.server_list().await),
            "server_message" => {
                return Err(
                    "server_message is for an agent on another server: give `server`. Here, use bot_message."
                        .into(),
                );
            }
            _ => {}
        }
        match self.manage_decide(name, args, ctx.from_owner, "").await? {
            Decided::Done(text) => Ok(text),
            Decided::Ask { intent, details, change } => {
                let payload = json!({ "intent": intent, "op": change["op"] });
                self.ask_manage_card(ctx, payload, &intent, details)
            }
        }
    }

    fn ask_manage_card(
        &self,
        ctx: &TurnCtx,
        payload: Value,
        intent: &str,
        details: String,
    ) -> Result<String, String> {
        self.post_card(ctx, "manage", payload, |id, expires_at| Block::Approval {
            card_id: id.into(),
            tool: String::new(),
            intent: intent.to_string(),
            preview: details,
            decision: None,
            expires_at,
        })
        .map_err(msg)?;
        Ok(format!(
            "Asked the owner to approve: {intent}. Nothing has changed yet. What happens arrives as a new message; \
             end your turn unless you have other work."
        ))
    }

    /// Ask a server to do it. The server decides under its own rules; what needs the owner comes
    /// back as a card here, and their yes is carried out there.
    async fn manage_on_peer(
        &self,
        ctx: &TurnCtx,
        server: &str,
        name: &str,
        args: &Value,
    ) -> Result<String, String> {
        if name == "server_list" {
            return Ok(self.server_list().await);
        }
        let peer = self.find_server(server)?;
        let mut args = args.clone();
        if let Some(o) = args.as_object_mut() {
            o.remove("server");
        }
        let got = self
            .peer_call(
                &peer.id,
                "manage.remote",
                json!({ "tool": name, "args": args, "from_owner": ctx.from_owner, "from": self.host_info().name }),
            )
            .await
            .map_err(|e| format!("on {}: {e}", peer.name))?;
        if let Some(ask) = got.get("ask") {
            let intent = format!("on {}, {}", peer.name, ask["intent"].as_str().unwrap_or("make a change"));
            let details = ask["details"].as_str().unwrap_or_default().to_string();
            let payload = json!({ "intent": intent, "server": peer.id, "change": ask["change"] });
            return self.ask_manage_card(ctx, payload, &intent, details);
        }
        Ok(format!("On {}: {}", peer.name, got["text"].as_str().unwrap_or_default()))
    }

    /// Look at one of the main bot's requests under this host's rules: read at once, make a change
    /// at once, or say what the owner must approve. `from` names the host that asked for a
    /// server's messages ("" here).
    pub async fn manage_decide(
        self: &Arc<Self>,
        name: &str,
        args: &Value,
        from_owner: bool,
        from: &str,
    ) -> Result<Decided, String> {
        if name == "fleet_list" {
            return self.fleet_list().map(Decided::Done);
        }
        if let Some(read) = self.manage_read(name, args).await {
            return read.map(Decided::Done);
        }
        if name == "server_message" {
            let bot = self.find_bot(&text_arg(args, "bot")?)?;
            if bot.kind == BotKind::Main {
                return Err("the main agent takes messages from the owner only".into());
            }
            let text = text_arg(args, "text")?;
            let from = if from.is_empty() { String::new() } else { format!("[from Bosun on {from}] ") };
            let change = json!({ "message": { "bot_id": bot.id, "text": format!("{from}{text}") } });
            if !from_owner || self.acts_unasked(&bot.id) {
                return Ok(Decided::Ask {
                    intent: format!("send {} a message", shown(&bot.name)),
                    details: text,
                    change,
                });
            }
            return self.run_change(&change).await.map(Decided::Done);
        }
        let op = self.manage_op(name, args)?;
        self.check_op(&op)?;
        let op = self.settle_model(op).await?;
        if op.always_asks()
            || self.weakens_a_wall(&op)
            || self.moves_onto_a_key(&op)
            || !from_owner
            || self.steers_a_free_bot(&op)
        {
            let (intent, details) = self.describe_op(&op)?;
            return Ok(Decided::Ask { intent, details, change: json!({ "op": op }) });
        }
        self.run_op(&op).await.map(Decided::Done)
    }

    /// Make a change `manage_decide` held for the owner, after their yes.
    pub async fn run_change(self: &Arc<Self>, change: &Value) -> Result<String, String> {
        if let Some(m) = change.get("message") {
            let bot = self.db.bot(m["bot_id"].as_str().unwrap_or_default()).map_err(msg)?;
            if bot.kind == BotKind::Main {
                return Err("the main agent takes messages from the owner only".into());
            }
            let text = m["text"].as_str().unwrap_or_default();
            self.user_message(&bot.chat_id, text, Vec::new(), &[], None).map_err(msg)?;
            return Ok(format!("Sent {} the message; it answers in its own chat.", shown(&bot.name)));
        }
        let op: Op = serde_json::from_value(change["op"].clone())
            .map_err(|_| "the change could not be read".to_string())?;
        self.run_op(&op).await
    }

    /// Find where a new or changed bot's model runs, from the place the owner named if any, so a
    /// model several places serve is never put on one of them silently.
    async fn settle_model(&self, op: Op) -> Result<Op, String> {
        Ok(match op {
            Op::BotCreate {
                name,
                kind,
                instructions,
                template,
                harness,
                model,
                source,
                colour,
                isolation,
            } if model.is_some() || source.is_some() => {
                let h = harness.clone().unwrap_or_else(|| self.default_harness());
                let p = self.pick_model(&h, model.as_deref(), source.as_deref()).await?;
                Op::BotCreate {
                    name,
                    kind,
                    instructions,
                    template,
                    harness,
                    model: p.model,
                    source: Some(p.source),
                    colour,
                    isolation,
                }
            }
            Op::BotUpdate {
                id,
                name,
                instructions,
                colour,
                harness,
                model,
                source,
                effort,
                account,
                approval_mode,
                isolation,
            } if account.as_deref().is_none_or(str::is_empty)
                && (model.as_deref().is_some_and(|m| !m.is_empty()) || source.is_some()) =>
            {
                let b = self.db.bot(&id).map_err(msg)?;
                let h = harness.clone().unwrap_or_else(|| b.harness.clone());
                // A new place alone keeps the model when that place has it.
                let wanted = match &model {
                    Some(m) => Some(m.clone()),
                    None => b.model.clone(),
                };
                let p = self.pick_model(&h, wanted.as_deref(), source.as_deref()).await?;
                Op::BotUpdate {
                    id,
                    name,
                    instructions,
                    colour,
                    harness,
                    model: Some(p.model.unwrap_or_default()),
                    source: Some(p.source),
                    effort,
                    account,
                    approval_mode,
                    isolation,
                }
            }
            op => op,
        })
    }

    /// Moving an agent to a weaker isolation level widens what it may do: the owner says so.
    fn weakens_a_wall(&self, op: &Op) -> bool {
        let Op::BotUpdate { id, isolation: Some(to), .. } = op else { return false };
        let rank = |l: &str| crate::isolation::LEVELS.iter().position(|x| *x == l).unwrap_or(0);
        self.db.bot(id).is_ok_and(|b| rank(to) < rank(&b.settings.isolation))
    }

    /// A level this machine can't run is refused before any card or agent is made.
    fn isolation_ok(&self, level: &Option<String>) -> Result<(), String> {
        let support = self.isolation_support();
        let why = match level.as_deref() {
            Some(crate::isolation::SANDBOXED) => support.sandboxed.map(|w| ("Sandboxed", w)),
            Some(crate::isolation::VM) => support.vm.map(|w| ("Isolated VM", w)),
            _ => None,
        };
        match why {
            Some((name, why)) => Err(format!("{name} can't run here: {why}")),
            None => Ok(()),
        }
    }

    /// Is this source an API key the owner pays for per use? Not the sign-in (""), not a server on
    /// this computer. An id Bosun does not know counts as paid, so a doubt asks.
    fn is_paid_source(&self, source: &str) -> bool {
        if source.is_empty() || crate::localmodels::is_local(source) {
            return false;
        }
        !self
            .db
            .accounts()
            .unwrap_or_default()
            .iter()
            .any(|a| a.id == source && (crate::localmodels::is_local(&a.provider) || a.kind == "login"))
    }

    /// Does this put a bot on a paid API key it was not on? Checked after [`Self::settle_model`],
    /// so a key picked because only it has the model asks too, like a new account does.
    fn moves_onto_a_key(&self, op: &Op) -> bool {
        match op {
            Op::BotCreate { source: Some(s), .. } => self.is_paid_source(s),
            Op::BotUpdate { id, source: Some(s), .. } => {
                let now = self.db.bot(id).ok().and_then(|b| b.source).unwrap_or_default();
                *s != now && self.is_paid_source(s)
            }
            _ => false,
        }
    }

    /// One line on what a bot runs and from where, so the place is never hidden.
    fn runs_on(&self, bot: &Bot) -> String {
        format!(
            "It runs {} from {}.",
            bot.model.as_deref().filter(|m| !m.is_empty()).unwrap_or("its harness's default model"),
            self.source_name(&bot.harness, bot.source.as_deref())
        )
    }

    /// Does this change what a bot does (its instructions, its agent or model, a new routine) for
    /// a bot that acts without asking the owner? Then whoever writes those words gets that bot's
    /// freedom, so the owner sees them first, in any turn.
    fn steers_a_free_bot(&self, op: &Op) -> bool {
        let free = |id: &str| self.acts_unasked(id);
        match op {
            Op::BotUpdate { id, instructions, harness, model, .. } => {
                (instructions.is_some() || harness.is_some() || model.is_some()) && free(id)
            }
            Op::RoutineAdd { routine } => free(&routine.bot_id),
            Op::MemoryWrite { bot_id, .. } => free(bot_id),
            // A skill steers every bot that has it: the ones it goes to, and those that have it already.
            Op::LibrarySkill { item_id, bot_ids, .. } => {
                bot_ids.iter().any(|b| free(b))
                    || item_id.as_ref().is_some_and(|id| {
                        self.library_item(id)
                            .and_then(|i| self.item_bots(&i))
                            .is_ok_and(|users| users.iter().any(|b| free(b)))
                    })
            }
            Op::LibraryGive { bot_id, on: true, .. } => free(bot_id),
            Op::RoutineUpdate { id, prompt, triggers, .. } => {
                (prompt.is_some() || triggers.is_some()) && self.db.routine(id).is_ok_and(|r| free(&r.bot_id))
            }
            _ => false,
        }
    }

    /// A bot that does some things without asking the owner: its mode is not Ask, or the owner
    /// has answered "always allow" for one of its tools.
    fn acts_unasked(&self, bot_id: &str) -> bool {
        self.db.bot(bot_id).is_ok_and(|b| b.approval_mode != ApprovalMode::Ask)
            || self.db.approval_rules(bot_id).is_ok_and(|rules| rules.iter().any(|(_, rule)| rule == "allow"))
    }

    /// Read a tool call into a change, resolving every name to an id.
    fn manage_op(&self, name: &str, args: &Value) -> Result<Op, String> {
        Ok(match name {
            "project_add" => Op::ProjectAdd {
                // The real folder, links followed, so the card shows where it is.
                path: {
                    let asked = text_arg(args, "path")?;
                    std::fs::canonicalize(crate::ops::expand_home(&asked))
                        .ok()
                        .filter(|p| p.is_dir())
                        .ok_or_else(|| format!("no folder at {asked}"))?
                        .to_str()
                        .filter(|p| !p.chars().any(char::is_control))
                        .ok_or("that folder's path has characters a card cannot show; the owner adds it in the app")?
                        .to_string()
                },
                name: name_opt(args)?,
                init_git: args.get("init_git").and_then(Value::as_bool).unwrap_or(false),
            },
            "project_update" => Op::ProjectUpdate {
                id: self.find_project(&text_arg(args, "project")?)?.id,
                name: name_opt(args)?,
                colour: colour_of(args)?,
                default_branch: text_opt(args, "default_branch", false),
            },
            "project_remove" => Op::ProjectRemove { id: self.find_project(&text_arg(args, "project")?)?.id },
            "bot_create" => Op::BotCreate {
                name: name_arg(args, "name")?,
                kind: match text_arg(args, "kind")?.as_str() {
                    "personal" => BotKind::Personal,
                    "automation" => BotKind::Automation,
                    "project" => {
                        return Err("a project manager is made with its project: use project_add".into());
                    }
                    other => return Err(format!("no kind {other:?}; use personal or automation")),
                },
                instructions: text_opt(args, "instructions", false),
                template: text_opt(args, "template", false),
                harness: text_opt(args, "harness", false),
                model: text_opt(args, "model", false),
                source: text_opt(args, "source", false),
                colour: colour_of(args)?,
                isolation: isolation_of(args)?,
            },
            "bot_update" => Op::BotUpdate {
                id: self.find_bot(&text_arg(args, "bot")?)?.id,
                name: name_opt(args)?,
                instructions: text_opt(args, "instructions", true),
                colour: colour_of(args)?,
                harness: text_opt(args, "harness", false),
                model: text_opt(args, "model", true),
                source: text_opt(args, "source", false),
                effort: text_opt(args, "effort", true),
                account: text_opt(args, "account", true),
                approval_mode: match text_opt(args, "approval_mode", false) {
                    Some(m) => Some(
                        serde_json::from_value(json!(m))
                            .map_err(|_| "approval_mode is ask, auto or never".to_string())?,
                    ),
                    None => None,
                },
                isolation: isolation_of(args)?,
            },
            "bot_delete" => Op::BotDelete { id: self.find_bot(&text_arg(args, "bot")?)?.id },
            "group_create" => {
                Op::GroupCreate { name: name_arg(args, "name")?, bot_ids: self.member_ids(args)? }
            }
            "group_update" => Op::GroupUpdate {
                id: self.find_group(&text_arg(args, "group")?)?.id,
                name: name_opt(args)?,
                bot_ids: match args.get("members") {
                    Some(v) if !v.is_null() => Some(self.member_ids(args)?),
                    _ => None,
                },
            },
            "group_delete" => Op::GroupDelete { id: self.find_group(&text_arg(args, "group")?)?.id },
            "bot_routine_add" => {
                let mut p = args.clone();
                p["bot_id"] = json!(self.find_bot(&text_arg(args, "bot")?)?.id);
                // A routine can carry an approval mode of its own. That is the owner's to set.
                if let Some(o) = p.as_object_mut() {
                    o.remove("approval_mode");
                    o.remove("bot");
                }
                let mut routine: RoutineCreate =
                    serde_json::from_value(p).map_err(|e| format!("not a valid routine: {e}"))?;
                routine.name = name_of(routine.name.trim().to_string())?;
                Op::RoutineAdd { routine }
            }
            other => return self.manage_op_more(other, args)?.ok_or_else(|| format!("unknown tool {other}")),
        })
    }

    /// What a change may never do, whoever asked. Checked when it is asked for and again when it runs.
    fn check_op(&self, op: &Op) -> Result<(), String> {
        if self.check_more(op)?.is_some() {
            return Ok(());
        }
        let not_main = |id: &str, what: &str| match self.db.bot(id) {
            Ok(b) if b.kind == BotKind::Main => {
                Err(format!("you cannot {what} yourself; the owner does that in your Settings tab"))
            }
            Ok(_) => Ok(()),
            Err(e) => Err(e.message),
        };
        let harness_ok = |h: &Option<String>| match h {
            Some(h) if !self.harness_names().contains(&h.as_str()) => {
                Err(format!("no harness called {h:?}; use one of: {}", self.harness_names().join(", ")))
            }
            _ => Ok(()),
        };
        match op {
            Op::BotCreate { kind, harness, instructions, template, isolation, .. } => {
                self.isolation_ok(isolation)?;
                if !matches!(kind, BotKind::Personal | BotKind::Automation) {
                    return Err("you can create personal and automation agents only".into());
                }
                if template
                    .as_ref()
                    .is_some_and(|t| crate::prompt::template(Some(t)).is_none() || t == "project-manager")
                {
                    return Err("no such template; use researcher, assistant, watcher or daily-report".into());
                }
                if instructions.as_ref().is_some_and(|i| i.len() > MAX_INSTRUCTIONS) {
                    return Err("those instructions are too long".into());
                }
                harness_ok(harness)
            }
            Op::BotUpdate { id, harness, instructions, effort, account, isolation, .. } => {
                not_main(id, "change")?;
                self.isolation_ok(isolation)?;
                if instructions.as_ref().is_some_and(|i| i.len() > MAX_INSTRUCTIONS) {
                    return Err("those instructions are too long".into());
                }
                if effort.as_deref().is_some_and(|e| !matches!(e, "" | "low" | "medium" | "high")) {
                    return Err("effort is low, medium or high (or empty for the default)".into());
                }
                if let Some(a) = account.as_deref().filter(|a| !a.is_empty()) {
                    let accounts = self.db.accounts().map_err(msg)?;
                    if !accounts.iter().any(|x| x.name == a) {
                        let names: Vec<String> = accounts.into_iter().map(|x| x.name).collect();
                        return Err(format!("no account called {a:?}; there is: {}", names.join(", ")));
                    }
                }
                harness_ok(harness)
            }
            Op::BotDelete { id } => {
                not_main(id, "delete")?;
                if self.db.bot(id).map_err(msg)?.project_id.is_some() {
                    return Err(
                        "that is a project's manager: remove the project to remove it (project_remove)"
                            .into(),
                    );
                }
                Ok(())
            }
            Op::RoutineAdd { routine } => {
                not_main(&routine.bot_id, "give a routine to")?;
                if routine.approval_mode.is_some() {
                    return Err("a routine's approval mode is the owner's to set".into());
                }
                // A watch runs a command on this computer by itself; a webhook lets in whoever
                // has its address. Neither is yours to hand out.
                if routine.triggers.is_empty() {
                    return Err("a routine needs at least one trigger".into());
                }
                if routine
                    .triggers
                    .iter()
                    .any(|t| matches!(t, Trigger::Watch { .. } | Trigger::Webhook { .. }))
                {
                    return Err("you can give cron, at, deadline and github triggers only; the owner adds \
                                a watch or a webhook in that agent's Settings tab"
                        .into());
                }
                if routine.prompt.len() > MAX_INSTRUCTIONS {
                    return Err("that prompt is too long".into());
                }
                Ok(())
            }
            Op::ProjectAdd { .. }
            | Op::ProjectUpdate { .. }
            | Op::ProjectRemove { .. }
            | Op::GroupCreate { .. }
            | Op::GroupUpdate { .. }
            | Op::GroupDelete { .. } => Ok(()),
            _ => Ok(()),
        }
    }

    /// The card's one line and what stands under it: exactly what will happen, in full. Long
    /// text is not cut (the card scrolls), and every target is shown with its id.
    fn describe_op(&self, op: &Op) -> Result<(String, String), String> {
        let bot = |id: &str| self.db.bot(id).map_err(msg);
        let kind = |b: &Bot| match b.kind {
            BotKind::Project => "project manager",
            BotKind::Automation => "automation",
            BotKind::Personal => "personal agent",
            BotKind::Main => "main agent",
        };
        let mode = |b: &Bot| match (&b.approval_mode, self.acts_unasked(&b.id)) {
            (ApprovalMode::Ask, false) => String::new(),
            (ApprovalMode::Ask, true) => "\nThis agent uses some tools without asking you first.".to_string(),
            _ => "\nThis agent acts without asking you first.".to_string(),
        };
        let who = |b: &Bot| format!("{} ({}, {})", shown(&b.name), kind(b), b.id);
        let who_id = |id: &str| -> Result<String, String> {
            let b = bot(id)?;
            Ok(format!("{}{}", who(&b), mode(&b)))
        };
        if let Some(card) = self.describe_more(op, &who_id)? {
            return Ok(card);
        }
        let names = |ids: &[String]| -> String {
            ids.iter()
                .filter_map(|id| self.db.bot(id).ok())
                .map(|b| format!("- {}", who(&b)))
                .collect::<Vec<_>>()
                .join("\n")
        };
        let when = |at: i64| match chrono::DateTime::from_timestamp_millis(at) {
            Some(t) => t.format("%Y-%m-%d %H:%M UTC").to_string(),
            None => at.to_string(),
        };
        let group = |id: &str| {
            self.list_groups()
                .map_err(msg)?
                .into_iter()
                .find(|g| g.id == id)
                .ok_or("that group is gone".to_string())
        };
        let mut lines: Vec<String> = vec![];
        let line = |label: &str, v: &Option<String>| -> Option<String> {
            v.as_ref().map(|v| {
                if v.contains('\n') || v.chars().count() > 60 {
                    format!("{label}:\n{v}")
                } else {
                    format!("{label}: {v}")
                }
            })
        };
        Ok(match op {
            Op::ProjectAdd { path, name, init_git } => (
                format!("Add the folder {} as a project", one_line(path)),
                format!(
                    "{}It gets a project manager, and agents may then work in that folder.{}",
                    name.as_ref().map(|n| format!("Named {n}. ")).unwrap_or_default(),
                    if *init_git { " A git repo is started there if it has none." } else { "" }
                ),
            ),
            Op::ProjectUpdate { id, name, colour, default_branch } => {
                let p = self.db.project(id).map_err(msg)?;
                lines.push(format!("Project {} ({})", shown(&p.name), p.id));
                lines.extend(line("New name", name));
                lines.extend(line("Colour", colour));
                lines.extend(line("Default branch", default_branch));
                (format!("Change the project {}", shown(&p.name)), lines.join("\n"))
            }
            Op::ProjectRemove { id } => {
                let p = self.db.project(id).map_err(msg)?;
                let manager = self.db.project_bot(id).map_err(msg)?.map(|b| who(&b)).unwrap_or_default();
                (
                    format!("Remove the project {}", shown(&p.name)),
                    format!(
                        "Project {} ({})\nIts manager {manager}, the chat with it, its items and its routines are \
                         deleted, and its running workers stop. The files in {} stay. This cannot be undone.",
                        shown(&p.name),
                        p.id,
                        one_line(&p.path)
                    ),
                )
            }
            Op::BotCreate {
                name, kind, instructions, template, harness, model, source, isolation, ..
            } => {
                lines.extend(isolation.as_deref().map(isolation_line));
                lines.extend(line("Template", template));
                lines.extend(line("Harness", harness));
                lines.extend(line("Model", model));
                if let Some(s) = source {
                    let h = harness.clone().unwrap_or_else(|| self.default_harness());
                    lines.push(format!("Runs from: {}", self.source_name(&h, Some(s))));
                    if self.is_paid_source(s) {
                        lines.push("This API key is paid per use.".into());
                    }
                }
                lines.extend(line("Instructions", instructions));
                let kind = if *kind == BotKind::Automation { "automation" } else { "agent" };
                (format!("Create the {kind} {name}"), lines.join("\n"))
            }
            Op::BotUpdate {
                id,
                name,
                instructions,
                colour,
                harness,
                model,
                source,
                effort,
                account,
                approval_mode,
                isolation,
            } => {
                let b = bot(id)?;
                lines.push(format!("{}{}", who(&b), mode(&b)));
                lines.extend(line("New name", name));
                lines.extend(isolation.as_deref().map(isolation_line));
                lines.extend(line("Colour", colour));
                lines.extend(line("Harness", harness));
                lines.extend(match effort.as_deref() {
                    Some("") => Some("Thinking effort: the default".to_string()),
                    _ => line("Thinking effort", effort),
                });
                lines.extend(match account.as_deref() {
                    Some("") => Some("Account: the default sign-in".to_string()),
                    _ => line("Account", account),
                });
                lines.extend(approval_mode.as_ref().map(|m| {
                    match m {
                        ApprovalMode::Ask => "Approvals: ask you before every tool call",
                        ApprovalMode::Auto => {
                            "Approvals: Auto, the harness's own auto mode decides what runs"
                        }
                        ApprovalMode::Never => "Approvals: never ask, it runs everything not blocked",
                    }
                    .to_string()
                }));
                lines.extend(match model.as_deref() {
                    Some("") => Some("Model: the default".to_string()),
                    _ => line("Model", model),
                });
                if let Some(s) = source {
                    let h = harness.clone().unwrap_or_else(|| b.harness.clone());
                    lines.push(format!("Runs from: {}", self.source_name(&h, Some(s))));
                    if self.is_paid_source(s) {
                        lines.push("This API key is paid per use.".into());
                    }
                }
                lines.extend(match instructions.as_deref() {
                    Some("") => Some("New instructions: none (this clears them)".to_string()),
                    _ => line("New instructions", instructions),
                });
                (format!("Change the agent {}", shown(&b.name)), lines.join("\n"))
            }
            Op::BotDelete { id } => {
                let b = bot(id)?;
                (
                    format!("Delete the agent {}", shown(&b.name)),
                    format!(
                        "{}\nIts chat, memory, items and routines are deleted, and its computer if it has one. \
                         This cannot be undone.",
                        who(&b)
                    ),
                )
            }
            Op::GroupCreate { name, bot_ids } => {
                (format!("Create the group {name}"), format!("Members:\n{}", names(bot_ids)))
            }
            Op::GroupUpdate { id, name, bot_ids } => {
                let g = group(id)?;
                lines.push(format!("Group {} ({})", shown(&g.name), g.id));
                lines.extend(line("New name", name));
                if let Some(ids) = bot_ids {
                    lines.push(format!("Members from now on:\n{}", names(ids)));
                }
                (format!("Change the group {}", shown(&g.name)), lines.join("\n"))
            }
            Op::GroupDelete { id } => {
                let g = group(id)?;
                (
                    format!("Delete the group {}", shown(&g.name)),
                    format!(
                        "Group {} ({}) of:\n{}\nThe group's chat and its shared memory are deleted. The agents in it \
                         stay. This cannot be undone.",
                        shown(&g.name),
                        g.id,
                        names(&g.bot_ids)
                    ),
                )
            }
            Op::RoutineAdd { routine } => {
                let b = bot(&routine.bot_id)?;
                lines.push(format!("{}{}", who(&b), mode(&b)));
                for t in &routine.triggers {
                    lines.push(match t {
                        Trigger::Cron { expr } => format!(
                            "Starts on the schedule \"{expr}\" (minute hour day month weekday, {})",
                            routine
                                .timezone
                                .clone()
                                .filter(|t| !t.trim().is_empty())
                                .unwrap_or_else(crate::routines::host_timezone)
                        ),
                        Trigger::At { at } => format!("Starts once, at {}", when(*at)),
                        Trigger::Deadline { at } => {
                            format!("Starts once, if it has not run by {}", when(*at))
                        }
                        Trigger::Github { repo, events } => {
                            format!(
                                "Starts on GitHub events in {}: {}",
                                one_line(repo),
                                one_line(&events.join(", "))
                            )
                        }
                        other => format!("Starts on: {}", serde_json::to_string(other).unwrap_or_default()),
                    });
                }
                if routine.remember_items == Some(true) {
                    lines.push("Never starts twice for the same event.".into());
                }
                if !routine.filters.is_empty() {
                    lines.push(format!("Only for events with: {}", routine.filters.join(", ")));
                }
                if routine.active == Some(false) {
                    lines.push("Starts paused.".into());
                }
                if routine.in_chat == Some(false) {
                    lines.push("Reports in its run history, not in the chat.".into());
                }
                lines.push(format!("What it is told each time:\n{}", routine.prompt));
                (format!("Give {} the routine {}", shown(&b.name), routine.name), lines.join("\n"))
            }
            _ => return Err("this change has no card".into()),
        })
    }

    /// Make the change. Returns one line for the bot to pass on.
    pub async fn run_op(self: &Arc<Self>, op: &Op) -> Result<String, String> {
        self.check_op(op)?;
        if let Some(done) = self.run_more(op).await? {
            return Ok(done);
        }
        match op.clone() {
            Op::ProjectAdd { path, name, init_git } => {
                // The folder the card showed, and no other: a link swapped in since is refused.
                let now = std::fs::canonicalize(&path).map_err(|_| format!("no folder at {path}"))?;
                if now.to_string_lossy() != path {
                    return Err(format!("{path} now leads somewhere else, so it was not added"));
                }
                let added = self
                    .add_project(ProjectAdd {
                        path,
                        name,
                        colour: Some(self.spare_colour()),
                        icon: None,
                        harness: None,
                        model: None,
                        account: None,
                        approval_mode: None,
                        init_git,
                        routines: false,
                        hello: Some(false),
                        isolation: None,
                    })
                    .map_err(msg)?;
                Ok(format!(
                    "Added the project {} ({}) at {}. Its manager is the agent {} ({}).",
                    added.project.name, added.project.id, added.project.path, added.bot.name, added.bot.id
                ))
            }
            Op::ProjectUpdate { id, name, colour, default_branch } => {
                let p = self
                    .update_project(ProjectUpdate {
                        id,
                        name,
                        colour,
                        icon: None,
                        default_branch,
                        worktree_root: None,
                        setup_script: None,
                        run_commands: None,
                        env_files: None,
                        fence: None,
                    })
                    .map_err(msg)?;
                Ok(format!("The project {} is changed.", p.name))
            }
            Op::ProjectRemove { id } => {
                let p = self.db.project(&id).map_err(msg)?;
                self.remove_project_whole(&id).await.map_err(msg)?;
                Ok(format!("Removed the project {}. Its files in {} are untouched.", p.name, p.path))
            }
            Op::BotCreate {
                name,
                kind,
                instructions,
                template,
                harness,
                model,
                source,
                colour,
                isolation,
            } => {
                let bot = self
                    .create_bot(BotCreate {
                        name,
                        colour: colour.unwrap_or_else(|| self.spare_colour()),
                        kind,
                        instructions,
                        harness,
                        model,
                        account: None,
                        source,
                        project_id: None,
                        template,
                        approval_mode: None,
                        hello: Some(false),
                        isolation: None,
                    })
                    .map_err(msg)?;
                // Walled in before it ever runs; if that fails, the half-made agent goes again.
                let bot = match isolation.filter(|i| !i.is_empty()) {
                    Some(i) => {
                        let settings = BotSettings { isolation: i, ..bot.settings.clone() };
                        let wall = BotUpdate {
                            id: bot.id.clone(),
                            name: None,
                            colour: None,
                            instructions: None,
                            harness: None,
                            model: None,
                            account: None,
                            source: None,
                            project_id: None,
                            approval_mode: None,
                            settings: Some(settings),
                        };
                        match self.update_bot(wall) {
                            Ok(b) => b,
                            Err(e) => {
                                let _ = self.delete_bot(&bot.id);
                                return Err(msg(e));
                            }
                        }
                    }
                    None => bot,
                };
                Ok(format!("Created the agent {} ({}). {}", bot.name, bot.id, self.runs_on(&bot)))
            }
            Op::BotUpdate {
                id,
                name,
                instructions,
                colour,
                harness,
                model,
                source,
                effort,
                account,
                approval_mode,
                isolation,
            } => {
                let settings = if effort.is_some() || isolation.is_some() {
                    let mut s = self.db.bot(&id).map_err(msg)?.settings;
                    if let Some(e) = effort {
                        s.effort = e;
                    }
                    if let Some(i) = isolation {
                        s.isolation = i;
                    }
                    Some(s)
                } else {
                    None
                };
                let bot = self
                    .update_bot(BotUpdate {
                        id,
                        name,
                        colour,
                        instructions,
                        harness,
                        model,
                        source,
                        account,
                        project_id: None,
                        approval_mode,
                        settings,
                    })
                    .map_err(msg)?;
                Ok(format!("The agent {} is changed. {}", bot.name, self.runs_on(&bot)))
            }
            Op::BotDelete { id } => {
                let name = self.db.bot(&id).map_err(msg)?.name;
                self.delete_bot_whole(&id).await.map_err(msg)?;
                Ok(format!("Deleted the agent {name}."))
            }
            Op::GroupCreate { name, bot_ids } => {
                let g = self.create_group(&name, &bot_ids).map_err(msg)?;
                Ok(format!("Created the group {} ({}).", g.name, g.id))
            }
            Op::GroupUpdate { id, name, bot_ids } => {
                let g = self.update_group(&id, name, bot_ids).map_err(msg)?;
                Ok(format!("The group {} is changed.", g.name))
            }
            Op::GroupDelete { id } => {
                self.delete_group(&id).map_err(msg)?;
                Ok("Deleted the group.".into())
            }
            Op::RoutineAdd { mut routine } => {
                routine.approval_mode = None;
                let r = self.create_routine(routine).map_err(msg)?;
                Ok(format!("Added the routine {} ({}).", r.name, r.id))
            }
            _ => Err("this change cannot be made here".into()),
        }
    }

    /// Remove a project with its manager's computer, as the app does.
    pub async fn remove_project_whole(&self, id: &str) -> crate::error::RpcResult<()> {
        if let Some(bot) = self.db.project_bot(id)?
            && self.db.sandbox_for(&bot.id)?.is_some()
        {
            self.computer_destroy(&bot.id).await.map_err(crate::error::RpcErr::refused)?;
        }
        self.remove_project(id)
    }

    /// Delete a bot with its computer, as the app does.
    pub async fn delete_bot_whole(&self, id: &str) -> crate::error::RpcResult<()> {
        if self.db.sandbox_for(id)?.is_some() {
            self.computer_destroy(id).await.map_err(crate::error::RpcErr::refused)?;
        }
        self.delete_bot(id)
    }

    /// The owner answered one of the main bot's cards: make the change if they said yes, and
    /// tell the bot what happened in a new turn.
    pub fn manage_card_answered(self: &Arc<Self>, card: Card, allowed: bool) {
        let d = self.clone();
        tokio::spawn(async move {
            let intent = card.payload["intent"].as_str().unwrap_or("make a change").to_string();
            let outcome = if !allowed {
                "The owner denied it. Nothing was changed.".to_string()
            } else {
                // The card may only be acted on for the bot that still is the main bot.
                let still_main = d.db.bot(&card.bot_id).is_ok_and(|b| b.kind == BotKind::Main);
                let server = card.payload["server"].as_str().filter(|v| !v.is_empty());
                match server {
                    _ if !still_main => {
                        "The owner approved it, but the request could not be read. Nothing was changed."
                            .to_string()
                    }
                    Some(server) => match d
                        .peer_call(server, "manage.remote_run", json!({ "change": card.payload["change"] }))
                        .await
                    {
                        Ok(v) => format!("The owner approved it. {}", v["text"].as_str().unwrap_or("Done.")),
                        Err(e) => format!("The owner approved it, but it could not be done: {e}"),
                    },
                    None => match serde_json::from_value::<Op>(card.payload["op"].clone()) {
                        Ok(op) if still_main => match d.run_op(&op).await {
                            Ok(done) => format!("The owner approved it. {done}"),
                            Err(e) => format!("The owner approved it, but it could not be done: {e}"),
                        },
                        _ => "The owner approved it, but the request could not be read. Nothing was changed."
                            .to_string(),
                    },
                }
            };
            if d.db.bot(&card.bot_id).is_err() {
                return;
            }
            d.spawn_turn(TurnSpec {
                opts: Default::default(),
                chat_id: card.chat_id.clone(),
                bot_id: card.bot_id.clone(),
                prompt: format!("[card answer] You asked to: {intent}\n---\n{outcome}"),
                unattended: false,
                approval_mode: None,
                extra_system: String::new(),
                run_id: None,
                // The owner's yes covers this one change. What comes next is theirs only if
                // the turn that asked was.
                from_owner: card.payload["from_owner"].as_bool().unwrap_or(false),
            });
        });
    }

    /// Everything on this host, for the main bot to read.
    fn fleet_list(&self) -> Result<String, String> {
        let bots = self.list_bots().map_err(msg)?;
        let status = |b: &Bot| {
            let word = serde_json::to_value(&b.status)
                .ok()
                .and_then(|v| v.as_str().map(str::to_string))
                .unwrap_or_default();
            if self.needs_owner(&b.id) { format!("{word}, needs the owner") } else { word }
        };
        let routines = |b: &Bot| {
            let all = self.db.routines(Some(&b.id)).unwrap_or_default();
            match all.len() {
                0 => String::new(),
                n => format!(
                    ", {n} routine{} ({} paused)",
                    if n == 1 { "" } else { "s" },
                    all.iter().filter(|r| !r.active).count()
                ),
            }
        };
        let mut out = String::new();
        let mut section = |title: &str, lines: Vec<String>| {
            out.push_str(&format!(
                "{title}:\n{}\n",
                if lines.is_empty() { "(none)".to_string() } else { lines.join("\n") }
            ));
        };
        section(
            "Projects",
            self.db
                .projects()
                .map_err(msg)?
                .iter()
                .map(|p| {
                    let pm = bots.iter().find(|b| b.project_id.as_ref() == Some(&p.id));
                    let workers = pm
                        .map(|b| self.db.workers(Some(&b.id)).unwrap_or_default())
                        .unwrap_or_default()
                        .iter()
                        .filter(|w| matches!(w.w.status.as_str(), "working" | "waiting" | "starting"))
                        .count();
                    format!(
                        "- {} ({}) at {}, default branch {}{}{}",
                        p.name,
                        p.id,
                        p.path,
                        p.default_branch,
                        pm.map(|b| format!("; manager {} ({}) [{}]{}", b.name, b.id, status(b), routines(b)))
                            .unwrap_or_default(),
                        if workers > 0 {
                            format!("; {workers} worker{} running", if workers == 1 { "" } else { "s" })
                        } else {
                            String::new()
                        }
                    )
                })
                .collect(),
        );
        let of_kind = |kind: BotKind| -> Vec<String> {
            bots.iter()
                .filter(|b| b.kind == kind)
                .map(|b| {
                    format!(
                        "- {} ({}) [{}], harness {}{}{}",
                        b.name,
                        b.id,
                        status(b),
                        b.harness,
                        b.model.as_ref().map(|m| format!(" {m}")).unwrap_or_default(),
                        routines(b)
                    )
                })
                .collect()
        };
        section("Agents", of_kind(BotKind::Personal));
        let servers: Vec<String> = self
            .peers()
            .iter()
            .map(|p| format!("- {} ({}): pass server \"{}\"", p.name, p.id, p.name))
            .collect();
        section("Automations", of_kind(BotKind::Automation));
        section(
            "Groups",
            self.list_groups()
                .map_err(msg)?
                .iter()
                .map(|g| {
                    let members: Vec<&str> = g
                        .bot_ids
                        .iter()
                        .filter_map(|id| bots.iter().find(|b| &b.id == id))
                        .map(|b| b.name.as_str())
                        .collect();
                    format!("- {} ({}): {}", g.name, g.id, members.join(", "))
                })
                .collect(),
        );
        if !servers.is_empty() {
            section("Other servers (each tool takes `server`)", servers);
        }
        Ok(out.trim_end().to_string())
    }
}
