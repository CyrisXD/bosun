//! Live screens: the owner watches a bot's desktop and can take control of it.
//!
//! The desktop speaks VNC on a Unix socket inside the computer. There are two sockets per seat:
//! one that ignores all input (watching) and one that accepts it (control), which only exists
//! while the owner holds control. The app asks for a screen over RPC and gets a one-time address
//! on this daemon (`/screen/<key>`); the daemon carries the bytes between the app and the socket.
//! Nothing about a screen is reachable without first asking over the authenticated RPC.
//!
//! One driver at a time: control is refused while the bot is working, and while the owner holds
//! control the bot's tools that act on the screen are refused.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Router;
use axum::extract::ws::{Message as WsMessage, WebSocket, WebSocketUpgrade};
use axum::extract::{Path as UrlPath, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use bosun_proto::BotStatus;
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio_util::sync::CancellationToken;

use crate::computers::{SCREEN_H, SCREEN_W, Seat};
use crate::sandbox::argv;
use crate::{Daemon, lock};

/// A screen address must be used within this long.
const KEY_TTL_MS: i64 = 30_000;
const QUICK: Duration = Duration::from_secs(30);

struct Key {
    bot_id: String,
    /// The control lease this key opens, or `None` to watch.
    lease: Option<u64>,
    expires_at: i64,
    stop: CancellationToken,
}

struct Lease {
    id: u64,
    stop: CancellationToken,
    /// The owner's app has connected with this lease.
    connected: bool,
}

#[derive(Default)]
pub struct Screens {
    keys: Mutex<HashMap<String, Key>>,
    /// Who holds control, by bot.
    control: Mutex<HashMap<String, Lease>>,
    /// Cancels every open screen of a bot (its computer stopped or went away).
    open: Mutex<HashMap<String, CancellationToken>>,
    next_lease: Mutex<u64>,
}

impl Screens {
    /// Does the owner hold this bot's screen?
    pub fn controlled(&self, bot_id: &str) -> bool {
        lock(&self.control).contains_key(bot_id)
    }

    fn bot_token(&self, bot_id: &str) -> CancellationToken {
        lock(&self.open).entry(bot_id.to_string()).or_default().clone()
    }

    /// Drop every screen of a bot: open connections, unused addresses and the control lease.
    pub fn close(&self, bot_id: &str) {
        if let Some(token) = lock(&self.open).remove(bot_id) {
            token.cancel();
        }
        lock(&self.keys).retain(|_, k| k.bot_id != bot_id);
        lock(&self.control).remove(bot_id);
    }
}

fn new_key() -> Result<String, String> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|e| format!("no random numbers: {e}"))?;
    Ok(hex::encode(bytes))
}

impl Daemon {
    async fn running_seat(&self, bot_id: &str) -> Result<Seat, String> {
        let rows = self.computers().await.map_err(|e| e.message)?;
        if !rows.iter().any(|r| r.bot_id == bot_id && r.status == "running") {
            return Err("the computer is not running".into());
        }
        self.seat(bot_id)?.ok_or_else(|| "the computer is not running".to_string())
    }

    async fn control_socket(&self, seat: &Seat, on: bool) -> Result<(), String> {
        let cmd = argv(&["desktop-control", "1", if on { "on" } else { "off" }]);
        let out = self.sandbox.run(&seat.desk(), "/", &cmd, QUICK).await?;
        if out.code == 0 { Ok(()) } else { Err(format!("could not switch control: {}", out.stderr.trim())) }
    }

    /// A one-time address for a bot's live screen. With `control`, the owner takes the mouse and
    /// keyboard: refused while the bot is working, and any earlier control connection is dropped.
    pub async fn computer_screen(self: &Arc<Self>, bot_id: &str, control: bool) -> Result<Value, String> {
        let seat = self.running_seat(bot_id).await?;
        let stop = self.screens.bot_token(bot_id).child_token();
        let mut lease = None;
        if control {
            let status = lock(&self.statuses).get(bot_id).cloned().unwrap_or(BotStatus::Idle);
            if matches!(status, BotStatus::Thinking | BotStatus::Working) {
                return Err("Stop the agent first: it is working on its screen.".into());
            }
            // Taking and giving back control never overlap for one bot.
            let guard = self.computer_lock(&format!("lease:{bot_id}"));
            let _held = guard.lock().await;
            self.control_socket(&seat, true).await?;
            let id = {
                let mut next = lock(&self.screens.next_lease);
                *next += 1;
                *next
            };
            if let Some(old) = lock(&self.screens.control)
                .insert(bot_id.to_string(), Lease { id, stop: stop.clone(), connected: false })
            {
                old.stop.cancel();
            }
            lease = Some(id);
            self.hub.changed("computers");
            // Control that nobody connects to is given back.
            let (d, bot) = (self.clone(), bot_id.to_string());
            tokio::spawn(async move {
                tokio::time::sleep(Duration::from_millis(KEY_TTL_MS as u64 + 2000)).await;
                let unused = lock(&d.screens.control).get(&bot).is_some_and(|l| l.id == id && !l.connected);
                if unused {
                    d.release_lease(&bot, id).await;
                }
            });
        }
        let key = new_key()?;
        let now = self.now();
        let mut keys = lock(&self.screens.keys);
        keys.retain(|_, k| k.expires_at > now);
        keys.insert(
            key.clone(),
            Key { bot_id: bot_id.to_string(), lease, expires_at: now + KEY_TTL_MS, stop },
        );
        Ok(
            json!({ "path": format!("/screen/{key}"), "width": SCREEN_W, "height": SCREEN_H, "control": control }),
        )
    }

