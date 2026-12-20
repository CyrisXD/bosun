//! Connectors: MCP servers on the web that a person signs in to, and a catalogue of them.
//!
//! A connector is a library MCP server (`McpServer` with a URL) whose `oauth` names tokens kept
//! here, sealed with the vault's key in a table of their own. So no agent and no vault request can
//! read them: Bosun adds the access token on the way, in `/mcp-ext` (see `mcp_ext.rs`), and checks
//! that the server's site is the one the token was given for.
//!
//! Signing in follows the MCP authorization spec (OAuth 2.1): the server's 401 names its
//! protected-resource metadata; that names the authorization server; Bosun registers itself there
//! (dynamic client registration), sends the browser to sign in with PKCE, and takes the code at
//! `/oauth/callback` on this daemon. Tokens are refreshed shortly before they run out, and once
//! more when the server turns one down.

use std::collections::HashMap;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use axum::Router;
use axum::extract::{Query, State};
use axum::response::Html;
use axum::routing::get;
use base64::Engine;
use bosun_proto::*;
use reqwest::Url;
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::db::new_id;
use crate::error::{RpcErr, RpcResult};
use crate::{Daemon, lock};

/// How long a sign-in may take before it has to start again.
const PENDING_MS: i64 = 15 * 60 * 1000;
/// Refresh a token this long before it runs out.
const EARLY_MS: i64 = 60 * 1000;
const REGISTRY: &str = "https://registry.modelcontextprotocol.io/v0/servers";

#[derive(Default)]
pub struct Connectors {
    pending: std::sync::Mutex<HashMap<String, Pending>>,
    /// One refresh at a time, so two calls never spend the same refresh token.
    refreshing: tokio::sync::Mutex<()>,
}

/// A sign-in that waits for the browser to come back, by its `state`.
#[derive(Clone)]
struct Pending {
    name: String,
    url: String,
    item_id: Option<String>,
    bot_ids: Vec<String>,
    token_url: String,
    client_id: String,
    client_secret: Option<String>,
    verifier: String,
    redirect: String,
    resource: String,
    at: i64,
}

/// What is sealed for a connector.
#[derive(Serialize, Deserialize, Clone)]
pub struct Token {
    access: String,
    #[serde(default)]
    refresh: Option<String>,
    /// Milliseconds since the epoch; `None` when the service did not say.
    #[serde(default)]
    expires_at: Option<i64>,
    token_url: String,
    client_id: String,
    #[serde(default)]
    client_secret: Option<String>,
    /// The MCP server it was given for. It is only ever sent to that site.
    resource: String,
}

struct Known {
    id: &'static str,
    name: &'static str,
    description: &'static str,
    url: &'static str,
    auth: &'static str,
    site: &'static str,
    help: &'static str,
}

/// Services checked to sign in with one click (they register Bosun themselves), and a few that
/// take a key instead.
const CATALOG: &[Known] = &[
    k("linear", "Linear", "Issues, projects and cycles.", "https://mcp.linear.app/mcp", "linear.app"),
    k(
        "notion",
        "Notion",
        "Pages, databases and search in a workspace.",
        "https://mcp.notion.com/mcp",
        "notion.so",
    ),
    k(
        "atlassian",
        "Jira & Confluence",
        "Atlassian issues, boards and wiki pages.",
        "https://mcp.atlassian.com/v1/mcp",
        "atlassian.com",
    ),
    k("sentry", "Sentry", "Errors, issues and releases.", "https://mcp.sentry.dev/mcp", "sentry.io"),
    k("vercel", "Vercel", "Projects, deployments and their logs.", "https://mcp.vercel.com", "vercel.com"),
    k("supabase", "Supabase", "Databases, tables and SQL.", "https://mcp.supabase.com/mcp", "supabase.com"),
    k("stripe", "Stripe", "Customers, payments and the Stripe docs.", "https://mcp.stripe.com", "stripe.com"),
    k("canva", "Canva", "Designs and brand assets.", "https://mcp.canva.com/mcp", "canva.com"),
    k("monday", "monday.com", "Boards, items and updates.", "https://mcp.monday.com/mcp", "monday.com"),
    k("intercom", "Intercom", "Conversations and contacts.", "https://mcp.intercom.com/mcp", "intercom.com"),
    k(
        "zapier",
        "Zapier",
        "Actions in thousands of apps.",
        "https://mcp.zapier.com/api/mcp/mcp",
        "zapier.com",
    ),
    k("webflow", "Webflow", "Sites, pages and CMS items.", "https://mcp.webflow.com/mcp", "webflow.com"),
    k("wix", "Wix", "Sites and their business tools.", "https://mcp.wix.com/mcp", "wix.com"),
    k(
        "cloudflare",
        "Cloudflare",
        "Workers, KV, R2 and D1.",
        "https://bindings.mcp.cloudflare.com/mcp",
        "cloudflare.com",
    ),
    k("granola", "Granola", "Meeting notes and transcripts.", "https://mcp.granola.ai/mcp", "granola.ai"),
    Known {
        id: "github",
        name: "GitHub",
        description: "Repositories, issues and pull requests.",
        url: "https://api.githubcopilot.com/mcp/",
        auth: "token",
        site: "github.com",
        help: "A personal access token from github.com/settings/personal-access-tokens.",
    },
    Known {
        id: "huggingface",
        name: "Hugging Face",
        description: "Models, datasets and Spaces.",
        url: "https://huggingface.co/mcp",
        auth: "none",
        site: "huggingface.co",
        help: "",
    },
];

