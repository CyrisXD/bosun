//! How other devices reach this computer. The daemon always listens on loopback for this computer's own app
//! and CLI. To pair a phone or another machine, the owner picks one of this computer's addresses (its
//! Tailscale address, or its address on the local network) and the daemon also listens there:
//! only there, never on every interface, and only for the routes a paired device uses.
//!
//! The choice is kept (`network.listen` in the key-value table) and opened again at start.

use std::net::{IpAddr, SocketAddr};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Router;
use axum::extract::Request;
use axum::http::StatusCode;
use axum::middleware::{self, Next};
use axum::response::Response;
use bosun_proto::{NetworkOption, NetworkStatus};
use tokio::process::Command;
use tokio_util::sync::CancellationToken;

use crate::error::{RpcErr, RpcResult};
use crate::{Daemon, lock};

const KEY: &str = "network.listen";

/// The extra listener, when there is one.
#[derive(Default)]
pub struct Network {
    pub(crate) open: Mutex<Option<(IpAddr, CancellationToken)>>,
    /// Why the kept choice could not be opened (at start, say, with Tailscale off).
    error: Mutex<String>,
}

/// Handed to the RPC socket of a connection that came in on the network listener.
#[derive(Clone)]
pub struct NetStop(pub CancellationToken);

/// Paths only this computer's own processes use: agents' tools, worker hooks, the model proxy, and
/// OpenRouter's sign-in coming back in this computer's browser. They carry their own secrets, and
/// still have no business on the network.
fn local_only(path: &str) -> bool {
    ["/mcp/", "/mcp-ext/", "/worker-hook/", "/proxy/", "/openrouter/"].iter().any(|p| path.starts_with(p))
}

/// On the main listener: the same paths answer only to this machine. It listens on loopback
/// unless started with `BOSUN_BIND` (the Docker image: `0.0.0.0` inside the container, published
/// on one address), and then another machine must not reach them either.
pub async fn refuse_local_only_remote(
    axum::extract::State(d): axum::extract::State<Arc<Daemon>>,
    axum::extract::ConnectInfo(peer): axum::extract::ConnectInfo<std::net::SocketAddr>,
    req: Request,
    next: Next,
) -> Response {
    // This machine's own programs come from loopback, or from the one address the daemon is
    // bound to (`BOSUN_BIND`), which agents then use (`local_addr`).
    if refused_here(d.addr.get().map(|a| a.ip()), peer.ip(), req.uri().path()) {
        return Response::builder().status(StatusCode::NOT_FOUND).body(Default::default()).unwrap();
    }
    next.run(req).await
}

/// A peer is this machine: loopback, or the one address the daemon is bound to (`own`).
pub(crate) fn local_peer(own: Option<IpAddr>, peer: IpAddr) -> bool {
    let peer = peer.to_canonical();
    let own = own.map(|ip| ip.to_canonical()).filter(|ip| !ip.is_unspecified());
    peer.is_loopback() || own == Some(peer)
}

/// The main listener refuses a local-only path to a peer that is not this machine.
fn refused_here(own: Option<IpAddr>, peer: IpAddr, path: &str) -> bool {
    local_only(path) && !local_peer(own, peer)
}

async fn refuse_local_only(req: Request, next: Next) -> Response {
    if local_only(req.uri().path()) {
        return Response::builder().status(StatusCode::NOT_FOUND).body(Default::default()).unwrap();
    }
    next.run(req).await
}

