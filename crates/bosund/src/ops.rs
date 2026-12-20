//! Core operations on bots, projects, chats, items and memory. RPC and MCP both call these.

use std::path::PathBuf;

use bosun_proto::*;

use crate::db::new_id;
use crate::error::{RpcErr, RpcResult};
use crate::manage::hex_colour;

/// A colour from a client: empty means none given; anything else must be a hex colour.
fn colour_in(raw: Option<String>) -> RpcResult<Option<String>> {
    match raw.filter(|c| !c.trim().is_empty()) {
        None => Ok(None),
        Some(c) => hex_colour(&c)
            .map(Some)
            .ok_or_else(|| RpcErr::invalid(format!("{c:?} is not a colour; use a hex colour like #ff8800"))),
    }
}
use crate::{Daemon, lock};

/// `~/x` as typed by a person.
pub fn expand_home(path: &str) -> String {
    match (path.strip_prefix("~/"), std::env::var("HOME")) {
        (Some(rest), Ok(home)) => format!("{home}/{rest}"),
        _ => path.to_string(),
    }
}

fn folder_name(dir: &std::path::Path) -> String {
    dir.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "project".into())
}

/// Run git in a folder; its trimmed output, or `None` when it fails.
fn git_in(dir: &std::path::Path, args: &[&str]) -> Option<String> {
    let out = std::process::Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(crate::git::SAFE_GIT)
        .args(crate::git::guard_sync(dir))
        .args(args)
        .output()
        .ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// The branch new work starts from: what the remote calls its head, else the branch checked out.
pub fn default_branch(dir: &std::path::Path) -> String {
    git_in(dir, &["symbolic-ref", "--short", "refs/remotes/origin/HEAD"])
        .and_then(|s| s.strip_prefix("origin/").map(str::to_string))
        .or_else(|| git_in(dir, &["branch", "--show-current"]))
        .filter(|b| !b.is_empty())
        .unwrap_or_else(|| "main".into())
}

/// One line that stands for a message in lists.
/// A line of Markdown as plain words, for a one-line preview: no `**`, `_`, backticks, heading
/// marks or list bullets.
fn plain(line: &str) -> String {
    let line = line.trim().trim_start_matches('#').trim_start();
    let line = line
        .strip_prefix("- ")
        .or_else(|| line.strip_prefix("* "))
        .or_else(|| line.strip_prefix("> "))
        .unwrap_or(line);
    line.replace("**", "").replace("__", "").replace('`', "").trim().to_string()
}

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
        Some(Block::Cleared { title, .. }) if !title.is_empty() => format!("Chat cleared · {title}"),
        Some(Block::Cleared { .. }) => "Chat cleared".into(),
        _ => String::new(),
    });
    let line = plain(text.lines().find(|l| !l.trim().is_empty()).unwrap_or(""));
    if line.chars().count() > 120 { line.chars().take(119).collect::<String>() + "…" } else { line }
}

impl Daemon {
    // ---- bots ----
    fn enrich(&self, mut bot: Bot) -> RpcResult<Bot> {
        bot.status = lock(&self.statuses).get(&bot.id).cloned().unwrap_or(BotStatus::Idle);
        if let Some(at) = lock(&self.agents.limited).get(&bot.id) {
            (bot.limited, bot.limit_resets_at) = (true, *at);
        }
        if let Some(m) = self.last_sent_message(&bot.chat_id)? {
            bot.last_message = Some(preview(&m.blocks));
            bot.last_message_at = Some(m.created_at);
        }
        bot.unread = self.db.unread(&bot.chat_id)?;
        Ok(bot)
    }

    pub fn list_bots(&self) -> RpcResult<Vec<Bot>> {
        self.db.bots()?.into_iter().map(|b| self.enrich(b)).collect()
    }

    pub fn get_bot(&self, id: &str) -> RpcResult<Bot> {
        self.enrich(self.db.bot(id)?)
    }

    pub fn default_harness(&self) -> String {
        self.best_agent()
    }

