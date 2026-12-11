//! A small JSON-RPC client for the Bosun daemon. Used by the `bosun` CLI and by tests.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::sync::{mpsc, oneshot};
use tokio_tungstenite::tungstenite::Message;

/// An error returned by the daemon, or a broken connection (code 0).
#[derive(Debug, Clone)]
pub struct ClientError {
    pub code: i64,
    pub message: String,
}

impl std::fmt::Display for ClientError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} ({})", self.message, self.code)
    }
}

impl std::error::Error for ClientError {}

type Pending = Arc<Mutex<HashMap<u64, oneshot::Sender<Result<Value, ClientError>>>>>;

pub struct Client {
    out: mpsc::UnboundedSender<Message>,
    pending: Pending,
    next_id: AtomicU64,
    notes: tokio::sync::Mutex<mpsc::UnboundedReceiver<(String, Value)>>,
}

fn closed() -> ClientError {
    ClientError { code: 0, message: "connection closed".into() }
}

impl Client {
    /// Connect without authenticating.
    pub async fn connect_raw(url: &str) -> Result<Self, ClientError> {
        let (ws, _) = tokio_tungstenite::connect_async(url)
            .await
            .map_err(|e| ClientError { code: 0, message: format!("connect {url}: {e}") })?;
        let (mut sink, mut stream) = ws.split();
        let (out, mut out_rx) = mpsc::unbounded_channel::<Message>();
        let (note_tx, note_rx) = mpsc::unbounded_channel();
        let pending: Pending = Arc::default();
        tokio::spawn(async move {
            while let Some(m) = out_rx.recv().await {
                if sink.send(m).await.is_err() {
                    break;
                }
            }
        });
        let reader_pending = pending.clone();
        tokio::spawn(async move {
            while let Some(Ok(msg)) = stream.next().await {
                let Message::Text(text) = msg else { continue };
                let Ok(v) = serde_json::from_str::<Value>(text.as_str()) else { continue };
                if let Some(method) = v.get("method").and_then(Value::as_str) {
                    let _ =
                        note_tx.send((method.to_string(), v.get("params").cloned().unwrap_or(Value::Null)));
                } else if let Some(id) = v.get("id").and_then(Value::as_u64) {
                    let waiter = reader_pending.lock().unwrap_or_else(|e| e.into_inner()).remove(&id);
                    if let Some(tx) = waiter {
                        let _ = tx.send(match v.get("error") {
                            Some(e) => Err(ClientError {
                                code: e.get("code").and_then(Value::as_i64).unwrap_or(0),
                                message: e.get("message").and_then(Value::as_str).unwrap_or("").to_string(),
                            }),
                            None => Ok(v.get("result").cloned().unwrap_or(Value::Null)),
                        });
                    }
                }
            }
            // Connection gone: fail everything still waiting.
            reader_pending.lock().unwrap_or_else(|e| e.into_inner()).clear();
        });
        Ok(Self { out, pending, next_id: AtomicU64::new(1), notes: tokio::sync::Mutex::new(note_rx) })
    }

    /// Connect and authenticate with the bearer token.
    pub async fn connect(url: &str, token: &str) -> Result<Self, ClientError> {
        let client = Self::connect_raw(url).await?;
        client.call("auth", json!({ "token": token })).await?;
        Ok(client)
    }

    pub async fn call(&self, method: &str, params: Value) -> Result<Value, ClientError> {
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        let (tx, rx) = oneshot::channel();
        self.pending.lock().unwrap_or_else(|e| e.into_inner()).insert(id, tx);
        let req = json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params });
        self.out.send(Message::Text(req.to_string().into())).map_err(|_| closed())?;
        rx.await.map_err(|_| closed())?
    }

    /// The next notification, or `None` after `timeout`.
    pub async fn next_note(&self, timeout: Duration) -> Option<(String, Value)> {
        let mut rx = self.notes.lock().await;
        tokio::time::timeout(timeout, rx.recv()).await.ok().flatten()
    }

    /// Wait for a notification that `pred` accepts; earlier ones are dropped.
    pub async fn wait_note(
        &self,
        timeout: Duration,
        mut pred: impl FnMut(&str, &Value) -> bool,
    ) -> Option<(String, Value)> {
        let deadline = tokio::time::Instant::now() + timeout;
        loop {
            let left = deadline.checked_duration_since(tokio::time::Instant::now())?;
            let (method, params) = self.next_note(left).await?;
            if pred(&method, &params) {
                return Some((method, params));
            }
        }
    }
}

/// Where the local daemon is and how to talk to it: `(url, token)`.
/// Uses `BOSUN_URL` + `BOSUN_TOKEN`, else reads `daemon.json` and `token` in the home dir.
pub fn local_endpoint(home: Option<std::path::PathBuf>) -> anyhow::Result<(String, String)> {
    if let (Ok(url), Ok(token)) = (std::env::var("BOSUN_URL"), std::env::var("BOSUN_TOKEN")) {
        return Ok((url, token));
    }
    let home = home
        .or_else(|| std::env::var_os("BOSUN_HOME").map(Into::into))
        .or_else(|| std::env::var_os("HOME").map(|h| std::path::PathBuf::from(h).join(".bosun")))
        .ok_or_else(|| anyhow::anyhow!("no home dir"))?;
    let info: Value = serde_json::from_str(
        &std::fs::read_to_string(home.join("daemon.json"))
            .map_err(|_| anyhow::anyhow!("no daemon found in {} (is bosund running?)", home.display()))?,
    )?;
    let port = info.get("port").and_then(Value::as_u64).ok_or_else(|| anyhow::anyhow!("bad daemon.json"))?;
    let token = std::fs::read_to_string(home.join("token"))?.trim().to_string();
    Ok((format!("ws://127.0.0.1:{port}/rpc"), token))
}