const fn k(
    id: &'static str,
    name: &'static str,
    description: &'static str,
    url: &'static str,
    site: &'static str,
) -> Known {
    Known { id, name, description, url, auth: "oauth", site, help: "" }
}

/// For discovery: a few redirects are fine. Token calls follow none (see `plain`).
fn http() -> &'static reqwest::Client {
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    CLIENT.get_or_init(|| {
        reqwest::Client::builder()
            .timeout(Duration::from_secs(15))
            // A few redirects, never from a public address to a private one (this machine's
            // network is not for a server from the registry to point the daemon at).
            .redirect(reqwest::redirect::Policy::custom(|a| {
                let private = |u: &Url| {
                    let h = u.host_str().unwrap_or("").trim_start_matches('[').trim_end_matches(']');
                    match h.parse::<std::net::IpAddr>() {
                        Ok(ip) => !crate::egress::is_public(ip),
                        Err(_) => h.is_empty() || h == "localhost" || h.ends_with(".localhost"),
                    }
                };
                // A name that is public to read but points at a private address counts as
                // private too, and a public server sends the daemon on to https only.
                let lands_private = |u: &Url| {
                    use std::net::ToSocketAddrs;
                    let h = u.host_str().unwrap_or("").trim_start_matches('[').trim_end_matches(']');
                    private(u)
                        || u.scheme() != "https"
                        || (h, u.port_or_known_default().unwrap_or(443))
                            .to_socket_addrs()
                            .map(|mut all| all.any(|s| !crate::egress::is_public(s.ip())))
                            .unwrap_or(true)
                };
                let first_public = a.previous().first().is_some_and(|u| !private(u));
                if a.previous().len() >= 3 || (first_public && lands_private(a.url())) {
                    a.stop()
                } else {
                    a.follow()
                }
            }))
            .user_agent(format!("Bosun/{}", crate::VERSION))
            .build()
            .unwrap_or_default()
    })
}

fn plain() -> &'static reqwest::Client {
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    CLIENT.get_or_init(|| {
        reqwest::Client::builder()
            .timeout(Duration::from_secs(20))
            .redirect(reqwest::redirect::Policy::none())
            .user_agent(format!("Bosun/{}", crate::VERSION))
            .build()
            .unwrap_or_default()
    })
}

fn b64(bytes: &[u8]) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}

fn random_text() -> RpcResult<String> {
    let mut buf = [0u8; 32];
    getrandom::fill(&mut buf).map_err(|e| RpcErr::internal(format!("no random bytes: {e}")))?;
    Ok(b64(&buf))
}

/// `a=1&b=2`, encoded.
fn form(pairs: &[(&str, &str)]) -> String {
    let mut u = Url::parse("http://x/").expect("a fixed URL");
    u.query_pairs_mut().extend_pairs(pairs);
    u.query().unwrap_or_default().to_string()
}

/// One parameter of a `WWW-Authenticate` header.
fn auth_param(header: &str, key: &str) -> Option<String> {
    let at = header.find(&format!("{key}=\""))? + key.len() + 2;
    let end = header[at..].find('"')?;
    Some(header[at..at + end].to_string())
}

fn origin(u: &str) -> Option<String> {
    Url::parse(u).ok().map(|u| u.origin().ascii_serialization())
}