    pub fn create_bot(self: &std::sync::Arc<Self>, p: BotCreate) -> RpcResult<Bot> {
        let name = p.name.trim().to_string();
        if name.is_empty() {
            return Err(RpcErr::invalid("an agent needs a name"));
        }
        // One project, one manager, made together with it.
        if p.kind == BotKind::Project || p.project_id.as_ref().is_some_and(|id| !id.is_empty()) {
            return Err(RpcErr::refused(
                "a project manager is made with its project: add the project instead (project.add)",
            ));
        }
        // One main bot a host.
        if p.kind == BotKind::Main && self.main_bot().is_some() {
            return Err(RpcErr::refused("this computer has its main agent already"));
        }
        let colour = colour_in(Some(p.colour))?.unwrap_or_default();
        let template = match p.kind {
            BotKind::Main => Some((crate::prompt::MAIN, &[][..])),
            _ => crate::prompt::template(p.template.as_deref()),
        };
        let (account, source) = self.split_pick(p.account, p.source);
        let (account, source) = (account.filter(|a| !a.is_empty()), source.filter(|s| !s.is_empty()));
        let settings = self.settings_at(p.isolation)?;
        let bot = Bot {
            id: new_id("bot"),
            kind: p.kind,
            name,
            colour,
            instructions: p
                .instructions
                .filter(|i| !i.trim().is_empty())
                .or_else(|| template.map(|(text, _)| text.to_string()))
                .unwrap_or_default(),
            harness: p.harness.filter(|h| !h.is_empty()).unwrap_or_else(|| self.default_harness()),
            model: p.model.filter(|m| !m.is_empty()),
            account,
            source,
            project_id: None,
            approval_mode: p.approval_mode.unwrap_or(ApprovalMode::Ask),
            settings,
            chat_id: new_id("chat"),
            status: BotStatus::Idle,
            last_message: None,
            last_message_at: None,
            unread: 0,
            created_at: self.now(),
            limited: false,
            limit_resets_at: None,
            avatar: None,
        };
        self.db.insert_bot(&bot)?;
        for (name, prompt, cron) in template.map(|(_, routines)| routines).unwrap_or_default() {
            let _ = self.create_routine(RoutineCreate {
                bot_id: bot.id.clone(),
                name: name.to_string(),
                prompt: prompt.to_string(),
                triggers: vec![Trigger::Cron { expr: cron.to_string() }],
                filters: vec![],
                timezone: None,
                in_chat: Some(true),
                remember_items: Some(false),
                active: Some(false),
                approval_mode: None,
            });
        }
        self.hub.changed("bots");
        if p.hello.unwrap_or(false) {
            self.say_hello(&bot, "You were just made. Say hello to your owner in one or two short lines: who you are and what you can do for them. Use no tools.", "Hello. I'm ready when you are.");
        }
        Ok(bot)
    }

    /// A new bot's settings: the defaults, at the level it was made for. A level this machine
    /// cannot run is refused before anything is made.
    fn settings_at(&self, isolation: Option<String>) -> RpcResult<BotSettings> {
        match isolation.filter(|l| !l.trim().is_empty()) {
            Some(isolation) => self.clean_settings(BotSettings { isolation, ..Default::default() }, None),
            None => Ok(BotSettings::default()),
        }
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
        if let Some(c) = colour_in(p.colour)? {
            bot.colour = c;
        }
        if let Some(i) = p.instructions {
            bot.instructions = i;
        }
        if let Some(h) = p.harness.filter(|h| !h.is_empty()) {
            bot.harness = h;
        }
        bot.model = clearable(p.model, bot.model);
        let (account, source) = self.split_pick(p.account, p.source);
        bot.account = clearable(account, bot.account);
        bot.source = clearable(source, bot.source);
        if p.project_id.is_some_and(|id| Some(&id) != bot.project_id.as_ref()) {
            return Err(RpcErr::refused(if bot.project_id.is_some() {
                "a project manager stays with its project"
            } else {
                "only a project's own manager belongs to it: add a project instead (project.add)"
            }));
        }
        if let Some(m) = p.approval_mode {
            bot.approval_mode = m;
        }
        if let Some(s) = p.settings {
            bot.settings = self.clean_settings(s, Some(&bot.settings))?;
        }
        self.db.save_bot(&bot)?;
        // Servers an old client sent go into the library, given to this bot.
        if !bot.settings.mcp_servers.is_empty() {
            self.library_take_mcp(&bot.id)?;
            bot = self.db.bot(&bot.id)?;
        }
        if let Some(pid) = &bot.project_id {
            self.write_chat_index(pid);
        }
        self.hub.changed("bots");
        self.enrich(bot)
    }

