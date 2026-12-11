//! Chat turns: run a bot's harness for one prompt and stream the reply into a message.
//!
//! Turns in one chat run one after another. Different chats never wait on each other.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use bosun_proto::*;
use tokio::sync::{mpsc, oneshot};
use tokio_util::sync::CancellationToken;

use crate::db::new_id;
use crate::error::RpcResult;
use crate::harness::{FailKind, HarnessEvent, TurnRequest};
use crate::{Daemon, lock};

/// What to run.
#[derive(Debug, Clone)]
pub struct TurnSpec {
    pub chat_id: String,
    pub bot_id: String,
    pub prompt: String,
    /// Nobody is watching (a routine or webhook started it): cards expire after 30 minutes.
    pub unattended: bool,
    /// Approval mode for this turn instead of the bot's own (a routine can set one for its runs).
    pub approval_mode: Option<ApprovalMode>,
    /// Extra system-prompt text for this turn (group rules, routine context).
    pub extra_system: String,
}

#[derive(Debug, Clone)]
pub struct TurnResult {
    pub message_id: String,
    /// The reply's plain text.
    pub text: String,
    pub error: Option<String>,
}

/// Who an MCP call belongs to. Looked up by the token in the MCP URL.
#[derive(Debug, Clone)]
pub struct TurnCtx {
    pub bot_id: String,
    pub chat_id: String,
    pub message_id: String,
    pub unattended: bool,
    pub approval_mode: Option<ApprovalMode>,
    /// What the bot was asked this turn. The Auto approval mode judges tool calls against it.
    pub request: String,
}

#[derive(Default)]
pub struct Turns {
    chat_locks: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
    /// Messages being streamed, by id. `chat.messages` shows these as they stand.
    pub live: Mutex<HashMap<String, Message>>,
    pub mcp: Mutex<HashMap<String, TurnCtx>>,
    cancels: Mutex<HashMap<String, CancellationToken>>,
    /// Approval cards a harness is waiting on, by card id.
    pub waiters: Mutex<HashMap<String, oneshot::Sender<String>>>,
}

