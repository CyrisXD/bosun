//! Computers: where automation bots work. A bot's computer is two sandboxes with nothing shared
//! between them:
//!
//! - the **shell**, where the bot's own commands run and its files live (`/data`);
//! - the **desktop**: an X display, a window manager and a Chromium with a kept profile (`/seat`).
//!
//! The split is the point. The bot's commands cannot reach the screen, the keyboard, the browser's
//! DevTools port or its stored logins, so a bot that was talked into misbehaving cannot log what
//! the owner types, fake the screen or read cookies the vault put in the browser. Files the
//! browser downloads are carried across by the daemon (`browser_downloads`).
//!
//! Two kinds of shell. A private one belongs to one bot. The team shell is shared by a host's team
//! bots: each has its own folder, but they could read each other's files. Desktops are never shared.
//!
//! A computer starts when a bot needs it and stops after sitting idle; its disks stay. A bot's
//! tools only ever act on that bot's own seat: no tool takes a sandbox's name.
//! The owner watches a desktop live and can take control of it (see `screens.rs`).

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

/// Page helpers for filling sign-in forms. `set` writes a value the way typing would, so the
/// page's own scripts notice. `codeField` finds a visible one-time code field (or the first of a
/// row of one-character boxes), never a postcode or coupon field. `fillCode` spreads a code over
/// such boxes.
const FILL_JS: &str = r#"
const set = (el, v) => { if (!el) return false;
  const d = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value'); d.set.call(el, v);
  el.dispatchEvent(new Event('input', { bubbles: true })); el.dispatchEvent(new Event('change', { bubbles: true })); return true };
const shown = (el) => el.type !== 'hidden' && !el.disabled && el.getClientRects().length > 0;
const codeBoxes = (el) => { if (!el || el.maxLength !== 1) return null;
  const all = [...(el.form || document).querySelectorAll('input')].filter((x) => x.maxLength === 1 && shown(x));
  return all.length >= 4 ? all : null };
const codeField = () => [...document.querySelectorAll(['one-time-code'].map((v) => `input[autocomplete="${v}"]`).concat(['otp', 'mfa', '2fa', 'verif', 'code'].flatMap((v) => [`input[name*="${v}" i]`, `input[id*="${v}" i]`])).join(','))]
    .find((el) => shown(el) && el.type !== 'password' && !/post|zip|promo|coupon|country|discount|gift/i.test(el.name + ' ' + el.id))
  || [...document.querySelectorAll('input')].find((el) => shown(el) && codeBoxes(el)) || null;
const fillCode = (el, v) => { if (!el) return false; const boxes = codeBoxes(el);
  if (boxes && boxes.length >= v.length) { v.split('').forEach((ch, i) => set(boxes[i], ch)); return true }
  return set(el, v) };
"#;

const MAX_OUTPUT_CHARS: usize = 12_000;
const MAX_PAGE_CHARS: usize = 8_000;
const BROWSER_START: Duration = Duration::from_secs(30);
const QUICK: Duration = Duration::from_secs(30);
/// Marks an image block whose picture is a stored screenshot: `bosun-shot:<id>`.
pub const SHOT_SCHEME: &str = "bosun-shot:";
/// Every desktop is this size.
pub const SCREEN_W: i64 = 1280;
pub const SCREEN_H: i64 = 800;
const OWNER_HAS_CONTROL: &str = "Your owner is using your screen right now, so you cannot act on it or look at it. Wait for them to finish.";

fn cut(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    let head: String = text.chars().take(max).collect();
    format!("{head}\n… (cut)")
}

/// A selector that tests a field's value would let a bot read a filled password or code one
/// guess at a time ("does `[value^=a]` match?"). Such selectors are refused.
fn no_value_selector(selector: &str) -> Result<(), String> {
    if selector.to_ascii_lowercase().replace(char::is_whitespace, "").contains("[value") {
        return Err("selectors may not test a field's value".into());
    }
    Ok(())
}

fn js_string(text: &str) -> String {
    serde_json::to_string(text).unwrap_or_else(|_| "\"\"".into())
}