/// Endpoints must be https, except on this machine (a server a test or the owner runs here).
fn endpoint_ok(u: &str) -> Result<(), String> {
    let url = Url::parse(u).map_err(|_| format!("{u} is not an address"))?;
    let local = matches!(url.host_str(), Some("127.0.0.1" | "localhost" | "[::1]" | "::1"));
    if url.scheme() == "https" || (url.scheme() == "http" && local) {
        Ok(())
    } else {
        Err(format!("{u} is not https"))
    }
}

/// A plain name for a server: letters, digits and dashes.
pub fn plain_name(raw: &str) -> String {
    let mut out = String::new();
    for c in raw.trim().to_lowercase().chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    let out: String = out.trim_end_matches('-').chars().take(40).collect();
    let out = out.trim_end_matches('-').to_string();
    if out.is_empty() || out == "bosun" { "connector".into() } else { out }
}

/// An address discovery may call: https (or http on this machine), and, unless the server
/// itself is on a private network, on public addresses only.
async fn reachable(u: &str, private_ok: bool) -> bool {
    if endpoint_ok(u).is_err() {
        return false;
    }
    if private_ok {
        return true;
    }
    let Ok(url) = Url::parse(u) else { return false };
    let (Some(host), Some(port)) = (url.host_str(), url.port_or_known_default()) else { return false };
    let host = host.trim_start_matches('[').trim_end_matches(']').to_string();
    match tokio::net::lookup_host((host.as_str(), port)).await {
        Ok(addrs) => {
            let addrs: Vec<_> = addrs.collect();
            !addrs.is_empty() && addrs.iter().all(|a| crate::egress::is_public(a.ip()))
        }
        Err(_) => false,
    }
}

async fn get_json(u: &str) -> Option<Value> {
    let res = http().get(u).header("accept", "application/json").send().await.ok()?;
    if !res.status().is_success() {
        return None;
    }
    res.json::<Value>().await.ok().filter(Value::is_object)
}

/// Where to sign in for a server, found from what the server says.
struct AuthServer {
    authorize: String,
    token: String,
    register: Option<String>,
    scope: Option<String>,
    resource: String,
}

/// `None`: the server answers without a sign-in.
async fn discover(url: &str) -> Result<Option<AuthServer>, String> {
    let init = json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
        "protocolVersion": "2025-06-18", "capabilities": {},
        "clientInfo": { "name": "bosun", "version": crate::VERSION } } });
    let res = http()
        .post(url)
        .header("accept", "application/json, text/event-stream")
        .json(&init)
        .send()
        .await
        .map_err(|e| format!("could not reach {url}: {}", e.without_url()))?;
    let status = res.status();
    if status.is_success() {
        return Ok(None);
    }
    if status != reqwest::StatusCode::UNAUTHORIZED && status != reqwest::StatusCode::FORBIDDEN {
        return Err(format!("{url} answered {status}"));
    }
    let www = res.headers().get("www-authenticate").and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
    let base = origin(url).ok_or_else(|| format!("{url} is not an address"))?;
    let path = Url::parse(url).map(|u| u.path().trim_end_matches('/').to_string()).unwrap_or_default();
    // A server on a private network (the owner's own) may sign in on one; a public one may
    // not point the daemon at private addresses.
    let private_ok = !reachable(url, false).await;
    let prm = match auth_param(&www, "resource_metadata") {
        // The server names where its metadata is: only an address the daemon may call.
        Some(m) if reachable(&m, private_ok).await => get_json(&m).await,
        Some(_) => None,
        None => match get_json(&format!("{base}/.well-known/oauth-protected-resource{path}")).await {
            Some(v) => Some(v),
            None => get_json(&format!("{base}/.well-known/oauth-protected-resource")).await,
        },
    };
    let prm = prm.unwrap_or(Value::Null);
    let issuer = prm["authorization_servers"][0].as_str().unwrap_or(&base).trim_end_matches('/').to_string();
    // The resource must be this server (the spec says so); anything else is ignored for its address.
    let resource = prm["resource"]
        .as_str()
        .filter(|r| origin(r).is_some() && origin(r) == origin(url))
        .unwrap_or(url)
        .to_string();
    let scope = auth_param(&www, "scope").or_else(|| {
        let list: Vec<&str> = prm["scopes_supported"]
            .as_array()
            .map(|a| a.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();
        (!list.is_empty()).then(|| list.join(" "))
    });
    if !reachable(&issuer, private_ok).await {
        return Err(format!("{url} names a sign-in server Bosun may not call: {issuer}"));
    }
    let (iss_base, iss_path) = match Url::parse(&issuer) {
        Ok(u) => (u.origin().ascii_serialization(), u.path().trim_end_matches('/').to_string()),
        Err(_) => return Err(format!("{url} names a sign-in server that is not an address")),
    };
    let mut meta = None;
    for m in [
        format!("{iss_base}/.well-known/oauth-authorization-server{iss_path}"),
        format!("{iss_base}/.well-known/openid-configuration{iss_path}"),
        format!("{issuer}/.well-known/openid-configuration"),
    ] {
        if let Some(v) = get_json(&m).await {
            meta = Some(v);
            break;
        }
    }
    let found = match meta {
        Some(m) => AuthServer {
            authorize: m["authorization_endpoint"].as_str().unwrap_or_default().to_string(),
            token: m["token_endpoint"].as_str().unwrap_or_default().to_string(),
            register: m["registration_endpoint"].as_str().map(str::to_string),
            scope,
            resource,
        },
        // The 2025-03 spec's defaults, for a server that signs in on its own site.
        None if iss_base == base => AuthServer {
            authorize: format!("{base}/authorize"),
            token: format!("{base}/token"),
            register: Some(format!("{base}/register")),
            scope,
            resource,
        },
        None => {
            return Err(format!("{url} wants a sign-in, but its sign-in server says nothing about itself"));
        }
    };
    if found.authorize.is_empty() || found.token.is_empty() {
        return Err(format!("{url}'s sign-in server gives no sign-in address"));
    }
    endpoint_ok(&found.authorize)?;
    endpoint_ok(&found.token)?;
    if !reachable(&found.token, private_ok).await {
        return Err(format!("{url}'s sign-in server gives a token address Bosun may not call"));
    }
    if let Some(r) = &found.register {
        endpoint_ok(r)?;
        // Signing up posts to it: the same rule as the token address.
        if !reachable(r, private_ok).await {
            return Err(format!("{url}'s sign-in server gives a sign-up address Bosun may not call"));
        }
    }
    Ok(Some(found))
}

