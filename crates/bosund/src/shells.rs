//! Shells the owner opens from the panel's Terminal mode: their own login shell, in the folder a
//! bot works in, so a command a bot asks them to run is one click away. Only the owner's app and
//! paired devices, when the owner allows it in Settings › Devices, reach these (over `/rpc`);
//! bots have no tool for them.
//! A shell lives until it is closed, its program exits, or the daemon stops.

use std::path::Path;
use std::sync::Arc;

use bosun_proto::Shell;
use serde::Deserialize;

use crate::error::{RpcErr, RpcResult};
use crate::term::{Spawn, Terminal};
use crate::{Daemon, lock};

/// At most this many shells at once on a host: each is a process the owner may forget about.
pub const MAX_SHELLS: usize = 8;

#[derive(Deserialize)]
pub struct ShellStartP {
    pub bot_id: String,
    #[serde(default)]
    pub cols: Option<u16>,
    #[serde(default)]
    pub rows: Option<u16>,
}

/// What of the daemon's environment a shell gets: what a login shell needs to start and find
/// things, and nothing else. The daemon's own token and address, an agent's keys and proxy
/// settings stay out; the shell's startup files set the rest as in any terminal.
fn kept_var(name: &str) -> bool {
    matches!(
        name,
        "PATH"
            | "HOME"
            | "USER"
            | "LOGNAME"
            | "SHELL"
            | "LANG"
            | "TMPDIR"
            | "TZ"
            | "SSH_AUTH_SOCK"
            | "__CF_USER_TEXT_ENCODING"
            | "TERM"
            | "COLORTERM"
    ) || name.starts_with("LC_")
}

/// The owner's shell: `$SHELL` as a login shell, else `/bin/sh`. A test daemon honours
/// `BOSUN_SHELL` instead, run as a plain (not login) shell with a fixed prompt, so nothing of the
/// machine (its startup files, host or user name) shows.
fn shell_program(test: bool) -> (String, Vec<String>, Vec<(String, String)>) {
    if test && let Some(sh) = std::env::var("BOSUN_SHELL").ok().filter(|s| !s.trim().is_empty()) {
        return (sh, vec![], vec![("PS1".into(), "$ ".into())]);
    }
    let sh = std::env::var("SHELL").ok().filter(|s| !s.trim().is_empty()).unwrap_or_else(|| "/bin/sh".into());
    (sh, vec!["-l".into()], vec![])
}

impl Daemon {
    /// The shells open for a bot, oldest first.
    pub fn list_shells(&self, bot_id: &str) -> Vec<Shell> {
        let mut list: Vec<Shell> =
            lock(&self.shells).values().filter(|s| s.bot_id == bot_id).cloned().collect();
        list.sort_by(|a, b| a.started_at.cmp(&b.started_at).then_with(|| a.id.cmp(&b.id)));
        list
    }

    /// Open a shell in the bot's folder: its project's folder, or its own work folder.
    pub fn start_shell(self: &Arc<Self>, p: ShellStartP) -> RpcResult<Shell> {
        let bot = self.db.bot(&p.bot_id)?;
        if lock(&self.shells).len() >= MAX_SHELLS {
            return Err(RpcErr::refused(format!(
                "{MAX_SHELLS} shells are open already. Close one to open another."
            )));
        }
        let cwd = self.bot_cwd(&bot);
        let id = crate::db::new_id("sh");
        let (program, args, mut env) = shell_program(self.config.fake_harness.is_some());
        // A daemon started by launchd often has no LANG; without one, shells and tools fall back
        // to ASCII and mangle anything else.
        if std::env::var("LANG").ok().is_none_or(|l| l.trim().is_empty()) {
            env.push(("LANG".into(), "en_US.UTF-8".into()));
        }
        let dropped: Vec<String> = std::env::vars_os()
            .filter_map(|(k, _)| k.into_string().ok())
            .filter(|k| !kept_var(k) && !env.iter().any(|(e, _)| e == k))
            .collect();
        let dropped: Vec<&str> = dropped.iter().map(String::as_str).collect();
        let term = Terminal::spawn(
            &id,
            Spawn {
                program: &program,
                args: &args,
                cwd: Path::new(&cwd),
                env: &env,
                env_remove: &dropped,
                cols: p.cols.unwrap_or(100).clamp(20, 500),
                rows: p.rows.unwrap_or(30).clamp(5, 500),
            },
        )
        .map_err(|e| RpcErr::internal(format!("could not start a shell: {e}")))?;
        let shell = Shell {
            id: id.clone(),
            bot_id: bot.id.clone(),
            cwd: cwd.display().to_string(),
            term_id: id.clone(),
            started_at: self.now(),
        };
        lock(&self.terms).insert(id.clone(), term.clone());
        lock(&self.shells).insert(id.clone(), shell.clone());
        self.hub.changed("shells");
        // `exit` in the shell closes it, as in any terminal app.
        let d = Arc::downgrade(self);
        tokio::spawn(async move {
            term.wait().await;
            if let Some(d) = d.upgrade() {
                d.forget_shell(&term.id);
            }
        });
        Ok(shell)
    }

    /// Close a shell: its program is ended and it is gone from the list.
    pub fn close_shell(&self, id: &str) -> RpcResult<()> {
        if !lock(&self.shells).contains_key(id) {
            return Err(RpcErr::not_found(&format!("shell {id}")));
        }
        if let Some(term) = lock(&self.terms).get(id).cloned() {
            term.kill();
        }
        self.forget_shell(id);
        Ok(())
    }

    /// The end of a shell's screen, as plain text.
    pub fn read_shell(&self, id: &str, lines: usize) -> RpcResult<String> {
        if !lock(&self.shells).contains_key(id) {
            return Err(RpcErr::not_found(&format!("shell {id}")));
        }
        Ok(lock(&self.terms).get(id).map(|t| t.text(lines.clamp(1, 2000))).unwrap_or_default())
    }

    fn forget_shell(&self, id: &str) {
        let had = lock(&self.shells).remove(id).is_some();
        lock(&self.terms).remove(id);
        if had {
            self.hub.changed("shells");
        }
    }

    /// A bot is going away: so do its shells.
    pub fn close_shells_of(&self, bot_id: &str) {
        for s in self.list_shells(bot_id) {
            let _ = self.close_shell(&s.id);
        }
    }
}
