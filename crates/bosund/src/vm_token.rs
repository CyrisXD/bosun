//! One Claude Code sign-in for every VM on this host: a long-lived token from `claude
//! setup-token` (a year), not a sign-in per VM. Claude Code's ordinary sign-in rotates its refresh
//! token on each use, so copies of one sign-in log each other out; a setup token is never
//! refreshed, so every VM can use the same one.
//!
//! The token is made inside a VM (where Claude Code is installed) from a bot's "Sign in again"
//! card: `claude setup-token` runs in a terminal there (it draws a screen and prints nothing
//! without one), the card shows its sign-in page and takes the code the page ends with, and the
//! token it prints is kept, sealed with the vault's key, apart from the vault's entries (no bot can
//! be given it). Turns pass it to the VM as `CLAUDE_CODE_OAUTH_TOKEN` through `msb`'s own
//! environment (`-e KEY` without a value), so it never shows in a process list. A token that stops
//! working signs the bot out again, and the next "Sign in again" replaces it. Never logged.

use std::io::{Read, Write};
use std::sync::Arc;

use portable_pty::{CommandBuilder, PtySize, native_pty_system};

use crate::Daemon;
use crate::error::RpcResult;

const KEY: &str = "vm_claude_token";
/// When a token was made (ms), and when its owner was last told it is ending.
const MADE: &str = "vm_claude_token_made";
const WARNED: &str = "vm_claude_token_warned";
/// What a setup token starts with.
const PREFIX: &str = "sk-ant-oat01-";
const DAY_MS: i64 = 86_400_000;
/// How long a setup token lasts.
const LIFE_DAYS: i64 = 365;
/// A card says so from this many days before its end,
const WARN_DAYS: i64 = 14;
/// and again this often while nothing was done about it (a card left alone closes by then).
const WARN_EVERY_MS: i64 = 3 * DAY_MS;

/// Where the token of a sign-in is kept: `""` is this machine's own sign-in (every VM's, and
/// sandboxed agents on it); an account id is a Bosun-made sign-in, for sandboxed agents on it.
fn key_for(signin: &str) -> String {
    key_of(KEY, signin)
}

fn key_of(what: &str, signin: &str) -> String {
    if signin.is_empty() { what.to_string() } else { format!("{what}:{signin}") }
}

impl Daemon {
    /// The Claude Code token every VM uses, if the owner has made one.
    pub fn vm_claude_token(&self) -> Option<String> {
        self.claude_token("")
    }

    /// The setup token of a sign-in (`""`: this machine's own), if one was made.
    pub fn claude_token(&self, signin: &str) -> Option<String> {
        let key = key_for(signin);
        let stored = self.db.kv_get(&key).ok()??;
        let sealed = base64::Engine::decode(&base64::engine::general_purpose::STANDARD, stored).ok()?;
        let plain = crate::vault::open(&self.vault_key().ok()?, key.as_bytes(), &sealed).ok()?;
        String::from_utf8(plain).ok().filter(|t| t.starts_with(PREFIX))
    }

    pub(crate) fn set_claude_token(&self, signin: &str, token: &str) -> RpcResult<()> {
        let key = key_for(signin);
        let sealed = crate::vault::seal(&self.vault_key()?, key.as_bytes(), token.as_bytes())?;
        self.db.kv_set(&key, &base64::Engine::encode(&base64::engine::general_purpose::STANDARD, sealed))?;
        // A new year starts: cards that said the old one was ending have nothing left to ask.
        self.db.kv_set(&key_of(MADE, signin), &self.now().to_string())?;
        let _ = self.db.kv_take(&key_of(WARNED, signin));
        for c in self.db.pending_cards().unwrap_or_default() {
            if c.kind == "signin" && c.payload["renews"].as_str() == Some(signin) {
                let _ = self.retire_card(&c.id, "gone");
            }
        }
        Ok(())
    }

    /// Days until the setup token of `signin` ends, if there is one. A token from before its
    /// date was kept counts from the day it is first asked about.
    pub fn claude_token_days_left(&self, signin: &str) -> Option<i64> {
        self.db.kv_get(&key_for(signin)).ok()??;
        let made = self.db.kv_get(&key_of(MADE, signin)).ok().flatten().and_then(|t| t.parse::<i64>().ok());
        let made = made.unwrap_or_else(|| {
            let _ = self.db.kv_set(&key_of(MADE, signin), &self.now().to_string());
            self.now()
        });
        Some(LIFE_DAYS - (self.now() - made).max(0) / DAY_MS)
    }