/// The answer to a token request.
#[derive(Deserialize)]
struct TokenAnswer {
    access_token: String,
    #[serde(default)]
    refresh_token: Option<String>,
    #[serde(default)]
    expires_in: Option<i64>,
}

async fn token_call(token_url: &str, pairs: &[(&str, &str)]) -> Result<TokenAnswer, String> {
    let res = plain()
        .post(token_url)
        .header("content-type", "application/x-www-form-urlencoded")
        .header("accept", "application/json")
        .body(form(pairs))
        .send()
        .await
        .map_err(|e| format!("the sign-in server did not answer: {}", e.without_url()))?;
    let status = res.status();
    let text = res.text().await.unwrap_or_default();
    if !status.is_success() {
        let why = serde_json::from_str::<Value>(&text)
            .ok()
            .and_then(|v| v["error_description"].as_str().or(v["error"].as_str()).map(str::to_string))
            .unwrap_or_else(|| format!("HTTP {}", status.as_u16()));
        return Err(format!("the sign-in server said no: {why}"));
    }
    serde_json::from_str(&text).map_err(|_| "the sign-in server's answer has no access token".to_string())
}

fn page(title: &str, text: &str) -> Html<String> {
    let esc = |s: &str| s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    Html(format!(
        "<!doctype html><meta charset=utf-8><title>{t}</title>\
         <body style=\"font:15px -apple-system,system-ui,sans-serif;background:#0d0f12;color:#e6e8eb;\
         display:grid;place-items:center;height:90vh;margin:0\"><div style=\"max-width:420px\">\
         <h2 style=\"font-weight:600\">{t}</h2><p style=\"color:#9aa0a8\">{x}</p></div>",
        t = esc(title),
        x = esc(text)
    ))
}

pub fn routes() -> Router<Arc<Daemon>> {
    Router::new().route("/oauth/callback", get(callback))
}

#[derive(Deserialize)]
struct Back {
    #[serde(default)]
    code: Option<String>,
    #[serde(default)]
    state: Option<String>,
    #[serde(default)]
    error: Option<String>,
    #[serde(default)]
    error_description: Option<String>,
}

async fn callback(State(d): State<Arc<Daemon>>, Query(b): Query<Back>) -> Html<String> {
    match d.connector_back(b).await {
        Ok(item) => page(
            &format!("{} is connected", item.name),
            "You can close this tab and go back to Bosun. Pick which agents use it there.",
        ),
        Err(e) => page("Not connected", &e.message),
    }
}