    /// Give control back, if this lease still holds it.
    async fn release_lease(&self, bot_id: &str, id: u64) {
        let guard = self.computer_lock(&format!("lease:{bot_id}"));
        let _held = guard.lock().await;
        let held = {
            let mut control = lock(&self.screens.control);
            match control.get(bot_id) {
                Some(l) if l.id == id => control.remove(bot_id),
                _ => None,
            }
        };
        let Some(lease) = held else { return };
        lease.stop.cancel();
        lock(&self.screens.keys).retain(|_, k| k.lease != Some(id));
        if let Ok(Some(seat)) = self.seat(bot_id) {
            let _ = self.control_socket(&seat, false).await;
        }
        self.hub.changed("computers");
    }

    /// The owner gives the screen back to the bot.
    pub async fn computer_release(&self, bot_id: &str) -> Result<(), String> {
        let id = lock(&self.screens.control).get(bot_id).map(|l| l.id);
        if let Some(id) = id {
            self.release_lease(bot_id, id).await;
        }
        Ok(())
    }
}

pub fn routes() -> Router<Arc<Daemon>> {
    Router::new().route("/screen/{key}", get(screen_ws))
}

async fn screen_ws(
    ws: WebSocketUpgrade,
    State(d): State<Arc<Daemon>>,
    UrlPath(key): UrlPath<String>,
    net: Option<axum::Extension<crate::network::NetStop>>,
) -> Response {
    // A screen opened through the network listener ends when it stops.
    let net = net.map(|axum::Extension(n)| n.0).unwrap_or_default();
    // The address works once. An unknown, used or late one gets no socket at all.
    let found = lock(&d.screens.keys).remove(&key);
    let Some(found) = found.filter(|k| k.expires_at > d.now() && !k.stop.is_cancelled()) else {
        return (StatusCode::NOT_FOUND, "this screen address is not valid").into_response();
    };
    if let Some(id) = found.lease {
        // Control that was released or taken again since this address was made is not honoured.
        match lock(&d.screens.control).get_mut(&found.bot_id) {
            Some(lease) if lease.id == id => lease.connected = true,
            _ => return (StatusCode::NOT_FOUND, "this screen address is not valid").into_response(),
        }
    }
    ws.protocols(["binary"]).on_upgrade(move |socket| carry(socket, d, found, net))
}

/// Carry bytes between the app's socket and the seat's screen socket until either side ends.
async fn carry(socket: WebSocket, d: Arc<Daemon>, key: Key, net: tokio_util::sync::CancellationToken) {
    let control = key.lease.is_some();
    let stream = async {
        let seat = d.seat(&key.bot_id)?.ok_or("the computer is gone")?;
        let target = format!("UNIX-CONNECT:{}", seat.socket(control));
        d.sandbox.tunnel(&seat.desk(), &argv(&["socat", "-", &target])).await
    };
    let (mut to_app, mut from_app) = socket.split();
    match stream.await {
        Ok(stream) => {
            let (mut from_screen, mut to_screen) = tokio::io::split(stream);
            let mut buf = vec![0u8; 64 * 1024];
            let mut keep_awake = tokio::time::interval(Duration::from_secs(30));
            loop {
                tokio::select! {
                    _ = key.stop.cancelled() => break,
                    _ = net.cancelled() => break,
                    _ = keep_awake.tick() => {
                        // A screen the owner is driving is in use.
                        if control {
                            let _ = d.db.touch_sandbox(&key.bot_id, d.now());
                        }
                    }
                    n = from_screen.read(&mut buf) => match n {
                        Ok(n) if n > 0 => {
                            if to_app.send(WsMessage::Binary(buf[..n].to_vec().into())).await.is_err() {
                                break;
                            }
                        }
                        _ => break,
                    },
                    msg = from_app.next() => match msg {
                        Some(Ok(WsMessage::Binary(bytes))) => {
                            if to_screen.write_all(&bytes).await.is_err() {
                                break;
                            }
                        }
                        Some(Ok(WsMessage::Close(_))) | Some(Err(_)) | None => break,
                        Some(Ok(_)) => {}
                    },
                }
            }
        }
        Err(e) => tracing::warn!("screen for {}: {e}", key.bot_id),
    }
    let _ = to_app.close().await;
    if let Some(id) = key.lease {
        d.release_lease(&key.bot_id, id).await;
    }
}
