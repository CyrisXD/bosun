//! Usage and cost: what every model call used, what it cost where that is knowable, and budgets.
//!
//! A cost always carries its source: "reported" (the provider or the CLI gave it), "estimated"
//! (tokens times the price table), "included" (a subscription covers it; the number is what the
//! API would have charged), "local" (a model on this machine: nothing), "reported_by_bot" or
//! "unknown". Budgets count money that is charged,
//! so everything but "included".

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use bosun_proto::*;
use chrono::{Datelike, TimeZone};
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::db::new_id;
use crate::error::{RpcErr, RpcResult};
use crate::turns::TurnCtx;
use crate::{Daemon, lock};

/// The price table that ships with the daemon.
pub const BUNDLED_PRICES: &str = include_str!("../prices.json");
/// OpenRouter's public models list, where newer prices come from.
pub const PRICE_URL: &str = "https://openrouter.ai/api/v1/models";
/// An OpenRouter key's balance is asked for at most this often.
pub const BALANCE_TTL_MS: i64 = 10 * 60 * 1000;
const PRICE_TTL_MS: i64 = 24 * 60 * 60 * 1000;
const DAY_MS: i64 = 24 * 60 * 60 * 1000;

/// USD per million tokens.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Price {
    pub input: f64,
    pub output: f64,
    #[serde(default)]
    pub cache_read: f64,
    #[serde(default)]
    pub cache_write: f64,
    /// It can think (OpenRouter lists `reasoning` among its parameters), when the list says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning: Option<bool>,
    /// Its context window, when the list says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context: Option<i64>,
    /// It takes pictures, when the list says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub images: Option<bool>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Prices {
    pub date: String,
    #[serde(default)]
    pub refreshed_at: Option<i64>,
    pub models: BTreeMap<String, Price>,
}

/// A model name without the things that differ between providers: the provider prefix, a date
/// suffix, a `[1m]` or `:variant` tail, and dots written as dashes.
pub fn model_key(model: &str) -> String {
    let m = model.trim().to_lowercase();
    let m = m.rsplit('/').next().unwrap_or("").trim_start_matches('~');
    let m = m.split(['[', ':']).next().unwrap_or("").replace('.', "-");
    let parts: Vec<&str> = m.split('-').collect();
    let digits = |s: &str, n: usize| s.len() == n && s.chars().all(|c| c.is_ascii_digit());
    let cut = match parts.as_slice() {
        [.., y, mo, d] if digits(y, 4) && digits(mo, 2) && digits(d, 2) => 3,
        [.., date] if digits(date, 8) => 1,
        _ => 0,
    };
    parts[..parts.len() - cut].join("-")
}

impl Prices {
    pub fn parse(text: &str) -> Option<Self> {
        serde_json::from_str(text).ok()
    }

    pub fn bundled() -> Self {
        Self::parse(BUNDLED_PRICES).unwrap_or_default()
    }

    pub fn find(&self, model: &str) -> Option<Price> {
        if let Some(p) = self.models.get(model) {
            return Some(*p);
        }
        let key = model_key(model);
        (!key.is_empty())
            .then(|| self.models.iter().find(|(name, _)| model_key(name) == key).map(|(_, p)| *p))
            .flatten()
    }

    /// What these tokens cost at list price, if the model is in the table. A cache price the
    /// table does not have counts as the input price.
    pub fn cost(&self, model: &str, u: &Usage) -> Option<f64> {
        let p = self.find(model)?;
        let or_input = |x: f64| if x > 0.0 { x } else { p.input };
        Some(
            (u.input_tokens as f64 * p.input
                + u.output_tokens as f64 * p.output
                + u.cache_read_tokens as f64 * or_input(p.cache_read)
                + u.cache_write_tokens as f64 * or_input(p.cache_write))
                / 1e6,
        )
    }

    /// Read OpenRouter's models list: prices there are strings in USD per token.
    pub fn from_openrouter(list: &Value, date: &str) -> Self {
        let per_million = |v: &Value| {
            v.as_str().and_then(|s| s.parse::<f64>().ok()).or_else(|| v.as_f64()).unwrap_or(0.0).max(0.0)
                * 1e6
        };
        let mut models = BTreeMap::new();
        for m in list["data"].as_array().into_iter().flatten() {
            let (Some(id), pricing) = (m["id"].as_str(), &m["pricing"]) else { continue };
            if !pricing.is_object() {
                continue;
            }
            models.insert(
                id.to_string(),
                Price {
                    input: per_million(&pricing["prompt"]),
                    output: per_million(&pricing["completion"]),
                    cache_read: per_million(&pricing["input_cache_read"]),
                    cache_write: per_million(&pricing["input_cache_write"]),
                    reasoning: m["supported_parameters"]
                        .as_array()
                        .map(|a| a.iter().any(|p| p.as_str() == Some("reasoning"))),
                    context: m["context_length"].as_i64().filter(|n| *n > 0),
                    images: m["architecture"]["input_modalities"]
                        .as_array()
                        .map(|a| a.iter().any(|p| p.as_str() == Some("image"))),
                },
            );
        }
        Self { date: date.to_string(), refreshed_at: None, models }
    }

    /// Take every price of a newer table; keep the ones it does not have.
    pub fn merge(&mut self, newer: Prices) {
        self.date = newer.date;
        self.refreshed_at = newer.refreshed_at;
        self.models.extend(newer.models);
    }
}

/// Who a model call belongs to.
#[derive(Debug, Clone, Default)]
pub struct Who {
    pub bot_id: String,
    pub chat_id: String,
    pub message_id: String,
    pub worker_id: String,
    pub run_id: String,
}

impl Who {
    pub fn turn(ctx: &TurnCtx) -> Self {
        Self {
            bot_id: ctx.bot_id.clone(),
            chat_id: ctx.chat_id.clone(),
            message_id: ctx.message_id.clone(),
            worker_id: String::new(),
            run_id: ctx.run_id.clone().unwrap_or_default(),
        }
    }
}

/// What the API proxy needs to know about a token it is shown.
#[derive(Debug, Clone)]
pub struct ProxyCtx {
    pub who: Who,
    pub account_id: String,
    pub harness: String,
}

pub struct UsageState {
    pub prices: Mutex<Prices>,
    /// Tokens the API proxy accepts.
    pub proxy: Mutex<HashMap<String, ProxyCtx>>,
    /// Turns the owner let run over budget, by message id.
    pub allowed: Mutex<HashSet<String>>,
    pub balances: Mutex<HashMap<String, KeyBalance>>,
    pub http: reqwest::Client,
}

impl UsageState {
    pub fn new(home: &Path) -> Self {
        let mut prices = Prices::bundled();
        // A refreshed table from an earlier run.
        if let Some(saved) =
            std::fs::read_to_string(home.join("prices.json")).ok().and_then(|t| Prices::parse(&t))
        {
            prices.merge(saved);
        }
        Self {
            prices: Mutex::new(prices),
            proxy: Mutex::default(),
            allowed: Mutex::default(),
            balances: Mutex::default(),
            http: reqwest::Client::new(),
        }
    }
}

/// A budget that is spent.
#[derive(Debug, Clone, PartialEq)]
pub struct Over {
    pub scope: String,
    pub scope_id: String,
    pub name: String,
    /// "daily" or "monthly".
    pub period: String,
    pub spent: f64,
    pub limit: f64,
}

impl Over {
    /// Twice the limit, or as many doublings as it takes to be above what is spent.
    pub fn raise_to(&self) -> f64 {
        let mut to = self.limit * 2.0;
        while to <= self.spent {
            to *= 2.0;
        }
        to
    }
}