impl Daemon {
    fn token_table(&self) -> RpcResult<()> {
        self.db.with(|c| {
            c.execute_batch(
                "CREATE TABLE IF NOT EXISTS oauth_tokens (id TEXT PRIMARY KEY, sealed BLOB NOT NULL);",
            )
        })
    }

    pub fn oauth_token(&self, key: &str) -> RpcResult<Token> {
        self.token_table()?;
        let sealed: Option<Vec<u8>> = self.db.with(|c| {
            c.query_row("SELECT sealed FROM oauth_tokens WHERE id = ?1", [key], |r| r.get(0)).optional()
        })?;
        let sealed = sealed.ok_or_else(|| RpcErr::invalid("this connector is signed out: sign in again"))?;
        let plain = crate::vault::open(&self.vault_key()?, key.as_bytes(), &sealed)?;
        serde_json::from_slice(&plain).map_err(RpcErr::internal)
    }

    fn oauth_put(&self, key: &str, t: &Token) -> RpcResult<()> {
        self.token_table()?;
        let plain = serde_json::to_vec(t).map_err(RpcErr::internal)?;
        let sealed = crate::vault::seal(&self.vault_key()?, key.as_bytes(), &plain)?;
        self.db.with(|c| {
            c.execute(
                "INSERT INTO oauth_tokens (id, sealed) VALUES (?1, ?2) ON CONFLICT(id) DO UPDATE SET sealed = ?2",
                params![key, sealed],
            )
        })?;
        Ok(())
    }

    pub fn oauth_drop(&self, key: &str) {
        let _ = self.token_table();
        let _ = self.db.with(|c| c.execute("DELETE FROM oauth_tokens WHERE id = ?1", [key]));
    }

    /// The `Authorization` value for a connector, only when the server is on the site the token
    /// was given for.
    pub fn oauth_header(&self, m: &McpServer) -> RpcResult<String> {
        let t = self.oauth_token(&m.oauth)?;
        if origin(&m.url).is_none() || origin(&m.url) != origin(&t.resource) {
            return Err(RpcErr::invalid(format!(
                "{}: its sign-in is for {}, not for this address",
                m.name, t.resource
            )));
        }
        Ok(format!("Bearer {}", t.access))
    }

    /// Refresh a connector's token when it runs out soon, or (`force`) when the server turned it
    /// down.
    pub async fn oauth_fresh(&self, key: &str, force: bool) -> RpcResult<()> {
        // Most calls find the token good: they don't wait behind another connector's refresh.
        if !force && self.oauth_token(key)?.expires_at.is_none_or(|e| e - EARLY_MS > self.now()) {
            return Ok(());
        }
        let _one = self.connectors.refreshing.lock().await;
        let mut t = self.oauth_token(key)?;
        let now = self.now();
        if !force && t.expires_at.is_none_or(|e| e - EARLY_MS > now) {
            return Ok(());
        }
        let Some(refresh) = t.refresh.clone() else {
            return Err(RpcErr::invalid("this connector's sign-in ran out: sign in again"));
        };
        let mut pairs = vec![
            ("grant_type", "refresh_token"),
            ("refresh_token", refresh.as_str()),
            ("client_id", t.client_id.as_str()),
            ("resource", t.resource.as_str()),
        ];
        let secret = t.client_secret.clone().unwrap_or_default();
        if !secret.is_empty() {
            pairs.push(("client_secret", secret.as_str()));
        }
        let a = token_call(&t.token_url, &pairs)
            .await
            .map_err(|e| RpcErr::invalid(format!("{e}. Sign in again.")))?;
        t.access = a.access_token;
        if a.refresh_token.is_some() {
            t.refresh = a.refresh_token;
        }
        t.expires_at = a.expires_in.map(|s| now + s * 1000);
        self.oauth_put(key, &t)?;
        Ok(())
    }

    /// The catalogue, each marked with the library item already set up for its address.
    pub fn connector_catalog(&self) -> RpcResult<Vec<ConnectorEntry>> {
        let items = self.library_items()?;
        let have = |url: &str| {
            items
                .iter()
                .find(|i| {
                    i.mcp.as_ref().is_some_and(|m| m.url.trim_end_matches('/') == url.trim_end_matches('/'))
                })
                .map(|i| i.id.clone())
        };
        Ok(CATALOG
            .iter()
            .map(|c| ConnectorEntry {
                id: c.id.into(),
                name: c.name.into(),
                description: c.description.into(),
                url: c.url.into(),
                auth: c.auth.into(),
                help: c.help.into(),
                header: if c.auth == "token" { "Authorization".into() } else { String::new() },
                prefix: if c.auth == "token" { "Bearer ".into() } else { String::new() },
                site: c.site.into(),
                item_id: have(c.url),
            })
            .collect())
    }

