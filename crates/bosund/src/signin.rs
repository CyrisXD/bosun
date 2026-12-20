//! One-click sign-in for subscription accounts.
//!
//! Bosun makes a folder for the account (`<home>/accounts/<id>/claude` or `.../codex`), links the
//! owner's usual setup into it (settings, skills, plugins; never sign-ins or sessions), and runs
//! the CLI's own login there: `claude auth login --claudeai` with `CLAUDE_CONFIG_DIR`, or
//! `codex login` with `CODEX_HOME`. The CLI opens the sign-in page and waits for the browser to
//! come back to it. `BROWSER` is a small script that notes the page's address, so the app can
//! offer it again or copy it, and then opens it.
//!
//! The folder's path is stored as it was used for the login: Claude Code names its Keychain item
//! after a hash of that path, so turns must use the very same string.
//!
//! Bosun never reads tokens. It asks `claude auth status --json` who signed in; for Codex it reads
//! the email and plan claims from the sign-in's ID token, nothing else.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::Engine;
use bosun_proto::{Account, SignIn};
use serde_json::Value;
use tokio::io::{AsyncBufReadExt, AsyncRead, BufReader};
use tokio::process::Command;
use tokio_util::sync::CancellationToken;

use crate::Daemon;
use crate::db::new_id;
use crate::error::{RpcErr, RpcResult};

/// How long a sign-in may wait for the browser.
const SIGNIN_TIMEOUT: Duration = Duration::from_secs(15 * 60);
/// How long `auth status` or `logout` may take.
const CLI_TIMEOUT: Duration = Duration::from_secs(30);

/// What a Claude Code account shares with the owner's own `~/.claude`. Everything else (the
/// sign-in, `.claude.json`, sessions, history) stays the account's own.
const CLAUDE_SHARED: &[&str] = &[
    "settings.json",
    "CLAUDE.md",
    "skills",
    "plugins",
    "agents",
    "commands",
    "hooks",
    "output-styles",
    "keybindings.json",
];
/// What a Codex account shares with the owner's own `~/.codex`.
const CODEX_SHARED: &[&str] = &["config.toml", "AGENTS.md", "skills", "prompts", "rules"];

/// Notes the sign-in page's address for Bosun, then opens it.
const BROWSER_SCRIPT: &str = "#!/bin/sh\n\
printf '%s\\n' \"$1\" > \"$BOSUN_SIGNIN_URL_FILE\"\n\
case \"$1\" in https://*) ;; *) exit 0 ;; esac\n\
if [ -n \"$BOSUN_SIGNIN_OPEN\" ]; then exec \"$BOSUN_SIGNIN_OPEN\" \"$1\"; fi\n";

#[derive(Default)]
pub struct SignIns {
    pub(crate) jobs: Mutex<HashMap<String, Job>>,
    /// OpenRouter sign-ins waiting for their code, by job id.
    pub(crate) openrouter: Mutex<HashMap<String, crate::openrouter::Pending>>,
}

pub(crate) struct Job {
    pub(crate) info: SignIn,
    pub(crate) cancel: CancellationToken,
}

