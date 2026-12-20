//! JSON-RPC 2.0 over WebSocket. One socket per client; the daemon pushes `changed` signals and
//! `chat.event` notifications on the same socket.

use std::collections::HashSet;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use axum::Router;
use axum::extract::ws::{Message as WsMessage, WebSocket, WebSocketUpgrade};
use axum::extract::{ConnectInfo, State};
use axum::http::HeaderMap;
use axum::response::Response;
use axum::routing::get;
use bosun_proto::*;
use futures_util::{SinkExt, StreamExt};
use serde::Deserialize;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use crate::devices::Who;
use crate::error::{RpcErr, RpcResult};
use crate::hub::Signal;
use crate::{Daemon, lock};

/// What a paired device without full control may call: chat with agents, answer their cards,
/// keep its items and read. Nothing that runs a command or a shell, changes a project, an agent,
/// a tool, a rule, an account or the vault, or adds devices.
pub const LIMITED: &[&str] = &[
    "auth",
    "host.info",
    "pair",
    "device.list",
    "device.leave",
    "project.list",
    "project.get",
    "project.status",
    "project.pulls",
    "command.list",
    "command.log",
    "pane.get",
    "git.log",
    "git.refs",
    "git.status",
    "git.diff",
    "git.commit.show",
    "git.stashes",
    "file.tree",
    "file.read",
    "file.find",
    "file.upload",
    "account.list",
    "account.balance",
    "agent.list",
    "usage.summary",
    "usage.list",
    "usage.by",
    "usage.bot",
    "usage.limits",
    "budget.get",
    "prices.info",
    "model.list",
    "model.choices",
    "harness.list",
    "harness.models",
    "bot.list",
    "bot.get",
    "bot.avatar",
    "bot.library",
    "bot.skills",
    "shot.get",
    "group.list",
    "chat.list",
    "chat.get",
    "chat.messages",
    "chat.send",
    "chat.subscribe",
    "chat.unsubscribe",
    "chat.cancel",
    "chat.queued",
    "chat.steer",
    "chat.unqueue",
    "chat.resend",
    "chat.clear",
    "chat.archive",
    "chat.compact",
    "chat.read",
    "chat.unread",
    "card.answer",
    "card.pending",
    "item.list",
    "item.add",
    "item.set",
    "item.comment",
    "item.delete",
    "memory.read",
    "memory.files",
    "memory.history",
    "memory.add",
    "settings.get",
    "side.get",
    "side.set",
    "side.get_all",
    "side.set_all",
    "library.list",
    "library.get",
    "library.undo",
    "routine.list",
    "run.list",
    "worker.list",
    "worker.read",
];

/// Every RPC method the daemon answers. `packages/client` is checked against this list.
pub const METHODS: &[&str] = &[
    "auth",
    "host.info",
    "host.rename",
    "host.pair_link",
    "host.network",
    "host.isolation",
    "host.vm_setup",
    "host.listen",
    "server.targets",
    "server.check",
    "server.alternatives",
    "server.install",
    "server.job",
    "server.take_link",
    "server.cancel",
    "server.forget",
    "server.hostkey",
    "server.trust_key",
    "server.list",
    "server.remove",
    "pair",
    "device.list",
    "device.revoke",
    "device.leave",
    "device.set_full_control",
    "peer.add",
    "peer.list",
    "peer.remove",
    "manage.remote",
    "manage.remote_run",
    "project.list",
    "project.get",
    "project.check",
    "suggest.repos",
    "suggest.project",
    "suggest.tools",
    "suggest.config_dirs",
    "suggest.github",
    "project.add",
    "project.update",
    "project.remove",
    "project.status",
    "project.pulls",
    "project.worktrees.prune",
    "command.list",
    "command.start",
    "command.stop",
    "command.log",
    "command.suggest",
    "shell.list",
    "shell.start",
    "shell.close",
    "shell.read",
    "pane.get",
    "pane.open",
    "pane.close",
    "pane.report",
    "pane.take",
    "pane.done",
    "git.log",
    "git.refs",
    "git.status",
    "git.diff",
    "git.commit.show",
    "git.stashes",
    "git.stage",
    "git.unstage",
    "git.discard",
    "git.commit",
    "git.branch.create",
    "git.branch.switch",
    "git.stash.push",
    "git.stash.pop",
    "git.push",
    "git.fetch",
    "git.pull",
    "git.merge",
    "git.rebase",
    "git.resolve",
    "git.op.continue",
    "git.op.abort",
    "file.tree",
    "file.read",
    "file.write",
    "file.find",
    "account.list",
    "account.defaults",
    "account.add",
    "account.remove",
    "account.signin.start",
    "account.signin.get",
    "account.signin.cancel",
    "account.signin.code",
    "account.balance",
    "agent.list",
    "agent.signin.add",
    "agent.signin.again",
    "agent.signin.use",
    "agent.signin.remove",
    "agent.install",
    "agent.update",
    "source.list",
    "source.add_key",
    "source.remove",
    "source.openrouter.signin",
    "localtool.list",
    "localmodel.servers",
    "localmodel.start",
    "localtool.install",
    "localtool.cancel",
    "localtool.give",
    "localtool.remove",
    "localtool.select",
    "sim.status",
    "sim.setup",
    "sim.cancel",
    "sim.boot",
    "sim.shutdown",
    "sim.view",
    "sim.screenshot",
    "sim.tap",
    "sim.swipe",
    "sim.type",
    "sim.button",
    "sim.used",
    "sim.use",
    "localtool.model.remove",
    "usage.summary",
    "usage.list",
    "usage.by",
    "usage.bot",
    "usage.limits",
    "budget.get",
    "budget.set",
    "prices.info",
    "prices.refresh",
    "model.list",
    "model.choices",
    "bot.list",
    "bot.get",
    "bot.create",
    "bot.update",
    "bot.delete",
    "bot.set_avatar",
    "bot.avatar",
    "computer.list",
    "computer.start",
    "computer.stop",
    "computer.destroy",
    "computer.set_mode",
    "computer.screen",
    "computer.release",
    "shot.get",
    "vault.list",
    "vault.add",
    "vault.delete",
    "vault.set_totp",
    "cookies.browsers",
    "cookies.import",
    "group.list",
    "group.create",
    "group.update",
    "group.delete",
    "group.memory.get",
    "group.memory.set",
    "chat.list",
    "chat.get",
    "chat.messages",
    "chat.send",
    "chat.subscribe",
    "chat.unsubscribe",
    "chat.cancel",
    "chat.queued",
    "chat.steer",
    "chat.unqueue",
    "chat.resend",
    "chat.clear",
    "chat.archive",
    "chat.compact",
    "chat.seed",
    "chat.read",
    "chat.unread",
    "card.answer",
    "card.pending",
    "file.upload",
    "harness.list",
    "harness.models",
    "approval.rules",
    "approval.rule.set",
    "item.list",
    "item.add",
    "item.set",
    "item.comment",
    "item.delete",
    "memory.read",
    "memory.write",
    "memory.files",
    "memory.delete",
    "memory.history",
    "memory.restore",
    "memory.add",
    "memory.tidy",
    "settings.get",
    "settings.set",
    "side.get",
    "side.set",
    "side.get_all",
    "side.set_all",
    "library.list",
    "library.get",
    "library.skill.write",
    "library.skill.import",
    "library.mcp.add",
    "library.mcp.update",
    "library.delete",
    "library.assign",
    "library.toggle",
    "library.undo",
    "library.take_mcp",
    "connector.catalog",
    "connector.search",
    "connector.connect",
    "connector.finish",
    "bot.library",
    "bot.skills",
    "mcp.test",
    "routine.preview",
    "routine.list",
    "routine.create",
    "routine.update",
    "routine.delete",
    "routine.run",
    "run.list",
    "worker.list",
    "worker.read",
    "worker.send",
    "worker.stop",
    "worker.remove",
    "worker.pr.refresh",
];

