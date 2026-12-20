//! What a bot can run, for the model menus: the models an agent can run on an account (or on
//! its own sign-in), each with the thinking levels it takes. The agents say for themselves where
//! they can (Claude Code's `initialize` answer, Codex's `model/list`, Pi's `--list-models`),
//! OpenRouter's list says which of its models think, and a server on this computer lists what it
//! serves.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};

use bosun_proto::ServedModel;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

use crate::Daemon;

/// A model with only its id; the rest is filled in where known.
pub fn served(id: &str) -> ServedModel {
    ServedModel {
        id: id.to_string(),
        context: None,
        images: false,
        name: String::new(),
        note: String::new(),
        efforts: vec![],
        default_effort: String::new(),
        default: false,
    }
}

/// The level a model thinks at when the agent did not say: the middle one, Claude's "high".
fn fallback_effort(harness: &str, efforts: &[String]) -> String {
    let has = |l: &str| efforts.iter().any(|e| e == l);
    if harness == "claude" && has("high") {
        return "high".into();
    }
    if has("medium") {
        return "medium".into();
    }
    efforts.get(efforts.len() / 2).cloned().unwrap_or_default()
}

/// Every list says exactly which model runs when none is set (`prefer`, else the one the agent
/// marked, else the first) and the level each thinking model runs at.
fn settle(harness: &str, list: &mut [ServedModel], prefer: Option<&str>) {
    let pick = prefer
        .and_then(|p| list.iter().position(|m| m.id == p))
        .or_else(|| list.iter().position(|m| m.default))
        .unwrap_or(0);
    for (i, m) in list.iter_mut().enumerate() {
        m.default = i == pick;
        if m.efforts.is_empty() {
            m.default_effort.clear();
        } else if !m.efforts.contains(&m.default_effort) {
            m.default_effort = fallback_effort(harness, &m.efforts);
        }
    }
}

/// The exact model and level a bot runs: its own when set and the model takes it, else the
/// account's. A level the model does not take gives way to the model's own; a model that does
/// not think gets none. A model the list does not know keeps what was set.
pub fn resolve(list: &[ServedModel], model: &str, effort: &str) -> (String, String) {
    let found = if model.is_empty() {
        list.iter().find(|m| m.default).or(list.first())
    } else {
        list.iter().find(|m| m.id == model)
    };
    match found {
        Some(m) => {
            let effort = if m.efforts.is_empty() {
                String::new()
            } else if m.efforts.iter().any(|e| e == effort) {
                effort.to_string()
            } else {
                m.default_effort.clone()
            };
            (m.id.clone(), effort)
        }
        None => (model.to_string(), effort.to_string()),
    }
}

/// A model's maker and list price, from the price table: by id, else by its plain key; a bare
/// Claude alias ("haiku") is the newest priced model of that name.
fn priced(id: &str, prices: &crate::usage::Prices) -> Option<(String, f64)> {
    let maker = |key: &str| key.split_once('/').map(|(p, _)| p.to_string()).unwrap_or_default();
    let key = crate::usage::model_key(id);
    // An exact id first, then a plain entry over a `:free` (or other `:`) variant of it.
    let rank = |name: &str| (name == id, !name.contains(':'), name.to_string());
    let hit = prices
        .models
        .iter()
        .filter(|(name, _)| name.as_str() == id || (!key.is_empty() && crate::usage::model_key(name) == key))
        .max_by_key(|(name, _)| rank(name))
        .or_else(|| {
            let alias = ["haiku", "sonnet", "opus", "fable"].into_iter().find(|a| *a == id)?;
            prices
                .models
                .iter()
                .filter(|(name, _)| name.contains(&format!("claude-{alias}")))
                .max_by_key(|(name, _)| rank(name))
        })?;
    let total = hit.1.input + hit.1.output;
    Some((maker(hit.0), total))
}

