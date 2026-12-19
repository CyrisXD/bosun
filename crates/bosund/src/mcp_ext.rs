//! Other MCP servers a bot uses, with their headers and environment variables.
//!
//! A URL server with headers is not given to the agent as it is: the agent gets
//! `/mcp-ext/<turn token>/<name>` on this daemon, and the request goes on to the server here, with
//! the headers added. So a token kept in the vault never reaches the agent, the same way an API
//! account's key never does (see `proxy.rs`). A command server's variables are given to the
//! agent's MCP config for that one turn, since the agent starts the program itself.

use std::sync::{Arc, OnceLock};

use axum::Router;
use axum::body::{Body, Bytes};
use axum::extract::{Path, RawQuery, State};
use axum::http::{HeaderMap, Method, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::any;
use bosun_proto::{McpServer, McpVar};

use crate::error::{RpcErr, RpcResult};
use crate::vault::Secret;
use crate::{Daemon, lock};

pub fn routes() -> Router<Arc<Daemon>> {
    Router::new().route("/mcp-ext/{token}/{name}", any(forward))
}

/// One client for every forwarded call, with no overall timeout: an MCP server may keep an
/// event stream open for as long as the turn runs.
fn http() -> &'static reqwest::Client {
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    CLIENT.get_or_init(|| {
        reqwest::Client::builder()
            .connect_timeout(std::time::Duration::from_secs(10))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .unwrap_or_default()
    })
}

/// A header name as HTTP allows it.
fn header_name_ok(n: &str) -> bool {
    !n.is_empty() && n.bytes().all(|b| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b))
}

