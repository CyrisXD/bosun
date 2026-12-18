//! Model servers on this machine: Ollama, Splash and LM Studio. Each serves the Anthropic
//! Messages API and the OpenAI Responses API, so Claude Code and Codex run on them the way they
//! run on any API account: through Bosun's proxy (`proxy.rs`), with the model the account names.
//! A local server needs no key and costs nothing.

use std::path::Path;
use std::time::Duration;

use bosun_proto::{LocalServer, ServedModel};
use serde_json::{Value, json};

use crate::Daemon;
use crate::error::{RpcErr, RpcResult};

/// kind, name, app, command line, usual address.
const KNOWN: &[(&str, &str, &str, &str, &str)] = &[
    ("ollama", "Ollama", "Ollama.app", "ollama", "http://127.0.0.1:11434"),
    ("splash", "Splash", "Splash.app", "splash", "http://127.0.0.1:8000"),
    ("lmstudio", "LM Studio", "LM Studio.app", "lms", "http://127.0.0.1:1234"),
];

/// Is this provider a model server on this machine?
pub fn is_local(provider: &str) -> bool {
    KNOWN.iter().any(|k| k.0 == provider)
}

/// Its usual address, without `/v1`.
pub fn default_base(provider: &str) -> &'static str {
    KNOWN.iter().find(|k| k.0 == provider).map(|k| k.4).unwrap_or("")
}

pub fn name_of(kind: &str) -> &str {
    KNOWN.iter().find(|k| k.0 == kind).map(|k| k.1).unwrap_or(kind)
}

/// What a server should be told before it is used, in one line.
fn note_of(kind: &str) -> &'static str {
    match kind {
        "ollama" => "Raise Ollama's context length in its settings (64k or more): agents send long prompts.",
        "splash" => "Splash serves the one model it was started with. Pick another in Splash to change it.",
        "lmstudio" => "Load a model with a long context in LM Studio, and turn on its server.",
        _ => "",
    }
}

fn home() -> Option<std::path::PathBuf> {
    std::env::var_os("HOME").filter(|h| !h.is_empty()).map(Into::into)
}

fn on_path(program: &str) -> bool {
    let dirs = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&dirs)
        .chain(["/opt/homebrew/bin", "/usr/local/bin"].map(Into::into))
        .chain(home().map(|h| h.join(".lmstudio/bin")))
        .any(|d| d.join(program).is_file())
}

fn app_installed(app: &str) -> bool {
    Path::new("/Applications").join(app).exists()
        || home().is_some_and(|h| h.join("Applications").join(app).exists())
}

/// The models a server lists at `/v1/models`, with the context Splash and LM Studio report.
async fn models_of(http: &reqwest::Client, base: &str) -> Option<Vec<ServedModel>> {
    let res = http.get(format!("{base}/v1/models")).timeout(Duration::from_millis(1500)).send().await.ok()?;
    if !res.status().is_success() {
        return None;
    }
    let v: Value = res.json().await.ok()?;
    let list = v["data"].as_array()?;
    Some(
        list.iter()
            .filter_map(|m| {
                let id = m["id"].as_str()?.to_string();
                let context = ["context_length", "max_context_length", "context_window"]
                    .iter()
                    .find_map(|k| m[*k].as_i64())
                    .filter(|n| *n > 0);
                let modalities = |k: &str| {
                    m[k].as_array()
                        .is_some_and(|a| a.iter().any(|x| matches!(x.as_str(), Some("image" | "vision"))))
                };
                let images =
                    m["vision"] == true || modalities("input_modalities") || modalities("capabilities");
                Some(ServedModel { id, context, images, ..crate::choices::served("") })
            })
            .collect(),
    )
}

impl Daemon {
    /// The servers to look for, and where.
    fn local_places(&self) -> Vec<(String, String)> {
        match &self.config.local_models {
            Some(list) => list.clone(),
            None => KNOWN.iter().map(|k| (k.0.to_string(), k.4.to_string())).collect(),
        }
    }

    /// Where a kind of server is looked for.
    pub fn local_place(&self, kind: &str) -> String {
        self.local_places().into_iter().find(|p| p.0 == kind).map(|p| p.1).unwrap_or_default()
    }

    /// Every model server Bosun knows, whether it is on this machine, running, and what it serves.
    pub async fn local_servers(&self) -> Vec<LocalServer> {
        let testing = self.config.local_models.is_some();
        let checks = self.local_places().into_iter().map(|(kind, base)| async move {
            let known = KNOWN.iter().find(|k| k.0 == kind);
            let models = models_of(&self.usage.http, &base).await;
            let installed = testing || known.is_some_and(|k| app_installed(k.2) || on_path(k.3));
            LocalServer {
                name: name_of(&kind).to_string(),
                note: note_of(&kind).to_string(),
                installed: installed || models.is_some(),
                running: models.is_some(),
                models: models.unwrap_or_default(),
                base_url: base,
                kind,
            }
        });
        futures_util::future::join_all(checks).await
    }