/// The cheapest model in a list and its lowest thinking level, for side work (the memory
/// tidy-up): only models with a list price above nothing, from the same maker as `own` (the
/// bot's model) and cheaper than it. `None` keeps the bot's own model: an unpriced, free or
/// local model is never picked, nor one from another maker.
pub fn cheapest(list: &[ServedModel], own: &str, prices: &crate::usage::Prices) -> Option<(String, String)> {
    let (maker, own_price) = priced(own, prices)?;
    if maker.is_empty() {
        return None;
    }
    let best = list
        .iter()
        .filter_map(|m| priced(&m.id, prices).map(|(mk, p)| (m, mk, p)))
        .filter(|(_, mk, p)| *mk == maker && *p > 0.0 && *p < own_price)
        .min_by(|a, b| a.2.total_cmp(&b.2))?
        .0;
    let effort = ["off", "none", "minimal", "low"]
        .iter()
        .find(|e| best.efforts.iter().any(|x| x == *e))
        .map(|e| e.to_string())
        .or_else(|| best.efforts.first().cloned())
        .unwrap_or_default();
    Some((best.id.clone(), effort))
}

/// The thinking levels an agent takes, as it spells them.
pub fn levels(harness: &str) -> Vec<String> {
    let l: &[&str] = match harness {
        "claude" => &["low", "medium", "high", "xhigh", "max"],
        "codex" => &["low", "medium", "high"],
        "pi" => &["off", "minimal", "low", "medium", "high", "xhigh"],
        // agy's `--effort`; each model takes some of them.
        "antigravity" => &["none", "low", "medium", "high", "xhigh", "max"],
        _ => &["low", "medium", "high"],
    };
    l.iter().map(|s| s.to_string()).collect()
}

const CLAUDE_ALIASES: [(&str, &str); 4] = [
    ("fable", "Latest Fable"),
    ("opus", "Latest Opus"),
    ("sonnet", "Latest Sonnet"),
    ("haiku", "Latest Haiku"),
];

/// How long an agent's own list is kept: five minutes, thirty seconds when it came back empty.
fn fresh(at: Instant, list: &Option<Vec<ServedModel>>) -> bool {
    let full = list.as_ref().is_some_and(|l| !l.is_empty());
    at.elapsed() < Duration::from_secs(if full { 300 } else { 30 })
}

impl Daemon {
    /// The models `harness` can run on `account` (an id or name), or on the agent's own sign-in
    /// when there is none; with no account, `provider` stands for an API account not made yet.
    /// `None`: the agent is not installed.
    pub async fn model_choices(
        &self,
        harness: &str,
        account: Option<&str>,
        provider: Option<&str>,
    ) -> Option<Vec<ServedModel>> {
        let account = account.filter(|a| !a.is_empty()).and_then(|key| {
            self.db
                .accounts()
                .unwrap_or_default()
                .into_iter()
                // A model source serves every agent; a sign-in only its own.
                .find(|a| (a.harness == harness || a.kind == "api") && (a.id == key || a.name == key))
        });
        let (provider, own_model, dir) = match &account {
            Some(a) if a.kind == "api" => (a.provider.clone(), a.model.clone(), None),
            Some(a) => (
                String::new(),
                String::new(),
                (!a.config_dir.is_empty()).then(|| PathBuf::from(&a.config_dir)),
            ),
            None => (provider.unwrap_or("").to_string(), String::new(), None),
        };
        let mut list = if provider.is_empty() {
            self.agent_models(harness, dir.as_deref()).await?
        } else {
            self.provider_models(harness, &provider, account.as_ref().map(|a| a.base_url.as_str())).await
        };
        // The account's own model is always there, first, and runs when the bot names none.
        if !own_model.is_empty() {
            let own = match list.iter().position(|m| m.id == own_model) {
                Some(i) => list.remove(i),
                None => ServedModel { efforts: levels(harness), ..served(&own_model) },
            };
            list.insert(
                0,
                ServedModel {
                    note: if own.note.is_empty() { "The account’s model".into() } else { own.note.clone() },
                    ..own
                },
            );
        }
        // What runs when the bot names no model: the account's, OpenRouter's choice, or on an
        // Anthropic or OpenAI key what the agent itself would run.
        let prefer = if !own_model.is_empty() {
            Some(own_model.clone())
        } else if provider == "openrouter" {
            Some(crate::openrouter::default_model(harness).to_string())
        } else if matches!(provider.as_str(), "anthropic" | "openai") {
            Box::pin(self.agent_models(harness, None))
                .await
                .and_then(|l| l.into_iter().find(|m| m.default).map(|m| m.id))
        } else {
            None
        };
        if let Some(p) = prefer.as_deref().filter(|p| !list.iter().any(|m| m.id == *p)) {
            list.insert(0, ServedModel { efforts: levels(harness), ..served(p) });
        }
        settle(harness, &mut list, prefer.as_deref());
        Some(list)
    }