pub fn router(daemon: Arc<Daemon>) -> Router {
    Router::new()
        .route("/rpc", get(ws_handler))
        .route("/health", get(|| async { "ok" }))
        .merge(crate::mcp::routes())
        .merge(crate::mcp_ext::routes())
        .merge(crate::connectors::routes())
        .merge(crate::workers::routes())
        .merge(crate::routines::routes())
        .merge(crate::screens::routes())
        .merge(crate::pane::routes())
        .merge(crate::proxy::routes())
        .merge(crate::openrouter::routes())
        .with_state(daemon)
}

/// Compare without leaking where the strings differ.
pub fn token_eq(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// Who a request's `Authorization: Bearer` header belongs to, if it has a good one.
pub fn bearer_who(d: &Daemon, headers: &HeaderMap, peer: &SocketAddr) -> Option<Who> {
    let token = headers
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))?;
    d.check_token(token, peer.ip().is_loopback()).ok()
}

async fn ws_handler(
    ws: WebSocketUpgrade,
    State(d): State<Arc<Daemon>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    net: Option<axum::Extension<crate::network::NetStop>>,
) -> Response {
    let who = bearer_who(&d, &headers, &peer);
    let stop = net.map(|axum::Extension(n)| n.0);
    ws.on_upgrade(move |socket| connection(socket, d, who, peer.ip().is_loopback(), stop))
}

enum Out {
    Text(String),
    Close,
}

/// Per-socket state.
pub struct Conn {
    authed: AtomicBool,
    /// The client is on this machine.
    local_peer: bool,
    /// The paired device this connection belongs to, and the handle that closes it on a revoke.
    device: Mutex<Option<(String, CancellationToken)>>,
    /// Cancelled to close this connection from the daemon's side.
    kick: CancellationToken,
    /// Chats whose live events this client wants.
    subs: Mutex<HashSet<String>>,
    out: mpsc::UnboundedSender<Out>,
}

impl Conn {
    fn send(&self, v: Value) {
        let _ = self.out.send(Out::Text(v.to_string()));
    }
    fn notify(&self, method: &str, params: Value) {
        self.send(json!({ "jsonrpc": "2.0", "method": method, "params": params }));
    }
    /// Mark the connection as authenticated. A device's connection closes when it is revoked.
    fn admit(&self, d: &Daemon, who: &Who) {
        if let Who::Device(id) = who {
            let handle = d.device_joined(id);
            let (kick, mine) = (self.kick.clone(), handle.clone());
            tokio::spawn(async move {
                mine.cancelled().await;
                kick.cancel();
            });
            *lock(&self.device) = Some((id.clone(), handle));
        }
        self.authed.store(true, Ordering::SeqCst);
    }
    /// The id of the device this connection belongs to, if it is not this machine's own.
    pub fn device_id(&self) -> Option<String> {
        lock(&self.device).as_ref().map(|(id, _)| id.clone())
    }
}

/// `net_stop` is set for a connection that came in on the network listener: it closes when the
/// owner stops listening there.
async fn connection(
    socket: WebSocket,
    d: Arc<Daemon>,
    who: Option<Who>,
    local_peer: bool,
    net_stop: Option<CancellationToken>,
) {
    let (mut sink, mut stream) = socket.split();
    let (out, mut out_rx) = mpsc::unbounded_channel();
    let conn = Arc::new(Conn {
        authed: AtomicBool::new(false),
        local_peer,
        device: Mutex::new(None),
        kick: CancellationToken::new(),
        subs: Mutex::new(HashSet::new()),
        out,
    });
    if let Some(who) = &who {
        conn.admit(&d, who);
    }
    if let Some(stop) = net_stop {
        let kick = conn.kick.clone();
        tokio::spawn(async move {
            tokio::select! {
                _ = stop.cancelled() => kick.cancel(),
                _ = kick.cancelled() => {}
            }
        });
    }

    let writer = tokio::spawn(async move {
        while let Some(o) = out_rx.recv().await {
            match o {
                Out::Text(s) => {
                    if sink.send(WsMessage::Text(s.into())).await.is_err() {
                        break;
                    }
                }
                Out::Close => {
                    let _ = sink.close().await;
                    break;
                }
            }
        }
    });

    let mut signals = d.hub.subscribe();
    let fwd_conn = conn.clone();
    let forward = tokio::spawn(async move {
        use tokio::sync::broadcast::error::RecvError;
        loop {
            match signals.recv().await {
                Ok(_) if !fwd_conn.authed.load(Ordering::SeqCst) => {}
                Ok(Signal::Changed(topic)) => fwd_conn.notify("changed", json!({ "topic": topic })),
                Ok(Signal::Chat { chat_id, event }) => {
                    if lock(&fwd_conn.subs).contains(&chat_id) {
                        fwd_conn.notify("chat.event", json!({ "chat_id": chat_id, "event": event }));
                    }
                }
                // Missed signals: tell the client to re-read everything.
                Err(RecvError::Lagged(_)) => fwd_conn.notify("changed", json!({ "topic": "*" })),
                Err(RecvError::Closed) => break,
            }
        }
    });

    loop {
        let msg = tokio::select! {
            m = stream.next() => m,
            _ = d.shutdown.cancelled() => None,
            _ = conn.kick.cancelled() => None,
        };
        match msg {
            Some(Ok(WsMessage::Text(text))) => handle_text(&d, &conn, text.as_str()),
            Some(Ok(WsMessage::Close(_))) | Some(Err(_)) | None => break,
            Some(Ok(_)) => {}
        }
    }
    forward.abort();
    conn.authed.store(false, Ordering::SeqCst);
    let device = lock(&conn.device).take();
    if let Some((id, handle)) = device {
        d.device_left(&id, &handle);
    }
    let _ = conn.out.send(Out::Close);
    let _ = writer.await;
}

fn error_response(id: Value, e: &RpcErr) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": e.code, "message": e.message } })
}

fn handle_text(d: &Arc<Daemon>, conn: &Arc<Conn>, text: &str) {
    let req: RpcRequest = match serde_json::from_str(text) {
        Ok(r) => r,
        Err(e) => {
            conn.send(error_response(Value::Null, &RpcErr::new(codes::PARSE, e.to_string())));
            return;
        }
    };
    let id = req.id.clone().unwrap_or(Value::Null);
    if req.method == "auth" {
        let token = req.params.get("token").and_then(Value::as_str).unwrap_or("");
        match d.check_token(token, conn.local_peer) {
            Ok(who) => {
                conn.admit(d, &who);
                conn.send(json!({ "jsonrpc": "2.0", "id": id, "result": { "host": d.host_info() } }));
            }
            Err(e) => {
                conn.send(error_response(id, &e));
                let _ = conn.out.send(Out::Close);
            }
        }
        return;
    }
    // A new client trades a pairing link's one-time code for its own token.
    if req.method == "pair" {
        let text = |k: &str| req.params.get(k).and_then(Value::as_str).unwrap_or("");
        match d.pair(text("code"), text("name")) {
            Ok((device, token)) => {
                conn.admit(d, &Who::Device(device.id.clone()));
                conn.send(json!({ "jsonrpc": "2.0", "id": id, "result": { "host": d.host_info(), "token": token, "device": device } }));
            }
            Err(e) => {
                conn.send(error_response(id, &e));
                let _ = conn.out.send(Out::Close);
            }
        }
        return;
    }
    if !conn.authed.load(Ordering::SeqCst) {
        conn.send(error_response(id, &RpcErr::new(codes::UNAUTHORIZED, "authenticate first")));
        let _ = conn.out.send(Out::Close);
        return;
    }
    let (d, conn) = (d.clone(), conn.clone());
    tokio::spawn(async move {
        let result = dispatch(&d, Some(&conn), &req.method, req.params).await;
        if req.id.is_some() {
            conn.send(match result {
                Ok(v) => json!({ "jsonrpc": "2.0", "id": id, "result": v }),
                Err(e) => error_response(id, &e),
            });
        }
    });
}

fn p<T: DeserializeOwned>(v: Value) -> RpcResult<T> {
    serde_json::from_value(v).map_err(|e| RpcErr::invalid(e.to_string()))
}

fn ok<T: Serialize>(v: T) -> RpcResult<Value> {
    Ok(serde_json::to_value(v)?)
}

