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
    /// The routine run this turn belongs to, so its usage is counted for the run.
    pub run_id: Option<String>,
    /// The owner's own message started this turn, or their answer to a card that such a turn
    /// asked. A routine, a worker's report or another bot's hand-off did not. The main bot's
    /// tools ask before they change anything in a turn the owner did not start.
    pub from_owner: bool,
    pub opts: TurnOpts,
}

/// Rarer ways to run a turn. The default is an ordinary turn.
#[derive(Debug, Clone, Default)]
pub struct TurnOpts {
    /// Nobody sees this turn: no chat events, its message is never listed and is deleted when it
    /// ends (a clear's summary, a tidy-up, a `/compact`).
    pub hidden: bool,
    /// Start a new session and keep none (a one-off run).
    pub fresh: bool,
    /// Send the prompt as it is: no memory note, catch-up or group context (`/compact`).
    pub raw: bool,
    /// No tools: Bosun's are refused and the agent's own are blocked.
    pub no_tools: bool,
    /// Run this model instead of the bot's.
    pub model: Option<String>,
    /// Run the cheapest model the bot's route lists, at its lowest thinking level (a tidy-up).
    pub cheap: bool,
    /// Give a catch-up of the chat when there is no session yet, even if the bot did not move
    /// (a clear's summary of a chat that has none).
    pub catch_up: bool,
    /// The owner asked for this skill of the bot's with `/name`: the prompt asks the agent to
    /// use it (see `skill_prompt`).
    pub skill: Option<String>,
}

/// Messages a catch-up carries, and characters of each.
/// Key prefix of the note kept with a message a limited device sent.
const LIMITED_MSG: &str = "limited_msg:";
const CATCH_UP_MESSAGES: i64 = 20;
const CATCH_UP_CHARS: usize = 600;
/// A turn that ended with more context than this is compacted when the chat goes quiet.
const COMPACT_ABOVE_TOKENS: i64 = 150_000;
/// How long a chat must be quiet before that compaction: under the prompt cache's five minutes.
const COMPACT_AFTER: std::time::Duration = std::time::Duration::from_secs(270);

/// Agent tools blocked in a run with no tools.
const AGENT_TOOLS: &[&str] = &[
    "Bash",
    "Edit",
    "Write",
    "Read",
    "Glob",
    "Grep",
    "WebFetch",
    "WebSearch",
    "Task",
    "NotebookEdit",
    "TodoWrite",
];

#[derive(Debug, Clone)]
pub struct TurnResult {
    pub message_id: String,
    /// The reply's plain text.
    pub text: String,
    pub error: Option<String>,
    /// A hidden unattended turn that did not run because it would have had to wait on a card
    /// nobody sees (over budget, a usage limit, signed out). `error` says which.
    pub held: bool,
}

/// Who an MCP call belongs to. Looked up by the token in the MCP URL.
#[derive(Debug, Clone)]
pub struct TurnCtx {
    pub bot_id: String,
    pub chat_id: String,
    pub message_id: String,
    pub unattended: bool,
    pub approval_mode: Option<ApprovalMode>,
    pub run_id: Option<String>,
    /// See [`TurnSpec::from_owner`].
    pub from_owner: bool,
    /// A run with no tools: Bosun's MCP tools are refused.
    pub no_tools: bool,
}

/// One account a turn may run on.
#[derive(Debug, Clone)]
pub struct Route {
    /// Empty = the CLI's default sign-in.
    pub name: String,
    pub dir: Option<PathBuf>,
    /// The account's row, if it has one.
    pub account: Option<Account>,
}

impl Route {
    pub fn is_api(&self) -> bool {
        self.account.as_ref().is_some_and(|a| a.kind == "api")
    }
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
    /// Messages of hidden turns: no events go out for them.
    hidden: Mutex<std::collections::HashSet<String>>,
    /// The end of a message's streamed text, held back while it could be the start of a secret
    /// the vault handed out (the rest may come in the next piece), by message id.
    held: Mutex<HashMap<String, String>>,
    /// A quiet `/compact` waiting to run, by `chat/bot`. A new turn of that bot there cancels it.
    compacts: Mutex<HashMap<String, CancellationToken>>,
    /// Chats being cleared: new messages wait until it is done.
    pub clearing: Mutex<std::collections::HashSet<String>>,
    /// The owner's messages that wait for the turn before them, per chat, in the order they run.
    /// The owner can send one now (steer) or take one back.
    pub queue: Mutex<HashMap<String, std::collections::VecDeque<Queued>>>,
    /// The owner's message whose turns a runner is running, per chat, with its "superseded"
    /// flag: Send now sets it, and the runner starts none of that message's turns after.
    running: Mutex<HashMap<String, (String, Arc<std::sync::atomic::AtomicBool>)>>,
    /// Woken whenever a card is posted (a bot waiting on another bot watches for it).
    pub card_posted: tokio::sync::Notify,
}

/// How old an owner's message may be and still run by itself after a restart.
pub const REQUEUE_WITHIN_MS: i64 = 60 * 60 * 1000;

/// An owner's message whose turns have not started.
pub struct Queued {
    pub message_id: String,
    pub specs: Vec<TurnSpec>,
    /// Some of its turns ran before a Send now put another message first: the rest wait, and
    /// it can no longer be taken back.
    pub started: bool,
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

    /// How a harness whose agent asks the owner something over its own protocol gets the answer:
    /// a card in the chat with the agent's options.
    pub fn asker(self: &Arc<Self>, ctx: &TurnCtx) -> crate::harness::Asker {
        let (d, ctx) = (self.clone(), ctx.clone());
        crate::harness::Asker(Arc::new(move |question, options| {
            let (d, ctx) = (d.clone(), ctx.clone());
            Box::pin(async move { d.ask_question(&ctx, question, options).await.ok().flatten() })
        }))
    }

    /// Send a chat event, unless it is about a hidden turn's message.
    fn chat_event(&self, chat_id: &str, message_id: &str, event: ChatEvent) {
        if !lock(&self.turns.hidden).contains(message_id) {
            self.hub.chat(chat_id, event);
        }
    }

    pub fn mcp_url(&self, token: &str) -> String {
        format!("http://{}/mcp/{token}", self.local_addr())
    }

    pub(crate) fn chat_lock(&self, chat_id: &str) -> Arc<tokio::sync::Mutex<()>> {
        lock(&self.turns.chat_locks).entry(chat_id.to_string()).or_default().clone()
    }

    /// A turn made progress. "Needs you" stays up while something of this bot waits for the
    /// owner (a worker's card, say): the turn going on does not make that less true.
    fn set_working(&self, bot_id: &str) {
        let changed = {
            let mut all = lock(&self.statuses);
            let stays = matches!(all.get(bot_id), Some(BotStatus::Waiting | BotStatus::Working));
            if !stays {
                all.insert(bot_id.to_string(), BotStatus::Working);
            }
            !stays
        };
        if changed {
            self.hub.changed("bots");
        }
    }

    /// A turn starts or goes on after a card of its own: show that, unless something else of
    /// this bot (a worker's card, a waiting worker) still needs the owner.
    pub fn set_going(&self, bot_id: &str, status: BotStatus) {
        let status = if self.needs_owner(bot_id) { BotStatus::Waiting } else { status };
        self.set_status(bot_id, status);
    }