pub fn message_text(blocks: &[Block]) -> String {
    blocks
        .iter()
        .filter_map(|b| match b {
            Block::Text { text } => Some(text.as_str()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("\n\n")
}

impl Daemon {
    /// Queue a turn. The receiver resolves when the turn ends.
    pub fn start_turn(self: &Arc<Self>, spec: TurnSpec) -> oneshot::Receiver<TurnResult> {
        let (tx, rx) = oneshot::channel();
        let d = self.clone();
        tokio::spawn(async move {
            let result = d.run_turn(spec).await;
            let _ = tx.send(result);
        });
        rx
    }

    /// Queue a turn nobody waits on.
    pub fn spawn_turn(self: &Arc<Self>, spec: TurnSpec) {
        drop(self.start_turn(spec));
    }

    /// Stop the turn running in a chat, if any.
    pub fn cancel_turn(&self, chat_id: &str) -> bool {
        match lock(&self.turns.cancels).get(chat_id) {
            Some(c) => {
                c.cancel();
                true
            }
            None => false,
        }
    }

    /// Where a bot's agent runs: its project folder, or a private work dir.
    pub fn bot_cwd(&self, bot: &Bot) -> PathBuf {
        if let Some(p) = bot.project_id.as_ref().and_then(|id| self.db.project(id).ok()) {
            return PathBuf::from(p.path);
        }
        let dir = self.config.home.join("bots").join(&bot.id).join("work");
        let _ = std::fs::create_dir_all(&dir);
        dir
    }

    /// Accounts to try, in order: the bot's own (or the user's default), then the fallback list.
    pub fn account_chain(&self, bot: &Bot) -> Vec<(String, Option<PathBuf>)> {
        let accounts: Vec<Account> =
            self.db.accounts().unwrap_or_default().into_iter().filter(|a| a.harness == bot.harness).collect();
        let dir = |a: &Account| (!a.config_dir.is_empty()).then(|| PathBuf::from(&a.config_dir));
        let own =
            bot.account.as_ref().and_then(|key| accounts.iter().find(|a| &a.id == key || &a.name == key));
        let mut chain = match own {
            Some(a) => vec![(a.name.clone(), dir(a))],
            None => vec![(String::new(), None)],
        };
        // Then the fallbacks: the ones this bot names, in its order, or else every account.
        let named = &bot.settings.fallback_accounts;
        let fallbacks: Vec<&Account> = if named.is_empty() {
            accounts.iter().collect()
        } else {
            named.iter().filter_map(|key| accounts.iter().find(|a| &a.id == key || &a.name == key)).collect()
        };
        for a in fallbacks {
            if !chain.iter().any(|(name, _)| name == &a.name) {
                chain.push((a.name.clone(), dir(a)));
            }
        }
        chain
    }

    /// How a harness that asks for approval over its own protocol reaches the owner: the bot's
    /// rules and approval mode first, then a card in the chat.
    pub fn approver(self: &Arc<Self>, ctx: &TurnCtx) -> crate::harness::Approver {
        let (d, ctx) = (self.clone(), ctx.clone());
        crate::harness::Approver(Arc::new(move |tool, input| {
            let (d, ctx) = (d.clone(), ctx.clone());
            Box::pin(async move {
                d.ask_permission(&ctx, &tool, &input)
                    .await
                    .unwrap_or_else(|e| (false, format!("Could not ask the owner: {}", e.message)))
            })
        }))
    }

    pub fn mcp_url(&self, token: &str) -> String {
        format!("http://127.0.0.1:{}/mcp/{token}", self.port())
    }

    fn chat_lock(&self, chat_id: &str) -> Arc<tokio::sync::Mutex<()>> {
        lock(&self.turns.chat_locks).entry(chat_id.to_string()).or_default().clone()
    }

    /// Add a block to a message: live if it is still streaming, stored otherwise.
    pub fn push_block(&self, chat_id: &str, message_id: &str, block: Block) -> RpcResult<()> {
        let live = {
            let mut live = lock(&self.turns.live);
            live.get_mut(message_id).map(|m| {
                m.blocks.push(block.clone());
                (m.blocks.len() - 1, m.clone())
            })
        };
        match live {
            Some((index, snapshot)) => {
                self.db.save_message(&snapshot)?;
                self.hub.chat(
                    chat_id,
                    ChatEvent::Block { message_id: message_id.to_string(), index: index as u32, block },
                );
            }
            None => {
                let mut m = self.db.message(message_id)?;
                m.blocks.push(block);
                self.db.save_message(&m)?;
                self.hub.changed(format!("chat:{chat_id}"));
            }
        }
        Ok(())
    }

    /// Change blocks of a message in place (live or stored) and tell clients.
    pub fn edit_blocks(&self, chat_id: &str, message_id: &str, f: impl Fn(&mut Block)) -> RpcResult<()> {
        let live = {
            let mut live = lock(&self.turns.live);
            live.get_mut(message_id).map(|m| {
                m.blocks.iter_mut().for_each(&f);
                m.clone()
            })
        };
        let m = match live {
            Some(m) => m,
            None => {
                let mut m = self.db.message(message_id)?;
                m.blocks.iter_mut().for_each(&f);
                m
            }
        };
        self.db.save_message(&m)?;
        self.hub.changed(format!("chat:{chat_id}"));
        Ok(())
    }

    /// Messages of a chat with streaming ones shown as they stand right now.
    pub fn chat_messages(
        &self,
        chat_id: &str,
        before_seq: Option<i64>,
        limit: i64,
    ) -> RpcResult<Vec<Message>> {
        let mut msgs = self.db.messages(chat_id, before_seq, limit)?;
        let live = lock(&self.turns.live);
        for m in &mut msgs {
            if let Some(l) = live.get(&m.id) {
                *m = l.clone();
            }
        }
        Ok(msgs)
    }

    fn apply_event(
        &self,
        chat_id: &str,
        message_id: &str,
        bot_id: &str,
        event: HarnessEvent,
        usage: &mut Option<Usage>,
    ) {
        match event {
            HarnessEvent::Session(_) => {}
            HarnessEvent::Usage(u) => *usage = Some(u),
            HarnessEvent::Text(text) => {
                let text = self.redact(&text);
                if let Some(m) = lock(&self.turns.live).get_mut(message_id) {
                    match m.blocks.last_mut() {
                        Some(Block::Text { text: t }) => t.push_str(&text),
                        _ => m.blocks.push(Block::Text { text: text.trim_start_matches('\n').to_string() }),
                    }
                }
                self.set_status(bot_id, BotStatus::Working);
                self.hub.chat(chat_id, ChatEvent::Text { message_id: message_id.to_string(), text });
            }
            HarnessEvent::ToolStep { name, summary } => {
                let step = ToolStep { name, summary };
                if let Some(m) = lock(&self.turns.live).get_mut(message_id) {
                    // The tools block is always first, so clients can fold it in one place.
                    if !matches!(m.blocks.first(), Some(Block::Tools { .. })) {
                        m.blocks.insert(0, Block::Tools { steps: vec![], duration_ms: 0 });
                    }
                    if let Some(Block::Tools { steps, .. }) = m.blocks.first_mut() {
                        steps.push(step.clone());
                    }
                }
                self.set_status(bot_id, BotStatus::Working);
                self.hub.chat(chat_id, ChatEvent::ToolStep { message_id: message_id.to_string(), step });
            }
        }
    }

    /// Run one turn to the end. Waits for earlier turns in the same chat.
    pub async fn run_turn(self: &Arc<Self>, spec: TurnSpec) -> TurnResult {
        let chat_lock = self.chat_lock(&spec.chat_id);
        let _guard = chat_lock.lock().await;
        let fail = |e: String| TurnResult { message_id: String::new(), text: String::new(), error: Some(e) };
        let bot = match self.db.bot(&spec.bot_id) {
            Ok(b) => b,
            Err(e) => return fail(e.message),
        };
        let mut msg = Message {
            id: new_id("msg"),
            chat_id: spec.chat_id.clone(),
            seq: 0,
            role: Role::Bot,
            bot_id: Some(bot.id.clone()),
            blocks: vec![],
            status: MessageStatus::Streaming,
            created_at: self.now(),
        };
        if let Err(e) = self.db.insert_message(&mut msg) {
            return fail(e.message);
        }
        lock(&self.turns.live).insert(msg.id.clone(), msg.clone());
        self.hub.chat(&spec.chat_id, ChatEvent::TurnStarted { message: msg.clone() });
        self.hub.changed(format!("chat:{}", spec.chat_id));
        self.set_status(&bot.id, BotStatus::Thinking);

        let token = new_id("turn");
        let ctx = TurnCtx {
            bot_id: bot.id.clone(),
            chat_id: spec.chat_id.clone(),
            message_id: msg.id.clone(),
            unattended: spec.unattended,
            approval_mode: spec.approval_mode.clone(),
            request: spec.prompt.clone(),
        };
        lock(&self.turns.mcp).insert(token.clone(), ctx.clone());
        let cancel = CancellationToken::new();
        lock(&self.turns.cancels).insert(spec.chat_id.clone(), cancel.clone());
        let started = std::time::Instant::now();
        let scratch = self.config.home.join("run").join(&msg.id);
        let mut usage = None;
        let mut error: Option<String> = None;

        match self.harness(&bot.harness) {
            Err(e) => error = Some(e.message),
            Ok(harness) => {
                let memory = self.memory_read(&bot.id).unwrap_or_default();
                // In a group: who else is here, the shared memory, and what this bot missed.
                let (group_system, prompt) = self
                    .group_turn(&spec.chat_id, &bot, &spec.prompt)
                    .unwrap_or_else(|| (String::new(), spec.prompt.clone()));
                let extra = format!(
                    "{}\n\n{}\n\n{group_system}\n\n{}",
                    self.project_context(&bot),
                    self.skills_context(&bot),
                    spec.extra_system
                );
                let system_prompt = crate::prompt::system_prompt(&bot, &memory, &extra);
                let chain = self.account_chain(&bot);
                for (i, (account, account_dir)) in chain.iter().enumerate() {
                    // A project's folder must be trusted by this Claude Code account first.
                    if bot.harness == "claude" && bot.project_id.is_some() {
                        let folder = self.bot_cwd(&bot);
                        let asked =
                            self.ensure_claude_trust(&ctx, &bot, account_dir.as_deref(), &folder, None).await;
                        if let Err(e) = asked {
                            error = Some(e.message);
                            break;
                        }
                    }
                    let session_id =
                        self.db.session(&spec.chat_id, &bot.id, &bot.harness, account).ok().flatten();
                    let req = TurnRequest {
                        prompt: prompt.clone(),
                        system_prompt: system_prompt.clone(),
                        session_id,
                        model: bot.model.clone(),
                        effort: Some(bot.settings.effort.clone()).filter(|e| !e.is_empty()),
                        extra_mcp: bot.settings.mcp_servers.iter().filter(|m| m.enabled).cloned().collect(),
                        cwd: self.bot_cwd(&bot),
                        account_dir: account_dir.clone(),
                        mcp_url: self.mcp_url(&token),
                        isolated: self.is_isolated(&bot),
                        scratch: scratch.clone(),
                        cancel: cancel.clone(),
                        approver: Some(self.approver(&ctx)),
                    };
                    let (tx, mut rx) = mpsc::channel(256);
                    let h = harness.clone();
                    let run = tokio::spawn(async move { h.run_turn(req, tx).await });
                    while let Some(event) = rx.recv().await {
                        if let HarnessEvent::Session(sid) = &event {
                            let _ = self.db.set_session(&spec.chat_id, &bot.id, &bot.harness, account, sid);
                        }
                        self.apply_event(&spec.chat_id, &msg.id, &bot.id, event, &mut usage);
                    }
                    match run.await {
                        Ok(Ok(())) => {
                            error = None;
                            break;
                        }
                        Ok(Err(e)) => {
                            if e.kind == FailKind::UsageLimit && i + 1 < chain.len() {
                                tracing::info!(
                                    "account {account:?} hit its usage limit; trying the next one"
                                );
                                continue;
                            }
                            error = Some(match e.kind {
                                FailKind::Missing => format!("The {} CLI is not installed.", bot.harness),
                                FailKind::Auth => {
                                    format!("The {} CLI is not signed in. {}", bot.harness, e.message)
                                }
                                FailKind::Cancelled => "Stopped.".into(),
                                _ => e.message,
                            });
                            break;
                        }
                        Err(e) => {
                            error = Some(format!("the agent task failed: {e}"));
                            break;
                        }
                    }
                }
            }
        }

        // Finish: store the message as it stands and tell everyone.
        let mut done = lock(&self.turns.live).remove(&msg.id).unwrap_or(msg);
        if let Some(Block::Tools { duration_ms, .. }) = done.blocks.first_mut() {
            *duration_ms = started.elapsed().as_millis() as i64;
        }
        // A value the vault handed out must not sit in a stored message, however it got there.
        for b in &mut done.blocks {
            if let Block::Text { text } = b {
                *text = self.redact(text);
            }
        }
        done.status = MessageStatus::Done;
        if let Some(e) = &error {
            done.status = MessageStatus::Error;
            done.blocks.push(Block::Error { message: e.clone() });
        } else if done.blocks.iter().all(|b| matches!(b, Block::Tools { .. })) {
            done.blocks.push(Block::Text { text: "Done.".into() });
        }
        let _ = self.db.save_message(&done);
        lock(&self.turns.mcp).remove(&token);
        lock(&self.turns.cancels).remove(&spec.chat_id);
        let _ = std::fs::remove_dir_all(&scratch);
        let status = if error.is_some() {
            BotStatus::Error
        } else if self.db.pending_cards_for(&bot.id).unwrap_or(0) > 0 {
            BotStatus::Waiting
        } else {
            BotStatus::Idle
        };
        lock(&self.statuses).insert(bot.id.clone(), status);
        self.hub.chat(&spec.chat_id, ChatEvent::Done { message: done.clone(), usage });
        self.hub.changed(format!("chat:{}", spec.chat_id));
        self.hub.changed("bots");
        self.hub.changed("groups");
        TurnResult { message_id: done.id.clone(), text: message_text(&done.blocks), error }
    }

    /// Project-bound bots get only Bosun's and the project's tools (M4).
    pub fn is_isolated(&self, bot: &Bot) -> bool {
        bot.project_id.is_some()
    }

    /// The owner said something in a chat: store it and start the bot's turn.
    /// `files` are `(name, path)` attachments on this machine.
    pub fn user_message(
        self: &Arc<Self>,
        chat_id: &str,
        text: &str,
        files: Vec<(String, String)>,
    ) -> RpcResult<Message> {
        let chat = self.db.chat(chat_id)?;
        let mut blocks = vec![];
        if !text.trim().is_empty() {
            blocks.push(Block::Text { text: text.to_string() });
        }
        let mut prompt = text.to_string();
        if !files.is_empty() {
            prompt.push_str("\n\nAttached files:");
        }
        for (name, path) in files {
            prompt.push_str(&format!("\n- {path}"));
            blocks.push(Block::Attachment { name, path });
        }
        let msg = self.post_message(chat_id, Role::User, None, blocks)?;
        let specs = self
            .responders(&chat, text)
            .into_iter()
            .map(|bot_id| TurnSpec {
                chat_id: chat_id.to_string(),
                bot_id,
                prompt: prompt.clone(),
                unattended: false,
                approval_mode: None,
                extra_system: String::new(),
            })
            .collect();
        self.spawn_turns_in_order(specs);
        if chat.kind == ChatKind::Group {
            self.hub.changed("groups");
        }
        Ok(msg)
    }

    /// Which bots answer a message in this chat.
    pub fn responders(&self, chat: &Chat, text: &str) -> Vec<String> {
        if chat.kind == ChatKind::Group {
            return self.group_responders(chat, text);
        }
        chat.bot_ids.iter().take(1).cloned().collect()
    }
}
