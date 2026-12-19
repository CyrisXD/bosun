//! The API proxy: model calls of an API-key account go through here on their way to the
//! provider. The agent holds a token for one turn, never the key; the key is added here. Each
//! answer is read on its way back for the tokens it used and the cost the provider reports.

use std::sync::Arc;

use axum::Router;
use axum::body::{Body, Bytes};
use axum::extract::{DefaultBodyLimit, Path, RawQuery, State};
use axum::http::{HeaderMap, Method, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::any;
use bosun_proto::{Account, Usage};
use serde_json::{Value, json};

use crate::usage::{ProxyCtx, api_base};
use crate::{Daemon, lock};

/// Requests carry whole conversations and files.
const MAX_REQUEST: usize = 64 * 1024 * 1024;
/// A plain (not streamed) answer larger than this is passed on but not read for usage.
const MAX_SCAN: usize = 16 * 1024 * 1024;

pub fn routes() -> Router<Arc<Daemon>> {
    Router::new().route("/proxy/{account}/{*rest}", any(forward)).layer(DefaultBodyLimit::max(MAX_REQUEST))
}

/// What one answer said about itself.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Seen {
    pub model: String,
    pub id: String,
    input: i64,
    pub output: i64,
    pub cache_read: i64,
    pub cache_write: i64,
    pub cost: Option<f64>,
    /// Anthropic's shape: `input_tokens` leaves cached tokens out. OpenAI's counts them in.
    exclusive: bool,
}

impl Seen {
    /// Take what a JSON document (a whole answer, or one streamed event) says.
    pub fn absorb(&mut self, v: &Value) {
        for holder in [v, &v["response"], &v["message"]] {
            if !holder.is_object() {
                continue;
            }
            if let Some(m) = holder["model"].as_str().filter(|m| !m.is_empty()) {
                self.model = m.to_string();
            }
            if self.id.is_empty()
                && let Some(id) = holder["id"].as_str()
            {
                self.id = id.to_string();
            }
            let u = &holder["usage"];
            if !u.is_object() {
                continue;
            }
            let first = |keys: &[&str]| keys.iter().find_map(|k| u.pointer(k).and_then(Value::as_i64));
            if u.get("cache_read_input_tokens").is_some() || u.get("cache_creation_input_tokens").is_some() {
                self.exclusive = true;
            }
            if let Some(n) = first(&["/prompt_tokens", "/input_tokens"]).filter(|n| *n > 0) {
                self.input = n;
            }
            if let Some(n) = first(&["/completion_tokens", "/output_tokens"]).filter(|n| *n > 0) {
                self.output = n;
            }
            let read = [
                "/prompt_tokens_details/cached_tokens",
                "/input_tokens_details/cached_tokens",
                "/cache_read_input_tokens",
            ];
            if let Some(n) = first(&read).filter(|n| *n > 0) {
                self.cache_read = n;
            }
            let write = [
                "/prompt_tokens_details/cache_write_tokens",
                "/input_tokens_details/cache_write_tokens",
                "/cache_creation_input_tokens",
            ];
            if let Some(n) = first(&write).filter(|n| *n > 0) {
                self.cache_write = n;
            }
            if let Some(cost) = u["cost"].as_f64() {
                self.cost = Some(cost);
            }
        }
    }

    /// The usage to store, or `None` if the answer named none.
    pub fn usage(&self) -> Option<Usage> {
        if self.input + self.output + self.cache_read + self.cache_write == 0 && self.cost.is_none() {
            return None;
        }
        let input = if self.exclusive {
            self.input
        } else {
            (self.input - self.cache_read - self.cache_write).max(0)
        };
        Some(Usage {
            input_tokens: input,
            output_tokens: self.output,
            cost_usd: self.cost,
            cache_read_tokens: self.cache_read,
            cache_write_tokens: self.cache_write,
            model: (!self.model.is_empty()).then(|| self.model.clone()),
        })
    }
}

/// Reads an answer as it passes: server-sent events line by line, anything else as one document.
pub struct Scanner {
    sse: bool,
    buf: Vec<u8>,
    pub seen: Seen,
}

impl Scanner {
    pub fn new(sse: bool) -> Self {
        Self { sse, buf: vec![], seen: Seen::default() }
    }

