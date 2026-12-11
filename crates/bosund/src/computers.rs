//! Computers: where automation bots work. A computer is a sandbox with a Linux desktop; each bot
//! on it has its own seat: an X display, a window manager and a Chromium with its own profile.
//!
//! Two kinds. A private computer belongs to one bot. The team computer is shared: every bot on it
//! has its own screen, browser and folder, but they share the disk and could read each other's files.
//!
//! A computer starts when a bot needs it and stops after sitting idle; its disk stays. A bot's
//! tools only ever act on that bot's own seat: no tool takes a computer's name or a display.
//! The owner watches a seat live and can take control of it (see `screens.rs`).

use std::sync::Arc;
use std::time::Duration;

use base64::Engine;
use bosun_proto::*;
use serde_json::{Value, json};

use crate::cdp::Cdp;
use crate::db::new_id;
use crate::error::{RpcErr, RpcResult};
use crate::sandbox::{State, argv};
use crate::turns::TurnCtx;
use crate::vault::Secret;
use crate::{Daemon, lock};

const MAX_OUTPUT_CHARS: usize = 12_000;
const MAX_PAGE_CHARS: usize = 8_000;
const BROWSER_START: Duration = Duration::from_secs(30);
const QUICK: Duration = Duration::from_secs(30);
/// Marks an image block whose picture is a stored screenshot: `bosun-shot:<id>`.
pub const SHOT_SCHEME: &str = "bosun-shot:";
/// Every desktop is this size.
pub const SCREEN_W: i64 = 1280;
pub const SCREEN_H: i64 = 800;
const OWNER_HAS_CONTROL: &str = "Your owner is using your screen right now, so you cannot act on it. You can still look (browser_read, computer_observe). Wait for them to finish.";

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

/// A bot's place on a computer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Seat {
    pub bot_id: String,
    /// The sandbox's name.
    pub computer: String,
    /// The X display number, from 1.
    pub display: u32,
    pub team: bool,
}

impl Seat {
    /// Where the bot's shell starts and its files go.
    pub fn work(&self) -> String {
        if self.team { format!("/data/bots/{}", self.bot_id) } else { "/data/work".into() }
    }
    pub fn profile(&self) -> String {
        format!("/data/.browser/{}", self.bot_id)
    }
    /// The browser's DevTools port, on the computer's own loopback.
    pub fn cdp_port(&self) -> u16 {
        9222 + self.display as u16
    }
    pub fn socket(&self, control: bool) -> String {
        format!("/tmp/bosun/{}-{}.sock", if control { "control" } else { "view" }, self.display)
    }
    fn display_env(&self) -> String {
        format!("DISPLAY=:{}", self.display)
    }
}

