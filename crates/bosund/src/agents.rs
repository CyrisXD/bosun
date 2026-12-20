//! Agents instead of accounts.
//!
//! A bot picks an agent, a model and a thinking level. Where the model runs follows from the
//! pick: the agent's sign-in (the one marked in use on this machine, or a sign-in the bot is
//! pinned to), a model server on this computer (found by itself), OpenRouter or an API key. The last
//! three are *model sources*; they still run through Bosun's proxy, so cost, budgets and keeping
//! keys away from the agent stay as they were.
//!
//! Under the hood sign-ins and API sources are still rows of the `accounts` table: a sign-in is a
//! `login` row of its agent, an API source an `api` row (machine-wide when its agent is empty).
//! A server on this computer gets a row of its own the first time a bot runs on it.
//!
//! This module also finds the agents themselves: installed or not, their version, whether a
//! newer one is out, and who is signed in; and installs or updates them with their own installer.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use bosun_proto::{
    Account, AgentJob, AgentSignIn, AgentStatus, Block, Bot, BotStatus, ModelGroup, ModelSource,
};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncRead, BufReader};

use crate::db::new_id;
use crate::error::{RpcErr, RpcResult};
use crate::turns::{Route, TurnCtx};
use crate::{Daemon, lock};

/// harness, name, npm package, oldest version Bosun works with.
const AGENTS: &[(&str, &str, &str, &str)] = &[
    ("claude", "Claude Code", "@anthropic-ai/claude-code", "2.0.0"),
    ("codex", "Codex", "@openai/codex", "0.153.0"),
    ("pi", "Pi", "@earendil-works/pi-coding-agent", "1.8.0"),
    // Not on npm: Google's own installer puts it in ~/.local/bin.
    ("antigravity", "Antigravity", "", "1.5.0"),
];

/// The order a new bot gets its agent in: the first that is ready.
const PRIORITY: &[&str] = &["claude", "codex", "pi", "antigravity"];

/// How long what a CLI said about itself is kept.
const PROBE_TTL: Duration = Duration::from_secs(60);
/// How long the newest version is kept.
const LATEST_TTL: Duration = Duration::from_secs(6 * 3600);
/// A limit whose reset is not known is tried again after this long.
const LIMIT_RETRY_MS: i64 = 15 * 60 * 1000;
/// How long a lost sign-in waits for the owner before the turn gives up.
const SIGNIN_WAIT_MS: i64 = 24 * 3600 * 1000;

pub fn agent_name(harness: &str) -> &str {
    match harness {
        "fake" => "Fake harness",
        h => AGENTS.iter().find(|a| a.0 == h).map(|a| a.1).unwrap_or(h),
    }
}

/// The label of an agent's own sign-in in the model menu.
pub(crate) fn signin_label(harness: &str) -> &'static str {
    match harness {
        "claude" | "fake" => "Claude subscription",
        "codex" => "ChatGPT subscription",
        "pi" => "Pi’s own sign-ins and keys",
        "antigravity" => "Google subscription",
        _ => "Own sign-in",
    }
}

/// The first `x.y.z` in what a CLI prints for `--version`.
pub fn parse_version(text: &str) -> String {
    text.split(|c: char| !(c.is_ascii_digit() || c == '.'))
        .find(|w| {
            w.split('.').filter(|p| !p.is_empty()).count() >= 2 && w.starts_with(|c: char| c.is_ascii_digit())
        })
        .map(|w| w.trim_end_matches('.').to_string())
        .unwrap_or_default()
}

/// Compare two dotted versions by their numbers.
pub fn older(a: &str, b: &str) -> bool {
    let nums = |v: &str| v.split('.').map(|p| p.parse::<u64>().unwrap_or(0)).collect::<Vec<_>>();
    let (a, b) = (nums(a), nums(b));
    for i in 0..a.len().max(b.len()) {
        let (x, y) = (a.get(i).copied().unwrap_or(0), b.get(i).copied().unwrap_or(0));
        if x != y {
            return x < y;
        }
    }
    false
}

/// Can this agent run on models from `provider`?
pub fn fits(harness: &str, provider: &str) -> bool {
    crate::localmodels::is_local(provider)
        || harness == "pi"
        || matches!(
            (harness, provider),
            ("claude" | "fake", "anthropic" | "openrouter" | "compatible")
                | ("codex", "openai" | "openrouter" | "compatible")
        )
}

pub(crate) fn source_label(a: &Account) -> String {
    match a.provider.as_str() {
        "openrouter" => "OpenRouter".into(),
        "anthropic" => "Anthropic API key".into(),
        "openai" => "OpenAI API key".into(),
        _ => a.name.clone(),
    }
}

fn home() -> Option<PathBuf> {
    std::env::var_os("HOME").filter(|h| !h.is_empty()).map(PathBuf::from)
}