/// Who a CLI says is signed in.
#[derive(Debug, Default, PartialEq)]
pub struct Identity {
    pub email: String,
    pub plan: String,
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Where a sign-in page may be. Anything else the CLI prints (an update notice, say) is not it.
const SIGNIN_HOSTS: &[&str] = &["claude.ai", "claude.com", "anthropic.com", "openai.com", "chatgpt.com"];

/// A sign-in page's address: `https://` on one of the sign-in hosts (`.test` hosts for the fakes).
fn signin_url(url: &str) -> bool {
    // Read as a browser reads it (a backslash is a slash there), with no name and password part.
    let Ok(u) = reqwest::Url::parse(url) else { return false };
    let host = u.host_str().unwrap_or("").to_ascii_lowercase();
    u.scheme() == "https"
        && u.username().is_empty()
        && u.password().is_none()
        && !url.contains('\\')
        && (host.ends_with(".test")
            || SIGNIN_HOSTS.iter().any(|h| host == *h || host.ends_with(&format!(".{h}"))))
}

/// The first sign-in page address in a line of CLI output.
pub(crate) fn find_url(line: &str) -> Option<String> {
    let start = line.find("https://")?;
    let url: String = line[start..].chars().take_while(|c| !c.is_whitespace()).collect();
    signin_url(&url).then_some(url)
}

/// Email and plan from a Codex `auth.json`: the claims of its ID token. Nothing else is read.
pub fn codex_identity(auth_json: &str) -> Identity {
    let Ok(v) = serde_json::from_str::<Value>(auth_json) else { return Identity::default() };
    let Some(token) = v.pointer("/tokens/id_token").and_then(Value::as_str) else {
        return Identity::default();
    };
    let Some(payload) = token.split('.').nth(1) else { return Identity::default() };
    let payload = payload.trim_end_matches('=');
    let Ok(bytes) = base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(payload) else {
        return Identity::default();
    };
    let Ok(claims) = serde_json::from_slice::<Value>(&bytes) else { return Identity::default() };
    let text = |p: &str| claims.pointer(p).and_then(Value::as_str).unwrap_or_default().to_string();
    Identity {
        email: text("/email"),
        plan: claims
            .get("https://api.openai.com/auth")
            .and_then(|a| a.get("chatgpt_plan_type"))
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_lowercase(),
    }
}

/// Email and plan from `claude auth status --json`.
pub fn claude_identity(status_json: &str) -> Identity {
    let Ok(v) = serde_json::from_str::<Value>(status_json) else { return Identity::default() };
    if v.get("loggedIn").and_then(Value::as_bool) != Some(true) {
        return Identity::default();
    }
    let text = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or_default().to_string();
    Identity { email: text("email"), plan: text("subscriptionType").to_lowercase() }
}

/// The plan as people say it: "max" → "Max".
/// Who `agy login --status` says is signed in: the first email address in what it prints, and
/// the plan when it names one.
pub fn agy_identity(text: &str) -> Identity {
    let email = text
        .split(|c: char| c.is_whitespace() || matches!(c, '(' | ')' | '<' | '>' | ',' | '"' | '\''))
        .map(|w| w.trim_end_matches(['.', ':']))
        .find(|w| w.contains('@') && w.contains('.') && !w.starts_with('@'))
        .unwrap_or("")
        .to_string();
    let lower = text.to_lowercase();
    let plan = ["ultra", "pro", "free"]
        .iter()
        .find(|p| {
            lower.contains(&format!("ai {p}"))
                || lower.contains(&format!("{p} plan"))
                || lower.contains(&format!("tier: {p}"))
        })
        .map(|p| p.to_string())
        .unwrap_or_default();
    Identity { email, plan }
}

fn plan_label(plan: &str) -> String {
    let mut c = plan.chars();
    c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
}

impl Daemon {
    fn signin_root(&self) -> PathBuf {
        self.config.home.join("accounts")
    }

    /// A login account whose folder Bosun made, so Bosun may sign it out and delete it.
    /// Only the exact folder a sign-in made for this account counts: `<home>/accounts/<id>/<agent>`
    /// (the sign-in's id is the account's).
    pub fn managed_dir(&self, a: &Account) -> Option<PathBuf> {
        if a.kind != "login" || a.config_dir.is_empty() || !matches!(a.harness.as_str(), "claude" | "codex") {
            return None;
        }
        if a.id.is_empty() || !a.id.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') {
            return None;
        }
        let dir = PathBuf::from(&a.config_dir);
        let root = self.signin_root();
        let real = root.canonicalize().unwrap_or_else(|_| root.clone());
        [root, real].into_iter().any(|r| dir == r.join(&a.id).join(&a.harness)).then_some(dir)
    }

    /// A folder inside the one Bosun keeps for signed-in accounts. Nobody may name one by hand.
    pub fn in_signin_root(&self, dir: &str) -> bool {
        let dir = Path::new(dir);
        let root = self.signin_root();
        let real = root.canonicalize().unwrap_or_else(|_| root.clone());
        let resolved = dir.canonicalize().unwrap_or_else(|_| dir.to_path_buf());
        dir.components().any(|c| matches!(c, std::path::Component::ParentDir))
            || [&root, &real].iter().any(|r| dir.starts_with(r) || resolved.starts_with(r))
    }