    /// Is a turn of this bot running right now.
    pub fn in_turn(&self, bot_id: &str) -> bool {
        lock(&self.turns.live).values().any(|m| m.bot_id.as_deref() == Some(bot_id))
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
                self.chat_event(
                    chat_id,
                    message_id,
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
                let before = m.blocks.clone();
                m.blocks.iter_mut().for_each(&f);
                let changed: Vec<(usize, Block)> = m
                    .blocks
                    .iter()
                    .enumerate()
                    .filter(|(i, b)| before.get(*i) != Some(*b))
                    .map(|(i, b)| (i, b.clone()))
                    .collect();
                (m.clone(), changed)
            })
        };
        match live {
            // A streaming message: apps keep their own copy of it and do not take a re-read
            // over it, so each changed block goes to them as a block event (an answered card).
            Some((m, changed)) => {
                self.db.save_message(&m)?;
                for (index, block) in changed {
                    self.chat_event(
                        chat_id,
                        message_id,
                        ChatEvent::Block { message_id: message_id.to_string(), index: index as u32, block },
                    );
                }
            }
            None => {
                let mut m = self.db.message(message_id)?;
                m.blocks.iter_mut().for_each(&f);
                self.db.save_message(&m)?;
            }
        }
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
        usage: &mut Vec<Usage>,
    ) {
        match event {
            HarnessEvent::Session(_) | HarnessEvent::Limit { .. } | HarnessEvent::Context(_) => {}
            HarnessEvent::Usage(u) => usage.push(u),
            HarnessEvent::Text(text) => {
                let text = {
                    let mut held = lock(&self.turns.held);
                    let so_far = held.remove(message_id).unwrap_or_default() + &text;
                    let (out, keep) = self.redact_piece(&so_far);
                    if !keep.is_empty() {
                        held.insert(message_id.to_string(), keep);
                    }
                    out
                };
                if text.is_empty() {
                    return;
                }
                if let Some(m) = lock(&self.turns.live).get_mut(message_id) {
                    match m.blocks.last_mut() {
                        Some(Block::Text { text: t }) => t.push_str(&text),
                        _ => m.blocks.push(Block::Text { text: text.trim_start_matches('\n').to_string() }),
                    }
                }
                self.set_working(bot_id);
                self.chat_event(
                    chat_id,
                    message_id,
                    ChatEvent::Text { message_id: message_id.to_string(), text },
                );
            }
            HarnessEvent::ToolStep { name, summary } => {
                // A command line can carry a used secret (`curl -H "Authorization: …"`).
                let step = ToolStep { name, summary: self.redact(&summary) };
                if let Some(m) = lock(&self.turns.live).get_mut(message_id) {
                    // The tools block is always first, so clients can fold it in one place.
                    if !matches!(m.blocks.first(), Some(Block::Tools { .. })) {
                        m.blocks.insert(0, Block::Tools { steps: vec![], duration_ms: 0 });
                    }
                    if let Some(Block::Tools { steps, .. }) = m.blocks.first_mut() {
                        steps.push(step.clone());
                    }
                }
                self.set_working(bot_id);
                self.chat_event(
                    chat_id,
                    message_id,
                    ChatEvent::ToolStep { message_id: message_id.to_string(), step },
                );
            }
        }
    }

    /// Run one turn to the end. Waits for earlier turns in the same chat.
    pub async fn run_turn(self: &Arc<Self>, spec: TurnSpec) -> TurnResult {
        let chat_lock = self.chat_lock(&spec.chat_id);
        let _guard = chat_lock.lock().await;
        self.run_turn_locked(spec).await
    }

    /// Run one turn; the caller holds the chat's lock.
    pub async fn run_turn_locked(self: &Arc<Self>, spec: TurnSpec) -> TurnResult {
        if !spec.opts.hidden {
            // The chat is busy again: a quiet compaction waiting for it is off.
            if let Some(c) = lock(&self.turns.compacts).remove(&format!("{}/{}", spec.chat_id, spec.bot_id)) {
                c.cancel();
            }
        }
        let fail = |e: String| TurnResult {
            message_id: String::new(),
            text: String::new(),
            error: Some(e),
            held: false,
        };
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
        if spec.opts.hidden {
            lock(&self.turns.hidden).insert(msg.id.clone());
        }
        if let Err(e) = self.db.insert_message(&mut msg) {
            return fail(e.message);
        }
        if spec.opts.hidden {
            let _ = self.db.archive_message(&msg.id, self.now());
        }
        lock(&self.turns.live).insert(msg.id.clone(), msg.clone());
        self.chat_event(&spec.chat_id, &msg.id, ChatEvent::TurnStarted { message: msg.clone() });
        self.hub.changed(format!("chat:{}", spec.chat_id));
        self.set_going(&bot.id, BotStatus::Thinking);

        let token = new_id("turn");
        let ctx = TurnCtx {
            bot_id: bot.id.clone(),
            chat_id: spec.chat_id.clone(),
            message_id: msg.id.clone(),
            unattended: spec.unattended,
            approval_mode: spec.approval_mode.clone(),
            run_id: spec.run_id.clone(),
            from_owner: spec.from_owner,
            no_tools: spec.opts.no_tools,
        };
        lock(&self.turns.mcp).insert(token.clone(), ctx.clone());
        let cancel = CancellationToken::new();
        lock(&self.turns.cancels).insert(spec.chat_id.clone(), cancel.clone());
        let started = std::time::Instant::now();
        // In a VM only the bot's own folder is there, so its scratch goes inside it.
        let scratch = if self.isolation_of(&bot) == crate::isolation::VM {
            self.config.home.join("bots").join(&bot.id).join("run").join(&msg.id)
        } else {
            self.config.home.join("run").join(&msg.id)
        };
        let mut usage: Vec<Usage> = vec![];
        // The prompt size of the turn's last model call (Claude Code), for the idle compaction.
        let mut context: Option<i64> = None;
        let mut error: Option<String> = None;
        // The session this turn ran in, for what it was told about memory.
        let mut ran_in: Option<String> = None;
        let mut told = crate::memory::Snapshot::default();

        // A hidden unattended turn (tidy, idle compaction, a clear's summary) never waits on a
        // card: nobody sees it, and the nightly pass would stop behind it.
        let quiet = spec.opts.hidden && spec.unattended;
        let mut held = false;
        // A bot or project that has spent its budget waits here for the owner.
        let over = if quiet {
            self.over_budget(&bot).map(|o| {
                format!("Over budget: {} has spent ${:.2} of ${:.2}. Not run.", o.name, o.spent, o.limit)
            })
        } else {
            self.budget_gate(&ctx, &bot).await.err()
        };
        held |= quiet && over.is_some();
        match self.harness(&bot.harness) {
            _ if over.is_some() => error = over,
            Err(e) => error = Some(e.message),
            Ok(harness) => {
                // In a group: who else is here, the shared memory, and what this bot missed.
                let group =
                    if spec.opts.raw { None } else { self.group_turn(&spec.chat_id, &bot, &spec.prompt) };
                let memory_now = crate::memory::Snapshot {
                    bot: crate::memory::load_capped(&self.memory_read(&bot.id).unwrap_or_default()),
                    group: group.as_ref().map(|g| crate::memory::load_capped(&g.memory)),
                    chats: Some(self.chat_index(&bot)),
                    skills: Some(self.skills_context(&bot)),
                };
                told = memory_now.clone();
                // One route, no fallback: a limit waits for its reset, a lost sign-in asks to sign
                // in again. Each try reads the bot and its route afresh, so a sign-in the owner
                // switched to in the meantime is the one used.
                let mut bot = bot.clone();
                // Its saved session was not found: start a new one, told the chat so far.
                let mut lost = false;
                loop {
                    if let Ok(b) = self.db.bot(&bot.id) {
                        bot = b;
                    }
                    let route = match self.route_for(&bot) {
                        Ok(r) => r,
                        Err(e) => {
                            error = Some(e);
                            break;
                        }
                    };
                    let route = &route;
                    let (account, account_dir) = (&route.name, &route.dir);
                    usage.clear();
                    // An API-key account: the agent's model calls go through Bosun's proxy with
                    // this turn's token. The key itself stays in the daemon.
                    let mut env = vec![];
                    let mut account_dir = account_dir.clone();
                    // The exact model and level, as the menu shows them: never left to the agent.
                    let mut model = spec.opts.model.clone().or_else(|| bot.model.clone());
                    let mut effort = Some(bot.settings.effort.clone()).filter(|e| !e.is_empty());
                    let account_key = route.account.as_ref().map(|a| a.id.clone());
                    // A server that does not answer soon does not hold up the turn.
                    let listed = tokio::time::timeout(
                        std::time::Duration::from_secs(5),
                        self.model_choices(&bot.harness, account_key.as_deref(), None),
                    )
                    .await
                    .ok()
                    .flatten();
                    if let Some(list) = listed.filter(|l| !l.is_empty()) {
                        let named = model.as_deref().unwrap_or("");
                        let (m, e) = crate::choices::resolve(&list, named, effort.as_deref().unwrap_or(""));
                        model = Some(m).filter(|m| !m.is_empty());
                        effort = Some(e).filter(|e| !e.is_empty());
                        if spec.opts.cheap
                            && let Some(own) = model.clone()
                            && let Some((m, e)) =
                                crate::choices::cheapest(&list, &own, &lock(&self.usage.prices))
                        {
                            model = Some(m);
                            effort = Some(e).filter(|e| !e.is_empty());
                        }
                    }
                    let mut local_model = false;
                    let mut pi_api = None;
                    let mut codex_config = vec![];
                    if let Some(a) = route.account.as_ref().filter(|a| a.kind == "api") {
                        if let Err(e) = self.account_key(a) {
                            error = Some(format!("The account {} cannot be used: {}", a.name, e.message));
                            break;
                        }
                        lock(&self.usage.proxy).insert(
                            token.clone(),
                            crate::usage::ProxyCtx {
                                who: crate::usage::Who::turn(&ctx),
                                account_id: a.id.clone(),
                                harness: bot.harness.clone(),
                            },
                        );
                        if bot.harness == "pi" {
                            // Pi's extension adds a provider that sends its calls to the proxy,
                            // with the token from its 0600 config: no environment variable.
                        } else if bot.harness == "codex" {
                            codex_config = self.codex_config_for(a);
                            match self.codex_home_for(a) {
                                Ok(dir) => account_dir = Some(dir),
                                Err(e) => {
                                    error = Some(e.message);
                                    break;
                                }
                            }
                            env.push(("BOSUN_API_TOKEN".to_string(), token.clone()));
                        } else {
                            env.push(("ANTHROPIC_BASE_URL".to_string(), self.proxy_base(&a.id)));
                            env.push(("ANTHROPIC_AUTH_TOKEN".to_string(), token.clone()));
                            // Must be set and empty, or Claude Code prefers a key it finds elsewhere.
                            env.push(("ANTHROPIC_API_KEY".to_string(), String::new()));
                        }
                        model = model.or_else(|| Some(a.model.clone()).filter(|m| !m.is_empty()));
                        if a.provider == "openrouter" && bot.harness == "claude" {
                            // Claude Code's own names for Opus, Sonnet, Haiku and Fable mean
                            // nothing to OpenRouter: point them at its "latest" ids, as
                            // OpenRouter's guide does ("[1m]": a million tokens of context).
                            for (var, id) in [
                                ("ANTHROPIC_DEFAULT_FABLE_MODEL", "~anthropic/claude-fable-latest[1m]"),
                                ("ANTHROPIC_DEFAULT_OPUS_MODEL", "~anthropic/claude-opus-latest[1m]"),
                                ("ANTHROPIC_DEFAULT_SONNET_MODEL", "~anthropic/claude-sonnet-latest[1m]"),
                                ("ANTHROPIC_DEFAULT_HAIKU_MODEL", "~anthropic/claude-haiku-latest"),
                            ] {
                                env.push((var.to_string(), id.to_string()));
                            }
                        }
                        if bot.harness == "pi" {
                            let m = model.clone().unwrap_or_else(|| a.model.clone());
                            // A model on this computer says its context and whether it sees pictures;
                            // a provider's are left to Pi's defaults (and pictures assumed).
                            let (context, images) = if crate::localmodels::is_local(&a.provider) {
                                match self.local_model(&a.provider, &crate::usage::api_base(a), &m).await {
                                    Some(s) => (s.context, s.images),
                                    None => (None, false),
                                }
                            } else {
                                (None, true)
                            };
                            // A local model that says it does not think is never asked to.
                            let reasoning = !crate::localmodels::is_local(&a.provider)
                                || self
                                    .local_thinks(&a.provider, &crate::usage::api_base(a), &m)
                                    .await
                                    .unwrap_or(true);
                            if !reasoning {
                                effort = None;
                            }
                            pi_api = Some(crate::harness::pi::PiApi {
                                base: self.proxy_base(&a.id),
                                api: crate::harness::pi::api_for(&a.provider),
                                model: m,
                                context,
                                token: token.clone(),
                                images,
                                reasoning,
                            });
                        } else if crate::localmodels::is_local(&a.provider) && bot.harness != "codex" {
                            // Claude Code asks for its own model names for side work; a local
                            // server has only the one it runs. The same as `splash claude` does.
                            let m = model.clone().unwrap_or_else(|| a.model.clone());
                            for name in [
                                "ANTHROPIC_MODEL",
                                "ANTHROPIC_DEFAULT_OPUS_MODEL",
                                "ANTHROPIC_DEFAULT_SONNET_MODEL",
                                "ANTHROPIC_DEFAULT_HAIKU_MODEL",
                                "ANTHROPIC_SMALL_FAST_MODEL",
                                "CLAUDE_CODE_SUBAGENT_MODEL",
                            ] {
                                env.push((name.to_string(), m.clone()));
                            }
                            // Auto mode's reviewer would be asked of the local model on every call.
                            env.push(("CLAUDE_CODE_AUTO_MODE_SERVER".to_string(), "0".to_string()));
                            if let Some(n) = self.local_context(&crate::usage::api_base(a), &m).await {
                                env.push(("CLAUDE_CODE_MAX_CONTEXT_TOKENS".to_string(), n.to_string()));
                                env.push(("CLAUDE_CODE_AUTO_COMPACT_WINDOW".to_string(), n.to_string()));
                            }
                            local_model = true;
                        }
                    }
                    // Sandboxed: its agent's folder is its own, never the owner's; Claude Code
                    // signs in there with the setup token of the sign-in the turn runs on.
                    if self.isolation_of(&bot) == crate::isolation::SANDBOXED {
                        let api = route.account.as_ref().is_some_and(|a| a.kind == "api");
                        let signin = route
                            .account
                            .as_ref()
                            .filter(|a| a.kind != "api")
                            .map(|a| a.id.clone())
                            .unwrap_or_default();
                        let (dir, more) = self.sandbox_agent(&bot.id, &bot.harness, &signin, api);
                        account_dir = Some(dir);
                        env.extend(more);
                    }
                    let account_dir = &account_dir;
                    // A project's folder must be trusted by this Claude Code account first.
                    if bot.harness == "claude" && bot.project_id.is_some() {
                        let folder = self.bot_cwd(&bot);
                        if let Err(e) = self.ensure_claude_trust(account_dir.as_deref(), &folder) {
                            error = Some(e.message);
                            break;
                        }
                    }
                    let stored = if spec.opts.fresh || lost {
                        None
                    } else {
                        self.db.session_memory(&spec.chat_id, &bot.id, &bot.harness, account).ok().flatten()
                    };
                    // The system prompt keeps the memory the session started with, so the
                    // prompt cache holds; what changed since goes before this turn's words.
                    let stored_seen = stored.as_ref().and_then(|(_, seen, _)| {
                        seen.as_deref().and_then(crate::memory::Snapshot::from_json)
                    });
                    let seen = stored_seen
                        .clone()
                        .map(|s| s.filled(&memory_now))
                        .unwrap_or_else(|| memory_now.clone());
                    // A session from before the snapshot kept the chats and skills: fill it once
                    // and keep that, so later turns don't take today's and break the cache.
                    if stored_seen.is_some_and(|s| s != seen) {
                        let _ = self.db.set_memory_seen(
                            &spec.chat_id,
                            &bot.id,
                            &bot.harness,
                            account,
                            &seen.to_json(),
                        );
                    }
                    let mut before = vec![];
                    if !spec.opts.raw {
                        if let Some((_, _, t)) = &stored {
                            let last = t
                                .as_deref()
                                .and_then(crate::memory::Snapshot::from_json)
                                .map(|s| s.filled(&memory_now))
                                .unwrap_or(seen.clone());
                            before.extend(crate::memory::diff_note(&last, &memory_now));
                        }
                        let moved = !spec.opts.fresh
                            && self.db.session_count(&spec.chat_id, &bot.id).unwrap_or(0) > 0;
                        if stored.is_none() && group.is_none() && (moved || spec.opts.catch_up) {
                            before.extend(self.catch_up(&spec.chat_id, &spec.prompt, moved));
                        }
                    }
                    let mut prompt =
                        group.as_ref().map(|g| g.prompt.clone()).unwrap_or_else(|| spec.prompt.clone());
                    if !before.is_empty() {
                        prompt = format!("{}\n---\n{prompt}", before.join("\n\n"));
                    }
                    if let Some(name) = &spec.opts.skill {
                        prompt = self.skill_prompt(&bot, name, &prompt);
                    }
                    let group_system = group
                        .as_ref()
                        .map(|g| {
                            let mem = seen.group.as_deref().unwrap_or("").trim();
                            format!(
                                "{}\n\n## Group memory\n{}",
                                g.system,
                                if mem.is_empty() { "(empty)" } else { mem }
                            )
                        })
                        .unwrap_or_default();
                    let extra = format!(
                        "{}\n\n{}\n\n{}\n\n{group_system}\n\n{}",
                        self.project_context(&bot),
                        seen.skills.as_deref().unwrap_or(""),
                        seen.chats.as_deref().unwrap_or(""),
                        spec.extra_system
                    );
                    let system_prompt = crate::prompt::system_prompt(&bot, &seen.bot, &extra);
                    let session_id = stored.map(|(sid, _, _)| sid);
                    // Its library skills, where its agent loads them.
                    let laid_out = match self.lay_out_skills(&bot) {
                        Ok(l) => l,
                        Err(e) => {
                            tracing::warn!("skills of {} not laid out: {}", bot.name, e.message);
                            None
                        }
                    };
                    let mut read_dirs = vec![self.memory_dir(&bot)];
                    let (skills_plugin, skills) = match laid_out {
                        Some((root, list)) => {
                            read_dirs.push(root.clone());
                            read_dirs.extend(list.iter().filter_map(|s| s.dir.clone()));
                            let dirs = list.iter().map(|s| root.join("skills").join(&s.name)).collect();
                            (Some(root), dirs)
                        }
                        None => (None, vec![]),
                    };
                    // Sandboxed: the wall goes up before the agent starts, or the turn does not run.
                    let cwd = self.bot_cwd(&bot);
                    let fence = match self
                        .fence_for(
                            &bot,
                            crate::isolation::RunPlace {
                                cwd: &cwd,
                                scratch: &scratch,
                                read_dirs: &read_dirs,
                                account_dir: account_dir.as_deref(),
                                harness: &bot.harness,
                                note: Some((&spec.chat_id, &msg.id)),
                            },
                        )
                        .await
                    {
                        Ok(f) => {
                            // Its token is taken only from its own sandbox (macOS: see `callers`).
                            match &f {
                                Some(f) => self.mark_token(&token, f),
                                None => self.mark_host_token(&token),
                            }
                            f.map(std::sync::Arc::new)
                        }
                        Err(e) => {
                            error = Some(e.message);
                            break;
                        }
                    };
                    let req = TurnRequest {
                        prompt: prompt.clone(),
                        system_prompt: system_prompt.clone(),
                        session_id,
                        model: model.clone(),
                        effort: effort.clone(),
                        extra_mcp: {
                            let list = self.mcp_for_turn(&self.bot_mcp(&bot.id), &token);
                            match fence.as_deref() {
                                Some(crate::isolation::Fence { vm: Some(vm), .. }) => {
                                    crate::vm::mcp_in_vm(list, self.port(), &token, &vm.mounts)
                                }
                                Some(f) if f.relay.is_some() => crate::mcp_ext::local_through(
                                    list,
                                    &format!("127.0.0.1:{}", self.port()),
                                    &token,
                                ),
                                _ => list,
                            }
                        },
                        cwd,
                        account_dir: account_dir.clone(),
                        env,
                        mcp_url: match fence.as_ref().is_some_and(|f| f.vm.is_some()) {
                            true => crate::vm::to_guest(&self.mcp_url(&token)),
                            false => self.mcp_url(&token),
                        },
                        isolated: self.is_isolated(&bot),
                        auto_review: ctx.approval_mode.as_ref().unwrap_or(&bot.approval_mode)
                            == &ApprovalMode::Auto,
                        // Web search is a tool Anthropic's servers run; a local model has none.
                        blocked_tools: {
                            let mut b = self.blocked_tools(&bot.id);
                            if local_model {
                                b.push("WebSearch".into());
                            }
                            // Set to always use workers: it changes no file itself.
                            if crate::library::workers_only(&bot) {
                                b.extend(crate::library::EDIT_TOOLS.iter().map(|t| t.to_string()));
                            }
                            if spec.opts.no_tools {
                                b.extend(AGENT_TOOLS.iter().map(|t| t.to_string()));
                            }
                            b
                        },
                        // Its skills, and its memory folder (chat summaries, journal).
                        read_dirs,
                        skills_plugin,
                        skills,
                        scratch: scratch.clone(),
                        cancel: cancel.clone(),
                        approver: Some(self.approver(&ctx)),
                        asker: Some(self.asker(&ctx)),
                        pi_api,
                        codex_config,
                        fence,
                    };
                    let (tx, mut rx) = mpsc::channel(256);
                    let h = harness.clone();
                    let run = tokio::spawn(async move { h.run_turn(req, tx).await });
                    while let Some(event) = rx.recv().await {
                        if let HarnessEvent::Session(sid) = &event
                            && !spec.opts.fresh
                        {
                            let _ = self.db.set_session_seen(
                                &spec.chat_id,
                                &bot.id,
                                &bot.harness,
                                account,
                                sid,
                                &seen.to_json(),
                            );
                            ran_in = Some(account.clone());
                        }
                        if let HarnessEvent::Context(n) = &event {
                            context = Some(*n);
                        }
                        if let HarnessEvent::Limit { used_percent, resets_at } = &event {
                            self.note_limit(AccountLimit {
                                harness: bot.harness.clone(),
                                account: account.clone(),
                                limited: used_percent.is_some_and(|p| p >= 100.0),
                                used_percent: *used_percent,
                                resets_at: *resets_at,
                                note: String::new(),
                                seen_at: self.now(),
                            });
                        }
                        self.apply_event(&spec.chat_id, &msg.id, &bot.id, event, &mut usage);
                    }
                    let result = run.await;
                    self.record_turn_usage(&ctx, &bot, route, model.as_deref(), &mut usage);
                    match result {
                        Ok(Ok(())) => {
                            self.clear_limit(&bot.harness, account);
                            break;
                        }
                        Ok(Err(e)) => {
                            // The agent's own error line ("Not logged in · Please run /login")
                            // came as reply text: a card or the next try says it better.
                            let said = e.message.trim().to_string();
                            if !said.is_empty() {
                                let _ = self.edit_blocks(&spec.chat_id, &msg.id, |b| {
                                    if let Block::Text { text } = b {
                                        if text.trim() == said {
                                            text.clear();
                                        } else if let Some(rest) = text.trim_end().strip_suffix(&said) {
                                            *text = rest.trim_end().to_string();
                                        }
                                    }
                                });
                            }
                            // A sign-in's usage limit: wait for the reset, then go again. An API
                            // key's rate limit is not a sign-in's and ends the turn as it says.
                            if e.kind == FailKind::UsageLimit && !route.is_api() {
                                self.note_limit_error(&bot.harness, account, &e.message);
                                let resets_at = self.limit_resets_at(&bot.harness, account);
                                if quiet {
                                    held = true;
                                    error = Some("Hit the usage limit. Not run.".into());
                                    break;
                                }
                                match self.wait_for_limit(&ctx, &bot, route, resets_at).await {
                                    crate::agents::After::Again => continue,
                                    crate::agents::After::Stop(why) => {
                                        error = Some(why);
                                        break;
                                    }
                                }
                            }
                            if e.kind == FailKind::LostSession && !lost {
                                lost = true;
                                continue;
                            }
                            // Signed out: a card to sign in again, not a failed turn.
                            if e.kind == FailKind::Auth && !route.is_api() && !cancel.is_cancelled() {
                                if quiet {
                                    held = true;
                                    error = Some(format!(
                                        "{} is not signed in. Not run.",
                                        crate::agents::agent_name(&bot.harness)
                                    ));
                                    break;
                                }
                                match self.wait_for_signin(&ctx, &bot, route).await {
                                    crate::agents::After::Again => continue,
                                    crate::agents::After::Stop(why) => {
                                        error = Some(why);
                                        break;
                                    }
                                }
                            }
                            error = Some(match e.kind {
                                FailKind::Missing => {
                                    format!(
                                        "{} is not installed. Install it in Settings → Harnesses.",
                                        crate::agents::agent_name(&bot.harness)
                                    )
                                }
                                FailKind::Auth => {
                                    format!("The {} CLI is not signed in. {}", bot.harness, e.message)
                                }
                                FailKind::Cancelled => "Stopped.".into(),
                                _ => e.message,
                            });
                            break;
                        }
                        Err(e) => {
                            error = Some(format!("the harness task failed: {e}"));
                            break;
                        }
                    }
                }
            }
        }

        // The bot knows its memory as it is now: what it wrote this turn, and the note it got.
        // Not after a raw turn (`/compact`): it was told nothing, so the change waits for the next.
        if let Some(account) = ran_in.as_ref().filter(|_| !spec.opts.raw) {
            let now = crate::memory::Snapshot {
                bot: crate::memory::load_capped(&self.memory_read(&bot.id).unwrap_or_default()),
                group: told.group.as_ref().map(|_| {
                    crate::memory::load_capped(&self.group_memory_read(&spec.chat_id).unwrap_or_default())
                }),
                chats: Some(self.chat_index(&bot)),
                skills: Some(self.skills_context(&bot)),
            };
            let _ = self.db.set_memory_told(&spec.chat_id, &bot.id, &bot.harness, account, &now.to_json());
        }

        // What was held back of the text was not a secret after all (or it is redacted below).
        if let Some(rest) = lock(&self.turns.held).remove(&msg.id)
            && let Some(m) = lock(&self.turns.live).get_mut(&msg.id)
        {
            match m.blocks.last_mut() {
                Some(Block::Text { text }) => text.push_str(&rest),
                _ => m.blocks.push(Block::Text { text: rest }),
            }
        }
        // Finish: store the message as it stands and tell everyone.
        let mut done = lock(&self.turns.live).remove(&msg.id).unwrap_or(msg);
        if let Some(Block::Tools { duration_ms, .. }) = done.blocks.first_mut() {
            *duration_ms = started.elapsed().as_millis() as i64;
        }
        // A value the vault handed out must not sit in a stored message, however it got there.
        for b in &mut done.blocks {
            match b {
                Block::Text { text } => *text = self.redact(text),
                Block::Tools { steps, .. } => {
                    for s in steps {
                        s.summary = self.redact(&s.summary);
                    }
                }
                _ => {}
            }
        }
        // A note that was cleared (its VM set up) leaves no empty line.
        done.blocks.retain(|b| !matches!(b, Block::Text { text } if text.is_empty()));
        done.status = MessageStatus::Done;
        if let Some(e) = &error {
            done.status = MessageStatus::Error;
            done.blocks.push(Block::Error { message: e.clone() });
        } else if done.blocks.iter().all(|b| matches!(b, Block::Tools { .. })) {
            done.blocks.push(Block::Text { text: "Done.".into() });
        }
        if spec.opts.hidden {
            // Nobody sees it: what it said goes back to the caller only.
            let _ = self.db.delete_message(&done.id);
            lock(&self.turns.hidden).remove(&done.id);
        } else {
            let _ = self.db.save_message(&done);
        }
        lock(&self.turns.mcp).remove(&token);
        self.unmark_token(&token);
        self.close_turn_cards(&done.id);
        lock(&self.usage.proxy).remove(&token);
        lock(&self.usage.allowed).remove(&done.id);
        lock(&self.turns.cancels).remove(&spec.chat_id);
        let _ = std::fs::remove_dir_all(&scratch);
        let status = if error.is_some() {
            BotStatus::Error
        } else if self.needs_owner(&bot.id) {
            BotStatus::Waiting
        } else {
            BotStatus::Idle
        };
        lock(&self.statuses).insert(bot.id.clone(), status);
        // The turn's totals for whoever is watching; the rows are stored already.
        let total = (!usage.is_empty()).then(|| {
            let mut t = Usage::default();
            for u in &usage {
                t.input_tokens += u.input_tokens;
                t.output_tokens += u.output_tokens;
                t.cache_read_tokens += u.cache_read_tokens;
                t.cache_write_tokens += u.cache_write_tokens;
                if let Some(c) = u.cost_usd {
                    t.cost_usd = Some(t.cost_usd.unwrap_or(0.0) + c);
                }
            }
            t.model = usage.iter().find_map(|u| u.model.clone());
            t
        });
        if let Some(n) = context.filter(|_| !spec.opts.hidden) {
            let _ = self.db.set_turn_context(&done.id, n);
        }
        if !spec.opts.hidden {
            self.hub.chat(&spec.chat_id, ChatEvent::Done { message: done.clone(), usage: total });
            // The fake agent stands in for Claude Code in tests.
            if error.is_none() && matches!(bot.harness.as_str(), "claude" | "fake") {
                self.compact_when_quiet(&spec.chat_id, &bot.id, context);
            }
            // A year's sign-in near its end: say so here, while it still works.
            if error.is_none() {
                self.warn_token_ending(&spec.chat_id, &bot);
            }
        }
        self.hub.changed(format!("chat:{}", spec.chat_id));
        self.hub.changed("bots");
        self.hub.changed("groups");
        TurnResult { message_id: done.id.clone(), text: message_text(&done.blocks), error, held }
    }

    /// The last messages of a chat, for a bot that starts a new session in it (it moved to
    /// another account or agent, or the chat is being summed up). Owner and bot words only.
    fn catch_up(&self, chat_id: &str, prompt: &str, moved: bool) -> Option<String> {
        let mut recent = self.db.messages(chat_id, None, CATCH_UP_MESSAGES + 1).ok()?;
        recent.retain(|m| m.status != MessageStatus::Streaming && m.role != Role::System);
        if recent
            .last()
            .is_some_and(|m| m.role == Role::User && prompt.starts_with(message_text(&m.blocks).trim()))
        {
            recent.pop();
        }
        let lines: Vec<String> = recent
            .iter()
            .rev()
            .take(CATCH_UP_MESSAGES as usize)
            .rev()
            .filter_map(|m| {
                let who = if m.role == Role::User { "Owner" } else { "You" };
                let text = message_text(&m.blocks);
                let text = text.trim();
                if text.is_empty() {
                    return None;
                }
                let cut: String = text.chars().take(CATCH_UP_CHARS).collect();
                let more = if cut.len() < text.len() { "…" } else { "" };
                Some(format!("{who}: {}{more}", cut.split_whitespace().collect::<Vec<_>>().join(" ")))
            })
            .collect();
        if lines.is_empty() {
            return None;
        }
        let why = if moved {
            "You now run on another account or harness, so this is a new session"
        } else {
            "This is a new session"
        };
        Some(format!("[{why}. The last messages of this chat, oldest first:\n{}]", lines.join("\n")))
    }

    /// After a big turn, compact the session before the prompt cache runs out, so the owner's
    /// next message does not re-read the whole history at full price. A new turn cancels it.
    fn compact_when_quiet(self: &Arc<Self>, chat_id: &str, bot_id: &str, context: Option<i64>) {
        // The last call's prompt is the session's size. Not the turn's usage: that adds up every
        // call of a many-tool turn and would cross the line on almost any of them.
        if context.unwrap_or(0) <= COMPACT_ABOVE_TOKENS {
            return;
        }
        let key = format!("{chat_id}/{bot_id}");
        let cancel = CancellationToken::new();
        if let Some(old) = lock(&self.turns.compacts).insert(key.clone(), cancel.clone()) {
            old.cancel();
        }
        let (d, chat_id, bot_id) = (self.clone(), chat_id.to_string(), bot_id.to_string());
        tokio::spawn(async move {
            tokio::select! {
                _ = cancel.cancelled() => {}
                _ = tokio::time::sleep(COMPACT_AFTER) => {
                    lock(&d.turns.compacts).remove(&key);
                    let _ = d.compact_bot(&chat_id, &bot_id).await;
                }
            }
        });
    }

    /// Is a quiet compaction waiting for this bot in this chat?
    pub fn compact_waiting(&self, chat_id: &str, bot_id: &str) -> bool {
        lock(&self.turns.compacts).contains_key(&format!("{chat_id}/{bot_id}"))
    }

    /// Compact a bot's session in a chat (`/compact`), quietly. For `chat.compact` and the
    /// idle compaction. Only Claude Code takes it.
    pub async fn compact_bot(self: &Arc<Self>, chat_id: &str, bot_id: &str) -> RpcResult<bool> {
        let bot = self.db.bot(bot_id)?;
        // The fake agent stands in for Claude Code in tests.
        if !matches!(bot.harness.as_str(), "claude" | "fake") {
            return Ok(false);
        }
        let res = self
            .run_turn(TurnSpec {
                chat_id: chat_id.to_string(),
                bot_id: bot.id.clone(),
                prompt: "/compact".into(),
                unattended: true,
                approval_mode: None,
                extra_system: String::new(),
                run_id: None,
                from_owner: false,
                opts: TurnOpts { hidden: true, raw: true, ..Default::default() },
            })
            .await;
        match res.error {
            Some(e) => Err(crate::error::RpcErr::refused(e)),
            None => Ok(true),
        }
    }

    /// `chat.compact`: compact every member's session in a chat.
    pub async fn compact_chat(self: &Arc<Self>, chat_id: &str) -> RpcResult<u32> {
        let chat = self.db.chat(chat_id)?;
        let mut n = 0;
        for bot_id in &chat.bot_ids {
            if self.db.session_count(chat_id, bot_id)? > 0 && self.compact_bot(chat_id, bot_id).await? {
                n += 1;
            }
        }
        Ok(n)
    }

    /// Store what the harness said one account's run used. Calls that went through the API
    /// proxy are stored already, one row each with the provider's own numbers, so the harness's
    /// totals for the same turn are not added again.
    fn record_turn_usage(
        &self,
        ctx: &TurnCtx,
        bot: &Bot,
        route: &Route,
        model: Option<&str>,
        usage: &mut [Usage],
    ) {
        let who = crate::usage::Who::turn(ctx);
        let proxied = route.is_api()
            && self
                .db
                .with(|c| {
                    c.query_row(
                        "SELECT COUNT(*) FROM usage WHERE message_id = ?1 AND account = ?2 AND request_id != ''",
                        [&ctx.message_id, &route.name],
                        |r| r.get::<_, i64>(0),
                    )
                })
                .unwrap_or(0)
                > 0;
        if proxied {
            return;
        }
        let provider = match &route.account {
            Some(a) if a.kind == "api" => a.provider.clone(),
            _ if bot.harness == "codex" => "openai".into(),
            _ => "anthropic".into(),
        };
        for u in usage.iter_mut() {
            if u.model.is_none() {
                u.model = model.map(str::to_string);
            }
            // Pi runs on whichever provider its own sign-in has: it names it in the model.
            let provider = match u.model.as_deref().and_then(|m| m.split_once('/')) {
                Some((p, _)) if bot.harness == "pi" && !route.is_api() => p.to_string(),
                _ => provider.clone(),
            };
            let stored =
                self.record_tokens(&who, &bot.harness, &provider, &route.name, u, !route.is_api(), "");
            if let Err(e) = stored {
                tracing::warn!("could not store usage: {}", e.message);
            }
        }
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
        mentions: &[MentionRef],
        skill: Option<&str>,
    ) -> RpcResult<Message> {
        self.user_message_from(chat_id, text, files, mentions, skill, false)
    }

    /// A message typed into a chat. `limited`: it comes from a paired device without full
    /// control, so it is not the owner's word for a change: what the main agent would do
    /// unasked for the owner becomes a card (which such a device cannot answer).
    pub fn user_message_from(
        self: &Arc<Self>,
        chat_id: &str,
        text: &str,
        files: Vec<(String, String)>,
        mentions: &[MentionRef],
        skill: Option<&str>,
        limited: bool,
    ) -> RpcResult<Message> {
        let chat = self.db.chat(chat_id)?;
        if self.chat_is_clearing(chat_id) {
            return Err(crate::error::RpcErr::refused(
                "This chat is being cleared. Send it again in a moment.",
            ));
        }
        let tags = self.resolve_mentions(mentions)?;
        let responders = self.responders(&chat, text);
        // A skill must be one every bot that answers has: they each run it.
        if let Some(name) = skill {
            for bot_id in &responders {
                if !self.bot_skills(bot_id).iter().any(|s| s.name == name) {
                    let who = self.db.bot(bot_id).map(|b| b.name).unwrap_or_else(|_| "This agent".into());
                    return Err(crate::error::RpcErr::invalid(format!(
                        "{who} has no skill called {name:?}."
                    )));
                }
            }
        }
        let mut blocks = vec![];
        if let Some(name) = skill {
            blocks.push(Block::SkillUse { name: name.to_string() });
        }
        if !text.trim().is_empty() {
            blocks.push(Block::Text { text: text.to_string() });
        }
        blocks.extend(tags.iter().map(|t| t.block.clone()));
        let mut paths = vec![];
        for (name, path) in files {
            // A picture the owner attached shows as a picture (opened in the same viewer as the
            // bot's); the agent still gets its path. Anything else stays a file chip.
            match self.attached_picture(&path) {
                Some(url) => blocks.push(Block::Image { url, alt: name }),
                None => blocks.push(Block::Attachment { name, path: path.clone() }),
            }
            paths.push(path);
        }
        // Writing below a question answers it in the owner's own words: its buttons go.
        self.skip_open_questions(chat_id)?;
        // Writing in a chat means the owner has read it.
        self.db.mark_read(chat_id, None)?;
        let msg = self.post_message(chat_id, Role::User, None, blocks)?;
        if limited {
            // Remembered with the message: sent again or queued again, it stays a limited one.
            self.db.kv_set(&format!("{LIMITED_MSG}{}", msg.id), "1")?;
        }
        let specs = self.owner_specs(chat_id, responders, text, &paths, &tags, skill, !limited);
        self.enqueue(chat_id, &msg.id, specs, false);
        if chat.kind == ChatKind::Group {
            self.hub.changed("groups");
        }
        Ok(msg)
    }

    /// The turns of an owner's message: one per bot that answers, each told about the tags.
    #[allow(clippy::too_many_arguments)]
    fn owner_specs(
        &self,
        chat_id: &str,
        responders: Vec<String>,
        text: &str,
        paths: &[String],
        tags: &[crate::mentions::Tagged],
        skill: Option<&str>,
        from_owner: bool,
    ) -> Vec<TurnSpec> {
        let mut prompt = text.to_string();
        if !paths.is_empty() {
            prompt.push_str("\n\nAttached files:");
        }
        for path in paths {
            prompt.push_str(&format!("\n- {path}"));
        }
        responders
            .into_iter()
            .map(|bot_id| TurnSpec {
                opts: TurnOpts { skill: skill.map(str::to_string), ..Default::default() },
                chat_id: chat_id.to_string(),
                extra_system: self
                    .db
                    .bot(&bot_id)
                    .map(|me| crate::mentions::mention_context(&me, tags))
                    .unwrap_or_default(),
                bot_id,
                prompt: prompt.clone(),
                unattended: false,
                approval_mode: None,
                run_id: None,
                from_owner,
            })
            .collect()
    }

    /// Queue a stored owner's message again, read back from its blocks: its words, skill, tags
    /// and files (a picture as the copy the daemon kept).
    /// `answered`: bots that replied to it already (left out); `started` when some did.
    fn queue_stored(self: &Arc<Self>, msg: &Message, answered: &[String]) -> RpcResult<()> {
        let chat = self.db.chat(&msg.chat_id)?;
        let (mut text, mut skill, mut refs, mut paths) = (vec![], None, vec![], vec![]);
        for b in &msg.blocks {
            match b {
                Block::Text { text: t } => text.push(t.clone()),
                Block::SkillUse { name } => skill = Some(name.clone()),
                Block::Mention { kind, id, label, .. } => {
                    refs.push(MentionRef { kind: kind.clone(), id: id.clone(), label: label.clone() })
                }
                Block::Attachment { path, .. } => paths.push(path.clone()),
                Block::Image { url, .. } => {
                    if let Some(id) = url.strip_prefix(crate::computers::SHOT_SCHEME) {
                        let path = self.config.home.join("shots").join(format!("{id}.png"));
                        paths.push(path.display().to_string());
                    }
                }
                _ => {}
            }
        }
        let text = text.join("\n");
        // A tag whose bot or project is gone since is left out rather than refusing the message.
        let tags: Vec<_> = refs
            .iter()
            .filter_map(|r| self.resolve_mentions(std::slice::from_ref(r)).ok())
            .flatten()
            .collect();
        let responders: Vec<String> =
            self.responders(&chat, &text).into_iter().filter(|b| !answered.contains(b)).collect();
        let from_owner = self.db.kv_get(&format!("{LIMITED_MSG}{}", msg.id))?.is_none();
        let specs =
            self.owner_specs(&msg.chat_id, responders, &text, &paths, &tags, skill.as_deref(), from_owner);
        if specs.is_empty() {
            return Err(crate::error::RpcErr::invalid("no agent answers in that chat"));
        }
        self.enqueue(&msg.chat_id, &msg.id, specs, !answered.is_empty());
        Ok(())
    }

    /// After a restart: the owner's messages that waited in the queue (it lives in memory) are
    /// the ones at the end of a chat with no answer below them. Recent ones (under an hour) are
    /// queued again in order; older ones are marked not sent, with Send again in the apps, so a
    /// stale request never runs by itself.
    pub fn requeue_unsent(self: &Arc<Self>) {
        let now = self.config.clock.now_ms();
        let chats = self.db.chats().unwrap_or_default();
        for chat in chats.iter().filter(|c| matches!(c.kind, ChatKind::Bot | ChatKind::Group)) {
            let recent = self.db.messages(&chat.id, None, 50).unwrap_or_default();
            let mut back = recent.iter().rev().peekable();
            let mut waiting: Vec<&Message> = vec![];
            while let Some(m) = back.next_if(|m| m.role == Role::User) {
                if m.status == MessageStatus::Done {
                    waiting.push(m);
                }
            }
            // A group message some bots answered before the stop: the others answer it first,
            // under the same hour (a stale one is left as it is: its answers so far stand).
            let mut answered: Vec<String> = vec![];
            while let Some(m) = back.next_if(|m| m.role == Role::Bot) {
                answered.extend(m.bot_id.clone());
            }
            if let Some(m) = back.next_if(|m| m.role == Role::User)
                && !answered.is_empty()
                && m.status == MessageStatus::Done
                && now - m.created_at < REQUEUE_WITHIN_MS
            {
                let _ = self.queue_stored(m, &answered);
            }
            for m in waiting.into_iter().rev() {
                let fresh = now - m.created_at < REQUEUE_WITHIN_MS;
                if fresh && self.queue_stored(m, &[]).is_ok() {
                    continue;
                }
                let mut m = m.clone();
                m.status = MessageStatus::Error;
                if let Err(e) = self.db.save_message(&m) {
                    tracing::warn!("marking {} not sent: {}", m.id, e.message);
                }
                self.hub.changed(format!("chat:{}", m.chat_id));
            }
        }
    }

    /// The owner sends a message marked not sent (see [`Self::requeue_unsent`]) again.
    pub fn resend(self: &Arc<Self>, message_id: &str) -> RpcResult<()> {
        // One conditional update: of two Send agains at once, only one finds it not sent.
        if !self.db.mark_resent(message_id)? {
            return Err(crate::error::RpcErr::invalid("that message was sent"));
        }
        let m = self.db.message(message_id)?;
        self.queue_stored(&m, &[])?;
        self.hub.changed(format!("chat:{}", m.chat_id));
        Ok(())
    }

    /// Queue an owner's message's turns behind whatever runs in the chat. Each queued message
    /// gets one runner; a runner takes the front of the queue once the chat is free, so the
    /// queue's order (which the owner can change) is the order they run in.
    fn enqueue(self: &Arc<Self>, chat_id: &str, message_id: &str, specs: Vec<TurnSpec>, started: bool) {
        if specs.is_empty() {
            return;
        }
        lock(&self.turns.queue).entry(chat_id.to_string()).or_default().push_back(Queued {
            message_id: message_id.to_string(),
            specs,
            started,
        });
        self.hub.changed("queue");
        self.spawn_runner(chat_id);
    }

    /// One runner per queued message: once the chat is free it runs the queue's front.
    fn spawn_runner(self: &Arc<Self>, chat_id: &str) {
        let d = self.clone();
        let chat_id = chat_id.to_string();
        tokio::spawn(async move {
            let chat_lock = d.chat_lock(&chat_id);
            let _guard = chat_lock.lock().await;
            let superseded = Arc::new(std::sync::atomic::AtomicBool::new(false));
            let next = {
                let mut all = lock(&d.turns.queue);
                let next = all.get_mut(&chat_id).and_then(|q| q.pop_front());
                if all.get(&chat_id).is_some_and(|q| q.is_empty()) {
                    all.remove(&chat_id);
                }
                // Marked running under the queue's lock, so a Send now sees either the message
                // still queued or this runner's flag, never neither.
                if let Some(n) = &next {
                    lock(&d.turns.running)
                        .insert(chat_id.clone(), (n.message_id.clone(), superseded.clone()));
                }
                next
            };
            // Taken back by the owner: the runner has nothing left to do.
            let Some(next) = next else { return };
            d.hub.changed("queue");
            let mut specs = std::collections::VecDeque::from(next.specs);
            let mut started = next.started;
            while !superseded.load(std::sync::atomic::Ordering::SeqCst) {
                let Some(spec) = specs.pop_front() else { break };
                started = true;
                d.run_turn_locked(spec).await;
            }
            lock(&d.turns.running).remove(&chat_id);
            // Send now on another message: this one's other responders wait behind it rather
            // than run first.
            if !specs.is_empty() {
                {
                    let mut all = lock(&d.turns.queue);
                    let q = all.entry(chat_id.clone()).or_default();
                    let at = q.len().min(1);
                    q.insert(at, Queued { message_id: next.message_id, specs: specs.into(), started });
                }
                d.hub.changed("queue");
                d.spawn_runner(&chat_id);
            }
        });
    }

    /// A chat's newest message for a list's preview: one still waiting to be sent is not in the
    /// chat yet, so it is not the last line.
    pub fn last_sent_message(&self, chat_id: &str) -> RpcResult<Option<Message>> {
        let waiting: Vec<String> = self.queued().remove(chat_id).unwrap_or_default();
        if waiting.is_empty() {
            return self.db.last_message(chat_id);
        }
        let recent = self.db.messages(chat_id, None, waiting.len() as i64 + 1)?;
        Ok(recent.into_iter().rev().find(|m| !waiting.contains(&m.id)))
    }

    /// The owner's messages that wait to be sent, per chat, in the order they will run.
    pub fn queued(&self) -> HashMap<String, Vec<String>> {
        lock(&self.turns.queue)
            .iter()
            // One some bots answered already is in the chat, not waiting to be sent.
            .map(|(chat, q)| {
                (chat.clone(), q.iter().filter(|x| !x.started).map(|x| x.message_id.clone()).collect())
            })
            .collect()
    }

    /// Send a waiting message now: it goes to the front, and the turn running in the chat stops
    /// (a card it waits on closes with it), so this message runs next.
    pub fn steer(&self, chat_id: &str, message_id: &str) -> RpcResult<()> {
        // The turn running now, taken before the queue changes: if it ends meanwhile, the steered
        // message's own turn may start, and that one must not be cancelled.
        let running_turn = lock(&self.turns.cancels).get(chat_id).cloned();
        {
            let mut all = lock(&self.turns.queue);
            let q = all
                .get_mut(chat_id)
                .ok_or_else(|| crate::error::RpcErr::invalid("nothing waits in that chat"))?;
            let at = q.iter().position(|x| x.message_id == message_id).ok_or_else(|| {
                crate::error::RpcErr::invalid("that message is not waiting: it may have started")
            })?;
            let item = q.remove(at).expect("found above");
            q.push_front(item);
            // Still under the queue's lock, so the runner of the steered message cannot have
            // registered yet: the flag set is the older message's.
            if let Some((_, superseded)) = lock(&self.turns.running).get(chat_id) {
                superseded.store(true, std::sync::atomic::Ordering::SeqCst);
            }
        }
        self.hub.changed("queue");
        if let Some(turn) = running_turn {
            turn.cancel();
        }
        Ok(())
    }

    /// Take a waiting message back before it runs: it leaves the chat and the queue. Returns its
    /// text, so the owner can edit it and send it again.
    pub fn unqueue(&self, chat_id: &str, message_id: &str) -> RpcResult<String> {
        {
            let mut all = lock(&self.turns.queue);
            let q = all
                .get_mut(chat_id)
                .ok_or_else(|| crate::error::RpcErr::invalid("nothing waits in that chat"))?;
            let at = q.iter().position(|x| x.message_id == message_id).ok_or_else(|| {
                crate::error::RpcErr::invalid("that message is not waiting: it may have started")
            })?;
            if q[at].started {
                return Err(crate::error::RpcErr::invalid(
                    "some agents have answered that message already; the rest answer in turn",
                ));
            }
            q.remove(at);
            if q.is_empty() {
                all.remove(chat_id);
            }
        }
        let text = self.db.message(message_id).map(|m| message_text(&m.blocks)).unwrap_or_default();
        self.db.delete_message(message_id)?;
        self.hub.changed("queue");
        self.hub.changed(format!("chat:{chat_id}"));
        Ok(text)
    }

    /// A turn's prompt when the owner picked a skill. Claude Code runs a plugin skill typed as
    /// the prompt's first word (`/bosun:<name> …`, documented for `-p` runs), so it gets that;
    /// Codex runs a skill named with `$<name>` (its harness adds the skill itself to the turn);
    /// every other agent is told the skill's name and file before the owner's words.
    pub fn skill_prompt(&self, bot: &Bot, name: &str, prompt: &str) -> String {
        // The fake agent stands in for Claude Code in tests.
        if matches!(bot.harness.as_str(), "claude" | "fake") {
            return format!("/{}:{name} {prompt}", crate::library::PLUGIN_NAME);
        }
        if bot.harness == "codex" {
            return format!("${name} {prompt}");
        }
        let file = self
            .bot_skills(&bot.id)
            .into_iter()
            .find(|s| s.name == name)
            .map(|s| s.file.display().to_string())
            .unwrap_or_default();
        format!("Use your skill `{name}` ({file}) for this:\n\n{prompt}")
    }

    /// Which bots answer a message in this chat.
    pub fn responders(&self, chat: &Chat, text: &str) -> Vec<String> {
        if chat.kind == ChatKind::Group {
            return self.group_responders(chat, text);
        }
        chat.bot_ids.iter().take(1).cloned().collect()
    }
}