    /// What an agent can run on its own sign-in (or a sign-in folder), from the agent itself.
    async fn agent_models(&self, harness: &str, dir: Option<&Path>) -> Option<Vec<ServedModel>> {
        if self.config.demo {
            return Some(vec![]);
        }
        let bin = match harness {
            "claude" | "codex" | "pi" | "antigravity" => self.agent_bin(harness),
            "fake" => self.config.fake_harness.clone()?,
            _ => return Some(vec![]),
        };
        // One run per agent and folder at a time: calls that come together share it, and a slow
        // agent holds up only its own menu.
        type Slot = std::sync::Arc<tokio::sync::Mutex<Option<(Instant, Option<Vec<ServedModel>>)>>>;
        type Slots = std::collections::HashMap<(String, PathBuf, Option<PathBuf>), Slot>;
        static KEPT: std::sync::LazyLock<std::sync::Mutex<Slots>> =
            std::sync::LazyLock::new(Default::default);
        let key = (harness.to_string(), bin.clone(), dir.map(Path::to_path_buf));
        let slot = crate::lock(&KEPT).entry(key).or_default().clone();
        let mut kept = slot.lock().await;
        if let Some((at, list)) = kept.as_ref()
            && fresh(*at, list)
        {
            return list.clone();
        }
        let list = match harness {
            "pi" => crate::harness::pi::list_models(&bin, dir).await,
            "antigravity" => crate::harness::antigravity::list_models(&bin, dir).await,
            "codex" => codex_models(&bin, dir).await,
            _ => claude_models(&bin, dir).await.map(|l| {
                // Claude Code takes these names too, though it lists some by version.
                let mut l = l;
                // No answer (it timed out): no list, so nothing is guessed from the aliases alone.
                if harness == "fake" || l.is_empty() {
                    return l;
                }
                for (alias, note) in CLAUDE_ALIASES {
                    if !l.iter().any(|m| m.id == alias) {
                        let efforts = l
                            .iter()
                            .find(|m| m.name.eq_ignore_ascii_case(alias))
                            .map_or_else(|| levels("claude"), |m| m.efforts.clone());
                        l.push(ServedModel { note: note.into(), efforts, ..served(alias) });
                    }
                }
                l
            }),
        };
        let list = list.map(|mut l| {
            // The fake agents (tests) have no settings of the owner's to read.
            let fake = bin.file_name().is_some_and(|n| n.to_string_lossy().starts_with("bosun-fake"));
            if harness != "fake" && !fake {
                let (model, effort) = own_setting(harness, dir);
                apply_own(harness, &mut l, model, effort);
            }
            l
        });
        *kept = Some((Instant::now(), list.clone()));
        list
    }