    /// What a server at `base` serves.
    pub async fn local_models_at(&self, base: &str) -> Option<Vec<ServedModel>> {
        models_of(&self.usage.http, base).await
    }

    /// Whether a local model thinks, when its server says (Ollama's `/api/show` capabilities).
    pub async fn local_thinks(&self, provider: &str, base: &str, model: &str) -> Option<bool> {
        if provider != "ollama" {
            return None;
        }
        let v: Value = self
            .usage
            .http
            .post(format!("{base}/api/show"))
            .json(&json!({ "model": model }))
            .timeout(Duration::from_millis(1500))
            .send()
            .await
            .ok()?
            .json()
            .await
            .ok()?;
        Some(v["capabilities"].as_array()?.iter().any(|c| c == "thinking"))
    }

    /// The context window of an account's model, when its server says.
    pub async fn local_context(&self, base: &str, model: &str) -> Option<i64> {
        models_of(&self.usage.http, base).await?.into_iter().find(|m| m.id == model)?.context
    }

    /// What a local server says about one of its models.
    /// Whether it takes pictures comes from each server's own API where `/v1/models` does not
    /// say: Ollama's `/api/show` capabilities, LM Studio's model type.
    pub async fn local_model(&self, provider: &str, base: &str, model: &str) -> Option<ServedModel> {
        let mut m = models_of(&self.usage.http, base).await?.into_iter().find(|m| m.id == model)?;
        if !m.images {
            let wait = Duration::from_millis(1500);
            let http = &self.usage.http;
            let v: Option<Value> = match provider {
                "ollama" => match http
                    .post(format!("{base}/api/show"))
                    .json(&json!({ "model": model }))
                    .timeout(wait)
                    .send()
                    .await
                {
                    Ok(r) => r.json().await.ok(),
                    Err(_) => None,
                },
                "lmstudio" => {
                    match http.get(format!("{base}/api/v0/models/{model}")).timeout(wait).send().await {
                        Ok(r) => r.json().await.ok(),
                        Err(_) => None,
                    }
                }
                _ => None,
            };
            if let Some(v) = v {
                m.images = v["type"] == "vlm"
                    || v["capabilities"].as_array().is_some_and(|a| a.iter().any(|c| c == "vision"));
            }
        }
        Some(m)
    }

    /// Start a server that is installed but not running: its app, which serves on its own
    /// (Ollama, Splash), or LM Studio's server from its command line.
    pub fn local_start(&self, kind: &str) -> RpcResult<()> {
        let Some(k) = KNOWN.iter().find(|k| k.0 == kind) else {
            return Err(RpcErr::invalid(format!("unknown model server {kind}")));
        };
        if self.config.local_models.is_some() {
            return Err(RpcErr::refused("model servers are not started in tests or demos"));
        }
        // One start at a time per server: a second press waits for the first.
        static STARTING: std::sync::Mutex<Vec<&'static str>> = std::sync::Mutex::new(vec![]);
        if crate::lock(&STARTING).contains(&k.0) {
            return Ok(());
        }
        let lms = home().map(|h| h.join(".lmstudio/bin/lms")).filter(|p| p.is_file());
        // The exact app that was found, not whichever one macOS knows by that name.
        let app = [Some(std::path::PathBuf::from("/Applications")), home().map(|h| h.join("Applications"))]
            .into_iter()
            .flatten()
            .map(|d| d.join(k.2))
            .find(|p| p.exists());
        let mut cmd = if let (Some(lms), "lmstudio") = (lms, kind) {
            let mut c = std::process::Command::new(lms);
            c.args(["server", "start"]);
            c
        } else if let Some(app) = app {
            let mut c = std::process::Command::new("open");
            c.arg(app);
            c
        } else {
            return Err(RpcErr::invalid(format!("{} is not installed", k.1)));
        };
        let mut child = cmd
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .map_err(|e| RpcErr::internal(format!("could not start {}: {e}", k.1)))?;
        // Reaped when it exits, so no dead process is left behind for each press.
        std::thread::spawn(move || {
            let _ = child.wait();
        });
        // Say so once it answers (or after a minute): the app re-reads then, without asking again.
        crate::lock(&STARTING).push(k.0);
        let (http, hub, kind_name) = (self.usage.http.clone(), self.hub.clone(), k.0);
        let base = self.local_places().into_iter().find(|p| p.0 == kind).map(|p| p.1).unwrap_or_default();
        tokio::spawn(async move {
            for _ in 0..60 {
                if models_of(&http, &base).await.is_some() {
                    break;
                }
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
            crate::lock(&STARTING).retain(|s| *s != kind_name);
            hub.changed("local_models");
        });
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds() {
        assert!(is_local("ollama") && is_local("splash") && is_local("lmstudio") && !is_local("openai"));
        assert_eq!(default_base("splash"), "http://127.0.0.1:8000");
    }
}
