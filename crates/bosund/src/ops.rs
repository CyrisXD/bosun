//! Core operations on bots, projects, chats, items and memory. RPC and MCP both call these.

use std::path::PathBuf;

use bosun_proto::*;

use crate::db::new_id;
use crate::error::{RpcErr, RpcResult};
use crate::{Daemon, lock};

/// One line that stands for a message in lists.
pub fn preview(blocks: &[Block]) -> String {
    let text = blocks.iter().find_map(|b| match b {
        Block::Text { text } if !text.trim().is_empty() => Some(text.trim().to_string()),
        _ => None,
    });
    let text = text.unwrap_or_else(|| match blocks.iter().find(|b| !matches!(b, Block::Tools { .. })) {
        Some(Block::Decision { question, .. }) => question.clone(),
        Some(Block::Approval { intent, .. }) => intent.clone(),
        Some(Block::Pr { title, .. }) => title.clone(),
        Some(Block::Worker { name, .. }) => format!("Worker {name}"),
        Some(Block::Table { .. }) => "Table".into(),
        Some(Block::Chart { .. }) => "Chart".into(),
        Some(Block::Image { alt, .. }) => alt.clone(),
        Some(Block::BotMessage { peer_name, .. }) => format!("Messaged {peer_name}"),
        Some(Block::RoutineEvent { name, .. }) => name.clone(),
        _ => String::new(),
    });
    let line = text.lines().next().unwrap_or("").to_string();
    if line.chars().count() > 120 { line.chars().take(119).collect::<String>() + "…" } else { line }
}

impl Daemon {
    // ---- bots ----
    fn enrich(&self, mut bot: Bot) -> RpcResult<Bot> {
        bot.status = lock(&self.statuses).get(&bot.id).cloned().unwrap_or(BotStatus::Idle);
        if let Some(m) = self.db.last_message(&bot.chat_id)? {
            bot.last_message = Some(preview(&m.blocks));
            bot.last_message_at = Some(m.created_at);
        }
        Ok(bot)
    }

    pub fn list_bots(&self) -> RpcResult<Vec<Bot>> {
        self.db.bots()?.into_iter().map(|b| self.enrich(b)).collect()
    }

    pub fn get_bot(&self, id: &str) -> RpcResult<Bot> {
        self.enrich(self.db.bot(id)?)
    }

    pub fn default_harness(&self) -> String {
        std::env::var("BOSUN_DEFAULT_HARNESS").ok().filter(|h| !h.is_empty()).unwrap_or_else(|| {
            if self.config.fake_harness.is_some() { "fake".into() } else { "claude".into() }
        })
    }

    pub fn create_bot(&self, p: BotCreate) -> RpcResult<Bot> {
        let name = p.name.trim().to_string();
        if name.is_empty() {
            return Err(RpcErr::invalid("a bot needs a name"));
        }
        if let Some(pid) = &p.project_id {
            self.db.project(pid)?;
        }
        let bot = Bot {
            id: new_id("bot"),
            kind: p.kind,
            name,
            colour: p.colour,
            instructions: p
                .instructions
                .filter(|i| !i.trim().is_empty())
                .or_else(|| crate::prompt::template_instructions(p.template.as_deref()).map(str::to_string))
                .unwrap_or_default(),
            harness: p.harness.filter(|h| !h.is_empty()).unwrap_or_else(|| self.default_harness()),
            model: p.model.filter(|m| !m.is_empty()),
            account: p.account.filter(|a| !a.is_empty()),
            project_id: p.project_id.filter(|a| !a.is_empty()),
            approval_mode: ApprovalMode::Ask,
            chat_id: new_id("chat"),
            status: BotStatus::Idle,
            last_message: None,
            last_message_at: None,
            created_at: self.now(),
        };
        self.db.insert_bot(&bot)?;
        if let Some(pid) = &bot.project_id {
            self.write_chat_index(pid);
        }
        if p.template.as_deref() == Some("project-manager") {
            let repo = bot.project_id.as_ref().and_then(|id| self.db.project(id).ok());
            let slug = repo.and_then(|p| crate::routines::github_slug(std::path::Path::new(&p.path)));
            self.add_project_manager_routines(&bot.id, slug);
        }
        self.hub.changed("bots");
        Ok(bot)
    }

    pub fn update_bot(&self, p: BotUpdate) -> RpcResult<Bot> {
        let mut bot = self.db.bot(&p.id)?;
        let clearable = |v: Option<String>, cur: Option<String>| match v {
            Some(s) if s.is_empty() => None,
            Some(s) => Some(s),
            None => cur,
        };
        if let Some(name) = p.name.filter(|n| !n.trim().is_empty()) {
            bot.name = name.trim().to_string();
        }
        if let Some(c) = p.colour {
            bot.colour = c;
        }
        if let Some(i) = p.instructions {
            bot.instructions = i;
        }
        if let Some(h) = p.harness.filter(|h| !h.is_empty()) {
            bot.harness = h;
        }
        bot.model = clearable(p.model, bot.model);
        bot.account = clearable(p.account, bot.account);
        bot.project_id = clearable(p.project_id, bot.project_id);
        if let Some(pid) = &bot.project_id {
            self.db.project(pid)?;
        }
        if let Some(m) = p.approval_mode {
            bot.approval_mode = m;
        }
        self.db.save_bot(&bot)?;
        if let Some(pid) = &bot.project_id {
            self.write_chat_index(pid);
        }
        self.hub.changed("bots");
        self.enrich(bot)
    }