    /// After a walled Claude Code turn: when the setup token it ran on ends within two weeks, a
    /// card in the chat says so, and its "Sign in again" makes the next one (the same step as
    /// after a sign-out) while the old one still works. One card per token at a time; "Not now"
    /// or leaving it alone brings it back a few days later. A token already past its end is the
    /// signed-out card's business.
    pub(crate) fn warn_token_ending(self: &Arc<Self>, chat_id: &str, bot: &bosun_proto::Bot) {
        if !matches!(bot.harness.as_str(), "claude" | "fake") {
            return;
        }
        let Ok(route) = self.route_for(bot) else { return };
        if route.is_api() {
            return;
        }
        let wall = self.isolation_of(bot);
        let signin = if wall == crate::isolation::VM {
            String::new()
        } else if wall == crate::isolation::SANDBOXED {
            route.account.as_ref().map(|a| a.id.clone()).unwrap_or_default()
        } else {
            return;
        };
        let Some(left) = self.claude_token_days_left(&signin).filter(|d| (1..=WARN_DAYS).contains(d)) else {
            return;
        };
        let now = self.now();
        let warned = key_of(WARNED, &signin);
        let last = self.db.kv_get(&warned).ok().flatten().and_then(|t| t.parse::<i64>().ok());
        if last.is_some_and(|at| now - at < WARN_EVERY_MS) {
            return;
        }
        let payload = serde_json::json!({ "harness": bot.harness, "signin_id": signin, "renews": signin });
        let harness = bot.harness.clone();
        let (id, name) = (signin.clone(), route.name.clone());
        let posted =
            self.post_card_message(chat_id, &bot.id, "signin", payload, Some(now + WARN_EVERY_MS), |card| {
                bosun_proto::Block::SignIn {
                    card_id: card.into(),
                    harness,
                    signin_id: id,
                    name,
                    answer: None,
                    url: String::new(),
                    user_code: String::new(),
                    paste: false,
                    days_left: Some(left as u32),
                }
            });
        if posted.is_ok() {
            let _ = self.db.kv_set(&warned, &now.to_string());
            self.refresh_waiting(&bot.id);
        }
    }

    /// Run `claude setup-token` in a terminal for a sign-in card: inside a VM (`exec` is the
    /// `msb exec -t` command) or on this machine for a sandboxed agent. Shows the page on the
    /// card, types pasted codes in, and keeps the token it prints as `signin`'s. True when a
    /// token was kept.
    pub(crate) async fn vm_setup_token(
        self: &Arc<Self>,
        card: &crate::db::Card,
        exec: crate::isolation::Launch,
        mut codes: tokio::sync::mpsc::Receiver<String>,
        timeout: std::time::Duration,
        signin: &str,
    ) -> bool {
        let (program, args, env) = exec;
        let pty = match native_pty_system().openpty(PtySize {
            rows: 40,
            cols: 1000,
            pixel_width: 0,
            pixel_height: 0,
        }) {
            Ok(p) => p,
            Err(e) => {
                tracing::warn!("no terminal for the sign-in: {e}");
                return false;
            }
        };
        let mut cmd = CommandBuilder::new(program);
        cmd.args(args);
        cmd.env_clear();
        for (k, v) in env {
            cmd.env(k, v);
        }
        let Ok(mut child) = pty.slave.spawn_command(cmd) else { return false };
        drop(pty.slave);
        let (Ok(mut reader), Ok(mut writer)) = (pty.master.try_clone_reader(), pty.master.take_writer())
        else {
            let _ = child.kill();
            return false;
        };
        let mut killer = child.clone_killer();
        let (screen_tx, mut screen) = tokio::sync::mpsc::unbounded_channel::<String>();
        std::thread::spawn(move || {
            let mut buf = [0u8; 4096];
            while let Ok(n) = reader.read(&mut buf) {
                if n == 0 || screen_tx.send(String::from_utf8_lossy(&buf[..n]).into_owned()).is_err() {
                    break;
                }
            }
        });
        let ended = tokio::task::spawn_blocking(move || child.wait());
        tokio::pin!(ended);
        let deadline = tokio::time::sleep(timeout);
        tokio::pin!(deadline);
        let mut seen = String::new();
        let mut shown_page = false;
        let token = loop {
            tokio::select! {
                Some(chunk) = screen.recv() => {
                    seen.push_str(&chunk);
                    let text = screen_text(&seen);
                    if let Some(t) = find_token(&text) {
                        break Some(t);
                    }
                    if !shown_page && let Some(url) = text.lines().find_map(crate::signin::find_url) {
                        shown_page = true;
                        let id = card.id.clone();
                        let _ = self.edit_blocks(&card.chat_id, &card.message_id, move |b| {
                            if let bosun_proto::Block::SignIn { card_id, url: u, paste, .. } = b
                                && *card_id == id
                            {
                                *u = url.clone();
                                *paste = true;
                            }
                        });
                    }
                    // Keep only the end: a long screen is redrawn, not grown.
                    if seen.len() > 64_000 {
                        seen.drain(..seen.len() - 16_000);
                    }
                }
                Some(code) = codes.recv() => {
                    let _ = writer.write_all(format!("{code}\r").as_bytes());
                    let _ = writer.flush();
                }
                _ = &mut ended => {
                    // The last of its screen may still be on its way: read until the terminal
                    // closes (the reader may not have handed over what it printed last).
                    let rest = async {
                        while let Some(chunk) = screen.recv().await {
                            seen.push_str(&chunk);
                            if find_token(&screen_text(&seen)).is_some() {
                                break;
                            }
                        }
                    };
                    let _ = tokio::time::timeout(std::time::Duration::from_secs(2), rest).await;
                    break find_token(&screen_text(&seen));
                }
                _ = self.shutdown.cancelled() => break None,
                _ = &mut deadline => break None,
            }
        };
        let _ = killer.kill();
        match token {
            Some(t) => self.set_claude_token(signin, &t).is_ok(),
            None => false,
        }
    }
}