    fn cli_for(&self, harness: &str) -> RpcResult<(PathBuf, &'static str)> {
        match harness {
            "claude" => Ok((self.agent_bin("claude"), "CLAUDE_CONFIG_DIR")),
            "codex" => Ok((self.agent_bin("codex"), "CODEX_HOME")),
            // agy keeps its sign-in where `agy login` puts it (the system keyring): no folder.
            "antigravity" => Ok((self.agent_bin("antigravity"), "")),
            // Tests: the fake agent signs in the way Claude Code does.
            "fake" if self.config.fake_harness.is_some() => Ok((self.agent_bin("fake"), "CLAUDE_CONFIG_DIR")),
            other => {
                Err(RpcErr::invalid(format!("{other} has no sign-in: use claude, codex or antigravity")))
            }
        }
    }

    /// The agent's own config folder when Bosun was told one (`CLAUDE_CONFIG_DIR`, `CODEX_HOME`).
    fn own_dir(&self, harness: &str) -> Option<PathBuf> {
        match harness {
            "codex" => self.config.codex_home.clone(),
            _ => self.config.claude_config_dir.clone(),
        }
    }

    /// The owner's own setup folder of an agent.
    pub(crate) fn own_setup_dir(&self, harness: &str) -> Option<PathBuf> {
        self.own_setup(harness)
    }

    /// Whether Claude Code (or the fake agent) is signed in in a folder, and as whom.
    pub(crate) async fn claude_signed_in(&self, harness: &str, dir: Option<&Path>) -> (bool, Identity) {
        let Ok((bin, var)) = self.cli_for(harness) else { return (false, Identity::default()) };
        let mut cmd = Command::new(bin);
        cmd.args(["auth", "status", "--json"]).stdin(Stdio::null()).kill_on_drop(true);
        match dir.map(Path::to_path_buf).or_else(|| self.own_dir(harness)) {
            Some(dir) => cmd.env(var, dir),
            None => cmd.env_remove(var),
        };
        match tokio::time::timeout(CLI_TIMEOUT, cmd.output()).await {
            Ok(Ok(out)) => {
                let text = String::from_utf8_lossy(&out.stdout);
                let logged_in = serde_json::from_str::<Value>(&text)
                    .ok()
                    .and_then(|v| v.get("loggedIn").and_then(Value::as_bool))
                    .unwrap_or(false);
                (logged_in, claude_identity(&text))
            }
            _ => (false, Identity::default()),
        }
    }

    /// Whether Antigravity is signed in on this computer (`agy login --status`), and as whom when
    /// it says. Only the computer's own sign-in counts: Bosun makes no Antigravity folders.
    pub(crate) async fn agy_signed_in(&self, dir: Option<&Path>) -> (bool, Identity) {
        if dir.is_some() {
            return (false, Identity::default());
        }
        let mut cmd = Command::new(self.agent_bin("antigravity"));
        cmd.args(["login", "--status"])
            .env("AGY_CLI_DISABLE_AUTO_UPDATE", "true")
            .current_dir(std::env::temp_dir())
            .stdin(Stdio::null())
            .kill_on_drop(true);
        match tokio::time::timeout(CLI_TIMEOUT, cmd.output()).await {
            Ok(Ok(out)) if out.status.success() => {
                let text = format!(
                    "{}\n{}",
                    String::from_utf8_lossy(&out.stdout),
                    String::from_utf8_lossy(&out.stderr)
                );
                (true, agy_identity(&text))
            }
            _ => (false, Identity::default()),
        }
    }

    /// The owner's own setup for a harness, whose parts a new account shares.
    fn own_setup(&self, harness: &str) -> Option<PathBuf> {
        let home = std::env::var_os("HOME").map(PathBuf::from);
        match harness {
            "claude" => self.config.claude_config_dir.clone().or_else(|| home.map(|h| h.join(".claude"))),
            "codex" => self.config.codex_home.clone().or_else(|| home.map(|h| h.join(".codex"))),
            _ => None,
        }
    }

    fn link_own_setup(&self, harness: &str, dir: &Path) {
        let Some(src) = self.own_setup(harness) else { return };
        let names = if harness == "claude" { CLAUDE_SHARED } else { CODEX_SHARED };
        for name in names {
            let from = src.join(name);
            let to = dir.join(name);
            if from.exists() && !to.exists() {
                #[cfg(unix)]
                let _ = std::os::unix::fs::symlink(&from, &to);
            }
        }
    }