/// One thing a bot does on its desktop, as the arguments for `xdotool`.
fn action_argv(action: &Value) -> Result<Option<Vec<String>>, String> {
    let kind = action["type"].as_str().ok_or("each action needs a `type`")?;
    let point = || -> Result<(String, String), String> {
        let (x, y) = (action["x"].as_i64(), action["y"].as_i64());
        match (x, y) {
            (Some(x), Some(y)) if (0..SCREEN_W).contains(&x) && (0..SCREEN_H).contains(&y) => {
                Ok((x.to_string(), y.to_string()))
            }
            _ => Err(format!("`x` and `y` must be on the screen ({SCREEN_W}x{SCREEN_H})")),
        }
    };
    let mut out = vec!["xdotool".to_string()];
    let mut push = |parts: &[&str]| out.extend(parts.iter().map(|p| p.to_string()));
    match kind {
        "click" => {
            let (x, y) = point()?;
            let button = match action["button"].as_str().unwrap_or("left") {
                "left" => "1",
                "middle" => "2",
                "right" => "3",
                other => return Err(format!("unknown button {other:?}")),
            };
            push(&["mousemove", "--", &x, &y, "click"]);
            if action["double"] == true {
                push(&["--repeat", "2", "--delay", "80"]);
            }
            push(&[button]);
        }
        "move" => {
            let (x, y) = point()?;
            push(&["mousemove", "--", &x, &y]);
        }
        "scroll" => {
            let (x, y) = point()?;
            let amount = action["amount"].as_i64().unwrap_or(3);
            if amount == 0 || amount.abs() > 30 {
                return Err("`amount` is a number of wheel steps from -30 to 30, not 0".into());
            }
            let steps = amount.abs().to_string();
            push(&[
                "mousemove",
                "--",
                &x,
                &y,
                "click",
                "--repeat",
                &steps,
                if amount > 0 { "5" } else { "4" },
            ]);
        }
        "type" => {
            let text = action["text"].as_str().ok_or("`type` needs `text`")?;
            if text.is_empty() || text.chars().count() > 2000 {
                return Err("`text` must be 1 to 2000 characters".into());
            }
            push(&["type", "--clearmodifiers", "--delay", "12", "--", text]);
        }
        "key" => {
            let keys = action["keys"].as_str().ok_or("`key` needs `keys`, like \"ctrl+l\" or \"Return\"")?;
            let ok = !keys.is_empty()
                && keys.len() <= 40
                && keys.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '+');
            if !ok {
                return Err("`keys` is key names joined by +, like \"ctrl+l\"".into());
            }
            let mapped: Vec<&str> = keys
                .split('+')
                .map(|k| match k.to_ascii_lowercase().as_str() {
                    "enter" | "return" => "Return",
                    "esc" | "escape" => "Escape",
                    "tab" => "Tab",
                    "space" => "space",
                    "backspace" => "BackSpace",
                    "delete" | "del" => "Delete",
                    "up" => "Up",
                    "down" => "Down",
                    "left" => "Left",
                    "right" => "Right",
                    "home" => "Home",
                    "end" => "End",
                    "pageup" => "Page_Up",
                    "pagedown" => "Page_Down",
                    "control" | "ctrl" => "ctrl",
                    "cmd" | "meta" | "super" => "super",
                    _ => k,
                })
                .collect();
            push(&["key", "--clearmodifiers", &mapped.join("+")]);
        }
        "wait" => {
            let ms = action["ms"].as_u64().unwrap_or(500);
            if ms > 5000 {
                return Err("`ms` is at most 5000".into());
            }
            return Ok(None);
        }
        other => return Err(format!("unknown action type {other:?}")),
    }
    Ok(Some(out))
}

impl Daemon {
    /// The sandbox name of a bot's private computer.
    pub fn computer_name(bot_id: &str) -> String {
        format!("bosun-{}", bot_id.replace('_', "-"))
    }

    /// The sandbox name of this host's team computer.
    pub fn team_computer_name(&self) -> String {
        let id = self.host_info().id;
        format!("bosun-team-{}", id.trim_start_matches("host_").replace('_', "-"))
    }

    fn computer_owner(&self, bot_id: &str) -> Result<Bot, String> {
        let bot = self.db.bot(bot_id).map_err(|e| e.message)?;
        if bot.kind != BotKind::Automation {
            return Err("You have no computer. Only automation bots get one.".into());
        }
        Ok(bot)
    }

    fn computer_lock(&self, computer: &str) -> Arc<tokio::sync::Mutex<()>> {
        lock(&self.computer_locks).entry(computer.to_string()).or_default().clone()
    }

    /// "private" or "team": the kind of computer this bot gets when it next needs one.
    pub fn computer_mode(&self, bot_id: &str) -> String {
        match self.db.kv_get(&format!("computer_mode:{bot_id}")).ok().flatten().as_deref() {
            Some("team") => "team".into(),
            _ => "private".into(),
        }
    }

    /// Choose the kind of computer for a bot. Only while it has none, so nothing is left behind.
    pub fn set_computer_mode(&self, bot_id: &str, mode: &str) -> Result<(), String> {
        self.computer_owner(bot_id)?;
        if !matches!(mode, "private" | "team") {
            return Err("the mode is \"private\" or \"team\"".into());
        }
        if self.db.sandbox_for(bot_id).map_err(|e| e.message)?.is_some() {
            return Err("Remove this bot's computer first. Its files and browser logins go with it.".into());
        }
        self.db.kv_set(&format!("computer_mode:{bot_id}"), mode).map_err(|e| e.message)?;
        self.hub.changed("computers");
        Ok(())
    }

    /// The bot's seat, if it has one.
    pub fn seat(&self, bot_id: &str) -> Result<Option<Seat>, String> {
        let row = self.db.sandbox_for(bot_id).map_err(|e| e.message)?;
        Ok(row.map(|r| Seat {
            bot_id: bot_id.to_string(),
            team: r.computer != Self::computer_name(bot_id),
            computer: r.computer,
            display: r.display,
        }))
    }