    /// Remote servers in the official MCP Registry that match `query`.
    pub async fn connector_search(&self, query: &str) -> RpcResult<Vec<ConnectorEntry>> {
        let q = query.trim();
        if q.is_empty() {
            return Ok(vec![]);
        }
        let mut u = Url::parse(REGISTRY).map_err(RpcErr::internal)?;
        u.query_pairs_mut()
            .append_pair("search", q)
            .append_pair("limit", "60")
            .append_pair("version", "latest");
        let v = get_json(u.as_str())
            .await
            .ok_or_else(|| RpcErr::invalid("the MCP Registry did not answer; try again"))?;
        let mut out: Vec<ConnectorEntry> = vec![];
        for s in v["servers"].as_array().into_iter().flatten() {
            let s = &s["server"];
            let Some(remote) = s["remotes"].as_array().into_iter().flatten().find(|r| {
                r["type"] == "streamable-http" && r["url"].as_str().is_some_and(|u| endpoint_ok(u).is_ok())
            }) else {
                continue;
            };
            let url = remote["url"].as_str().unwrap_or_default().to_string();
            // A URL with a {placeholder} needs setting up by hand.
            if url.contains('{') || out.iter().any(|o| o.url == url) {
                continue;
            }
            let secret = remote["headers"]
                .as_array()
                .into_iter()
                .flatten()
                .find(|h| h["isRequired"] == true && h["isSecret"] == true);
            let (auth, header, prefix, help) = match secret {
                Some(h) => {
                    let value = h["value"].as_str().unwrap_or("");
                    let prefix = value.split('{').next().unwrap_or("").to_string();
                    (
                        "token",
                        h["name"].as_str().unwrap_or("Authorization").to_string(),
                        prefix,
                        h["description"].as_str().unwrap_or("").to_string(),
                    )
                }
                None => ("", String::new(), String::new(), String::new()),
            };
            let id = s["name"].as_str().unwrap_or_default().to_string();
            let title = s["title"].as_str().filter(|t| !t.trim().is_empty()).unwrap_or(&id);
            out.push(ConnectorEntry {
                name: title.to_string(),
                description: s["description"].as_str().unwrap_or("").chars().take(160).collect(),
                site: s["websiteUrl"].as_str().unwrap_or("").to_string(),
                auth: auth.into(),
                help,
                header,
                prefix,
                item_id: None,
                url,
                id,
            });
            if out.len() >= 30 {
                break;
            }
        }
        let have = self.connector_catalog()?;
        let items = self.library_items()?;
        for e in &mut out {
            e.item_id = items
                .iter()
                .find(|i| {
                    i.mcp.as_ref().is_some_and(|m| m.url.trim_end_matches('/') == e.url.trim_end_matches('/'))
                })
                .map(|i| i.id.clone());
        }
        // The catalogue's own entries say more (how they sign in): drop registry copies of them.
        out.retain(|e| !have.iter().any(|c| c.url.trim_end_matches('/') == e.url.trim_end_matches('/')));
        Ok(out)
    }

