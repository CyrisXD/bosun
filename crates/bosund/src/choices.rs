//! What a bot can run, for the model menus: the models an agent can run on an account (or on
//! its own sign-in), each with the thinking levels it takes. The agents say for themselves where
//! they can (Claude Code's `initialize` answer, Codex's `model/list`, Pi's `--list-models`),
//! OpenRouter's list says which of its models think, and a server on this Mac lists what it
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
    }
}

/// The thinking levels an agent takes, as it spells them.
pub fn levels(harness: &str) -> Vec<String> {
    let l: &[&str] = match harness {
        "claude" => &["low", "medium", "high", "xhigh", "max"],
        "codex" => &["low", "medium", "high"],
        "pi" => &["off", "minimal", "low", "medium", "high", "xhigh"],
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
                .find(|a| a.harness == harness && (a.id == key || a.name == key))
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
        // The account's own model is always there, first.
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
        Some(list)
    }

    /// What an agent can run on its own sign-in (or a sign-in folder), from the agent itself.
    async fn agent_models(&self, harness: &str, dir: Option<&Path>) -> Option<Vec<ServedModel>> {
        if self.config.demo {
            return Some(vec![]);
        }
        let bin = match harness {
            "claude" => self.config.claude_bin.clone(),
            "codex" => self.config.codex_bin.clone(),
            "pi" => self.config.pi_bin.clone(),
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
            "codex" => codex_models(&bin, dir).await,
            _ => claude_models(&bin, dir).await.map(|l| {
                // Claude Code takes these names too, though it lists some by version.
                let mut l = l;
                if harness == "fake" {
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
                Some(ServedModel {
                    name: m["displayName"].as_str().unwrap_or("").to_string(),
                    note: m["description"].as_str().unwrap_or("").to_string(),
                    images: true,
                    efforts,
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
                    ..served(id)
                })
            })
            .collect(),
    )
}
