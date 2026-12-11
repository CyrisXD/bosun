//! Computers: each automation bot gets its own sandbox with a browser. A computer starts when the
//! bot needs it and stops after sitting idle; its disk stays.
//!
//! A bot's tools only ever act on that bot's own computer: no tool takes a computer's name.

use std::sync::Arc;
use std::time::Duration;

use base64::Engine;
use bosun_proto::*;
use serde_json::{Value, json};

use crate::cdp::Cdp;
use crate::db::new_id;
use crate::error::{RpcErr, RpcResult};
use crate::sandbox::{CDP_PORT, State};
use crate::turns::TurnCtx;
use crate::vault::Secret;
use crate::{Daemon, lock};

const MAX_OUTPUT_CHARS: usize = 12_000;
const MAX_PAGE_CHARS: usize = 8_000;
const BROWSER_START: Duration = Duration::from_secs(30);
/// Marks an image block whose picture is a stored screenshot: `bosun-shot:<id>`.
pub const SHOT_SCHEME: &str = "bosun-shot:";

fn cut(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    let head: String = text.chars().take(max).collect();
    format!("{head}\n… (cut)")
}

fn js_string(text: &str) -> String {
    serde_json::to_string(text).unwrap_or_else(|_| "\"\"".into())
}

impl Daemon {
    /// The sandbox name of a bot's computer.
    pub fn computer_name(bot_id: &str) -> String {
        format!("bosun-{}", bot_id.replace('_', "-"))
    }

    fn computer_owner(&self, bot_id: &str) -> Result<Bot, String> {
        let bot = self.db.bot(bot_id).map_err(|e| e.message)?;
        if bot.kind != BotKind::Automation {
            return Err("You have no computer. Only automation bots get one.".into());
        }
        Ok(bot)
    }

    fn computer_lock(&self, bot_id: &str) -> Arc<tokio::sync::Mutex<()>> {
        lock(&self.computer_locks).entry(bot_id.to_string()).or_default().clone()
    }

    fn save_computer(&self, bot_id: &str, status: &str, used: bool) -> RpcResult<()> {
        let now = self.now();
        let known = self.db.sandbox_for(bot_id)?;
        let is_new = known.is_none();
        let mut row = known.unwrap_or(Sandbox {
            id: new_id("box"),
            bot_id: bot_id.to_string(),
            provider: self.sandbox.provider().to_string(),
            status: status.to_string(),
            created_at: now,
            last_used_at: None,
        });
        let changed = is_new || row.status != status;
        row.status = status.to_string();
        if used {
            row.last_used_at = Some(now);
        }
        self.db.save_sandbox(&row, &Self::computer_name(bot_id))?;
        if changed {
            self.hub.changed("computers");
        }
        Ok(())
    }

    /// Make sure the bot's computer exists and runs, and note that it is in use.
    pub async fn computer_up(&self, bot_id: &str) -> Result<String, String> {
        self.computer_owner(bot_id)?;
        let name = Self::computer_name(bot_id);
        let guard = self.computer_lock(bot_id);
        let _held = guard.lock().await;
        match self.sandbox.state(&name).await? {
            State::Running => {}
            State::Stopped => self.sandbox.start(&name).await?,
            State::Missing => {
                self.sandbox.create(&name).await?;
                self.sandbox.start(&name).await?;
            }
        }
        self.save_computer(bot_id, "running", true).map_err(|e| e.message)?;
        Ok(name)
    }