    pub fn signin_get(&self, id: &str) -> RpcResult<SignIn> {
        lock(&self.signins.jobs)
            .get(id)
            .map(|j| j.info.clone())
            .ok_or_else(|| RpcErr::not_found("no such sign-in"))
    }

    pub fn signin_cancel(&self, id: &str) -> RpcResult<SignIn> {
        let jobs = lock(&self.signins.jobs);
        let job = jobs.get(id).ok_or_else(|| RpcErr::not_found("no such sign-in"))?;
        job.cancel.cancel();
        Ok(job.info.clone())
    }

    pub(crate) fn signin_update(&self, id: &str, f: impl FnOnce(&mut SignIn)) {
        if let Some(job) = lock(&self.signins.jobs).get_mut(id) {
            f(&mut job.info);
        }
        self.hub.changed("accounts");
    }

    /// Start the CLI's own sign-in in a new folder. The app follows it with `account.signin.get`
    /// on every `accounts` change.
    pub fn signin_start(self: &Arc<Self>, harness: &str) -> RpcResult<SignIn> {
        self.signin_begin(harness, None)
    }

    /// Sign in again where a sign-in lives: an account's folder (`id`), or the agent's own
    /// (`id` empty). Nothing is added; the account notes who signed in.
    pub fn signin_again(self: &Arc<Self>, harness: &str, id: &str) -> RpcResult<SignIn> {
        let account = if id.is_empty() {
            None
        } else {
            let a = self.account(id)?;
            if a.kind == "api" || a.harness != harness {
                return Err(RpcErr::invalid("that is not a sign-in of this harness"));
            }
            Some(a)
        };
        self.signin_begin(harness, Some(account))
    }

