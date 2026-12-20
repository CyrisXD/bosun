//! More of the main bot's tools: the library (skills, MCP servers, tools) and who has what, bot
//! settings, routines of any bot, usage and budgets,
//! account limits, and a view over workers, cards, memory and project status.
//!
//! Reading runs at once. Changing goes through the same rules as the rest of `manage`: what
//! widens what a bot may do (an approval mode, an "always allow", an account, an MCP server, a
//! budget) or cannot be undone always asks with a card; what steers a bot that acts without
//! asking (its skills, memory, a routine's prompt) asks first too.

use bosun_proto::*;
use serde_json::{Value, json};

use super::{MAX_INSTRUCTIONS, Op, msg, one_line, s, shown, text_arg, text_opt, tool};
use crate::Daemon;

/// Longest skill or memory file the main bot may write.
pub(super) const MAX_FILE: usize = 100_000;
/// Longest tool rule, as Claude Code writes them ("Bash(npm test*)").
const MAX_RULE: usize = 200;

pub(super) const READ_TOOLS: [&str; 10] = [
    "library_list",
    "model_list",
    "bot_routines",
    "usage_report",
    "budget_get",
    "account_limits",
    "fleet_workers",
    "cards_pending",
    "bot_memory_read",
    "project_status",
];

pub(super) const CHANGE_TOOLS: [&str; 11] = [
    "library_skill_add",
    "library_mcp_add",
    "library_give",
    "library_delete",
    "bot_tool_rule",
    "routine_update",
    "routine_run",
    "routine_delete",
    "budget_set",
    "fleet_worker_stop",
    "bot_memory_write",
];

pub(super) fn tool_defs() -> Vec<Value> {
    let bot = || s("Agent name or id.");
    let bots = || json!({ "type": "array", "items": { "type": "string" }, "description": "Agent names or ids to give it to." });
    vec![
        tool(
            "library_list",
            "The library: skills, MCP servers and local tools, with who has each (all agents, some, none) and what \
             each adds to a turn in tokens. Give `bot` for one agent's items, or `item` to read a skill in full.",
            json!({ "kind": { "type": "string", "enum": ["skill", "mcp", "tool"] }, "bot": s("Only what this agent has."),
                "item": s("A skill's name or id: read its SKILL.md.") }),
            &[],
        ),
        tool(
            "library_skill_add",
            "Add a skill to the library and give it to agents: know-how as a SKILL.md (front matter with name and \
             description, then the text; added if left out). A skill with the same text is reused, never copied; one \
             with this name gets the new text (every agent that has it gets the change). Asks the owner first when an agent \
             that has it or gets it acts without asking.",
            json!({ "name": s("Short name: lower case letters, digits and -."), "text": s("The whole SKILL.md."), "bots": bots() }),
            &["name", "text"],
        ),
        tool(
            "library_mcp_add",
            "Add an MCP server to the library (a command to start on this computer, or a URL) and give it to agents. \
             One set up the same way is reused. Always asks the owner with a card first. Never put a token here: \
             the owner adds secrets in Settings, Library, MCP servers, where they go in the vault.",
            json!({ "name": s("Short name: letters, digits, - and _."), "command": s("Command that starts the server."),
                "url": s("Or the server's URL."), "bots": bots() }),
            &["name"],
        ),
        tool(
            "library_give",
            "Give an agent a library item (on) or take it away (off). Giving an MCP server always asks the owner with a \
             card; giving a skill or tool asks first when that agent acts without asking. Taking away runs at once.",
            json!({ "item": s("The item's name or id (from library_list)."), "bot": bot(), "on": { "type": "boolean" } }),
            &["item", "bot", "on"],
        ),
        tool(
            "library_delete",
            "Delete a skill or MCP server from the library, for every agent that has it. Always asks the owner with a card first.",
            json!({ "item": s("The item's name or id.") }),
            &["item"],
        ),
        tool(
            "bot_tool_rule",
            "Set an agent's rule for one tool: block (never use it), allow (use it without asking) or clear. \
             Allow and clear always ask the owner with a card first; block runs at once.",
            json!({ "bot": bot(), "tool": s("Tool name, as in Bash or Bash(npm test*)."),
                "rule": { "type": "string", "enum": ["allow", "block", "clear"] } }),
            &["bot", "tool", "rule"],
        ),
        tool(
            "bot_routines",
            "List routines with ids, the agent each belongs to, triggers, and whether each is paused.",
            json!({ "bot": s("Only this agent's. Leave out for all.") }),
            &[],
        ),
        tool(
            "routine_update",
            "Change a routine: name, prompt, triggers (cron, at, deadline, github only), or pause and resume it (active). \
             Asks the owner first when it changes what an agent that acts without asking is told.",
            json!({ "routine": s("Routine id (from bot_routines)."), "name": s("New name."), "prompt": s("The whole new prompt."),
                "triggers": { "type": "array", "items": { "type": "object" } }, "active": { "type": "boolean" } }),
            &["routine"],
        ),
        tool(
            "routine_run",
            "Run a routine now, once, as if its trigger fired.",
            json!({ "routine": s("Routine id.") }),
            &["routine"],
        ),
        tool(
            "routine_delete",
            "Delete a routine. Always asks the owner with a card first.",
            json!({ "routine": s("Routine id.") }),
            &["routine"],
        ),
        tool(
            "usage_report",
            "What the fleet used and spent: totals, by agent, by project and by model.",
            json!({ "days": { "type": "integer", "description": "How many days back, 1 to 90. Default 7." } }),
            &[],
        ),
        tool(
            "budget_get",
            "An agent's or project's budget: its daily and monthly caps and what is spent so far.",
            json!({ "bot": s("Agent name or id."), "project": s("Or a project name or id.") }),
            &[],
        ),
        tool(
            "budget_set",
            "Set an agent's or project's daily and monthly caps in US dollars (0 or leave out for no cap). \
             Always asks the owner with a card first.",
            json!({ "bot": s("Agent name or id."), "project": s("Or a project name or id."),
                "daily_usd": { "type": "number" }, "monthly_usd": { "type": "number" } }),
            &[],
        ),
        tool(
            "model_list",
            "Where an agent's models run (its sign-in, OpenRouter, servers on this computer, API keys) and the models each \
             has. Look here before you give an agent a model, and pass the place as `source` to bot_create or bot_update.",
            json!({ "harness": s("claude, codex or pi. Defaults to the owner's default."),
                "search": s("Only models whose id has this, e.g. qwen.") }),
            &[],
        ),
        tool(
            "account_limits",
            "The harness accounts on this computer, which agents use each, and how close each is to its usage limit.",
            json!({}),
            &[],
        ),
        tool(
            "fleet_workers",
            "Workers of every project manager (or one agent's): status, branch, task and pull request.",
            json!({ "bot": s("Only this agent's workers."), "all": { "type": "boolean", "description": "Include finished ones." } }),
            &[],
        ),
        tool(
            "fleet_worker_stop",
            "Stop a running worker. Its branch and worktree stay.",
            json!({ "worker": s("Worker id (from fleet_workers).") }),
            &["worker"],
        ),
        tool(
            "cards_pending",
            "Every card waiting for the owner, in every chat: what it asks and which agent asks. You cannot answer them.",
            json!({}),
            &[],
        ),
        tool(
            "bot_memory_read",
            "Read another agent's memory: its main memory, or one of its other memory files.",
            json!({ "bot": bot(), "file": s("A memory file name. Leave out for the main memory; `list` lists them.") }),
            &["bot"],
        ),
        tool(
            "bot_memory_write",
            "Replace another agent's memory (or one memory file), to tidy or correct it. Asks the owner first when \
             that agent acts without asking.",
            json!({ "bot": bot(), "file": s("A memory file name. Leave out for the main memory."), "text": s("The whole new text.") }),
            &["bot", "text"],
        ),
        tool(
            "project_status",
            "A project's git state: branch, ahead and behind, changed files, worktrees.",
            json!({ "project": s("Project name or id.") }),
            &["project"],
        ),
    ]
}

