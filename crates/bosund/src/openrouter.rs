//! Sign in with OpenRouter: OpenRouter's own PKCE sign-in gives Bosun a key, which goes straight
//! into the vault and becomes an API account. The owner never copies a key.
//!
//! On this computer the browser comes back to the daemon (`/openrouter/callback`, local only). From
//! another device the page shows a code instead, which the app sends with `account.signin.code`.

use std::sync::Arc;

use axum::Router;
use axum::extract::{Query, State};
use axum::response::Html;
use axum::routing::get;
use base64::Engine;
use bosun_proto::{Account, SignIn};
use serde::Deserialize;
use serde_json::json;
use sha2::{Digest, Sha256};
use tokio_util::sync::CancellationToken;

use crate::Daemon;
use crate::db::new_id;
use crate::error::{RpcErr, RpcResult};
use crate::lock;
use crate::signin::Job;
use crate::vault::Secret;

/// How long a sign-in waits: OpenRouter's codes last ten minutes.
const WAIT: std::time::Duration = std::time::Duration::from_secs(10 * 60);

pub(crate) struct Pending {
    verifier: String,
    state: String,
    harness: String,
    model: String,
}

pub fn routes() -> Router<Arc<Daemon>> {
    Router::new().route("/openrouter/callback", get(callback))
}

/// The model an agent starts on when the owner picks none.
pub fn default_model(harness: &str) -> &'static str {
    match harness {
        "codex" => "~openai/gpt-sol-latest",
        _ => "~anthropic/claude-sonnet-latest",
    }
}

fn random_text(bytes: usize) -> RpcResult<String> {
    let mut buf = vec![0u8; bytes];
    getrandom::fill(&mut buf).map_err(|e| RpcErr::internal(format!("no random bytes: {e}")))?;
    Ok(base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(buf))
}

fn challenge(verifier: &str) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
}

impl Daemon {
    /// Start signing in with OpenRouter for an agent. `paste`: the browser is on another device,
    /// so the page shows a code to bring back instead of returning here.
    pub fn openrouter_signin_start(
        self: &Arc<Self>,
        harness: &str,
        model: &str,
        paste: bool,
    ) -> RpcResult<SignIn> {
        if self.config.trial.is_some() {
            return Err(RpcErr::refused(
                "This is a trial, so nothing is signed in to. In the real setup this opens OpenRouter in your browser.",
            ));
        }
        // No agent: a model source every agent that fits can use.
        if !harness.is_empty()
            && (!matches!(harness, "claude" | "codex" | "pi" | "fake")
                || !self.harness_names().contains(&harness))
        {
            return Err(RpcErr::invalid(format!("{harness} cannot run on OpenRouter")));
        }
        // A daemon bound to one non-loopback address does not answer on localhost: show a code.
        let paste = paste || !self.local_addr().ip().is_loopback();
        let verifier = random_text(32)?;
        let state = random_text(16)?;
        let id = new_id("acct");
        let mut url =
            reqwest::Url::parse(&format!("{}/auth", self.config.openrouter_url.trim_end_matches('/')))
                .map_err(RpcErr::internal)?;
        {
            let mut q = url.query_pairs_mut();
            if !paste {
                // OpenRouter takes a callback on localhost at any port.
                q.append_pair(
                    "callback_url",
                    &format!("http://localhost:{}/openrouter/callback", self.local_addr().port()),
                );
                q.append_pair("state", &state);
            }
            q.append_pair("code_challenge", &challenge(&verifier));
            q.append_pair("code_challenge_method", "S256");
            q.append_pair("key_label", "Bosun");
        }
        let info = SignIn {
            id: id.clone(),
            harness: harness.into(),
            state: "waiting".into(),
            url: url.to_string(),
            account: None,
            error: String::new(),
            started_at: self.now(),
        };
        let cancel = CancellationToken::new();
        {
            let now = self.now();
            let mut jobs = lock(&self.signins.jobs);
            jobs.retain(|_, j| j.info.state == "waiting" || now - j.info.started_at < 10 * 60 * 1000);
            jobs.insert(id.clone(), Job { info: info.clone(), cancel: cancel.clone() });
        }
        let model = model.trim();
        let model = if model.is_empty() && !harness.is_empty() { default_model(harness) } else { model };
        lock(&self.signins.openrouter)
            .insert(id.clone(), Pending { verifier, state, harness: harness.into(), model: model.into() });
        self.hub.changed("accounts");
        // Cancelled, or no answer in time: it ends, and its code is no use any more.
        let d = self.clone();
        tokio::spawn(async move {
            let why = tokio::select! {
                _ = cancel.cancelled() => "cancelled",
                _ = tokio::time::sleep(WAIT) => "timed out",
            };
            if lock(&d.signins.openrouter).remove(&id).is_some() {
                d.signin_update(&id, |s| {
                    if why == "cancelled" {
                        s.state = "cancelled".into();
                    } else {
                        s.state = "failed".into();
                        s.error = "nobody finished signing in within ten minutes".into();
                    }
                });
            }
        });
        Ok(info)
    }

    /// The code OpenRouter gave, from the callback (with its `state`) or pasted in the app.
    pub async fn openrouter_signin_code(
        &self,
        id: &str,
        code: &str,
        state: Option<&str>,
    ) -> RpcResult<SignIn> {
        let pending = {
            let mut all = lock(&self.signins.openrouter);
            let ok = all.get(id).is_some_and(|p| state.is_none_or(|s| crate::rpc::token_eq(s, &p.state)));
            if !ok {
                return Err(RpcErr::not_found("no OpenRouter sign-in is waiting for that code"));
            }
            all.remove(id).expect("checked")
        };
        match self.openrouter_exchange(&pending, code.trim()).await {
            Ok(account) => self.signin_update(id, |s| {
                s.state = "done".into();
                s.account = Some(account);
            }),
            Err(e) => self.signin_update(id, |s| {
                s.state = "failed".into();
                s.error = e;
            }),
        }
        self.signin_get(id)
    }