/// A program for finding addresses: the test folder's when `net_bin` is set, else the system's.
fn program(d: &Daemon, name: &str) -> Option<PathBuf> {
    match &d.config.net_bin {
        Some(dir) => Some(dir.join(name)).filter(|p| p.is_file()),
        None => match name {
            "tailscale" => crate::localtools::find_program("tailscale").or_else(|| {
                Some(PathBuf::from("/Applications/Tailscale.app/Contents/MacOS/Tailscale"))
                    .filter(|p| p.is_file())
            }),
            "route" => Some(PathBuf::from("/sbin/route")).filter(|p| p.is_file()),
            "ipconfig" => Some(PathBuf::from("/usr/sbin/ipconfig")).filter(|p| p.is_file()),
            // Linux (a server added over SSH): `ip route get` names the source address.
            "ip" => ["/usr/sbin/ip", "/sbin/ip", "/usr/bin/ip", "/bin/ip"]
                .iter()
                .map(PathBuf::from)
                .find(|p| p.is_file()),
            _ => None,
        },
    }
}

pub(crate) async fn output(d: &Daemon, name: &str, args: &[&str]) -> Option<String> {
    let mut cmd = Command::new(program(d, name)?);
    cmd.args(args).stdin(std::process::Stdio::null()).kill_on_drop(true);
    let out = tokio::time::timeout(Duration::from_secs(5), cmd.output()).await.ok()?.ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

/// What `tailscale status --json` says about this machine: "running", "stopped" or "missing", and
/// its name and address when running.
async fn tailscale(d: &Daemon) -> (String, Option<(String, IpAddr)>) {
    if program(d, "tailscale").is_none() {
        return ("missing".into(), None);
    }
    let Some(json) = output(d, "tailscale", &["status", "--json"]).await else {
        return ("stopped".into(), None);
    };
    let v: serde_json::Value = serde_json::from_str(&json).unwrap_or_default();
    if v["BackendState"] != "Running" {
        return ("stopped".into(), None);
    }
    let ips: Vec<IpAddr> = v["Self"]["TailscaleIPs"]
        .as_array()
        .map(|a| a.iter().filter_map(|i| i.as_str()?.parse().ok()).collect())
        .unwrap_or_default();
    // Only Tailscale's own ranges (a stand-in for tests may say loopback). The IPv4 address when
    // there is one: it is shorter and every client takes it.
    let ips: Vec<IpAddr> = ips
        .into_iter()
        .filter(|ip| tailscale_range(*ip) || (d.config.net_bin.is_some() && ip.is_loopback()))
        .collect();
    let Some(ip) = ips.iter().find(|i| i.is_ipv4()).or(ips.first()).copied() else {
        return ("stopped".into(), None);
    };
    let name = v["Self"]["DNSName"].as_str().unwrap_or("").trim_end_matches('.').to_string();
    ("running".into(), Some((name, ip)))
}

/// 100.64.0.0/10 or fd7a:115c:a1e0::/48, the addresses Tailscale gives out.
pub(crate) fn tailscale_range(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => v4.octets()[0] == 100 && (v4.octets()[1] & 0xc0) == 64,
        IpAddr::V6(v6) => v6.segments()[..3] == [0xfd7a, 0x115c, 0xa1e0],
    }
}

/// This computer's address on the network its default route uses (Wi-Fi or Ethernet).
async fn lan(d: &Daemon) -> Option<IpAddr> {
    let ip = match output(d, "route", &["-n", "get", "default"]).await {
        Some(route) => {
            let iface = route.lines().find_map(|l| l.trim().strip_prefix("interface:"))?.trim().to_string();
            output(d, "ipconfig", &["getifaddr", &iface]).await?.trim().parse().ok()?
        }
        None => linux_src(&output(d, "ip", &["-4", "route", "get", "1.1.1.1"]).await?)?,
    };
    match ip {
        IpAddr::V4(v4) if v4.is_private() => Some(ip),
        _ => None,
    }
}

/// The `src` address in `ip route get` output.
fn linux_src(out: &str) -> Option<IpAddr> {
    let words: Vec<&str> = out.split_whitespace().collect();
    words.windows(2).find(|w| w[0] == "src").and_then(|w| w[1].parse().ok())
}