    /// What an API account on `provider` offers the agent.
    async fn provider_models(&self, harness: &str, provider: &str, base: Option<&str>) -> Vec<ServedModel> {
        let table: Vec<(String, crate::usage::Price)> =
            crate::lock(&self.usage.prices).models.iter().map(|(k, v)| (k.clone(), *v)).collect();
        let from_table = |id: String, p: &crate::usage::Price| ServedModel {
            context: p.context,
            images: p.images.unwrap_or(false),
            efforts: if p.reasoning == Some(false) { vec![] } else { levels(harness) },
            ..served(&id)
        };
        let claude_aliases = || {
            CLAUDE_ALIASES.iter().map(|(id, note)| ServedModel {
                note: note.to_string(),
                efforts: levels(harness),
                ..served(id)
            })
        };
        match provider {
            "openrouter" => {
                let mut list: Vec<ServedModel> =
                    if harness == "claude" { claude_aliases().collect() } else { vec![] };
                list.extend(table.iter().map(|(id, p)| from_table(id.clone(), p)));
                list
            }
            "anthropic" => claude_aliases()
                .chain(table.iter().filter_map(|(id, p)| {
                    id.strip_prefix("anthropic/").map(|m| from_table(m.replace('.', "-"), p))
                }))
                .collect(),
            "openai" => table
                .iter()
                .filter_map(|(id, p)| id.strip_prefix("openai/").map(|m| from_table(m.into(), p)))
                .collect(),
            kind if crate::localmodels::is_local(kind) => {
                let base = match base.filter(|b| !b.is_empty()) {
                    Some(b) => b.to_string(),
                    None => self.local_place(kind),
                };
                let mut list = self.local_models_at(&base).await.unwrap_or_default();
                list.truncate(100);
                let thinks = futures_util::future::join_all(
                    list.iter().map(|m| self.local_thinks(kind, &base, &m.id)),
                )
                .await;
                for (m, t) in list.iter_mut().zip(thinks) {
                    m.efforts = if t == Some(false) { vec![] } else { levels(harness) };
                }
                list
            }
            // A server elsewhere: what it runs is not known here.
            _ => vec![],
        }
    }
}

/// The model and level the owner set the agent to run when it is not told, in its own settings
/// (the account's folder, or the agent's home one).
fn own_setting(harness: &str, dir: Option<&Path>) -> (Option<String>, Option<String>) {
    let home = || std::env::var_os("HOME").map(PathBuf::from);
    let env = |var: &str| std::env::var_os(var).filter(|v| !v.is_empty()).map(PathBuf::from);
    let read_json = |path: PathBuf| -> Value {
        std::fs::read_to_string(path).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or(Value::Null)
    };
    let text = |v: &Value| v.as_str().filter(|s| !s.is_empty()).map(str::to_string);
    match harness {
        "claude" => {
            let Some(dir) = dir
                .map(Path::to_path_buf)
                .or_else(|| env("CLAUDE_CONFIG_DIR"))
                .or_else(|| home().map(|h| h.join(".claude")))
            else {
                return (None, None);
            };
            let v = read_json(dir.join("settings.json"));
            (text(&v["model"]), text(&v["effortLevel"]))
        }
        "pi" => {
            let Some(dir) = dir
                .map(Path::to_path_buf)
                .or_else(|| env("PI_CODING_AGENT_DIR"))
                .or_else(|| home().map(|h| h.join(".pi/agent")))
            else {
                return (None, None);
            };
            let v = read_json(dir.join("settings.json"));
            let model = match (text(&v["defaultProvider"]), text(&v["defaultModel"])) {
                (Some(p), Some(m)) => Some(format!("{p}/{m}")),
                _ => None,
            };
            (model, text(&v["defaultThinkingLevel"]))
        }
        "codex" => {
            let Some(dir) = dir
                .map(Path::to_path_buf)
                .or_else(|| env("CODEX_HOME"))
                .or_else(|| home().map(|h| h.join(".codex")))
            else {
                return (None, None);
            };
            // Only the top of config.toml, before any [table], says what runs.
            let config = std::fs::read_to_string(dir.join("config.toml")).unwrap_or_default();
            let mut found = (None, None);
            for line in config.lines().map(str::trim) {
                if line.starts_with('[') {
                    break;
                }
                let Some((k, v)) = line.split_once('=') else { continue };
                let v = v.split('#').next().unwrap_or("").trim().trim_matches('"').to_string();
                match k.trim() {
                    "model" if !v.is_empty() => found.0 = Some(v),
                    "model_reasoning_effort" if !v.is_empty() => found.1 = Some(v),
                    _ => {}
                }
            }
            found
        }
        _ => (None, None),
    }
}