fn empty_bucket(key: &str, name: &str) -> UsageBucket {
    UsageBucket {
        key: key.into(),
        name: name.into(),
        calls: 0,
        input_tokens: 0,
        output_tokens: 0,
        cache_tokens: 0,
        cost_usd: 0.0,
        included_usd: 0.0,
        unknown_calls: 0,
    }
}

fn add_to(b: &mut UsageBucket, r: &UsageRow) {
    b.calls += 1;
    b.input_tokens += r.input_tokens;
    b.output_tokens += r.output_tokens;
    b.cache_tokens += r.cache_read_tokens + r.cache_write_tokens;
    match (r.source.as_str(), r.cost_usd) {
        ("included", cost) => b.included_usd += cost.unwrap_or(0.0),
        (_, Some(cost)) => b.cost_usd += cost,
        (_, None) => b.unknown_calls += 1,
    }
}

fn row_of(r: &rusqlite::Row) -> rusqlite::Result<UsageRow> {
    Ok(UsageRow {
        id: r.get(0)?,
        at: r.get(1)?,
        bot_id: r.get(2)?,
        project_id: r.get(3)?,
        chat_id: r.get(4)?,
        message_id: r.get(5)?,
        worker_id: r.get(6)?,
        run_id: r.get(7)?,
        harness: r.get(8)?,
        provider: r.get(9)?,
        account: r.get(10)?,
        model: r.get(11)?,
        input_tokens: r.get(12)?,
        output_tokens: r.get(13)?,
        cache_read_tokens: r.get(14)?,
        cache_write_tokens: r.get(15)?,
        cost_usd: r.get(16)?,
        source: r.get(17)?,
        request_id: r.get(18)?,
        what: r.get(19)?,
        quantity: r.get(20)?,
        unit: r.get(21)?,
    })
}

const COLUMNS: &str = "id, at, bot_id, project_id, chat_id, message_id, worker_id, run_id, harness, provider, \
                       account, model, input_tokens, output_tokens, cache_read_tokens, cache_write_tokens, \
                       cost_usd, source, request_id, what, quantity, unit";

/// The provider's own address, without the `/v1` part.
pub fn default_base(provider: &str) -> &'static str {
    match provider {
        "anthropic" => "https://api.anthropic.com",
        "openai" => "https://api.openai.com",
        "openrouter" => "https://openrouter.ai/api",
        other => crate::localmodels::default_base(other),
    }
}

/// Where an API account's calls go: its own address or the provider's, without a trailing `/v1`.
pub fn api_base(a: &Account) -> String {
    let base = if a.base_url.trim().is_empty() { default_base(&a.provider) } else { a.base_url.trim() };
    let base = base.trim_end_matches('/');
    base.strip_suffix("/v1").unwrap_or(base).to_string()
}

/// Tokens and model of a Claude Code session log (`<config>/projects/<folder>/*.jsonl`), one
/// entry per model. Each reply is counted once, however many lines it was written in.
pub fn claude_log_usage(config_dir: &Path, cwd: &Path) -> Vec<Usage> {
    let slug: String =
        cwd.to_string_lossy().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    let Ok(files) = std::fs::read_dir(config_dir.join("projects").join(slug)) else { return vec![] };
    let mut replies: HashMap<String, (String, Value)> = HashMap::new();
    for file in files.flatten().filter(|f| f.path().extension().is_some_and(|e| e == "jsonl")) {
        let Ok(text) = std::fs::read_to_string(file.path()) else { continue };
        for (n, line) in text.lines().enumerate() {
            let Ok(v) = serde_json::from_str::<Value>(line) else { continue };
            let m = &v["message"];
            if v["type"] != "assistant" || !m["usage"].is_object() {
                continue;
            }
            let id = m["id"].as_str().map(str::to_string).unwrap_or_else(|| format!("{:?}:{n}", file.path()));
            replies.insert(id, (m["model"].as_str().unwrap_or("").to_string(), m["usage"].clone()));
        }
    }
    let mut by_model: BTreeMap<String, Usage> = BTreeMap::new();
    for (model, u) in replies.into_values() {
        let total = by_model.entry(model.clone()).or_insert(Usage { model: Some(model), ..Usage::default() });
        total.input_tokens += u["input_tokens"].as_i64().unwrap_or(0);
        total.output_tokens += u["output_tokens"].as_i64().unwrap_or(0);
        total.cache_read_tokens += u["cache_read_input_tokens"].as_i64().unwrap_or(0);
        total.cache_write_tokens += u["cache_creation_input_tokens"].as_i64().unwrap_or(0);
    }
    by_model.into_values().filter(|u| u.input_tokens + u.output_tokens > 0).collect()
}

/// Tokens of the Codex sessions that ran in `cwd`, by model, from the logs Codex keeps
/// (`sessions/YYYY/MM/DD/rollout-*.jsonl`): the first line names the session's folder, each
/// `turn_context` its model, each `token_count` the session's running total. Only days from
/// `since` (ms since 1970) on are looked at. Codex does not promise this format: a line that
/// does not fit is passed over.
pub fn codex_log_usage(codex_home: &Path, cwd: &Path, since: i64) -> Vec<Usage> {
    use std::io::BufRead;
    let same = |a: &Path, b: &Path| {
        a == b || std::fs::canonicalize(a).ok().is_some_and(|a| Some(a) == std::fs::canonicalize(b).ok())
    };
    // A day early: Codex names the folders by local time.
    let first_day = chrono::DateTime::from_timestamp_millis(since - 24 * 60 * 60 * 1000)
        .map(|t| t.format("%Y/%m/%d").to_string())
        .unwrap_or_default();
    let dirs = |d: &Path| -> Vec<PathBuf> {
        let mut all: Vec<PathBuf> = std::fs::read_dir(d)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_dir())
            .collect();
        all.sort();
        all
    };
    let name = |p: &Path| p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let mut by_model: BTreeMap<String, Usage> = BTreeMap::new();
    for year in dirs(&codex_home.join("sessions")) {
        for month in dirs(&year) {
            for day in dirs(&month) {
                if format!("{}/{}/{}", name(&year), name(&month), name(&day)) < first_day {
                    continue;
                }
                for file in std::fs::read_dir(&day).into_iter().flatten().flatten() {
                    let path = file.path();
                    if !name(&path).starts_with("rollout-") || path.extension().is_none_or(|e| e != "jsonl") {
                        continue;
                    }
                    let Ok(f) = std::fs::File::open(&path) else { continue };
                    let mut lines = std::io::BufReader::new(f).lines().map_while(Result::ok);
                    let meta: Value =
                        lines.next().and_then(|l| serde_json::from_str(&l).ok()).unwrap_or(Value::Null);
                    let ran_here = meta["type"] == "session_meta"
                        && meta["payload"]["cwd"].as_str().is_some_and(|c| same(Path::new(c), cwd));
                    if !ran_here {
                        continue;
                    }
                    let (mut model, mut before) = (String::new(), [0i64; 4]);
                    for line in lines {
                        let Ok(v) = serde_json::from_str::<Value>(&line) else { continue };
                        let p = &v["payload"];
                        if v["type"] == "turn_context" {
                            if let Some(m) = p["model"].as_str() {
                                model = m.to_string();
                            }
                            continue;
                        }
                        let total = &p["info"]["total_token_usage"];
                        if v["type"] != "event_msg" || p["type"] != "token_count" || !total.is_object() {
                            continue;
                        }
                        let n = |k: &str| total[k].as_i64().unwrap_or(0);
                        // Codex counts cached tokens inside the input tokens; they are kept apart.
                        let (read, write) = (n("cached_input_tokens"), n("cache_write_input_tokens"));
                        let now =
                            [(n("input_tokens") - read - write).max(0), n("output_tokens"), read, write];
                        let u = by_model.entry(model.clone()).or_insert(Usage {
                            model: Some(model.clone()).filter(|m| !m.is_empty()),
                            ..Usage::default()
                        });
                        // The total only grows; what it grew by belongs to the model of this turn.
                        u.input_tokens += (now[0] - before[0]).max(0);
                        u.output_tokens += (now[1] - before[1]).max(0);
                        u.cache_read_tokens += (now[2] - before[2]).max(0);
                        u.cache_write_tokens += (now[3] - before[3]).max(0);
                        before = now;
                    }
                }
            }
        }
    }
    by_model.into_values().filter(|u| u.input_tokens + u.output_tokens > 0).collect()
}

