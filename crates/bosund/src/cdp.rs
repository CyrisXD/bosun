//! A small Chrome DevTools Protocol client: enough to drive the browser in a bot's computer.

use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio_tungstenite::tungstenite::Message;

type Ws = tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

const CALL_TIMEOUT: Duration = Duration::from_secs(30);

pub struct Cdp {
    ws: Ws,
    next_id: u64,
}

fn http() -> reqwest::Client {
    reqwest::Client::builder().timeout(Duration::from_secs(5)).build().unwrap_or_default()
}

/// Is a browser answering on this local port?
pub async fn ready(port: u16) -> bool {
    http()
        .get(format!("http://127.0.0.1:{port}/json/version"))
        .send()
        .await
        .is_ok_and(|r| r.status().is_success())
}

impl Cdp {
    /// Connect to the browser's first page (opening one if it has none).
    pub async fn connect(port: u16) -> Result<Self, String> {
        let base = format!("http://127.0.0.1:{port}");
        let list: Value = http()
            .get(format!("{base}/json/list"))
            .send()
            .await
            .map_err(|e| format!("the browser is not answering: {e}"))?
            .json()
            .await
            .map_err(|e| e.to_string())?;
        let page = list.as_array().into_iter().flatten().find(|t| t["type"] == "page").cloned();
        let page = match page {
            Some(p) => p,
            None => http()
                .put(format!("{base}/json/new?about:blank"))
                .send()
                .await
                .map_err(|e| e.to_string())?
                .json()
                .await
                .map_err(|e| e.to_string())?,
        };
        let id = page["id"].as_str().ok_or("the browser listed a page without an id")?;
        let url = format!("ws://127.0.0.1:{port}/devtools/page/{id}");
        let (ws, _) = tokio_tungstenite::connect_async(&url)
            .await
            .map_err(|e| format!("could not attach to the page: {e}"))?;
        Ok(Self { ws, next_id: 0 })
    }

    async fn read(&mut self) -> Result<Value, String> {
        loop {
            match self.ws.next().await {
                Some(Ok(Message::Text(text))) => {
                    return serde_json::from_str(&text).map_err(|e| e.to_string());
                }
                Some(Ok(_)) => continue,
                Some(Err(e)) => return Err(format!("the browser connection failed: {e}")),
                None => return Err("the browser closed the connection".into()),
            }
        }
    }

    /// Send a command and wait for its result.
    pub async fn call(&mut self, method: &str, params: Value) -> Result<Value, String> {
        self.next_id += 1;
        let id = self.next_id;
        let msg = json!({ "id": id, "method": method, "params": params }).to_string();
        self.ws.send(Message::Text(msg.into())).await.map_err(|e| e.to_string())?;
        let wait = async {
            loop {
                let v = self.read().await?;
                if v["id"] == id {
                    return match v.get("error") {
                        Some(e) => Err(format!("{method}: {}", e["message"].as_str().unwrap_or("failed"))),
                        None => Ok(v["result"].clone()),
                    };
                }
            }
        };
        tokio::time::timeout(CALL_TIMEOUT, wait).await.map_err(|_| format!("{method} timed out"))?
    }

    /// Wait for an event by name. `false` if it did not come in time.
    pub async fn wait_event(&mut self, name: &str, timeout: Duration) -> bool {
        let wait = async {
            loop {
                match self.read().await {
                    Ok(v) if v["method"] == name => return true,
                    Ok(_) => continue,
                    Err(_) => return false,
                }
            }
        };
        tokio::time::timeout(timeout, wait).await.unwrap_or(false)
    }

    /// Evaluate JavaScript in the page and return its value.
    pub async fn eval(&mut self, expression: &str) -> Result<Value, String> {
        let r = self
            .call(
                "Runtime.evaluate",
                json!({ "expression": expression, "returnByValue": true, "awaitPromise": true }),
            )
            .await?;
        if let Some(e) = r.get("exceptionDetails") {
            let text =
                e["exception"]["description"].as_str().or(e["text"].as_str()).unwrap_or("script error");
            return Err(text.lines().next().unwrap_or("script error").to_string());
        }
        Ok(r["result"]["value"].clone())
    }

    /// Go to a URL and wait for the page to load (or 20 seconds).
    pub async fn navigate(&mut self, url: &str) -> Result<(), String> {
        self.call("Page.enable", json!({})).await?;
        let r = self.call("Page.navigate", json!({ "url": url })).await?;
        if let Some(e) = r["errorText"].as_str().filter(|e| !e.is_empty()) {
            return Err(format!("could not open {url}: {e}"));
        }
        self.wait_event("Page.loadEventFired", Duration::from_secs(20)).await;
        Ok(())
    }

    /// A PNG of what the page shows.
    pub async fn screenshot(&mut self) -> Result<Vec<u8>, String> {
        use base64::Engine;
        let r = self.call("Page.captureScreenshot", json!({ "format": "png" })).await?;
        base64::engine::general_purpose::STANDARD
            .decode(r["data"].as_str().ok_or("no screenshot data")?)
            .map_err(|e| e.to_string())
    }

    pub async fn click_at(&mut self, x: f64, y: f64) -> Result<(), String> {
        for kind in ["mousePressed", "mouseReleased"] {
            self.call(
                "Input.dispatchMouseEvent",
                json!({ "type": kind, "x": x, "y": y, "button": "left", "clickCount": 1 }),
            )
            .await?;
        }
        Ok(())
    }

    pub async fn insert_text(&mut self, text: &str) -> Result<(), String> {
        self.call("Input.insertText", json!({ "text": text })).await.map(|_| ())
    }
}