/// A program by bare name, found on `PATH` or where the agents' own installers put it.
fn find_program(bin: &Path) -> Option<PathBuf> {
    if bin.components().count() > 1 {
        return bin.is_file().then(|| bin.to_path_buf());
    }
    let path = std::env::var_os("PATH").unwrap_or_default();
    let extra = home()
        .map(|h| {
            vec![
                h.join(".local/bin"),
                h.join(".claude/local"),
                h.join(".npm-global/bin"),
                h.join(".bun/bin"),
                h.join(".volta/bin"),
            ]
        })
        .unwrap_or_default();
    std::env::split_paths(&path)
        .chain(["/opt/homebrew/bin", "/usr/local/bin"].map(PathBuf::from))
        .chain(extra)
        .map(|d| d.join(bin))
        .find(|p| p.is_file())
}

/// What a CLI said about itself, kept a minute.
#[derive(Clone, Default)]
struct Probe {
    installed: bool,
    version: String,
}

#[derive(Default)]
pub struct Agents {
    probes: Mutex<HashMap<String, (Instant, Probe)>>,
    /// Who is signed in, by (agent, folder): (signed in, identity).
    pub(crate) who: Mutex<HashMap<String, (Instant, bool, crate::signin::Identity)>>,
    latest: Mutex<HashMap<String, (Instant, String)>>,
    jobs: Mutex<HashMap<String, AgentJob>>,
    /// Agents found ready at the last look, for a new bot's agent.
    ready: Mutex<Vec<String>>,
    /// Bots whose turn waits for a usage limit, with when it resets.
    pub limited: Mutex<HashMap<String, Option<i64>>>,
}

/// What a turn does after a limit or a lost sign-in.
pub enum After {
    /// Run again: the limit reset, the owner switched or signed in again.
    Again,
    /// Give up, saying why.
    Stop(String),
}

impl Daemon {
    // ---- programs ----

    /// The program for an agent: the configured one, found where installers put it.
    pub fn agent_bin(&self, harness: &str) -> PathBuf {
        let bin = match harness {
            "claude" => &self.config.claude_bin,
            "codex" => &self.config.codex_bin,
            "pi" => &self.config.pi_bin,
            "antigravity" => &self.config.agy_bin,
            "fake" => match &self.config.fake_harness {
                Some(b) => b,
                None => return PathBuf::from("bosun-fake-harness"),
            },
            other => return PathBuf::from(other),
        };
        find_program(bin).unwrap_or_else(|| bin.clone())
    }