#[derive(Deserialize)]
pub struct RangeP {
    #[serde(default)]
    pub from: Option<i64>,
    #[serde(default)]
    pub to: Option<i64>,
    #[serde(default)]
    pub limit: Option<i64>,
    /// Only this account's use, by name; empty = the agents' own default sign-in. Left out: all.
    #[serde(default)]
    pub account: Option<String>,
}

#[derive(Deserialize)]
pub struct ByP {
    /// "message", "worker" or "run".
    pub key: String,
    #[serde(default)]
    pub chat_id: Option<String>,
}

#[derive(Deserialize)]
pub struct BudgetP {
    pub scope: String,
    pub scope_id: String,
    #[serde(default)]
    pub daily_usd: Option<f64>,
    #[serde(default)]
    pub monthly_usd: Option<f64>,
}

impl Daemon {
    fn timezone(&self) -> chrono_tz::Tz {
        crate::routines::host_timezone().parse().unwrap_or(chrono_tz::UTC)
    }

    /// Start of the local day and of the local month that `at` is in.
    pub fn day_and_month_start(&self, at: i64) -> (i64, i64) {
        let tz = self.timezone();
        let local =
            tz.timestamp_millis_opt(at).single().unwrap_or_else(|| tz.timestamp_millis_opt(0).unwrap());
        let date = local.date_naive();
        let start = |d: chrono::NaiveDate| {
            tz.from_local_datetime(&d.and_hms_opt(0, 0, 0).unwrap_or_default())
                .earliest()
                .map(|t| t.timestamp_millis())
                .unwrap_or(at)
        };
        (start(date), start(date.with_day(1).unwrap_or(date)))
    }

    fn day_key(&self, at: i64) -> String {
        self.timezone()
            .timestamp_millis_opt(at)
            .single()
            .map(|t| t.format("%Y-%m-%d").to_string())
            .unwrap_or_default()
    }

    /// A subscription pays for a login account's calls; an API account's are charged.
    /// Returns the cost to store and its source.
    pub fn price_usage(&self, model: &str, u: &Usage, subscription: bool) -> (Option<f64>, &'static str) {
        let estimate = || lock(&self.usage.prices).cost(model, u);
        match (subscription, u.cost_usd) {
            (true, cost) => (cost.or_else(estimate), "included"),
            (false, Some(cost)) => (Some(cost), "reported"),
            (false, None) => match estimate() {
                Some(cost) => (Some(cost), "estimated"),
                None => (None, "unknown"),
            },
        }
    }

    /// Store one usage row. The id, the time and the bot's project are filled in here.
    pub fn record_usage(&self, mut row: UsageRow) -> RpcResult<UsageRow> {
        row.id = new_id("use");
        if row.at == 0 {
            row.at = self.now();
        }
        if row.project_id.is_empty() && !row.bot_id.is_empty() {
            row.project_id = self.db.bot(&row.bot_id).ok().and_then(|b| b.project_id).unwrap_or_default();
        }
        self.db.with(|c| {
            c.execute(
                &format!("INSERT INTO usage ({COLUMNS}) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21, ?22)"),
                params![
                    row.id, row.at, row.bot_id, row.project_id, row.chat_id, row.message_id, row.worker_id,
                    row.run_id, row.harness, row.provider, row.account, row.model, row.input_tokens,
                    row.output_tokens, row.cache_read_tokens, row.cache_write_tokens, row.cost_usd, row.source,
                    row.request_id, row.what, row.quantity, row.unit
                ],
            )
        })?;
        self.hub.changed("usage");
        Ok(row)
    }

    /// A row for model tokens, priced and attributed.
    #[allow(clippy::too_many_arguments)]
    pub fn record_tokens(
        &self,
        who: &Who,
        harness: &str,
        provider: &str,
        account: &str,
        u: &Usage,
        subscription: bool,
        request_id: &str,
    ) -> RpcResult<UsageRow> {
        let model = u.model.clone().unwrap_or_default();
        // A model on this machine costs nothing.
        let (cost_usd, source) = if crate::localmodels::is_local(provider) {
            (Some(0.0), "local")
        } else {
            self.price_usage(&model, u, subscription)
        };
        self.record_usage(UsageRow {
            id: String::new(),
            at: 0,
            bot_id: who.bot_id.clone(),
            project_id: String::new(),
            chat_id: who.chat_id.clone(),
            message_id: who.message_id.clone(),
            worker_id: who.worker_id.clone(),
            run_id: who.run_id.clone(),
            harness: harness.into(),
            provider: provider.into(),
            account: account.into(),
            model,
            input_tokens: u.input_tokens,
            output_tokens: u.output_tokens,
            cache_read_tokens: u.cache_read_tokens,
            cache_write_tokens: u.cache_write_tokens,
            cost_usd,
            source: source.into(),
            request_id: request_id.into(),
            what: String::new(),
            quantity: None,
            unit: String::new(),
        })
    }

    /// The `usage_record` tool: a bot tells us about something it used outside the model calls.
    pub fn usage_record_tool(&self, ctx: &TurnCtx, args: &Value) -> Result<String, String> {
        let text = |k: &str| args[k].as_str().unwrap_or("").trim().to_string();
        let (provider, what) = (text("provider"), text("what"));
        if provider.is_empty() || what.is_empty() {
            return Err("say which provider and what was used".into());
        }
        let cost = args["cost_usd"].as_f64();
        if cost.is_some_and(|c| !(0.0..=100_000.0).contains(&c)) {
            return Err("cost_usd must be a positive amount in US dollars".into());
        }
        let who = Who::turn(ctx);
        let row = self
            .record_usage(UsageRow {
                id: String::new(),
                at: 0,
                bot_id: who.bot_id,
                project_id: String::new(),
                chat_id: who.chat_id,
                message_id: who.message_id,
                worker_id: String::new(),
                run_id: who.run_id,
                harness: String::new(),
                provider,
                account: String::new(),
                model: String::new(),
                input_tokens: 0,
                output_tokens: 0,
                cache_read_tokens: 0,
                cache_write_tokens: 0,
                cost_usd: cost,
                source: "reported_by_bot".into(),
                request_id: String::new(),
                what,
                quantity: args["quantity"].as_f64(),
                unit: text("unit"),
            })
            .map_err(|e| e.message)?;
        Ok(match row.cost_usd {
            Some(c) => format!("Recorded: {} from {}, ${c:.4}.", row.what, row.provider),
            None => format!("Recorded: {} from {} (no cost given).", row.what, row.provider),
        })
    }

