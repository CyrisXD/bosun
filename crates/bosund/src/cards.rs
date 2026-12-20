//! Cards: questions, approvals and vault requests that sit in a chat until the owner answers.
//! A card never blocks the chat. Only the one tool call that needs the answer waits.

use std::sync::Arc;

use bosun_proto::*;
use serde_json::{Value, json};
use tokio::sync::oneshot;

use crate::db::{Card, new_id};
use crate::error::{RpcErr, RpcResult};
use crate::turns::{TurnCtx, TurnSpec};
use crate::{Daemon, lock};

/// What a code card's waiter hears before the code itself, so no other answer reads as a code.
pub const CODE_PREFIX: &str = "code:";

/// Could this be a code a site sent by text or email?
pub fn is_sign_in_code(code: &str) -> bool {
    (4..=12).contains(&code.len()) && code.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

/// Unattended cards (from routines and webhooks) expire after this long.
pub const UNATTENDED_EXPIRY_MS: i64 = 30 * 60 * 1000;

impl Daemon {
    /// Put a card in the chat as a block of the turn's message. Returns the card id.
    pub fn post_card(
        &self,
        ctx: &TurnCtx,
        kind: &str,
        payload: Value,
        make: impl FnOnce(&str, Option<i64>) -> Block,
    ) -> RpcResult<String> {
        let id = new_id("card");
        let now = self.now();
        let expires_at = ctx.unattended.then_some(now + UNATTENDED_EXPIRY_MS);
        // Whether the owner started the turn that asks. The turn that brings the answer back is
        // the owner's only if this one was (see `TurnCtx::from_owner`).
        let mut payload = payload;
        if let Some(o) = payload.as_object_mut() {
            o.insert("from_owner".into(), json!(ctx.from_owner));
        }
        // A bot answering another bot runs in their direct chat, which the owner never opens. Its
        // card goes to the bot's own chat as a message of its own, where "Show" finds it; the
        // turn it belongs to is kept, so the card closes with that turn.
        let (chat_id, message_id) = match self.away_from_owner(ctx) {
            Some((own_chat, asker)) => {
                if let Some(o) = payload.as_object_mut() {
                    o.insert("turn".into(), json!(ctx.message_id));
                    o.insert("asked_by".into(), json!(asker));
                }
                let m = self.post_message(
                    &own_chat,
                    Role::Bot,
                    Some(ctx.bot_id.clone()),
                    vec![Block::Text { text: format!("{asker} asked me something. To answer, I need you:") }],
                )?;
                (own_chat, m.id)
            }
            None => (ctx.chat_id.clone(), ctx.message_id.clone()),
        };
        self.db.insert_card(&Card {
            id: id.clone(),
            chat_id: chat_id.clone(),
            message_id: message_id.clone(),
            bot_id: ctx.bot_id.clone(),
            kind: kind.into(),
            payload,
            status: "pending".into(),
            answer: None,
            created_at: now,
            expires_at,
        })?;
        self.push_block(&chat_id, &message_id, make(&id, expires_at))?;
        self.set_status(&ctx.bot_id, BotStatus::Waiting);
        self.hub.changed("cards");
        self.turns.card_posted.notify_waiters();
        Ok(id)
    }

    /// A turn in a direct chat (a bot answering another bot): the bot's own chat and the name of
    /// the bot that asked.
    fn away_from_owner(&self, ctx: &TurnCtx) -> Option<(String, String)> {
        let chat = self.db.chat(&ctx.chat_id).ok()?;
        if chat.kind != ChatKind::Direct {
            return None;
        }
        let me = self.db.bot(&ctx.bot_id).ok()?;
        let asker = chat
            .id
            .strip_prefix("direct_")
            .and_then(|ids| {
                self.db.bots().ok()?.into_iter().find(|b| b.id != me.id && ids.contains(b.id.as_str()))
            })
            .map(|b| b.name)
            .unwrap_or_else(|| "Another agent".into());
        Some((me.chat_id, asker))
    }

    /// Put a card in the chat as a message of its own, for something that happens outside a turn
    /// (a worker asking). Returns the card id.
    pub fn post_card_message(
        &self,
        chat_id: &str,
        bot_id: &str,
        kind: &str,
        payload: Value,
        expires_at: Option<i64>,
        make: impl FnOnce(&str) -> Block,
    ) -> RpcResult<String> {
        let id = new_id("card");
        let message = self.post_message(chat_id, Role::Bot, Some(bot_id.to_string()), vec![make(&id)])?;
        self.db.insert_card(&Card {
            id: id.clone(),
            chat_id: chat_id.into(),
            message_id: message.id,
            bot_id: bot_id.into(),
            kind: kind.into(),
            payload,
            status: "pending".into(),
            answer: None,
            created_at: self.now(),
            expires_at,
        })?;
        self.set_status(bot_id, BotStatus::Waiting);
        self.hub.changed("cards");
        Ok(id)
    }

    /// Every card that waits for the owner, oldest first, each with its block from the chat.
    pub fn pending_card_list(&self) -> RpcResult<Vec<bosun_proto::PendingCard>> {
        let mut cards = self.db.pending_cards()?;
        cards.sort_by_key(|c| c.created_at);
        Ok(cards
            .into_iter()
            .map(|c| {
                let block = self.db.message(&c.message_id).ok().and_then(|m| {
                    m.blocks.into_iter().find(|b| {
                        serde_json::to_value(b).is_ok_and(|v| v["card_id"].as_str() == Some(c.id.as_str()))
                    })
                });
                bosun_proto::PendingCard {
                    card_id: c.id,
                    kind: c.kind,
                    chat_id: c.chat_id,
                    bot_id: c.bot_id,
                    message_id: c.message_id,
                    created_at: c.created_at,
                    expires_at: c.expires_at,
                    block,
                }
            })
            .collect())
    }

    /// Wait for the owner's answer to a card. Unattended cards give up at their expiry.
    pub async fn wait_card(&self, card_id: &str, expires_at: Option<i64>) -> String {
        self.wait_card_as(card_id, expires_at, "expired").await
    }

    /// The same, saying what an unanswered card shows and returns ("expired" or "gone").
    pub async fn wait_card_as(&self, card_id: &str, expires_at: Option<i64>, unanswered: &str) -> String {
        let (tx, rx) = oneshot::channel();
        lock(&self.turns.waiters).insert(card_id.to_string(), tx);
        // Whoever asked may stop waiting before anyone answers: its agent gave up on the call, or
        // its turn was stopped. The card then closes as "gone" instead of staying open for good.
        struct Waiting<'a> {
            d: &'a Daemon,
            card_id: &'a str,
            over: bool,
        }
        impl Drop for Waiting<'_> {
            fn drop(&mut self) {
                if !self.over {
                    // Closed first: an answer that arrives right now finds the card closed, not
                    // a card with nobody waiting (which would start a new turn).
                    let _ = self.d.retire_card(self.card_id, "gone");
                    lock(&self.d.turns.waiters).remove(self.card_id);
                }
            }
        }
        let mut waiting = Waiting { d: self, card_id, over: false };
        let wait_ms = expires_at.map(|at| (at - self.now()).max(0) as u64);
        let answer = match wait_ms {
            Some(ms) => tokio::select! {
                a = rx => a.ok(),
                _ = tokio::time::sleep(std::time::Duration::from_millis(ms)) => None,
                _ = self.shutdown.cancelled() => None,
            },
            None => tokio::select! {
                a = rx => a.ok(),
                _ = self.shutdown.cancelled() => None,
            },
        };
        waiting.over = true;
        match answer {
            Some(a) => a,
            None => {
                lock(&self.turns.waiters).remove(card_id);
                let _ = self.retire_card(card_id, unanswered);
                unanswered.into()
            }
        }
    }

    /// Cards from before a restart that something was waiting on: nothing waits on them now, so
    /// an answer would do nothing. Cards that start a new turn when answered stay open.
    pub fn close_stale_waiting_cards(&self) {
        for card in self.db.pending_cards().unwrap_or_default() {
            if matches!(card.kind.as_str(), "approval" | "vault" | "budget" | "code" | "limit" | "signin") {
                let _ = self.retire_card(&card.id, "gone");
            }
        }
    }

    /// A turn ended. Whatever it still asked the owner ends with it, even if one of its calls is
    /// still held open somewhere (a program the agent left running).
    pub fn close_turn_cards(&self, message_id: &str) {
        for card in self.db.pending_cards().unwrap_or_default() {
            if (card.message_id == message_id || card.payload["turn"].as_str() == Some(message_id))
                && matches!(card.kind.as_str(), "approval" | "vault" | "budget" | "code" | "limit" | "signin")
            {
                let _ = self.retire_card(&card.id, "gone");
                lock(&self.turns.waiters).remove(&card.id);
            }
        }
    }

    pub(crate) fn set_card_block(&self, card: &Card, value: &str) -> RpcResult<()> {
        self.hub.changed("cards");
        let (id, value) = (card.id.clone(), value.to_string());
        self.edit_blocks(&card.chat_id, &card.message_id, move |b| match b {
            Block::Decision { card_id, answer, .. } if *card_id == id => *answer = Some(value.clone()),
            Block::Approval { card_id, decision, .. } if *card_id == id => *decision = Some(value.clone()),
            Block::Vault { card_id, decision, .. } if *card_id == id => *decision = Some(value.clone()),
            Block::Budget { card_id, decision, .. } if *card_id == id => *decision = Some(value.clone()),
            Block::Code { card_id, answer, .. } if *card_id == id => *answer = Some(value.clone()),
            Block::Limit { card_id, answer, .. } if *card_id == id => *answer = Some(value.clone()),
            Block::SignIn { card_id, answer, .. } if *card_id == id => *answer = Some(value.clone()),
            _ => {}
        })
    }

    /// Mark a card expired: the action it guarded is not done.
    pub fn expire_card(&self, card_id: &str) -> RpcResult<()> {
        self.retire_card(card_id, "expired")
    }

    /// Close a card nobody answered here. `value` is what the card then shows: "expired", or
    /// "gone" when whoever asked no longer waits (answered in its terminal, or it ended).
    pub fn retire_card(&self, card_id: &str, value: &str) -> RpcResult<()> {
        let card = self.db.card(card_id)?;
        if card.status != "pending" {
            return Ok(());
        }
        if !self.db.close_card(card_id, "expired", value)? {
            return Ok(());
        }
        self.set_card_block(&card, value)?;
        self.refresh_waiting(&card.bot_id);
        Ok(())
    }

    /// The owner wrote in a chat instead of answering its open questions: those questions close,
    /// since their options may not have fit. Questions a worker still waits on stay open.
    pub fn skip_open_questions(&self, chat_id: &str) -> RpcResult<()> {
        let open: Vec<Card> = self
            .db
            .pending_cards()?
            .into_iter()
            .filter(|c| c.chat_id == chat_id && c.kind == "decision" && !c.payload["worker_id"].is_string())
            .filter(|c| !lock(&self.turns.waiters).contains_key(&c.id))
            .collect();
        for card in open {
            if self.db.close_card(&card.id, "expired", "skipped")? {
                self.set_card_block(&card, "skipped")?;
                self.refresh_waiting(&card.bot_id);
            }
        }
        Ok(())
    }

    /// Expire every pending card whose time has passed.
    pub fn expire_due_cards(&self) -> RpcResult<usize> {
        let now = self.now();
        let due: Vec<Card> = self
            .db
            .pending_cards()?
            .into_iter()
            .filter(|c| c.expires_at.is_some_and(|at| at <= now))
            .collect();
        for card in &due {
            // Closed first: whoever waits must find it closed when it wakes.
            let waiter = lock(&self.turns.waiters).remove(&card.id);
            self.expire_card(&card.id)?;
            if let Some(tx) = waiter {
                let _ = tx.send("expired".into());
            }
        }
        Ok(due.len())
    }

    /// Is the owner needed: a card of this bot waits, or one of its workers does.
    pub fn needs_owner(&self, bot_id: &str) -> bool {
        self.db.pending_cards_for(bot_id).unwrap_or(0) > 0
            || self.db.workers(Some(bot_id)).is_ok_and(|all| all.iter().any(|r| r.w.status == "waiting"))
    }

    /// Bring a bot's status in line with whether the owner is needed. Nothing waits any more:
    /// a bot that showed "needs you" goes back to its turn if one is running, else to rest.
    /// Something waits: a resting bot shows it (a bot in a turn shows it from `post_card`).
    pub fn refresh_waiting(&self, bot_id: &str) {
        let needs = self.needs_owner(bot_id);
        let current = lock(&self.statuses).get(bot_id).cloned().unwrap_or(BotStatus::Idle);
        match (needs, current) {
            (false, BotStatus::Waiting) => {
                let back = if self.in_turn(bot_id) { BotStatus::Working } else { BotStatus::Idle };
                self.set_status(bot_id, back)
            }
            (true, BotStatus::Idle | BotStatus::Working | BotStatus::Thinking) => {
                self.set_status(bot_id, BotStatus::Waiting)
            }
            _ => {}
        }
    }

    /// The owner answered a card.
    pub fn answer_card(self: &Arc<Self>, card_id: &str, answer: &str) -> RpcResult<()> {
        let card = self.db.card(card_id)?;
        // The code from Claude Code's sign-in page, for a sign-in running in a VM: the card was
        // answered ("signin") when it started.
        if card.kind == "signin"
            && let Some(code) = answer.strip_prefix("code:")
        {
            return self.vm_signin_code(card_id, code);
        }
        if card.status != "pending" {
            return Err(RpcErr::refused(format!("this card is already {}", card.status)));
        }
        if card.expires_at.is_some_and(|at| at <= self.now()) {
            self.expire_card(card_id)?;
            return Err(RpcErr::refused("this card has expired"));
        }
        match card.kind.as_str() {
            "decision" => {
                let options: Vec<String> =
                    serde_json::from_value(card.payload["options"].clone()).unwrap_or_default();
                if !options.is_empty() && !options.iter().any(|o| o == answer) {
                    return Err(RpcErr::invalid(format!("{answer:?} is not one of the options")));
                }
                self.db.answer_card(card_id, answer)?;
                self.set_card_block(&card, answer)?;
                self.refresh_waiting(&card.bot_id);
                // A worker asked and still waits: the answer goes to it, not to the bot.
                if let Some(tx) = lock(&self.turns.waiters).remove(card_id) {
                    let _ = tx.send(answer.to_string());
                    return Ok(());
                }
                if card.payload["worker_id"].is_string() {
                    return Ok(());
                }
                let question = card.payload["question"].as_str().unwrap_or("");
                self.spawn_turn(TurnSpec {
                    opts: Default::default(),
                    chat_id: card.chat_id.clone(),
                    bot_id: card.bot_id.clone(),
                    prompt: format!("[card answer] You asked: {question}\n---\nThe owner chose: {answer}"),
                    unattended: false,
                    approval_mode: None,
                    extra_system: String::new(),
                    run_id: None,
                    from_owner: card.payload["from_owner"].as_bool().unwrap_or(false),
                });
            }
            "approval" | "approve" | "vault" | "trust" => {
                if !matches!(answer, "allow" | "always" | "deny" | "never") {
                    return Err(RpcErr::invalid("answer with allow, always, deny or never"));
                }
                // Trusting a folder for Claude Code is done here, so it holds even if the turn
                // that asked is gone.
                if card.kind == "trust" && matches!(answer, "allow" | "always") {
                    self.apply_trust_card(&card.payload)?;
                }
                self.db.answer_card(card_id, answer)?;
                self.set_card_block(&card, answer)?;
                // "Always" and "never" grow the bot's allow and block lists.
                if let (Some(tool), Some(rule)) = (
                    card.payload["rule_key"].as_str(),
                    match answer {
                        "always" => Some("allow"),
                        "never" => Some("block"),
                        _ => None,
                    },
                ) {
                    self.db.set_approval_rule(&card.bot_id, tool, rule, self.now())?;
                    self.hub.changed("approvals");
                }
                self.refresh_waiting(&card.bot_id);
                let waiter = lock(&self.turns.waiters).remove(card_id);
                match waiter {
                    // A tool call is waiting on this card: let it go on.
                    Some(tx) => {
                        let _ = tx.send(answer.to_string());
                    }
                    // A trust card nobody waits on: the folder is trusted for next time.
                    None if card.kind == "trust" => {}
                    // A worker's request whose worker no longer waits: nothing to do.
                    None if card.payload["worker_id"].is_string() => {}
                    // Nothing is waiting (the bot ended its turn): tell it in a new turn.
                    None => {
                        let what = card.payload["intent"].as_str().unwrap_or("your request");
                        let verdict = if matches!(answer, "deny" | "never") { "denied" } else { "approved" };
                        self.spawn_turn(TurnSpec {
                            opts: Default::default(),
                            chat_id: card.chat_id.clone(),
                            bot_id: card.bot_id.clone(),
                            prompt: format!(
                                "[card answer] You asked to: {what}\n---\nThe owner {verdict} it."
                            ),
                            unattended: false,
                            approval_mode: None,
                            extra_system: String::new(),
                            run_id: None,
                            from_owner: card.payload["from_owner"].as_bool().unwrap_or(false),
                        });
                    }
                }
            }
            // The main bot asked to change Bosun itself. The change is made here, from what the
            // card stored, so it is exactly what the owner saw. "Always" is a plain yes: nothing
            // remembers it.
            "manage" => {
                if !matches!(answer, "allow" | "always" | "deny" | "never") {
                    return Err(RpcErr::invalid("answer with allow or deny"));
                }
                self.db.answer_card(card_id, answer)?;
                self.set_card_block(&card, answer)?;
                self.refresh_waiting(&card.bot_id);
                self.manage_card_answered(card, matches!(answer, "allow" | "always"));
            }
            // Over budget: allow this once, raise the budget, or stop. The held turn or worker
            // is waiting on the card; if it is gone, a raise still counts for next time.
            "budget" => {
                if !matches!(answer, "once" | "raise" | "stop") {
                    return Err(RpcErr::invalid("answer with once, raise or stop"));
                }
                // The answer is taken first: only the one answer that wins raises the budget.
                self.db.answer_card(card_id, answer)?;
                // A raise that cannot be made must not leave the turn waiting on a closed card:
                // whoever waits hears "stop", and the owner hears why.
                let raised = if answer == "raise" { self.apply_budget_card(&card.payload) } else { Ok(()) };
                let heard = if raised.is_ok() { answer } else { "stop" };
                self.set_card_block(&card, heard)?;
                self.refresh_waiting(&card.bot_id);
                if let Some(tx) = lock(&self.turns.waiters).remove(card_id) {
                    let _ = tx.send(heard.to_string());
                }
                raised?;
            }
            // A sign-in code from a text or email. The code goes straight to the tool call that
            // waits and is filled into the page; it is never stored, shown or told to the bot.
            // An empty answer declines.
            "code" => {
                let code: String = answer.chars().filter(|c| !c.is_whitespace()).collect();
                let declined = code.is_empty();
                if !declined && !is_sign_in_code(&code) {
                    return Err(RpcErr::invalid("a code is 4 to 12 letters, digits or dashes"));
                }
                let shown = if declined { "declined" } else { "given" };
                self.db.answer_card(card_id, shown)?;
                let waiter = lock(&self.turns.waiters).remove(card_id);
                let Some(tx) = waiter else {
                    self.set_card_block(&card, "gone")?;
                    self.refresh_waiting(&card.bot_id);
                    return Err(RpcErr::refused("the agent no longer waits for this code"));
                };
                self.set_card_block(&card, shown)?;
                self.refresh_waiting(&card.bot_id);
                let _ = tx.send(if declined { "declined".into() } else { format!("{CODE_PREFIX}{code}") });
            }
            // A turn waits for a usage limit: go now, go on another sign-in ("switched", from
            // the Agents page), or stop.
            "limit" => {
                if !matches!(answer, "now" | "switched" | "stop") {
                    return Err(RpcErr::invalid("answer with now or stop"));
                }
                self.db.answer_card(card_id, answer)?;
                self.set_card_block(&card, answer)?;
                self.refresh_waiting(&card.bot_id);
                if let Some(tx) = lock(&self.turns.waiters).remove(card_id) {
                    let _ = tx.send(answer.to_string());
                }
            }
            // A turn waits for a sign-in: "signin" runs the agent's login for it (the turn goes on
            // once it worked), "stop" gives up.
            "signin" => {
                if !matches!(answer, "signin" | "stop") {
                    return Err(RpcErr::invalid("answer with signin or stop"));
                }
                if answer == "signin" {
                    // The login starts first: a refused one leaves the card open to try again.
                    // A bot in its own VM signs in there; a sandboxed one to its own folder.
                    if self.in_vm(&card.bot_id) || self.sandboxed(&card.bot_id) {
                        self.vm_signin_start(&card)?;
                    } else {
                        self.signin_card_start(&card)?;
                    }
                }
                self.db.answer_card(card_id, answer)?;
                self.set_card_block(&card, answer)?;
                self.refresh_waiting(&card.bot_id);
                if answer == "stop"
                    && let Some(tx) = lock(&self.turns.waiters).remove(card_id)
                {
                    let _ = tx.send("stop".into());
                }
            }
            other => return Err(RpcErr::invalid(format!("unknown card kind {other}"))),
        }
        Ok(())
    }

    /// A harness asks permission to use a tool. Returns "allow" or "deny" (with a reason).
    pub async fn ask_permission(
        &self,
        ctx: &TurnCtx,
        tool: &str,
        input: &Value,
    ) -> RpcResult<(bool, String)> {
        let bot = self.db.bot(&ctx.bot_id)?;
        // Harnesses that take no block list (Codex, Antigravity) ask here for their own shell
        // and edit tools: a turn without tools gets none, and a workers-only agent no edits.
        if ctx.no_tools {
            return Ok((false, "This turn has no tools.".into()));
        }
        if tool == "edit" && crate::library::workers_only(&bot) {
            return Ok((false, "This agent changes files through workers only.".into()));
        }
        match self.db.approval_rule(&bot.id, tool)?.as_deref() {
            Some("block") => return Ok((false, format!("{tool} is on this agent's block list."))),
            Some("allow") => return Ok((true, String::new())),
            _ => {}
        }
        if let Some(verdict) = self.approval_mode_verdict(&bot, ctx) {
            return Ok(verdict);
        }
        let preview = match input {
            Value::Object(m) if m.len() == 1 => m
                .values()
                .next()
                .map(|v| v.as_str().map(str::to_string).unwrap_or_else(|| v.to_string()))
                .unwrap_or_default(),
            other => serde_json::to_string_pretty(other).unwrap_or_default(),
        };
        let (tool_s, intent) = (tool.to_string(), format!("{} wants to use {tool}", bot.name));
        let payload = json!({ "tool": tool, "rule_key": tool, "intent": intent });
        let mut expiry = None;
        let card_id = self.post_card(ctx, "approval", payload, |id, expires_at| {
            expiry = expires_at;
            Block::Approval { card_id: id.into(), tool: tool_s, intent, preview, decision: None, expires_at }
        })?;
        let answer = self.wait_card(&card_id, expiry).await;
        self.set_going(&bot.id, BotStatus::Working);
        Ok(match answer.as_str() {
            "allow" | "always" => (true, String::new()),
            "expired" => (false, "Nobody answered in time, so this was not done.".into()),
            _ => (false, "The owner denied this.".into()),
        })
    }

    /// Put a question of the agent's to the owner and wait for the option they pick. `None`:
    /// nobody picked one (the card expired or closed), or the turn has nobody to ask.
    pub async fn ask_question(
        &self,
        ctx: &TurnCtx,
        question: String,
        options: Vec<String>,
    ) -> RpcResult<Option<String>> {
        if ctx.no_tools || options.is_empty() {
            return Ok(None);
        }
        let payload = json!({ "question": question, "options": options });
        let mut expiry = None;
        let asked = options.clone();
        let card_id = self.post_card(ctx, "decision", payload, |id, expires_at| {
            expiry = expires_at;
            Block::Decision { card_id: id.into(), question, options: asked, answer: None }
        })?;
        let answer = self.wait_card(&card_id, expiry).await;
        self.set_going(&ctx.bot_id, BotStatus::Working);
        // Only an option the owner picked on this card: a closed card's value is not one.
        let picked = self.db.card(&card_id).is_ok_and(|c| c.status == "answered");
        Ok((picked && options.contains(&answer)).then_some(answer))
    }

    /// Ask about one exact thing, through the bot's approval mode. Unlike a tool's permission
    /// there is no "always": a yes covers what the card shows and nothing after it.
    pub async fn ask_once(
        &self,
        ctx: &TurnCtx,
        intent: String,
        preview: String,
    ) -> RpcResult<(bool, String)> {
        let bot = self.db.bot(&ctx.bot_id)?;
        if let Some(verdict) = self.approval_mode_verdict(&bot, ctx) {
            return Ok(verdict);
        }
        self.ask_card(ctx, intent, preview).await
    }

    /// Ask about one exact thing with a card, whatever the bot's approval mode: for what only
    /// the owner should decide.
    pub async fn ask_card(
        &self,
        ctx: &TurnCtx,
        intent: String,
        preview: String,
    ) -> RpcResult<(bool, String)> {
        let bot = self.db.bot(&ctx.bot_id)?;
        let payload = json!({ "intent": intent });
        let mut expiry = None;
        let card_id = self.post_card(ctx, "approval", payload, |id, expires_at| {
            expiry = expires_at;
            Block::Approval {
                card_id: id.into(),
                tool: String::new(),
                intent,
                preview,
                decision: None,
                expires_at,
            }
        })?;
        let answer = self.wait_card(&card_id, expiry).await;
        self.set_going(&bot.id, BotStatus::Working);
        Ok(match answer.as_str() {
            "allow" | "always" => (true, String::new()),
            "expired" => (false, "Nobody answered in time, so this was not done.".into()),
            _ => (false, "The owner denied this.".into()),
        })
    }

    /// The tools on a bot's block list.
    pub fn blocked_tools(&self, bot_id: &str) -> Vec<String> {
        let rules = self.db.approval_rules(bot_id).unwrap_or_default();
        rules.into_iter().filter(|(_, rule)| rule == "block").map(|(tool, _)| tool).collect()
    }

    /// What the approval mode decides by itself. `None` means "ask the owner with a card".
    pub fn approval_mode_verdict(&self, bot: &Bot, ctx: &TurnCtx) -> Option<(bool, String)> {
        match ctx.approval_mode.as_ref().unwrap_or(&bot.approval_mode) {
            ApprovalMode::Never => Some((true, String::new())),
            // Auto: the harness's own reviewer (Claude Code's auto mode, Codex's auto review)
            // decided before the call got here. What it still asks about goes to the owner.
            ApprovalMode::Auto | ApprovalMode::Ask => None,
        }
    }
}