/// The one display on a desktop.
const DISPLAY: &str = ":1";
const DISPLAY_ENV: &str = "DISPLAY=:1";
/// The desktop's own disk: the browser profile and what the browser downloads.
const SEAT_HOME: &str = "/seat";
const SEAT_PROFILE: &str = "/seat/browser";
const SEAT_DOWNLOADS: &str = "/seat/Downloads";
/// A download bigger than this stays in the browser's folder.
const MAX_DOWNLOAD: u64 = 25 * 1024 * 1024;

/// A bot's place: a shell with its files, and a desktop of its own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Seat {
    pub bot_id: String,
    /// The sandbox the bot's commands run in. Team bots share one.
    pub computer: String,
    pub team: bool,
}

impl Seat {
    /// The sandbox with the bot's screen and browser. Never shared.
    pub fn desk(&self) -> String {
        format!("{}-desk", Daemon::computer_name(&self.bot_id))
    }
    /// Where the bot's shell starts and its files go.
    pub fn work(&self) -> String {
        if self.team { format!("/data/bots/{}", self.bot_id) } else { "/data/work".into() }
    }
    /// The browser's DevTools port, on the desktop's own loopback.
    pub fn cdp_port(&self) -> u16 {
        9223
    }
    /// The screen's socket in the desktop sandbox.
    pub fn socket(&self, control: bool) -> String {
        format!("/tmp/bosun/{}-1.sock", if control { "control" } else { "view" })
    }
}