    pub fn usage_rows(&self, from: i64, to: i64, limit: i64) -> RpcResult<Vec<UsageRow>> {
        self.db.with(|c| {
            c.prepare(&format!(
                "SELECT {COLUMNS} FROM usage WHERE at >= ?1 AND at < ?2 ORDER BY at DESC, id LIMIT ?3"
            ))?
            .query_map(params![from, to, limit], row_of)?
            .collect()
        })
    }

    fn range(&self, p: &RangeP) -> (i64, i64) {
        let now = self.now();
        (p.from.unwrap_or_else(|| self.day_and_month_start(now).1), p.to.unwrap_or(now + 1))
    }

    pub fn usage_list(&self, p: RangeP) -> RpcResult<Vec<UsageRow>> {
        let (from, to) = self.range(&p);
        let mut rows = self.usage_rows(from, to, p.limit.unwrap_or(50_000).clamp(1, 200_000))?;
        if let Some(account) = &p.account {
            rows.retain(|r| &r.account == account);
        }
        Ok(rows)
    }

    /// Totals for a time range: by day, bot, project, model and provider. Defaults to this month.
    pub fn usage_summary(self: &Arc<Self>, p: RangeP) -> RpcResult<UsageSummary> {
        self.maybe_refresh_prices();
        let (from, to) = self.range(&p);
        let mut rows = self.usage_rows(from, to, 1_000_000)?;
        if let Some(account) = &p.account {
            rows.retain(|r| &r.account == account);
        }
        let bots: HashMap<String, String> = self.db.bots()?.into_iter().map(|b| (b.id, b.name)).collect();
        let projects: HashMap<String, String> =
            self.db.projects()?.into_iter().map(|p| (p.id, p.name)).collect();
        let mut total = empty_bucket("", "Total");
        let mut days: BTreeMap<String, UsageBucket> = BTreeMap::new();
        // Every day of the range has a bar, used or not (a year at most).
        let mut day = from;
        while day < to && days.len() < 366 {
            let key = self.day_key(day);
            days.entry(key.clone()).or_insert_with(|| empty_bucket(&key, &key));
            day += DAY_MS;
        }
        let mut groups: [BTreeMap<String, UsageBucket>; 5] = Default::default();
        for r in &rows {
            add_to(&mut total, r);
            let key = self.day_key(r.at);
            add_to(days.entry(key.clone()).or_insert_with(|| empty_bucket(&key, &key)), r);
            let named = |id: &str, names: &HashMap<String, String>, none: &str, gone: &str| {
                if id.is_empty() {
                    none.to_string()
                } else {
                    names.get(id).cloned().unwrap_or_else(|| gone.to_string())
                }
            };
            let keys = [
                (r.bot_id.clone(), named(&r.bot_id, &bots, "No agent", "A removed agent")),
                (r.project_id.clone(), named(&r.project_id, &projects, "No project", "A removed project")),
                // Something a bot reported has no model: it is listed by what it was.
                match (r.model.is_empty(), r.what.is_empty()) {
                    (false, _) => (r.model.clone(), r.model.clone()),
                    (true, false) => (format!("what:{}", r.what), r.what.clone()),
                    (true, true) => (String::new(), "Model not named".to_string()),
                },
                (r.provider.clone(), r.provider.clone()),
                (
                    r.account.clone(),
                    if r.account.is_empty() { "Default sign-in".to_string() } else { r.account.clone() },
                ),
            ];
            for (group, (key, name)) in groups.iter_mut().zip(keys) {
                add_to(group.entry(key.clone()).or_insert_with(|| empty_bucket(&key, &name)), r);
            }
        }
        let sorted = |g: BTreeMap<String, UsageBucket>| {
            let mut v: Vec<UsageBucket> = g.into_values().collect();
            v.sort_by(|a, b| {
                (b.cost_usd + b.included_usd)
                    .partial_cmp(&(a.cost_usd + a.included_usd))
                    .unwrap_or(std::cmp::Ordering::Equal)
                    .then(a.name.cmp(&b.name))
            });
            v
        };
        let [g_bots, g_projects, g_models, g_providers, g_accounts] = groups;
        Ok(UsageSummary {
            from,
            to,
            total,
            days: days.into_values().collect(),
            bots: sorted(g_bots),
            projects: sorted(g_projects),
            models: sorted(g_models),
            providers: sorted(g_providers),
            accounts: sorted(g_accounts),
        })
    }

    /// Usage per message of a chat, per worker or per routine run.
    pub fn usage_by(&self, p: ByP) -> RpcResult<Vec<UsageTotal>> {
        let column = match p.key.as_str() {
            "message" => "message_id",
            "worker" => "worker_id",
            "run" => "run_id",
            other => return Err(RpcErr::invalid(format!("unknown key {other}: use message, worker or run"))),
        };
        let chat = p.chat_id.unwrap_or_default();
        self.db.with(|c| {
            c.prepare(&format!(
                "SELECT {column}, SUM(input_tokens), SUM(output_tokens), SUM(cache_read_tokens + cache_write_tokens), \
                 SUM(cost_usd), MIN(source), MAX(source), \
                 (SELECT t.tokens FROM turn_context t WHERE ?2 AND t.message_id = usage.{column}) FROM usage \
                 WHERE {column} != '' AND (?1 = '' OR chat_id = ?1) GROUP BY {column}"
            ))?
            .query_map(params![&chat, column == "message_id"], |r| {
                let (low, high): (String, String) = (r.get(5)?, r.get(6)?);
                Ok(UsageTotal {
                    id: r.get(0)?,
                    input_tokens: r.get(1)?,
                    output_tokens: r.get(2)?,
                    cache_tokens: r.get(3)?,
                    cost_usd: r.get(4)?,
                    source: if low == high { low } else { "mixed".into() },
                    context_tokens: r.get(7)?,
                })
            })?
            .collect()
        })
    }

    // ---- budgets ----