    pub fn delete_bot(&self, id: &str) -> RpcResult<()> {
        let bot = self.db.bot(id)?;
        self.db.delete_bot(&bot)?;
        self.hub.changed("bots");
        Ok(())
    }

    pub fn set_status(&self, bot_id: &str, status: BotStatus) {
        let changed = lock(&self.statuses).insert(bot_id.to_string(), status.clone()) != Some(status);
        if changed {
            self.hub.changed("bots");
        }
    }

    // ---- projects ----
    pub fn add_project(&self, name: Option<String>, path: &str) -> RpcResult<Project> {
        let dir = std::fs::canonicalize(path).map_err(|_| RpcErr::invalid(format!("no folder at {path}")))?;
        if !dir.is_dir() {
            return Err(RpcErr::invalid(format!("{path} is not a folder")));
        }
        let name = name.filter(|n| !n.trim().is_empty()).unwrap_or_else(|| {
            dir.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "project".into())
        });
        let project = self.db.add_project(&name, &dir.to_string_lossy(), self.now())?;
        let _ = crate::workers::ensure_project_dir(&dir);
        self.hub.changed("projects");
        Ok(project)
    }

    pub fn remove_project(&self, id: &str) -> RpcResult<()> {
        self.db.remove_project(id)?;
        self.hub.changed("projects");
        self.hub.changed("bots");
        Ok(())
    }

    // ---- messages ----
    /// Store a finished message and tell clients.
    pub fn post_message(
        &self,
        chat_id: &str,
        role: Role,
        bot_id: Option<String>,
        blocks: Vec<Block>,
    ) -> RpcResult<Message> {
        let mut m = Message {
            id: new_id("msg"),
            chat_id: chat_id.to_string(),
            seq: 0,
            role,
            bot_id,
            blocks,
            status: MessageStatus::Done,
            created_at: self.now(),
        };
        self.db.insert_message(&mut m)?;
        self.hub.changed(format!("chat:{chat_id}"));
        self.hub.changed("bots");
        Ok(m)
    }

    // ---- items ----
    pub fn add_item(&self, bot_id: &str, title: &str, body: &str, status: ItemStatus) -> RpcResult<Item> {
        self.db.bot(bot_id)?;
        if title.trim().is_empty() {
            return Err(RpcErr::invalid("an item needs a title"));
        }
        let now = self.now();
        let item = Item {
            id: new_id("item"),
            bot_id: bot_id.into(),
            title: title.trim().into(),
            body: body.into(),
            status,
            comments: vec![],
            created_at: now,
            updated_at: now,
        };
        self.db.insert_item(&item)?;
        self.hub.changed("items");
        Ok(item)
    }

    pub fn set_item(
        &self,
        id: &str,
        status: Option<ItemStatus>,
        title: Option<String>,
        body: Option<String>,
    ) -> RpcResult<Item> {
        let mut item = self.db.item(id)?;
        if let Some(s) = status {
            item.status = s;
        }
        if let Some(t) = title.filter(|t| !t.trim().is_empty()) {
            item.title = t;
        }
        if let Some(b) = body {
            item.body = b;
        }
        item.updated_at = self.now();
        self.db.save_item(&item)?;
        self.hub.changed("items");
        Ok(item)
    }

    pub fn comment_item(&self, id: &str, text: &str) -> RpcResult<Item> {
        let mut item = self.db.item(id)?;
        item.comments.push(ItemComment { at: self.now(), text: text.into() });
        item.updated_at = self.now();
        self.db.save_item(&item)?;
        self.hub.changed("items");
        Ok(item)
    }

    pub fn delete_item(&self, id: &str) -> RpcResult<()> {
        self.db.delete_item(id)?;
        self.hub.changed("items");
        Ok(())
    }

    // ---- memory ----
    /// Where a bot's markdown memory lives.
    /// A project bot's memory is a file in the repo (`.bosun/memory/<bot>.md`), so it travels with
    /// the project. Other bots keep theirs in the Bosun home.
    pub fn memory_path(&self, bot: &Bot) -> PathBuf {
        if let Some(p) = bot.project_id.as_ref().and_then(|id| self.db.project(id).ok()) {
            return PathBuf::from(p.path)
                .join(".bosun/memory")
                .join(format!("{}.md", crate::workers::slug(&bot.name)));
        }
        self.config.home.join("bots").join(&bot.id).join("MEMORY.md")
    }

    pub fn memory_read(&self, bot_id: &str) -> RpcResult<String> {
        let bot = self.db.bot(bot_id)?;
        Ok(std::fs::read_to_string(self.memory_path(&bot)).unwrap_or_default())
    }

    pub fn memory_write(&self, bot_id: &str, text: &str) -> RpcResult<()> {
        let bot = self.db.bot(bot_id)?;
        let path = self.memory_path(&bot);
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(path, text)?;
        self.hub.changed(format!("memory:{bot_id}"));
        Ok(())
    }
}