/// What a terminal screen says, as text: a cursor move right is that many spaces, other control
/// sequences are dropped, and each carriage return starts a line.
pub fn screen_text(raw: &str) -> String {
    let mut out = String::new();
    let mut chars = raw.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\u{1b}' => match chars.peek() {
                Some('[') => {
                    chars.next();
                    let mut arg = String::new();
                    for c in chars.by_ref() {
                        if c.is_ascii_alphabetic() || c == '~' {
                            if c == 'C' {
                                let n = arg.parse::<usize>().unwrap_or(1).min(200);
                                out.extend(std::iter::repeat_n(' ', n));
                            }
                            break;
                        }
                        arg.push(c);
                    }
                }
                Some(']') => {
                    // A title or link: up to BEL or ESC \.
                    while let Some(c) = chars.next() {
                        if c == '\u{7}' || (c == '\u{1b}' && chars.next_if_eq(&'\\').is_some()) {
                            break;
                        }
                    }
                }
                _ => {
                    chars.next();
                }
            },
            '\r' => out.push('\n'),
            c if c.is_control() && c != '\n' => {}
            c => out.push(c),
        }
    }
    out
}

/// The setup token in a screen, once all of it is there (it ends where the token's characters do).
pub fn find_token(text: &str) -> Option<String> {
    let at = text.find(PREFIX)?;
    let token: String =
        text[at..].chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_').collect();
    // The rest must have arrived: something follows it on the screen.
    let complete = text.len() > at + token.len();
    (token.len() >= PREFIX.len() + 40 && complete).then_some(token)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_screen_reads_as_text() {
        let raw = "\u{1b}[2J\u{1b}[1;1HUse\u{1b}[1Cthe\u{1b}[1CURL\r\nhttps://claude.ai/oauth/authorize?x=1\u{1b}]0;title\u{7}\r\n";
        let t = screen_text(raw);
        assert!(t.contains("Use the URL"), "{t:?}");
        assert!(t.lines().any(|l| l.trim() == "https://claude.ai/oauth/authorize?x=1"), "{t:?}");
    }

    #[test]
    fn the_token_is_taken_only_whole() {
        let token = format!("{PREFIX}{}", "a1B2_c3-".repeat(8));
        assert_eq!(find_token(&format!("Your token:\n{token}\nStore it")), Some(token.clone()));
        assert_eq!(find_token(&format!("Your token:\n{}", &token[..30])), None);
        assert_eq!(find_token(&format!("Your token:\n{token}")), None, "it may go on in the next chunk");
        assert_eq!(find_token("no token here"), None);
    }
}