    /// Charged and subscription-covered spending of a bot or project since `from`.
    pub fn spend(&self, scope: &str, scope_id: &str, from: i64) -> RpcResult<(f64, f64)> {
        let column = if scope == "project" { "project_id" } else { "bot_id" };
        self.db.with(|c| {
            c.query_row(
                &format!(
                    "SELECT COALESCE(SUM(CASE WHEN source != 'included' THEN cost_usd END), 0.0), \
                     COALESCE(SUM(CASE WHEN source = 'included' THEN cost_usd END), 0.0) \
                     FROM usage WHERE {column} = ?1 AND at >= ?2"
                ),
                params![scope_id, from],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
        })
    }

    pub fn budget(&self, scope: &str, scope_id: &str) -> RpcResult<Budget> {
        let found = self.db.with(|c| {
            c.query_row(
                "SELECT daily_usd, monthly_usd FROM budgets WHERE scope = ?1 AND scope_id = ?2",
                [scope, scope_id],
                |r| Ok((r.get::<_, Option<f64>>(0)?, r.get::<_, Option<f64>>(1)?)),
            )
            .optional()
        })?;
        let (daily_usd, monthly_usd) = found.unwrap_or((None, None));
        Ok(Budget { scope: scope.into(), scope_id: scope_id.into(), daily_usd, monthly_usd })
    }

    /// Set a bot's or project's budget. A limit of nothing or zero means no limit.
    pub fn set_budget(&self, p: BudgetP) -> RpcResult<BudgetState> {
        match p.scope.as_str() {
            "bot" => drop(self.db.bot(&p.scope_id)?),
            "project" => drop(self.db.project(&p.scope_id)?),
            other => return Err(RpcErr::invalid(format!("unknown scope {other}: use bot or project"))),
        }
        let clean = |v: Option<f64>| match v {
            Some(x) if !x.is_finite() || x < 0.0 => Err(RpcErr::invalid("a budget is a positive amount")),
            Some(0.0) => Ok(None),
            other => Ok(other),
        };
        let (daily, monthly) = (clean(p.daily_usd)?, clean(p.monthly_usd)?);
        self.db.with(|c| {
            c.execute(
                "INSERT INTO budgets (scope, scope_id, daily_usd, monthly_usd) VALUES (?1, ?2, ?3, ?4) \
                 ON CONFLICT(scope, scope_id) DO UPDATE SET daily_usd = ?3, monthly_usd = ?4",
                params![p.scope, p.scope_id, daily, monthly],
            )
        })?;
        self.hub.changed("usage");
        self.budget_state(&p.scope, &p.scope_id)
    }

    pub fn budget_state(&self, scope: &str, scope_id: &str) -> RpcResult<BudgetState> {
        let budget = self.budget(scope, scope_id)?;
        let (day, month) = self.day_and_month_start(self.now());
        let (today_usd, today_included_usd) = self.spend(scope, scope_id, day)?;
        let (month_usd, month_included_usd) = self.spend(scope, scope_id, month)?;
        let share =
            |spent: f64, limit: Option<f64>| limit.filter(|l| *l > 0.0).map(|l| spent / l).unwrap_or(0.0);
        let (daily, monthly) = (share(today_usd, budget.daily_usd), share(month_usd, budget.monthly_usd));
        let (worst, period) = if daily >= monthly { (daily, "daily") } else { (monthly, "monthly") };
        let state = if worst >= 1.0 {
            "over"
        } else if worst >= 0.8 {
            "warn"
        } else {
            "ok"
        };
        Ok(BudgetState {
            budget,
            today_usd,
            month_usd,
            today_included_usd,
            month_included_usd,
            state: state.into(),
            period: if state == "ok" { String::new() } else { period.into() },
        })
    }

    pub fn bot_usage(&self, bot_id: &str) -> RpcResult<BotUsage> {
        let bot = self.db.bot(bot_id)?;
        let project = match &bot.project_id {
            Some(id) => Some(self.budget_state("project", id)?),
            None => None,
        };
        Ok(BotUsage { bot: self.budget_state("bot", &bot.id)?, project })
    }

    /// The bot's own budget or its project's, whichever is spent (the bot's first).
    pub fn over_budget(&self, bot: &Bot) -> Option<Over> {
        let mut scopes = vec![("bot", bot.id.clone(), bot.name.clone())];
        if let Some(p) = bot.project_id.as_ref().and_then(|id| self.db.project(id).ok()) {
            scopes.push(("project", p.id, p.name));
        }
        for (scope, id, name) in scopes {
            let Ok(s) = self.budget_state(scope, &id) else { continue };
            if s.state != "over" {
                continue;
            }
            let (spent, limit) = if s.period == "daily" {
                (s.today_usd, s.budget.daily_usd.unwrap_or(0.0))
            } else {
                (s.month_usd, s.budget.monthly_usd.unwrap_or(0.0))
            };
            return Some(Over { scope: scope.into(), scope_id: id, name, period: s.period, spent, limit });
        }
        None
    }

    /// Before a turn or a worker starts: if the bot or its project is over budget, hold it with
    /// a card until the owner allows this once, raises the budget, or stops it.
    pub async fn budget_gate(&self, ctx: &TurnCtx, bot: &Bot) -> Result<(), String> {
        if lock(&self.usage.allowed).contains(&ctx.message_id) {
            return Ok(());
        }
        let Some(over) = self.over_budget(bot) else { return Ok(()) };
        let when = if over.period == "daily" { "today" } else { "this month" };
        let raise_to = over.raise_to();
        let payload = json!({
            "scope": over.scope, "scope_id": over.scope_id, "period": over.period, "raise_to": raise_to,
            "intent": format!("go on although {} is over budget", over.name),
        });
        let mut expiry = None;
        let card_id = self
            .post_card(ctx, "budget", payload, |id, expires_at| {
                expiry = expires_at;
                Block::Budget {
                    card_id: id.into(),
                    scope: over.scope.clone(),
                    name: over.name.clone(),
                    period: when.into(),
                    spent_usd: over.spent,
                    limit_usd: over.limit,
                    raise_to_usd: raise_to,
                    decision: None,
                    expires_at,
                }
            })
            .map_err(|e| e.message)?;
        let answer = self.wait_card(&card_id, expiry).await;
        self.set_going(&bot.id, BotStatus::Thinking);
        match answer.as_str() {
            "once" => {
                lock(&self.usage.allowed).insert(ctx.message_id.clone());
                Ok(())
            }
            // The card's answer already raised the limit.
            "raise" => Ok(()),
            "expired" => Err(format!(
                "Over budget: {} has spent ${:.2} of ${:.2} {when}. Nobody answered, so this did not run.",
                over.name, over.spent, over.limit
            )),
            _ => Err(format!(
                "Over budget: {} has spent ${:.2} of ${:.2} {when}. Stopped.",
                over.name, over.spent, over.limit
            )),
        }
    }

    /// The owner chose "raise budget" on a card: set the limit that was hit to the card's amount.
    pub fn apply_budget_card(&self, payload: &Value) -> RpcResult<()> {
        let (scope, id) =
            (payload["scope"].as_str().unwrap_or(""), payload["scope_id"].as_str().unwrap_or(""));
        let to = payload["raise_to"].as_f64().ok_or_else(|| RpcErr::invalid("this card has no amount"))?;
        let b = self.budget(scope, id)?;
        let daily = payload["period"] == "daily";
        self.set_budget(BudgetP {
            scope: scope.into(),
            scope_id: id.into(),
            daily_usd: if daily { Some(to) } else { b.daily_usd },
            monthly_usd: if daily { b.monthly_usd } else { Some(to) },
        })?;
        Ok(())
    }

    // ---- API accounts ----

    pub fn account(&self, key: &str) -> RpcResult<Account> {
        self.db
            .accounts()?
            .into_iter()
            .find(|a| a.id == key || a.name == key)
            .ok_or_else(|| RpcErr::not_found("no such account"))
    }

    /// An API account's key, from the vault. Daemon-internal: it goes to the provider only.
    pub fn account_key(&self, a: &Account) -> RpcResult<String> {
        // A model server on this machine usually takes no key; it is sent something all the same.
        if crate::localmodels::is_local(&a.provider) && a.vault_key.is_empty() {
            return Ok("local".into());
        }
        let row = self.vault_find(&a.vault_key).map_err(RpcErr::invalid)?;
        // A key goes only to the site it was kept for, as the vault's own requests do.
        let base = crate::vault::origin_of(&api_base(a)).map_err(RpcErr::invalid)?;
        if base != row.entry.origin {
            return Err(RpcErr::invalid(format!(
                "the vault entry {} is for {}, not {base}: keep the key for the account's own site",
                row.entry.name, row.entry.origin
            )));
        }
        match self.vault_secret(&row)? {
            crate::vault::Secret::ApiKey { value, .. } => Ok(value),
            _ => Err(RpcErr::invalid(format!("the vault entry {} is not an API key", row.entry.name))),
        }
    }

    /// Check and store a new account. API accounts need a provider that fits the harness and a
    /// key that is already in the vault.
    pub fn add_account(&self, mut a: Account) -> RpcResult<Account> {
        a.id = new_id("acct");
        a.name = a.name.trim().to_string();
        if a.name.is_empty() {
            return Err(RpcErr::invalid("an account needs a name"));
        }
        if a.kind.is_empty() {
            a.kind = "login".into();
        }
        match a.kind.as_str() {
            "login" => {
                (a.provider, a.base_url, a.vault_key, a.model) = Default::default();
                // Those folders are Bosun's own: it signs them out and deletes them.
                if !a.config_dir.is_empty() && self.in_signin_root(&a.config_dir) {
                    return Err(RpcErr::invalid(
                        "that folder is one Bosun keeps for accounts it signed in. Use Sign in instead.",
                    ));
                }
            }
            "api" => {
                let local = crate::localmodels::is_local(&a.provider);
                // No agent: a model source for every agent it fits.
                let fits = local
                    || a.harness.is_empty()
                    || a.harness == "pi"
                    || matches!(
                        (a.harness.as_str(), a.provider.as_str()),
                        ("claude" | "fake", "anthropic" | "openrouter" | "compatible")
                            | ("codex", "openai" | "openrouter" | "compatible")
                    );
                if !fits {
                    return Err(RpcErr::invalid(format!(
                        "{} cannot run on the provider {:?}. Claude Code takes anthropic, openrouter or compatible; Codex takes openai, openrouter or compatible; Pi takes any; all take ollama, splash and lmstudio.",
                        a.harness, a.provider
                    )));
                }
                a.model = a.model.trim().to_string();
                if local && a.model.is_empty() {
                    return Err(RpcErr::invalid("pick the model this server should run"));
                }
                if api_base(&a).is_empty() {
                    return Err(RpcErr::invalid("an OpenAI-compatible account needs a base URL"));
                }
                let base = api_base(&a);
                if !(base.starts_with("https://") || base.starts_with("http://")) {
                    return Err(RpcErr::invalid("the base URL must start with https:// or http://"));
                }
                // "On this computer, no cost" must be true: a server elsewhere is an OpenAI-compatible
                // account, which is charged and counted.
                if local {
                    let host = reqwest::Url::parse(&base).ok().and_then(|u| u.host_str().map(str::to_string));
                    if !matches!(host.as_deref(), Some("127.0.0.1" | "localhost" | "[::1]" | "::1")) {
                        return Err(RpcErr::invalid(
                            "a local model server must be on this computer (127.0.0.1). For one elsewhere, use an OpenAI-compatible account.",
                        ));
                    }
                }
                if !(local && a.vault_key.trim().is_empty()) {
                    a.vault_key = self.vault_find(&a.vault_key).map_err(RpcErr::invalid)?.entry.id;
                } else {
                    a.vault_key.clear();
                }
                self.account_key(&a)?;
                a.config_dir.clear();
            }
            other => return Err(RpcErr::invalid(format!("unknown account kind {other}: use login or api"))),
        }
        self.db.add_account(&a)?;
        self.hub.changed("accounts");
        Ok(a)
    }

    /// Where the API proxy takes calls for an account. Claude Code adds `/v1/messages` itself.
    pub fn proxy_base(&self, account_id: &str) -> String {
        format!("http://{}/proxy/{account_id}", self.local_addr())
    }

    /// The `CODEX_HOME` Bosun keeps for an API account, with a config that sends Codex's model
    /// calls through the proxy. The key is not in it: Codex gets a per-turn token in
    /// `BOSUN_API_TOKEN`.
    pub fn codex_home_for(&self, a: &Account) -> RpcResult<PathBuf> {
        let dir = self.config.home.join("accounts").join(&a.id).join("codex");
        std::fs::create_dir_all(&dir).map_err(RpcErr::internal)?;
        let mut config = String::from("# Written by Bosun before every turn. Changes here are lost.\n");
        for (k, v) in self.codex_config_for(a) {
            config.push_str(&format!("{k} = {v}\n"));
        }
        std::fs::write(dir.join("config.toml"), config).map_err(RpcErr::internal)?;
        Ok(dir)
    }

    /// Codex's settings for an API or local account: Bosun's proxy as its provider. Keys are
    /// dotted, values TOML, as `codex -c` takes them and as lines of its config file.
    pub fn codex_config_for(&self, a: &Account) -> Vec<(String, String)> {
        let quoted = |s: &str| serde_json::to_string(s).unwrap_or_default();
        let mut out = vec![("model_provider".to_string(), quoted("bosun"))];
        if crate::localmodels::is_local(&a.provider) {
            // A local model has no web search of its own.
            out.push(("web_search".into(), quoted("disabled")));
        }
        if !a.model.is_empty() {
            out.push(("model".into(), quoted(&a.model)));
        }
        for (k, v) in [
            ("name", quoted(&a.name)),
            ("base_url", quoted(&format!("{}/v1", self.proxy_base(&a.id)))),
            ("env_key", quoted("BOSUN_API_TOKEN")),
            ("wire_api", quoted("responses")),
        ] {
            out.push((format!("model_providers.bosun.{k}"), v));
        }
        out
    }

    /// What an OpenRouter key has used and may still use, asked at most every ten minutes.
    pub async fn key_balance(&self, account_id: &str) -> RpcResult<KeyBalance> {
        let a = self.account(account_id)?;
        if a.kind != "api" || a.provider != "openrouter" {
            return Err(RpcErr::invalid("only OpenRouter accounts report a balance"));
        }
        let now = self.now();
        if self.config.demo {
            return Ok(KeyBalance {
                account_id: a.id.clone(),
                label: "Studio key".into(),
                usage_usd: 84.12,
                limit_usd: Some(150.0),
                remaining_usd: Some(65.88),
                is_free_tier: false,
                checked_at: now,
                error: String::new(),
            });
        }
        if let Some(b) = lock(&self.usage.balances).get(&a.id).filter(|b| now - b.checked_at < BALANCE_TTL_MS)
        {
            return Ok(b.clone());
        }
        let mut balance = KeyBalance {
            account_id: a.id.clone(),
            label: String::new(),
            usage_usd: 0.0,
            limit_usd: None,
            remaining_usd: None,
            is_free_tier: false,
            checked_at: now,
            error: String::new(),
        };
        let key = self.account_key(&a)?;
        let asked = self
            .usage
            .http
            .get(format!("{}/v1/key", api_base(&a)))
            .bearer_auth(key)
            .timeout(std::time::Duration::from_secs(15))
            .send()
            .await;
        match asked {
            Err(e) => balance.error = format!("could not reach {}: {}", api_base(&a), e.without_url()),
            Ok(res) if !res.status().is_success() => {
                balance.error = match res.status().as_u16() {
                    401 | 403 => "the provider refused this key".into(),
                    code => format!("the provider answered {code}"),
                }
            }
            Ok(res) => match res.json::<Value>().await {
                Err(_) => balance.error = "the provider's answer was not JSON".into(),
                Ok(v) => {
                    let d = &v["data"];
                    balance.label = d["label"].as_str().unwrap_or("").to_string();
                    balance.usage_usd = d["usage"].as_f64().unwrap_or(0.0);
                    balance.limit_usd = d["limit"].as_f64();
                    balance.remaining_usd = d["limit_remaining"].as_f64();
                    balance.is_free_tier = d["is_free_tier"].as_bool().unwrap_or(false);
                }
            },
        }
        lock(&self.usage.balances).insert(a.id.clone(), balance.clone());
        Ok(balance)
    }

    // ---- prices ----

    pub fn price_info(&self) -> PriceInfo {
        let p = lock(&self.usage.prices);
        PriceInfo { date: p.date.clone(), models: p.models.len() as u32, refreshed_at: p.refreshed_at }
    }

    /// Every model the price table knows, as `provider/model`: what a model picker offers.
    pub fn model_ids(&self) -> Vec<String> {
        lock(&self.usage.prices).models.keys().cloned().collect()
    }

    /// Fetch the public models list and take its prices. Needs no key.
    pub async fn refresh_prices(&self) -> RpcResult<PriceInfo> {
        let url = self
            .config
            .price_url
            .clone()
            .ok_or_else(|| RpcErr::refused("price refresh is turned off on this host"))?;
        let res =
            self.usage.http.get(&url).timeout(std::time::Duration::from_secs(30)).send().await.map_err(
                |e| RpcErr::refused(format!("could not fetch the price list: {}", e.without_url())),
            )?;
        if !res.status().is_success() {
            return Err(RpcErr::refused(format!("the price list answered {}", res.status().as_u16())));
        }
        let list: Value = res.json().await.map_err(|_| RpcErr::refused("the price list was not JSON"))?;
        let now = self.now();
        let mut fresh = Prices::from_openrouter(&list, &self.day_key(now));
        if fresh.models.is_empty() {
            return Err(RpcErr::refused("the price list had no prices in it"));
        }
        fresh.refreshed_at = Some(now);
        let text = serde_json::to_string(&fresh).map_err(RpcErr::internal)?;
        std::fs::write(self.config.home.join("prices.json"), text).map_err(RpcErr::internal)?;
        lock(&self.usage.prices).merge(fresh);
        self.hub.changed("usage");
        Ok(self.price_info())
    }

    /// Refresh in the background when the table is more than a day old.
    fn maybe_refresh_prices(self: &Arc<Self>) {
        // A table from before it kept which models think is old too.
        let stale = {
            let p = lock(&self.usage.prices);
            p.refreshed_at.is_none_or(|at| self.now() - at > PRICE_TTL_MS)
                || (p.refreshed_at.is_some() && p.models.values().all(|m| m.reasoning.is_none()))
        };
        let last_try = self.db.kv_get("prices_tried").ok().flatten().and_then(|t| t.parse::<i64>().ok());
        if !stale
            || self.config.price_url.is_none()
            || !self.config.background
            || last_try.is_some_and(|at| self.now() - at < 60 * 60 * 1000)
        {
            return;
        }
        let _ = self.db.kv_set("prices_tried", &self.now().to_string());
        let d = self.clone();
        tokio::spawn(async move {
            if let Err(e) = d.refresh_prices().await {
                tracing::info!("price refresh: {}", e.message);
            }
        });
    }

    // ---- subscription limits ----

    /// Remember what a CLI last said about an account's usage limit.
    pub fn note_limit(&self, limit: AccountLimit) {
        let key = format!("limit:{}:{}", limit.harness, limit.account);
        let before = self.db.kv_get(&key).ok().flatten();
        let text = serde_json::to_string(&limit).unwrap_or_default();
        if before.as_deref() != Some(text.as_str()) {
            let _ = self.db.kv_set(&key, &text);
            self.hub.changed("usage");
        }
    }

    /// A turn on this account went through: it is not limited now.
    pub fn clear_limit(&self, harness: &str, account: &str) {
        let key = format!("limit:{harness}:{account}");
        let Some(mut l) = self
            .db
            .kv_get(&key)
            .ok()
            .flatten()
            .and_then(|t| serde_json::from_str::<AccountLimit>(&t).ok())
            .filter(|l| l.limited)
        else {
            return;
        };
        (l.limited, l.note, l.seen_at) = (false, String::new(), self.now());
        self.note_limit(l);
    }

    pub fn account_limits(&self) -> RpcResult<Vec<AccountLimit>> {
        let rows: Vec<String> = self.db.with(|c| {
            c.prepare("SELECT value FROM kv WHERE key LIKE 'limit:%' ORDER BY key")?
                .query_map([], |r| r.get(0))?
                .collect()
        })?;
        Ok(rows.iter().filter_map(|t| serde_json::from_str(t).ok()).collect())
    }

    /// When a sign-in's limit resets, as last noted.
    pub fn limit_resets_at(&self, harness: &str, account: &str) -> Option<i64> {
        self.db
            .kv_get(&format!("limit:{harness}:{account}"))
            .ok()
            .flatten()
            .and_then(|t| serde_json::from_str::<AccountLimit>(&t).ok())
            .and_then(|l| l.resets_at)
    }

    /// A usage-limit error from a CLI. Claude Code's ends in `|<unix seconds>`: when it resets.
    pub fn note_limit_error(&self, harness: &str, account: &str, message: &str) {
        let resets_at = message
            .rsplit_once('|')
            .and_then(|(_, t)| t.trim().parse::<i64>().ok())
            .filter(|t| *t > 1_000_000_000)
            .map(|t| t * 1000);
        self.note_limit(AccountLimit {
            harness: harness.into(),
            account: account.into(),
            limited: true,
            used_percent: None,
            resets_at,
            note: message.split('|').next().unwrap_or(message).trim().chars().take(200).collect(),
            seen_at: self.now(),
        });
    }

    // ---- workers ----

    /// A worker's usage, from the session log its agent keeps for its worktree (Claude Code's
    /// `projects/`, Codex's `sessions/`). Read again whenever the worker stops; earlier rows from
    /// the log are replaced.
    pub fn record_worker_usage(&self, r: &crate::db::WorkerRow) {
        let (bot_id, worker_id, worktree) = (&r.w.bot_id, &r.w.id, Path::new(&r.w.worktree));
        let home = || std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
        // A sandboxed worker's agent keeps its folder with its manager, not with the owner.
        let own = self
            .db
            .bot(bot_id)
            .ok()
            .filter(|b| self.isolation_of(b) == crate::isolation::SANDBOXED)
            .map(|_| self.sandbox_agent_dir(bot_id, &r.w.harness));
        let (harness, provider, found) = match r.w.harness.as_str() {
            "codex" => {
                let dir =
                    own.or_else(|| self.config.codex_home.clone()).unwrap_or_else(|| home().join(".codex"));
                ("codex", "openai", codex_log_usage(&dir, worktree, r.w.created_at))
            }
            _ => {
                let dir = own
                    .or_else(|| self.config.claude_config_dir.clone())
                    .unwrap_or_else(|| home().join(".claude"));
                ("claude", "anthropic", claude_log_usage(&dir, worktree))
            }
        };
        if found.is_empty() {
            return;
        }
        let _ = self.db.with(|c| {
            c.execute("DELETE FROM usage WHERE worker_id = ?1 AND request_id = 'session-log'", [worker_id])
        });
        let who = Who { bot_id: bot_id.clone(), worker_id: worker_id.clone(), ..Who::default() };
        for u in found {
            let _ = self.record_tokens(&who, harness, provider, "", &u, true, "session-log");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIXTURE: &str = include_str!("../tests/fixtures/prices.json");

    fn tokens(input: i64, output: i64, cache_read: i64, cache_write: i64) -> Usage {
        Usage {
            input_tokens: input,
            output_tokens: output,
            cache_read_tokens: cache_read,
            cache_write_tokens: cache_write,
            ..Usage::default()
        }
    }

    #[test]
    fn model_names_match_across_providers_and_dates() {
        assert_eq!(model_key("anthropic/claude-sonnet-4.5"), "claude-sonnet-4-5");
        assert_eq!(model_key("claude-sonnet-4-5-20250929"), "claude-sonnet-4-5");
        assert_eq!(model_key("~anthropic/claude-sonnet-latest[1m]"), "claude-sonnet-latest");
        assert_eq!(model_key("openai/gpt-5-2025-08-07"), "gpt-5");
        assert_eq!(model_key("meta/llama-4:free"), "llama-4");
        assert_eq!(model_key(""), "");
    }

    #[test]
    fn a_cost_is_estimated_from_the_price_table() {
        let prices = Prices::parse(FIXTURE).unwrap();
        // 1000 in at $3, 500 out at $15, 2000 cache reads at $0.30, 100 cache writes at $3.75.
        let cost = prices.cost("claude-test-1-20260101", &tokens(1000, 500, 2000, 100)).unwrap();
        assert!((cost - (0.003 + 0.0075 + 0.0006 + 0.000375)).abs() < 1e-12, "{cost}");
        // No cache prices in the table: cache tokens count as input.
        let cost = prices.cost("vendor/plain-1", &tokens(1_000_000, 0, 1_000_000, 0)).unwrap();
        assert!((cost - 4.0).abs() < 1e-12, "{cost}");
        assert_eq!(prices.cost("nobody/unknown-9", &tokens(10, 10, 0, 0)), None);
    }

    #[test]
    fn openrouter_prices_are_per_token_strings() {
        let list = json!({ "data": [
            { "id": "vendor/new-1", "pricing": { "prompt": "0.000002", "completion": "0.00001", "input_cache_read": "0.0000002" },
              "supported_parameters": ["tools", "reasoning"], "context_length": 131072, "architecture": { "input_modalities": ["text", "image"] } },
            { "id": "vendor/free-1", "pricing": { "prompt": "0", "completion": "0" }, "supported_parameters": ["tools"] },
            { "id": "vendor/odd-1" },
        ] });
        let fresh = Prices::from_openrouter(&list, "2026-12-12");
        assert_eq!(fresh.models.len(), 2);
        let p = fresh.models["vendor/new-1"];
        assert!(
            (p.input - 2.0).abs() < 1e-9
                && (p.output - 10.0).abs() < 1e-9
                && (p.cache_read - 0.2).abs() < 1e-9
        );
        // Which models think, how much they hold, whether they see.
        assert_eq!((p.reasoning, p.context, p.images), (Some(true), Some(131072), Some(true)));
        let free = fresh.models["vendor/free-1"];
        assert_eq!((free.reasoning, free.context, free.images), (Some(false), None, None));
        let mut table = Prices::parse(FIXTURE).unwrap();
        let before = table.models.len();
        table.merge(fresh);
        assert_eq!((table.models.len(), table.date.as_str()), (before + 2, "2026-12-12"));
    }

    #[test]
    fn the_bundled_table_parses() {
        let p = Prices::bundled();
        assert!(p.models.len() > 10 && !p.date.is_empty());
        assert!(p.find("claude-sonnet-4-5-20250929").is_some());
    }

    #[test]
    fn a_raised_budget_is_above_what_is_spent() {
        let over = |spent, limit| Over {
            scope: "bot".into(),
            scope_id: "b".into(),
            name: "B".into(),
            period: "daily".into(),
            spent,
            limit,
        };
        assert_eq!(over(1.2, 1.0).raise_to(), 2.0);
        assert_eq!(over(5.0, 1.0).raise_to(), 8.0);
    }

    #[test]
    fn a_codex_session_log_gives_the_tokens_of_the_folder_it_ran_in() {
        let dir = tempfile::tempdir().unwrap();
        let day = dir.path().join("sessions/2026/12/20");
        std::fs::create_dir_all(&day).unwrap();
        let count = |input: i64, cached: i64, out: i64| {
            json!({ "type": "event_msg", "payload": { "type": "token_count", "info": { "total_token_usage": {
                "input_tokens": input, "cached_input_tokens": cached, "cache_write_input_tokens": 0, "output_tokens": out } } } })
            .to_string()
        };
        let model = |m: &str| json!({ "type": "turn_context", "payload": { "model": m } }).to_string();
        let meta =
            |cwd: &str| json!({ "type": "session_meta", "payload": { "id": "s", "cwd": cwd } }).to_string();
        let mine = [
            meta("/work/tree"),
            model("gpt-big"),
            count(100, 40, 5),
            // A count with no numbers yet, and a line that is not JSON.
            json!({ "type": "event_msg", "payload": { "type": "token_count", "info": null } }).to_string(),
            "not json".into(),
            count(300, 140, 20),
            model("gpt-small"),
            count(350, 140, 21),
        ]
        .join("\n");
        std::fs::write(day.join("rollout-2026-12-20T10-00-00-aaaa.jsonl"), mine).unwrap();
        // Another folder's session, and one from long before.
        std::fs::write(
            day.join("rollout-2026-12-20T11-00-00-bbbb.jsonl"),
            [meta("/work/other"), model("gpt-big"), count(9, 0, 9)].join("\n"),
        )
        .unwrap();
        let old = dir.path().join("sessions/2026/11/01");
        std::fs::create_dir_all(&old).unwrap();
        std::fs::write(
            old.join("rollout-2026-11-01T10-00-00-cccc.jsonl"),
            [meta("/work/tree"), model("gpt-big"), count(7, 0, 7)].join("\n"),
        )
        .unwrap();
        let since = chrono::NaiveDate::from_ymd_opt(2026, 12, 20)
            .unwrap()
            .and_hms_opt(9, 0, 0)
            .unwrap()
            .and_utc()
            .timestamp_millis();
        let found = codex_log_usage(dir.path(), Path::new("/work/tree"), since);
        let got: Vec<(&str, i64, i64, i64)> = found
            .iter()
            .map(|u| (u.model.as_deref().unwrap_or(""), u.input_tokens, u.output_tokens, u.cache_read_tokens))
            .collect();
        // Cached tokens are taken out of the input; each model gets what the total grew by.
        assert_eq!(got, [("gpt-big", 160, 20, 140), ("gpt-small", 50, 1, 0)]);
        assert!(codex_log_usage(dir.path(), Path::new("/nowhere"), since).is_empty());
    }

    #[test]
    fn a_session_log_counts_each_reply_once() {
        let dir = tempfile::tempdir().unwrap();
        let cwd = Path::new("/tmp/work tree/x");
        let logs = dir.path().join("projects").join("-tmp-work-tree-x");
        std::fs::create_dir_all(&logs).unwrap();
        let line = |id: &str, model: &str, out: i64| {
            json!({ "type": "assistant", "message": { "id": id, "model": model,
                "usage": { "input_tokens": 10, "output_tokens": out, "cache_read_input_tokens": 100, "cache_creation_input_tokens": 5 } } })
            .to_string()
        };
        let text = [
            line("m1", "claude-test-1", 1),
            line("m1", "claude-test-1", 20),
            line("m2", "claude-test-1", 30),
            line("m3", "claude-small-1", 7),
            json!({ "type": "user", "message": { "content": "hi" } }).to_string(),
        ]
        .join("\n");
        std::fs::write(logs.join("a.jsonl"), text).unwrap();
        let found = claude_log_usage(dir.path(), cwd);
        assert_eq!(found.len(), 2);
        let big = found.iter().find(|u| u.model.as_deref() == Some("claude-test-1")).unwrap();
        assert_eq!(
            (big.input_tokens, big.output_tokens, big.cache_read_tokens, big.cache_write_tokens),
            (20, 50, 200, 10)
        );
    }
}