    pub fn feed(&mut self, bytes: &[u8]) {
        if self.buf.len() + bytes.len() > MAX_SCAN {
            return;
        }
        self.buf.extend_from_slice(bytes);
        if !self.sse {
            return;
        }
        while let Some(end) = self.buf.iter().position(|b| *b == b'\n') {
            let line: Vec<u8> = self.buf.drain(..=end).collect();
            let Ok(line) = std::str::from_utf8(&line) else { continue };
            if let Some(data) = line.trim().strip_prefix("data:")
                && let Ok(v) = serde_json::from_str::<Value>(data.trim())
            {
                self.seen.absorb(&v);
            }
        }
    }

    pub fn finish(mut self) -> Seen {
        if !self.sse
            && let Ok(v) = serde_json::from_slice::<Value>(&self.buf)
        {
            self.seen.absorb(&v);
        }
        self.seen
    }
}

fn refuse(status: StatusCode, message: &str) -> Response {
    (status, axum::Json(json!({ "error": { "type": "bosun_proxy", "message": message } }))).into_response()
}

impl Daemon {
    fn record_proxied(&self, ctx: &ProxyCtx, account: &Account, seen: Seen) {
        let Some(usage) = seen.usage() else { return };
        let stored = self.record_tokens(
            &ctx.who,
            &ctx.harness,
            &account.provider,
            &account.name,
            &usage,
            false,
            &seen.id,
        );
        if let Err(e) = stored {
            tracing::warn!("could not store usage: {}", e.message);
        }
    }
}