    /// The agents this machine knows, in the order a new bot gets one.
    pub fn agent_harnesses(&self) -> Vec<&'static str> {
        let mut list: Vec<&'static str> = PRIORITY.to_vec();
        if self.config.fake_harness.is_some() {
            list.push("fake");
        }
        list
    }

    /// The agent a new bot gets: `BOSUN_DEFAULT_HARNESS`, the fake one in tests, else the first
    /// ready one (Claude Code, Codex, Pi) at the last look, else Claude Code.
    pub fn best_agent(&self) -> String {
        if let Ok(h) = std::env::var("BOSUN_DEFAULT_HARNESS")
            && !h.is_empty()
        {
            return h;
        }
        if self.config.fake_harness.is_some() {
            return "fake".into();
        }
        let ready = lock(&self.agents.ready).clone();
        PRIORITY
            .iter()
            .find(|h| ready.iter().any(|r| r == *h))
            .map_or_else(|| "claude".into(), |h| h.to_string())
    }

    async fn probe(&self, harness: &str) -> Probe {
        if let Some((at, p)) = lock(&self.agents.probes).get(harness)
            && at.elapsed() < PROBE_TTL
        {
            return p.clone();
        }
        let bin = self.agent_bin(harness);
        let mut cmd = tokio::process::Command::new(&bin);
        cmd.arg("--version")
            .current_dir(std::env::temp_dir())
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        let probe = match tokio::time::timeout(Duration::from_secs(15), cmd.output()).await {
            Ok(Ok(out)) => {
                let text = format!(
                    "{}\n{}",
                    String::from_utf8_lossy(&out.stdout),
                    String::from_utf8_lossy(&out.stderr)
                );
                Probe { installed: true, version: parse_version(&text) }
            }
            Ok(Err(e)) if e.kind() == std::io::ErrorKind::NotFound => Probe::default(),
            Ok(Err(_)) => Probe { installed: bin.is_file(), version: String::new() },
            Err(_) => Probe { installed: true, version: String::new() },
        };
        lock(&self.agents.probes).insert(harness.to_string(), (Instant::now(), probe.clone()));
        probe
    }

    /// The newest version of an agent on npm, asked at most every six hours. Empty: not known.
    async fn latest(&self, harness: &str) -> String {
        let Some(package) = AGENTS.iter().find(|a| a.0 == harness).map(|a| a.2).filter(|p| !p.is_empty())
        else {
            return String::new();
        };
        let Some(registry) = self.config.npm_registry.clone() else { return String::new() };
        if let Some((at, v)) = lock(&self.agents.latest).get(harness)
            && at.elapsed() < LATEST_TTL
        {
            return v.clone();
        }
        let url = format!("{}/{package}/latest", registry.trim_end_matches('/'));
        let v = match self.usage.http.get(url).timeout(Duration::from_secs(5)).send().await {
            Ok(r) if r.status().is_success() => r
                .json::<Value>()
                .await
                .ok()
                .and_then(|v| v["version"].as_str().map(str::to_string))
                .unwrap_or_default(),
            _ => String::new(),
        };
        lock(&self.agents.latest).insert(harness.to_string(), (Instant::now(), v.clone()));
        v
    }

    /// Whether a sign-in folder (`None`: the agent's own) is signed in, and as whom.
    async fn signed_in(&self, harness: &str, dir: Option<&Path>) -> (bool, crate::signin::Identity) {
        let key = format!("{harness}|{}", dir.map(|d| d.display().to_string()).unwrap_or_default());
        if let Some((at, ok, who)) = lock(&self.agents.who).get(&key)
            && at.elapsed() < PROBE_TTL
        {
            return (*ok, crate::signin::Identity { email: who.email.clone(), plan: who.plan.clone() });
        }
        let (ok, who) = match harness {
            "codex" => {
                let home = dir.map(Path::to_path_buf).or_else(|| self.own_setup_dir("codex"));
                let auth = home.and_then(|h| std::fs::read_to_string(h.join("auth.json")).ok());
                (auth.is_some(), auth.map(|a| crate::signin::codex_identity(&a)).unwrap_or_default())
            }
            "claude" | "fake" => self.claude_signed_in(harness, dir).await,
            "antigravity" => self.agy_signed_in(dir).await,
            _ => (true, crate::signin::Identity::default()),
        };
        lock(&self.agents.who).insert(
            key,
            (
                Instant::now(),
                ok,
                crate::signin::Identity { email: who.email.clone(), plan: who.plan.clone() },
            ),
        );
        (ok, who)
    }

    /// Forget what was found, so the next look asks again.
    pub fn agents_changed(&self) {
        lock(&self.agents.probes).clear();
        lock(&self.agents.who).clear();
        self.hub.changed("agents");
    }

    // ---- sign-ins ----

    /// The sign-in in use for an agent: an account id, or empty for the agent's own.
    pub fn signin_in_use(&self, harness: &str) -> String {
        let id = self.db.kv_get(&format!("agent.in_use.{harness}")).ok().flatten().unwrap_or_default();
        // A sign-in that is gone gives way to the agent's own.
        if id.is_empty() || self.login_account(harness, &id).is_none() {
            return String::new();
        }
        id
    }

    fn login_account(&self, harness: &str, key: &str) -> Option<Account> {
        self.db
            .accounts()
            .ok()?
            .into_iter()
            .find(|a| a.kind != "api" && a.harness == harness && (a.id == key || a.name == key))
    }

    /// Use this sign-in for every bot on the agent that is not pinned to another. A turn that
    /// waits for a limit tries again at once.
    pub fn use_signin(self: &Arc<Self>, harness: &str, id: &str) -> RpcResult<()> {
        if !id.is_empty() && self.login_account(harness, id).is_none() {
            return Err(RpcErr::not_found("no such sign-in for this harness"));
        }
        let id = self.login_account(harness, id).map(|a| a.id).unwrap_or_default();
        self.db.kv_set(&format!("agent.in_use.{harness}"), &id)?;
        self.hub.changed("accounts");
        self.agents_changed();
        self.hub.changed("bots");
        // Waiting turns on this agent go again on the new sign-in.
        let waiting: Vec<String> = self
            .db
            .pending_cards()?
            .into_iter()
            .filter(|c| c.kind == "limit" && c.payload["harness"] == harness)
            .map(|c| c.id)
            .collect();
        for card in waiting {
            let _ = self.answer_card(&card, "switched");
        }
        Ok(())
    }

    /// Remove a sign-in Bosun added. Its folder is signed out and deleted if Bosun made it.
    pub async fn remove_signin(&self, id: &str) -> RpcResult<()> {
        let a = self.account(id)?;
        if a.kind == "api" {
            return Err(RpcErr::invalid("that is a model source, not a sign-in"));
        }
        self.remove_account(&a.id).await?;
        if self.db.kv_get(&format!("agent.in_use.{}", a.harness))?.as_deref() == Some(a.id.as_str()) {
            self.db.kv_set(&format!("agent.in_use.{}", a.harness), "")?;
        }
        self.agents_changed();
        Ok(())
    }

    // ---- routes ----

    /// Where a bot's next turn runs: its model source, else the sign-in it is pinned to, else the
    /// sign-in in use for its agent (the agent's own when none is marked).
    pub fn route_for(&self, bot: &Bot) -> Result<Route, String> {
        let accounts = self.db.accounts().map_err(|e| e.message)?;
        let api = |a: &Account| Route { name: a.name.clone(), dir: None, account: Some(a.clone()) };
        let login = |a: &Account| Route {
            name: a.name.clone(),
            dir: (!a.config_dir.is_empty()).then(|| PathBuf::from(&a.config_dir)),
            account: Some(a.clone()),
        };
        if let Some(source) = bot.source.as_deref().filter(|s| !s.is_empty()) {
            if crate::localmodels::is_local(source) {
                return self.local_source(source, &bot.harness).map(|a| api(&a)).map_err(|e| e.message);
            }
            return match accounts.iter().find(|a| a.kind == "api" && (a.id == source || a.name == source)) {
                Some(a) if fits(&bot.harness, &a.provider) || a.harness == bot.harness => Ok(api(a)),
                Some(a) => Err(format!(
                    "{} cannot run on {}. Pick another model for this agent.",
                    agent_name(&bot.harness),
                    source_label(a)
                )),
                None => Err("The model source this agent runs on is gone. Pick another model for it.".into()),
            };
        }
        if let Some(pin) = bot.account.as_deref().filter(|a| !a.is_empty())
            && let Some(a) =
                accounts.iter().find(|a| a.harness == bot.harness && (a.id == pin || a.name == pin))
        {
            // An old pin to an API account is its source.
            return Ok(if a.kind == "api" { api(a) } else { login(a) });
        }
        let in_use = self.signin_in_use(&bot.harness);
        Ok(match accounts.iter().find(|a| !in_use.is_empty() && a.id == in_use) {
            Some(a) => login(a),
            None => Route { name: String::new(), dir: None, account: None },
        })
    }

    /// The account row a server on this computer runs through, made the first time it is needed.
    pub fn local_source(&self, kind: &str, harness: &str) -> RpcResult<Account> {
        let accounts = self.db.accounts()?;
        let mine = |a: &&Account| a.kind == "api" && a.provider == kind;
        if let Some(a) = accounts.iter().filter(mine).find(|a| a.harness == harness || a.harness.is_empty()) {
            return Ok(a.clone());
        }
        if let Some(a) = accounts.iter().find(mine) {
            return Ok(a.clone());
        }
        let base = self.local_place(kind);
        let name = format!("{} on this computer", crate::localmodels::name_of(kind));
        let a = Account {
            id: new_id("acct"),
            name,
            harness: String::new(),
            config_dir: String::new(),
            fallback_order: 0,
            kind: "api".into(),
            provider: kind.into(),
            base_url: if base.is_empty() { crate::localmodels::default_base(kind).into() } else { base },
            vault_key: String::new(),
            model: String::new(),
            email: String::new(),
            plan: String::new(),
        };
        self.db.add_account(&a)?;
        self.hub.changed("accounts");
        Ok(a)
    }

    /// Turn an `account` that names an API or local account into the bot's `source`. A sign-in
    /// stays a pin. Returns (account, source).
    pub fn split_pick(
        &self,
        account: Option<String>,
        source: Option<String>,
    ) -> (Option<String>, Option<String>) {
        let Some(key) = account.clone().filter(|a| !a.is_empty()) else { return (account, source) };
        match self.db.accounts().unwrap_or_default().into_iter().find(|a| a.id == key || a.name == key) {
            Some(a) if a.kind == "api" => {
                let s = if crate::localmodels::is_local(&a.provider) { a.provider } else { a.id };
                (Some(String::new()), Some(s))
            }
            _ => (account, source),
        }
    }

    /// Bots that were pinned to an API or local account run on it as their model source, with
    /// the same model; pins to sign-ins stay. Safe to run again.
    pub fn migrate_agents(&self) -> RpcResult<usize> {
        let accounts = self.db.accounts()?;
        let mut moved = 0;
        for mut bot in self.db.bots()? {
            let Some(pin) = bot.account.clone().filter(|a| !a.is_empty()) else { continue };
            let Some(a) = accounts.iter().find(|a| a.kind == "api" && (a.id == pin || a.name == pin)) else {
                continue;
            };
            bot.source = Some(if crate::localmodels::is_local(&a.provider) {
                a.provider.clone()
            } else {
                a.id.clone()
            });
            if bot.model.as_deref().unwrap_or("").is_empty() && !a.model.is_empty() {
                bot.model = Some(a.model.clone());
            }
            bot.account = None;
            match self.db.save_bot(&bot) {
                Ok(()) => moved += 1,
                Err(e) => tracing::warn!("{} not moved to its model source: {}", bot.name, e.message),
            }
        }
        Ok(moved)
    }

    // ---- models ----

    /// What an agent can run, grouped by where it runs. `None`: the agent is not installed.
    pub async fn model_groups(&self, harness: &str) -> Option<Vec<ModelGroup>> {
        let in_use = self.signin_in_use(harness);
        let own = self.model_choices(harness, Some(in_use.as_str()).filter(|i| !i.is_empty()), None).await?;
        let mut groups = vec![ModelGroup {
            source: String::new(),
            kind: "signin".into(),
            label: signin_label(harness).into(),
            models: own,
        }];
        for s in self.local_servers().await.into_iter().filter(|s| s.running && !s.models.is_empty()) {
            let models = self.model_choices(harness, None, Some(&s.kind)).await.unwrap_or_default();
            groups.push(ModelGroup {
                source: s.kind.clone(),
                kind: "local".into(),
                label: format!("On this computer · {}", s.name),
                models,
            });
        }
        let accounts = self.db.accounts().unwrap_or_default();
        let sources: Vec<&Account> = accounts
            .iter()
            .filter(|a| a.kind == "api" && !crate::localmodels::is_local(&a.provider))
            .filter(|a| fits(harness, &a.provider) || a.harness == harness)
            .collect();
        for a in &sources {
            let mut label = source_label(a);
            if sources.iter().filter(|b| source_label(b) == label).count() > 1 && label != a.name {
                label = format!("{label} · {}", a.name);
            }
            let models = self.model_choices(harness, Some(&a.id), None).await.unwrap_or_default();
            groups.push(ModelGroup {
                source: a.id.clone(),
                kind: if a.provider == "openrouter" { "openrouter".into() } else { "key".into() },
                label,
                models,
            });
        }
        Some(groups)
    }

    /// Places models run from other than a sign-in, for Settings.
    pub async fn model_sources(&self) -> RpcResult<Vec<ModelSource>> {
        let bots = self.db.bots()?;
        let on = |id: &str| -> Vec<String> {
            bots.iter().filter(|b| b.source.as_deref() == Some(id)).map(|b| b.name.clone()).collect()
        };
        let mut out = vec![];
        for s in self.local_servers().await {
            let detail = if s.running {
                format!(
                    "Running · {} {}",
                    s.models.len(),
                    if s.models.len() == 1 { "model" } else { "models" }
                )
            } else if s.installed {
                "Installed, not running".into()
            } else {
                "Not installed".into()
            };
            out.push(ModelSource {
                bots: on(&s.kind),
                id: s.kind.clone(),
                kind: "local".into(),
                name: s.name.clone(),
                provider: s.kind.clone(),
                detail,
                ready: s.running,
            });
        }
        let vault = self.vault_list().unwrap_or_default();
        for a in self
            .db
            .accounts()?
            .into_iter()
            .filter(|a| a.kind == "api" && !crate::localmodels::is_local(&a.provider))
        {
            let key = vault.iter().find(|v| v.id == a.vault_key).map(|v| v.name.clone());
            out.push(ModelSource {
                bots: on(&a.id),
                id: a.id.clone(),
                kind: if a.provider == "openrouter" { "openrouter".into() } else { "key".into() },
                name: source_label(&a),
                provider: a.provider.clone(),
                detail: match &key {
                    Some(k) if a.provider == "compatible" => {
                        format!("{} · key: {k}", crate::usage::api_base(&a))
                    }
                    Some(k) => format!("key: {k}"),
                    None => "Its key is missing from the vault".into(),
                },
                ready: key.is_some(),
            });
        }
        Ok(out)
    }

    /// Add an API key as a model source every agent that fits can use.
    pub fn add_key_source(
        &self,
        provider: &str,
        vault_key: &str,
        base_url: &str,
        name: &str,
    ) -> RpcResult<Account> {
        if !matches!(provider, "anthropic" | "openai" | "compatible") {
            return Err(RpcErr::invalid("an API key is for anthropic, openai or compatible"));
        }
        let name = if name.trim().is_empty() {
            match provider {
                "anthropic" => "Anthropic API key",
                "openai" => "OpenAI API key",
                _ => "OpenAI-compatible API",
            }
            .to_string()
        } else {
            name.trim().to_string()
        };
        let taken = self.db.accounts()?.into_iter().any(|a| a.name.eq_ignore_ascii_case(&name));
        let name = if taken { format!("{name} {}", &new_id("k")[2..6]) } else { name };
        self.add_account(Account {
            id: String::new(),
            name,
            harness: String::new(),
            config_dir: String::new(),
            fallback_order: 0,
            kind: "api".into(),
            provider: provider.into(),
            base_url: base_url.trim().into(),
            vault_key: vault_key.into(),
            model: String::new(),
            email: String::new(),
            plan: String::new(),
        })
    }

    /// Remove a model source. Bots on it go back to their agent's sign-in.
    pub fn remove_source(&self, id: &str) -> RpcResult<()> {
        let a = self.account(id)?;
        if a.kind != "api" {
            return Err(RpcErr::invalid("that is a sign-in, not a model source"));
        }
        for mut bot in self.db.bots()? {
            if bot.source.as_deref() == Some(a.id.as_str()) {
                bot.source = None;
                bot.model = None;
                self.db.save_bot(&bot)?;
            }
        }
        self.db.remove_account(&a.id)?;
        self.hub.changed("accounts");
        self.hub.changed("bots");
        Ok(())
    }

    // ---- status ----

    /// Every agent: installed, version, update, sign-ins, and the next step.
    pub async fn agent_list(&self) -> RpcResult<Vec<AgentStatus>> {
        let harnesses = self.agent_harnesses();
        let all = futures_util::future::join_all(harnesses.iter().map(|h| self.agent_status(h))).await;
        let all: Vec<AgentStatus> = all.into_iter().collect::<RpcResult<_>>()?;
        *lock(&self.agents.ready) =
            all.iter().filter(|a| a.state == "ready").map(|a| a.harness.clone()).collect();
        Ok(all)
    }

    pub async fn agent_status(&self, harness: &str) -> RpcResult<AgentStatus> {
        let (name, min) = match AGENTS.iter().find(|a| a.0 == harness) {
            Some(a) => (a.1.to_string(), a.3.to_string()),
            None => (agent_name(harness).to_string(), String::new()),
        };
        let can_sign_in = matches!(harness, "claude" | "codex" | "antigravity" | "fake");
        let probe = if self.config.demo {
            Probe { installed: true, version: String::new() }
        } else {
            self.probe(harness).await
        };
        let latest =
            if probe.installed && !self.config.demo { self.latest(harness).await } else { String::new() };
        let update = !latest.is_empty() && !probe.version.is_empty() && older(&probe.version, &latest);
        let old = !min.is_empty() && !probe.version.is_empty() && older(&probe.version, &min);
        let in_use = self.signin_in_use(harness);
        let bots = self.db.bots()?;
        let limits = self.account_limits().unwrap_or_default();
        let limit_of = |name: &str| {
            limits.iter().find(|l| l.harness == harness && l.account == name).cloned().filter(|l| l.limited)
        };
        let pinned = |id: &str, name: &str| -> Vec<String> {
            bots.iter()
                .filter(|b| {
                    b.harness == harness
                        && b.account.as_deref().is_some_and(|p| !p.is_empty() && (p == id || p == name))
                })
                .map(|b| b.name.clone())
                .collect()
        };
        let mut signins = vec![];
        let mut ready = true;
        if can_sign_in && probe.installed && !self.config.demo {
            let (ok, who) = self.signed_in(harness, None).await;
            if in_use.is_empty() {
                ready = ok;
            }
            signins.push(AgentSignIn {
                id: String::new(),
                name: "System default".into(),
                email: who.email,
                plan: who.plan,
                in_use: in_use.is_empty(),
                pinned: vec![],
                limit: limit_of(""),
            });
            for a in self.db.accounts()?.into_iter().filter(|a| a.kind != "api" && a.harness == harness) {
                let dir = (!a.config_dir.is_empty()).then(|| PathBuf::from(&a.config_dir));
                let (ok, who) = self.signed_in(harness, dir.as_deref()).await;
                if a.id == in_use {
                    ready = ok;
                }
                signins.push(AgentSignIn {
                    pinned: pinned(&a.id, &a.name),
                    limit: limit_of(&a.name),
                    in_use: a.id == in_use,
                    email: if !ok {
                        String::new()
                    } else if who.email.is_empty() {
                        a.email
                    } else {
                        who.email
                    },
                    plan: if who.plan.is_empty() { a.plan } else { who.plan },
                    id: a.id,
                    name: a.name,
                });
            }
        }
        if harness == "pi" && probe.installed && !self.config.demo {
            ready = self.harness_models("pi").await.is_some_and(|l| !l.is_empty());
        }
        let state = if !probe.installed {
            "missing"
        } else if old {
            "old"
        } else if !ready {
            "signin"
        } else {
            "ready"
        };
        let hint = match state {
            "missing" => format!("{name} is not installed on this computer."),
            "old" => format!("Bosun needs {name} {min} or newer."),
            "signin" if harness == "pi" => {
                "Pi has nothing to run yet. Run pi in a terminal and type /login, or add an API key below."
                    .into()
            }
            "signin" if harness == "antigravity" => {
                "Antigravity is not signed in. Sign in with your Google account (free, AI Pro or AI Ultra)."
                    .into()
            }
            "signin" => format!("{name} is not signed in."),
            _ => String::new(),
        };
        Ok(AgentStatus {
            harness: harness.into(),
            name,
            state: state.into(),
            version: probe.version,
            latest,
            update,
            min_version: min,
            can_install: AGENTS.iter().any(|a| a.0 == harness) && !self.config.demo,
            can_sign_in,
            signins,
            job: lock(&self.agents.jobs).get(harness).cloned(),
            hint,
        })
    }

    /// Look at the agents once, so a new bot gets one that is ready.
    pub fn spawn_agent_check(self: &Arc<Self>) {
        let d = self.clone();
        tokio::spawn(async move {
            let _ = d.agent_list().await;
        });
    }

    // ---- install and update ----

    /// The agent's own installer, as a shell command. Never with sudo.
    fn install_command(&self, harness: &str, action: &str) -> RpcResult<String> {
        let package = AGENTS
            .iter()
            .find(|a| a.0 == harness)
            .map(|a| a.2)
            .ok_or_else(|| RpcErr::invalid(format!("Bosun cannot install {}", agent_name(harness))))?;
        let npm = find_program(Path::new("npm"));
        let brew = find_program(Path::new("brew"));
        Ok(match (harness, action) {
            ("claude", "install") => "curl -fsSL https://claude.ai/install.sh | bash".into(),
            ("claude", _) => format!("{:?} update", self.agent_bin("claude")),
            // Google's installer: a checked binary in ~/.local/bin, no sudo.
            ("antigravity", "install") => {
                "curl -fsSL https://antigravity.google/cli/install.sh | bash".into()
            }
            ("antigravity", _) => format!("{:?} update", self.agent_bin("antigravity")),
            ("codex", _) if npm.is_none() && brew.is_some() => {
                format!(
                    "{:?} {} codex",
                    brew.unwrap_or_default(),
                    if action == "install" { "install" } else { "upgrade" }
                )
            }
            _ => match npm {
                Some(npm) => format!("{npm:?} install -g {package}@latest"),
                None => {
                    return Err(RpcErr::refused(format!(
                        "{} installs with npm, which is not on this computer. Install Node.js first.",
                        agent_name(harness)
                    )));
                }
            },
        })
    }

    /// Install or update an agent in the background. Its output goes to a log; the card shows
    /// the last lines.
    pub fn agent_job(self: &Arc<Self>, harness: &str, action: &str) -> RpcResult<AgentJob> {
        if self.config.demo {
            return Err(RpcErr::refused("nothing is installed from a demo"));
        }
        if !matches!(action, "install" | "update") {
            return Err(RpcErr::invalid("install or update"));
        }
        if !AGENTS.iter().any(|a| a.0 == harness) {
            return Err(RpcErr::invalid(format!("Bosun cannot install {}", agent_name(harness))));
        }
        if let Some(j) = lock(&self.agents.jobs).get(harness).filter(|j| j.state == "running") {
            return Ok(j.clone());
        }
        let mut cmd = match &self.config.agent_installer {
            // A trial installs nothing: the stand-in is put where Claude Code is looked for.
            _ if self.config.trial.is_some() => {
                let Some(trial) = self.config.trial.as_ref().filter(|_| harness == "claude") else {
                    return Err(RpcErr::refused(
                        "Only Claude Code can be tried here. Nothing is installed in a trial.",
                    ));
                };
                let mut c = tokio::process::Command::new("/bin/sh");
                c.args(["-c", r#"echo "Getting Claude Code (a stand-in: this is a trial)…"; sleep 2; mkdir -p "$(dirname "$2")" && cp "$1" "$2" && echo "added 1 package""#, "sh"])
                    .arg(&trial.agent)
                    .arg(&self.config.claude_bin);
                c
            }
            Some(prog) => {
                let mut c = tokio::process::Command::new(prog);
                c.args([action, harness]);
                c
            }
            None => {
                let line = self.install_command(harness, action)?;
                let mut c = tokio::process::Command::new("/bin/sh");
                c.args(["-c", &line]);
                c
            }
        };
        let log_path = self.config.logs_dir().join(format!("agent-{harness}.log"));
        cmd.current_dir(home().unwrap_or_else(std::env::temp_dir))
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .env("CI", "1")
            .env_remove("SUDO_ASKPASS");
        let mut child =
            cmd.spawn().map_err(|e| RpcErr::refused(format!("could not start the installer: {e}")))?;
        let job = AgentJob {
            action: action.into(),
            state: "running".into(),
            log: String::new(),
            error: String::new(),
            started_at: self.now(),
        };
        lock(&self.agents.jobs).insert(harness.to_string(), job.clone());
        self.hub.changed("agents");
        let tail = Arc::new(Mutex::new(Vec::<String>::new()));
        let watch = |out: Option<Box<dyn AsyncRead + Unpin + Send>>| {
            let (tail, d, h, path) = (tail.clone(), self.clone(), harness.to_string(), log_path.clone());
            tokio::spawn(async move {
                let Some(out) = out else { return };
                let mut lines = BufReader::new(out).lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    use std::io::Write;
                    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
                        let _ = writeln!(f, "{line}");
                    }
                    let line: String = line.trim().chars().take(200).collect();
                    if line.is_empty() {
                        continue;
                    }
                    let text = {
                        let mut t = lock(&tail);
                        t.push(line);
                        let n = t.len();
                        if n > 6 {
                            t.drain(..n - 6);
                        }
                        t.join("\n")
                    };
                    if let Some(j) = lock(&d.agents.jobs).get_mut(&h) {
                        j.log = text;
                    }
                    d.hub.changed("agents");
                }
            })
        };
        let a = watch(child.stdout.take().map(|o| Box::new(o) as Box<dyn AsyncRead + Unpin + Send>));
        let b = watch(child.stderr.take().map(|o| Box::new(o) as Box<dyn AsyncRead + Unpin + Send>));
        let (d, h) = (self.clone(), harness.to_string());
        tokio::spawn(async move {
            let status = tokio::select! {
                s = child.wait() => s.ok(),
                _ = tokio::time::sleep(Duration::from_secs(15 * 60)) => {
                    let _ = child.kill().await;
                    None
                }
            };
            let _ = tokio::join!(a, b);
            let ok = status.is_some_and(|s| s.success());
            if let Some(j) = lock(&d.agents.jobs).get_mut(&h) {
                j.state = if ok { "done".into() } else { "failed".into() };
                if !ok {
                    j.error = j.log.lines().last().unwrap_or("the installer stopped").to_string();
                }
            }
            lock(&d.agents.latest).remove(&h);
            d.agents_changed();
        });
        Ok(job)
    }

    // ---- waiting for a limit or a sign-in ----

    /// The sign-in a turn ran on hit its usage limit: a card says so, the bot shows "waiting
    /// for the limit", and the turn goes again when it resets, or sooner when the owner says.
    pub async fn wait_for_limit(
        &self,
        ctx: &TurnCtx,
        bot: &Bot,
        route: &Route,
        resets_at: Option<i64>,
    ) -> After {
        let now = self.now();
        let resets_at = resets_at.filter(|t| *t > now);
        let payload = json!({ "harness": bot.harness, "signin": route.name, "resets_at": resets_at });
        let card = self.post_card(ctx, "limit", payload, |id, _| Block::Limit {
            card_id: id.into(),
            harness: bot.harness.clone(),
            signin: route.name.clone(),
            resets_at,
            answer: None,
        });
        let Ok(card_id) = card else { return After::Stop("Hit the usage limit.".into()) };
        lock(&self.agents.limited).insert(bot.id.clone(), resets_at);
        self.hub.changed("bots");
        // A few seconds past the reset, so the agent's own clock agrees.
        let wake = resets_at.map(|t| t + 5_000).unwrap_or(now + LIMIT_RETRY_MS);
        let answer = self.wait_card_as(&card_id, Some(wake), "resumed").await;
        lock(&self.agents.limited).remove(&bot.id);
        // The daemon is stopping, which ends the wait early: going again now would start the
        // agent over and over until the process is gone. The message says what the next start
        // would say.
        if self.shutdown.is_cancelled() {
            return After::Stop(crate::db::limit_interrupted(resets_at));
        }
        self.set_going(&bot.id, BotStatus::Thinking);
        self.hub.changed("bots");
        match answer.as_str() {
            "stop" | "gone" => After::Stop("Stopped while waiting for the usage limit.".into()),
            _ => After::Again,
        }
    }

    /// The sign-in a turn ran on is signed out: a card offers "Sign in again" instead of a
    /// failed turn. The turn goes again once the owner signed in.
    pub async fn wait_for_signin(self: &Arc<Self>, ctx: &TurnCtx, bot: &Bot, route: &Route) -> After {
        let signin_id =
            route.account.as_ref().filter(|a| a.kind != "api").map(|a| a.id.clone()).unwrap_or_default();
        let payload = json!({ "harness": bot.harness, "signin_id": signin_id });
        let card = self.post_card(ctx, "signin", payload, |id, _| Block::SignIn {
            card_id: id.into(),
            harness: bot.harness.clone(),
            signin_id: signin_id.clone(),
            name: route.name.clone(),
            answer: None,
            url: String::new(),
            user_code: String::new(),
            paste: false,
            days_left: None,
        });
        let Ok(card_id) = card else {
            return After::Stop(format!("{} is not signed in.", agent_name(&bot.harness)));
        };
        self.agents_changed();
        let answer = self.wait_card_as(&card_id, Some(self.now() + SIGNIN_WAIT_MS), "expired").await;
        self.set_going(&bot.id, BotStatus::Thinking);
        match answer.as_str() {
            "signed_in" => After::Again,
            "failed" => {
                After::Stop(format!("Signing in to {} again did not work.", agent_name(&bot.harness)))
            }
            _ => After::Stop(format!("{} is not signed in.", agent_name(&bot.harness))),
        }
    }

    /// "Sign in again" on a card: run the agent's login for the sign-in the turn ran on. The card
    /// shows it started; the waiting turn hears how it ended.
    pub fn signin_card_start(self: &Arc<Self>, card: &crate::db::Card) -> RpcResult<bosun_proto::SignIn> {
        let harness = card.payload["harness"].as_str().unwrap_or("").to_string();
        let id = card.payload["signin_id"].as_str().unwrap_or("").to_string();
        let job = self.signin_again(&harness, &id)?;
        let (d, card_id, job_id) = (self.clone(), card.id.clone(), job.id.clone());
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_millis(200)).await;
                let Ok(s) = d.signin_get(&job_id) else { break };
                if s.state == "waiting" {
                    continue;
                }
                let heard = if s.state == "done" { "signed_in" } else { "failed" };
                if let Ok(c) = d.db.card(&card_id) {
                    let _ = d.set_card_block(&c, heard);
                }
                if let Some(tx) = lock(&d.turns.waiters).remove(&card_id) {
                    let _ = tx.send(heard.to_string());
                }
                d.agents_changed();
                break;
            }
        });
        Ok(job)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_are_read_and_compared() {
        assert_eq!(parse_version("2.1.3 (Claude Code)"), "2.1.3");
        assert_eq!(parse_version("codex-cli 0.46.0"), "0.46.0");
        assert_eq!(parse_version("pi v0.12.1\n"), "0.12.1");
        assert_eq!(parse_version("nothing here"), "");
        assert!(
            older("1.9.9", "2.0.0")
                && older("2.0", "2.0.1")
                && !older("2.0.0", "2.0.0")
                && !older("10.0.0", "9.9.9")
        );
    }

    #[test]
    fn agents_take_the_providers_they_speak() {
        assert!(fits("claude", "anthropic") && fits("claude", "ollama") && fits("codex", "openai"));
        assert!(!fits("claude", "openai") && !fits("codex", "anthropic") && fits("pi", "openai"));
    }
}