fn file_name(args: &Value) -> Result<Option<String>, String> {
    let Some(raw) = text_opt(args, "file", false) else { return Ok(None) };
    let name = if raw.ends_with(".md") { raw } else { format!("{raw}.md") };
    if name.starts_with('.') || name.contains(['/', '\\']) || name.chars().any(char::is_control) {
        return Err(format!("{name:?} is not a memory file name"));
    }
    Ok(Some(name))
}

/// Bots as card lines, one each.
fn names_of(ids: &[String], who: &dyn Fn(&str) -> Result<String, String>) -> Result<String, String> {
    Ok(ids.iter().map(|id| who(id).map(|w| format!("- {w}"))).collect::<Result<Vec<_>, _>>()?.join("\n"))
}

fn money(v: f64) -> String {
    format!("${v:.2}")
}

fn when(ms: i64) -> String {
    chrono::DateTime::from_timestamp_millis(ms)
        .map(|t| t.format("%Y-%m-%d %H:%M UTC").to_string())
        .unwrap_or_default()
}

/// One trigger, in words.
pub(super) fn trigger_line(t: &Trigger) -> String {
    match t {
        Trigger::Cron { expr } => format!("cron \"{expr}\""),
        Trigger::At { at } => format!("once at {}", when(*at)),
        Trigger::Deadline { at } => format!("once, if not run by {}", when(*at)),
        Trigger::Github { repo, events } => {
            format!("GitHub {} ({})", one_line(repo), one_line(&events.join(", ")))
        }
        other => serde_json::to_value(other)
            .ok()
            .and_then(|v| v["type"].as_str().map(|t| format!("{t} (set by the owner)")))
            .unwrap_or_default(),
    }
}

fn owner_trigger(t: &Trigger) -> bool {
    matches!(t, Trigger::Watch { .. } | Trigger::Webhook { .. })
}

impl Daemon {
    /// Bot or project named in `bot` / `project`, as a budget scope.
    fn scope_of(&self, args: &Value) -> Result<(String, String, String), String> {
        match (text_opt(args, "bot", false), text_opt(args, "project", false)) {
            (Some(b), None) => {
                let b = self.find_bot(&b)?;
                Ok(("bot".into(), b.id, b.name))
            }
            (None, Some(p)) => {
                let p = self.find_project(&p)?;
                Ok(("project".into(), p.id, p.name))
            }
            _ => Err("name an agent or a project (one of them)".into()),
        }
    }