    /// The local port of the computer's browser, once the browser answers.
    async fn browser_port(&self, bot_id: &str) -> Result<u16, String> {
        let name = self.computer_up(bot_id).await?;
        let port = self.sandbox.forwarded_port(&name, CDP_PORT).await?;
        let deadline = tokio::time::Instant::now() + BROWSER_START;
        while !crate::cdp::ready(port).await {
            if tokio::time::Instant::now() > deadline {
                return Err("the computer's browser did not start".into());
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
        Ok(port)
    }

    async fn browser(&self, bot_id: &str) -> Result<Cdp, String> {
        Cdp::connect(self.browser_port(bot_id).await?).await
    }

    pub async fn computer_stop(&self, bot_id: &str) -> Result<(), String> {
        let name = Self::computer_name(bot_id);
        let guard = self.computer_lock(bot_id);
        let _held = guard.lock().await;
        if self.sandbox.state(&name).await? == State::Running {
            self.sandbox.stop(&name).await?;
        }
        self.save_computer(bot_id, "stopped", false).map_err(|e| e.message)
    }

    /// Remove a bot's computer and its disk.
    pub async fn computer_destroy(&self, bot_id: &str) -> Result<(), String> {
        let guard = self.computer_lock(bot_id);
        let _held = guard.lock().await;
        self.sandbox.destroy(&Self::computer_name(bot_id), false).await?;
        self.db.delete_sandbox(bot_id).map_err(|e| e.message)?;
        self.hub.changed("computers");
        Ok(())
    }

    /// Computers as the app shows them, with their real state.
    pub async fn computers(&self) -> RpcResult<Vec<Sandbox>> {
        let mut rows = self.db.sandboxes()?;
        for row in &mut rows {
            let state = self.sandbox.state(&Self::computer_name(&row.bot_id)).await.unwrap_or(State::Missing);
            row.status = match state {
                State::Running => "running",
                State::Stopped => "stopped",
                State::Missing => "missing",
            }
            .to_string();
        }
        Ok(rows)
    }

    /// Stop every computer nobody has used for the idle time. Returns how many were stopped.
    pub async fn reap_idle_computers(&self) -> usize {
        let cutoff = self.now() - self.config.computer_idle_ms;
        let mut stopped = 0;
        for row in self.db.sandboxes().unwrap_or_default() {
            let idle = row.last_used_at.unwrap_or(row.created_at) <= cutoff;
            if row.status == "running" && idle && self.computer_stop(&row.bot_id).await.is_ok() {
                stopped += 1;
            }
        }
        stopped
    }

    // ---- what a bot can do in its computer ----
    pub async fn computer_exec(
        &self,
        bot_id: &str,
        command: &str,
        timeout_secs: u64,
    ) -> Result<String, String> {
        let name = self.computer_up(bot_id).await?;
        let out = self.sandbox.exec(&name, command, Duration::from_secs(timeout_secs.clamp(1, 600))).await?;
        let _ = self.save_computer(bot_id, "running", true);
        let text = cut(out.output.trim_end(), MAX_OUTPUT_CHARS);
        Ok(if out.code == 0 { text } else { format!("exit {}\n{text}", out.code) })
    }

    pub async fn browser_open(&self, bot_id: &str, url: &str) -> Result<String, String> {
        let mut page = self.browser(bot_id).await?;
        page.navigate(url).await?;
        let title = page.eval("document.title").await?.as_str().unwrap_or("").to_string();
        let text = page.eval("document.body ? document.body.innerText : ''").await?;
        Ok(format!("Opened: {title}\n\n{}", cut(text.as_str().unwrap_or("").trim(), MAX_PAGE_CHARS)))
    }

    pub async fn browser_read(&self, bot_id: &str) -> Result<String, String> {
        let mut page = self.browser(bot_id).await?;
        let v = page.eval("JSON.stringify({ url: location.href, title: document.title, text: document.body ? document.body.innerText : '' })").await?;
        let v: Value = serde_json::from_str(v.as_str().unwrap_or("{}")).unwrap_or_default();
        Ok(format!(
            "{} ({})\n\n{}",
            v["title"].as_str().unwrap_or(""),
            v["url"].as_str().unwrap_or(""),
            cut(v["text"].as_str().unwrap_or("").trim(), MAX_PAGE_CHARS)
        ))
    }

    /// Click the first element that matches a CSS selector, or whose text is `target`.
    pub async fn browser_click(&self, bot_id: &str, target: &str) -> Result<String, String> {
        let mut page = self.browser(bot_id).await?;
        let script = format!(
            "(() => {{ const t = {t}; let el = null; try {{ el = document.querySelector(t) }} catch (e) {{}}
               if (!el) el = [...document.querySelectorAll('a,button,input,[role=button],label,summary')]
                 .find((e) => (e.innerText || e.value || '').trim().toLowerCase() === t.trim().toLowerCase());
               if (!el) return false; el.scrollIntoView({{ block: 'center' }}); el.click(); return true }})()",
            t = js_string(target)
        );
        match page.eval(&script).await? {
            Value::Bool(true) => {
                tokio::time::sleep(Duration::from_millis(300)).await;
                Ok(format!("Clicked {target}."))
            }
            _ => Err(format!("nothing on the page matches {target:?}")),
        }
    }

    /// Focus the element for a CSS selector and type into it.
    pub async fn browser_type(&self, bot_id: &str, selector: &str, text: &str) -> Result<String, String> {
        let mut page = self.browser(bot_id).await?;
        let focus = format!(
            "(() => {{ const el = document.querySelector({s}); if (!el) return false; el.focus(); return true }})()",
            s = js_string(selector)
        );
        if page.eval(&focus).await? != Value::Bool(true) {
            return Err(format!("nothing on the page matches {selector:?}"));
        }
        page.insert_text(text).await?;
        Ok("Typed.".into())
    }

    /// Take a screenshot of the bot's browser and keep it. Returns the shot's id.
    pub async fn browser_shot(&self, bot_id: &str) -> Result<String, String> {
        let mut page = self.browser(bot_id).await?;
        let png = page.screenshot().await?;
        let id = new_id("shot");
        let dir = self.config.home.join("shots");
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        std::fs::write(dir.join(format!("{id}.png")), png).map_err(|e| e.to_string())?;
        Ok(id)
    }

    /// A stored screenshot as base64 PNG.
    pub fn shot(&self, id: &str) -> RpcResult<String> {
        if !id.starts_with("shot_") || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            return Err(RpcErr::invalid("not a screenshot id"));
        }
        let bytes = std::fs::read(self.config.home.join("shots").join(format!("{id}.png")))
            .map_err(|_| RpcErr::not_found("screenshot"))?;
        Ok(base64::engine::general_purpose::STANDARD.encode(bytes))
    }

    /// What the bot's browser shows right now, as base64 PNG (the app's live view). Does not
    /// start a stopped computer and does not count as use.
    pub async fn computer_view(&self, bot_id: &str) -> Result<String, String> {
        let name = Self::computer_name(bot_id);
        if self.sandbox.state(&name).await? != State::Running {
            return Err("the computer is not running".into());
        }
        let port = self.sandbox.forwarded_port(&name, CDP_PORT).await?;
        let png = Cdp::connect(port).await?.screenshot().await?;
        Ok(base64::engine::general_purpose::STANDARD.encode(png))
    }

    /// The owner takes control: a click or typed text in the bot's browser.
    pub async fn computer_input(
        &self,
        bot_id: &str,
        click: Option<(f64, f64)>,
        text: Option<&str>,
    ) -> Result<(), String> {
        let mut page = self.browser(bot_id).await?;
        if let Some((x, y)) = click {
            page.click_at(x, y).await?;
        }
        if let Some(t) = text.filter(|t| !t.is_empty()) {
            page.insert_text(t).await?;
        }
        Ok(())
    }

    /// Load a vault entry's cookies into the bot's browser. Needs the owner's approval for the
    /// entry, like any other use of the vault.
    pub async fn browser_use_cookies(&self, bot_id: &str, entry: &str) -> Result<String, String> {
        let row = self.vault_find(entry)?;
        if !self.vault_granted(bot_id, &row.entry) {
            return Err(format!("Not approved. Ask with vault_request for {:?} first.", row.entry.name));
        }
        let Secret::Cookies { cookies } = self.vault_secret(&row).map_err(|e| e.message)? else {
            return Err(format!("{} holds no cookies", row.entry.name));
        };
        let list: Vec<Value> = cookies
            .iter()
            .map(|c| {
                let mut v = json!({ "name": c.name, "value": c.value, "domain": c.domain, "path": c.path,
                    "secure": c.secure, "httpOnly": c.http_only });
                if c.expires > 0 {
                    v["expires"] = json!(c.expires);
                }
                v
            })
            .collect();
        self.vault_note_used(cookies.iter().map(|c| c.value.clone()));
        let mut page = self.browser(bot_id).await?;
        page.call("Network.setCookies", json!({ "cookies": list })).await?;
        Ok(format!("Loaded {} cookies for {} into your browser.", list.len(), row.entry.origin))
    }

    /// Fill a vault login into the page the bot's browser is on. Only when that page is on the
    /// login's site.
    pub async fn browser_fill_login(&self, bot_id: &str, entry: &str) -> Result<String, String> {
        let row = self.vault_find(entry)?;
        if !self.vault_granted(bot_id, &row.entry) {
            return Err(format!("Not approved. Ask with vault_request for {:?} first.", row.entry.name));
        }
        let Secret::Login { password, totp_seed } = self.vault_secret(&row).map_err(|e| e.message)? else {
            return Err(format!("{} is not a login", row.entry.name));
        };
        let mut page = self.browser(bot_id).await?;
        let here = page.eval("location.href").await?;
        let on_site = reqwest::Url::parse(here.as_str().unwrap_or(""))
            .is_ok_and(|u| crate::vault::origin_allows(&row.entry, &u));
        if !on_site {
            return Err(format!(
                "{} may only be filled in on {}. Nothing was typed.",
                row.entry.name, row.entry.origin
            ));
        }
        let code = match &totp_seed {
            Some(seed) => Some(crate::vault::totp(seed, self.now() / 1000)?),
            None => None,
        };
        self.vault_note_used([password.clone()].into_iter().chain(code.clone()));
        // Set values the way a person's typing would, so the page's own scripts notice.
        let script = format!(
            "(() => {{ const set = (el, v) => {{ if (!el) return false;
                 const d = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value'); d.set.call(el, v);
                 el.dispatchEvent(new Event('input', {{ bubbles: true }})); el.dispatchEvent(new Event('change', {{ bubbles: true }})); return true }};
               const pass = document.querySelector('input[type=password]');
               const user = document.querySelector('input[type=email],input[autocomplete=username],input[name*=user i],input[name*=email i],input[name*=login i],input[type=text]');
               const code = document.querySelector('input[autocomplete=one-time-code],input[name*=otp i],input[name*=code i]');
               return [set(user, {u}), set(pass, {p}), {c} ? set(code, {c}) : false] }})()",
            u = js_string(row.entry.username.as_deref().unwrap_or("")),
            p = js_string(&password),
            c = code.as_deref().map(js_string).unwrap_or_else(|| "null".into()),
        );
        let filled = page.eval(&script).await?;
        let did = |i: usize| filled[i] == Value::Bool(true);
        if !did(1) && !did(2) {
            return Err("there is no password or code field on this page".into());
        }
        let mut parts = vec![];
        for (i, what) in ["username", "password", "one-time code"].iter().enumerate() {
            if did(i) {
                parts.push(*what);
            }
        }
        Ok(format!("Filled the {}. You never see the values.", parts.join(", ")))
    }

    /// Post a screenshot of the bot's browser in the chat.
    pub async fn browser_screenshot(&self, ctx: &TurnCtx) -> Result<String, String> {
        let id = self.browser_shot(&ctx.bot_id).await?;
        self.push_block(
            &ctx.chat_id,
            &ctx.message_id,
            Block::Image { url: format!("{SHOT_SCHEME}{id}"), alt: "Screenshot of the bot's browser".into() },
        )
        .map_err(|e| e.message)?;
        Ok(format!("Screenshot {id} is in the chat."))
    }
}

/// Stop idle computers once a minute.
pub fn spawn_idle_reaper(d: Arc<Daemon>) {
    tokio::spawn(async move {
        loop {
            tokio::select! {
                _ = d.shutdown.cancelled() => return,
                _ = tokio::time::sleep(Duration::from_secs(60)) => {}
            }
            d.reap_idle_computers().await;
        }
    });
}