    pub fn delete_bot(&self, id: &str) -> RpcResult<()> {
        let bot = self.db.bot(id)?;
        if bot.project_id.is_some() {
            return Err(RpcErr::refused(
                "this is a project's manager: delete the project to delete it (the files stay)",
            ));
        }
        self.db.delete_bot(&bot)?;
        self.close_shells_of(&bot.id);
        self.drop_vm(&bot.id);
        self.drop_avatar(&bot.id);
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
    /// What a folder looks like before it becomes a project.
    pub fn check_project(&self, path: &str) -> ProjectCheck {
        let dir = std::fs::canonicalize(expand_home(path)).ok().filter(|d| d.is_dir());
        let Some(dir) = dir else {
            return ProjectCheck {
                path: path.to_string(),
                exists: false,
                is_git: false,
                name: String::new(),
                default_branch: String::new(),
                taken: false,
            };
        };
        let full = dir.to_string_lossy().to_string();
        let is_git = git_in(&dir, &["rev-parse", "--git-dir"]).is_some();
        ProjectCheck {
            exists: true,
            is_git,
            name: folder_name(&dir),
            default_branch: if is_git { default_branch(&dir) } else { String::new() },
            taken: self.db.projects().unwrap_or_default().iter().any(|p| p.path == full),
            path: full,
        }
    }

    /// Add a project and its project manager in one step.
    pub fn add_project(self: &std::sync::Arc<Self>, p: ProjectAdd) -> RpcResult<ProjectAdded> {
        // Checked before anything is touched: a refused colour must not leave a `git init` behind.
        let colour = colour_in(p.colour.clone())?.unwrap_or_else(|| "#44e3ff".into());
        let dir = std::fs::canonicalize(expand_home(&p.path))
            .map_err(|_| RpcErr::invalid(format!("no folder at {}", p.path)))?;
        if !dir.is_dir() {
            return Err(RpcErr::invalid(format!("{} is not a folder", p.path)));
        }
        let full = dir.to_string_lossy().to_string();
        if self.db.projects()?.iter().any(|x| x.path == full) {
            return Err(RpcErr::invalid("that folder is a project already"));
        }
        let settings = self.settings_at(p.isolation.clone())?;
        if git_in(&dir, &["rev-parse", "--git-dir"]).is_none() {
            if !p.init_git {
                return Err(RpcErr::refused(format!(
                    "{full} is not a git repo yet. Add it with \"Start a git repo here\" switched on."
                )));
            }
            let made = std::process::Command::new("git").arg("-C").arg(&dir).args(["init", "-q"]).output();
            if !made.is_ok_and(|o| o.status.success()) {
                return Err(RpcErr::internal(format!("git init failed in {full}")));
            }
        }
        let name = p.name.filter(|n| !n.trim().is_empty()).unwrap_or_else(|| folder_name(&dir));
        let name = name.trim().to_string();
        let now = self.now();
        let project = Project {
            id: new_id("proj"),
            name: name.clone(),
            path: full,
            colour: colour.clone(),
            icon: p.icon.filter(|i| !i.is_empty()).unwrap_or_else(|| "folder-git-2".into()),
            default_branch: default_branch(&dir),
            worktree_root: String::new(),
            setup_script: String::new(),
            run_commands: vec![],
            env_files: vec![],
            fence: true,
            created_at: now,
        };
        let mut bot = self.manager_for(&project);
        bot.settings = settings;
        bot.harness = p.harness.filter(|h| !h.is_empty()).unwrap_or(bot.harness);
        bot.model = p.model.filter(|m| !m.is_empty());
        let (account, source) = self.split_pick(p.account, None);
        bot.account = account.filter(|a| !a.is_empty());
        bot.source = source.filter(|s| !s.is_empty());
        bot.approval_mode = p.approval_mode.unwrap_or(ApprovalMode::Ask);
        self.db.add_project(&project, &bot)?;
        let _ = crate::workers::ensure_project_dir(&dir);
        self.move_bot_memory(&bot);
        // Adding the folder is the owner's yes to agents working in it: Claude Code is told so
        // now, so no worker stops at its "trust this folder?" question later.
        if bot.harness == "claude"
            && let Err(e) = self.ensure_claude_trust(None, &dir)
        {
            tracing::warn!("{}", e.message);
        }
        self.watch_project(&project.id, &dir);
        self.write_chat_index(&project.id);
        if p.routines {
            self.add_project_manager_routines(&bot.id, crate::routines::github_slug(&dir));
        }
        self.hub.changed("projects");
        self.hub.changed("bots");
        if p.hello.unwrap_or(true) {
            self.say_hello(
                &bot,
                &format!(
                    "You were just made the project manager of the project \"{name}\". Say hello to your \
                     owner in one or two short lines: who you are and what you can do for this project. Use no tools."
                ),
                &format!("Hello. I'm the project manager for {name}."),
            );
        }
        Ok(ProjectAdded { project, bot })
    }

    /// Start a new bot's first turn: it says hello unasked. `fake` is what the fake agent says.
    fn say_hello(self: &std::sync::Arc<Self>, bot: &Bot, prompt: &str, fake: &str) {
        let mut prompt = prompt.to_string();
        if bot.harness == "fake" {
            prompt.push_str(&format!("[[say:{fake}]]"));
        }
        self.spawn_turn(crate::turns::TurnSpec {
            opts: Default::default(),
            chat_id: bot.chat_id.clone(),
            bot_id: bot.id.clone(),
            prompt,
            unattended: false,
            approval_mode: None,
            extra_system: String::new(),
            run_id: None,
            from_owner: false,
        });
    }

    /// A new project manager for a project. Not stored yet.
    fn manager_for(&self, project: &Project) -> Bot {
        Bot {
            id: new_id("bot"),
            kind: BotKind::Project,
            name: project.name.clone(),
            colour: if project.colour.is_empty() { "#44e3ff".into() } else { project.colour.clone() },
            instructions: crate::prompt::PROJECT_MANAGER.to_string(),
            harness: self.default_harness(),
            model: None,
            account: None,
            source: None,
            project_id: Some(project.id.clone()),
            approval_mode: ApprovalMode::Ask,
            settings: BotSettings::default(),
            chat_id: new_id("chat"),
            status: BotStatus::Idle,
            last_message: None,
            last_message_at: None,
            unread: 0,
            created_at: self.now(),
            limited: false,
            limit_resets_at: None,
            avatar: None,
        }
    }

    pub fn update_project(&self, u: ProjectUpdate) -> RpcResult<Project> {
        let mut p = self.db.project(&u.id)?;
        if let Some(n) = u.name.filter(|n| !n.trim().is_empty()) {
            p.name = n.trim().to_string();
        }
        if let Some(c) = colour_in(u.colour)? {
            // A project and its manager share one colour.
            if let Some(mut bot) = self.db.project_bot(&p.id)? {
                bot.colour = c.clone();
                self.db.save_bot(&bot)?;
                self.hub.changed("bots");
            }
            p.colour = c;
        }
        if let Some(i) = u.icon.filter(|i| !i.is_empty()) {
            p.icon = i;
        }
        if let Some(b) = u.default_branch {
            p.default_branch = b.trim().to_string();
        }
        if let Some(w) = u.worktree_root {
            let w = w.trim().to_string();
            if !w.is_empty() && !std::path::Path::new(&expand_home(&w)).is_absolute() {
                return Err(RpcErr::invalid("the worktree folder must be a full path (or empty)"));
            }
            p.worktree_root = w;
        }
        if let Some(s) = u.setup_script {
            p.setup_script = s;
        }
        if let Some(cmds) = u.run_commands {
            p.run_commands = cmds
                .into_iter()
                .map(|c| RunCommand {
                    name: c.name.trim().to_string(),
                    command: c.command.trim().to_string(),
                })
                .filter(|c| !c.command.is_empty())
                .map(|c| if c.name.is_empty() { RunCommand { name: c.command.clone(), ..c } } else { c })
                .collect();
        }
        if let Some(files) = u.env_files {
            let mut out = vec![];
            for f in files.iter().map(|f| f.trim()).filter(|f| !f.is_empty()) {
                if !crate::workers::plain_relative(f) {
                    return Err(RpcErr::invalid(format!("\"{f}\" must be a path inside the project")));
                }
                out.push(f.to_string());
            }
            p.env_files = out;
        }
        if let Some(f) = u.fence {
            p.fence = f;
        }
        self.db.save_project(&p)?;
        self.hub.changed("projects");
        Ok(p)
    }

    /// Delete a project and its manager. The project's files are never deleted; the manager's
    /// memory is first copied to `.bosun/pm-memory-<date>.md` in the repo.
    pub fn remove_project(&self, id: &str) -> RpcResult<()> {
        let project = self.db.project(id)?;
        if let Some(bot) = self.db.project_bot(id)? {
            let memory = std::fs::read_to_string(self.memory_path(&bot)).unwrap_or_default();
            if !memory.trim().is_empty() {
                let day = chrono::DateTime::from_timestamp_millis(self.now())
                    .unwrap_or_default()
                    .format("%Y-%m-%d");
                let dir = std::path::Path::new(&project.path).join(".bosun");
                if std::fs::create_dir_all(&dir).is_ok() {
                    let text =
                        format!("# Memory of {} (project manager of {})\n\n{memory}", bot.name, project.name);
                    std::fs::write(dir.join(format!("pm-memory-{day}.md")), text)
                        .map_err(|e| RpcErr::internal(format!("could not save the manager's memory: {e}")))?;
                }
            }
            // Its workers' programs stop; their worktrees and branches stay on disk.
            for w in self.db.workers(Some(&bot.id))? {
                if let Some(term) = w.w.term_id.as_ref().and_then(|t| lock(&self.terms).remove(t)) {
                    term.kill();
                }
            }
            self.close_shells_of(&bot.id);
        }
        self.db.remove_project(id)?;
        self.unwatch_project(id);
        self.drop_commands(id);
        lock(&self.pulls).remove(id);
        self.hub.changed("projects");
        self.hub.changed("bots");
        self.hub.changed("workers");
        Ok(())
    }

    /// Tidy data from before M10: every project gets a manager, and bots the migration moved out
    /// of a project keep their memory.
    pub fn settle_projects(&self) -> RpcResult<()> {
        for (bot_id, project_id) in self.db.take_moved_bots()? {
            let (Ok(bot), Ok(project)) = (self.db.bot(&bot_id), self.db.project(&project_id)) else {
                continue;
            };
            let old = PathBuf::from(&project.path)
                .join(".bosun/memory")
                .join(format!("{}.md", crate::workers::slug(&bot.name)));
            let new = self.memory_path(&bot);
            if old.is_file() && !new.exists() {
                if let Some(dir) = new.parent() {
                    let _ = std::fs::create_dir_all(dir);
                }
                let _ = std::fs::copy(&old, &new);
            }
            tracing::info!(
                "{} is a personal agent now: {} already had an older agent as its project manager",
                bot.name,
                project.name
            );
        }
        for project in self.db.projects()? {
            if self.db.project_bot(&project.id)?.is_none() {
                let bot = self.manager_for(&project);
                self.db.add_project_bot(&bot)?;
                tracing::info!("{} had no agent: made its project manager", project.name);
            }
            if project.default_branch.is_empty() {
                let mut p = project.clone();
                p.default_branch = default_branch(std::path::Path::new(&p.path));
                self.db.save_project(&p)?;
            }
        }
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
        self.hub.changed("groups");
        Ok(m)
    }

    /// The owner has seen a chat up to `seq` (all of it when `None`), or wants its last reply
    /// unread again. Shared by every client of this host; they re-read on the signal.
    pub fn mark_read(&self, chat_id: &str, seq: Option<i64>, unread: bool) -> RpcResult<()> {
        let chat = self.db.chat(chat_id)?;
        let changed = if unread { self.db.mark_unread(chat_id)? } else { self.db.mark_read(chat_id, seq)? };
        if changed {
            self.hub.changed(if chat.kind == ChatKind::Group { "groups" } else { "bots" });
        }
        Ok(())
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
        let closed = status == Some(ItemStatus::Done) && item.status != ItemStatus::Done;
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
        if closed {
            self.journal(&item.bot_id, "item", "done", "", &item.title);
        }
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

    /// Write a bot's main memory as the owner (or the main bot for them). Kept in its history.
    pub fn memory_write(&self, bot_id: &str, text: &str) -> RpcResult<()> {
        let bot = self.db.bot(bot_id)?;
        self.mem_save(&crate::memory::Owner::Bot(Box::new(bot)), text, "owner")
    }
}

#[cfg(test)]
mod preview_tests {
    #[test]
    fn previews_are_plain_words() {
        let p = |t: &str| super::preview(&[bosun_proto::Block::Text { text: t.into() }]);
        assert_eq!(p("**Approved.** The `Ledger` type"), "Approved. The Ledger type");
        assert_eq!(p("## Lumen 2.4\n\nNotes"), "Lumen 2.4");
        assert_eq!(p("- first point"), "first point");
        assert_eq!(p("2 * 3 = 6"), "2 * 3 = 6");
    }
}