    /// The bot's seat, giving it one if it has none: its own computer, or the next free display
    /// on the team computer.
    fn seat_claim(&self, bot_id: &str) -> Result<Seat, String> {
        if let Some(seat) = self.seat(bot_id)? {
            return Ok(seat);
        }
        let team = self.computer_mode(bot_id) == "team";
        let computer = if team { self.team_computer_name() } else { Self::computer_name(bot_id) };
        let taken: Vec<u32> = self
            .db
            .sandboxes()
            .map_err(|e| e.message)?
            .into_iter()
            .filter(|r| r.computer == computer)
            .map(|r| r.display)
            .collect();
        let display = (1..=200u32).find(|n| !taken.contains(n)).ok_or("the team computer is full")?;
        let row = Sandbox {
            id: new_id("box"),
            bot_id: bot_id.to_string(),
            provider: self.sandbox.provider().to_string(),
            status: "stopped".into(),
            created_at: self.now(),
            last_used_at: None,
            computer: computer.clone(),
            display,
            mode: if team { "team" } else { "private" }.into(),
            controlled: false,
        };
        self.db.save_sandbox(&row).map_err(|e| e.message)?;
        Ok(Seat { bot_id: bot_id.to_string(), computer, display, team })
    }

    fn note_used(&self, bot_id: &str) {
        let _ = self.db.touch_sandbox(bot_id, self.now());
    }

    fn set_desktop(&self, bot_id: &str, up: bool) {
        let changed = lock(&self.desktops).insert(bot_id.to_string(), up) != Some(up);
        if changed {
            self.hub.changed("computers");
        }
    }

    /// Is this seat's desktop running? Asked of the computer once, then remembered.
    async fn desktop_is_up(&self, seat: &Seat) -> bool {
        if let Some(up) = lock(&self.desktops).get(&seat.bot_id).copied() {
            return up;
        }
        let probe = argv(&["xdpyinfo", "-display", &format!(":{}", seat.display)]);
        let up = self.sandbox.run(&seat.computer, "/", &probe, QUICK).await.is_ok_and(|o| o.code == 0);
        lock(&self.desktops).insert(seat.bot_id.clone(), up);
        up
    }

    async fn start_desktop(&self, seat: &Seat) -> Result<i32, String> {
        let up = argv(&["desktop-up", &seat.display.to_string(), &seat.profile(), &seat.work()]);
        let out = self.sandbox.run(&seat.computer, "/", &up, Duration::from_secs(60)).await?;
        if out.code != 0 && !matches!(out.code, 126 | 127) {
            return Err(format!("the desktop did not start: {}", out.stderr.trim()));
        }
        Ok(out.code)
    }

    /// Make sure the bot's computer runs and its desktop is up, and note that it is in use.
    pub async fn computer_up(&self, bot_id: &str) -> Result<Seat, String> {
        self.computer_owner(bot_id)?;
        let seat = self.seat_claim(bot_id)?;
        let guard = self.computer_lock(&seat.computer);
        let _held = guard.lock().await;
        match self.sandbox.state(&seat.computer).await? {
            State::Running => {}
            State::Stopped => self.sandbox.start(&seat.computer).await?,
            State::Missing => {
                self.sandbox.create(&seat.computer).await?;
                self.sandbox.start(&seat.computer).await?;
            }
        }
        if !lock(&self.desktops).get(bot_id).copied().unwrap_or(false) {
            if matches!(self.start_desktop(&seat).await?, 126 | 127) {
                // A computer from an older image has no desktop. Make it again; its disk stays.
                self.sandbox.destroy(&seat.computer, true).await?;
                self.sandbox.create(&seat.computer).await?;
                self.sandbox.start(&seat.computer).await?;
                if self.start_desktop(&seat).await? != 0 {
                    return Err("the desktop did not start".into());
                }
            }
            self.set_desktop(bot_id, true);
        }
        self.note_used(bot_id);
        Ok(seat)
    }

