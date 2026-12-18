//! Tags in the owner's messages: `@Researcher` or `@Harbor` picked in the composer.
//!
//! The app sends each tag with `chat.send` as `{kind, id, label}`. The daemon checks it, keeps it
//! in the message as a `mention` block (the app draws `@label` as a chip), and tells every bot
//! that answers what was tagged: the bot's or project's id and name, and how to reach it. A
//! tagged project stands for its manager. A tag does not start a turn by itself: the bot in the
//! chat decides whether to ask (`bot_message`) or hand over (`hand_off`). In the main bot's chat
//! a tagged project is the owner saying where the work goes, so the main bot is told to pass it
//! to that project's manager. In a group, the members a message names still pick who answers.

use bosun_proto::{Block, Bot, BotKind, MentionRef};

use crate::Daemon;
use crate::error::{RpcErr, RpcResult};

/// A checked tag: what was tagged, and the bot that answers for it.
#[derive(Debug, Clone)]
pub struct Tagged {
    pub block: Block,
    /// The bot itself, or a project's manager (none when the project has no manager).
    pub bot: Option<Bot>,
    /// The project's path, for a project.
    pub path: Option<String>,
}

impl Daemon {
    /// Check the tags of a message: each names a bot or project that exists. Repeats are dropped.
    pub fn resolve_mentions(&self, refs: &[MentionRef]) -> RpcResult<Vec<Tagged>> {
        let mut out: Vec<Tagged> = vec![];
        for r in refs {
            let label = r.label.trim().trim_start_matches('@').to_string();
            if out.iter().any(|t| matches!(&t.block, Block::Mention { id, .. } if *id == r.id)) {
                continue;
            }
            let tagged = match r.kind.as_str() {
                "bot" => {
                    let bot = self
                        .db
                        .bot(&r.id)
                        .map_err(|_| RpcErr::invalid(format!("no agent {:?} to tag", r.id)))?;
                    let label = if label.is_empty() { bot.name.replace(' ', "") } else { label };
                    Tagged {
                        block: Block::Mention {
                            kind: "bot".into(),
                            id: bot.id.clone(),
                            name: bot.name.clone(),
                            label,
                        },
                        bot: Some(bot),
                        path: None,
                    }
                }
                "project" => {
                    let p = self
                        .db
                        .project(&r.id)
                        .map_err(|_| RpcErr::invalid(format!("no project {:?} to tag", r.id)))?;
                    let manager = self
                        .db
                        .bots()?
                        .into_iter()
                        .find(|b| b.kind == BotKind::Project && b.project_id.as_deref() == Some(&p.id));
                    let label = if label.is_empty() { p.name.replace(' ', "") } else { label };
                    Tagged {
                        block: Block::Mention {
                            kind: "project".into(),
                            id: p.id.clone(),
                            name: p.name.clone(),
                            label,
                        },
                        bot: manager,
                        path: Some(p.path),
                    }
                }
                other => {
                    return Err(RpcErr::invalid(format!(
                        "cannot tag a {other:?}: only an agent or a project"
                    )));
                }
            };
            out.push(tagged);
        }
        Ok(out)
    }
}

/// What the bot `me` is told about the tags in the owner's message. Empty when there are none.
pub fn mention_context(me: &Bot, tags: &[Tagged]) -> String {
    if tags.is_empty() {
        return String::new();
    }
    let mut lines = vec![];
    let mut projects_for_main = vec![];
    for t in tags {
        let Block::Mention { kind, id, name, label } = &t.block else { continue };
        let line = match (kind.as_str(), &t.bot) {
            ("bot", Some(b)) if b.id == me.id => format!("- @{label} is you."),
            ("bot", Some(b)) if b.kind == BotKind::Main => format!(
                "- @{label}: the agent {name} (id {id}), the owner's main agent. Only the owner talks to it: \
                 tell the owner what to ask it."
            ),
            ("bot", Some(_)) => format!(
                "- @{label}: the agent {name} (id {id}). Ask it with `bot_message` (to: \"{name}\") or give it \
                 work with `hand_off`."
            ),
            ("project", Some(m)) if m.id == me.id => {
                format!("- @{label}: your own project {name} (id {id}).")
            }
            ("project", Some(m)) => {
                if me.kind == BotKind::Main {
                    projects_for_main.push(m.name.clone());
                }
                format!(
                    "- @{label}: the project {name} (id {id}, at {}). Its manager is the agent {} (id {}): ask it \
                     with `bot_message` (to: \"{}\") or give it the work with `hand_off`.",
                    t.path.as_deref().unwrap_or("?"),
                    m.name,
                    m.id,
                    m.name
                )
            }
            ("project", None) => {
                format!("- @{label}: the project {name} (id {id}). It has no manager agent.")
            }
            _ => continue,
        };
        lines.push(line);
    }
    if lines.is_empty() {
        return String::new();
    }
    let mut out = format!("## Tagged in the owner's message\n{}", lines.join("\n"));
    if !projects_for_main.is_empty() {
        out.push_str(&format!(
            "\nThe owner tagged a project, so this goes to its manager ({}): pass the request on with \
             `hand_off` (work) or `bot_message` (a question), then say in one line who has it. Do not do \
             the project's work yourself.",
            projects_for_main.join(", ")
        ));
    }
    out
}