#[derive(Deserialize)]
struct IdP {
    id: String,
}
#[derive(Deserialize)]
struct HarnessP {
    harness: String,
}
#[derive(Deserialize)]
struct ProjectP {
    project_id: String,
}
#[derive(Deserialize)]
struct AvatarP {
    bot_id: String,
    #[serde(default)]
    data_url: Option<String>,
}

#[derive(Deserialize)]
struct BotP {
    bot_id: String,
}
use NamedP as P;
#[derive(Deserialize)]
struct NamedP {
    bot_id: String,
    #[serde(default)]
    name: Option<String>,
}
#[derive(Deserialize)]
struct OptBotP {
    #[serde(default)]
    bot_id: Option<String>,
}
/// A bot's memory (`bot_id`) or a group's (`chat_id`).
#[derive(Deserialize)]
struct OwnerP {
    #[serde(default)]
    bot_id: Option<String>,
    #[serde(default)]
    chat_id: Option<String>,
}
#[derive(Deserialize)]
struct ChatP {
    chat_id: String,
}

/// Run one RPC method. `conn` is `None` for calls that don't come from a socket (tests, CLI in-process).
pub async fn dispatch(
    d: &Arc<Daemon>,
    conn: Option<&Arc<Conn>>,
    method: &str,
    params: Value,
) -> RpcResult<Value> {
    // A paired device without full control.
    let limited = conn.and_then(|c| c.device_id()).is_some_and(|dev| !d.device_full(Some(&dev)));
    const LIMITED_SAYS: &str =
        "This device has limited access. Turn on Full control for it in Settings › Devices on the host.";
    if limited && !LIMITED.contains(&method) {
        return Err(RpcErr::refused(LIMITED_SAYS));
    }
    match method {
        "auth" => ok(json!({ "host": d.host_info() })),
        "host.info" => ok(d.host_info()),
        "host.pair_link" => {
            #[derive(Deserialize, Default)]
            struct P {
                #[serde(default)]
                address: Option<String>,
            }
            let P { address } = if params.is_null() { P::default() } else { p(params)? };
            let by = conn.and_then(|c| c.device_id());
            ok(d.pair_link(address.as_deref(), by.as_deref())?)
        }
        "host.network" => ok(d.network_status().await),
        "host.isolation" => ok(d.isolation_support()),
        "host.vm_setup" => ok(d.vm_setup().await?),
        // Where this computer listens is the owner's call on the Mac itself, not a paired device's.
        "host.listen" => {
            if conn.is_some_and(|c| c.device_id().is_some()) {
                return Err(RpcErr::refused("only this computer can change where it listens"));
            }
            #[derive(Deserialize)]
            struct P {
                ip: Option<String>,
            }
            let P { ip } = p(params)?;
            ok(d.network_listen(ip.as_deref()).await?)
        }
        // Adding a server runs `ssh` with the owner's keys: this computer's own app and CLI only, never
        // a paired device (and bots have no tool for it).
        m if m.starts_with("server.") && conn.is_some_and(|c| c.device_id().is_some() || !c.local_peer) => {
            Err(RpcErr::refused("only this computer can add or remove servers"))
        }
        "server.targets" => ok(d.server_targets().await),
        // The servers this host looks after hold a token of this host's own: only this computer's app
        // and CLI hand them over or take them away.
        m if m.starts_with("peer.") && conn.is_some_and(|c| c.device_id().is_some() || !c.local_peer) => {
            Err(RpcErr::refused("only this computer links the servers its Bosun looks after"))
        }
        "peer.list" => ok(d.peers()),
        "peer.add" => {
            #[derive(Deserialize)]
            struct P {
                link: String,
            }
            ok(d.peer_add(&p::<P>(params)?.link).await?)
        }
        "peer.remove" => {
            let IdP { id } = p(params)?;
            d.peer_remove(&id).await?;
            ok(json!({}))
        }
        // Another host's main bot, through that host's own device token here. This host's rules
        // decide; a change that needs the owner goes back as a card there.
        "manage.remote" => {
            #[derive(Deserialize)]
            struct P {
                tool: String,
                #[serde(default)]
                args: Value,
                #[serde(default)]
                from_owner: bool,
                #[serde(default)]
                from: String,
            }
            let P { tool, args, from_owner, from } = p(params)?;
            if !crate::manage::is_manage_tool(&tool) || matches!(tool.as_str(), "server_list") {
                return Err(RpcErr::invalid(format!("no tool {tool}")));
            }
            let args = if args.is_null() { json!({}) } else { args };
            let from = from.chars().filter(|c| !c.is_control()).take(60).collect::<String>();
            match d.manage_decide(&tool, &args, from_owner, &from).await.map_err(RpcErr::refused)? {
                crate::manage::Decided::Done(text) => ok(json!({ "text": text })),
                // The change stays here; the asking host gets a one-time id for it, so what is
                // carried out on the owner's yes is exactly what this host decided to ask about.
                crate::manage::Decided::Ask { intent, details, change } => {
                    let id = uuid::Uuid::new_v4().simple().to_string();
                    d.db.kv_set(&format!("held_change:{id}"), &change.to_string())?;
                    ok(json!({ "ask": { "intent": intent, "details": details, "change": { "held": id } } }))
                }
            }
        }
        "manage.remote_run" => {
            #[derive(Deserialize)]
            struct P {
                change: Value,
            }
            let id = p::<P>(params)?.change["held"].as_str().unwrap_or_default().to_string();
            let held = (!id.is_empty() && id.chars().all(|c| c.is_ascii_hexdigit()))
                .then(|| d.db.kv_take(&format!("held_change:{id}")))
                .transpose()?
                .flatten()
                .ok_or_else(|| {
                    RpcErr::refused("that change was not asked about here, or was done already")
                })?;
            let change: Value = serde_json::from_str(&held).map_err(RpcErr::internal)?;
            let text = d.run_change(&change).await.map_err(RpcErr::refused)?;
            ok(json!({ "text": text }))
        }
        "server.check" | "server.install" => {
            #[derive(Deserialize)]
            struct P {
                target: String,
                #[serde(default)]
                port: Option<u16>,
                #[serde(default)]
                method: Option<String>,
                #[serde(default)]
                network: Option<String>,
                #[serde(default)]
                keep_running_without_login: bool,
            }
            let P { target, port, method: how, network, keep_running_without_login } = p(params)?;
            let choice = crate::servers::Choice {
                method: how,
                network,
                port: port.unwrap_or(crate::servers::DEFAULT_PORT),
                linger: keep_running_without_login,
            };
            if method == "server.check" {
                ok(d.server_check(target.trim(), &choice).await?)
            } else {
                ok(d.server_install(target.trim(), choice).await?)
            }
        }
        "server.alternatives" => {
            #[derive(Deserialize)]
            struct P {
                target: String,
            }
            ok(d.server_alternatives(p::<P>(params)?.target.trim()).await?)
        }
        "server.job" => ok(d.server_job(&p::<IdP>(params)?.id)?),
        "server.take_link" => ok(d.server_take_link(&p::<IdP>(params)?.id)?),
        "server.cancel" => {
            d.server_cancel(&p::<IdP>(params)?.id)?;
            ok(json!({}))
        }
        // Drop the record of a server that is gone, without contacting it.
        "server.forget" => {
            d.server_forget(&p::<IdP>(params)?.id)?;
            ok(json!({}))
        }
        "server.hostkey" | "server.trust_key" => {
            #[derive(Deserialize)]
            struct P {
                target: String,
                #[serde(default)]
                fingerprint: String,
            }
            let P { target, fingerprint } = p(params)?;
            if method == "server.hostkey" {
                ok(d.server_hostkey(target.trim()).await?)
            } else {
                d.server_trust_key(target.trim(), &fingerprint).await?;
                ok(json!({}))
            }
        }
        "server.list" => ok(d.servers()?),
        "server.remove" => {
            #[derive(Deserialize)]
            struct P {
                id: String,
                #[serde(default)]
                delete_data: bool,
            }
            let P { id, delete_data } = p(params)?;
            d.server_remove(&id, delete_data).await?;
            ok(json!({}))
        }
        "pair" => Err(RpcErr::refused("this connection is already paired")),
        "device.list" => ok(d.devices()?),
        // Which devices may do everything is this computer's call, as where it listens is.
        "device.set_full_control" => {
            if conn.is_some_and(|c| c.device_id().is_some() || !c.local_peer) {
                return Err(RpcErr::refused("only this computer can change what a device may do"));
            }
            #[derive(Deserialize)]
            struct P {
                id: String,
                on: bool,
            }
            let P { id, on } = p(params)?;
            d.set_device_full_control(&id, on)?;
            ok(json!({}))
        }
        "device.revoke" => {
            let IdP { id } = p(params)?;
            d.revoke_device(&id)?;
            ok(json!({}))
        }
        // A device gives up its own access (the app's "remove this host").
        "device.leave" => {
            if let Some(id) = conn.and_then(|c| c.device_id()) {
                d.revoke_device(&id)?;
            }
            ok(json!({}))
        }
        "host.rename" => {
            #[derive(Deserialize)]
            struct P {
                name: String,
                tag: String,
            }
            let P { name, tag } = p(params)?;
            d.db.set_local_host(&name, &tag)?;
            {
                let mut host = lock(&d.host);
                host.name = name;
                host.tag = tag;
            }
            d.hub.changed("host");
            ok(d.host_info())
        }
        "project.list" => ok(d.db.projects()?),
        "project.get" => ok(d.db.project(&p::<IdP>(params)?.id)?),
        "project.check" => {
            #[derive(Deserialize)]
            struct P {
                path: String,
            }
            ok(d.check_project(&p::<P>(params)?.path))
        }
        "suggest.repos" => ok(d.suggest_repos()?),
        "suggest.project" => {
            let IdP { id } = p(params)?;
            ok(d.suggest_project(&id)?)
        }
        "suggest.tools" => {
            #[derive(Deserialize)]
            struct P {
                bot_id: String,
            }
            let tools = d.suggest_tools(&p::<P>(params)?.bot_id)?;
            ok(tools
                .into_iter()
                .map(|(tool, note)| json!({ "tool": tool, "note": note }))
                .collect::<Vec<_>>())
        }
        "suggest.config_dirs" => {
            #[derive(Deserialize)]
            struct P {
                harness: String,
            }
            ok(d.suggest_config_dirs(&p::<P>(params)?.harness))
        }
        "suggest.github" => ok(d.suggest_github().await),
        "project.add" => ok(d.add_project(p(params)?)?),
        "project.update" => ok(d.update_project(p(params)?)?),
        "project.status" => ok(d.project_status(&p::<IdP>(params)?.id).await?),
        "project.pulls" => ok(d.project_pulls(p(params)?).await?),
        "project.worktrees.prune" => ok(d.prune_worktrees(&p::<IdP>(params)?.id).await?),
        "command.list" => ok(d.list_commands(&p::<ProjectP>(params)?.project_id)?),
        "command.start" => ok(d.start_command(p(params)?)?),
        "command.stop" => ok(d.stop_command(p(params)?)?),
        "command.log" => ok(d.command_log(p(params)?)?),
        "command.suggest" => ok(d.suggest_commands(&p::<ProjectP>(params)?.project_id)?),
        // The owner's own shells. This computer's app and CLI may open them; a paired device only when
        // the owner turned on "Allow shells from paired devices" on this computer.
        m if m.starts_with("shell.")
            && conn.is_some_and(|c| c.device_id().is_some())
            && !d.app_settings().device_shells =>
        {
            Err(RpcErr::refused(
                "shells from paired devices are off; turn them on in Settings › Devices on this computer",
            ))
        }
        "shell.list" => ok(d.list_shells(&p::<BotP>(params)?.bot_id)),
        "shell.start" => ok(d.start_shell(p(params)?)?),
        "shell.close" => {
            d.close_shell(&p::<IdP>(params)?.id)?;
            ok(json!({}))
        }
        "shell.read" => {
            #[derive(Deserialize)]
            struct P {
                id: String,
                #[serde(default)]
                lines: Option<usize>,
            }
            let P { id, lines } = p(params)?;
            ok(d.read_shell(&id, lines.unwrap_or(200))?)
        }
        "pane.get" => ok(d.pane(&p::<BotP>(params)?.bot_id)?),
        "pane.open" => ok(d.pane_open(p(params)?)?),
        "pane.close" => ok(d.pane_close(&p::<BotP>(params)?.bot_id)?),
        "pane.report" => ok(d.pane_report(p(params)?)?),
        "pane.take" => ok(d.pane_take()),
        "pane.done" => ok(d.pane_done(p(params)?)?),
        "git.log" => ok(d.git_log(p(params)?).await?),
        "git.refs" => ok(d.git_refs(p(params)?).await?),
        "git.status" => ok(d.git_status(p(params)?).await?),
        "git.diff" => ok(d.git_diff(p(params)?).await?),
        "git.commit.show" => ok(d.git_commit_show(p(params)?).await?),
        "git.stashes" => ok(d.git_stashes(p(params)?).await?),
        "git.stage" => ok(d.git_stage(p(params)?).await?),
        "git.unstage" => ok(d.git_unstage(p(params)?).await?),
        "git.discard" => ok(d.git_discard(p(params)?).await?),
        "git.commit" => ok(d.git_commit(p(params)?).await?),
        "git.branch.create" => ok(d.git_branch_create(p(params)?).await?),
        "git.branch.switch" => ok(d.git_branch_switch(p(params)?).await?),
        "git.stash.push" => ok(d.git_stash_push(p(params)?).await?),
        "git.stash.pop" => ok(d.git_stash_pop(p(params)?).await?),
        "git.push" => ok(d.git_push(p(params)?).await?),
        "git.fetch" => ok(d.git_fetch(p(params)?).await?),
        "git.pull" => ok(d.git_pull(p(params)?).await?),
        "git.merge" => ok(d.git_merge(p(params)?).await?),
        "git.rebase" => ok(d.git_rebase(p(params)?).await?),
        "git.resolve" => ok(d.git_resolve(p(params)?).await?),
        "git.op.continue" => ok(d.git_op_continue(p(params)?).await?),
        "git.op.abort" => ok(d.git_op_abort(p(params)?).await?),
        "file.tree" => ok(d.file_tree(p(params)?).await?),
        "file.read" => ok(d.file_read(p(params)?).await?),
        "file.write" => ok(d.file_write(p(params)?).await?),
        "file.find" => ok(d.file_find(p(params)?).await?),
        "project.remove" => {
            let id = p::<IdP>(params)?.id;
            // The manager's computer and its disk go with it.
            if let Some(bot) = d.db.project_bot(&id)?
                && d.db.sandbox_for(&bot.id)?.is_some()
            {
                d.computer_destroy(&bot.id).await.map_err(RpcErr::refused)?;
            }
            ok(d.remove_project(&id)?)
        }
        "account.list" => ok(d.db.accounts()?),
        "account.defaults" => ok(d.default_accounts().await),
        "account.add" => {
            #[derive(Deserialize)]
            struct P {
                name: String,
                harness: String,
                #[serde(default)]
                config_dir: String,
                #[serde(default)]
                fallback_order: i64,
                #[serde(default)]
                kind: String,
                #[serde(default)]
                provider: String,
                #[serde(default)]
                base_url: String,
                #[serde(default)]
                vault_key: String,
                #[serde(default)]
                model: String,
            }
            let P { name, harness, config_dir, fallback_order, kind, provider, base_url, vault_key, model } =
                p(params)?;
            ok(d.add_account(Account {
                id: String::new(),
                name,
                harness,
                config_dir,
                fallback_order,
                kind,
                provider,
                base_url,
                vault_key,
                model,
                email: String::new(),
                plan: String::new(),
            })?)
        }
        "account.balance" => ok(d.key_balance(&p::<IdP>(params)?.id).await?),
        "localtool.list" => ok(d.local_tools().await?),
        "localmodel.servers" => ok(d.local_servers().await),
        "localmodel.start" => {
            #[derive(Deserialize)]
            struct P {
                kind: String,
            }
            ok(d.local_start(&p::<P>(params)?.kind)?)
        }
        "sim.status" => ok(d.sim_status().await),
        "sim.setup" | "sim.cancel" => {
            #[derive(Deserialize)]
            struct P {
                platform: String,
            }
            let platform = p::<P>(params)?.platform;
            if method == "sim.setup" { ok(d.sim_setup(&platform)?) } else { ok(d.sim_cancel(&platform)?) }
        }
        "sim.used" | "sim.use" => {
            #[derive(Deserialize)]
            struct P {
                bot_id: String,
                #[serde(default)]
                id: String,
            }
            let a = p::<P>(params)?;
            d.db.bot(&a.bot_id)?;
            if method == "sim.use" {
                d.sim_find(Some(&a.id)).await.map_err(RpcErr::invalid)?;
                d.sim_used_by(&a.bot_id, &a.id);
                return ok(());
            }
            ok(d.sim_used(&a.bot_id))
        }
        "sim.boot" | "sim.shutdown" | "sim.view" | "sim.screenshot" | "sim.tap" | "sim.swipe"
        | "sim.type" | "sim.button" => {
            #[derive(Deserialize)]
            struct P {
                id: String,
                #[serde(default)]
                x: f64,
                #[serde(default)]
                y: f64,
                #[serde(default)]
                x2: f64,
                #[serde(default)]
                y2: f64,
                #[serde(default)]
                text: String,
                #[serde(default)]
                name: String,
            }
            let a = p::<P>(params)?;
            let r = |e: String| RpcErr::refused(e);
            match method {
                "sim.boot" => ok(d.sim_boot(&a.id).await.map_err(r)?),
                "sim.shutdown" => ok(d.sim_shutdown(&a.id).await.map_err(r)?),
                "sim.view" => ok(d.sim_view(&a.id).await.map_err(r)?),
                "sim.screenshot" => {
                    use base64::Engine;
                    let png = d.sim_screenshot(&a.id).await.map_err(r)?;
                    ok(base64::engine::general_purpose::STANDARD.encode(png))
                }
                "sim.tap" => ok(d.sim_tap(&a.id, a.x, a.y).await.map_err(r)?),
                "sim.swipe" => ok(d.sim_swipe(&a.id, (a.x, a.y), (a.x2, a.y2)).await.map_err(r)?),
                "sim.type" => ok(d.sim_type(&a.id, &a.text).await.map_err(r)?),
                _ => ok(d.sim_button(&a.id, &a.name).await.map_err(r)?),
            }
        }
        "localtool.install" => {
            #[derive(Deserialize)]
            struct P {
                id: String,
                #[serde(default)]
                model: Option<String>,
            }
            let P { id, model } = p(params)?;
            ok(d.local_tool_install(&id, model.as_deref())?)
        }
        "localtool.select" | "localtool.model.remove" => {
            #[derive(Deserialize)]
            struct P {
                id: String,
                model: String,
            }
            let P { id, model } = p(params)?;
            if method == "localtool.select" {
                ok(d.local_tool_select(&id, &model).await?)
            } else {
                ok(d.local_tool_model_remove(&id, &model).await?)
            }
        }
        "localtool.cancel" => ok(d.local_tool_cancel(&p::<IdP>(params)?.id)?),
        "localtool.give" => {
            #[derive(Deserialize)]
            struct P {
                id: String,
                bot_id: String,
                on: bool,
            }
            let P { id, bot_id, on } = p(params)?;
            ok(d.local_tool_give(&id, &bot_id, on).await?)
        }
        "localtool.remove" => ok(d.local_tool_remove(&p::<IdP>(params)?.id).await?),
        "usage.summary" => ok(d.usage_summary(p(params)?)?),
        "usage.list" => ok(d.usage_list(p(params)?)?),
        "usage.by" => ok(d.usage_by(p(params)?)?),
        "usage.bot" => ok(d.bot_usage(&p::<IdP>(params)?.id)?),
        "usage.limits" => ok(d.account_limits()?),
        "budget.get" => {
            #[derive(Deserialize)]
            struct P {
                scope: String,
                scope_id: String,
            }
            let P { scope, scope_id } = p(params)?;
            ok(d.budget_state(&scope, &scope_id)?)
        }
        "budget.set" => ok(d.set_budget(p(params)?)?),
        "prices.info" => ok(d.price_info()),
        "prices.refresh" => ok(d.refresh_prices().await?),
        "model.list" => ok(d.model_ids()),
        "model.choices" => ok(d.model_groups(&p::<HarnessP>(params)?.harness).await),
        "agent.list" => ok(d.agent_list().await?),
        "agent.signin.add" => ok(d.signin_start(&p::<HarnessP>(params)?.harness)?),
        "agent.signin.again" => {
            #[derive(Deserialize)]
            struct P {
                harness: String,
                #[serde(default)]
                id: String,
            }
            let P { harness, id } = p(params)?;
            ok(d.signin_again(&harness, &id)?)
        }
        "agent.signin.use" => {
            #[derive(Deserialize)]
            struct P {
                harness: String,
                #[serde(default)]
                id: String,
            }
            let P { harness, id } = p(params)?;
            ok(d.use_signin(&harness, &id)?)
        }
        "agent.signin.remove" => ok(d.remove_signin(&p::<IdP>(params)?.id).await?),
        "agent.install" => ok(d.agent_job(&p::<HarnessP>(params)?.harness, "install")?),
        "agent.update" => ok(d.agent_job(&p::<HarnessP>(params)?.harness, "update")?),
        "source.list" => ok(d.model_sources().await?),
        "source.add_key" => {
            #[derive(Deserialize)]
            struct P {
                provider: String,
                vault_key: String,
                #[serde(default)]
                base_url: String,
                #[serde(default)]
                name: String,
            }
            let P { provider, vault_key, base_url, name } = p(params)?;
            ok(d.add_key_source(&provider, &vault_key, &base_url, &name)?)
        }
        "source.remove" => ok(d.remove_source(&p::<IdP>(params)?.id)?),
        "source.openrouter.signin" => {
            #[derive(Deserialize)]
            struct P {
                #[serde(default)]
                paste: bool,
            }
            ok(d.openrouter_signin_start("", "", p::<P>(params)?.paste)?)
        }
        "account.remove" => ok(d.remove_account(&p::<IdP>(params)?.id).await?),
        "account.signin.start" => {
            #[derive(Deserialize)]
            struct P {
                harness: String,
                /// "openrouter": sign in with OpenRouter for an API account; none: the CLI's own.
                #[serde(default)]
                provider: Option<String>,
                #[serde(default)]
                model: Option<String>,
                /// OpenRouter shows a code to paste instead of coming back to this computer.
                #[serde(default)]
                paste: bool,
            }
            let P { harness, provider, model, paste } = p(params)?;
            match provider.as_deref() {
                Some("openrouter") => {
                    ok(d.openrouter_signin_start(&harness, model.as_deref().unwrap_or(""), paste)?)
                }
                None | Some("") => ok(d.signin_start(&harness)?),
                Some(other) => Err(RpcErr::invalid(format!("no sign-in for {other}"))),
            }
        }
        "account.signin.code" => {
            #[derive(Deserialize)]
            struct P {
                id: String,
                code: String,
            }
            let P { id, code } = p(params)?;
            ok(d.openrouter_signin_code(&id, &code, None).await?)
        }
        "account.signin.get" => ok(d.signin_get(&p::<IdP>(params)?.id)?),
        "account.signin.cancel" => ok(d.signin_cancel(&p::<IdP>(params)?.id)?),
        "bot.list" => ok(d.list_bots()?),
        "bot.get" => ok(d.get_bot(&p::<IdP>(params)?.id)?),
        "bot.create" => ok(d.create_bot(p(params)?)?),
        "bot.update" => ok(d.update_bot(p(params)?)?),
        "bot.set_avatar" => {
            let a: AvatarP = p(params)?;
            ok(d.set_avatar(&a.bot_id, a.data_url.as_deref())?)
        }
        "bot.avatar" => ok(json!({ "data_url": d.avatar(&p::<BotP>(params)?.bot_id)? })),
        "bot.delete" => {
            let id = p::<IdP>(params)?.id;
            // The bot's computer and its disk go with it.
            if d.db.sandbox_for(&id)?.is_some() {
                d.computer_destroy(&id).await.map_err(RpcErr::refused)?;
            }
            ok(d.delete_bot(&id)?)
        }
        "computer.list" => ok(d.computers().await?),
        "computer.start" => {
            d.computer_up(&p::<BotP>(params)?.bot_id).await.map_err(RpcErr::refused)?;
            ok(Value::Null)
        }
        "computer.stop" => ok(d.computer_stop(&p::<BotP>(params)?.bot_id).await.map_err(RpcErr::refused)?),
        "computer.destroy" => {
            ok(d.computer_destroy(&p::<BotP>(params)?.bot_id).await.map_err(RpcErr::refused)?)
        }
        "computer.set_mode" => {
            #[derive(Deserialize)]
            struct P {
                bot_id: String,
                mode: String,
            }
            let P { bot_id, mode } = p(params)?;
            ok(d.set_computer_mode(&bot_id, &mode).map_err(RpcErr::refused)?)
        }
        "computer.screen" => {
            #[derive(Deserialize)]
            struct P {
                bot_id: String,
                #[serde(default)]
                control: bool,
            }
            let P { bot_id, control } = p(params)?;
            ok(d.computer_screen(&bot_id, control).await.map_err(RpcErr::refused)?)
        }
        "computer.release" => {
            ok(d.computer_release(&p::<BotP>(params)?.bot_id).await.map_err(RpcErr::refused)?)
        }
        "shot.get" => ok(d.shot(&p::<IdP>(params)?.id)?),
        "vault.list" => ok(d.vault_list()?),
        "vault.add" => ok(d.vault_add(p(params)?)?),
        "vault.delete" => ok(d.vault_delete(&p::<IdP>(params)?.id)?),
        "vault.set_totp" => {
            let VaultSetTotp { id, totp_seed } = p(params)?;
            ok(d.vault_set_totp(&id, totp_seed)?)
        }
        // The browsers are this computer's: their cookies are read here, for this computer's app only.
        "cookies.import" | "cookies.browsers"
            if conn.is_some_and(|c| c.device_id().is_some() || !c.local_peer) =>
        {
            Err(RpcErr::refused("only this computer can read its browsers' cookies"))
        }
        "cookies.browsers" => ok(d.cookie_browsers()),
        "cookies.import" => {
            #[derive(Deserialize)]
            struct P {
                browser: String,
                profile: String,
                domains: Vec<String>,
            }
            let P { browser, profile, domains } = p(params)?;
            ok(d.import_cookies(&browser, &profile, &domains)?)
        }
        "group.list" => ok(d.list_groups()?),
        "group.create" => {
            #[derive(Deserialize)]
            struct P {
                name: String,
                bot_ids: Vec<String>,
            }
            let P { name, bot_ids } = p(params)?;
            ok(d.create_group(&name, &bot_ids)?)
        }
        "group.update" => {
            #[derive(Deserialize)]
            struct P {
                chat_id: String,
                #[serde(default)]
                name: Option<String>,
                #[serde(default)]
                bot_ids: Option<Vec<String>>,
            }
            let P { chat_id, name, bot_ids } = p(params)?;
            ok(d.update_group(&chat_id, name, bot_ids)?)
        }
        "group.delete" => ok(d.delete_group(&p::<ChatP>(params)?.chat_id)?),
        "group.memory.get" => ok(d.group_memory_read(&p::<ChatP>(params)?.chat_id)?),
        "group.memory.set" => {
            #[derive(Deserialize)]
            struct P {
                chat_id: String,
                text: String,
            }
            let P { chat_id, text } = p(params)?;
            ok(d.group_memory_write(&chat_id, &text)?)
        }
        "chat.list" => ok(d.db.chats()?),
        "chat.get" => ok(d.db.chat(&p::<ChatP>(params)?.chat_id)?),
        "chat.messages" => {
            #[derive(Deserialize)]
            struct P {
                chat_id: String,
                #[serde(default)]
                before_seq: Option<i64>,
                #[serde(default)]
                limit: Option<i64>,
            }
            let P { chat_id, before_seq, limit } = p(params)?;
            ok(d.chat_messages(&chat_id, before_seq, limit.unwrap_or(100).clamp(1, 1000))?)
        }
        "chat.send" => {
            #[derive(Deserialize)]
            struct P {
                chat_id: String,
                text: String,
                #[serde(default)]
                attachments: Vec<Attachment>,
                #[serde(default)]
                mentions: Vec<MentionRef>,
                /// A skill the owner picked with `/`: the turn is asked to use it.
                #[serde(default)]
                skill: Option<String>,
            }
            #[derive(Deserialize)]
            struct Attachment {
                name: String,
                path: String,
            }
            let P { chat_id, text, attachments, mentions, skill } = p(params)?;
            let skill = skill.map(|s| s.trim().trim_start_matches('/').to_string()).filter(|s| !s.is_empty());
            if text.trim().is_empty() && attachments.is_empty() && skill.is_none() {
                return Err(RpcErr::invalid("empty message"));
            }
            // A limited device attaches only what it uploaded: never a path of its choosing.
            if limited {
                let uploads = std::fs::canonicalize(d.config.home.join("uploads")).ok();
                let ours = |path: &str| {
                    let real = std::fs::canonicalize(path).ok();
                    matches!((&real, &uploads), (Some(r), Some(u)) if r.starts_with(u))
                };
                if !attachments.iter().all(|a| ours(&a.path)) {
                    return Err(RpcErr::refused(LIMITED_SAYS));
                }
            }
            let files = attachments.into_iter().map(|a| (a.name, a.path)).collect();
            ok(d.user_message_from(&chat_id, &text, files, &mentions, skill.as_deref(), limited)?)
        }
        "chat.subscribe" => {
            let chat_id = p::<ChatP>(params)?.chat_id;
            if let Some(c) = conn {
                lock(&c.subs).insert(chat_id);
            }
            ok(())
        }
        "chat.unsubscribe" => {
            let chat_id = p::<ChatP>(params)?.chat_id;
            if let Some(c) = conn {
                lock(&c.subs).remove(&chat_id);
            }
            ok(())
        }
        "chat.seed" => {
            // Test helper: fill a chat with messages. Only when the fake harness is configured.
            #[derive(Deserialize)]
            struct P {
                chat_id: String,
                count: u32,
                /// Also put a table in every tenth message and an answered decision in every
                /// twentieth, for the phone trial's long chat.
                #[serde(default)]
                rich: bool,
            }
            let P { chat_id, count, rich } = p(params)?;
            if d.config.fake_harness.is_none() {
                return Err(RpcErr::refused("chat.seed is only for test daemons"));
            }
            let chat = d.db.chat(&chat_id)?;
            let bot = chat.bot_ids.first().cloned();
            for i in 0..count {
                let (role, bot_id) = if i % 2 == 0 { (Role::User, None) } else { (Role::Bot, bot.clone()) };
                let text = format!(
                    "Seeded message {} of {count}. **Markdown** with `code` and a [link](https://example.com).",
                    i + 1
                );
                let mut blocks = vec![Block::Text { text }];
                if rich && i % 2 == 1 && i % 10 == 9 {
                    blocks.push(Block::Table {
                        title: Some(format!("Builds, week {}", i / 10 + 1)),
                        columns: ["Branch", "Checks", "Time", "Owner"].map(String::from).to_vec(),
                        rows: (0..5)
                            .map(|r| {
                                vec![
                                    format!("feature/seed-{i}-{r}"),
                                    if r % 3 == 0 { "failing" } else { "passing" }.to_string(),
                                    format!("{} min", 3 + r),
                                    ["Ada", "Deck", "Mast"][r % 3].to_string(),
                                ]
                            })
                            .collect(),
                    });
                }
                if rich && i % 2 == 1 && i % 20 == 19 {
                    blocks.push(Block::Decision {
                        card_id: crate::db::new_id("card"),
                        question: format!("Merge the seed-{i} branch?"),
                        options: ["Merge", "Wait", "Close it"].map(String::from).to_vec(),
                        answer: Some("Merge".into()),
                    });
                }
                let mut m = Message {
                    id: crate::db::new_id("msg"),
                    chat_id: chat_id.clone(),
                    seq: 0,
                    role,
                    bot_id,
                    blocks,
                    status: MessageStatus::Done,
                    created_at: d.now(),
                };
                d.db.insert_message(&mut m)?;
            }
            d.hub.changed(format!("chat:{chat_id}"));
            d.hub.changed("bots");
            ok(count)
        }
        "chat.cancel" => ok(d.cancel_turn(&p::<ChatP>(params)?.chat_id)),
        "chat.queued" => ok(d.queued()),
        "chat.steer" | "chat.unqueue" => {
            #[derive(Deserialize)]
            struct P {
                chat_id: String,
                message_id: String,
            }
            let P { chat_id, message_id } = p(params)?;
            if method == "chat.steer" {
                ok(d.steer(&chat_id, &message_id)?)
            } else {
                ok(json!({ "text": d.unqueue(&chat_id, &message_id)? }))
            }
        }
        "chat.resend" => {
            #[derive(Deserialize)]
            struct P {
                message_id: String,
            }
            ok(d.resend(&p::<P>(params)?.message_id)?)
        }
        "chat.clear" => ok(d.clear_chat(&p::<ChatP>(params)?.chat_id).await?),
        "chat.archive" => {
            #[derive(Deserialize)]
            struct P {
                chat_id: String,
                #[serde(default)]
                before_seq: Option<i64>,
                #[serde(default)]
                limit: Option<i64>,
            }
            let P { chat_id, before_seq, limit } = p(params)?;
            ok(d.db.archived_messages(&chat_id, before_seq, limit.unwrap_or(50).clamp(1, 500))?)
        }
        "chat.read" => {
            #[derive(Deserialize)]
            struct P {
                chat_id: String,
                #[serde(default)]
                seq: Option<i64>,
            }
            let P { chat_id, seq } = p(params)?;
            ok(d.mark_read(&chat_id, seq, false)?)
        }
        "chat.unread" => ok(d.mark_read(&p::<ChatP>(params)?.chat_id, None, true)?),
        "chat.compact" => ok(d.compact_chat(&p::<ChatP>(params)?.chat_id).await?),
        "settings.get" => ok(d.app_settings()),
        "settings.set" => {
            // Whether devices may open shells is this computer's call, as where it listens is.
            if params.get("device_shells").is_some() && conn.is_some_and(|c| c.device_id().is_some()) {
                return Err(RpcErr::refused("only this computer can allow shells from paired devices"));
            }
            ok(d.set_app_settings(params)?)
        }
        "side.get" => ok(d.side_layout()?),
        "side.set" => ok(d.set_side_layout(p(params)?)?),
        "side.get_all" => ok(d.side_layout_all()),
        "side.set_all" => ok(d.set_side_layout_all(p(params)?)?),
        "card.answer" => {
            #[derive(Deserialize)]
            struct P {
                card_id: String,
                answer: String,
            }
            let P { card_id, answer } = p(params)?;
            // A limited device says yes or no once. It makes no rule ("always", "never"),
            // raises no budget, and does not decide a change to Bosun itself, the vault or
            // what folders an agent is trusted in.
            if limited {
                let kind = d.db.card(&card_id)?.kind;
                if matches!(kind.as_str(), "manage" | "vault" | "trust")
                    || matches!(answer.as_str(), "always" | "never" | "raise")
                {
                    return Err(RpcErr::refused(LIMITED_SAYS));
                }
            }
            ok(d.answer_card(&card_id, &answer)?)
        }
        "card.pending" => ok(d.pending_card_list()?),
        "file.upload" => {
            #[derive(Deserialize)]
            struct P {
                name: String,
                data: String,
            }
            let P { name, data } = p(params)?;
            ok(d.save_upload(&name, &data)?)
        }
        "harness.list" => ok(d.harness_names()),
        "harness.models" => {
            #[derive(Deserialize)]
            struct P {
                harness: String,
            }
            ok(d.harness_models(&p::<P>(params)?.harness).await)
        }
        "approval.rules" => {
            let rules = d.db.approval_rules(&p::<BotP>(params)?.bot_id)?;
            ok(rules
                .into_iter()
                .map(|(tool, rule)| json!({ "tool": tool, "rule": rule }))
                .collect::<Vec<_>>())
        }
        "approval.rule.set" => {
            #[derive(Deserialize)]
            struct P {
                bot_id: String,
                tool: String,
                /// "allow", "block", or "" to remove the rule.
                rule: String,
            }
            let P { bot_id, tool, rule } = p(params)?;
            match rule.as_str() {
                "" => d.db.remove_approval_rule(&bot_id, &tool)?,
                "allow" | "block" => d.db.set_approval_rule(&bot_id, &tool, &rule, d.now())?,
                _ => return Err(RpcErr::invalid("rule must be allow, block or empty")),
            }
            d.hub.changed("approvals");
            ok(())
        }
        "item.list" => ok(d.db.items(p::<OptBotP>(params)?.bot_id.as_deref())?),
        "item.add" => {
            #[derive(Deserialize)]
            struct P {
                bot_id: String,
                title: String,
                #[serde(default)]
                body: String,
                #[serde(default)]
                status: Option<ItemStatus>,
            }
            let P { bot_id, title, body, status } = p(params)?;
            ok(d.add_item(&bot_id, &title, &body, status.unwrap_or(ItemStatus::InProgress))?)
        }
        "item.set" => {
            #[derive(Deserialize)]
            struct P {
                id: String,
                #[serde(default)]
                status: Option<ItemStatus>,
                #[serde(default)]
                title: Option<String>,
                #[serde(default)]
                body: Option<String>,
            }
            let P { id, status, title, body } = p(params)?;
            ok(d.set_item(&id, status, title, body)?)
        }
        "item.comment" => {
            #[derive(Deserialize)]
            struct P {
                id: String,
                text: String,
            }
            let P { id, text } = p(params)?;
            ok(d.comment_item(&id, &text)?)
        }
        "item.delete" => ok(d.delete_item(&p::<IdP>(params)?.id)?),
        "memory.read" => {
            let P { bot_id, name } = p::<NamedP>(params)?;
            ok(d.memory_file_read(&bot_id, name.as_deref())?)
        }
        "memory.write" => {
            #[derive(Deserialize)]
            struct P {
                bot_id: String,
                #[serde(default)]
                name: Option<String>,
                text: String,
            }
            let P { bot_id, name, text } = p(params)?;
            ok(d.memory_file_write(&bot_id, name.as_deref(), &text)?)
        }
        "memory.files" => ok(d.memory_files(&p::<BotP>(params)?.bot_id)?),
        "memory.history" => {
            let o: OwnerP = p(params)?;
            ok(d.memory_history(&d.owner_for(o.bot_id.as_deref(), o.chat_id.as_deref())?)?)
        }
        "memory.restore" => {
            #[derive(Deserialize)]
            struct P {
                #[serde(flatten)]
                owner: OwnerP,
                id: i64,
            }
            let P { owner, id } = p(params)?;
            ok(d.memory_restore(&d.owner_for(owner.bot_id.as_deref(), owner.chat_id.as_deref())?, id)?)
        }
        "memory.add" => {
            // The owner's `/remember`: one dated line, no model call.
            #[derive(Deserialize)]
            struct P {
                #[serde(flatten)]
                owner: OwnerP,
                fact: String,
            }
            let P { owner, fact } = p(params)?;
            let owner = d.owner_for(owner.bot_id.as_deref(), owner.chat_id.as_deref())?;
            ok(d.memory_add_as(&owner, &fact, Some("owner"), "owner").map_err(RpcErr::invalid)?)
        }
        "memory.tidy" => ok(d.memory_tidy(&p::<BotP>(params)?.bot_id).await?),
        "memory.delete" => {
            let P { bot_id, name } = p::<NamedP>(params)?;
            ok(d.memory_file_delete(&bot_id, &name.unwrap_or_default())?)
        }
        "library.list" => {
            #[derive(Deserialize, Default)]
            struct P {
                #[serde(default)]
                kind: Option<String>,
            }
            let P { kind } = if params.is_null() { P::default() } else { p(params)? };
            ok(d.library_list(kind.as_deref()).await?)
        }
        "library.get" => ok(d.library_get(&p::<IdP>(params)?.id)?),
        "library.skill.write" => {
            #[derive(Deserialize)]
            struct F {
                path: String,
                text: String,
            }
            #[derive(Deserialize)]
            struct P {
                #[serde(default)]
                id: Option<String>,
                #[serde(default)]
                name: Option<String>,
                text: String,
                #[serde(default)]
                files: Vec<F>,
            }
            let P { id, name, text, files } = p(params)?;
            let files: Vec<(String, String)> = files.into_iter().map(|f| (f.path, f.text)).collect();
            ok(d.library_skill_write(id.as_deref(), name.as_deref(), &text, &files)?)
        }
        "library.skill.import" => {
            #[derive(Deserialize)]
            struct P {
                source: String,
            }
            ok(d.library_skill_import(&p::<P>(params)?.source).await?)
        }
        "library.mcp.add" => {
            #[derive(Deserialize)]
            struct P {
                server: McpServer,
                #[serde(default)]
                bot_ids: Vec<String>,
            }
            let P { server, bot_ids } = p(params)?;
            ok(d.library_mcp_add(server, &bot_ids, false)?.0)
        }
        "library.mcp.update" => {
            #[derive(Deserialize)]
            struct P {
                id: String,
                server: McpServer,
            }
            let P { id, server } = p(params)?;
            ok(d.library_mcp_update(&id, server)?)
        }
        "library.delete" => {
            d.library_delete(&p::<IdP>(params)?.id)?;
            ok(json!({}))
        }
        "library.assign" => {
            #[derive(Deserialize)]
            struct P {
                id: String,
                mode: String,
                #[serde(default)]
                bot_ids: Vec<String>,
            }
            let P { id, mode, bot_ids } = p(params)?;
            let item = d.library_assign(&id, &mode, &bot_ids)?;
            if id.starts_with("tool:") && mode != "none" {
                let _ = d.refresh_tool_skill().await;
            }
            ok(item)
        }
        "library.toggle" => {
            #[derive(Deserialize)]
            struct P {
                id: String,
                bot_id: String,
                on: bool,
            }
            let P { id, bot_id, on } = p(params)?;
            let item = d.library_toggle(&id, &bot_id, on)?;
            if id.starts_with("tool:") && on {
                let _ = d.refresh_tool_skill().await;
            }
            ok(item)
        }
        "library.undo" => {
            #[derive(Deserialize)]
            struct P {
                message_id: String,
            }
            ok(d.library_undo(&p::<P>(params)?.message_id)?)
        }
        "connector.catalog" => ok(d.connector_catalog()?),
        "connector.search" => {
            #[derive(Deserialize)]
            struct P {
                query: String,
            }
            ok(d.connector_search(&p::<P>(params)?.query).await?)
        }
        "connector.connect" => {
            #[derive(Deserialize)]
            struct P {
                #[serde(default)]
                url: String,
                #[serde(default)]
                name: String,
                #[serde(default)]
                item_id: Option<String>,
                #[serde(default)]
                bot_ids: Vec<String>,
                #[serde(default)]
                client_id: Option<String>,
                #[serde(default)]
                client_secret: Option<String>,
            }
            let P { url, name, item_id, bot_ids, client_id, client_secret } = p(params)?;
            let client = client_id.map(|id| (id, client_secret));
            ok(d.connector_connect(&url, &name, item_id, bot_ids, client).await?)
        }
        "connector.finish" => {
            #[derive(Deserialize)]
            struct P {
                address: String,
            }
            ok(d.connector_finish(&p::<P>(params)?.address).await?)
        }
        "library.take_mcp" => {
            // Try a bot's kept servers again (Move to Library); the ones that still fail stay.
            let id = p::<BotP>(params)?.bot_id;
            d.library_take_mcp(&id)?;
            ok(d.bot_library(&id)?)
        }
        "bot.library" => ok(d.bot_library(&p::<BotP>(params)?.bot_id)?),
        "bot.skills" => {
            let id = p::<BotP>(params)?.bot_id;
            d.db.bot(&id)?;
            ok(d.bot_skills(&id)
                .into_iter()
                .map(|s| BotSkill { name: s.name, description: s.description })
                .collect::<Vec<_>>())
        }
        "mcp.test" => {
            // The server as the settings page has it, headers and variables included; values kept
            // in the vault are filled in here and never sent back.
            #[derive(Deserialize)]
            struct P {
                /// A library server: test it as stored, and keep the result.
                #[serde(default)]
                id: Option<String>,
                #[serde(default)]
                name: String,
                #[serde(default)]
                command: String,
                #[serde(default)]
                url: String,
                #[serde(default)]
                headers: Vec<bosun_proto::McpVar>,
                #[serde(default)]
                env: Vec<bosun_proto::McpVar>,
            }
            let P { id, name, command, url, headers, env } = p(params)?;
            if let Some(id) = id.filter(|i| !i.is_empty()) {
                return ok(d.library_mcp_test(&id).await?);
            }
            // The name matters to a variable kept in the vault: only its own server may use it.
            let name = if name.is_empty() { "test".into() } else { name };
            let server = bosun_proto::McpServer {
                name,
                command,
                url,
                enabled: true,
                headers,
                env,
                oauth: String::new(),
            };
            let server = d.mcp_resolved(&server)?;
            ok(crate::botcfg::mcp_test(&server).await)
        }
        "routine.preview" => {
            #[derive(Deserialize)]
            struct P {
                expr: String,
                #[serde(default)]
                timezone: Option<String>,
            }
            let P { expr, timezone } = p(params)?;
            let tz = timezone.filter(|t| !t.is_empty()).unwrap_or_else(crate::routines::host_timezone);
            ok(crate::botcfg::cron_preview(&expr, &tz, d.now(), 3))
        }
        "routine.list" => ok(d.db.routines(p::<OptBotP>(params)?.bot_id.as_deref())?),
        "run.list" => {
            #[derive(Deserialize)]
            struct P {
                #[serde(default)]
                routine_id: Option<String>,
                #[serde(default)]
                limit: Option<i64>,
            }
            let P { routine_id, limit } = p(params)?;
            ok(d.db.runs(routine_id.as_deref(), limit.unwrap_or(50))?)
        }
        "routine.create" => ok(d.create_routine(p(params)?)?),
        "routine.update" => {
            let id = params
                .get("id")
                .and_then(Value::as_str)
                .ok_or_else(|| RpcErr::invalid("missing id"))?
                .to_string();
            ok(d.update_routine(&id, &params)?)
        }
        "routine.delete" => {
            d.delete_routine(&p::<IdP>(params)?.id)?;
            ok(())
        }
        "routine.run" => {
            #[derive(Deserialize)]
            struct P {
                id: String,
                #[serde(default)]
                test: bool,
            }
            let P { id, test } = p(params)?;
            ok(d.run_routine_now(&id, test)?)
        }
        "worker.list" => ok(d.list_workers(p::<OptBotP>(params)?.bot_id.as_deref())?),
        "worker.read" => {
            #[derive(Deserialize)]
            struct P {
                id: String,
                #[serde(default)]
                lines: Option<usize>,
            }
            let P { id, lines } = p(params)?;
            ok(d.read_worker(&id, lines.unwrap_or(40))?)
        }
        "worker.send" => {
            #[derive(Deserialize)]
            struct P {
                id: String,
                text: String,
            }
            let P { id, text } = p(params)?;
            d.send_to_worker(&id, &text).await?;
            ok(())
        }
        "worker.stop" => {
            d.stop_worker(&p::<IdP>(params)?.id)?;
            ok(())
        }
        "worker.remove" => {
            d.remove_worker(&p::<IdP>(params)?.id).await?;
            ok(())
        }
        "worker.pr.refresh" => ok(d.refresh_pr(&p::<IdP>(params)?.id).await?),
        _ => Err(RpcErr::new(codes::METHOD_NOT_FOUND, format!("unknown method {method}"))),
    }
}