/// A file name that is safe to write in the bot's folder, whatever the web site called it.
fn safe_file_name(name: &str) -> String {
    let clean: String = name
        .chars()
        .map(|c| if c.is_alphanumeric() || matches!(c, '.' | '-' | '_' | ' ' | '(' | ')') { c } else { '_' })
        .collect();
    let clean = clean.trim().trim_start_matches('.').to_string();
    if clean.is_empty() { "download".into() } else { clean.chars().take(120).collect() }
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
            return Err("You have no computer. Only automation agents get one.".into());
        }
        Ok(bot)
    }

    pub(crate) fn computer_lock(&self, computer: &str) -> Arc<tokio::sync::Mutex<()>> {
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
            return Err("Remove this agent's computer first. Its files and browser logins go with it.".into());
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
        }))
    }

    /// The bot's seat, giving it one if it has none: its own shell or the team's.
    fn seat_claim(&self, bot_id: &str) -> Result<Seat, String> {
        if let Some(seat) = self.seat(bot_id)? {
            return Ok(seat);
        }
        let team = self.computer_mode(bot_id) == "team";
        let computer = if team { self.team_computer_name() } else { Self::computer_name(bot_id) };
        let row = Sandbox {
            id: new_id("box"),
            bot_id: bot_id.to_string(),
            provider: self.sandbox.provider().to_string(),
            status: "stopped".into(),
            created_at: self.now(),
            last_used_at: None,
            computer: computer.clone(),
            mode: if team { "team" } else { "private" }.into(),
            controlled: false,
        };
        self.db.save_sandbox(&row).map_err(|e| e.message)?;
        Ok(Seat { bot_id: bot_id.to_string(), computer, team })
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

    /// Is this seat's desktop running? Asked of the sandbox once, then remembered.
    async fn desktop_is_up(&self, seat: &Seat) -> bool {
        if let Some(up) = lock(&self.desktops).get(&seat.bot_id).copied() {
            return up;
        }
        let probe = argv(&["xdpyinfo", "-display", DISPLAY]);
        let up = self.sandbox.run(&seat.desk(), "/", &probe, QUICK).await.is_ok_and(|o| o.code == 0);
        lock(&self.desktops).insert(seat.bot_id.clone(), up);
        up
    }

    /// Make sure a sandbox runs. One from an older image is made again when it next starts; its
    /// disk stays. Says whether it was running already.
    async fn sandbox_up(&self, name: &str, disk_at: &str) -> Result<bool, String> {
        let mut state = self.sandbox.state(name).await?;
        if state == State::Running {
            return Ok(true);
        }
        if state == State::Stopped && self.sandbox.outdated(name).await {
            self.sandbox.destroy(name, true).await?;
            state = State::Missing;
        }
        if state == State::Missing {
            self.sandbox.create(name, disk_at).await?;
        }
        self.sandbox.start(name).await?;
        Ok(false)
    }

    /// Make sure the bot's shell and desktop run, and note that the computer is in use.
    pub async fn computer_up(&self, bot_id: &str) -> Result<Seat, String> {
        self.computer_owner(bot_id)?;
        let seat = self.seat_claim(bot_id)?;
        let guard = self.computer_lock(&seat.computer);
        let _held = guard.lock().await;
        let shell_was_up = self.sandbox_up(&seat.computer, "/data").await?;
        if !self.sandbox_up(&seat.desk(), SEAT_HOME).await? {
            // The sandbox was started just now (first use, after sleep, or after someone removed
            // it): whatever we remembered about its desktop is stale.
            lock(&self.desktops).remove(bot_id);
        }
        let desktop_up = lock(&self.desktops).get(bot_id).copied().unwrap_or(false);
        if !shell_was_up || !desktop_up {
            let folders = argv(&["mkdir", "-p", &seat.work(), "/data/shared"]);
            self.sandbox.run(&seat.computer, "/", &folders, QUICK).await?;
        }
        if !desktop_up {
            let up = argv(&["desktop-up", "1", SEAT_PROFILE, SEAT_HOME]);
            let out = self.sandbox.run(&seat.desk(), "/", &up, Duration::from_secs(60)).await?;
            if out.code != 0 {
                return Err(format!("the desktop did not start: {}", out.stderr.trim()));
            }
            self.set_desktop(bot_id, true);
        }
        self.note_used(bot_id);
        Ok(seat)
    }

    /// The bot's browser, once it answers.
    async fn browser(&self, bot_id: &str) -> Result<Cdp, String> {
        let seat = self.computer_up(bot_id).await?;
        let desk = seat.desk();
        let deadline = tokio::time::Instant::now() + BROWSER_START;
        while !crate::cdp::ready(self.sandbox.as_ref(), &desk, seat.cdp_port()).await {
            if tokio::time::Instant::now() > deadline {
                return Err("the computer's browser did not start".into());
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
        Cdp::connect(self.sandbox.as_ref(), &desk, seat.cdp_port()).await
    }

    /// Refuse when the owner holds this bot's screen. The bot may neither act on it nor look at
    /// it then: what the owner types there is theirs.
    fn may_act(&self, bot_id: &str) -> Result<(), String> {
        if self.screens.controlled(bot_id) { Err(OWNER_HAS_CONTROL.into()) } else { Ok(()) }
    }

    /// Does another bot on this shell have its desktop up?
    fn other_seats_up(&self, computer: &str, except: &str) -> bool {
        let rows = self.db.sandboxes().unwrap_or_default();
        let up = lock(&self.desktops);
        rows.iter().any(|r| {
            r.computer == computer && r.bot_id != except && up.get(&r.bot_id).copied().unwrap_or(false)
        })
    }

    /// Put a bot's computer to sleep: its desktop stops, and its shell too unless a team mate
    /// is still using it. Files and browser logins stay.
    pub async fn computer_stop(&self, bot_id: &str) -> Result<(), String> {
        let Some(seat) = self.seat(bot_id)? else { return Ok(()) };
        self.screens.close(bot_id);
        let guard = self.computer_lock(&seat.computer);
        let _held = guard.lock().await;
        let desk = seat.desk();
        if self.sandbox.state(&desk).await? == State::Running {
            self.sandbox.stop(&desk).await?;
        }
        let shared = seat.team && self.other_seats_up(&seat.computer, bot_id);
        if !shared && self.sandbox.state(&seat.computer).await? == State::Running {
            self.sandbox.stop(&seat.computer).await?;
        }
        self.set_desktop(bot_id, false);
        Ok(())
    }

    /// Remove a bot's computer: its desktop with the browser profile, and its files. A private
    /// shell goes with its disk; the team shell goes when its last bot does.
    pub async fn computer_destroy(&self, bot_id: &str) -> Result<(), String> {
        let Some(seat) = self.seat(bot_id)? else { return Ok(()) };
        self.screens.close(bot_id);
        let guard = self.computer_lock(&seat.computer);
        let _held = guard.lock().await;
        self.sandbox.destroy(&seat.desk(), false).await?;
        let shared = self
            .db
            .sandboxes()
            .map_err(|e| e.message)?
            .iter()
            .any(|r| r.computer == seat.computer && r.bot_id != bot_id);
        if shared {
            // Only this bot's folder goes. The shell has to run for that, even if it was asleep.
            let state = self.sandbox.state(&seat.computer).await?;
            if state != State::Missing {
                if state == State::Stopped {
                    self.sandbox.start(&seat.computer).await?;
                }
                let wipe = argv(&["rm", "-rf", "--", &seat.work()]);
                self.sandbox.run(&seat.computer, "/", &wipe, QUICK).await?;
                if state == State::Stopped {
                    self.sandbox.stop(&seat.computer).await?;
                }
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
                    mode: self.computer_mode(&bot.id),
                    controlled: false,
                });
                continue;
            };
            let seat =
                Seat { bot_id: bot.id.clone(), computer: row.computer.clone(), team: row.mode == "team" };
            let desk = self.sandbox.state(&seat.desk()).await.unwrap_or(State::Missing);
            row.status = if desk == State::Running && self.desktop_is_up(&seat).await {
                "running"
            } else {
                // Not running: forget what we knew, so the next start brings the desktop up again.
                lock(&self.desktops).remove(&bot.id);
                match self.sandbox.state(&row.computer).await.unwrap_or(State::Missing) {
                    State::Missing if desk == State::Missing => "missing",
                    _ => "stopped",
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
    /// Run a shell command in the bot's shell. The screen and the browser are not there.
    pub async fn computer_exec(
        &self,
        bot_id: &str,
        command: &str,
        timeout_secs: u64,
    ) -> Result<String, String> {
        let seat = self.computer_up(bot_id).await?;
        let run = argv(&["sh", "-lc", command]);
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

    /// Move what the browser downloaded into the bot's folder (`downloads/`), where its shell can
    /// use it. The daemon carries each file across: the two sandboxes share nothing.
    pub async fn browser_downloads(&self, bot_id: &str) -> Result<String, String> {
        self.may_act(bot_id)?;
        let seat = self.computer_up(bot_id).await?;
        let desk = seat.desk();
        let find = argv(&["find", SEAT_DOWNLOADS, "-maxdepth", "1", "-type", "f", "-printf", r"%s\t%f\0"]);
        let listing = self.sandbox.run(&desk, "/", &find, QUICK).await?;
        let (mut moved, mut left) = (vec![], vec![]);
        for entry in listing.stdout.split(|b| *b == 0).filter(|e| !e.is_empty()) {
            let entry = String::from_utf8_lossy(entry);
            let Some((size, name)) = entry.split_once('\t') else { continue };
            if name.ends_with(".crdownload") {
                left.push(format!("{name} (still downloading)"));
                continue;
            }
            if size.parse::<u64>().unwrap_or(u64::MAX) > MAX_DOWNLOAD {
                left.push(format!("{name} (over {} MB)", MAX_DOWNLOAD / (1024 * 1024)));
                continue;
            }
            let from = format!("{SEAT_DOWNLOADS}/{name}");
            let bytes = self.sandbox.read_file(&desk, &from).await?;
            let safe = safe_file_name(name);
            self.sandbox
                .write_file(&seat.computer, &format!("{}/downloads/{safe}", seat.work()), &bytes)
                .await?;
            self.sandbox.run(&desk, "/", &argv(&["rm", "-f", "--", &from]), QUICK).await?;
            moved.push(safe);
        }
        self.note_used(bot_id);
        let mut text = if moved.is_empty() {
            "No finished downloads.".to_string()
        } else {
            format!("Moved {} file(s) into downloads/: {}", moved.len(), moved.join(", "))
        };
        if !left.is_empty() {
            text.push_str(&format!("\nLeft in the browser: {}", left.join(", ")));
        }
        Ok(text)
    }

    /// A PNG of the bot's whole desktop, as it is right now.
    pub async fn computer_observe(&self, bot_id: &str) -> Result<Vec<u8>, String> {
        self.may_act(bot_id)?;
        let seat = self.computer_up(bot_id).await?;
        let shot = argv(&["import", "-display", DISPLAY, "-window", "root", "png:-"]);
        let out = self.sandbox.run(&seat.desk(), "/", &shot, QUICK).await?;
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
                    let mut run = argv(&["env", DISPLAY_ENV]);
                    run.extend(tool.iter().cloned());
                    let out = self.sandbox.run(&seat.desk(), "/", &run, QUICK).await?;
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
        self.may_act(bot_id)?;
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
        no_value_selector(target)?;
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
        no_value_selector(selector)?;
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
        self.may_act(bot_id)?;
        let mut page = self.browser(bot_id).await?;
        let png = page.screenshot().await?;
        self.keep_shot(&png)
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
                let mut v = json!({ "name": c.name, "value": c.value, "path": c.path,
                    "secure": c.secure, "httpOnly": c.http_only });
                // A cookie its site set for itself alone (no leading dot) stays host-only.
                if c.domain.starts_with('.') {
                    v["domain"] = json!(c.domain);
                } else {
                    let scheme = if c.secure { "https" } else { "http" };
                    v["url"] = json!(format!("{scheme}://{}{}", c.domain, c.path));
                }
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

    /// Is the page the bot's browser is on part of the entry's site? Nothing is filled otherwise.
    async fn on_entry_site(page: &mut Cdp, entry: &VaultEntry) -> Result<(), String> {
        let here = page.eval("location.href").await?;
        let on_site = reqwest::Url::parse(here.as_str().unwrap_or(""))
            .is_ok_and(|u| crate::vault::origin_allows(entry, &u));
        if on_site {
            Ok(())
        } else {
            Err(format!("{} may only be filled in on {}. Nothing was typed.", entry.name, entry.origin))
        }
    }

    /// The start of a fill script: it stops unless the page is still on the entry's site. Checked in
    /// the same script that fills, so a navigation cannot land between the check and the fill.
    fn site_guard(entry: &VaultEntry) -> String {
        format!("if (location.origin !== {}) return 'wrong-site';", js_string(&entry.origin))
    }

    fn wrong_site(entry: &VaultEntry) -> String {
        format!("{} may only be filled in on {}. Nothing was typed.", entry.name, entry.origin)
    }

    /// Fill a vault login into the page the bot's browser is on. Only when that page is on the
    /// login's site. A code field on the same page gets the login's one-time code, if it has one.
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
        Self::on_entry_site(&mut page, &row.entry).await?;
        let code = match &totp_seed {
            Some(seed) => Some(crate::vault::totp(seed, self.now() / 1000)?),
            None => None,
        };
        self.vault_note_used([password.clone()].into_iter().chain(code.clone()));
        // Set values the way a person's typing would, so the page's own scripts notice.
        let script = format!(
            "(() => {{ {guard} {FILL_JS}
               const pass = document.querySelector('input[type=password]');
               const code = codeField();
               const user = [...document.querySelectorAll('input[type=email],input[autocomplete=username],input[name*=user i],input[name*=email i],input[name*=login i],input[type=text]')].find((el) => el !== code && !codeBoxes(el)) || null;
               return [set(user, {u}), set(pass, {p}), {c} ? fillCode(code, {c}) : false] }})()",
            guard = Self::site_guard(&row.entry),
            u = js_string(row.entry.username.as_deref().unwrap_or("")),
            p = js_string(&password),
            c = code.as_deref().map(js_string).unwrap_or_else(|| "null".into()),
        );
        let filled = page.eval(&script).await?;
        if filled == "wrong-site" {
            return Err(Self::wrong_site(&row.entry));
        }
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

    /// Fill a sign-in code (2FA) into the page the bot's browser is on, for a vault login. With
    /// a one-time code secret Bosun makes the code; without one the owner gets a card and types
    /// the code a site sent them by text or email. The bot never sees the code either way.
    pub async fn browser_fill_code(&self, ctx: &TurnCtx, entry: &str) -> Result<String, String> {
        let bot_id = ctx.bot_id.as_str();
        let row = self.vault_find(entry)?;
        if !self.vault_granted(bot_id, &row.entry) {
            return Err(format!("Not approved. Ask with vault_request for {:?} first.", row.entry.name));
        }
        let Secret::Login { totp_seed, .. } = self.vault_secret(&row).map_err(|e| e.message)? else {
            return Err(format!("{} is not a login", row.entry.name));
        };
        self.may_act(bot_id)?;
        let mut page = self.browser(bot_id).await?;
        Self::on_entry_site(&mut page, &row.entry).await?;
        // Where the code is asked for, so the owner's card can say it.
        let probe = format!(
            "(() => {{ {guard} {FILL_JS} return codeField() ? location.origin + location.pathname : null }})()",
            guard = Self::site_guard(&row.entry)
        );
        let at = page.eval(&probe).await?;
        if at == "wrong-site" {
            return Err(Self::wrong_site(&row.entry));
        }
        let Some(at) = at.as_str().map(|a| a.chars().take(300).collect::<String>()) else {
            return Err("there is no one-time code field on this page".into());
        };
        let code = match &totp_seed {
            Some(seed) => crate::vault::totp(seed, self.now() / 1000)?,
            None => {
                let e = &row.entry;
                let bot = self.db.bot(bot_id).map_err(|e| e.message)?;
                let intent = format!("{} needs the sign-in code {} sent you", bot.name, e.origin);
                let payload = json!({ "entry_id": e.id, "intent": intent });
                let (name, origin) = (e.name.clone(), e.origin.clone());
                let mut expiry = None;
                let card_id = self
                    .post_card(ctx, "code", payload, |id, expires_at| {
                        expiry = expires_at;
                        Block::Code {
                            card_id: id.into(),
                            entry: name,
                            origin,
                            page: at,
                            answer: None,
                            expires_at,
                        }
                    })
                    .map_err(|e| e.message)?;
                let answer = self.wait_card(&card_id, expiry).await;
                self.set_going(bot_id, BotStatus::Working);
                match answer.strip_prefix(crate::cards::CODE_PREFIX) {
                    Some(code) => code.to_string(),
                    None if answer == "declined" => return Err("The owner declined to give the code.".into()),
                    None if answer == "expired" => {
                        return Err("Nobody answered in time. Nothing was typed.".into());
                    }
                    None => return Err("The code request closed. Nothing was typed.".into()),
                }
            }
        };
        self.vault_note_used([code.clone()]);
        // The wait can be long: check again that the bot may act and is still on the site.
        self.may_act(bot_id)?;
        let mut page = self.browser(bot_id).await?;
        Self::on_entry_site(&mut page, &row.entry).await?;
        let script = format!(
            "(() => {{ {guard} {FILL_JS} return fillCode(codeField(), {c}) }})()",
            guard = Self::site_guard(&row.entry),
            c = js_string(&code)
        );
        match page.eval(&script).await? {
            Value::Bool(true) => {}
            v if v == "wrong-site" => return Err(Self::wrong_site(&row.entry)),
            _ => return Err("the code field is gone from the page. Nothing was typed.".into()),
        }
        Ok("Filled the one-time code. You never see it. Submit the form next.".into())
    }

    /// Post a screenshot of the bot's browser in the chat.
    pub async fn browser_screenshot(&self, ctx: &TurnCtx) -> Result<String, String> {
        let id = self.browser_shot(&ctx.bot_id).await?;
        self.push_block(
            &ctx.chat_id,
            &ctx.message_id,
            Block::Image {
                url: format!("{SHOT_SCHEME}{id}"),
                alt: "Screenshot of the agent's browser".into(),
            },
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