impl Daemon {
    /// The ways other devices could reach this computer, and which one it listens on.
    pub async fn network_status(&self) -> NetworkStatus {
        let (ts_state, ts) = tailscale(self).await;
        let mut options = vec![];
        if let Some((name, ip)) = ts {
            options.push(NetworkOption {
                kind: "tailscale".into(),
                label: "Tailscale".into(),
                // The MagicDNS name keeps working if the address ever changes.
                address: match (name.is_empty(), ip) {
                    (false, _) => name,
                    (true, IpAddr::V6(v6)) => format!("[{v6}]"),
                    (true, ip) => ip.to_string(),
                },
                ip: ip.to_string(),
                phone: true,
            });
        }
        if let Some(ip) = lan(self).await {
            options.push(NetworkOption {
                kind: "lan".into(),
                label: "This network".into(),
                address: ip.to_string(),
                ip: ip.to_string(),
                // The phone app only allows unencrypted connections inside Tailscale.
                phone: false,
            });
        }
        let open = lock(&self.network.open).as_ref().map(|(ip, _)| ip.to_string());
        NetworkStatus {
            listening: if self.config.bind.is_unspecified() { Some("all".into()) } else { open },
            error: lock(&self.network.error).clone(),
            tailscale: ts_state,
            options,
        }
    }

    /// Listen on one of this computer's addresses as well as loopback, or stop (`None`). The address
    /// must be one `network_status` offers. The choice is kept for the next start.
    pub async fn network_listen(self: &Arc<Self>, ip: Option<&str>) -> RpcResult<NetworkStatus> {
        match ip {
            None => {
                self.close_network();
                self.db.kv_set(KEY, "")?;
            }
            Some(ip) => {
                let offered = self.network_status().await.options.iter().any(|o| o.ip == ip);
                let ip: IpAddr = ip.parse().map_err(|_| RpcErr::invalid("not an IP address"))?;
                if !offered {
                    return Err(RpcErr::refused("that is not one of this computer's addresses right now"));
                }
                self.open_network(ip).await.map_err(RpcErr::refused)?;
                self.db.kv_set(KEY, &ip.to_string())?;
            }
        }
        self.hub.changed("network");
        Ok(self.network_status().await)
    }

    /// Open the kept choice at start. If the address is gone (Tailscale off, another network),
    /// the status says so and the choice stays for next time.
    pub async fn open_kept_network(self: &Arc<Self>) {
        let Some(ip) = self.db.kv_get(KEY).ok().flatten().and_then(|s| s.parse::<IpAddr>().ok()) else {
            return;
        };
        // Only if it is still one of this computer's own ways in: another network can hand out the
        // same private address, and that network was never chosen.
        if self.try_kept_network(ip).await {
            return;
        }
        // Just after a reboot Tailscale (or the network) may not be up yet: try again for about two
        // minutes, unless the owner picks something else meanwhile.
        let d = self.clone();
        tokio::spawn(async move {
            for secs in [2, 4, 8, 15, 30, 30, 30] {
                tokio::select! {
                    _ = tokio::time::sleep(Duration::from_secs(secs)) => {}
                    _ = d.shutdown.cancelled() => return,
                }
                let still =
                    d.db.kv_get(KEY).ok().flatten().and_then(|s| s.parse::<IpAddr>().ok()) == Some(ip);
                if !still || lock(&d.network.open).is_some() || d.try_kept_network(ip).await {
                    return;
                }
            }
        });
    }

    /// Open the kept address if it is one of this machine's right now. False when it is not.
    async fn try_kept_network(self: &Arc<Self>, ip: IpAddr) -> bool {
        if !self.network_status().await.options.iter().any(|o| o.ip == ip.to_string()) {
            *lock(&self.network.error) = format!(
                "{ip} is not one of this computer's addresses right now, so nothing listens there. Pick again."
            );
            return false;
        }
        lock(&self.network.error).clear();
        if let Err(e) = self.open_network(ip).await {
            tracing::warn!("network listener: {e}");
        }
        self.hub.changed("network");
        true
    }

    fn close_network(&self) {
        if let Some((_, stop)) = lock(&self.network.open).take() {
            stop.cancel();
        }
        lock(&self.network.error).clear();
    }