    /// `again`: `None` makes a new sign-in in a new folder; `Some(None)` signs the agent's own
    /// in again; `Some(Some(a))` signs `a`'s folder in again.
    fn signin_begin(self: &Arc<Self>, harness: &str, again: Option<Option<Account>>) -> RpcResult<SignIn> {
        let (bin, dir_var) = self.cli_for(harness)?;
        if harness == "antigravity" && !matches!(again, Some(None)) {
            return Err(RpcErr::refused(
                "Antigravity uses this computer's own Google sign-in. Use Sign in on its System default.",
            ));
        }
        {
            // One sign-in per agent at a time: another start gets the one that is waiting.
            // Finished ones are kept ten minutes for the app to show.
            let now = self.now();
            let mut jobs = lock(&self.signins.jobs);
            jobs.retain(|_, j| j.info.state == "waiting" || now - j.info.started_at < 10 * 60 * 1000);
            if let Some(j) = jobs.values().find(|j| j.info.harness == harness && j.info.state == "waiting") {
                return Ok(j.info.clone());
            }
        }
        let fresh = again.is_none();
        let (id, root, dir) = match &again {
            None => {
                let id = new_id("acct");
                let root = self.signin_root().join(&id);
                let dir = root.join(harness);
                std::fs::create_dir_all(&dir).map_err(RpcErr::internal)?;
                let dir = dir.canonicalize().map_err(RpcErr::internal)?;
                (id, root, Some(dir))
            }
            // Again: only the page's address and the browser script live in a folder of the run's.
            Some(a) => {
                let id = new_id("signin");
                let root = self.config.home.join("run").join(&id);
                std::fs::create_dir_all(&root).map_err(RpcErr::internal)?;
                let dir = match a {
                    Some(a) if !a.config_dir.is_empty() => Some(PathBuf::from(&a.config_dir)),
                    _ => self.own_dir(harness),
                };
                (id, root, dir)
            }
        };
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o700));
        }
        if let (true, Some(dir)) = (fresh, &dir) {
            self.link_own_setup(harness, dir);
        }
        let script = root.join("open-browser");
        std::fs::write(&script, BROWSER_SCRIPT).map_err(RpcErr::internal)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o700))
                .map_err(RpcErr::internal)?;
        }
        let url_file = root.join("signin-url");

        let mut cmd = Command::new(&bin);
        if matches!(harness, "codex" | "antigravity") {
            cmd.arg("login");
        } else {
            cmd.args(["auth", "login", "--claudeai"]);
        }
        if !dir_var.is_empty() {
            match &dir {
                Some(dir) => cmd.env(dir_var, dir),
                None => cmd.env_remove(dir_var),
            };
        }
        cmd.env("BROWSER", &script)
            .env("BOSUN_SIGNIN_URL_FILE", &url_file)
            .env("BOSUN_SIGNIN_OPEN", self.config.open_bin.clone().unwrap_or_default())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        let mut child = cmd.spawn().map_err(|e| {
            let _ = std::fs::remove_dir_all(&root);
            RpcErr::refused(format!("could not run {}: {e}", bin.display()))
        })?;

        let info = SignIn {
            id: id.clone(),
            harness: harness.into(),
            state: "waiting".into(),
            url: String::new(),
            account: None,
            error: String::new(),
            started_at: self.now(),
        };
        let cancel = CancellationToken::new();
        lock(&self.signins.jobs).insert(id.clone(), Job { info: info.clone(), cancel: cancel.clone() });
        self.hub.changed("accounts");

        // The CLI's output: the page's address (when it prints one) and the last line, which is
        // what a failure says.
        let last_line = Arc::new(Mutex::new(String::new()));
        let watch = |out: Option<Box<dyn AsyncRead + Unpin + Send>>| {
            let d = self.clone();
            let id = id.clone();
            let last = last_line.clone();
            tokio::spawn(async move {
                let Some(out) = out else { return };
                let mut lines = BufReader::new(out).lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    let line = line.trim().to_string();
                    if line.is_empty() {
                        continue;
                    }
                    if let Some(url) = find_url(&line) {
                        if d.signin_get(&id).is_ok_and(|s| s.url.is_empty()) {
                            d.signin_update(&id, |s| s.url = url);
                        }
                    } else {
                        *lock(&last) = line.chars().take(300).collect();
                    }
                }
            })
        };
        watch(child.stdout.take().map(|o| Box::new(o) as Box<dyn AsyncRead + Unpin + Send>));
        watch(child.stderr.take().map(|o| Box::new(o) as Box<dyn AsyncRead + Unpin + Send>));

        let d = self.clone();
        let harness = harness.to_string();
        tokio::spawn(async move {
            // Kept open: some CLIs give up when their input ends.
            let _stdin = child.stdin.take();
            let deadline = tokio::time::sleep(SIGNIN_TIMEOUT);
            tokio::pin!(deadline);
            let mut tick = tokio::time::interval(Duration::from_millis(300));
            let outcome: Result<(), String> = loop {
                tokio::select! {
                    status = child.wait() => {
                        break match status {
                            Ok(s) if s.success() => Ok(()),
                            Ok(_) => Err({
                                let l = lock(&last_line).clone();
                                if l.is_empty() { "the sign-in did not finish".into() } else { l }
                            }),
                            Err(e) => Err(e.to_string()),
                        };
                    }
                    _ = cancel.cancelled() => {
                        let _ = child.kill().await;
                        break Err("cancelled".into());
                    }
                    _ = d.shutdown.cancelled() => {
                        let _ = child.kill().await;
                        break Err("Bosun stopped".into());
                    }
                    _ = &mut deadline => {
                        let _ = child.kill().await;
                        break Err("the sign-in timed out: nobody finished it in the browser".into());
                    }
                    _ = tick.tick() => {
                        // The page `BROWSER` was given wins over one printed: it comes back here.
                        if let Ok(url) = std::fs::read_to_string(&url_file) {
                            let url = url.trim().to_string();
                            if signin_url(&url) && d.signin_get(&id).is_ok_and(|s| s.url != url) {
                                d.signin_update(&id, |s| s.url = url);
                            }
                        }
                    }
                }
            };
            let result = match (outcome, &again, &dir) {
                (Ok(()), None, Some(dir)) => d.signin_finish(&id, &harness, dir).await,
                (Ok(()), Some(a), _) => d.signin_refresh(&harness, dir.as_deref(), a.clone()).await,
                (Ok(()), None, None) => Err("the sign-in has no folder".into()),
                (Err(e), _, _) => Err(e),
            };
            match result {
                Ok(account) => {
                    let _ = std::fs::remove_file(&url_file);
                    let _ = std::fs::remove_file(&script);
                    if !fresh {
                        let _ = std::fs::remove_dir_all(&root);
                    }
                    d.agents_changed();
                    d.signin_update(&id, |s| {
                        s.state = "done".into();
                        s.account = account;
                    });
                }
                Err(e) => {
                    // A new folder is signed out and goes; a sign-in that was there stays.
                    if let (true, Some(dir)) = (fresh, &dir) {
                        d.sign_out(&harness, dir).await;
                    }
                    let _ = std::fs::remove_dir_all(&root);
                    d.signin_update(&id, |s| {
                        s.state = if e == "cancelled" { "cancelled".into() } else { "failed".into() };
                        s.error = if e == "cancelled" { String::new() } else { e };
                    });
                }
            }
        });
        Ok(info)
    }

    /// The owner's own sign-in of each agent that has one: what a bot without an account uses.
    pub async fn default_accounts(&self) -> Vec<bosun_proto::DefaultAccount> {
        let mut out = Vec::new();
        for harness in ["claude", "codex", "antigravity"] {
            let who = self.signin_identity(harness, None).await;
            out.push(bosun_proto::DefaultAccount {
                harness: harness.into(),
                email: who.email,
                plan: who.plan,
            });
        }
        out
    }

    /// Who is signed in, as the CLI says. `dir` `None` = the owner's own default account.
    pub async fn signin_identity(&self, harness: &str, dir: Option<&Path>) -> Identity {
        match harness {
            "claude" | "fake" => self.claude_signed_in(harness, dir).await.1,
            "antigravity" => self.agy_signed_in(dir).await.1,
            "codex" => {
                let home = dir.map(Path::to_path_buf).or_else(|| self.own_setup("codex"));
                home.and_then(|h| std::fs::read_to_string(h.join("auth.json")).ok())
                    .map(|j| codex_identity(&j))
                    .unwrap_or_default()
            }
            _ => Identity::default(),
        }
    }

    /// After the CLI says the sign-in worked: find out who it is, refuse one Bosun already has,
    /// and add the account.
    async fn signin_finish(&self, id: &str, harness: &str, dir: &Path) -> Result<Option<Account>, String> {
        let who = self.signin_identity(harness, Some(dir)).await;
        if who.email.is_empty() {
            return Err("the sign-in finished, but the CLI does not say who is signed in".into());
        }
        let accounts = self.db.accounts().map_err(|e| e.message)?;
        if let Some(same) =
            accounts.iter().find(|a| a.harness == harness && a.email.eq_ignore_ascii_case(&who.email))
        {
            return Err(format!("{} is already added as {}", who.email, same.name));
        }
        if self.signin_identity(harness, None).await.email.eq_ignore_ascii_case(&who.email) {
            return Err(format!(
                "{} is already here: it is the Default account, the one agents use without an account of their own. Sign in with a different account in the browser.",
                who.email
            ));
        }
        let mut name = who.email.clone();
        if !who.plan.is_empty() {
            name = format!("{} ({})", who.email, plan_label(&who.plan));
        }
        let taken = |n: &str| accounts.iter().any(|a| a.name == n);
        if taken(&name) {
            let base = name.clone();
            let mut n = 2;
            while taken(&format!("{base} {n}")) {
                n += 1;
            }
            name = format!("{base} {n}");
        }
        let fallback_order =
            accounts.iter().filter(|a| a.harness == harness).map(|a| a.fallback_order + 1).max().unwrap_or(0);
        let a = Account {
            id: id.into(),
            name,
            harness: harness.into(),
            config_dir: dir.to_string_lossy().into_owned(),
            fallback_order,
            kind: "login".into(),
            provider: String::new(),
            base_url: String::new(),
            vault_key: String::new(),
            model: String::new(),
            email: who.email,
            plan: who.plan,
        };
        self.db.add_account(&a).map_err(|e| e.message)?;
        Ok(Some(a))
    }

    /// After signing in again: the folder must say someone is signed in now. An account notes
    /// who it is.
    async fn signin_refresh(
        &self,
        harness: &str,
        dir: Option<&Path>,
        account: Option<Account>,
    ) -> Result<Option<Account>, String> {
        lock(&self.agents.who).clear();
        let who = match harness {
            "codex" => self.signin_identity(harness, dir).await,
            "antigravity" => {
                let (ok, who) = self.agy_signed_in(dir).await;
                if !ok {
                    return Err("the sign-in finished, but agy still says it is signed out".into());
                }
                who
            }
            _ => {
                let (ok, who) = self.claude_signed_in(harness, dir).await;
                if !ok {
                    return Err("the sign-in finished, but the harness still says it is signed out".into());
                }
                who
            }
        };
        let Some(mut a) = account else { return Ok(None) };
        if !who.email.is_empty() {
            (a.email, a.plan) = (who.email, who.plan);
            let _ = self.db.with(|c| {
                c.execute(
                    "UPDATE accounts SET email = ?2, plan = ?3 WHERE id = ?1",
                    [&a.id, &a.email, &a.plan],
                )
            });
            self.hub.changed("accounts");
        }
        Ok(Some(a))
    }

    /// Sign a folder's account out, so its Keychain item goes too. Errors are ignored: the
    /// folder may never have signed in.
    async fn sign_out(&self, harness: &str, dir: &Path) {
        let Ok((bin, dir_var)) = self.cli_for(harness) else { return };
        let mut cmd = Command::new(bin);
        if harness == "claude" {
            cmd.args(["auth", "logout"]);
        } else {
            cmd.arg("logout");
        }
        cmd.env(dir_var, dir)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        let _ = tokio::time::timeout(CLI_TIMEOUT, cmd.status()).await;
    }

    /// Remove an account. One whose folder Bosun made is signed out and its folder deleted.
    pub async fn remove_account(&self, id: &str) -> RpcResult<()> {
        let a = self.account(id)?;
        self.db.remove_account(&a.id)?;
        self.hub.changed("accounts");
        if let Some(dir) = self.managed_dir(&a) {
            self.sign_out(&a.harness, &dir).await;
            let _ = std::fs::remove_dir_all(self.signin_root().join(&a.id));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn jwt(claims: &str) -> String {
        let b = base64::engine::general_purpose::URL_SAFE_NO_PAD;
        format!("{}.{}.sig", b.encode("{\"alg\":\"none\"}"), b.encode(claims))
    }

    #[test]
    fn codex_identity_reads_email_and_plan_from_the_id_token() {
        let token =
            jwt(r#"{"email":"b@example.com","https://api.openai.com/auth":{"chatgpt_plan_type":"Pro"}}"#);
        let auth = format!(r#"{{"tokens":{{"id_token":"{token}","access_token":"x"}}}}"#);
        assert_eq!(codex_identity(&auth), Identity { email: "b@example.com".into(), plan: "pro".into() });
        assert_eq!(codex_identity(r#"{"OPENAI_API_KEY":"sk-fake"}"#), Identity::default());
        assert_eq!(codex_identity("not json"), Identity::default());
    }

    #[test]
    fn claude_identity_needs_a_signed_in_status() {
        let ok = r#"{"loggedIn":true,"email":"a@example.com","subscriptionType":"max"}"#;
        assert_eq!(claude_identity(ok), Identity { email: "a@example.com".into(), plan: "max".into() });
        assert_eq!(claude_identity(r#"{"loggedIn":false}"#), Identity::default());
    }

    #[test]
    fn finds_the_sign_in_address_in_a_line() {
        assert_eq!(
            find_url("visit: https://claude.ai/oauth/authorize?a=1&b=2 now").as_deref(),
            Some("https://claude.ai/oauth/authorize?a=1&b=2")
        );
        assert!(find_url("Update available: https://example.com/release").is_none());
        assert!(!signin_url("https://claude.ai@evil.example/x"));
        // A browser reads a backslash as a slash: this one opens evil.example.
        assert!(!signin_url("https://evil.example\\.claude.ai/x"));
        assert!(!signin_url("http://claude.ai/x"));
        assert!(signin_url("https://auth.openai.com/oauth/authorize?x=1"));
        assert_eq!(find_url("Opening browser to sign in…"), None);
        assert_eq!(plan_label("max"), "Max");
    }
}