    /// Start connecting a server: add it at once when it needs no sign-in, or give the page to
    /// sign in on. `item_id`: sign an existing server in again.
    pub async fn connector_connect(
        self: &Arc<Self>,
        url: &str,
        name: &str,
        item_id: Option<String>,
        bot_ids: Vec<String>,
        client: Option<(String, Option<String>)>,
    ) -> RpcResult<ConnectorStart> {
        let items = self.library_items()?;
        // The same address again is the same connector: sign it in again.
        let item_id = item_id.or_else(|| {
            items
                .iter()
                .find(|i| {
                    i.mcp.as_ref().is_some_and(|m| {
                        m.headers.is_empty()
                            && m.url.trim_end_matches('/') == url.trim().trim_end_matches('/')
                    })
                })
                .map(|i| i.id.clone())
        });
        let (url, name) = match &item_id {
            Some(id) => {
                let item = self.library_item(id)?;
                let m = item.mcp.ok_or_else(|| RpcErr::invalid("that is not an MCP server"))?;
                if m.url.is_empty() {
                    return Err(RpcErr::invalid("only a server with a URL signs in"));
                }
                (m.url, m.name)
            }
            None => (url.trim().to_string(), plain_name(if name.trim().is_empty() { url } else { name })),
        };
        endpoint_ok(&url).map_err(RpcErr::invalid)?;
        let Some(asv) = discover(&url).await.map_err(RpcErr::invalid)? else {
            let item = match item_id {
                Some(id) => self.library_item(&id)?,
                None => {
                    let server = McpServer {
                        name,
                        url,
                        enabled: true,
                        command: String::new(),
                        headers: vec![],
                        env: vec![],
                        oauth: String::new(),
                    };
                    self.library_mcp_add(server, &bot_ids, true)?.0
                }
            };
            let _ = self.library_mcp_test(&item.id).await;
            return Ok(ConnectorStart {
                item: Some(self.library_item(&item.id)?),
                auth_url: String::new(),
                redirect: String::new(),
            });
        };
        let redirect = format!("http://{}/oauth/callback", self.local_addr());
        let (client_id, client_secret) = match client.filter(|(id, _)| !id.trim().is_empty()) {
            Some((id, secret)) => (id.trim().to_string(), secret.filter(|s| !s.is_empty())),
            None => {
                let Some(register) = &asv.register else {
                    return Err(RpcErr::invalid(format!(
                        "{name} doesn't let apps sign up by themselves. Add it with a key instead, or give Bosun a client ID from its developer settings."
                    )));
                };
                let res = plain()
                    .post(register)
                    .json(&json!({
                        "client_name": "Bosun",
                        "redirect_uris": [redirect],
                        "grant_types": ["authorization_code", "refresh_token"],
                        "response_types": ["code"],
                        "token_endpoint_auth_method": "none",
                        "application_type": "native",
                    }))
                    .send()
                    .await
                    .map_err(|e| {
                        RpcErr::invalid(format!(
                            "{name}'s sign-in server did not answer: {}",
                            e.without_url()
                        ))
                    })?;
                let status = res.status();
                let v: Value = res.json().await.unwrap_or(Value::Null);
                let Some(id) = v["client_id"].as_str().filter(|_| status.is_success()) else {
                    let why = v["error_description"].as_str().or(v["error"].as_str()).unwrap_or("");
                    return Err(RpcErr::invalid(format!(
                        "{name} would not let Bosun sign up (HTTP {}{}{why})",
                        status.as_u16(),
                        if why.is_empty() { "" } else { ": " }
                    )));
                };
                (id.to_string(), v["client_secret"].as_str().map(str::to_string))
            }
        };
        let verifier = random_text()?;
        let state = random_text()?;
        let challenge = b64(&Sha256::digest(verifier.as_bytes()));
        let mut auth = Url::parse(&asv.authorize).map_err(|_| RpcErr::invalid("a bad sign-in address"))?;
        {
            let mut q = auth.query_pairs_mut();
            q.append_pair("response_type", "code")
                .append_pair("client_id", &client_id)
                .append_pair("redirect_uri", &redirect)
                .append_pair("code_challenge", &challenge)
                .append_pair("code_challenge_method", "S256")
                .append_pair("state", &state)
                .append_pair("resource", &asv.resource);
            if let Some(s) = &asv.scope {
                q.append_pair("scope", s);
            }
        }
        let now = self.now();
        let mut pending = lock(&self.connectors.pending);
        pending.retain(|_, p| now - p.at < PENDING_MS);
        pending.insert(
            state,
            Pending {
                name,
                url,
                item_id,
                bot_ids,
                token_url: asv.token,
                client_id,
                client_secret,
                verifier,
                redirect: redirect.clone(),
                resource: asv.resource,
                at: now,
            },
        );
        Ok(ConnectorStart { auth_url: auth.to_string(), redirect, item: None })
    }

    /// Finish with the address the browser ended up on, for a browser on another machine.
    pub async fn connector_finish(self: &Arc<Self>, address: &str) -> RpcResult<LibraryItem> {
        let u = Url::parse(address.trim())
            .map_err(|_| RpcErr::invalid("paste the whole address from the browser's address bar"))?;
        let get = |k: &str| u.query_pairs().find(|(n, _)| n == k).map(|(_, v)| v.to_string());
        self.connector_back(Back {
            code: get("code"),
            state: get("state"),
            error: get("error"),
            error_description: get("error_description"),
        })
        .await
    }

