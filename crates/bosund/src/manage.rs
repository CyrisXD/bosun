//! The main bot: one bot per host that looks after Bosun itself for the owner. It has tools no
//! other bot has: list everything, and add, change and remove projects, bots and groups.
//!
//! The rules are kept here, in the daemon, not in the bot's prompt:
//! - Only the main bot has these tools, and only in its own chat with the owner.
//! - Making and changing bots and groups runs at once in a turn the owner's own message started
//!   (or their answer to a card asked in such a turn). A turn anything else started (a routine)
//!   asks with a card first.
//! - Removing anything, and adding a project, always asks with a card that says exactly what
//!   happens. Nothing remembers a yes.
//! - No other bot can message it or hand it work, and it cannot be in a group.
//! - What is asked for is resolved to ids before the card is shown, and the card runs exactly
//!   that: a rename in between cannot point it at something else.
//! - It cannot touch approval modes, vault access, budgets, accounts or a project's scripts, and
//!   it cannot change or delete itself.

use std::sync::Arc;

use bosun_proto::*;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::Daemon;
use crate::db::Card;
use crate::turns::{TurnCtx, TurnSpec};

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

/// Longest instructions the main bot may give a bot.
const MAX_INSTRUCTIONS: usize = 20_000;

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
        colour: Option<String>,
    },
    BotUpdate {
        id: String,
        name: Option<String>,
        instructions: Option<String>,
        colour: Option<String>,
        harness: Option<String>,
        model: Option<String>,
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
}

impl Op {
    /// What always waits for the owner, whoever started the turn: removing (it cannot be undone)
    /// and adding a project (it lets agents work in a folder and trusts it for Claude Code).
    fn always_asks(&self) -> bool {
        matches!(
            self,
            Op::ProjectAdd { .. } | Op::ProjectRemove { .. } | Op::BotDelete { .. } | Op::GroupDelete { .. }
        )
    }
}