/// The owner's own setting wins over what the agent calls its default. A model the list does
/// not have ("opus[1m]") is added, thinking as the model it names.
fn apply_own(harness: &str, list: &mut Vec<ServedModel>, model: Option<String>, effort: Option<String>) {
    if let Some(model) = model {
        if !list.iter().any(|m| m.id == model) {
            let base = model.split('[').next().unwrap_or(&model);
            let like = list.iter().find(|m| m.id == base || m.name.eq_ignore_ascii_case(base)).cloned();
            let efforts = like.as_ref().map_or_else(|| levels(harness), |m| m.efforts.clone());
            list.insert(
                0,
                ServedModel {
                    note: "Your setting".into(),
                    efforts,
                    images: like.is_some_and(|m| m.images),
                    ..served(&model)
                },
            );
        }
        for m in list.iter_mut() {
            m.default = m.id == model;
        }
    }
    if let Some(effort) = effort {
        for m in list.iter_mut().filter(|m| m.efforts.contains(&effort)) {
            m.default_effort = effort.clone();
        }
    }
}

/// Claude Code's models and the effort levels each takes, from its `initialize` answer. It is
/// started in a temp folder with no hooks, plugins, MCP servers or project files, and stopped
/// once it answered; no model is called.
async fn claude_models(bin: &Path, dir: Option<&Path>) -> Option<Vec<ServedModel>> {
    let mut cmd = tokio::process::Command::new(bin);
    cmd.args(["-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose"])
        .args(["--setting-sources", "", "--strict-mcp-config", "--no-session-persistence"])
        .current_dir(std::env::temp_dir())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    if let Some(dir) = dir {
        cmd.env("CLAUDE_CONFIG_DIR", dir);
    }
    let mut child = match cmd.spawn() {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return None,
        Err(_) => return Some(vec![]),
        Ok(c) => c,
    };
    let ask = json!({ "type": "control_request", "request_id": "bosun-models", "request": { "subtype": "initialize" } });
    let mut stdin = child.stdin.take()?;
    let _ = stdin.write_all(format!("{ask}\n").as_bytes()).await;
    let mut lines = BufReader::new(child.stdout.take()?).lines();
    let answer = tokio::time::timeout(Duration::from_secs(20), async {
        while let Ok(Some(line)) = lines.next_line().await {
            let Ok(v) = serde_json::from_str::<Value>(&line) else { continue };
            if v["type"] == "control_response" && v["response"]["request_id"] == "bosun-models" {
                return Some(v["response"]["response"]["models"].clone());
            }
        }
        None
    })
    .await
    .ok()
    .flatten();
    drop(stdin);
    let _ = child.kill().await;
    // It started but did not answer in time: no list, though it is installed.
    let Some(models) = answer else { return Some(vec![]) };
    // The menu's "default" row names what it runs: that model is the default.
    let runs = models
        .as_array()
        .into_iter()
        .flatten()
        .find(|m| m["value"] == "default")
        .and_then(|m| m["resolvedModel"].as_str())
        .unwrap_or("")
        .to_string();
    let mut marked = false;
    Some(
        models
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|m| {
                let id = m["value"].as_str()?;
                // "Default" is the menu's own first row.
                if id == "default" {
                    return None;
                }
                let efforts = if m["supportsEffort"] == false {
                    vec![]
                } else {
                    m["supportedEffortLevels"]
                        .as_array()
                        .map(|a| a.iter().filter_map(|e| e.as_str().map(str::to_string)).collect())
                        .unwrap_or_else(|| levels("claude"))
                };
                let default = !marked
                    && !runs.is_empty()
                    && (id == runs || m["resolvedModel"].as_str() == Some(runs.as_str()));
                marked |= default;
                Some(ServedModel {
                    name: m["displayName"].as_str().unwrap_or("").to_string(),
                    note: m["description"].as_str().unwrap_or("").to_string(),
                    images: true,
                    efforts,
                    default,
                    ..served(id)
                })
            })
            .collect(),
    )
}