    async fn connector_back(self: &Arc<Self>, b: Back) -> RpcResult<LibraryItem> {
        let state = b.state.unwrap_or_default();
        let p = lock(&self.connectors.pending).remove(&state);
        let Some(p) = p.filter(|p| self.now() - p.at < PENDING_MS) else {
            return Err(RpcErr::invalid("this sign-in is unknown or too old: start it again in Bosun"));
        };
        if let Some(e) = b.error {
            return Err(RpcErr::invalid(match b.error_description {
                Some(d) => format!("{} said no: {d}", p.name),
                None if e == "access_denied" => format!("{} was not allowed.", p.name),
                None => format!("{} said no: {e}", p.name),
            }));
        }
        let code =
            b.code.filter(|c| !c.is_empty()).ok_or_else(|| RpcErr::invalid("the sign-in gave no code"))?;
        let mut pairs = vec![
            ("grant_type", "authorization_code"),
            ("code", code.as_str()),
            ("redirect_uri", p.redirect.as_str()),
            ("client_id", p.client_id.as_str()),
            ("code_verifier", p.verifier.as_str()),
            ("resource", p.resource.as_str()),
        ];
        let secret = p.client_secret.clone().unwrap_or_default();
        if !secret.is_empty() {
            pairs.push(("client_secret", secret.as_str()));
        }
        let a = token_call(&p.token_url, &pairs).await.map_err(RpcErr::invalid)?;
        let old = match &p.item_id {
            Some(id) => self.library_item(id)?.mcp.map(|m| m.oauth).unwrap_or_default(),
            None => String::new(),
        };
        let key = if old.is_empty() { new_id("oauth") } else { old };
        let token = Token {
            access: a.access_token,
            refresh: a.refresh_token,
            expires_at: a.expires_in.map(|s| self.now() + s * 1000),
            token_url: p.token_url.clone(),
            client_id: p.client_id.clone(),
            client_secret: p.client_secret.clone(),
            // Kept as the server's own address: the token only ever goes to its site.
            resource: p.url.clone(),
        };
        {
            // A refresh under way would write the old grant over this new one when it ends.
            let _one = self.connectors.refreshing.lock().await;
            self.oauth_put(&key, &token)?;
        }
        let item = match &p.item_id {
            Some(id) => {
                let mut m = self.library_item(id)?.mcp.ok_or_else(|| RpcErr::invalid("not an MCP server"))?;
                m.oauth = key;
                self.library_mcp_update(id, m)?
            }
            None => {
                let server = McpServer {
                    name: p.name.clone(),
                    url: p.url.clone(),
                    oauth: key,
                    enabled: true,
                    command: String::new(),
                    headers: vec![],
                    env: vec![],
                };
                self.library_mcp_add(server, &p.bot_ids, true)?.0
            }
        };
        let _ = self.library_mcp_test(&item.id).await;
        self.library_item(&item.id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_www_authenticate() {
        let h = r#"Bearer realm="OAuth", resource_metadata="https://x.dev/.well-known/oauth-protected-resource/mcp", scope="read write""#;
        assert_eq!(
            auth_param(h, "resource_metadata").as_deref(),
            Some("https://x.dev/.well-known/oauth-protected-resource/mcp")
        );
        assert_eq!(auth_param(h, "scope").as_deref(), Some("read write"));
        assert_eq!(auth_param(h, "error"), None);
    }

    #[test]
    fn names_and_endpoints() {
        assert_eq!(plain_name("Jira & Confluence"), "jira-confluence");
        assert_eq!(plain_name("  "), "connector");
        assert_eq!(plain_name("Bosun"), "connector");
        assert!(endpoint_ok("https://a.dev/token").is_ok());
        assert!(endpoint_ok("http://127.0.0.1:9/token").is_ok());
        assert!(endpoint_ok("http://a.dev/token").is_err());
        assert_eq!(form(&[("a", "x y"), ("b", "&")]), "a=x+y&b=%26");
    }

    #[test]
    fn the_catalogue_is_well_formed() {
        let mut ids = std::collections::HashSet::new();
        for c in CATALOG {
            assert!(ids.insert(c.id), "{} twice", c.id);
            assert!(endpoint_ok(c.url).is_ok(), "{}", c.url);
            assert!(matches!(c.auth, "oauth" | "token" | "none"));
            assert_eq!(plain_name(c.id), c.id);
        }
    }
}