const TOOLS: [&str; 11] = [
    "fleet_list",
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
    TOOLS.contains(&name)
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

/// The tools only the main bot is given.
pub fn tool_defs() -> Vec<Value> {
    let colour = s("cyan, teal, blue, violet, lavender, pink, indigo or coral.");
    let names = json!({ "type": "array", "items": { "type": "string" }, "description": "Bot names or ids, 2 to 10." });
    vec![
        tool(
            "fleet_list",
            "List everything in Bosun on this computer: projects with their managers and workers, bots, automations \
             and groups, with ids, status and what needs the owner. Call it before you change anything; never guess a name.",
            json!({}),
            &[],
        ),
        tool(
            "project_add",
            "Add a folder on this computer as a project. It gets a project manager bot of its own. Always asks the owner \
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
            "Create a bot: `personal` (a general assistant) or `automation` (runs routines on schedules and events, has a \
             computer of its own). Give an automation its routines with bot_routine_add.",
            json!({ "name": s("The bot's name."), "kind": { "type": "string", "enum": ["personal", "automation"] },
                "instructions": s("What the bot is for and how it should work, in full."),
                "template": s("Instead of instructions: researcher, assistant, watcher or daily-report."),
                "harness": s("claude or codex. Defaults to the owner's default."), "model": s("Model name. Leave out for the default."),
                "colour": colour }),
            &["name", "kind"],
        ),
        tool(
            "bot_update",
            "Change a bot's name, instructions, colour, agent or model. Works on project managers too. Not on yourself.",
            json!({ "bot": s("Bot name or id."), "name": s("New name."), "instructions": s("The whole new instructions."),
                "colour": colour, "harness": s("claude or codex."), "model": s("Model name; empty for the default.") }),
            &["bot"],
        ),
        tool(
            "bot_delete",
            "Delete a personal or automation bot with its chat, memory, items and routines. Always asks the owner with a \
             card first: call it, then end your turn; what happened arrives as a new message.",
            json!({ "bot": s("Bot name or id.") }),
            &["bot"],
        ),
        tool(
            "group_create",
            "Create a group chat of several bots.",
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
            "Delete a group chat and its shared memory. The bots stay. Always asks the owner with a card first: call it, \
             then end your turn; what happened arrives as a new message.",
            json!({ "group": s("Group name or id.") }),
            &["group"],
        ),
        tool(
            "bot_routine_add",
            "Give another bot a routine: a prompt it gets whenever a trigger fires. Triggers and filters are as in routine_create.",
            json!({ "bot": s("Bot name or id."), "name": s("Short name."), "prompt": s("What the bot should do when it fires."),
                "triggers": { "type": "array", "items": { "type": "object" } },
                "filters": { "type": "array", "items": { "type": "string" } },
                "in_chat": { "type": "boolean" }, "remember_items": { "type": "boolean" },
                "active": { "type": "boolean", "description": "Start it running (default) or paused." } }),
            &["bot", "name", "prompt", "triggers"],
        ),
    ]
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
        .find(|(name, hex)| *name == key || *hex == key)
        .map(|(_, hex)| Some(hex.to_string()))
        .ok_or_else(|| format!("no colour {raw:?}; pick one of: {}", PALETTE.map(|(n, _)| n).join(", ")))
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
        pick("bot", key, self.db.bots().map_err(msg)?, |b| &b.id, |b| &b.name)
    }

    fn find_group(&self, key: &str) -> Result<Group, String> {
        pick("group", key, self.list_groups().map_err(msg)?, |g| &g.id, |g| &g.name)
    }

    fn member_ids(&self, args: &Value) -> Result<Vec<String>, String> {
        let names: Vec<String> = serde_json::from_value(args.get("members").cloned().unwrap_or(Value::Null))
            .map_err(|_| "`members` must be a list of bot names".to_string())?;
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
            return Err("only the owner's main bot has this tool".into());
        }
        if ctx.chat_id != me.chat_id {
            return Err("this works only in your own chat with the owner".into());
        }
        if name == "fleet_list" {
            return self.fleet_list();
        }
        let op = self.manage_op(name, args)?;
        self.check_op(&op)?;
        if op.always_asks() || !ctx.from_owner {
            let (intent, details) = self.describe_op(&op)?;
            let payload = json!({ "intent": intent, "op": op });
            self.post_card(ctx, "manage", payload, |id, expires_at| Block::Approval {
                card_id: id.into(),
                tool: String::new(),
                intent: intent.clone(),
                preview: details,
                decision: None,
                expires_at,
            })
            .map_err(msg)?;
            return Ok(format!(
                "Asked the owner to approve: {intent}. Nothing has changed yet. What happens arrives as a new message; \
                 end your turn unless you have other work."
            ));
        }
        self.run_op(&op).await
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
                        .to_string_lossy()
                        .to_string()
                },
                name: text_opt(args, "name", false),
                init_git: args.get("init_git").and_then(Value::as_bool).unwrap_or(false),
            },
            "project_update" => Op::ProjectUpdate {
                id: self.find_project(&text_arg(args, "project")?)?.id,
                name: text_opt(args, "name", false),
                colour: colour_of(args)?,
                default_branch: text_opt(args, "default_branch", false),
            },
            "project_remove" => Op::ProjectRemove { id: self.find_project(&text_arg(args, "project")?)?.id },
            "bot_create" => Op::BotCreate {
                name: text_arg(args, "name")?,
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
                colour: colour_of(args)?,
            },
            "bot_update" => Op::BotUpdate {
                id: self.find_bot(&text_arg(args, "bot")?)?.id,
                name: text_opt(args, "name", false),
                instructions: text_opt(args, "instructions", true),
                colour: colour_of(args)?,
                harness: text_opt(args, "harness", false),
                model: text_opt(args, "model", true),
            },
            "bot_delete" => Op::BotDelete { id: self.find_bot(&text_arg(args, "bot")?)?.id },
            "group_create" => {
                Op::GroupCreate { name: text_arg(args, "name")?, bot_ids: self.member_ids(args)? }
            }
            "group_update" => Op::GroupUpdate {
                id: self.find_group(&text_arg(args, "group")?)?.id,
                name: text_opt(args, "name", false),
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
                let routine: RoutineCreate =
                    serde_json::from_value(p).map_err(|e| format!("not a valid routine: {e}"))?;
                Op::RoutineAdd { routine }
            }
            other => return Err(format!("unknown tool {other}")),
        })
    }

    /// What a change may never do, whoever asked. Checked when it is asked for and again when it runs.
    fn check_op(&self, op: &Op) -> Result<(), String> {
        let not_main = |id: &str, what: &str| match self.db.bot(id) {
            Ok(b) if b.kind == BotKind::Main => {
                Err(format!("you cannot {what} yourself; the owner does that in your Settings tab"))
            }
            Ok(_) => Ok(()),
            Err(e) => Err(e.message),
        };
        let harness_ok = |h: &Option<String>| match h {
            Some(h) if !self.harness_names().contains(&h.as_str()) => {
                Err(format!("no agent called {h:?}; use one of: {}", self.harness_names().join(", ")))
            }
            _ => Ok(()),
        };
        match op {
            Op::BotCreate { kind, harness, instructions, template, .. } => {
                if !matches!(kind, BotKind::Personal | BotKind::Automation) {
                    return Err("you can create personal and automation bots only".into());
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
            Op::BotUpdate { id, harness, instructions, .. } => {
                not_main(id, "change")?;
                if instructions.as_ref().is_some_and(|i| i.len() > MAX_INSTRUCTIONS) {
                    return Err("those instructions are too long".into());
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
                if routine.approval_mode.is_some() {
                    return Err("a routine's approval mode is the owner's to set".into());
                }
                not_main(&routine.bot_id, "give a routine to")
            }
            Op::ProjectAdd { .. }
            | Op::ProjectUpdate { .. }
            | Op::ProjectRemove { .. }
            | Op::GroupCreate { .. }
            | Op::GroupUpdate { .. }
            | Op::GroupDelete { .. } => Ok(()),
        }
    }

    /// The card's one line and what stands under it: exactly what will happen.
    fn describe_op(&self, op: &Op) -> Result<(String, String), String> {
        let bot = |id: &str| self.db.bot(id).map(|b| b.name).map_err(msg);
        let names = |ids: &[String]| -> String {
            ids.iter().filter_map(|id| self.db.bot(id).ok()).map(|b| b.name).collect::<Vec<_>>().join(", ")
        };
        let mut changes: Vec<String> = vec![];
        let mut change = |label: &str, v: &Option<String>| {
            if let Some(v) = v {
                changes.push(if v.chars().count() > 80 {
                    format!("{label}: {} characters", v.chars().count())
                } else {
                    format!("{label}: {v}")
                });
            }
        };
        Ok(match op {
            Op::ProjectAdd { path, name, init_git } => (
                format!("Add the folder {path} as a project"),
                format!(
                    "{}It gets a project manager, and agents may then work in that folder.{}",
                    name.as_ref().map(|n| format!("Named {n}. ")).unwrap_or_default(),
                    if *init_git { " A git repo is started there if it has none." } else { "" }
                ),
            ),
            Op::ProjectUpdate { id, name, colour, default_branch } => {
                change("Name", name);
                change("Colour", colour);
                change("Default branch", default_branch);
                (format!("Change the project {}", self.db.project(id).map_err(msg)?.name), changes.join("\n"))
            }
            Op::ProjectRemove { id } => {
                let p = self.db.project(id).map_err(msg)?;
                let manager = self.db.project_bot(id).map_err(msg)?.map(|b| b.name).unwrap_or_default();
                (
                    format!("Remove the project {}", p.name),
                    format!(
                        "Its manager {manager}, the chat with it, its items and its routines are deleted, and its running \
                         workers stop. The files in {} stay. This cannot be undone.",
                        p.path
                    ),
                )
            }
            Op::BotCreate { name, kind, instructions, template, harness, model, .. } => {
                change("Instructions", instructions);
                change("Template", template);
                change("Agent", harness);
                change("Model", model);
                let kind = if *kind == BotKind::Automation { "automation" } else { "bot" };
                (format!("Create the {kind} {name}"), changes.join("\n"))
            }
            Op::BotUpdate { id, name, instructions, colour, harness, model } => {
                change("Name", name);
                change("Instructions", instructions);
                change("Colour", colour);
                change("Agent", harness);
                change("Model", model);
                (format!("Change the bot {}", bot(id)?), changes.join("\n"))
            }
            Op::BotDelete { id } => (
                format!("Delete the bot {}", bot(id)?),
                "Its chat, memory, items and routines are deleted, and its computer if it has one. This cannot be undone.".into(),
            ),
            Op::GroupCreate { name, bot_ids } => (format!("Create the group {name}"), format!("Members: {}", names(bot_ids))),
            Op::GroupUpdate { id, name, bot_ids } => {
                change("Name", name);
                if let Some(ids) = bot_ids {
                    changes.push(format!("Members: {}", names(ids)));
                }
                let g = self.list_groups().map_err(msg)?.into_iter().find(|g| &g.id == id).ok_or("that group is gone")?;
                (format!("Change the group {}", g.name), changes.join("\n"))
            }
            Op::GroupDelete { id } => {
                let g = self.list_groups().map_err(msg)?.into_iter().find(|g| &g.id == id).ok_or("that group is gone")?;
                (
                    format!("Delete the group {}", g.name),
                    "The group's chat and its shared memory are deleted. The bots in it stay. This cannot be undone.".into(),
                )
            }
            Op::RoutineAdd { routine } => (
                format!("Give {} the routine {}", bot(&routine.bot_id)?, routine.name),
                routine.prompt.chars().take(400).collect(),
            ),
        })
    }

    /// Make the change. Returns one line for the bot to pass on.
    pub async fn run_op(self: &Arc<Self>, op: &Op) -> Result<String, String> {
        self.check_op(op)?;
        match op.clone() {
            Op::ProjectAdd { path, name, init_git } => {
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
                    })
                    .map_err(msg)?;
                Ok(format!(
                    "Added the project {} ({}) at {}. Its manager is the bot {} ({}).",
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
            Op::BotCreate { name, kind, instructions, template, harness, model, colour } => {
                let bot = self
                    .create_bot(BotCreate {
                        name,
                        colour: colour.unwrap_or_else(|| self.spare_colour()),
                        kind,
                        instructions,
                        harness,
                        model,
                        account: None,
                        project_id: None,
                        template,
                        approval_mode: None,
                        hello: Some(false),
                    })
                    .map_err(msg)?;
                Ok(format!("Created the bot {} ({}).", bot.name, bot.id))
            }
            Op::BotUpdate { id, name, instructions, colour, harness, model } => {
                let bot = self
                    .update_bot(BotUpdate {
                        id,
                        name,
                        colour,
                        instructions,
                        harness,
                        model,
                        account: None,
                        project_id: None,
                        approval_mode: None,
                        settings: None,
                    })
                    .map_err(msg)?;
                Ok(format!("The bot {} is changed.", bot.name))
            }
            Op::BotDelete { id } => {
                let name = self.db.bot(&id).map_err(msg)?.name;
                self.delete_bot_whole(&id).await.map_err(msg)?;
                Ok(format!("Deleted the bot {name}."))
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
                match serde_json::from_value::<Op>(card.payload["op"].clone()) {
                    Ok(op) if still_main => match d.run_op(&op).await {
                        Ok(done) => format!("The owner approved it. {done}"),
                        Err(e) => format!("The owner approved it, but it could not be done: {e}"),
                    },
                    _ => "The owner approved it, but the request could not be read. Nothing was changed."
                        .to_string(),
                }
            };
            if d.db.bot(&card.bot_id).is_err() {
                return;
            }
            d.spawn_turn(TurnSpec {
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
                        "- {} ({}) [{}], agent {}{}{}",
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
        section("Bots", of_kind(BotKind::Personal));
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
        Ok(out.trim_end().to_string())
    }
}