/// Codex's models and the reasoning efforts each takes, from `codex app-server`'s `model/list`.
async fn codex_models(bin: &Path, dir: Option<&Path>) -> Option<Vec<ServedModel>> {
    let mut cmd = tokio::process::Command::new(bin);
    cmd.arg("app-server")
        .current_dir(std::env::temp_dir())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    if let Some(dir) = dir {
        cmd.env("CODEX_HOME", dir);
    }
    let mut child = match cmd.spawn() {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return None,
        Err(_) => return Some(vec![]),
        Ok(c) => c,
    };
    let mut stdin = child.stdin.take()?;
    let client = json!({ "name": "bosun", "title": "Bosun", "version": crate::VERSION });
    let out = [
        json!({ "id": 1, "method": "initialize", "params": { "clientInfo": client, "capabilities": null } }),
        json!({ "method": "initialized" }),
        json!({ "id": 2, "method": "model/list", "params": {} }),
    ]
    .iter()
    .map(|v| format!("{v}\n"))
    .collect::<String>();
    let _ = stdin.write_all(out.as_bytes()).await;
    let mut lines = BufReader::new(child.stdout.take()?).lines();
    let answer = tokio::time::timeout(Duration::from_secs(20), async {
        while let Ok(Some(line)) = lines.next_line().await {
            let Ok(v) = serde_json::from_str::<Value>(&line) else { continue };
            if v["id"] == 2 && v.get("method").is_none() {
                return Some(v["result"]["data"].clone());
            }
        }
        None
    })
    .await
    .ok()
    .flatten();
    drop(stdin);
    let _ = child.kill().await;
    // It started but did not answer in time: no list, though it is installed.
    let Some(models) = answer else { return Some(vec![]) };
    Some(
        models
            .as_array()
            .into_iter()
            .flatten()
            .filter(|m| m["hidden"] != true)
            .filter_map(|m| {
                let id = m["model"].as_str().or_else(|| m["id"].as_str())?;
                Some(ServedModel {
                    name: m["displayName"].as_str().unwrap_or("").to_string(),
                    note: m["description"].as_str().unwrap_or("").to_string(),
                    images: m["inputModalities"]
                        .as_array()
                        .is_none_or(|a| a.iter().any(|x| x.as_str() == Some("image"))),
                    efforts: m["supportedReasoningEfforts"]
                        .as_array()
                        .map(|a| {
                            a.iter()
                                .filter_map(|e| e["reasoningEffort"].as_str().map(str::to_string))
                                .collect()
                        })
                        .unwrap_or_else(|| levels("codex")),
                    default_effort: m["defaultReasoningEffort"].as_str().unwrap_or("").to_string(),
                    default: m["isDefault"] == true,
                    ..served(id)
                })
            })
            .collect(),
    )
}

#[cfg(test)]
mod cheap_tests {
    use super::*;

