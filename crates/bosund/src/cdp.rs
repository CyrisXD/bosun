//! A small Chrome DevTools Protocol client: enough to drive the browser in a bot's computer.

use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio_tungstenite::tungstenite::Message;

use crate::sandbox::{Sandbox, Tunnel, argv};

type Ws = tokio_tungstenite::WebSocketStream<Tunnel>;

const CALL_TIMEOUT: Duration = Duration::from_secs(30);
const QUICK: Duration = Duration::from_secs(10);

pub struct Cdp {
    ws: Ws,
    next_id: u64,
}

/// Ask the browser's DevTools HTTP endpoint from inside the computer. The port is never published:
/// the only way in is a program started in the container.
async fn http(
    sandbox: &dyn Sandbox,
    name: &str,
    port: u16,
    method: &str,
    path: &str,
) -> Result<Value, String> {
    let url = format!("http://127.0.0.1:{port}{path}");
    let out = sandbox
        .run(name, "/", &argv(&["curl", "-s", "--max-time", "5", "-X", method, &url]), QUICK)
        .await?
        .text()
        .map_err(|e| format!("the browser is not answering: {e}"))?;
    serde_json::from_str(&out).map_err(|_| "the browser is not answering".to_string())
}

/// Is a browser answering on this port inside the computer?
pub async fn ready(sandbox: &dyn Sandbox, name: &str, port: u16) -> bool {
    http(sandbox, name, port, "GET", "/json/version").await.is_ok()
}

impl Cdp {
    /// Connect to the browser's first page (opening one if it has none).
    pub async fn connect(sandbox: &dyn Sandbox, name: &str, port: u16) -> Result<Self, String> {
        let list = http(sandbox, name, port, "GET", "/json/list").await?;
        let page = list.as_array().into_iter().flatten().find(|t| t["type"] == "page").cloned();
        let page = match page {
            Some(p) => p,
            None => http(sandbox, name, port, "PUT", "/json/new?about:blank").await?,
        };
        let id = page["id"].as_str().ok_or("the browser listed a page without an id")?;
        if !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
            return Err("the browser listed a page with a strange id".into());
        }
        let stream = sandbox.tunnel(name, &argv(&["socat", "-", &format!("TCP:127.0.0.1:{port}")])).await?;
        let url = format!("ws://127.0.0.1:{port}/devtools/page/{id}");
        let (ws, _) = tokio::time::timeout(QUICK, tokio_tungstenite::client_async(url.as_str(), stream))
            .await
            .map_err(|_| "attaching to the page timed out".to_string())?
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
    /// Only web pages: a `javascript:` address would run in the page that is open, where a
    /// password may have been filled in for the bot, and `file:` or `data:` pages are not the web.
    pub async fn navigate(&mut self, url: &str) -> Result<(), String> {
        if !web_address(url) {
            return Err(format!("{url:?} is not a web address: only http and https pages open"));
        }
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

/// An http or https address (or the blank page).
pub fn web_address(url: &str) -> bool {
    if url.trim() == "about:blank" {
        return true;
    }
    reqwest::Url::parse(url.trim()).is_ok_and(|u| matches!(u.scheme(), "http" | "https"))
}

#[cfg(test)]
mod address_tests {
    use super::web_address;

    #[test]
    fn only_web_pages_open() {
        for ok in ["https://example.com", "http://localhost:3000/x", "about:blank"] {
            assert!(web_address(ok), "{ok}");
        }
        for bad in [
            "javascript:alert(1)",
            " JavaScript:document.cookie",
            "file:///etc/passwd",
            "data:text/html,<script>1</script>",
            "chrome://settings",
            "view-source:https://example.com",
        ] {
            assert!(!web_address(bad), "{bad}");
        }
    }
}