/// An environment variable name a shell takes.
fn env_name_ok(n: &str) -> bool {
    !n.is_empty()
        && !n.starts_with(|c: char| c.is_ascii_digit())
        && n.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

/// The agent's request headers that go on to the server. Anything else (its own
/// `Authorization`, cookies, proxy headers) stays here.
const PASS_IN: &[&str] =
    &["accept", "content-type", "mcp-session-id", "mcp-protocol-version", "last-event-id", "user-agent"];
/// The server's answer headers that come back to the agent. No cookies.
const PASS_OUT: &[&str] = &["content-type", "mcp-session-id", "cache-control", "www-authenticate"];

/// The origin a command server's secret is kept under in the vault. It names no real site, so
/// the secret can never be sent anywhere by the vault's other paths, and only this server uses it.
pub fn env_origin(server: &str) -> String {
    format!("https://{}.mcp-env.invalid", server.to_ascii_lowercase())
}

/// May this vault entry fill a header or variable of `m`? A header's key only goes to the
/// entry's own origin (the vault's rule everywhere); a variable's key only to the server it was
/// kept for.
fn entry_allowed(entry: &bosun_proto::VaultEntry, m: &McpServer, is_header: bool) -> Result<(), String> {
    if entry.kind != "api_key" {
        return Err(format!("{}: {} must be an API key", m.name, entry.name));
    }
    let ok = if is_header {
        reqwest::Url::parse(&m.url).is_ok_and(|u| crate::vault::origin_allows(entry, &u))
    } else {
        entry.origin == env_origin(&m.name)
    };
    if ok {
        Ok(())
    } else {
        Err(format!(
            "{}: the vault entry {} is kept for {}, not for this server. Type the secret again.",
            m.name, entry.name, entry.origin
        ))
    }
}

impl Daemon {
    /// Check a server's headers and variables before they are stored.
    pub fn check_mcp_vars(&self, m: &mut McpServer) -> RpcResult<()> {
        let mut vault_rows = vec![];
        for (list, is_header) in [(&mut m.headers, true), (&mut m.env, false)] {
            list.retain(|v| !(v.name.trim().is_empty() && v.value.trim().is_empty() && v.vault.is_empty()));
            let mut seen = std::collections::HashSet::new();
            for v in list.iter_mut() {
                v.name = v.name.trim().to_string();
                let ok = if is_header { header_name_ok(&v.name) } else { env_name_ok(&v.name) };
                if !ok {
                    let what = if is_header { "a header name" } else { "an environment variable name" };
                    return Err(RpcErr::invalid(format!("{}: {:?} is not {what}", m.name, v.name)));
                }
                if !seen.insert(v.name.to_ascii_lowercase()) {
                    return Err(RpcErr::invalid(format!("{}: {} is there twice", m.name, v.name)));
                }
                if v.value.contains(['\r', '\n']) {
                    return Err(RpcErr::invalid(format!("{}: {} has a line break in it", m.name, v.name)));
                }
                if !v.vault.is_empty() {
                    v.value.clear();
                    let row = self.vault_find(&v.vault).map_err(RpcErr::invalid)?;
                    v.vault = row.entry.id.clone();
                    vault_rows.push((row.entry, is_header));
                }
            }
            if is_header && !list.is_empty() && m.url.is_empty() {
                return Err(RpcErr::invalid(format!("{}: headers are for a URL server", m.name)));
            }
        }
        for (entry, is_header) in vault_rows {
            entry_allowed(&entry, m, is_header).map_err(RpcErr::invalid)?;
        }
        Ok(())
    }

    /// A variable's value, from the vault when it is kept there.
    fn mcp_value(&self, m: &McpServer, v: &McpVar, is_header: bool) -> RpcResult<String> {
        if v.vault.is_empty() {
            return Ok(v.value.clone());
        }
        let row = self.vault_find(&v.vault).map_err(RpcErr::invalid)?;
        // Checked again on use: a stored setting is not trusted to still match.
        entry_allowed(&row.entry, m, is_header).map_err(RpcErr::invalid)?;
        match self.vault_secret(&row)? {
            Secret::ApiKey { value, .. } => {
                // A command server's env is in the agent's reach: what it repeats is hidden.
                self.vault_note_used([value.clone()]);
                Ok(value)
            }
            _ => Err(RpcErr::invalid(format!("the vault entry {} is not an API key", row.entry.name))),
        }
    }

    /// A server with every value filled in, for a test from the settings page.
    pub fn mcp_resolved(&self, m: &McpServer) -> RpcResult<McpServer> {
        let fill = |list: &[McpVar], is_header: bool| -> RpcResult<Vec<McpVar>> {
            list.iter()
                .filter(|v| !v.name.trim().is_empty())
                .map(|v| {
                    let value = self.mcp_value(m, v, is_header)?;
                    Ok(McpVar { name: v.name.trim().into(), value, vault: String::new() })
                })
                .collect()
        };
        let mut headers = fill(&m.headers, true)?;
        // A connector: its access token, only for the site it was given for.
        if !m.oauth.is_empty() && !headers.iter().any(|h| h.name.eq_ignore_ascii_case("authorization")) {
            let value = self.oauth_header(m)?;
            headers.push(McpVar { name: "Authorization".into(), value, vault: String::new() });
        }
        Ok(McpServer { headers, env: fill(&m.env, false)?, ..m.clone() })
    }

    /// The servers as one turn's agent gets them: a URL server with headers points at this
    /// daemon, and a command server's variables are filled in. One whose secret is gone is left
    /// out, with a line in the log.
    pub fn mcp_for_turn(&self, servers: &[McpServer], token: &str) -> Vec<McpServer> {
        servers
            .iter()
            .filter(|m| m.enabled)
            .filter_map(|m| {
                let mut out = match self.mcp_resolved(m) {
                    Ok(r) => r,
                    Err(e) => {
                        tracing::warn!("MCP server {} left out: {}", m.name, e.message);
                        return None;
                    }
                };
                if !out.url.is_empty() && !out.headers.is_empty() {
                    out.url = format!("http://{}/mcp-ext/{token}/{}", self.local_addr(), m.name);
                    out.headers.clear();
                }
                Some(out)
            })
            .collect()
    }
}

/// Servers on this machine, for a run that has only the daemon's port of it (a Linux sandbox):
/// they are reached through `/mcp-ext` on this daemon instead.
pub fn local_through(list: Vec<McpServer>, daemon: &str, token: &str) -> Vec<McpServer> {
    list.into_iter()
        .map(|mut m| {
            let local = reqwest::Url::parse(&m.url)
                .ok()
                .is_some_and(|u| matches!(u.host_str(), Some("127.0.0.1" | "localhost" | "[::1]" | "::1")));
            if local && !m.url.contains("/mcp-ext/") {
                m.url = format!("http://{daemon}/mcp-ext/{token}/{}", m.name);
            }
            m
        })
        .collect()
}

fn refuse(status: StatusCode, message: &str) -> Response {
    (status, message.to_string()).into_response()
}

async fn forward(
    State(d): State<Arc<Daemon>>,
    Path((token, name)): Path<(String, String)>,
    axum::extract::ConnectInfo(peer): axum::extract::ConnectInfo<std::net::SocketAddr>,
    method: Method,
    headers: HeaderMap,
    RawQuery(query): RawQuery,
    body: Bytes,
) -> Response {
    if !d.caller_ok(&token, peer).await {
        return refuse(StatusCode::UNAUTHORIZED, "unknown or finished turn");
    }
    let Some(ctx) = lock(&d.turns.mcp).get(&token).cloned() else {
        return refuse(StatusCode::UNAUTHORIZED, "unknown or finished turn");
    };
    let Ok(bot) = d.db.bot(&ctx.bot_id) else { return refuse(StatusCode::NOT_FOUND, "the agent is gone") };
    let servers = d.bot_mcp(&bot.id);
    let Some(server) = servers.iter().find(|m| m.name == name && m.enabled && !m.url.is_empty()) else {
        return refuse(StatusCode::NOT_FOUND, "this agent has no such MCP server");
    };
    let server = server.clone();
    if !server.oauth.is_empty() {
        // A token that runs out soon is renewed first; a failure shows in the call below.
        let _ = d.oauth_fresh(&server.oauth, false).await;
    }
    let query = query.unwrap_or_default();
    let send = |server: McpServer| {
        let (d, method, headers, body, query, name) =
            (d.clone(), method.clone(), headers.clone(), body.clone(), query.clone(), name.clone());
        async move {
            let server = d.mcp_resolved(&server).map_err(|e| refuse(StatusCode::BAD_GATEWAY, &e.message))?;
            let mut out_headers = reqwest::header::HeaderMap::new();
            for (n, v) in &headers {
                if PASS_IN.contains(&n.as_str()) {
                    out_headers.append(n, v.clone());
                }
            }
            // The server's own headers win over anything the agent sent under the same name.
            for h in &server.headers {
                let (Ok(n), Ok(v)) = (
                    reqwest::header::HeaderName::from_bytes(h.name.as_bytes()),
                    reqwest::header::HeaderValue::from_str(&h.value),
                ) else {
                    return Err(refuse(
                        StatusCode::BAD_GATEWAY,
                        &format!("{name}: the header {} is not valid", h.name),
                    ));
                };
                out_headers.insert(n, v);
            }
            http()
                .request(method, with_query(&server.url, &query))
                .body(body)
                .headers(out_headers)
                .send()
                .await
                .map_err(|e| {
                    refuse(StatusCode::BAD_GATEWAY, &format!("could not reach {name}: {}", e.without_url()))
                })
        }
    };
    let mut res = match send(server.clone()).await {
        Ok(r) => r,
        Err(r) => return r,
    };
    // A connector's token turned down: renew it once and try again.
    if res.status() == reqwest::StatusCode::UNAUTHORIZED
        && !server.oauth.is_empty()
        && d.oauth_fresh(&server.oauth, true).await.is_ok()
    {
        res = match send(server.clone()).await {
            Ok(r) => r,
            Err(r) => return r,
        };
    }
    let mut out = Response::builder().status(res.status());
    for (n, v) in res.headers() {
        if PASS_OUT.contains(&n.as_str()) {
            out = out.header(n, v);
        }
    }
    // Passed on as it arrives: an answer may be an event stream that stays open.
    let stream = futures_util::stream::unfold(Some(res), |res| async move {
        let mut res = res?;
        match res.chunk().await {
            Ok(Some(bytes)) => Some((Ok::<Bytes, std::io::Error>(bytes), Some(res))),
            Ok(None) => None,
            Err(e) => Some((Err(std::io::Error::other(e)), None)),
        }
    });
    out.body(Body::from_stream(stream)).unwrap_or_else(|_| refuse(StatusCode::BAD_GATEWAY, "bad answer"))
}

/// The server's address with the agent's query added to any it already has (`?project=abc`).
fn with_query(url: &str, query: &str) -> String {
    if query.is_empty() {
        return url.to_string();
    }
    let (base, frag) = url.split_once('#').map_or((url, None), |(b, f)| (b, Some(f)));
    let sep = if base.contains('?') {
        if base.ends_with('?') || base.ends_with('&') { "" } else { "&" }
    } else {
        "?"
    };
    let mut out = format!("{base}{sep}{query}");
    if let Some(f) = frag {
        out.push('#');
        out.push_str(f);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_agents_query_is_added_to_the_servers_own() {
        assert_eq!(with_query("https://x.dev/mcp", ""), "https://x.dev/mcp");
        assert_eq!(with_query("https://x.dev/mcp", "s=1"), "https://x.dev/mcp?s=1");
        assert_eq!(with_query("https://x.dev/mcp?project=abc", "s=1"), "https://x.dev/mcp?project=abc&s=1");
        assert_eq!(with_query("https://x.dev/mcp?a=1#f", "s=1"), "https://x.dev/mcp?a=1&s=1#f");
    }

    #[test]
    fn names() {
        assert!(header_name_ok("Authorization") && header_name_ok("X-Api-Key"));
        assert!(!header_name_ok("Bad Header") && !header_name_ok("") && !header_name_ok("a:b"));
        assert!(env_name_ok("API_TOKEN") && !env_name_ok("1X") && !env_name_ok("A-B"));
    }
}