    #[test]
    fn side_work_runs_the_cheapest_model_at_its_lowest_level() {
        let mut prices = crate::usage::Prices::default();
        let p = |i: f64, o: f64| crate::usage::Price {
            input: i,
            output: o,
            cache_read: 0.0,
            cache_write: 0.0,
            reasoning: None,
            context: None,
            images: None,
        };
        prices.models.insert("openai/gpt-big".into(), p(5.0, 20.0));
        prices.models.insert("openai/gpt-small".into(), p(0.2, 0.8));
        prices.models.insert("meta/llama-free".into(), p(0.0, 0.0));
        prices.models.insert("qwen/qwen-tiny".into(), p(0.01, 0.02));
        prices.models.insert("openai/gpt-zero".into(), p(0.0, 0.0));
        prices.models.insert("anthropic/claude-opus-4.5".into(), p(5.0, 25.0));
        prices.models.insert("anthropic/claude-haiku-4.5".into(), p(1.0, 5.0));
        // A free variant of the bot's own model doesn't make it look free.
        prices.models.insert("openai/gpt-big:free".into(), p(0.0, 0.0));
        let m = |id: &str, efforts: &[&str]| ServedModel {
            efforts: efforts.iter().map(|e| e.to_string()).collect(),
            ..served(id)
        };
        let list = [
            m("gpt-big", &["low", "medium", "high"]),
            m("gpt-small", &["minimal", "low", "high"]),
            m("gpt-zero", &[]),
            m("llama-free", &[]),
            m("qwen-tiny", &[]),
        ];
        // Same maker, priced above nothing: not the free one, not another maker's tiny one.
        assert_eq!(cheapest(&list, "gpt-big", &prices), Some(("gpt-small".into(), "minimal".into())));
        // Claude Code's aliases go by the newest priced model of that name.
        let list = [m("opus", &["low"]), m("haiku", &["low", "high"]), m("qwen-local", &["off", "low"])];
        assert_eq!(cheapest(&list, "opus", &prices), Some(("haiku".into(), "low".into())));
        // Already the cheapest, an unknown model, or a local one: keep the bot's own.
        assert_eq!(cheapest(&list, "haiku", &prices), None);
        assert_eq!(cheapest(&list, "qwen-local", &prices), None);
        assert_eq!(cheapest(&[m("qwen", &[])], "qwen", &prices), None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn model(id: &str, efforts: &[&str]) -> ServedModel {
        ServedModel { efforts: efforts.iter().map(|e| e.to_string()).collect(), ..served(id) }
    }

    #[test]
    fn a_bot_runs_an_exact_model_and_level() {
        let mut list = vec![
            model("big", &["low", "medium", "high"]),
            model("plain", &[]),
            model("deep", &["low", "max"]),
        ];
        list[2].default = true;
        settle("claude", &mut list, None);
        assert!(list[2].default && !list[0].default, "the harness's own mark stands");
        assert_eq!(list[0].default_effort, "high", "Claude Code thinks hard unless told");
        assert_eq!(list[2].default_effort, "max", "else the middle level");
        assert_eq!(list[1].default_effort, "");

        // Nothing set: the default model at its level.
        assert_eq!(resolve(&list, "", ""), ("deep".into(), "max".into()));
        // A level the model takes stands; one it does not gives way; a non-thinker gets none.
        assert_eq!(resolve(&list, "big", "low"), ("big".into(), "low".into()));
        assert_eq!(resolve(&list, "big", "max"), ("big".into(), "high".into()));
        assert_eq!(resolve(&list, "plain", "high"), ("plain".into(), "".into()));
        // A name typed in by hand keeps what was set.
        assert_eq!(resolve(&list, "other", "max"), ("other".into(), "max".into()));

        // The account's model wins.
        settle("claude", &mut list, Some("plain"));
        assert_eq!(resolve(&list, "", "low"), ("plain".into(), "".into()));
    }

    #[test]
    fn the_owners_setting_names_the_default() {
        let mut list = vec![model("opus", &["low", "high"]), model("sonnet", &["low", "high"])];
        list[0].default = true;
        apply_own("claude", &mut list, Some("sonnet[1m]".into()), Some("low".into()));
        assert_eq!(list[0].id, "sonnet[1m]");
        assert!(list[0].default && !list[1].default);
        assert_eq!(list[0].efforts, ["low", "high"]);
        assert!(list.iter().all(|m| m.default_effort == "low"));
    }
}