async fn forward(
    State(d): State<Arc<Daemon>>,
    Path((account_id, rest)): Path<(String, String)>,
    axum::extract::ConnectInfo(peer): axum::extract::ConnectInfo<std::net::SocketAddr>,
    method: Method,
    headers: HeaderMap,
    RawQuery(query): RawQuery,
    body: Bytes,
) -> Response {
    let text = |name: &str| headers.get(name).and_then(|v| v.to_str().ok());
    let token = text("authorization").and_then(|v| v.strip_prefix("Bearer ")).or_else(|| text("x-api-key"));
    if let Some(t) = token
        && !d.caller_ok(t, peer).await
    {
        return refuse(StatusCode::UNAUTHORIZED, "this token is not for a running turn of this account");
    }
    let ctx = token.and_then(|t| lock(&d.usage.proxy).get(t).cloned()).filter(|c| c.account_id == account_id);
    let Some(ctx) = ctx else {
        return refuse(StatusCode::UNAUTHORIZED, "this token is not for a running turn of this account");
    };
    let Ok(account) = d.account(&account_id) else {
        return refuse(StatusCode::NOT_FOUND, "this account is gone");
    };
    // Claude Code asks for token counts now and then; Ollama has no such endpoint and the call
    // hangs. A local server's count is a rough one made here: it only decides when to compact.
    if crate::localmodels::is_local(&account.provider) && rest.starts_with("v1/messages/count_tokens") {
        return axum::Json(json!({ "input_tokens": body.len() / 4 })).into_response();
    }
    let key = match d.account_key(&account) {
        Ok(k) => k,
        Err(e) => return refuse(StatusCode::BAD_GATEWAY, &format!("no key for this account: {}", e.message)),
    };
    // The path stays under the account's base: no `..` (axum has decoded `%2e%2e` already).
    if rest.split('/').any(|seg| seg == ".." || seg == ".") || rest.contains('\\') {
        return refuse(StatusCode::BAD_REQUEST, "that path is not allowed");
    }
    let query = query.map(|q| format!("?{q}")).unwrap_or_default();
    let mut req = d.usage.http.request(method, format!("{}/{rest}{query}", api_base(&account))).body(body);
    for (name, value) in &headers {
        // Ours to set, or about this hop only. No `accept-encoding`: the answer must stay readable.
        let skip = [
            "host",
            "authorization",
            "x-api-key",
            "content-length",
            "connection",
            "accept-encoding",
            "transfer-encoding",
        ];
        if !skip.contains(&name.as_str()) {
            req = req.header(name, value);
        }
    }
    req = if account.provider == "anthropic" { req.header("x-api-key", key) } else { req.bearer_auth(key) };
    let res = match req.send().await {
        Ok(res) => res,
        Err(e) => {
            return refuse(
                StatusCode::BAD_GATEWAY,
                &format!("could not reach the provider: {}", e.without_url()),
            );
        }
    };
    let status = res.status();
    let sse = res
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|t| t.contains("text/event-stream"));
    let mut out = Response::builder().status(status);
    for (name, value) in res.headers() {
        if !["content-length", "transfer-encoding", "connection"].contains(&name.as_str()) {
            out = out.header(name, value);
        }
    }
    // Pass the answer on as it arrives; when it ends, store what it said it used.
    let state = Some((res, Scanner::new(sse), d, ctx, account));
    let stream = futures_util::stream::unfold(state, move |state| async move {
        let (mut res, mut scanner, d, ctx, account) = state?;
        match res.chunk().await {
            Ok(Some(bytes)) => {
                scanner.feed(&bytes);
                Some((Ok::<Bytes, std::io::Error>(bytes), Some((res, scanner, d, ctx, account))))
            }
            Ok(None) => {
                if status.is_success() {
                    d.record_proxied(&ctx, &account, scanner.finish());
                }
                None
            }
            Err(e) => Some((Err(std::io::Error::other(e)), None)),
        }
    });
    out.body(Body::from_stream(stream))
        .unwrap_or_else(|_| refuse(StatusCode::BAD_GATEWAY, "the provider's answer could not be passed on"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_openrouter_answer_gives_its_own_cost() {
        let recorded: Value =
            serde_json::from_str(include_str!("../tests/fixtures/openrouter_chat.json")).unwrap();
        let mut seen = Seen::default();
        seen.absorb(&recorded);
        let u = seen.usage().unwrap();
        // 1200 prompt tokens of which 1000 were read from cache.
        assert_eq!((u.input_tokens, u.cache_read_tokens, u.output_tokens), (200, 1000, 85));
        assert_eq!(u.cost_usd, Some(0.00417));
        assert_eq!(u.model.as_deref(), Some("anthropic/claude-test-1"));
        assert_eq!(seen.id, "gen-1765500000-abc");
    }

    #[test]
    fn a_streamed_responses_answer_is_read_at_its_end() {
        let mut s = Scanner::new(true);
        let stream = concat!(
            "event: response.created\n",
            "data: {\"type\":\"response.created\",\"response\":{\"id\":\"resp_1\",\"model\":\"openai/gpt-test-1\"}}\n\n",
            "data: {\"type\":\"response.output_text.delta\",\"delta\":\"po\"}\n\n",
            "data: {\"type\":\"response.completed\",\"response\":{\"id\":\"resp_1\",\"model\":\"openai/gpt-test-1\",",
            "\"usage\":{\"input_tokens\":50,\"input_tokens_details\":{\"cached_tokens\":20},\"output_tokens\":7,\"cost\":0.0009}}}\n\n",
            "data: [DONE]\n\n",
        );
        // Chunks end anywhere, also in the middle of a line.
        for chunk in stream.as_bytes().chunks(37) {
            s.feed(chunk);
        }
        let seen = s.finish();
        let u = seen.usage().unwrap();
        assert_eq!(
            (u.input_tokens, u.cache_read_tokens, u.output_tokens, u.cost_usd),
            (30, 20, 7, Some(0.0009))
        );
        assert_eq!(seen.id, "resp_1");
    }

    #[test]
    fn a_streamed_anthropic_answer_keeps_cache_tokens_apart() {
        let mut s = Scanner::new(true);
        s.feed(b"data: {\"type\":\"message_start\",\"message\":{\"id\":\"msg_1\",\"model\":\"claude-test-1\",\"usage\":{\"input_tokens\":12,\"cache_read_input_tokens\":300,\"cache_creation_input_tokens\":40,\"output_tokens\":1}}}\n\n");
        s.feed(b"data: {\"type\":\"message_delta\",\"usage\":{\"output_tokens\":64}}\n\n");
        let u = s.finish().usage().unwrap();
        assert_eq!(
            (u.input_tokens, u.cache_read_tokens, u.cache_write_tokens, u.output_tokens, u.cost_usd),
            (12, 300, 40, 64, None)
        );
    }

    #[test]
    fn an_answer_without_usage_gives_nothing() {
        let mut s = Scanner::new(false);
        s.feed(b"{\"data\":[{\"id\":\"m\"}]}");
        assert_eq!(s.finish().usage(), None);
    }
}