    /// One of the read-only tools, if `name` is one.
    pub(super) async fn manage_read(
        self: &std::sync::Arc<Self>,
        name: &str,
        args: &Value,
    ) -> Option<Result<String, String>> {
        if !READ_TOOLS.contains(&name) {
            return None;
        }
        Some(self.manage_read_inner(name, args).await)
    }

    async fn manage_read_inner(
        self: &std::sync::Arc<Self>,
        name: &str,
        args: &Value,
    ) -> Result<String, String> {
        let bot_name = |id: &str| self.db.bot(id).map(|b| b.name).unwrap_or_else(|_| id.to_string());
        match name {
            "library_list" => {
                if let Some(key) = text_opt(args, "item", false) {
                    let item = self.find_item(&key)?;
                    let d = self.library_get(&item.id).map_err(msg)?;
                    return Ok(if d.text.is_empty() {
                        format!("{} has no text to read.", item.name)
                    } else {
                        d.text
                    });
                }
                let kind = text_opt(args, "kind", false);
                let mut items = self.library_list(kind.as_deref()).await.map_err(msg)?;
                let only = match text_opt(args, "bot", false) {
                    Some(b) => Some(self.find_bot(&b)?),
                    None => None,
                };
                if let Some(b) = &only {
                    items.retain(|i| i.assign == "all" || i.bot_ids.contains(&b.id));
                }
                if items.is_empty() {
                    return Ok(match only {
                        Some(b) => format!("{} has nothing from the library.", b.name),
                        None => "The library is empty.".into(),
                    });
                }
                Ok(items
                    .iter()
                    .map(|i| {
                        let who = match i.assign.as_str() {
                            "all" => "all agents".to_string(),
                            "some" if !i.bot_ids.is_empty() => {
                                i.bot_ids.iter().map(|b| bot_name(b)).collect::<Vec<_>>().join(", ")
                            }
                            _ => "no agent".to_string(),
                        };
                        format!(
                            "- {} {} ({}){}: {}; given to {who}; about {} tokens a turn{}",
                            i.kind,
                            i.name,
                            i.id,
                            if i.source == "project" {
                                format!(", in the project {}", i.project_name)
                            } else {
                                String::new()
                            },
                            one_line(&i.description.chars().take(160).collect::<String>()),
                            i.tokens,
                            if i.health.is_empty() { String::new() } else { format!("; {}", i.health) }
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("\n"))
            }
            "bot_routines" => {
                let only = match text_opt(args, "bot", false) {
                    Some(b) => Some(self.find_bot(&b)?.id),
                    None => None,
                };
                let all = self.db.routines(only.as_deref()).map_err(msg)?;
                if all.is_empty() {
                    return Ok("No routines.".into());
                }
                Ok(all
                    .iter()
                    .map(|r| {
                        format!(
                            "- {} ({}) of {}: {}{}{}",
                            r.name,
                            r.id,
                            bot_name(&r.bot_id),
                            r.triggers.iter().map(trigger_line).collect::<Vec<_>>().join("; "),
                            if r.active { "" } else { " [paused]" },
                            r.next_run_at.map(|t| format!("; next {}", when(t))).unwrap_or_default()
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("\n"))
            }
            "usage_report" => {
                let days = args.get("days").and_then(Value::as_i64).unwrap_or(7).clamp(1, 90);
                let from = self.now() - days * 86_400_000;
                let sum = self
                    .usage_summary(crate::usage::RangeP {
                        from: Some(from),
                        to: None,
                        limit: Some(8),
                        account: None,
                    })
                    .map_err(msg)?;
                let rows = |title: &str, b: &[UsageBucket]| -> String {
                    let lines: Vec<String> = b
                        .iter()
                        .filter(|x| x.calls > 0)
                        .map(|x| {
                            format!(
                                "- {}: {} spent, {} covered by subscriptions, {} calls",
                                x.name,
                                money(x.cost_usd),
                                money(x.included_usd),
                                x.calls
                            )
                        })
                        .collect();
                    if lines.is_empty() { String::new() } else { format!("\n{title}:\n{}", lines.join("\n")) }
                };
                Ok(format!(
                    "Last {days} days: {} spent, {} covered by subscriptions, {} calls ({} of unknown cost).{}{}{}",
                    money(sum.total.cost_usd),
                    money(sum.total.included_usd),
                    sum.total.calls,
                    sum.total.unknown_calls,
                    rows("By agent", &sum.bots),
                    rows("By project", &sum.projects),
                    rows("By model", &sum.models)
                ))
            }
            "budget_get" => {
                let (scope, id, name) = self.scope_of(args)?;
                let b = self.budget_state(&scope, &id).map_err(msg)?;
                let cap = |v: Option<f64>| v.map(money).unwrap_or_else(|| "no cap".into());
                Ok(format!(
                    "{name}: today {} of {}, this month {} of {} (state {}). Covered by subscriptions: {} today, {} this month.",
                    money(b.today_usd),
                    cap(b.budget.daily_usd),
                    money(b.month_usd),
                    cap(b.budget.monthly_usd),
                    b.state,
                    money(b.today_included_usd),
                    money(b.month_included_usd)
                ))
            }
            "model_list" => {
                let h = text_opt(args, "harness", false).unwrap_or_else(|| self.default_harness());
                Ok(self.model_list_text(&h, text_opt(args, "search", false).as_deref()).await)
            }
            "account_limits" => {
                let accounts = self.db.accounts().map_err(msg)?;
                let limits = self.account_limits().map_err(msg)?;
                let bots = self.db.bots().map_err(msg)?;
                let mut out: Vec<String> = accounts
                    .iter()
                    .map(|a| {
                        let users: Vec<&str> = bots
                            .iter()
                            .filter(|b| b.account.as_deref() == Some(a.name.as_str()))
                            .map(|b| b.name.as_str())
                            .collect();
                        format!(
                            "- {} ({}, {}): used by {}",
                            a.name,
                            a.harness,
                            if a.kind.is_empty() { "login" } else { &a.kind },
                            if users.is_empty() { "no agent".to_string() } else { users.join(", ") }
                        )
                    })
                    .collect();
                out.push("Limits last seen:".into());
                if limits.is_empty() {
                    out.push("- none reported yet".into());
                }
                for l in &limits {
                    out.push(format!(
                        "- {} {}: {}{}{}",
                        l.harness,
                        if l.account.is_empty() { "default sign-in" } else { &l.account },
                        if l.limited { "LIMITED" } else { "ok" },
                        l.used_percent.map(|p| format!(", {p:.0}% used")).unwrap_or_default(),
                        l.resets_at.map(|t| format!(", resets {}", when(t))).unwrap_or_default()
                    ));
                }
                Ok(out.join("\n"))
            }
            "fleet_workers" => {
                let only = match text_opt(args, "bot", false) {
                    Some(b) => Some(self.find_bot(&b)?.id),
                    None => None,
                };
                let all = args.get("all").and_then(Value::as_bool).unwrap_or(false);
                let workers = self.list_workers(only.as_deref()).map_err(msg)?;
                let lines: Vec<String> = workers
                    .iter()
                    .filter(|w| all || matches!(w.status.as_str(), "working" | "waiting" | "starting"))
                    .map(|w| {
                        format!(
                            "- {} ({}) of {}: {} on {}{}; task: {}",
                            w.name,
                            w.id,
                            bot_name(&w.bot_id),
                            w.status,
                            w.branch,
                            w.pr_url.as_ref().map(|u| format!(", PR {u}")).unwrap_or_default(),
                            one_line(&w.task.chars().take(160).collect::<String>())
                        )
                    })
                    .collect();
                Ok(if lines.is_empty() { "No workers running.".into() } else { lines.join("\n") })
            }
            "cards_pending" => {
                let cards = self.pending_card_list().map_err(msg)?;
                if cards.is_empty() {
                    return Ok("Nothing is waiting for the owner.".into());
                }
                Ok(cards
                    .iter()
                    .map(|c| {
                        let what = match &c.block {
                            Some(Block::Approval { intent, .. }) => intent.clone(),
                            Some(Block::Decision { question, .. }) => question.clone(),
                            Some(other) => serde_json::to_value(other)
                                .ok()
                                .and_then(|v| v["type"].as_str().map(str::to_string))
                                .unwrap_or_default(),
                            None => String::new(),
                        };
                        format!(
                            "- {} from {} ({}): {}",
                            c.kind,
                            bot_name(&c.bot_id),
                            when(c.created_at),
                            one_line(&what.chars().take(200).collect::<String>())
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("\n"))
            }
            "bot_memory_read" => {
                let bot = self.find_bot(&text_arg(args, "bot")?)?;
                if text_opt(args, "file", false).as_deref() == Some("list") {
                    let files = self.memory_files(&bot.id).map_err(msg)?;
                    return Ok(files
                        .iter()
                        .map(|f| {
                            format!("- {}{} ({} bytes)", f.name, if f.main { " (main)" } else { "" }, f.size)
                        })
                        .collect::<Vec<_>>()
                        .join("\n"));
                }
                let text = self.memory_file_read(&bot.id, file_name(args)?.as_deref()).map_err(msg)?;
                Ok(if text.trim().is_empty() { format!("{}'s memory is empty.", bot.name) } else { text })
            }
            "project_status" => {
                let p = self.find_project(&text_arg(args, "project")?)?;
                let st = self.project_status(&p.id).await.map_err(msg)?;
                Ok(format!(
                    "{} on {}{}: {} ahead, {} behind, {} changed files, {} worktrees.",
                    p.name,
                    st.branch,
                    st.upstream.as_ref().map(|u| format!(" (tracks {u})")).unwrap_or_default(),
                    st.ahead,
                    st.behind,
                    st.changed,
                    st.worktrees.len()
                ))
            }
            other => Err(format!("unknown tool {other}")),
        }
    }

    /// A change tool's call, read into an `Op` with every name resolved to an id.
    pub(super) fn manage_op_more(&self, name: &str, args: &Value) -> Result<Option<Op>, String> {
        let bot_id = || -> Result<String, String> { Ok(self.find_bot(&text_arg(args, "bot")?)?.id) };
        let routine_id = || -> Result<String, String> {
            let key = text_arg(args, "routine")?;
            let all = self.db.routines(None).map_err(msg)?;
            super::pick("routine", &key, all, |r| &r.id, |r| &r.name).map(|r| r.id)
        };
        Ok(Some(match name {
            "library_skill_add" => {
                let name = crate::library::slug(&text_arg(args, "name")?);
                let text = args.get("text").and_then(Value::as_str).unwrap_or("").to_string();
                let item_id = self
                    .library_items()
                    .map_err(msg)?
                    .into_iter()
                    .find(|i| i.kind == "skill" && i.source == "library" && i.name == name)
                    .map(|i| i.id);
                Op::LibrarySkill {
                    item_id,
                    text: crate::library::to_skill_md(&name, &text),
                    name,
                    bot_ids: self.bot_ids(args)?,
                }
            }
            "library_mcp_add" => Op::LibraryMcp {
                server: McpServer {
                    name: text_arg(args, "name")?,
                    command: text_opt(args, "command", false).unwrap_or_default(),
                    url: text_opt(args, "url", false).unwrap_or_default(),
                    enabled: true,
                    headers: vec![],
                    env: vec![],
                    oauth: String::new(),
                },
                bot_ids: self.bot_ids(args)?,
            },
            "library_give" => {
                let item = self.find_item(&text_arg(args, "item")?)?;
                Op::LibraryGive {
                    item_id: item.id,
                    kind: item.kind,
                    bot_id: bot_id()?,
                    on: args.get("on").and_then(Value::as_bool).ok_or("missing `on`")?,
                }
            }
            "library_delete" => Op::LibraryDelete { item_id: self.find_item(&text_arg(args, "item")?)?.id },
            "bot_tool_rule" => Op::ToolRule {
                bot_id: bot_id()?,
                tool: text_arg(args, "tool")?,
                rule: text_arg(args, "rule")?,
            },
            "routine_update" => Op::RoutineUpdate {
                id: routine_id()?,
                name: super::name_opt(args)?,
                prompt: text_opt(args, "prompt", false),
                triggers: match args.get("triggers") {
                    Some(v) if !v.is_null() => Some(
                        serde_json::from_value(v.clone()).map_err(|e| format!("not valid triggers: {e}"))?,
                    ),
                    _ => None,
                },
                active: args.get("active").and_then(Value::as_bool),
            },
            "routine_run" => Op::RoutineRun { id: routine_id()? },
            "routine_delete" => Op::RoutineDelete { id: routine_id()? },
            "budget_set" => {
                let (scope, scope_id, _) = self.scope_of(args)?;
                let cap = |k: &str| args.get(k).and_then(Value::as_f64).filter(|v| *v > 0.0);
                Op::BudgetSet {
                    scope,
                    scope_id,
                    daily_usd: cap("daily_usd"),
                    monthly_usd: cap("monthly_usd"),
                }
            }
            "fleet_worker_stop" => {
                let key = text_arg(args, "worker")?;
                let all = self.list_workers(None).map_err(msg)?;
                Op::WorkerStop { id: super::pick("worker", &key, all, |w| &w.id, |w| &w.name)?.id }
            }
            "bot_memory_write" => Op::MemoryWrite {
                bot_id: bot_id()?,
                file: file_name(args)?,
                text: args.get("text").and_then(Value::as_str).unwrap_or("").to_string(),
            },
            _ => return Ok(None),
        }))
    }

    /// What these changes may never do. `Ok(None)` for an op that is not one of them.
    pub(super) fn check_more(&self, op: &Op) -> Result<Option<()>, String> {
        let not_main = |id: &str| match self.db.bot(id) {
            Ok(b) if b.kind == BotKind::Main => {
                Err("not on yourself; the owner does that in your Settings tab".to_string())
            }
            Ok(_) => Ok(()),
            Err(e) => Err(e.message),
        };
        let routine_bot = |id: &str| -> Result<Routine, String> {
            let r = self.db.routine(id).map_err(msg)?;
            not_main(&r.bot_id)?;
            Ok(r)
        };
        match op {
            Op::LibrarySkill { name, text, bot_ids, .. } => {
                for b in bot_ids {
                    not_main(b)?;
                }
                if !crate::library::skill_name_ok(name) {
                    return Err("a skill's name is lower case letters, digits and -".into());
                }
                if text.len() > MAX_FILE {
                    return Err("that skill is too long".into());
                }
            }
            Op::LibraryMcp { server, bot_ids } => {
                for b in bot_ids {
                    not_main(b)?;
                }
                let name_ok = !server.name.is_empty()
                    && server.name.len() <= 40
                    && server.name != "bosun"
                    && server.name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
                if !name_ok {
                    return Err("an MCP server's name is letters, digits, - and _".into());
                }
                if server.command.is_empty() == server.url.is_empty() {
                    return Err("give a command or a URL (one of them)".into());
                }
                if server.command.chars().any(|c| c.is_control()) || server.url.chars().any(char::is_control)
                {
                    return Err("one line, please".into());
                }
            }
            Op::LibraryGive { item_id, bot_id, .. } => {
                not_main(bot_id)?;
                self.library_item(item_id).map_err(msg)?;
            }
            Op::LibraryDelete { item_id } => {
                if self.library_item(item_id).map_err(msg)?.kind == "tool" {
                    return Err("a tool is not deleted: the owner removes it in Settings, Tools".into());
                }
            }
            Op::ToolRule { bot_id, tool, rule } => {
                not_main(bot_id)?;
                if !matches!(rule.as_str(), "allow" | "block" | "clear") {
                    return Err("a rule is allow, block or clear".into());
                }
                if tool.len() > MAX_RULE || tool.chars().any(char::is_control) {
                    return Err("a tool rule is one short line".into());
                }
            }
            Op::RoutineUpdate { id, prompt, triggers, .. } => {
                let r = routine_bot(id)?;
                if let Some(t) = triggers {
                    if r.triggers.iter().any(owner_trigger) {
                        return Err("that routine has a watch or webhook the owner set; its triggers are theirs to change".into());
                    }
                    if t.is_empty() {
                        return Err("a routine needs at least one trigger".into());
                    }
                    if t.iter().any(owner_trigger) {
                        return Err("you can give cron, at, deadline and github triggers only".into());
                    }
                }
                if prompt.as_ref().is_some_and(|p| p.len() > MAX_INSTRUCTIONS) {
                    return Err("that prompt is too long".into());
                }
            }
            Op::RoutineRun { id } | Op::RoutineDelete { id } => {
                routine_bot(id)?;
            }
            Op::BudgetSet { scope, scope_id, .. } => match scope.as_str() {
                "bot" => {
                    self.db.bot(scope_id).map_err(msg)?;
                }
                "project" => {
                    self.db.project(scope_id).map_err(msg)?;
                }
                _ => return Err("a budget is for an agent or a project".into()),
            },
            Op::WorkerStop { id } => {
                self.list_workers(None)
                    .map_err(msg)?
                    .iter()
                    .find(|w| &w.id == id)
                    .ok_or("that worker is gone")?;
            }
            Op::MemoryWrite { bot_id, text, .. } => {
                not_main(bot_id)?;
                if text.len() > MAX_FILE {
                    return Err("that is too long for a memory".into());
                }
            }
            _ => return Ok(None),
        }
        Ok(Some(()))
    }

    /// The card for these changes: one line, and exactly what will happen.
    pub(super) fn describe_more(
        &self,
        op: &Op,
        who: &dyn Fn(&str) -> Result<String, String>,
    ) -> Result<Option<(String, String)>, String> {
        let bot_name = |id: &str| self.db.bot(id).map(|b| shown(&b.name)).unwrap_or_default();
        let routine = |id: &str| self.db.routine(id).map_err(msg);
        Ok(Some(match op {
            Op::LibrarySkill { item_id, name, text, bot_ids } => {
                let mut lines = vec![];
                if let Some(id) = item_id {
                    let users = self.library_item(id).and_then(|i| self.item_bots(&i)).map_err(msg)?;
                    if !users.is_empty() {
                        lines.push(format!(
                            "Every agent that has it gets the new text:\n{}",
                            names_of(&users, who)?
                        ));
                    }
                }
                if !bot_ids.is_empty() {
                    lines.push(format!("Given to:\n{}", names_of(bot_ids, who)?));
                }
                lines.push(format!("The whole skill:\n{text}"));
                (
                    if item_id.is_some() {
                        format!("Change the skill {name} in the library")
                    } else if bot_ids.is_empty() {
                        format!("Add the skill {name} to the library")
                    } else {
                        format!(
                            "Add the skill {name} to the library and give it to {}",
                            bot_ids.iter().map(|b| bot_name(b)).collect::<Vec<_>>().join(", ")
                        )
                    },
                    lines.join("\n"),
                )
            }
            Op::LibraryMcp { server, bot_ids } => (
                if bot_ids.is_empty() {
                    format!("Add the MCP server {} to the library", server.name)
                } else {
                    format!(
                        "Add the MCP server {} and give it to {}",
                        server.name,
                        bot_ids.iter().map(|b| bot_name(b)).collect::<Vec<_>>().join(", ")
                    )
                },
                format!(
                    "{}{}",
                    if bot_ids.is_empty() {
                        String::new()
                    } else {
                        format!("Given to:\n{}\n", names_of(bot_ids, who)?)
                    },
                    if server.url.is_empty() {
                        format!(
                            "Runs this command on this computer whenever an agent that has it works:\n{}",
                            server.command
                        )
                    } else {
                        format!("Connects to: {}", server.url)
                    }
                ),
            ),
            Op::LibraryGive { item_id, kind, bot_id, on } => {
                let item = self.library_item(item_id).map_err(msg)?;
                let what = match kind.as_str() {
                    "mcp" => format!("the MCP server {}", item.name),
                    "tool" => format!("the tool {}", item.name),
                    _ => format!("the skill {}", item.name),
                };
                let extra = match (&item.mcp, on) {
                    (Some(m), true) if m.url.is_empty() => {
                        format!(
                            "\nRuns this command on this computer whenever the agent works:\n{}",
                            m.command
                        )
                    }
                    (Some(m), true) => format!("\nConnects to: {}", m.url),
                    _ => String::new(),
                };
                (
                    if *on {
                        format!("Give {} {what}", bot_name(bot_id))
                    } else {
                        format!("Take {what} from {}", bot_name(bot_id))
                    },
                    format!("{}{extra}", who(bot_id)?),
                )
            }
            Op::LibraryDelete { item_id } => {
                let item = self.library_item(item_id).map_err(msg)?;
                let users = self.item_bots(&item).map_err(msg)?;
                (
                    format!("Delete {} from the library", item.name),
                    format!(
                        "{} {} ({}){}\nEvery agent that has it loses it. This cannot be undone.",
                        if item.kind == "mcp" { "MCP server" } else { "Skill" },
                        item.name,
                        item.id,
                        if users.is_empty() {
                            String::new()
                        } else {
                            format!("\nUsed by:\n{}", names_of(&users, who)?)
                        }
                    ),
                )
            }
            Op::ToolRule { bot_id, tool, rule } => (
                match rule.as_str() {
                    "allow" => format!("Let {} use {tool} without asking", bot_name(bot_id)),
                    "block" => format!("Block {tool} for {}", bot_name(bot_id)),
                    _ => format!("Clear {}'s rule for {tool}", bot_name(bot_id)),
                },
                format!(
                    "{}{}",
                    who(bot_id)?,
                    if rule == "allow" {
                        "\nIt will use this tool without asking you, from now on."
                    } else {
                        ""
                    }
                ),
            ),
            Op::RoutineUpdate { id, name, prompt, triggers, active } => {
                let r = routine(id)?;
                let mut lines = vec![format!("Routine {} ({}) of {}", shown(&r.name), r.id, who(&r.bot_id)?)];
                if let Some(n) = name {
                    lines.push(format!("New name: {n}"));
                }
                if let Some(t) = triggers {
                    lines.push(format!(
                        "Starts on: {}",
                        t.iter().map(trigger_line).collect::<Vec<_>>().join("; ")
                    ));
                }
                if let Some(a) = active {
                    lines.push(if *a { "Resumed".into() } else { "Paused".into() });
                }
                if let Some(p) = prompt {
                    lines.push(format!("What it is told each time:\n{p}"));
                }
                (format!("Change the routine {}", shown(&r.name)), lines.join("\n"))
            }
            Op::RoutineRun { id } => {
                let r = routine(id)?;
                (
                    format!("Run the routine {} now", shown(&r.name)),
                    format!("{}\nWhat it is told:\n{}", who(&r.bot_id)?, r.prompt),
                )
            }
            Op::RoutineDelete { id } => {
                let r = routine(id)?;
                (
                    format!("Delete the routine {}", shown(&r.name)),
                    format!(
                        "{} ({}) of {}\nIts run history goes too. This cannot be undone.",
                        shown(&r.name),
                        r.id,
                        who(&r.bot_id)?
                    ),
                )
            }
            Op::BudgetSet { scope, scope_id, daily_usd, monthly_usd } => {
                let name = if scope == "bot" {
                    bot_name(scope_id)
                } else {
                    self.db.project(scope_id).map(|p| shown(&p.name)).unwrap_or_default()
                };
                let cap = |v: &Option<f64>| v.map(money).unwrap_or_else(|| "no cap".into());
                (
                    format!("Set the budget of the {scope} {name}"),
                    format!("Daily: {}\nMonthly: {}", cap(daily_usd), cap(monthly_usd)),
                )
            }
            Op::WorkerStop { id } => {
                let w = self.list_workers(None).map_err(msg)?.into_iter().find(|w| &w.id == id);
                let name = w.as_ref().map(|w| shown(&w.name)).unwrap_or_default();
                (
                    format!("Stop the worker {name}"),
                    format!(
                        "Worker {name} ({id}){}\nIts branch and worktree stay.",
                        w.map(|w| format!(" of {}", bot_name(&w.bot_id))).unwrap_or_default()
                    ),
                )
            }
            Op::MemoryWrite { bot_id, file, text } => (
                format!(
                    "Rewrite {}'s memory{}",
                    bot_name(bot_id),
                    file.as_ref().map(|f| format!(" file {f}")).unwrap_or_default()
                ),
                format!("{}\nThe whole new text:\n{text}", who(bot_id)?),
            ),
            _ => return Ok(None),
        }))
    }

    /// Make one of these changes. `Ok(None)` for an op that is not one of them.
    pub(super) async fn run_more(self: &std::sync::Arc<Self>, op: &Op) -> Result<Option<String>, String> {
        let bot = |id: &str| self.db.bot(id).map_err(msg);
        Ok(Some(match op.clone() {
            Op::LibrarySkill { item_id, name, text, bot_ids } => {
                let (item, added) = match &item_id {
                    Some(id) => (self.library_skill_write(Some(id), None, &text, &[]).map_err(msg)?, false),
                    None => self.library_skill_add(&name, &text).map_err(msg)?,
                };
                let given = self.give_and_note(&item, &bot_ids)?;
                format!(
                    "{} the skill {} in the library{}.",
                    if added {
                        "Added"
                    } else if item_id.is_some() {
                        "Changed"
                    } else {
                        "Reused"
                    },
                    item.name,
                    given
                )
            }
            Op::LibraryMcp { server, bot_ids } => {
                let (item, added) = self.library_mcp_add(server, &[], false).map_err(msg)?;
                let given = self.give_and_note(&item, &bot_ids)?;
                format!(
                    "{} the MCP server {} in the library{}. A token it needs the owner adds in Settings, Library, MCP servers.",
                    if added { "Added" } else { "Reused" },
                    item.name,
                    given
                )
            }
            Op::LibraryGive { item_id, bot_id, on, .. } => {
                let item = self.library_item(&item_id).map_err(msg)?;
                if on {
                    let given = self.give_and_note(&item, std::slice::from_ref(&bot_id))?;
                    if given.is_empty() {
                        format!("{} has {} already.", bot(&bot_id)?.name, item.name)
                    } else {
                        format!("{} has {} from its next turn.", bot(&bot_id)?.name, item.name)
                    }
                } else {
                    self.library_toggle(&item_id, &bot_id, false).map_err(msg)?;
                    if item_id.starts_with("tool:") {
                        self.hub.changed("localtools");
                    }
                    format!("Took {} from {}.", item.name, bot(&bot_id)?.name)
                }
            }
            Op::LibraryDelete { item_id } => {
                let item = self.library_item(&item_id).map_err(msg)?;
                self.library_delete(&item_id).map_err(msg)?;
                format!("Deleted {} from the library.", item.name)
            }
            Op::ToolRule { bot_id, tool, rule } => {
                if rule == "clear" {
                    self.db.remove_approval_rule(&bot_id, &tool).map_err(msg)?;
                } else {
                    self.db.set_approval_rule(&bot_id, &tool, &rule, self.now()).map_err(msg)?;
                }
                self.hub.changed("bots");
                format!("{}'s rule for {tool} is now: {rule}.", bot(&bot_id)?.name)
            }
            Op::RoutineUpdate { id, name, prompt, triggers, active } => {
                let mut patch = json!({});
                if let Some(n) = name {
                    patch["name"] = json!(n);
                }
                if let Some(p) = prompt {
                    patch["prompt"] = json!(p);
                }
                if let Some(t) = triggers {
                    patch["triggers"] = json!(t);
                }
                if let Some(a) = active {
                    patch["active"] = json!(a);
                }
                let r = self.update_routine(&id, &patch).map_err(msg)?;
                format!("The routine {} is changed{}.", r.name, if r.active { "" } else { " (paused)" })
            }
            Op::RoutineRun { id } => {
                let run = self.run_routine_now(&id, false).map_err(msg)?;
                format!("Started the routine; run {}.", run.id)
            }
            Op::RoutineDelete { id } => {
                let name = self.db.routine(&id).map(|r| r.name).unwrap_or_default();
                self.delete_routine(&id).map_err(msg)?;
                format!("Deleted the routine {name}.")
            }
            Op::BudgetSet { scope, scope_id, daily_usd, monthly_usd } => {
                let st = self
                    .set_budget(crate::usage::BudgetP { scope, scope_id, daily_usd, monthly_usd })
                    .map_err(msg)?;
                format!(
                    "Budget set. Spent so far: {} today, {} this month.",
                    money(st.today_usd),
                    money(st.month_usd)
                )
            }
            Op::WorkerStop { id } => {
                self.stop_worker(&id).map_err(msg)?;
                "Stopped the worker. Its branch stays.".to_string()
            }
            Op::MemoryWrite { bot_id, file, text } => {
                self.memory_file_write(&bot_id, file.as_deref(), &text).map_err(msg)?;
                format!("Rewrote {}'s memory.", bot(&bot_id)?.name)
            }
            _ => return Ok(None),
        }))
    }

    /// A library item by id or name.
    fn find_item(&self, key: &str) -> Result<LibraryItem, String> {
        super::pick("library item", key, self.library_items().map_err(msg)?, |i| &i.id, |i| &i.name)
    }

    /// `bots`: names or ids, as ids.
    fn bot_ids(&self, args: &Value) -> Result<Vec<String>, String> {
        let names: Vec<String> = match args.get("bots") {
            None | Some(Value::Null) => vec![],
            Some(v) => serde_json::from_value(v.clone())
                .map_err(|_| "`bots` must be a list of agent names".to_string())?,
        };
        let mut ids: Vec<String> = vec![];
        for n in names {
            let id = self.find_bot(&n)?.id;
            if !ids.contains(&id) {
                ids.push(id);
            }
        }
        Ok(ids)
    }

    /// Give an item to bots that lack it, with a line in the owner's chat with Bosun for each:
    /// "Added X to Y · Undo". What to add to the answer: " and gave it to A, B", or "".
    fn give_and_note(&self, item: &LibraryItem, bot_ids: &[String]) -> Result<String, String> {
        let mut names = vec![];
        let chat = self.main_bot().map(|b| b.chat_id);
        for b in bot_ids {
            let bot = self.db.bot(b).map_err(msg)?;
            let now = self.library_item(&item.id).map_err(msg)?;
            if now.assign == "all" || now.bot_ids.contains(b) {
                continue;
            }
            self.library_toggle(&item.id, b, true).map_err(msg)?;
            if let Some(chat) = &chat {
                self.post_message(
                    chat,
                    Role::System,
                    None,
                    vec![Block::LibraryAdded {
                        item_id: item.id.clone(),
                        kind: item.kind.clone(),
                        name: item.name.clone(),
                        bot_id: bot.id.clone(),
                        bot_name: bot.name.clone(),
                        undone: false,
                    }],
                )
                .map_err(msg)?;
            }
            names.push(bot.name);
        }
        Ok(if names.is_empty() { String::new() } else { format!(" and gave it to {}", names.join(", ")) })
    }
}