    async fn open_network(self: &Arc<Self>, ip: IpAddr) -> Result<(), String> {
        if lock(&self.network.open).as_ref().is_some_and(|(open, _)| *open == ip) {
            return Ok(());
        }
        self.close_network();
        let port = self.port();
        let listener = match tokio::net::TcpListener::bind((ip, port)).await {
            Ok(l) => l,
            Err(e) => {
                let msg = format!("could not listen on {ip}:{port}: {e}");
                *lock(&self.network.error) = msg.clone();
                return Err(msg);
            }
        };
        let stop = self.shutdown.child_token();
        let app: Router = crate::rpc::router(self.clone())
            .layer(middleware::from_fn(refuse_local_only))
            .layer(axum::Extension(NetStop(stop.clone())));
        let until = stop.clone();
        tokio::spawn(async move {
            let serve = axum::serve(listener, app.into_make_service_with_connect_info::<SocketAddr>())
                .with_graceful_shutdown(async move { until.cancelled().await });
            if let Err(e) = serve.await {
                tracing::error!("network listener stopped: {e}");
            }
        });
        tracing::info!("also listening on {ip}:{port} for paired devices");
        *lock(&self.network.open) = Some((ip, stop));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{linux_src, local_only, refused_here};

    #[test]
    fn the_main_listener_keeps_local_paths_to_this_machine() {
        let ip = |s: &str| s.parse::<std::net::IpAddr>().unwrap();
        // Bound to loopback: only loopback.
        assert!(!refused_here(Some(ip("127.0.0.1")), ip("127.0.0.1"), "/mcp/x"));
        assert!(refused_here(Some(ip("127.0.0.1")), ip("10.0.0.9"), "/mcp/x"));
        // Bound to one Tailscale address (agents call it there): that address is this machine.
        assert!(!refused_here(Some(ip("100.64.0.7")), ip("100.64.0.7"), "/mcp/x"));
        assert!(!refused_here(Some(ip("100.64.0.7")), ip("100.64.0.7"), "/worker-hook/w"));
        assert!(refused_here(Some(ip("100.64.0.7")), ip("100.64.0.8"), "/proxy/x"));
        // Bound to every address (the Docker image): another machine never gets them.
        assert!(refused_here(Some(ip("0.0.0.0")), ip("172.17.0.1"), "/mcp-ext/a/b"));
        assert!(!refused_here(Some(ip("0.0.0.0")), ip("::ffff:127.0.0.1"), "/openrouter/back"));
        // Everything else is up to its own auth.
        assert!(!refused_here(Some(ip("0.0.0.0")), ip("172.17.0.1"), "/rpc"));
    }

    #[test]
    fn local_routes_stay_off_the_network() {
        assert!(local_only("/mcp/abc"));
        assert!(local_only("/mcp-ext/abc/nurb"));
        assert!(local_only("/worker-hook/t/stop"));
        assert!(local_only("/proxy/main/v1/messages"));
        assert!(!local_only("/rpc"));
        assert!(!local_only("/term/w1"));
    }

    #[test]
    fn linux_names_its_source_address() {
        let out = "1.1.1.1 via 10.0.0.1 dev eth0 src 10.0.0.9 uid 1000\n    cache\n";
        assert_eq!(linux_src(out), Some("10.0.0.9".parse().unwrap()));
        assert_eq!(linux_src("garbage"), None);
    }

    #[test]
    fn only_tailscale_addresses_count_as_tailscale() {
        let t = |s: &str| super::tailscale_range(s.parse().unwrap());
        assert!(t("100.101.30.69") && t("100.64.0.1") && t("100.127.255.255"));
        assert!(!t("100.128.0.1") && !t("100.63.0.1") && !t("0.0.0.0") && !t("8.8.8.8") && !t("127.0.0.1"));
        assert!(t("fd7a:115c:a1e0::fa35:1e46") && !t("::") && !t("::1"));
    }
}