    /// The bot's browser, once it answers.
    async fn browser(&self, bot_id: &str) -> Result<Cdp, String> {
        let seat = self.computer_up(bot_id).await?;
        let deadline = tokio::time::Instant::now() + BROWSER_START;
        while !crate::cdp::ready(self.sandbox.as_ref(), &seat.computer, seat.cdp_port()).await {
            if tokio::time::Instant::now() > deadline {
                return Err("the computer's browser did not start".into());
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
        Cdp::connect(self.sandbox.as_ref(), &seat.computer, seat.cdp_port()).await
    }

    /// Refuse when the owner holds this bot's screen: one driver at a time.
    fn may_act(&self, bot_id: &str) -> Result<(), String> {
        if self.screens.controlled(bot_id) { Err(OWNER_HAS_CONTROL.into()) } else { Ok(()) }
    }

    /// Seats on `computer` whose desktops are up, other than `except`.
    fn other_seats_up(&self, computer: &str, except: &str) -> bool {
        let rows = self.db.sandboxes().unwrap_or_default();
        let up = lock(&self.desktops);
        rows.iter().any(|r| {
            r.computer == computer && r.bot_id != except && up.get(&r.bot_id).copied().unwrap_or(false)
        })
    }

    /// Close a bot's desktop. Its own computer stops; the team computer stops with its last desktop.
    pub async fn computer_stop(&self, bot_id: &str) -> Result<(), String> {
        let Some(seat) = self.seat(bot_id)? else { return Ok(()) };
        self.screens.close(bot_id);
        let guard = self.computer_lock(&seat.computer);
        let _held = guard.lock().await;
        if self.sandbox.state(&seat.computer).await? == State::Running {
            if seat.team && self.other_seats_up(&seat.computer, bot_id) {
                let down = argv(&["desktop-down", &seat.display.to_string()]);
                self.sandbox.run(&seat.computer, "/", &down, QUICK).await?;
            } else {
                self.sandbox.stop(&seat.computer).await?;
            }
        }
        self.set_desktop(bot_id, false);
        Ok(())
    }

    /// Remove a bot's seat with its files and browser profile. Its own computer goes with its
    /// disk; the team computer goes when its last seat does.
    pub async fn computer_destroy(&self, bot_id: &str) -> Result<(), String> {
        let Some(seat) = self.seat(bot_id)? else { return Ok(()) };
        self.screens.close(bot_id);
        let guard = self.computer_lock(&seat.computer);
        let _held = guard.lock().await;
        let shared = self
            .db
            .sandboxes()
            .map_err(|e| e.message)?
            .iter()
            .any(|r| r.computer == seat.computer && r.bot_id != bot_id);
        if shared {
            if self.sandbox.state(&seat.computer).await? == State::Running {
                let down = argv(&["desktop-down", &seat.display.to_string()]);
                self.sandbox.run(&seat.computer, "/", &down, QUICK).await?;
                let wipe = argv(&["rm", "-rf", "--", &seat.work(), &seat.profile()]);
                self.sandbox.run(&seat.computer, "/", &wipe, QUICK).await?;
            }
        } else {
            self.sandbox.destroy(&seat.computer, false).await?;
        }
        self.db.delete_sandbox(bot_id).map_err(|e| e.message)?;
        lock(&self.desktops).remove(bot_id);
        self.hub.changed("computers");
        Ok(())
    }

    /// One row per automation bot: its seat and whether its desktop runs. A bot that never used a
    /// computer has status "none".
    pub async fn computers(&self) -> RpcResult<Vec<Sandbox>> {
        let rows = self.db.sandboxes()?;
        let mut states: std::collections::HashMap<String, State> = Default::default();
        let mut out = vec![];
        for bot in self.db.bots()?.into_iter().filter(|b| b.kind == BotKind::Automation) {
            let Some(mut row) = rows.iter().find(|r| r.bot_id == bot.id).cloned() else {
                out.push(Sandbox {
                    id: String::new(),
                    bot_id: bot.id.clone(),
                    provider: self.sandbox.provider().to_string(),
                    status: "none".into(),
                    created_at: bot.created_at,
                    last_used_at: None,
                    computer: String::new(),
                    display: 0,
                    mode: self.computer_mode(&bot.id),
                    controlled: false,
                });
                continue;
            };
            let state = match states.get(&row.computer) {
                Some(s) => *s,
                None => {
                    let s = self.sandbox.state(&row.computer).await.unwrap_or(State::Missing);
                    states.insert(row.computer.clone(), s);
                    s
                }
            };
            let seat = Seat {
                bot_id: bot.id.clone(),
                computer: row.computer.clone(),
                display: row.display,
                team: row.mode == "team",
            };
            row.status = match state {
                State::Running if self.desktop_is_up(&seat).await => "running",
                State::Missing => "missing",
                _ => {
                    lock(&self.desktops).insert(bot.id.clone(), false);
                    "stopped"
                }
            }
            .to_string();
            row.controlled = self.screens.controlled(&bot.id);
            out.push(row);
        }
        Ok(out)
    }

    /// Close every desktop nobody has used for the idle time. Returns how many were closed.
    /// A screen the owner is controlling counts as in use.
    pub async fn reap_idle_computers(&self) -> usize {
        let cutoff = self.now() - self.config.computer_idle_ms;
        let mut stopped = 0;
        for row in self.computers().await.unwrap_or_default() {
            let idle = row.last_used_at.unwrap_or(row.created_at) <= cutoff;
            if row.status == "running"
                && idle
                && !row.controlled
                && self.computer_stop(&row.bot_id).await.is_ok()
            {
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
        let seat = self.computer_up(bot_id).await?;
        let run = argv(&["env", &seat.display_env(), "sh", "-lc", command]);
        let out = self
            .sandbox
            .run(&seat.computer, &seat.work(), &run, Duration::from_secs(timeout_secs.clamp(1, 600)))
            .await?;
        self.note_used(bot_id);
        let mut all = String::from_utf8_lossy(&out.stdout).to_string();
        all.push_str(&out.stderr);
        let text = cut(all.trim_end(), MAX_OUTPUT_CHARS);
        Ok(if out.code == 0 { text } else { format!("exit {}\n{text}", out.code) })
    }

    /// A PNG of the bot's whole desktop, as it is right now.
    pub async fn computer_observe(&self, bot_id: &str) -> Result<Vec<u8>, String> {
        let seat = self.computer_up(bot_id).await?;
        let shot = argv(&["import", "-display", &format!(":{}", seat.display), "-window", "root", "png:-"]);
        let out = self.sandbox.run(&seat.computer, "/", &shot, QUICK).await?;
        if out.code != 0 || out.stdout.is_empty() {
            return Err(format!("could not capture the screen: {}", out.stderr.trim()));
        }
        Ok(out.stdout)
    }

    /// Mouse and keyboard on the bot's desktop, in order. Stops at the first action that fails.
    pub async fn computer_act(&self, bot_id: &str, actions: &Value) -> Result<String, String> {
        let list = actions
            .as_array()
            .filter(|l| !l.is_empty())
            .ok_or("`actions` is a list with at least one action")?;
        if list.len() > 20 {
            return Err("at most 20 actions in one call".into());
        }
        // Check them all before doing any, so a bad list changes nothing.
        let plan: Vec<Option<Vec<String>>> = list.iter().map(action_argv).collect::<Result<_, _>>()?;
        self.may_act(bot_id)?;
        let seat = self.computer_up(bot_id).await?;
        for (i, (step, action)) in plan.iter().zip(list).enumerate() {
            // The owner may take the screen between two actions.
            self.may_act(bot_id).map_err(|e| format!("{e} ({i} of {} actions were done.)", plan.len()))?;
            match step {
                None => tokio::time::sleep(Duration::from_millis(action["ms"].as_u64().unwrap_or(500))).await,
                Some(tool) => {
                    let mut run = argv(&["env", &seat.display_env()]);
                    run.extend(tool.iter().cloned());
                    let out = self.sandbox.run(&seat.computer, "/", &run, QUICK).await?;
                    if out.code != 0 {
                        return Err(format!(
                            "action {} failed: {} ({i} of {} were done.)",
                            i + 1,
                            out.stderr.trim(),
                            plan.len()
                        ));
                    }
                }
            }
        }
        self.note_used(bot_id);
        Ok(format!("Did {} action(s). Look with computer_observe to see the result.", plan.len()))
    }

    pub async fn browser_open(&self, bot_id: &str, url: &str) -> Result<String, String> {
        self.may_act(bot_id)?;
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
        self.may_act(bot_id)?;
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
        self.may_act(bot_id)?;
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
        self.may_act(bot_id)?;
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
        self.may_act(bot_id)?;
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