    async fn openrouter_exchange(&self, p: &Pending, code: &str) -> Result<Account, String> {
        if code.is_empty() || code.len() > 512 {
            return Err("that is not a sign-in code".into());
        }
        let res = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(std::time::Duration::from_secs(30))
            .build()
            .map_err(|e| e.to_string())?
            .post(format!("{}/api/v1/auth/keys", self.config.openrouter_url.trim_end_matches('/')))
            .json(&json!({ "code": code, "code_verifier": p.verifier, "code_challenge_method": "S256" }))
            .send()
            .await
            .map_err(|e| format!("could not reach OpenRouter: {e}"))?;
        let status = res.status();
        let body: serde_json::Value = res.json().await.unwrap_or_default();
        let key = body["key"].as_str().filter(|k| status.is_success() && !k.is_empty());
        let Some(key) = key else {
            let why =
                body["error"]["message"].as_str().or(body["message"].as_str()).unwrap_or("no key came back");
            return Err(format!("OpenRouter said: {why} ({status})"));
        };
        let label = match p.harness.as_str() {
            "claude" => "Claude Code",
            "codex" => "Codex",
            "pi" => "Pi",
            other => other,
        };
        let names: Vec<String> =
            self.db.accounts().map_err(|e| e.message)?.into_iter().map(|a| a.name).collect();
        let name = ["OpenRouter".to_string(), format!("OpenRouter ({label})")]
            .into_iter()
            .chain((2..100).map(|n| format!("OpenRouter ({label}) {n}")))
            .find(|n| !names.iter().any(|x| x.eq_ignore_ascii_case(n)))
            .ok_or("too many OpenRouter accounts")?;
        let secret = Secret::ApiKey {
            value: key.to_string(),
            header: "Authorization".into(),
            prefix: "Bearer ".into(),
        };
        let entry = self
            .vault_put(
                &format!("{name} key {}", &new_id("k")[2..]),
                &crate::vault::origin_of(&self.config.openrouter_url).map_err(|e| e.to_string())?,
                None,
                "signed in with OpenRouter",
                &secret,
            )
            .map_err(|e| e.message)?;
        let account = Account {
            id: String::new(),
            name,
            harness: p.harness.clone(),
            config_dir: String::new(),
            fallback_order: 0,
            kind: "api".into(),
            provider: "openrouter".into(),
            // OpenRouter's own address, unless Bosun was pointed at another (tests).
            base_url: match self.config.openrouter_url.trim_end_matches('/') {
                "https://openrouter.ai" => String::new(),
                other => format!("{other}/api"),
            },
            vault_key: entry.id.clone(),
            model: p.model.clone(),
            email: String::new(),
            plan: String::new(),
        };
        match self.add_account(account) {
            Ok(a) => Ok(a),
            Err(e) => {
                let _ = self.vault_delete(&entry.id);
                Err(e.message)
            }
        }
    }
}

#[derive(Deserialize)]
struct Back {
    code: Option<String>,
    state: Option<String>,
}

/// Where OpenRouter sends the browser back to. The `state` names the sign-in, so a stray visit
/// with a code of its own does nothing.
async fn callback(
    State(d): State<Arc<Daemon>>,
    axum::extract::ConnectInfo(peer): axum::extract::ConnectInfo<std::net::SocketAddr>,
    headers: axum::http::HeaderMap,
    Query(q): Query<Back>,
) -> axum::response::Response {
    use axum::response::IntoResponse;
    let page = |title: &str, text: &str| {
        (
            [
                (axum::http::header::CACHE_CONTROL, "no-store"),
                (axum::http::header::REFERRER_POLICY, "no-referrer"),
            ],
            Html(format!(
                "<!doctype html><meta charset=utf-8><title>{title}</title><body style=\"font:15px system-ui;margin:48px;color:#222\"><h2>{title}</h2><p>{text}</p>"
            )),
        )
            .into_response()
    };
    // Only a browser on this computer, addressing the daemon by a loopback name (not a rebound one).
    let port = d.addr.get().map(|a| a.port()).unwrap_or(0);
    let host = headers.get(axum::http::header::HOST).and_then(|h| h.to_str().ok()).unwrap_or("");
    let host_ok = [format!("localhost:{port}"), format!("127.0.0.1:{port}")].iter().any(|h| h == host);
    if !d.is_local_peer(peer.ip()) || !host_ok {
        return axum::http::StatusCode::NOT_FOUND.into_response();
    }
    let (Some(code), Some(state)) = (q.code, q.state) else {
        return page("Not signed in", "OpenRouter did not send a code. Try again from Bosun.");
    };
    let id = lock(&d.signins.openrouter)
        .iter()
        .find(|(_, p)| crate::rpc::token_eq(&p.state, &state))
        .map(|(id, _)| id.clone());
    let Some(id) = id else {
        return page(
            "Not signed in",
            "This sign-in is not one Bosun is waiting for. Start it again from Bosun.",
        );
    };
    match d.openrouter_signin_code(&id, &code, Some(&state)).await {
        Ok(s) if s.state == "done" => page(
            "Signed in to OpenRouter",
            &format!(
                "Bosun added {}. You can close this tab.",
                html_escape(&s.account.map(|a| a.name).unwrap_or_default())
            ),
        ),
        Ok(s) => page("Not signed in", &html_escape(&s.error)),
        Err(e) => page("Not signed in", &html_escape(&e.message)),
    }
}

fn html_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_challenge_is_rfc_7636s() {
        // RFC 7636, appendix B.
        assert_eq!(
            challenge("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
    }
}
