//! Add a server: install `bosund` on another machine over SSH, then pair this Mac's app with it.
//!
//! Everything runs from the owner's Mac with the system `ssh` and the owner's own keys. Bosun never
//! asks for a password (`BatchMode=yes`), never forwards the agent, X11 or ports, never sends this
//! Mac's tokens or vault, and writes only under the remote user's home (no sudo).
//!
//! Commands are argument arrays. What runs on the other machine is one of the fixed scripts below,
//! sent as `sh -c '<script>' bosun '<arg>'…`: values travel as quoted positional arguments, never
//! as script text. The target is checked against `[A-Za-z0-9._@:-]` and may not start with `-`.
//!
//! The check says which ways of running it are possible there; the owner picks one (the app's
//! wizard, or `bosun server add --method`), and the install checks again before doing it:
//! - **launchd** (macOS, same chip as this Mac): this Mac's release `bosund` and `bosun` copied to
//!   `~/.bosun-server/bin`, started by a per-user launchd agent.
//! - **systemd** (Linux, when `cargo zigbuild` can cross-build here): a static binary and a
//!   `systemd --user` service, with lingering when the owner asks and the machine allows it.
//! - **docker** (Linux with Docker): the image built here for its chip, streamed over (`docker save
//!   | gzip | ssh … docker load`) and run with `--restart unless-stopped`, published on one address.
//! - **nohup** (either): the binaries started in the background, nothing installed to start them
//!   again after a restart.
//! - **pair**: a server Bosun installed is already running there; only pair with it.
//!
//! The daemon listens on loopback; other devices reach it on the one address picked (Tailscale or
//! the private network), through `host.listen` or Docker's `-p <ip>:<port>:7717`. Every interface
//! only when the owner says so. The pairing link `bosun pair` prints there is a secret: it is kept
//! in memory for the app to take once and never written to a log.

use std::collections::HashMap;
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use bosun_proto::{
    Server, ServerAgent, ServerAlternatives, ServerCheck, ServerJob, ServerMachine, ServerMethod,
    ServerNetwork, ServerOption, ServerStep, ServerTargets,
};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;

use crate::error::{RpcErr, RpcResult};
use crate::{Daemon, lock};

/// Where servers Bosun installed are kept (key-value table).
const KEY: &str = "servers";
/// The image's name on both machines.
const IMAGE: &str = "bosund";
/// Lines of output a job keeps.
const LOG_LINES: usize = 40;
pub const DEFAULT_PORT: u16 = 7717;
const VERSION: &str = env!("CARGO_PKG_VERSION");
/// Where releases are published.
const RELEASES: &str = "https://github.com/CyrisXD/bosun/releases/download";
/// A daemon archive is tens of megabytes; more than this is not one.
const RELEASE_MAX: u64 = 400 * 1024 * 1024;
/// The image for a packaged app, which has the release's binaries and no source to build.
const RELEASE_DOCKERFILE: &str = include_str!("../../../docker/bosund/Dockerfile.release");

#[derive(Default)]
pub struct Servers {
    jobs: Mutex<HashMap<String, Job>>,
    last_signal: Mutex<Option<Instant>>,
}

struct Job {
    view: ServerJob,
    /// The pairing link, until the app takes it or `LINK_MS` passes. Never logged, never in `view`.
    link: Option<String>,
    /// Cancels the install; its programs (ssh, docker, cargo) are killed with it.
    cancel: tokio_util::sync::CancellationToken,
}

/// How long an unused pairing link is held (its code works for 15 minutes there).
const LINK_MS: i64 = 10 * 60 * 1000;

// ---- input checks and command building (pure, tested below) ----

/// An SSH target: `host`, `user@host` or an alias. Letters, digits and `._@:-`, not starting with
/// `-` (which `ssh` would read as an option), at most one `@`.
pub fn valid_target(t: &str) -> bool {
    !t.is_empty()
        && t.len() <= 253
        && !t.starts_with('-')
        && !t.starts_with('@')
        && !t.ends_with('@')
        && t.matches('@').count() <= 1
        && t.chars().all(|c| c.is_ascii_alphanumeric() || "._@:-".contains(c))
}

/// An address for a pairing link: a host name or an IP.
fn valid_address(a: &str) -> bool {
    !a.is_empty()
        && a.len() <= 253
        && !a.starts_with('-')
        && a.chars().all(|c| c.is_ascii_alphanumeric() || ".:-".contains(c))
}

/// Quote for a POSIX shell: `'…'`, with `'` written as `'\''`.
pub fn quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', r"'\''"))
}

/// The one string `ssh` sends to the remote shell: a fixed script and its quoted arguments.
pub fn remote_command(script: &str, args: &[&str]) -> String {
    let mut cmd = format!("sh -c {} bosun", quote(script));
    for a in args {
        cmd.push(' ');
        cmd.push_str(&quote(a));
    }
    cmd
}

/// Arguments for `ssh`: no password prompts, no agent, X11 or port forwarding, no tty, no local
/// or remote commands from the owner's config, then `--`, the target and the command.
pub fn ssh_args(target: &str, remote: &str) -> Vec<String> {
    ssh_args_with(target, remote, &[], None)
}

/// `ssh_args` with more `-o` options (a test's known_hosts file) and a config file (`-F`, tests).
fn ssh_args_with(target: &str, remote: &str, extra: &[String], config: Option<&Path>) -> Vec<String> {
    let mut args: Vec<String> = ["-T", "-x", "-a"].map(String::from).to_vec();
    if let Some(c) = config {
        args.push("-F".into());
        args.push(c.display().to_string());
    }
    for o in [
        "BatchMode=yes",
        "ConnectTimeout=10",
        "ForwardAgent=no",
        "ForwardX11=no",
        "ClearAllForwardings=yes",
        "PermitLocalCommand=no",
        "RemoteCommand=none",
        "RequestTTY=no",
        "StrictHostKeyChecking=yes",
        "ControlPath=none",
        "ServerAliveInterval=15",
        "ServerAliveCountMax=4",
    ] {
        args.push("-o".into());
        args.push(o.into());
    }
    for o in extra {
        args.push("-o".into());
        args.push(o.clone());
    }
    args.push("--".into());
    args.push(target.into());
    args.push(remote.into());
    args
}

/// The host part of a target (`user@host` → `host`).
fn host_part(target: &str) -> &str {
    target.rsplit_once('@').map(|(_, h)| h).unwrap_or(target)
}

/// `uname -m` (or Rust's arch) as Docker names it.
fn norm_arch(a: &str) -> String {
    match a.trim() {
        "arm64" | "aarch64" => "arm64".into(),
        "x86_64" | "amd64" => "amd64".into(),
        other => other.to_string(),
    }
}

pub fn local_arch() -> String {
    norm_arch(std::env::consts::ARCH)
}

/// What `ssh` said when it could not get in, as something the owner can act on.
pub fn ssh_failure(target: &str, stderr: &str) -> String {
    let last = scrub(&clean(stderr.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("").trim()));
    let last = last.as_str();
    let low = stderr.to_lowercase();
    if low.contains("permission denied") || low.contains("too many authentication failures") {
        format!(
            "{target} did not accept this Mac's SSH key, and Bosun never types a password. In Terminal run `ssh-copy-id {target}` (or add your key there), then try again."
        )
    } else if low.contains("remote host identification has changed") {
        format!(
            "{target}'s host key has CHANGED since this Mac last saw it. That can mean someone is in between. Check with whoever runs {}; if the change is expected, run `ssh-keygen -R {}` and try again.",
            host_part(target),
            host_part(target)
        )
    } else if low.contains("host key verification failed") {
        format!(
            "This Mac does not know {target}'s host key yet. Compare its fingerprint with the one on that machine and trust it, or run `ssh {target}` once in Terminal."
        )
    } else if low.contains("could not resolve") || low.contains("name or service not known") {
        format!("No machine called {} was found. Check the name, or that Tailscale is on.", host_part(target))
    } else if low.contains("connection refused") {
        format!(
            "{} refused SSH. Turn on Remote Login (macOS: System Settings › General › Sharing) or start sshd there.",
            host_part(target)
        )
    } else if low.contains("timed out") || low.contains("no route to host") {
        format!("{} did not answer. Is it on and on the same network or tailnet?", host_part(target))
    } else if last.is_empty() {
        format!("Could not reach {target} over SSH.")
    } else {
        format!("Could not reach {target} over SSH: {last}")
    }
}

/// Drop control characters (terminal escapes from a remote) except tabs.
fn clean(s: &str) -> String {
    s.chars().filter(|c| !c.is_control() || *c == '\t').collect()
}

/// Take pairing links out of a line before it reaches a log.
fn scrub(line: &str) -> String {
    if line.contains("bosun://") || line.contains("code=") {
        "[a pairing link, not shown]".into()
    } else {
        line.to_string()
    }
}

/// `Host` aliases in an SSH config (and the files it includes), without wildcards or negations.
pub fn ssh_config_hosts(path: &Path) -> Vec<String> {
    let mut out = vec![];
    read_ssh_config(path, path.parent().unwrap_or(Path::new(".")), 0, &mut out);
    out
}

fn read_ssh_config(path: &Path, base: &Path, depth: u32, out: &mut Vec<String>) {
    let Ok(text) = std::fs::read_to_string(path) else { return };
    for line in text.lines() {
        let line = line.trim();
        let mut words = line.split_whitespace();
        let Some(key) = words.next() else { continue };
        let key = key.split('=').next().unwrap_or("").to_lowercase();
        if key == "host" {
            for w in words {
                if !w.contains(['*', '?', '!']) && valid_target(w) && !out.iter().any(|h| h == w) {
                    out.push(w.to_string());
                }
            }
        } else if key == "include" && depth < 3 {
            for pat in words {
                for file in expand_include(pat, base) {
                    read_ssh_config(&file, base, depth + 1, out);
                }
            }
        }
    }
}

/// An `Include` pattern as files: `~` and relative paths, and one `*` in the file name.
fn expand_include(pat: &str, base: &Path) -> Vec<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
    let path = match pat.strip_prefix("~/") {
        Some(rest) => home.join(rest),
        None if pat.starts_with('/') => PathBuf::from(pat),
        None => base.join(pat),
    };
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("").to_string();
    if !name.contains('*') {
        return vec![path];
    }
    let (pre, post) = name.split_once('*').unwrap_or((&name, ""));
    let Some(dir) = path.parent() else { return vec![] };
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_name().to_str().is_some_and(|n| n.starts_with(pre) && n.ends_with(post)))
        .map(|e| e.path())
        .filter(|p| p.is_file())
        .collect();
    files.sort();
    files
}

/// A computer on the owner's tailnet.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Peer {
    /// Its name as Tailscale shows it.
    pub name: String,
    /// Its MagicDNS name, without the final dot ("" when MagicDNS is off).
    pub dns: String,
    pub ips: Vec<String>,
    /// "linux" or "macOS".
    pub os: String,
    pub online: bool,
    /// When Tailscale last saw it, in ms (`None`: never, or not said).
    pub last_seen: Option<i64>,
}

impl Peer {
    /// What to SSH to: its MagicDNS name, else its first address.
    pub fn target(&self) -> String {
        if self.dns.is_empty() { self.ips.first().cloned().unwrap_or_default() } else { self.dns.clone() }
    }

    /// Whether a host name (as `ssh -G` resolves it) is this peer: its short name, its MagicDNS
    /// name or one of its Tailscale addresses, case ignored.
    pub fn is(&self, host: &str) -> bool {
        let h = host.trim().trim_end_matches('.').to_lowercase();
        !h.is_empty()
            && (h == self.dns.to_lowercase()
                || h == self.name.to_lowercase()
                || h == self.dns.split('.').next().unwrap_or("").to_lowercase()
                || self.ips.iter().any(|ip| ip.to_lowercase() == h))
    }
}

/// Linux and macOS machines on the tailnet, from `tailscale status --json`.
pub fn tailscale_peers(json: &str) -> Vec<Peer> {
    let v: Value = serde_json::from_str(json).unwrap_or_default();
    let mut peers: Vec<Peer> = v["Peer"]
        .as_object()
        .into_iter()
        .flat_map(|m| m.values())
        .filter(|p| matches!(p["OS"].as_str(), Some("linux" | "macOS")))
        .filter_map(|p| {
            let dns = p["DNSName"].as_str().unwrap_or("").trim_end_matches('.').to_string();
            let ips: Vec<String> = p["TailscaleIPs"]
                .as_array()?
                .iter()
                .filter_map(|i| i.as_str().map(str::to_string))
                .filter(|i| valid_address(i))
                .collect();
            let peer = Peer {
                name: p["HostName"].as_str().unwrap_or("").to_string(),
                dns: if valid_target(&dns) { dns } else { String::new() },
                ips,
                os: p["OS"].as_str().unwrap_or("").to_string(),
                online: p["Online"].as_bool().unwrap_or(false),
                last_seen: p["LastSeen"]
                    .as_str()
                    .and_then(|t| chrono::DateTime::parse_from_rfc3339(t).ok())
                    .map(|t| t.timestamp_millis())
                    .filter(|t| *t > 0),
            };
            let target = peer.target();
            valid_target(&target).then_some(peer)
        })
        .collect();
    peers.sort_by(|a, b| b.online.cmp(&a.online).then(a.name.to_lowercase().cmp(&b.name.to_lowercase())));
    peers
}

/// Where `ssh` really goes for a target, from `ssh -G`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Resolved {
    pub user: String,
    pub hostname: String,
    pub port: u16,
}

impl Resolved {
    /// `ssh -G` output: `user`, `hostname` and `port` lines.
    pub fn parse(target: &str, text: &str) -> Self {
        let get = |k: &str| {
            text.lines()
                .find_map(|l| l.strip_prefix(k).map(|v| v.trim().to_string()))
                .filter(|v| !v.is_empty())
        };
        Self {
            user: get("user ").filter(|u| valid_target(u) && !u.contains('@')).unwrap_or_default(),
            // Only a plain host name or IP: it is shown and matched, never sent to a shell.
            hostname: get("hostname ")
                .filter(|h| valid_address(h))
                .unwrap_or_else(|| host_part(target).to_string()),
            port: get("port ").and_then(|p| p.parse().ok()).unwrap_or(22),
        }
    }
}

/// One row per machine: each SSH alias (with the Tailscale peer it reaches, if any), then the
/// peers no alias reaches. Online first, then machines only in the SSH config, then offline ones.
pub fn merge_targets(aliases: &[(String, Resolved)], peers: &[(Peer, Resolved)]) -> Vec<ServerMachine> {
    let mut used = vec![false; peers.len()];
    let mut out = vec![];
    for (alias, r) in aliases {
        let mut row = ServerMachine {
            target: alias.clone(),
            alias: alias.clone(),
            hostname: r.hostname.clone(),
            port: r.port,
            user: r.user.clone(),
            os: String::new(),
            tailscale: String::new(),
            ts_name: String::new(),
            ts_ips: vec![],
            online: None,
            last_seen: None,
        };
        if let Some(i) = peers.iter().position(|(p, _)| p.is(&r.hostname)) {
            used[i] = true;
            with_peer(&mut row, &peers[i].0);
        }
        out.push(row);
    }
    for (i, (p, r)) in peers.iter().enumerate() {
        if used[i] {
            continue;
        }
        let mut row = ServerMachine {
            target: p.target(),
            alias: String::new(),
            hostname: r.hostname.clone(),
            port: r.port,
            user: r.user.clone(),
            os: String::new(),
            tailscale: String::new(),
            ts_name: String::new(),
            ts_ips: vec![],
            online: None,
            last_seen: None,
        };
        with_peer(&mut row, p);
        out.push(row);
    }
    let rank = |m: &ServerMachine| match m.online {
        Some(true) => 0,
        None => 1,
        Some(false) => 2,
    };
    let name = |m: &ServerMachine| {
        if m.alias.is_empty() { m.ts_name.to_lowercase() } else { m.alias.to_lowercase() }
    };
    out.sort_by(|a, b| rank(a).cmp(&rank(b)).then(name(a).cmp(&name(b))));
    out
}

fn with_peer(row: &mut ServerMachine, p: &Peer) {
    row.os = p.os.clone();
    row.tailscale = p.dns.clone();
    row.ts_name = p.name.clone();
    row.ts_ips = p.ips.clone();
    row.online = Some(p.online);
    row.last_seen = if p.online { None } else { p.last_seen };
}

/// Aliases that reach the same machine as `target` (which `ssh -G` resolved to `hostname`), for
/// when that machine refused this Mac's key: another user or key may get in.
pub fn alternatives(target: &str, hostname: &str, machines: &[ServerMachine]) -> Vec<ServerMachine> {
    let names = [hostname.to_lowercase(), host_part(target).to_lowercase()];
    let short = |n: &str| n.split('.').next().unwrap_or("").to_string();
    let same = |m: &ServerMachine| {
        let mut theirs: Vec<String> =
            vec![m.hostname.to_lowercase(), m.tailscale.to_lowercase(), m.ts_name.to_lowercase()];
        if !m.tailscale.is_empty() {
            theirs.push(short(&m.tailscale.to_lowercase()));
        }
        theirs.extend(m.ts_ips.iter().map(|i| i.to_lowercase()));
        theirs.iter().any(|t| !t.is_empty() && names.iter().any(|n| n.trim_end_matches('.') == t))
    };
    machines.iter().filter(|m| !m.alias.is_empty() && m.alias != target && same(m)).cloned().collect()
}

/// 100.64.0.0/10 or fd7a:115c:a1e0::/48.
fn tailscale_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => v4.octets()[0] == 100 && (v4.octets()[1] & 0xc0) == 64,
        IpAddr::V6(v6) => v6.segments()[..3] == [0xfd7a, 0x115c, 0xa1e0],
    }
}

// ---- remote scripts: fixed text, values only as "$1", "$2"… ----

/// Common to every script: macOS ssh sessions have a short `PATH`. (`BOSUN_MAC_PATH` is only for
/// the tests' stand-in remote, which must not find this Mac's own Homebrew programs.)
const PREFIX: &str = r#"umask 077
[ "$(uname -s)" = Darwin ] && PATH="$PATH:${BOSUN_MAC_PATH-/opt/homebrew/bin:/usr/local/bin:/Applications/Tailscale.app/Contents/MacOS}"
B="$HOME/.bosun-server"
"#;

/// `$1` the port Bosun would use.
const CHECK: &str = r#"# bosun:check
echo "os=$(uname -s)"
echo "arch=$(uname -m)"
echo "user=$(id -un)"
echo "hostname=$(hostname -s 2>/dev/null || hostname)"
[ "$(uname -s)" = Darwin ] && echo "osver=$(sw_vers -productVersion 2>/dev/null)"
if command -v docker >/dev/null 2>&1; then
  if docker info >/dev/null 2>&1; then echo docker=ok; else echo docker=denied; fi
  echo "container=$(docker inspect -f '{{index .Config.Labels "org.bosun.server"}} {{.State.Running}}' bosund 2>/dev/null)"
else
  echo docker=missing
fi
echo "disk_kb=$(df -Pk "$HOME" 2>/dev/null | awk 'NR==2 {print $4}')"
command -v gzip >/dev/null 2>&1 && echo gzip=yes
command -v systemctl >/dev/null 2>&1 && echo systemd=yes
[ -f "$B/install" ] && sed 's/^/installed_/' "$B/install"
pgrep -x bosund >/dev/null 2>&1 && echo running=yes
if [ -f "$B/bosund.pid" ]; then
  case "$(ps -p "$(cat "$B/bosund.pid")" -o args= 2>/dev/null)" in *bosund*) echo nohup=running ;; esac
fi
# The login shell's PATH: agent CLIs often live where only a login profile looks (Homebrew, nvm).
ls_=${SHELL:-}
case "$(basename "${ls_:-none}")" in fish|csh|tcsh|nu|none) ls_=$(command -v bash 2>/dev/null || true) ;; esac
lp=""
T=""
if command -v timeout >/dev/null 2>&1; then T="timeout 5"; elif command -v gtimeout >/dev/null 2>&1; then T="gtimeout 5"; fi
if [ -n "$ls_" ] && [ -x "$ls_" ]; then
  lp=$($T "$ls_" -lc 'printf "\nbosun_path=%s\n" "$PATH"' </dev/null 2>/dev/null | sed -n 's/^bosun_path=//p' | tail -n 1)
fi
# nvm adds itself only in an interactive shell: its newest node.
nv=$(ls -d "$HOME"/.nvm/versions/node/*/bin 2>/dev/null | sort | tail -n 1)
if [ -n "$nv" ]; then case ":$lp:" in *":$nv:"*) ;; *) lp="${lp:+$lp:}$nv" ;; esac; fi
echo "login_path=$lp"
AP="$lp:$PATH:$HOME/.local/bin:$HOME/.claude/local:$HOME/.npm-global/bin:$HOME/.bun/bin:$HOME/.volta/bin"
for a in claude codex pi; do
  p=$(PATH="$AP" command -v "$a" 2>/dev/null) || continue
  case "$p" in /*) ;; *) continue ;; esac
  v=$(PATH="$AP" "$p" --version </dev/null 2>/dev/null | head -n 1 | tr -d '\r|')
  s=""
  case "$a" in
    claude)
      o=$(PATH="$AP" "$p" auth status --json </dev/null 2>/dev/null)
      case "$o" in *'"loggedIn": true'*|*'"loggedIn":true'*) s=yes ;; *loggedIn*) s=no ;; esac ;;
    codex) if [ -f "${CODEX_HOME:-$HOME/.codex}/auth.json" ]; then s=yes; else s=no; fi ;;
  esac
  printf 'agent_%s=%s|%s|%s\n' "$a" "$p" "$v" "$s"
done
if [ "$(uname -s)" = Linux ] && command -v loginctl >/dev/null 2>&1; then
  if [ "$(loginctl show-user "$(id -un)" -p Linger --value 2>/dev/null)" = yes ]; then echo linger=on
  elif command -v pkcheck >/dev/null 2>&1 && pkcheck --action-id org.freedesktop.login1.set-self-linger --process $$ >/dev/null 2>&1; then echo linger=allowed
  else echo linger=sudo; fi
fi
if [ "$(uname -s)" = Darwin ]; then
  uid=$(id -u)
  if launchctl print "gui/$uid/org.bosun.server" 2>/dev/null | grep -q 'state = running' || launchctl print "user/$uid/org.bosun.server" 2>/dev/null | grep -q 'state = running'; then echo service=running; fi
  lsof -nP -iTCP:"$1" -sTCP:LISTEN >/dev/null 2>&1 && echo port_busy=yes
else
  command -v systemctl >/dev/null 2>&1 && [ "$(systemctl --user is-active bosund 2>/dev/null)" = active ] && echo service=running
  command -v ss >/dev/null 2>&1 && ss -ltnH "sport = :$1" 2>/dev/null | grep -q . && echo port_busy=yes
fi
if command -v tailscale >/dev/null 2>&1; then
  printf 'tailscale=%s\n' "$(tailscale status --json --peers=false 2>/dev/null | tr -d '\n')"
fi
if [ "$(uname -s)" = Darwin ]; then
  i=$(route -n get default 2>/dev/null | awk '/interface:/ {print $2}')
  [ -n "$i" ] && echo "lan=$(ipconfig getifaddr "$i" 2>/dev/null)"
else
  echo "lan=$(ip -4 route get 1.1.1.1 2>/dev/null | awk '{for (i = 1; i < NF; i++) if ($i == "src") print $(i + 1)}' | head -n 1)"
fi
exit 0
"#;

/// `$1` path under the home folder, `$2` mode. The file comes on stdin.
const PUT: &str = r#"# bosun:put
set -e
cd "$HOME"
mkdir -p "$(dirname "$1")"
cat > "$1.part"
chmod "$2" "$1.part"
mv "$1.part" "$1"
echo "Copied $1 ($(wc -c < "$1" | tr -d ' ') bytes)."
"#;

/// `$1` port, `$2` bind address, `$3` version, `$4` the `PATH` it gets (the login shell's), `$5`
/// the address it listens on for other devices (an IP or "all"), kept for pairing later.
const LAUNCHD_START: &str = r#"# bosun:launchd-start
set -e
mkdir -p "$B/data" "$B/logs" "$HOME/Library/LaunchAgents"
P="$HOME/Library/LaunchAgents/org.bosun.server.plist"
if [ -f "$P" ] && ! grep -q 'bosun:server' "$P"; then
  echo "$P is already there and Bosun did not write it. Move it away, then try again." >&2
  exit 3
fi
cat > "$P.part" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<!-- bosun:server -->
<dict>
<key>Label</key><string>org.bosun.server</string>
<key>ProgramArguments</key><array><string>$B/bin/bosund</string></array>
<key>EnvironmentVariables</key>
<dict>
<key>BOSUN_HOME</key><string>$B/data</string>
<key>BOSUN_PORT</key><string>$1</string>
<key>BOSUN_BIND</key><string>$2</string>
<key>BOSUN_VAULT_KEY</key><string>file</string>
<key>PATH</key><string>$HOME/.local/bin:$4</string>
</dict>
<key>RunAtLoad</key><true/>
<key>KeepAlive</key><true/>
<key>StandardOutPath</key><string>$B/logs/bosund.log</string>
<key>StandardErrorPath</key><string>$B/logs/bosund.log</string>
</dict>
</plist>
EOF
mv "$P.part" "$P"
uid=$(id -u)
if launchctl bootout "gui/$uid/org.bosun.server" >/dev/null 2>&1 || launchctl bootout "user/$uid/org.bosun.server" >/dev/null 2>&1; then
  i=0
  while [ $i -lt 10 ] && { launchctl print "gui/$uid/org.bosun.server" >/dev/null 2>&1 || launchctl print "user/$uid/org.bosun.server" >/dev/null 2>&1; }; do
    sleep 0.1; i=$((i + 1))
  done
fi
if launchctl bootstrap "gui/$uid" "$P" 2>/dev/null; then
  echo "Started in $(id -un)'s login session."
else
  launchctl bootstrap "user/$uid" "$P"
  echo "Started in the background. It starts again each time $(id -un) logs in."
fi
printf 'method=launchd\nport=%s\nversion=%s\nlisten=%s\n' "$1" "$3" "$5" > "$B/install"
"#;

/// `$1` port, `$2` bind address, `$3` version, `$4` `PATH`, `$5` "yes" to turn on lingering, `$6`
/// the address it listens on (an IP or "all").
const SYSTEMD_START: &str = r#"# bosun:systemd-start
set -e
mkdir -p "$B/data" "$B/logs" "$HOME/.config/systemd/user"
U="$HOME/.config/systemd/user/bosund.service"
if [ -f "$U" ] && ! grep -q 'bosun:server' "$U"; then
  echo "$U is already there and Bosun did not write it. Move it away, then try again." >&2
  exit 3
fi
cat > "$U" <<EOF
# bosun:server
[Unit]
Description=Bosun daemon
After=network-online.target

[Service]
ExecStart=$B/bin/bosund
Environment=BOSUN_HOME=$B/data
Environment=BOSUN_PORT=$1
Environment=BOSUN_BIND=$2
Environment=BOSUN_VAULT_KEY=file
Environment=PATH=$HOME/.local/bin:$4
Restart=always
RestartSec=3

[Install]
WantedBy=default.target
EOF
systemctl --user daemon-reload
systemctl --user enable bosund >/dev/null 2>&1
systemctl --user restart bosund
printf 'method=systemd\nport=%s\nversion=%s\nlisten=%s\n' "$1" "$3" "$6" > "$B/install"
if [ "$5" = yes ]; then
  if loginctl enable-linger "$(id -un)" 2>/dev/null; then echo "Lingering is on: it runs when nobody is logged in."; else echo linger=failed; fi
fi
if [ "$(loginctl show-user "$(id -un)" -p Linger --value 2>/dev/null)" != yes ]; then echo linger=no; fi
echo "Started with systemd --user."
"#;

/// `$1` port, `$2` bind address, `$3` version, `$4` `PATH`, `$5` the address it listens on.
/// Started in the background, detached
/// from the SSH session; nothing starts it again after a restart.
const NOHUP_START: &str = r#"# bosun:nohup-start
set -e
mkdir -p "$B/data" "$B/logs"
if [ -f "$B/bosund.pid" ]; then
  old=$(cat "$B/bosund.pid")
  case "$(ps -p "$old" -o args= 2>/dev/null)" in
    *bosund*)
      kill "$old" 2>/dev/null || true
      i=0
      while [ $i -lt 10 ] && kill -0 "$old" 2>/dev/null; do sleep 0.1; i=$((i + 1)); done
      ;;
  esac
fi
S=""
command -v setsid >/dev/null 2>&1 && S=setsid
BOSUN_HOME="$B/data" BOSUN_PORT="$1" BOSUN_BIND="$2" BOSUN_VAULT_KEY=file PATH="$HOME/.local/bin:$4" \
  $S nohup "$B/bin/bosund" >> "$B/logs/bosund.log" 2>&1 </dev/null &
echo $! > "$B/bosund.pid"
printf 'method=nohup\nport=%s\nversion=%s\nlisten=%s\n' "$1" "$3" "$5" > "$B/install"
echo "Started in the background. It runs until $(hostname) restarts."
"#;

/// `$1` image tag.
const DOCKER_IMAGE: &str = r#"# bosun:docker-image
docker image inspect --format '{{.Id}}' "$1" 2>/dev/null || true
"#;

/// `$1` "gz" when the image comes gzipped. The image comes on stdin.
const DOCKER_LOAD: &str = r#"# bosun:docker-load
set -e
if [ "$1" = gz ]; then gunzip -c | docker load; else docker load; fi
"#;

/// `$1` tag, `$2` `-p` spec, `$3` host name, `$4` version, `$5` port, `$6` the address it is
/// published on (an IP or "all").
const DOCKER_RUN: &str = r#"# bosun:docker-run
set -e
if docker inspect bosund >/dev/null 2>&1; then
  if [ "$(docker inspect -f '{{index .Config.Labels "org.bosun.server"}}' bosund)" != 1 ]; then
    echo "A container called bosund is already here and Bosun did not make it. Rename or remove it, then try again." >&2
    exit 3
  fi
  docker rm -f bosund >/dev/null
fi
docker volume inspect bosund-data >/dev/null 2>&1 || docker volume create --label org.bosun.server=1 bosund-data >/dev/null
docker run -d --restart unless-stopped --name bosund --label org.bosun.server=1 -p "$2" -v bosund-data:/data -e BOSUN_HOST_NAME="$3" "$1"
mkdir -p "$B"
printf 'method=docker\nport=%s\nversion=%s\nlisten=%s\n' "$5" "$4" "$6" > "$B/install"
echo "Started the bosund container."
"#;

/// `$1` "docker" or "bin". Prints `bosun status` once the daemon answers.
const WAIT: &str = r#"# bosun:wait
i=0
while [ $i -lt 150 ]; do
  if [ "$1" = docker ]; then
    docker exec bosund bosun status 2>/dev/null && exit 0
  else
    "$B/bin/bosun" --home "$B/data" status 2>/dev/null && exit 0
  fi
  i=$((i + 1))
  sleep 0.2
done
echo "bosund did not start. The end of its log:" >&2
if [ "$1" = docker ]; then docker logs --tail 20 bosund >&2; else tail -n 20 "$B/logs/bosund.log" >&2; fi
exit 1
"#;

/// `$1` the address to listen on, as `host.listen`'s params.
const LISTEN: &str = r#"# bosun:listen
"$B/bin/bosun" --home "$B/data" rpc host.listen "$1"
"#;

/// `$1` "docker" or "bin", `$2` the address for the link. Prints the link: a secret.
const PAIR: &str = r#"# bosun:pair
if [ "$1" = docker ]; then
  docker exec bosund bosun pair "$2"
else
  "$B/bin/bosun" --home "$B/data" pair "$2"
fi
"#;

/// `$1` method, `$2` "yes" (delete its data too), "no", or "stop" (stop it and drop its service
/// file only: another way of running it comes next), `$3` the image Bosun sent (Docker).
/// Also stops what `$B/install` names and, on a full remove, every other way Bosun runs it there
/// (each only with Bosun's marker or label on it), so a switch cut short leaves nothing running.
const REMOVE: &str = r#"# bosun:remove
im=$(sed -n 's/^method=//p' "$B/install" 2>/dev/null | head -n 1)
ms="$1 $im"
[ "$2" = stop ] || ms="$ms launchd systemd nohup docker"
seen=" "
for m in $ms; do
  case "$seen" in *" $m "*) continue ;; esac
  seen="$seen$m "
  main=no
  if [ "$m" = "$1" ] || [ "$m" = "$im" ]; then main=yes; fi
  case "$m" in
    launchd)
      P="$HOME/Library/LaunchAgents/org.bosun.server.plist"
      [ -f "$P" ] || continue
      if ! grep -q 'bosun:server' "$P"; then
        if [ $main = yes ]; then echo "$P was not written by Bosun; left alone." >&2; exit 3; fi
        continue
      fi
      uid=$(id -u)
      launchctl bootout "gui/$uid/org.bosun.server" >/dev/null 2>&1 || launchctl bootout "user/$uid/org.bosun.server" >/dev/null 2>&1 || true
      rm -f "$P"
      ;;
    systemd)
      U="$HOME/.config/systemd/user/bosund.service"
      [ -f "$U" ] || continue
      if ! grep -q 'bosun:server' "$U"; then
        if [ $main = yes ]; then echo "$U was not written by Bosun; left alone." >&2; exit 3; fi
        continue
      fi
      systemctl --user disable --now bosund >/dev/null 2>&1 || true
      rm -f "$U"
      systemctl --user daemon-reload >/dev/null 2>&1 || true
      ;;
    nohup)
      if [ -f "$B/bosund.pid" ]; then
        pid=$(cat "$B/bosund.pid")
        case "$(ps -p "$pid" -o args= 2>/dev/null)" in *bosund*) kill "$pid" 2>/dev/null || true ;; esac
        rm -f "$B/bosund.pid"
      fi
      ;;
    docker)
      command -v docker >/dev/null 2>&1 || continue
      if [ "$(docker inspect -f '{{index .Config.Labels "org.bosun.server"}}' bosund 2>/dev/null)" = 1 ]; then docker rm -f bosund >/dev/null; fi
      [ $main = yes ] || continue
      if [ -n "$3" ]; then docker rmi "$3" >/dev/null 2>&1 || true; fi
      if [ "$2" = yes ] && [ "$(docker volume inspect -f '{{index .Labels "org.bosun.server"}}' bosund-data 2>/dev/null)" = 1 ]; then
        docker volume rm bosund-data >/dev/null 2>&1 || true
      fi
      ;;
  esac
done
if [ "$2" = stop ]; then echo "Stopped the $1 install."; exit 0; fi
rm -rf "${B:?}/bin" "${B:?}/logs" "${B:?}/install"
if [ "$2" = yes ]; then rm -rf "${B:?}"; fi
echo "Stopped and removed."
"#;

fn script(body: &str) -> String {
    // The marker line first, so a stand-in ssh (tests) can tell the scripts apart.
    let (mark, rest) = body.split_once('\n').unwrap_or((body, ""));
    format!("{mark}\n{PREFIX}{rest}")
}

// ---- what the check found ----

#[derive(Default, Debug)]
pub struct Facts(HashMap<String, String>);

impl Facts {
    pub fn parse(out: &str) -> Self {
        Self(
            out.lines()
                .filter_map(|l| l.split_once('='))
                .map(|(k, v)| (k.trim().to_string(), clean(v.trim())))
                .collect(),
        )
    }
    fn get(&self, k: &str) -> &str {
        self.0.get(k).map(String::as_str).unwrap_or("")
    }
}

/// What this Mac can do for an install.
#[derive(Debug, Clone, Default)]
pub struct Local {
    pub arch: String,
    /// `docker info` works here.
    pub docker: bool,
    /// `cargo zigbuild` and `zig` are here, and so is the Rust target for that chip.
    pub zigbuild: bool,
    /// Accept a loopback "Tailscale" address (tests' stand-in, as in `network.rs`).
    pub test_net: bool,
    pub have_bins: bool,
    /// The binaries come from this version's release (a packaged app), not from a build here.
    pub release: bool,
}

/// What the owner picked (the wizard, or the CLI's flags). `None`: the recommended one.
#[derive(Debug, Clone, Default)]
pub struct Choice {
    pub method: Option<String>,
    pub network: Option<String>,
    pub port: u16,
    /// systemd: keep running when nobody is logged in (`loginctl enable-linger`).
    pub linger: bool,
}

impl Choice {
    pub fn port(port: u16) -> Self {
        Self { port, ..Default::default() }
    }
}

pub const METHODS: &[&str] = &["launchd", "systemd", "docker", "nohup", "pair"];
pub const NETWORKS: &[&str] = &["tailscale", "lan", "all"];

/// The `PATH` a service gets: the login shell's (only plain absolute folders), then the usual ones.
pub fn service_path(login: &str, os: &str) -> String {
    let defaults: &[&str] = if os == "Darwin" {
        &["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin", "/bin", "/usr/sbin", "/sbin"]
    } else {
        &["/usr/local/bin", "/usr/bin", "/bin"]
    };
    let mut out: Vec<&str> = vec![];
    for d in login.split(':').chain(defaults.iter().copied()) {
        let ok = d.starts_with('/')
            && d.len() < 200
            && d.chars().all(|c| c.is_ascii_alphanumeric() || "/._+@-".contains(c))
            && !d.split('/').any(|p| p == "..");
        if ok && !out.contains(&d) && out.len() < 40 {
            out.push(d);
        }
    }
    out.join(":")
}

/// The agent CLIs the check found (`agent_<harness>=<path>|<version>|<yes|no|>`).
fn found_agents(facts: &Facts) -> Vec<ServerAgent> {
    [("claude", "Claude Code"), ("codex", "Codex"), ("pi", "Pi")]
        .iter()
        .filter_map(|(h, name)| {
            let line = facts.get(&format!("agent_{h}"));
            let mut parts = line.splitn(3, '|');
            let path = parts.next().filter(|p| p.starts_with('/'))?.to_string();
            let version = crate::agents::parse_version(parts.next().unwrap_or(""));
            let signed_in = match parts.next().unwrap_or("") {
                "yes" => Some(true),
                "no" => Some(false),
                _ => None,
            };
            Some(ServerAgent { harness: h.to_string(), name: name.to_string(), path, version, signed_in })
        })
        .collect()
}

fn method_words(m: &str) -> &str {
    match m {
        "launchd" => "a launchd agent",
        "systemd" => "a systemd service",
        "docker" => "a Docker container",
        "nohup" => "in the background until a restart",
        _ => "an unknown way",
    }
}

#[allow(clippy::too_many_arguments)]
fn method(
    id: &str,
    label: &str,
    detail: String,
    reason: Option<String>,
    options: Vec<ServerOption>,
) -> ServerMethod {
    ServerMethod {
        id: id.into(),
        label: label.into(),
        detail,
        available: reason.is_none(),
        reason: reason.unwrap_or_default(),
        recommended: false,
        options,
    }
}

/// Decide how it can be installed and what the owner's choice would do, from what the remote
/// check printed.
pub fn plan(target: &str, facts: &Facts, local: &Local, choice: &Choice) -> ServerCheck {
    let host = host_part(target);
    let os = facts.get("os").to_string();
    let arch = norm_arch(facts.get("arch"));
    let user = facts.get("user").to_string();
    let who = if user.is_empty() { "its user".to_string() } else { user.clone() };
    // In a command to copy: only a plain user name, never text the remote made up.
    let cmd_who = command_user(&user);
    let port = choice.port;
    let mut problems = vec![];
    let mut blockers = vec![];
    let mut warnings = vec![];

    // Where it can be reached: Tailscale, its private network address, or every network.
    let ts_raw = facts.get("tailscale");
    let ts: Value = serde_json::from_str(ts_raw).unwrap_or_default();
    let ts_running = ts["BackendState"] == "Running";
    let ts_ips: Vec<IpAddr> = ts["Self"]["TailscaleIPs"]
        .as_array()
        .map(|a| a.iter().filter_map(|i| i.as_str()?.parse().ok()).collect())
        .unwrap_or_default();
    let ts_ok = |ip: &&IpAddr| tailscale_ip(**ip) || (local.test_net && ip.is_loopback());
    let ts_ip = ts_ips
        .iter()
        .filter(ts_ok)
        .find(|ip| ip.is_ipv4())
        .or_else(|| ts_ips.iter().find(ts_ok))
        .copied()
        .filter(|_| ts_running);
    let ts_name = ts["Self"]["DNSName"].as_str().unwrap_or("").trim_end_matches('.').to_string();
    let ts_address = ts_ip.map(|ip| {
        if ts_name.is_empty() || !valid_address(&ts_name) { ip.to_string() } else { ts_name.clone() }
    });
    let lan: Option<IpAddr> =
        facts.get("lan").parse().ok().filter(|ip| matches!(ip, IpAddr::V4(v4) if v4.is_private()));
    let networks = vec![
        ServerNetwork {
            id: "tailscale".into(),
            label: "Tailscale only".into(),
            detail: "Your devices on your tailnet reach it, the phone app too. Nothing else can.".into(),
            address: ts_address.clone().unwrap_or_default(),
            available: ts_ip.is_some(),
            reason: if ts_ip.is_some() {
                String::new()
            } else if ts_raw.is_empty() {
                format!("Tailscale is not on {host}.")
            } else {
                format!("Tailscale is not running on {host}.")
            },
            recommended: ts_ip.is_some(),
        },
        ServerNetwork {
            id: "lan".into(),
            label: "Local network".into(),
            detail: match lan {
                Some(ip) => {
                    format!("Devices on the same network reach it at {ip}. The phone app needs Tailscale.")
                }
                None => "Devices on the same network reach it. The phone app needs Tailscale.".into(),
            },
            address: lan.map(|ip| ip.to_string()).unwrap_or_default(),
            available: lan.is_some(),
            reason: if lan.is_some() {
                String::new()
            } else {
                format!("{host} has no private network address.")
            },
            recommended: ts_ip.is_none() && lan.is_some(),
        },
        ServerNetwork {
            id: "all".into(),
            label: "Every network".into(),
            detail: format!(
                "Listens on every network of {host}, public ones too. Anyone who can reach the port can try to connect; they still need a pairing code."
            ),
            address: ts_address.clone().or(lan.map(|ip| ip.to_string())).unwrap_or_else(|| host.to_string()),
            available: true,
            reason: String::new(),
            recommended: false,
        },
    ];
    let default_network = networks.iter().find(|n| n.recommended).map(|n| n.id.clone()).unwrap_or_default();
    let mut network = choice.network.clone().filter(|n| !n.is_empty()).unwrap_or(default_network);
    let (mut address, mut listen_ip) = match network.as_str() {
        "tailscale" if ts_ip.is_some() => {
            (ts_address.clone().unwrap_or_default(), ts_ip.unwrap().to_string())
        }
        "lan" if lan.is_some() => (lan.unwrap().to_string(), lan.unwrap().to_string()),
        "all" => (networks[2].address.clone(), "all".to_string()),
        _ => (
            ts_address.clone().or(lan.map(|ip| ip.to_string())).unwrap_or_else(|| host.to_string()),
            String::new(),
        ),
    };

    // Something there already?
    let installed_version = Some(facts.get("installed_version").to_string()).filter(|v| !v.is_empty());
    let installed_method = facts.get("installed_method").to_string();
    let installed_port = installed_method_port(facts);
    let container = facts.get("container");
    let ours_running = match installed_method.as_str() {
        "docker" => container == "1 true",
        // The service itself, not any bosund process: a stopped agent is not "running".
        "launchd" | "systemd" => facts.get("service") == "running",
        "nohup" => facts.get("nohup") == "running",
        _ => false,
    };
    let running = if ours_running {
        "ours"
    } else if facts.get("running") == "yes" || container.ends_with(" true") {
        "other"
    } else {
        ""
    };
    let disk_mb = facts.get("disk_kb").parse::<u64>().unwrap_or(0) / 1024;
    let linger = facts.get("linger").to_string();

    // The machine itself, whatever the method.
    if !["arm64", "amd64"].contains(&arch.as_str()) && !os.is_empty() {
        problems.push(format!(
            "{host} has a {arch} chip; Bosun installs on Arm (arm64) and Intel/AMD (amd64) only."
        ));
    }
    if !matches!(os.as_str(), "Darwin" | "Linux") {
        problems.push(format!(
            "{host} runs {}; Bosun installs on macOS and Linux only.",
            if os.is_empty() { "an unknown system" } else { &os }
        ));
    }
    if running == "other" {
        problems.push(format!(
            "A Bosun daemon that Bosun did not install already runs on {host}. On {host} run `bosun pair {address}`, copy the link, then use Add copied host."
        ));
    }

    // Ways to run it there.
    let small = |need: u64| {
        (disk_mb > 0 && disk_mb < need)
            .then(|| format!("{host} has {disk_mb} MB free; this needs about {need} MB."))
    };
    let same_chip = if local.release {
        (arch != "arm64").then(|| {
            format!("{host} is an Intel Mac, and Bosun has no release build for those yet. Build bosund on {host} itself from the source.")
        })
    } else {
        (arch != local.arch).then(|| {
            format!(
                "{host} has a different chip ({arch}) from this Mac ({}). Build bosund on {host} itself, or add it from a Mac with the same chip.",
                local.arch
            )
        })
    };
    let triple = linux_triple(&arch);
    let linux_build = (!local.zigbuild && !local.release).then(|| {
        format!(
            "This Mac cannot build bosund for Linux: it needs cargo-zigbuild and zig. Run `brew install zig && cargo install cargo-zigbuild && rustup target add {triple}`, then check again."
        )
    });
    let mut methods: Vec<ServerMethod> = match os.as_str() {
        "Darwin" => vec![
            method(
                "launchd",
                "Background service",
                format!(
                    "A launchd agent: starts when {who} logs in and restarts if it stops. Agents use {host}'s own harnesses and sign-ins."
                ),
                same_chip.clone().or_else(|| small(300)),
                vec![],
            ),
            method(
                "nohup",
                "Run until restart",
                format!(
                    "Starts now in the background. Nothing is installed to start it again: after {host} restarts, add it again."
                ),
                same_chip.clone().or_else(|| small(300)),
                vec![],
            ),
        ],
        "Linux" => {
            let linger_option = match linger.as_str() {
                "" => vec![],
                state => vec![ServerOption {
                    id: "keep_running_without_login".into(),
                    label: "Keep running when nobody is logged in".into(),
                    detail: match state {
                        "on" => format!("Already on for {who}."),
                        "allowed" => format!(
                            "Bosun turns on lingering for {who}. Without it, it stops when {who} logs out."
                        ),
                        _ => format!(
                            "Needs sudo once. On {host} run this, then check again. Without it, it stops when {who} logs out."
                        ),
                    },
                    state: state.into(),
                    command: format!("sudo loginctl enable-linger {cmd_who}"),
                }],
            };
            vec![
                method(
                    "systemd",
                    "Service",
                    format!("A systemd user service that restarts if it stops. Agents use {host}'s own harnesses and sign-ins."),
                    (facts.get("systemd") != "yes")
                        .then(|| format!("{host} has no systemd."))
                        .or_else(|| linux_build.clone())
                        .or_else(|| small(300)),
                    linger_option,
                ),
                method(
                    "docker",
                    "Docker container",
                    "Isolated, and restarts with Docker. Harnesses must be signed in inside the container; its data is in a Docker volume.".into(),
                    match facts.get("docker") {
                        "ok" => None,
                        "denied" => Some(format!(
                            "Docker is on {host}, but {who} cannot use it without sudo. On {host} run `sudo usermod -aG docker {cmd_who}`, log out and in again, then check again."
                        )),
                        _ => Some(format!(
                            "Docker is not installed on {host}. To use it, on {host} run `curl -fsSL https://get.docker.com | sh && sudo usermod -aG docker {cmd_who}`"
                        )),
                    }
                    .or_else(|| {
                        (!local.docker).then(|| {
                            "Docker is not running on this Mac, and the image is built here. Start Docker Desktop or OrbStack, then check again.".to_string()
                        })
                    })
                    .or_else(|| small(3000)),
                    vec![],
                ),
                method(
                    "nohup",
                    "Run until restart",
                    format!("Starts now in the background. Nothing is installed to start it again: after {host} restarts, add it again."),
                    linux_build.clone().or_else(|| small(300)),
                    vec![],
                ),
            ]
        }
        _ => vec![],
    };
    if let Some(i) = methods.iter().position(|m| m.available) {
        methods[i].recommended = true;
    }
    if ours_running {
        for m in &mut methods {
            m.recommended = false;
        }
        let v = installed_version.clone().unwrap_or_else(|| "(unknown version)".into());
        let mut detail = format!(
            "Bosun {v} runs there as {}, port {}. Pair this app with it; nothing is installed.",
            method_words(&installed_method),
            installed_port.map(|p| p.to_string()).unwrap_or_else(|| "?".into())
        );
        if v != VERSION {
            detail.push_str(&format!(" Reinstall to update it to {VERSION}."));
        }
        methods.insert(
            0,
            ServerMethod {
                id: "pair".into(),
                label: "Use the Bosun already running there".into(),
                detail,
                available: true,
                reason: String::new(),
                recommended: true,
                options: vec![],
            },
        );
    }
    methods.sort_by_key(|m| (!m.recommended, !m.available));
    let default_method =
        methods.iter().find(|m| m.recommended).or(methods.first()).map(|m| m.id.clone()).unwrap_or_default();
    let chosen = choice.method.clone().filter(|m| !m.is_empty()).unwrap_or(default_method);
    let picked = methods.iter().find(|m| m.id == chosen);

    // Pairing uses the address the running one listens on, not today's choice. (Installs from
    // before `listen=` was written keep the choice.)
    let installed_listen = facts.get("installed_listen");
    if chosen == "pair" && !installed_listen.is_empty() {
        if installed_listen == "all" {
            network = "all".into();
            listen_ip = "all".into();
        } else if let Ok(ip) = installed_listen.parse::<IpAddr>() {
            listen_ip = ip.to_string();
            if Some(ip) == ts_ip {
                network = "tailscale".into();
                address = ts_address.clone().unwrap_or_else(|| ip.to_string());
            } else if Some(ip) == lan {
                network = "lan".into();
                address = ip.to_string();
            } else {
                network = String::new();
                address = ip.to_string();
            }
        }
    }

    // What stands in the way of this choice.
    blockers.extend(problems.iter().cloned());
    match picked {
        Some(m) if !m.available => blockers.push(m.reason.clone()),
        None if !methods.is_empty() => {
            blockers.push(format!("{host} cannot run Bosun as {}.", method_words(&chosen)))
        }
        _ => {}
    }
    if chosen != "pair" {
        match networks.iter().find(|n| n.id == network) {
            Some(n) if !n.available => blockers.push(n.reason.clone()),
            None => blockers.push(format!(
                "{host} has no Tailscale or private network address, and Bosun does not listen on public networks by itself. Turn Tailscale on there (recommended), or choose to listen on every network."
            )),
            _ => {}
        }
        // The port is taken, and not by the server Bosun is about to replace on that port.
        if facts.get("port_busy") == "yes" && !(ours_running && installed_port == Some(port)) {
            blockers.push(format!(
                "Port {port} is already in use on {host}. Pick another port, then check again."
            ));
        }
    }
    let linger_wanted = chosen == "systemd" && choice.linger && linger != "on";
    if linger_wanted {
        match linger.as_str() {
            "allowed" => {}
            "sudo" => blockers.push(format!(
                "Keeping it running when nobody is logged in needs sudo once. On {host} run `sudo loginctl enable-linger {cmd_who}`, then check again."
            )),
            _ => blockers.push(format!("{host} has no loginctl, so it cannot keep running when nobody is logged in.")),
        }
    }

    // What to know before.
    let listen_words = if listen_ip == "all" { "every network".to_string() } else { address.clone() };
    if chosen != "pair" {
        match network.as_str() {
            "all" => warnings.push(format!(
                "Bosun will listen on every network of {host}, public ones too. Anyone who can reach port {port} there can try to connect (they still need a pairing code)."
            )),
            "lan" => warnings.push(format!(
                "It is reached at {address} on your local network only. The phone app needs Tailscale."
            )),
            _ => {}
        }
        match chosen.as_str() {
            "launchd" => warnings.push(format!(
                "After {host} restarts, Bosun starts again once {who} logs in (a launchd agent runs in a login session)."
            )),
            "nohup" => {
                warnings.push(format!("Nothing starts it again after {host} restarts: add the server again then."));
                if os == "Linux" && linger != "on" {
                    warnings.push(format!(
                        "It may also stop when {who} logs out: some systems end a user's processes at logout unless lingering is on."
                    ));
                }
            }
            "systemd" if linger != "on" && !choice.linger => {
                warnings.push(format!("It runs only while {who} is logged in to {host}."))
            }
            "docker" if network == "tailscale" => warnings.push(format!(
                "Docker publishes the port on {host}'s Tailscale address. If Docker starts before Tailscale after a reboot, the container cannot start: run `docker start bosund` there, or add the server again."
            )),
            _ => {}
        }
        if !installed_method.is_empty() {
            if installed_method != chosen {
                warnings.push(format!(
                    "Bosun {} is installed on {host} as {}; it is stopped and replaced.{}",
                    installed_version.clone().unwrap_or_default(),
                    method_words(&installed_method),
                    if (installed_method == "docker") != (chosen == "docker") {
                        " Its chats and settings stay where they are, but the new one starts without them."
                    } else {
                        " Its chats and settings stay."
                    }
                ));
            } else if ours_running {
                warnings.push(format!(
                    "Bosun {} is installed on {host}; it will be replaced with {VERSION}. Its chats and settings stay.",
                    installed_version.clone().unwrap_or_else(|| "(unknown version)".into())
                ));
            }
        }
    }

    let stop_old = !installed_method.is_empty() && installed_method != chosen && chosen != "pair";
    let stop_line = stop_old.then(|| format!("Stop the {} install there", installed_method));
    let build = if local.release {
        "Get bosund from this version's release (checked against its checksum)"
    } else if local.have_bins {
        "Build bosund on this Mac (release; seconds when it is up to date)"
    } else {
        "Build bosund on this Mac (release, a few minutes the first time)"
    };
    let linux_bins = if local.release {
        format!("Get bosund for Linux ({arch}) from this version's release (checked against its checksum)")
    } else {
        format!("Build a static bosund for Linux ({arch}) on this Mac")
    };
    let mut steps: Vec<String> = match chosen.as_str() {
        "launchd" => vec![
            build.into(),
            "Copy bosund and bosun to ~/.bosun-server/bin".into(),
            format!("Start it with launchd: it starts when {who} logs in and restarts if it stops"),
            format!("Listen for this app on {listen_words}, port {port}"),
            "Pair this app with it".into(),
        ],
        "nohup" if os == "Darwin" => vec![
            build.into(),
            "Copy bosund and bosun to ~/.bosun-server/bin".into(),
            format!("Start it in the background with nohup, until {host} restarts"),
            format!("Listen for this app on {listen_words}, port {port}"),
            "Pair this app with it".into(),
        ],
        "nohup" => vec![
            linux_bins.clone(),
            "Copy bosund and bosun to ~/.bosun-server/bin".into(),
            format!("Start it in the background with nohup, until {host} restarts"),
            format!("Listen for this app on {listen_words}, port {port}"),
            "Pair this app with it".into(),
        ],
        "docker" => vec![
            format!("Build the bosund image for linux/{arch} on this Mac (reused when it is there)"),
            format!("Send the image to {host} over SSH"),
            format!("Run it in Docker (restarts with Docker), published on {listen_words}, port {port}"),
            "Pair this app with it".into(),
        ],
        "systemd" => {
            let mut s = vec![
                linux_bins.clone(),
                "Copy bosund and bosun to ~/.bosun-server/bin".into(),
                "Start it with systemd --user: it restarts if it stops".into(),
            ];
            if linger_wanted {
                s.push(format!("Turn on lingering for {who} (loginctl enable-linger), so it runs when nobody is logged in"));
            }
            s.push(format!("Listen for this app on {listen_words}, port {port}"));
            s.push("Pair this app with it".into());
            s
        }
        "pair" => vec!["It is already installed and running: pair this app with it".into()],
        _ => vec![],
    };
    if let Some(line) = stop_line {
        // Before the step that starts the new one.
        steps.insert(2.min(steps.len()), line);
    }
    let bins = [
        "~/.bosun-server/bin: bosund and bosun",
        "~/.bosun-server/data: its chats, settings and vault",
        "~/.bosun-server/logs/bosund.log",
    ];
    let files: Vec<String> = match chosen.as_str() {
        "launchd" => bins
            .iter()
            .map(|s| s.to_string())
            .chain(["~/Library/LaunchAgents/org.bosun.server.plist".to_string()])
            .collect(),
        "systemd" => bins
            .iter()
            .map(|s| s.to_string())
            .chain(["~/.config/systemd/user/bosund.service".to_string()])
            .collect(),
        "nohup" => {
            bins.iter().map(|s| s.to_string()).chain(["~/.bosun-server/bosund.pid".to_string()]).collect()
        }
        "docker" => vec![
            "The bosund container and its image".into(),
            "The Docker volume bosund-data: its chats, settings and vault".into(),
            "~/.bosun-server/install: what was installed".into(),
        ],
        _ => vec![],
    };

    // On macOS an SSH session cannot read the login keychain, where Claude Code keeps its
    // sign-in: a "not signed in" from there is not known, never "signed out".
    let agents: Vec<ServerAgent> = found_agents(facts)
        .into_iter()
        .map(|a| ServerAgent {
            signed_in: if os == "Darwin" { a.signed_in.filter(|s| *s) } else { a.signed_in },
            ..a
        })
        .collect();

    ServerCheck {
        target: target.into(),
        os,
        os_version: facts.get("osver").into(),
        arch,
        user,
        hostname: facts.get("hostname").into(),
        docker: match facts.get("docker") {
            "" => "missing".into(),
            d => d.into(),
        },
        disk_free_mb: disk_mb,
        tailscale: ts_address,
        address,
        listen_ip,
        port: if chosen == "pair" { installed_port.unwrap_or(port) } else { port },
        running: running.into(),
        installed_version,
        installed_method,
        agents,
        linger,
        methods,
        networks,
        method: chosen,
        network,
        problems,
        steps,
        files,
        blockers,
        warnings,
    }
}

/// A remote user name fit for a command to copy, or "your user".
fn command_user(user: &str) -> String {
    let mut c = user.chars();
    let ok = matches!(c.next(), Some('a'..='z' | '_'))
        && c.all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || "._-".contains(ch))
        && user.len() <= 32;
    if ok { user.to_string() } else { "your user".to_string() }
}

fn installed_method_port(facts: &Facts) -> Option<u16> {
    facts.get("installed_port").parse().ok()
}

// ---- running things ----

struct Ran {
    ok: bool,
    code: i32,
    stdout: String,
    stderr: String,
}

/// Run a command, sending each line to the job's log (stdout only when `log_stdout`).
async fn run(
    d: &Daemon,
    job: Option<&str>,
    mut cmd: Command,
    stdin: Option<&Path>,
    timeout: Duration,
    log_stdout: bool,
) -> Result<Ran, String> {
    cmd.stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
    match stdin {
        Some(p) => {
            cmd.stdin(std::fs::File::open(p).map_err(|e| format!("open {}: {e}", p.display()))?);
        }
        None => {
            cmd.stdin(Stdio::null());
        }
    }
    let mut child =
        cmd.spawn().map_err(|e| format!("could not start {:?}: {e}", cmd.as_std().get_program()))?;
    let (out, err) = (child.stdout.take(), child.stderr.take());
    let read = async {
        let read_out = async {
            let mut all = String::new();
            if let Some(out) = out {
                let mut lines = BufReader::new(out).lines();
                while let Ok(Some(l)) = lines.next_line().await {
                    if log_stdout && let Some(id) = job {
                        d.server_log(id, &l);
                    }
                    all.push_str(&l);
                    all.push('\n');
                }
            }
            all
        };
        let read_err = async {
            let mut all = String::new();
            if let Some(err) = err {
                let mut lines = BufReader::new(err).lines();
                while let Ok(Some(l)) = lines.next_line().await {
                    if let Some(id) = job {
                        d.server_log(id, &l);
                    }
                    all.push_str(&l);
                    all.push('\n');
                }
            }
            all
        };
        let (o, e) = tokio::join!(read_out, read_err);
        let status = child.wait().await;
        (o, e, status)
    };
    match tokio::time::timeout(timeout, read).await {
        Ok((stdout, stderr, Ok(status))) => {
            Ok(Ran { ok: status.success(), code: status.code().unwrap_or(-1), stdout, stderr })
        }
        Ok((_, _, Err(e))) => Err(e.to_string()),
        Err(_) => Err(format!("it took longer than {} s and was stopped", timeout.as_secs())),
    }
}

impl Daemon {
    fn ssh_command(&self, target: &str, script_body: &str, args: &[&str]) -> Command {
        let mut cmd = Command::new(&self.config.ssh_bin);
        cmd.args(self.ssh_argv(target, &remote_command(&script(script_body), args)));
        cmd
    }

    fn ssh_argv(&self, target: &str, remote: &str) -> Vec<String> {
        let extra: Vec<String> = self
            .config
            .ssh_known_hosts
            .iter()
            .map(|p| format!("UserKnownHostsFile={}", p.display()))
            .collect();
        ssh_args_with(target, remote, &extra, self.config.ssh_config.as_deref())
    }

    /// Where `ssh` really goes for a target (`ssh -G`): its user, host name and port.
    async fn ssh_resolve(&self, target: &str) -> RpcResult<Resolved> {
        let mut cmd = Command::new(&self.config.ssh_bin);
        cmd.arg("-G");
        if let Some(c) = &self.config.ssh_config {
            cmd.arg("-F").arg(c);
        }
        let out =
            cmd.args(["--", target]).stdin(Stdio::null()).stderr(Stdio::null()).kill_on_drop(true).output();
        let out = tokio::time::timeout(Duration::from_secs(10), out)
            .await
            .map_err(|_| RpcErr::refused("ssh -G took too long"))?
            .map_err(|e| RpcErr::refused(format!("ssh: {e}")))?;
        let r = Resolved::parse(target, &String::from_utf8_lossy(&out.stdout));
        if !valid_address(&r.hostname) {
            return Err(RpcErr::refused(format!("{target} resolves to a host name Bosun does not accept.")));
        }
        Ok(r)
    }

    /// The host's keys, as `ssh-keyscan` sees them: `(known_hosts line, type, SHA256 fingerprint)`.
    async fn keyscan(&self, target: &str) -> RpcResult<(String, u16, Vec<(String, String, String)>)> {
        let Resolved { hostname: host, port, .. } = self.ssh_resolve(target).await?;
        let out = Command::new(&self.config.ssh_keyscan_bin)
            .args(["-T", "10", "-t", "ed25519,ecdsa,rsa", "-p", &port.to_string(), &host])
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .output();
        let out = tokio::time::timeout(Duration::from_secs(20), out)
            .await
            .map_err(|_| RpcErr::refused(format!("{host} did not answer in time.")))?
            .map_err(|e| RpcErr::refused(format!("ssh-keyscan: {e}")))?;
        let keys: Vec<_> = String::from_utf8_lossy(&out.stdout)
            .lines()
            .filter(|l| !l.starts_with('#'))
            .filter_map(|l| {
                let mut w = l.split_whitespace();
                let (_, kind, blob) = (w.next()?, w.next()?, w.next()?);
                Some((l.trim().to_string(), kind.to_string(), fingerprint(blob)?))
            })
            .collect();
        if keys.is_empty() {
            return Err(RpcErr::refused(format!("{host} gave no SSH host key. Is SSH on there?")));
        }
        Ok((host, port, keys))
    }

    /// The key an unknown host shows, for the owner to compare before trusting it.
    pub async fn server_hostkey(&self, target: &str) -> RpcResult<Value> {
        if !valid_target(target) {
            return Err(RpcErr::invalid("That is not an SSH host."));
        }
        let (host, port, keys) = self.keyscan(target).await?;
        let best = ["ssh-ed25519", "ecdsa-sha2-nistp256", "ssh-rsa"]
            .iter()
            .find_map(|k| keys.iter().find(|(_, kind, _)| kind == k))
            .unwrap_or(&keys[0]);
        Ok(json!({ "host": host, "port": port, "key_type": best.1, "fingerprint": best.2 }))
    }

    /// Add the host's key to known_hosts, only if it still has the fingerprint the owner saw.
    pub async fn server_trust_key(&self, target: &str, fingerprint: &str) -> RpcResult<()> {
        if !valid_target(target) {
            return Err(RpcErr::invalid("That is not an SSH host."));
        }
        let (_, _, keys) = self.keyscan(target).await?;
        let Some((line, _, _)) = keys.iter().find(|(_, _, f)| f == fingerprint) else {
            return Err(RpcErr::refused(
                "The host now shows a different key from the one you saw. Check it again before trusting it.",
            ));
        };
        let path = self.config.ssh_known_hosts.clone().unwrap_or_else(|| {
            std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default().join(".ssh/known_hosts")
        });
        append_known_host(&path, line).map_err(|e| RpcErr::internal(format!("known_hosts: {e}")))
    }

    /// Run a script on the target. A failed SSH connection becomes words for the owner; a failed
    /// script becomes its last lines.
    #[allow(clippy::too_many_arguments)]
    async fn remote(
        &self,
        job: Option<&str>,
        target: &str,
        body: &str,
        args: &[&str],
        stdin: Option<&Path>,
        timeout: Duration,
        log_stdout: bool,
    ) -> Result<String, String> {
        let ran = run(self, job, self.ssh_command(target, body, args), stdin, timeout, log_stdout).await?;
        if ran.code == 255 {
            return Err(ssh_failure(target, &ran.stderr));
        }
        if !ran.ok {
            let tail: Vec<&str> = ran.stderr.lines().rev().filter(|l| !l.trim().is_empty()).take(3).collect();
            let tail: Vec<String> = tail.into_iter().rev().map(scrub).collect();
            return Err(if tail.is_empty() {
                format!("It failed on {} (exit {}).", host_part(target), ran.code)
            } else {
                tail.join(" ")
            });
        }
        Ok(ran.stdout)
    }

    /// Machines to pick: each SSH alias resolved with `ssh -G`, merged with the Tailscale peer it
    /// reaches, then the peers no alias reaches.
    pub async fn server_targets(&self) -> ServerTargets {
        let config = self.config.ssh_config.clone().unwrap_or_else(|| {
            std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default().join(".ssh/config")
        });
        let peers = match crate::network::output(self, "tailscale", &["status", "--json"]).await {
            Some(json) => tailscale_peers(&json),
            None => vec![],
        };
        let resolve = |t: String| async move {
            let r = self.ssh_resolve(&t).await.unwrap_or_else(|_| Resolved {
                user: String::new(),
                hostname: host_part(&t).to_string(),
                port: 22,
            });
            (t, r)
        };
        let aliases =
            futures_util::future::join_all(ssh_config_hosts(&config).into_iter().map(resolve)).await;
        let peer_hosts = futures_util::future::join_all(peers.iter().map(|p| resolve(p.target()))).await;
        let peers: Vec<(Peer, Resolved)> =
            peers.into_iter().zip(peer_hosts.into_iter().map(|(_, r)| r)).collect();
        ServerTargets { machines: merge_targets(&aliases, &peers) }
    }

    /// After a machine refused this Mac's key: who ssh tried as, aliases that reach the same
    /// machine, and the command that adds the key there.
    pub async fn server_alternatives(&self, target: &str) -> RpcResult<ServerAlternatives> {
        if !valid_target(target) {
            return Err(RpcErr::invalid("That is not an SSH host."));
        }
        let r = self.ssh_resolve(target).await?;
        let user = match target.split_once('@') {
            Some((u, _)) => u.to_string(),
            None => r.user.clone(),
        };
        let machines = self.server_targets().await.machines;
        Ok(ServerAlternatives {
            aliases: alternatives(target, &r.hostname, &machines),
            user,
            hostname: r.hostname,
            copy_id: format!("ssh-copy-id {target}"),
        })
    }

    async fn local_facts(&self, remote_arch: &str) -> Local {
        let docker = Command::new(&self.config.docker_bin)
            .args(["info", "--format", "{{.ServerVersion}}"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .status();
        let docker =
            matches!(tokio::time::timeout(Duration::from_secs(10), docker).await, Ok(Ok(s)) if s.success());
        let triple = linux_triple(remote_arch);
        // A test folder of binaries has Linux ones in `linux-<arch>/` when it has any.
        let zigbuild = match &self.config.server_bins {
            Some(dir) => dir.join(format!("linux-{remote_arch}")).is_dir(),
            None if self.uses_release() => false,
            None => {
                crate::localtools::find_program("cargo-zigbuild").is_some()
                    && crate::localtools::find_program("zig").is_some()
                    && rust_target_installed(&triple).await
            }
        };
        let release = self.uses_release();
        Local {
            arch: local_arch(),
            docker,
            zigbuild,
            test_net: self.config.net_bin.is_some(),
            have_bins: release || self.config.server_bins.is_some() || release_bins(None).is_some(),
            release,
        }
    }

    pub async fn server_check(&self, target: &str, choice: &Choice) -> RpcResult<ServerCheck> {
        check_input(target, choice)?;
        let out = self
            .remote(None, target, CHECK, &[&choice.port.to_string()], None, Duration::from_secs(40), false)
            .await
            .map_err(RpcErr::refused)?;
        let facts = Facts::parse(&out);
        let local = self.local_facts(&norm_arch(facts.get("arch"))).await;
        Ok(plan(target, &facts, &local, choice))
    }

    pub fn servers(&self) -> RpcResult<Vec<Server>> {
        Ok(self.db.kv_get(KEY)?.and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default())
    }

    fn save_servers(&self, list: &[Server]) -> RpcResult<()> {
        self.db.kv_set(KEY, &serde_json::to_string(list).map_err(RpcErr::internal)?)?;
        self.hub.changed("servers");
        Ok(())
    }

    pub fn server_job(&self, id: &str) -> RpcResult<ServerJob> {
        self.drop_old_links();
        lock(&self.servers.jobs).get(id).map(|j| j.view.clone()).ok_or_else(|| RpcErr::not_found("job"))
    }

    /// Links nobody took within `LINK_MS` are dropped.
    fn drop_old_links(&self) {
        let now = self.now();
        for job in lock(&self.servers.jobs).values_mut() {
            if job.link.is_some() && job.view.finished_at.is_some_and(|t| now - t > LINK_MS) {
                job.link = None;
                job.view.link_ready = false;
            }
        }
    }

    /// Stop a running install. What it already did on the server stays; installing again
    /// replaces it, and "Stop and remove" takes it away.
    pub fn server_cancel(&self, id: &str) -> RpcResult<()> {
        let jobs = lock(&self.servers.jobs);
        let job = jobs.get(id).ok_or_else(|| RpcErr::not_found("job"))?;
        job.cancel.cancel();
        Ok(())
    }

    /// The pairing link an install made, once. After that it is gone from memory.
    pub fn server_take_link(&self, id: &str) -> RpcResult<Value> {
        self.drop_old_links();
        let mut jobs = lock(&self.servers.jobs);
        let job = jobs.get_mut(id).ok_or_else(|| RpcErr::not_found("job"))?;
        let link =
            job.link.take().ok_or_else(|| RpcErr::refused("This job's pairing link was already used."))?;
        job.view.link_ready = false;
        drop(jobs);
        self.hub.changed("servers");
        Ok(json!({ "link": link }))
    }

    fn server_log(&self, id: &str, line: &str) {
        let line = scrub(&clean(line.trim_end()));
        if line.trim().is_empty() {
            return;
        }
        if let Some(job) = lock(&self.servers.jobs).get_mut(id) {
            job.view.log.push(line.chars().take(300).collect());
            let extra = job.view.log.len().saturating_sub(LOG_LINES);
            job.view.log.drain(..extra);
        }
        self.server_signal(false);
    }

    /// `changed {topic: "servers"}`, at most every 250 ms for log lines.
    fn server_signal(&self, now: bool) {
        let mut last = lock(&self.servers.last_signal);
        if now || last.is_none_or(|t| t.elapsed() >= Duration::from_millis(250)) {
            *last = Some(Instant::now());
            self.hub.changed("servers");
        }
    }

    fn server_step(&self, id: &str, key: &str, state: &str) {
        if let Some(job) = lock(&self.servers.jobs).get_mut(id)
            && let Some(step) = job.view.steps.iter_mut().find(|s| s.key == key)
        {
            step.state = state.into();
        }
        self.server_signal(true);
    }

    /// Start installing on `target`. The job's steps and log come with `changed {topic: "servers"}`.
    pub async fn server_install(self: &Arc<Self>, target: &str, choice: Choice) -> RpcResult<ServerJob> {
        check_input(target, &choice)?;
        let id = crate::db::new_id("srvjob");
        {
            let mut jobs = lock(&self.servers.jobs);
            if jobs.values().any(|j| j.view.target == target && j.view.state == "running") {
                return Err(RpcErr::refused(format!("Bosun is already installing on {target}.")));
            }
            jobs.retain(|_, j| {
                j.view.state == "running" || j.view.finished_at.is_some_and(|t| t > self.now() - 3_600_000)
            });
            let view = ServerJob {
                id: id.clone(),
                target: target.into(),
                state: "running".into(),
                steps: vec![step("check", &format!("Check {}", host_part(target)))],
                log: vec![],
                error: String::new(),
                server: None,
                link_ready: false,
                started_at: self.now(),
                finished_at: None,
            };
            jobs.insert(id.clone(), Job { view, link: None, cancel: Default::default() });
        }
        self.server_signal(true);
        let d = self.clone();
        let (job_id, target) = (id.clone(), target.to_string());
        let cancel = lock(&self.servers.jobs).get(&id).map(|j| j.cancel.clone()).unwrap_or_default();
        tokio::spawn(async move {
            // Dropping the install on cancel kills the program it runs (`kill_on_drop`).
            let result = tokio::select! {
                r = d.install(&job_id, &target, &choice) => r,
                _ = cancel.cancelled() => Err("Cancelled. What was already done there stays until you install again or remove it.".into()),
            };
            {
                let mut jobs = lock(&d.servers.jobs);
                if let Some(job) = jobs.get_mut(&job_id) {
                    job.view.finished_at = Some(d.now());
                    match result {
                        Ok(()) => job.view.state = "done".into(),
                        Err(e) => {
                            job.view.state = "failed".into();
                            job.view.error = e;
                            for s in job.view.steps.iter_mut().filter(|s| s.state == "running") {
                                s.state = "failed".into();
                            }
                        }
                    }
                }
            }
            d.server_signal(true);
        });
        self.server_job(&id)
    }

    async fn install(self: &Arc<Self>, id: &str, target: &str, choice: &Choice) -> Result<(), String> {
        let host = host_part(target).to_string();
        self.server_step(id, "check", "running");
        let out = self
            .remote(
                Some(id),
                target,
                CHECK,
                &[&choice.port.to_string()],
                None,
                Duration::from_secs(40),
                false,
            )
            .await?;
        let facts = Facts::parse(&out);
        let local = self.local_facts(&norm_arch(facts.get("arch"))).await;
        // The choice is checked again against what is there now.
        let check = plan(target, &facts, &local, choice);
        if let Some(b) = check.blockers.first() {
            return Err(b.clone());
        }
        for w in &check.warnings {
            self.server_log(id, w);
        }
        let kind = check.method.clone();
        let port = check.port;
        let linux = check.os == "Linux";
        let listen_words = if check.listen_ip == "all" { "every network" } else { &check.address };
        let old = check.installed_method.clone();
        let stop_old = !old.is_empty() && old != kind && kind != "pair";
        let mut steps: Vec<(&str, String)> = match kind.as_str() {
            "launchd" | "systemd" | "nohup" => vec![
                (
                    "build",
                    if linux {
                        format!("Build bosund for Linux ({})", check.arch)
                    } else {
                        "Get bosund for macOS".into()
                    },
                ),
                ("send", format!("Copy it to {host}")),
                (
                    "start",
                    match kind.as_str() {
                        "launchd" => "Start it with launchd".into(),
                        "systemd" => "Start it with systemd".into(),
                        _ => "Start it in the background".into(),
                    },
                ),
                ("listen", format!("Listen on {listen_words}")),
                ("pair", "Pair this app".into()),
            ],
            "docker" => vec![
                ("build", format!("Build the image for linux/{}", check.arch)),
                ("send", format!("Send it to {host}")),
                ("start", "Start the container".into()),
                ("pair", "Pair this app".into()),
            ],
            _ => vec![("pair", "Pair this app".into())],
        };
        if stop_old {
            steps.insert(2, ("stop", format!("Stop the {old} install")));
        }
        {
            let mut jobs = lock(&self.servers.jobs);
            if let Some(job) = jobs.get_mut(id) {
                job.view.steps.extend(steps.iter().map(|(k, l)| step(k, l)));
            }
        }
        self.server_step(id, "check", "done");

        let method = if kind == "pair" { old.clone() } else { kind.clone() };
        let bind = if check.listen_ip == "all" { "0.0.0.0" } else { "127.0.0.1" };
        let path = service_path(facts.get("login_path"), &check.os);
        let list_before = self.servers().unwrap_or_default();
        let mut image = String::new();
        match kind.as_str() {
            "launchd" | "systemd" | "nohup" => {
                self.server_step(id, "build", "running");
                let (bosund, bosun) = self.server_bins(id, linux, &check.arch).await?;
                self.server_step(id, "build", "done");
                self.server_step(id, "send", "running");
                for (file, name) in [(&bosund, "bosund"), (&bosun, "bosun")] {
                    let dest = format!(".bosun-server/bin/{name}");
                    self.remote(
                        Some(id),
                        target,
                        PUT,
                        &[&dest, "755"],
                        Some(file),
                        transfer_timeout(file.metadata().map(|m| m.len()).unwrap_or(0)),
                        true,
                    )
                    .await?;
                }
                self.server_step(id, "send", "done");
                if stop_old {
                    self.stop_old(id, target, &old, &list_before).await?;
                }
                self.server_step(id, "start", "running");
                let port_s = port.to_string();
                let out = match kind.as_str() {
                    "launchd" => {
                        self.remote(
                            Some(id),
                            target,
                            LAUNCHD_START,
                            &[&port_s, bind, VERSION, &path, &check.listen_ip],
                            None,
                            Duration::from_secs(60),
                            true,
                        )
                        .await?
                    }
                    "systemd" => {
                        let linger = if choice.linger && check.linger == "allowed" { "yes" } else { "no" };
                        self.remote(
                            Some(id),
                            target,
                            SYSTEMD_START,
                            &[&port_s, bind, VERSION, &path, linger, &check.listen_ip],
                            None,
                            Duration::from_secs(60),
                            true,
                        )
                        .await?
                    }
                    _ => {
                        self.remote(
                            Some(id),
                            target,
                            NOHUP_START,
                            &[&port_s, bind, VERSION, &path, &check.listen_ip],
                            None,
                            Duration::from_secs(60),
                            true,
                        )
                        .await?
                    }
                };
                if out.contains("linger=failed") {
                    self.server_log(
                        id,
                        &format!("Lingering could not be turned on. To keep it running, run `sudo loginctl enable-linger {}` on {host}.", command_user(&check.user)),
                    );
                } else if out.contains("linger=no") {
                    self.server_log(
                        id,
                        &format!("Note: it stops when {} logs out of {host}. To keep it running, run `sudo loginctl enable-linger {}` there.", check.user, command_user(&check.user)),
                    );
                }
            }
            "docker" => {
                self.server_step(id, "build", "running");
                let root = if self.uses_release() { None } else { repo_root() };
                let rev = match &root {
                    Some(r) => git_rev(r).await,
                    None => None,
                };
                // The commit is in the tag; a build with uncommitted changes is always built again.
                let (tag, reuse) = match &rev {
                    Some((hash, dirty)) => (format!("{IMAGE}:{VERSION}-{hash}-{}", check.arch), !dirty),
                    None => (format!("{IMAGE}:{VERSION}-{}", check.arch), true),
                };
                image = tag.clone();
                let local_id = self.docker_image(id, &tag, &check.arch, reuse).await?;
                self.server_step(id, "build", "done");
                self.server_step(id, "send", "running");
                let there = self
                    .remote(Some(id), target, DOCKER_IMAGE, &[&tag], None, Duration::from_secs(60), false)
                    .await?;
                if there.trim() == local_id {
                    self.server_log(id, &format!("{host} already has this image."));
                    self.server_step(id, "send", "skipped");
                } else {
                    self.send_image(id, target, &tag, facts.get("gzip") == "yes").await?;
                    self.server_step(id, "send", "done");
                }
                if stop_old {
                    self.stop_old(id, target, &old, &list_before).await?;
                }
                self.server_step(id, "start", "running");
                let publish = match check.listen_ip.as_str() {
                    "all" => format!("{port}:7717"),
                    ip if ip.contains(':') => format!("[{ip}]:{port}:7717"),
                    ip => format!("{ip}:{port}:7717"),
                };
                let name = if check.hostname.is_empty() { host.clone() } else { check.hostname.clone() };
                let port_s = port.to_string();
                self.remote(
                    Some(id),
                    target,
                    DOCKER_RUN,
                    &[&tag, &publish, &name, VERSION, &port_s, &check.listen_ip],
                    None,
                    Duration::from_secs(120),
                    true,
                )
                .await?;
            }
            _ => {}
        }
        let mode = if method == "docker" { "docker" } else { "bin" };
        let status =
            self.remote(Some(id), target, WAIT, &[mode], None, Duration::from_secs(60), false).await?;
        let info: Value = serde_json::from_str(&status).unwrap_or_default();
        self.server_step(id, "start", "done");
        if steps.iter().any(|(k, _)| *k == "listen") {
            self.server_step(id, "listen", "running");
            if check.listen_ip != "all" {
                let params = json!({ "ip": check.listen_ip }).to_string();
                self.remote(Some(id), target, LISTEN, &[&params], None, Duration::from_secs(30), false)
                    .await?;
            }
            self.server_step(id, "listen", "done");
        }
        self.server_step(id, "pair", "running");
        let address = if check.address.contains(':') && !check.address.starts_with('[') {
            format!("[{}]:{port}", check.address)
        } else {
            format!("{}:{port}", check.address)
        };
        let out = self
            .remote(Some(id), target, PAIR, &[mode, &address], None, Duration::from_secs(30), false)
            .await?;
        let link =
            out.lines().map(str::trim).find(|l| l.starts_with("bosun://pair/")).unwrap_or("").to_string();
        // The link must point where the check said: a bad host cannot send the app elsewhere.
        match bosun_proto::parse_pair_link(&link) {
            Some((url, _)) if url == format!("ws://{address}/rpc") => {}
            _ => return Err(format!("{host} did not give a pairing link for {address}.")),
        }
        let server = Server {
            id: crate::db::new_id("srv"),
            target: target.into(),
            method,
            address: check.address.clone(),
            port,
            host_id: info["id"].as_str().unwrap_or("").into(),
            name: info["name"].as_str().filter(|n| !n.is_empty()).unwrap_or(&host).into(),
            added_at: self.now(),
            image: if image.is_empty() && !stop_old { list_image(&list_before, target) } else { image },
        };
        let mut list = self.servers().map_err(|e| e.message)?;
        list.retain(|s| s.target != target && (server.host_id.is_empty() || s.host_id != server.host_id));
        list.push(server.clone());
        self.save_servers(&list).map_err(|e| e.message)?;
        {
            let mut jobs = lock(&self.servers.jobs);
            if let Some(job) = jobs.get_mut(id) {
                job.link = Some(link);
                job.view.link_ready = true;
                job.view.server = Some(server);
            }
        }
        self.server_step(id, "pair", "done");
        Ok(())
    }

    /// Stop the install that is there now (another way of running it comes next). Its data stays;
    /// a Docker image it ran is removed.
    async fn stop_old(&self, id: &str, target: &str, old: &str, list: &[Server]) -> Result<(), String> {
        self.server_step(id, "stop", "running");
        let image = list_image(list, target);
        self.remote(
            Some(id),
            target,
            REMOVE,
            &[old, "stop", if our_image(&image) { &image } else { "" }],
            None,
            Duration::from_secs(120),
            true,
        )
        .await?;
        self.server_step(id, "stop", "done");
        Ok(())
    }

    /// Do a server's binaries come from this version's release? Yes for a packaged app (no source
    /// folder to build from), and whenever a release address is set.
    fn uses_release(&self) -> bool {
        self.config.server_bins.is_none() && (self.config.release_url.is_some() || repo_root().is_none())
    }

    fn release_dir(&self) -> PathBuf {
        self.config.home.join("cache/releases").join(VERSION)
    }

    /// `bosund` and `bosun` of this version for a machine: this daemon's own files when the
    /// machine is like this one, else the release's archive, fetched once, checked against the
    /// release's `SHA256SUMS` and kept under the home.
    async fn fetch_release(&self, id: &str, os: &str, arch: &str) -> Result<(PathBuf, PathBuf), String> {
        let local_os = if cfg!(target_os = "macos") { "macos" } else { "linux" };
        if os == local_os
            && arch == local_arch()
            && let Ok(me) = std::env::current_exe()
            && let Some(cli) = me.parent().map(|d| d.join("bosun")).filter(|c| c.is_file())
        {
            return Ok((me, cli));
        }
        let dir = self.release_dir().join(format!("{os}-{arch}"));
        let (bosund, bosun) = (dir.join("bosund"), dir.join("bosun"));
        if bosund.is_file() && bosun.is_file() {
            self.server_log(id, &format!("Using bosund {VERSION} for {os} ({arch}), fetched before."));
            return Ok((bosund, bosun));
        }
        let base = match &self.config.release_url {
            Some(u) => u.trim_end_matches('/').to_string(),
            None => format!("{RELEASES}/v{VERSION}"),
        };
        let name = format!("bosund-{VERSION}-{os}-{}.tar.gz", if arch == "amd64" { "x64" } else { arch });
        self.server_log(id, &format!("Getting {name}…"));
        let client = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(20))
            .timeout(Duration::from_secs(900))
            .build()
            .map_err(|e| e.to_string())?;
        let missing = |what: &str| {
            format!(
                "Could not get {what} from the Bosun {VERSION} release. Is this computer online, and is that release out?"
            )
        };
        let sums = match client.get(format!("{base}/SHA256SUMS")).send().await {
            Ok(r) if r.status().is_success() => r.text().await.map_err(|_| missing("the checksums"))?,
            _ => return Err(missing("the checksums")),
        };
        let want = sums
            .lines()
            .filter_map(|l| l.split_once(char::is_whitespace))
            .find(|(_, file)| file.trim().trim_start_matches('*') == name)
            .map(|(sum, _)| sum.trim().to_lowercase())
            .filter(|s| s.len() == 64 && s.chars().all(|c| c.is_ascii_hexdigit()))
            .ok_or_else(|| format!("The Bosun {VERSION} release has no {name}."))?;
        let mut res = match client.get(format!("{base}/{name}")).send().await {
            Ok(r) if r.status().is_success() => r,
            _ => return Err(missing(&name)),
        };
        // A folder of its own for the fetch, gone again however this ends.
        struct Gone(PathBuf);
        impl Drop for Gone {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let tmp = Gone(self.release_dir().join(format!(".fetch-{}", uuid::Uuid::new_v4().simple())));
        let out = tmp.0.join("out");
        std::fs::create_dir_all(&out).map_err(|e| e.to_string())?;
        let archive = tmp.0.join(&name);
        {
            use sha2::Digest;
            use std::io::Write;
            let mut file = std::fs::File::create(&archive).map_err(|e| e.to_string())?;
            let mut hash = sha2::Sha256::new();
            let mut size = 0u64;
            while let Some(chunk) = res.chunk().await.map_err(|_| missing(&name))? {
                size += chunk.len() as u64;
                if size > RELEASE_MAX {
                    return Err(format!("{name} is larger than a daemon should be; it was not used."));
                }
                hash.update(&chunk);
                file.write_all(&chunk).map_err(|e| e.to_string())?;
            }
            if hex::encode(hash.finalize()) != want {
                return Err(format!(
                    "{name} does not match the release's checksum, so it was not used. Try again; if it happens again, report it."
                ));
            }
        }
        let mut cmd = Command::new("tar");
        cmd.arg("-xzf").arg(&archive).arg("-C").arg(&out).args(["bosund", "bosun"]);
        let ran = run(self, Some(id), cmd, None, Duration::from_secs(120), false).await?;
        let whole = |f: &Path| f.symlink_metadata().map(|m| m.is_file()).unwrap_or(false);
        if !ran.ok || !whole(&out.join("bosund")) || !whole(&out.join("bosun")) {
            return Err(format!("{name} could not be unpacked."));
        }
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::rename(&out, &dir).map_err(|e| format!("Could not keep the fetched bosund: {e}"))?;
        Ok((bosund, bosun))
    }

    /// `bosund` and `bosun` to copy: the test folder's, a release's (see `uses_release`), else
    /// this repo's release build (built first when it is missing), or a static Linux build
    /// through `cargo zigbuild`.
    async fn server_bins(&self, id: &str, linux: bool, arch: &str) -> Result<(PathBuf, PathBuf), String> {
        if let Some(dir) = &self.config.server_bins {
            let dir = if linux { dir.join(format!("linux-{arch}")) } else { dir.clone() };
            return Ok((dir.join("bosund"), dir.join("bosun")));
        }
        if self.uses_release() {
            return self.fetch_release(id, if linux { "linux" } else { "macos" }, arch).await;
        }
        let root = repo_root().ok_or_else(|| {
            "This Mac has no Bosun source folder to build bosund from. Run Bosun from its repository, then try again.".to_string()
        })?;
        let cargo = crate::localtools::find_program("cargo").ok_or_else(|| {
            "Rust (cargo) is not installed on this Mac. Install it with rustup, then try again.".to_string()
        })?;
        if linux {
            let triple = linux_triple(arch);
            self.server_log(id, &format!("Building for {triple} with cargo zigbuild…"));
            let mut cmd = Command::new(&cargo);
            cmd.args(["zigbuild", "--release", "--target", &triple, "-p", "bosund", "-p", "bosun-cli"])
                .current_dir(&root);
            let ran = run(self, Some(id), cmd, None, Duration::from_secs(3600), true).await?;
            if !ran.ok {
                return Err("The Linux build failed; its last lines are above.".into());
            }
            let dir = root.join("target").join(&triple).join("release");
            return Ok((dir.join("bosund"), dir.join("bosun")));
        }
        // Always through cargo: it is incremental, so a build that is up to date takes seconds and a
        // stale one is never copied.
        self.server_log(id, "Building bosund (release). The first build takes a few minutes…");
        let mut cmd = Command::new(&cargo);
        cmd.args(["build", "--release", "-p", "bosund", "-p", "bosun-cli"]).current_dir(&root);
        let ran = run(self, Some(id), cmd, None, Duration::from_secs(3600), true).await?;
        if !ran.ok {
            return Err("The build failed; its last lines are above.".into());
        }
        release_bins(Some(&root))
            .ok_or_else(|| "The build finished but bosund is not in target/release.".into())
    }

    /// The image's id on this Mac, built first when it is not here.
    async fn docker_image(&self, id: &str, tag: &str, arch: &str, reuse: bool) -> Result<String, String> {
        let inspect = |d: &Daemon| {
            let mut cmd = Command::new(&d.config.docker_bin);
            cmd.args(["image", "inspect", "--format", "{{.Id}}", tag]);
            cmd
        };
        let ran = run(self, None, inspect(self), None, Duration::from_secs(30), false).await?;
        if reuse && ran.ok && !ran.stdout.trim().is_empty() {
            self.server_log(id, &format!("Using the image {tag} already on this Mac."));
            return Ok(ran.stdout.trim().to_string());
        }
        let (root, dockerfile) = if self.uses_release() {
            // No source here: the release's Linux binaries, in the same image as a source build's
            // last stage.
            let (bosund, bosun) = self.fetch_release(id, "linux", arch).await?;
            let dir = self.release_dir().join(format!("image-{arch}"));
            let put = || -> std::io::Result<()> {
                std::fs::create_dir_all(&dir)?;
                std::fs::write(dir.join("Dockerfile"), RELEASE_DOCKERFILE)?;
                std::fs::copy(&bosund, dir.join("bosund"))?;
                std::fs::copy(&bosun, dir.join("bosun"))?;
                Ok(())
            };
            put().map_err(|e| format!("Could not lay out the image's files: {e}"))?;
            (dir.clone(), dir.join("Dockerfile"))
        } else {
            let root = repo_root().ok_or_else(|| {
                "This Mac has no Bosun source folder to build the image from. Run Bosun from its repository, then try again.".to_string()
            })?;
            let dockerfile = root.join("docker/bosund/Dockerfile");
            (root, dockerfile)
        };
        self.server_log(
            id,
            &format!("Building {tag} for linux/{arch}. The first build takes several minutes…"),
        );
        let mut cmd = Command::new(&self.config.docker_bin);
        cmd.args([
            "buildx",
            "build",
            "--progress",
            "plain",
            "--platform",
            &format!("linux/{arch}"),
            "--load",
            "-f",
        ])
        .arg(&dockerfile)
        .args(["-t", tag])
        .arg(&root);
        let ran = run(self, Some(id), cmd, None, Duration::from_secs(3600), true).await?;
        if !ran.ok {
            return Err("The image did not build; its last lines are above.".into());
        }
        let ran = run(self, None, inspect(self), None, Duration::from_secs(30), false).await?;
        Some(ran.stdout.trim().to_string())
            .filter(|s| !s.is_empty())
            .ok_or_else(|| "The image built but is not here.".into())
    }

    /// `docker save <tag> | gzip | ssh <target> 'gunzip | docker load'`, with a time limit that
    /// grows with the image. Every program is killed if the job is cancelled or runs out of time.
    async fn send_image(&self, id: &str, target: &str, tag: &str, gzip: bool) -> Result<(), String> {
        let size = {
            let mut cmd = Command::new(&self.config.docker_bin);
            cmd.args(["image", "inspect", "--format", "{{.Size}}", tag]);
            run(self, None, cmd, None, Duration::from_secs(30), false)
                .await
                .ok()
                .and_then(|r| r.stdout.trim().parse::<u64>().ok())
                .unwrap_or(0)
        };
        let limit = transfer_timeout(size);
        self.server_log(
            id,
            &format!("Sending {tag} ({} MB). This can take a few minutes…", size / 1_000_000),
        );
        let mut save = Command::new(&self.config.docker_bin)
            .args(["save", tag])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .map_err(|e| format!("docker save: {e}"))?;
        let saved: Stdio =
            save.stdout.take().ok_or("docker save gave no output")?.try_into().map_err(|e| format!("{e}"))?;
        let mut gz = None;
        let input: Stdio = if gzip {
            let mut g = Command::new("gzip")
                .arg("-1")
                .stdin(saved)
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .kill_on_drop(true)
                .spawn()
                .map_err(|e| format!("gzip: {e}"))?;
            let o: Stdio =
                g.stdout.take().ok_or("gzip gave no output")?.try_into().map_err(|e| format!("{e}"))?;
            gz = Some(g);
            o
        } else {
            saved
        };
        let ssh =
            Command::new(&self.config.ssh_bin)
                .args(self.ssh_argv(
                    target,
                    &remote_command(&script(DOCKER_LOAD), &[if gzip { "gz" } else { "raw" }]),
                ))
                .stdin(input)
                .kill_on_drop(true)
                .output();
        let out = match tokio::time::timeout(limit, ssh).await {
            Ok(r) => r.map_err(|e| format!("ssh: {e}"))?,
            Err(_) => {
                return Err(format!(
                    "Sending the image took longer than {} min and was stopped.",
                    limit.as_secs() / 60
                ));
            }
        };
        let saved_ok = save.wait().await.map(|s| s.success()).unwrap_or(false);
        if let Some(mut g) = gz {
            let _ = g.wait().await;
        }
        let stderr = String::from_utf8_lossy(&out.stderr).to_string();
        for l in String::from_utf8_lossy(&out.stdout).lines().chain(stderr.lines()) {
            self.server_log(id, l);
        }
        match out.status.code() {
            Some(0) if saved_ok => Ok(()),
            Some(0) => Err("docker save failed on this Mac.".into()),
            Some(255) => Err(ssh_failure(target, &stderr)),
            _ => Err(format!("{} could not load the image.", host_part(target))),
        }
    }

    /// Drop the record of a server without contacting it (the machine is gone or unreachable).
    pub fn server_forget(&self, id: &str) -> RpcResult<()> {
        let mut list = self.servers()?;
        let before = list.len();
        list.retain(|s| s.id != id);
        if list.len() == before {
            return Err(RpcErr::not_found("server"));
        }
        self.save_servers(&list)
    }

    /// Stop the server's service or container and remove it; its data too when `delete_data`.
    pub async fn server_remove(&self, id: &str, delete_data: bool) -> RpcResult<()> {
        let mut list = self.servers()?;
        let server = list.iter().find(|s| s.id == id).cloned().ok_or_else(|| RpcErr::not_found("server"))?;
        if !valid_target(&server.target)
            || !["launchd", "systemd", "docker", "nohup"].contains(&server.method.as_str())
        {
            return Err(RpcErr::invalid("That server's record is damaged."));
        }
        self.remote(
            None,
            &server.target,
            REMOVE,
            &[
                &server.method,
                if delete_data { "yes" } else { "no" },
                if our_image(&server.image) { &server.image } else { "" },
            ],
            None,
            Duration::from_secs(120),
            false,
        )
        .await
        .map_err(RpcErr::refused)?;
        list.retain(|s| s.id != id);
        self.save_servers(&list)
    }
}

/// The target, port, method and network as the daemon accepts them, before anything runs.
fn check_input(target: &str, choice: &Choice) -> RpcResult<()> {
    if !valid_target(target) {
        return Err(RpcErr::invalid(
            "Use a name from your SSH config, a host name or user@host (letters, digits and . _ @ : - only).",
        ));
    }
    if choice.port < 1024 {
        return Err(RpcErr::invalid("Pick a port from 1024 to 65535."));
    }
    if let Some(m) = choice.method.as_deref().filter(|m| !m.is_empty() && !METHODS.contains(m)) {
        return Err(RpcErr::invalid(format!("No method {m:?}: use {}.", METHODS.join(", "))));
    }
    if let Some(n) = choice.network.as_deref().filter(|n| !n.is_empty() && !NETWORKS.contains(n)) {
        return Err(RpcErr::invalid(format!("No network {n:?}: use {}.", NETWORKS.join(", "))));
    }
    Ok(())
}

/// `SHA256:<base64>` of a key blob, as `ssh-keygen -l` prints it.
fn fingerprint(blob: &str) -> Option<String> {
    use base64::Engine;
    use sha2::{Digest, Sha256};
    let raw = base64::engine::general_purpose::STANDARD.decode(blob).ok()?;
    Some(format!("SHA256:{}", base64::engine::general_purpose::STANDARD_NO_PAD.encode(Sha256::digest(raw))))
}

/// Append one line to known_hosts (made 0600, its folder 0700, when new), once.
fn append_known_host(path: &Path, line: &str) -> std::io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
    if let Some(dir) = path.parent().filter(|d| !d.exists()) {
        std::fs::DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
    }
    let have = std::fs::read_to_string(path).unwrap_or_default();
    if have.lines().any(|l| l.trim() == line) {
        return Ok(());
    }
    let mut f = std::fs::OpenOptions::new().append(true).create(true).mode(0o600).open(path)?;
    if !have.is_empty() && !have.ends_with('\n') {
        f.write_all(b"\n")?;
    }
    f.write_all(format!("{line}\n").as_bytes())
}

/// Two minutes, plus a second for every 200 KB (a slow uplink of about 1.6 Mbit/s).
fn transfer_timeout(bytes: u64) -> Duration {
    Duration::from_secs(120 + bytes / 200_000)
}

/// The image a server installed through `target` runs, from the list as it was.
fn list_image(list: &[Server], target: &str) -> String {
    list.iter().find(|s| s.target == target).map(|s| s.image.clone()).unwrap_or_default()
}

/// The repo's short commit, and whether it has uncommitted changes.
async fn git_rev(root: &Path) -> Option<(String, bool)> {
    let git = |args: &[&str]| {
        let mut cmd = Command::new("git");
        cmd.arg("-C").arg(root).args(args).stdin(Stdio::null()).kill_on_drop(true);
        cmd.output()
    };
    let hash = git(&["rev-parse", "--short=10", "HEAD"]).await.ok().filter(|o| o.status.success())?;
    let hash = String::from_utf8_lossy(&hash.stdout).trim().to_string();
    if hash.is_empty() || !hash.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let dirty = git(&["status", "--porcelain", "--untracked-files=no"])
        .await
        .map(|o| !o.stdout.is_empty())
        .unwrap_or(true);
    Some((hash, dirty))
}

/// An image tag Bosun made: `bosund:` and safe characters only.
fn our_image(tag: &str) -> bool {
    tag.strip_prefix("bosund:")
        .is_some_and(|t| !t.is_empty() && t.chars().all(|c| c.is_ascii_alphanumeric() || ".-_".contains(c)))
}

fn step(key: &str, label: &str) -> ServerStep {
    ServerStep { key: key.into(), label: label.into(), state: "waiting".into() }
}

fn linux_triple(arch: &str) -> String {
    format!("{}-unknown-linux-musl", if arch == "arm64" { "aarch64" } else { "x86_64" })
}

async fn rust_target_installed(triple: &str) -> bool {
    let Some(rustup) = crate::localtools::find_program("rustup") else { return false };
    let out = Command::new(rustup)
        .args(["target", "list", "--installed"])
        .stdin(Stdio::null())
        .kill_on_drop(true)
        .output();
    matches!(tokio::time::timeout(Duration::from_secs(10), out).await, Ok(Ok(o)) if String::from_utf8_lossy(&o.stdout).lines().any(|l| l.trim() == triple))
}

/// The Bosun repository this daemon was built from: a folder above it with `crates/bosund`.
fn repo_root() -> Option<PathBuf> {
    let from_exe = std::env::current_exe().ok();
    let from_cwd = std::env::current_dir().ok();
    [from_exe, from_cwd]
        .into_iter()
        .flatten()
        .flat_map(|p| p.ancestors().map(Path::to_path_buf).collect::<Vec<_>>())
        .find(|p| {
            p.join("crates/bosund/Cargo.toml").is_file() && p.join("docker/bosund/Dockerfile").is_file()
        })
}

fn release_bins(root: Option<&Path>) -> Option<(PathBuf, PathBuf)> {
    let root = root.map(Path::to_path_buf).or_else(repo_root)?;
    let dir = root.join("target/release");
    let (d, c) = (dir.join("bosund"), dir.join("bosun"));
    (d.is_file() && c.is_file()).then_some((d, c))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_release_image_is_the_source_images_last_stage() {
        let last = |s: &str| {
            s[s.rfind("\nFROM ").expect("a FROM")..]
                .lines()
                .filter(|l| !l.starts_with("COPY "))
                .collect::<Vec<_>>()
                .join("\n")
        };
        let source = include_str!("../../../docker/bosund/Dockerfile");
        assert_eq!(last(RELEASE_DOCKERFILE), last(source));
        assert!(RELEASE_DOCKERFILE.contains("COPY --chmod=755 bosund bosun /usr/local/bin/"));
    }

    #[test]
    fn targets_are_checked() {
        for ok in ["mini", "me@mini", "mini.tail1234.ts.net", "me@100.64.1.2", "box-1_a", "fe80::1"] {
            assert!(valid_target(ok), "{ok}");
        }
        for bad in [
            "",
            "-oProxyCommand=sh",
            "-p22",
            "a b",
            "me@host;rm",
            "$(id)",
            "`id`",
            "a@b@c",
            "@host",
            "user@",
            "host\n",
            "ho'st",
            "a/b",
        ] {
            assert!(!valid_target(bad), "{bad:?}");
        }
    }

    #[test]
    fn quoting_keeps_values_whole() {
        assert_eq!(quote("plain"), "'plain'");
        assert_eq!(quote("it's"), r"'it'\''s'");
        assert_eq!(quote("$(id) `id` ; rm -rf ~"), "'$(id) `id` ; rm -rf ~'");
        // The shell gives back exactly what went in.
        for v in ["a'b", "$(id)", "x\ny", "\"q\"", "\\"] {
            let out = std::process::Command::new("sh")
                .args(["-c", &format!("printf %s {}", quote(v))])
                .output()
                .unwrap();
            assert_eq!(String::from_utf8_lossy(&out.stdout), v);
        }
        let cmd = remote_command("echo \"$1\"", &["a'b; id"]);
        let out = std::process::Command::new("sh").args(["-c", &cmd]).output().unwrap();
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "a'b; id");
    }

    #[test]
    fn ssh_never_prompts_or_forwards() {
        let a = ssh_args("me@mini", "true");
        let joined = a.join(" ");
        for must in [
            "-T",
            "-x",
            "-a",
            "BatchMode=yes",
            "ConnectTimeout=10",
            "ForwardAgent=no",
            "ClearAllForwardings=yes",
            "PermitLocalCommand=no",
            "RemoteCommand=none",
        ] {
            assert!(a.iter().any(|x| x == must), "{must} in {joined}");
        }
        assert!(
            !a.iter().any(|x| x == "-A" || x.starts_with("-L") || x.starts_with("-R") || x.starts_with("-D"))
        );
        // The target comes after `--`, so it can never be an option.
        let dd = a.iter().position(|x| x == "--").unwrap();
        assert_eq!(a[dd + 1], "me@mini");
        assert_eq!(a[dd + 2], "true");
        assert_eq!(a.len(), dd + 3);
    }

    #[test]
    fn ssh_failures_say_what_to_do() {
        assert!(
            ssh_failure("me@mini", "me@mini: Permission denied (publickey,password).")
                .contains("ssh-copy-id me@mini")
        );
        assert!(
            ssh_failure("mini", "Host key verification failed.").contains("does not know mini's host key")
        );
        assert!(
            ssh_failure(
                "mini",
                "@@@ WARNING: REMOTE HOST IDENTIFICATION HAS CHANGED! @@@\nHost key verification failed."
            )
            .contains("CHANGED")
        );
        assert_eq!(
            fingerprint("AAAAC3NzaC1lZDI1NTE5AAAAIOMqqnkVzrm0SdG6UOoqKLsabgH5C9okWi0dh2l9GKJl").as_deref(),
            Some("SHA256:+DiY3wvvV6TuJJhbpZisF/zLDA0zPMSvHdkr4UvCOqU")
        );
        assert!(
            ssh_failure("mini", "ssh: Could not resolve hostname mini: nodename nor servname")
                .contains("No machine called mini")
        );
        assert!(
            ssh_failure("mini", "ssh: connect to host mini port 22: Connection refused")
                .contains("Remote Login")
        );
    }

    #[test]
    fn links_never_reach_a_log() {
        assert_eq!(scrub("bosun://pair/mini:7717?code=abc"), "[a pairing link, not shown]");
        assert_eq!(scrub("Copied a file"), "Copied a file");
    }

    #[test]
    fn ssh_config_aliases_without_wildcards() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("conf.d")).unwrap();
        std::fs::write(
            dir.path().join("config"),
            "Host *\n  ServerAliveInterval 30\nHost mini studio\n  HostName 10.0.0.2\nhost !bad *.corp box?\nInclude conf.d/*.conf\nHost -oProxyCommand=x\nHost=eq\n",
        )
        .unwrap();
        std::fs::write(dir.path().join("conf.d/a.conf"), "Host nas\nHost mini\n").unwrap();
        std::fs::write(dir.path().join("conf.d/skip.txt"), "Host nope\n").unwrap();
        assert_eq!(ssh_config_hosts(&dir.path().join("config")), ["mini", "studio", "nas"]);
        assert!(ssh_config_hosts(&dir.path().join("missing")).is_empty());
    }

    #[test]
    fn tailscale_peers_are_computers() {
        let json = r#"{"Peer":{
            "a":{"HostName":"nas","DNSName":"nas.tail.ts.net.","OS":"linux","Online":false,"TailscaleIPs":["100.64.0.5"],"LastSeen":"2026-12-10T08:00:00Z"},
            "b":{"HostName":"phone","DNSName":"phone.tail.ts.net.","OS":"iOS","Online":true,"TailscaleIPs":["100.64.0.6"]},
            "c":{"HostName":"Mini","DNSName":"mini.tail.ts.net.","OS":"macOS","Online":true,"TailscaleIPs":["100.64.0.7"],"LastSeen":"0001-01-01T00:00:00Z"}}}"#;
        let peers = tailscale_peers(json);
        assert_eq!(
            peers.iter().map(|p| (p.name.as_str(), p.target(), p.online)).collect::<Vec<_>>(),
            [("Mini", "mini.tail.ts.net".to_string(), true), ("nas", "nas.tail.ts.net".to_string(), false)]
        );
        assert_eq!(peers[1].last_seen, Some(1_796_889_600_000));
        assert_eq!(peers[0].last_seen, None);
    }

    fn peer(name: &str, dns: &str, ip: &str, os: &str, online: bool) -> Peer {
        Peer {
            name: name.into(),
            dns: dns.into(),
            ips: vec![ip.into()],
            os: os.into(),
            online,
            last_seen: if online { None } else { Some(1000) },
        }
    }

    fn resolved(user: &str, host: &str) -> Resolved {
        Resolved { user: user.into(), hostname: host.into(), port: 22 }
    }

    #[test]
    fn ssh_g_output_is_read() {
        let r = Resolved::parse(
            "m1",
            "host m1\nuser m1pro\nhostname m1-pro\nport 2222\nidentityfile ~/.ssh/id_ed25519\n",
        );
        assert_eq!(r, Resolved { user: "m1pro".into(), hostname: "m1-pro".into(), port: 2222 });
        // Nothing said: the target's host part, port 22, no user.
        assert_eq!(
            Resolved::parse("me@box", ""),
            Resolved { user: "".into(), hostname: "box".into(), port: 22 }
        );
    }

    #[test]
    fn an_alias_that_reaches_a_peer_is_one_row_with_the_alias_as_target() {
        // The owner's case: `Host m1` (HostName m1-pro, User m1pro) and the peer m1-pro.
        let peers = vec![
            (
                peer("m1-pro", "m1-pro.tail1234.ts.net", "100.64.0.9", "macOS", true),
                resolved("me", "m1-pro.tail1234.ts.net"),
            ),
            (
                peer("nas", "nas.tail1234.ts.net", "100.64.0.5", "linux", false),
                resolved("me", "nas.tail1234.ts.net"),
            ),
            (
                peer("pi", "pi.tail1234.ts.net", "100.64.0.6", "linux", true),
                resolved("me", "pi.tail1234.ts.net"),
            ),
            (peer("box", "", "100.64.0.8", "linux", true), resolved("root", "100.64.0.8")),
        ];
        let aliases = vec![
            ("m1".to_string(), resolved("m1pro", "M1-PRO")),
            // By MagicDNS name and by Tailscale address.
            ("storage".to_string(), resolved("admin", "nas.tail1234.ts.net.")),
            ("raspi".to_string(), resolved("pi", "100.64.0.6")),
            ("work".to_string(), resolved("me", "work.example.com")),
        ];
        let rows = merge_targets(&aliases, &peers);
        let view: Vec<(&str, &str, &str, &str, Option<bool>)> = rows
            .iter()
            .map(|m| (m.target.as_str(), m.alias.as_str(), m.user.as_str(), m.tailscale.as_str(), m.online))
            .collect();
        assert_eq!(
            view,
            [
                // Online first, by name; then SSH-only; then offline.
                ("100.64.0.8", "", "root", "", Some(true)),
                ("m1", "m1", "m1pro", "m1-pro.tail1234.ts.net", Some(true)),
                ("raspi", "raspi", "pi", "pi.tail1234.ts.net", Some(true)),
                ("work", "work", "me", "", None),
                ("storage", "storage", "admin", "nas.tail1234.ts.net", Some(false)),
            ]
        );
        let m1 = &rows[1];
        assert_eq!(
            (m1.hostname.as_str(), m1.os.as_str(), m1.ts_name.as_str()),
            ("M1-PRO", "macOS", "m1-pro")
        );
        assert_eq!(rows[4].last_seen, Some(1000));
        assert_eq!(rows[0].ts_name, "box");
    }

    #[test]
    fn a_refused_target_offers_the_aliases_that_reach_the_same_machine() {
        let peers = vec![(
            peer("m1-pro", "m1-pro.tail1234.ts.net", "100.64.0.9", "macOS", true),
            resolved("me", "x"),
        )];
        let aliases = vec![
            ("m1".to_string(), resolved("m1pro", "m1-pro")),
            ("m1-lan".to_string(), resolved("m1pro", "192.168.1.20")),
            ("other".to_string(), resolved("me", "other")),
        ];
        let rows = merge_targets(&aliases, &peers);
        let names = |v: Vec<ServerMachine>| v.into_iter().map(|m| m.alias).collect::<Vec<_>>();
        // The peer's MagicDNS name, typed or picked before: the alias m1 reaches it.
        assert_eq!(names(alternatives("m1-pro.tail1234.ts.net", "m1-pro.tail1234.ts.net", &rows)), ["m1"]);
        assert_eq!(names(alternatives("me@100.64.0.9", "100.64.0.9", &rows)), ["m1"]);
        // A LAN alias is matched by its host name.
        assert_eq!(names(alternatives("192.168.1.20", "192.168.1.20", &rows)), ["m1-lan"]);
        // The alias that failed is not offered again; nothing else reaches it.
        assert!(alternatives("m1", "m1-pro", &rows).is_empty());
        assert!(alternatives("nowhere", "nowhere", &rows).is_empty());
    }

    #[test]
    fn a_service_gets_the_login_shells_path_only_when_it_is_plain() {
        assert_eq!(
            service_path(
                "/opt/homebrew/bin:/Users/me/.nvm/versions/node/v22/bin:relative:/bad dir:/a/../b:/usr/bin",
                "Darwin"
            ),
            "/opt/homebrew/bin:/Users/me/.nvm/versions/node/v22/bin:/usr/bin:/usr/local/bin:/bin:/usr/sbin:/sbin"
        );
        assert_eq!(service_path("", "Linux"), "/usr/local/bin:/usr/bin:/bin");
        assert_eq!(service_path("/x<y>:/ok", "Linux"), "/ok:/usr/local/bin:/usr/bin:/bin");
    }

    fn facts(lines: &str) -> Facts {
        Facts::parse(lines)
    }

    fn local() -> Local {
        Local {
            arch: "arm64".into(),
            docker: true,
            zigbuild: false,
            test_net: false,
            have_bins: true,
            release: false,
        }
    }

    fn at(port: u16) -> Choice {
        Choice::port(port)
    }

    fn with(method: &str, network: &str) -> Choice {
        Choice { method: Some(method.into()), network: Some(network.into()), port: 7717, linger: false }
    }

    fn ids(c: &ServerCheck) -> Vec<(&str, bool, bool)> {
        c.methods.iter().map(|m| (m.id.as_str(), m.available, m.recommended)).collect()
    }

    const TS: &str = r#"tailscale={"BackendState":"Running","Self":{"DNSName":"mini.tail.ts.net.","TailscaleIPs":["100.64.0.7","fd7a:115c:a1e0::7"]}}"#;

    #[test]
    fn a_mac_offers_a_background_service_first_then_run_until_restart() {
        let f = facts(&format!(
            "os=Darwin\narch=arm64\nuser=me\ndocker=missing\ndisk_kb=99999999\n{TS}\nlan=192.168.1.5\nagent_claude=/opt/homebrew/bin/claude|2.1.3 (Claude Code)|yes\nagent_codex=/opt/homebrew/bin/codex|codex-cli 0.50.0|no"
        ));
        let c = plan("me@mini", &f, &local(), &at(7717));
        assert_eq!(ids(&c), [("launchd", true, true), ("nohup", true, false)]);
        assert_eq!(c.methods[0].label, "Background service");
        assert!(c.methods[0].detail.contains("starts when me logs in"));
        assert_eq!((c.method.as_str(), c.network.as_str()), ("launchd", "tailscale"));
        assert_eq!((c.address.as_str(), c.listen_ip.as_str()), ("mini.tail.ts.net", "100.64.0.7"));
        assert!(c.blockers.is_empty(), "{c:?}");
        assert!(c.warnings[0].contains("logs in"));
        assert!(c.files.iter().any(|f| f.contains("LaunchAgents/org.bosun.server.plist")));
        // Both networks are there; Tailscale is recommended.
        let nets: Vec<(&str, bool, bool)> =
            c.networks.iter().map(|n| (n.id.as_str(), n.available, n.recommended)).collect();
        assert_eq!(nets, [("tailscale", true, true), ("lan", true, false), ("all", true, false)]);
        // The agents found with the login shell's PATH.
        let agents: Vec<(&str, &str, Option<bool>)> =
            c.agents.iter().map(|a| (a.harness.as_str(), a.version.as_str(), a.signed_in)).collect();
        assert_eq!(agents, [("claude", "2.1.3", Some(true)), ("codex", "0.50.0", None)]);

        // Run until restart on the local network: its own steps and warnings.
        let c = plan("me@mini", &f, &local(), &with("nohup", "lan"));
        assert_eq!((c.address.as_str(), c.listen_ip.as_str()), ("192.168.1.5", "192.168.1.5"));
        assert!(c.steps.iter().any(|s| s.contains("nohup")), "{c:?}");
        assert!(c.warnings.iter().any(|w| w.contains("Nothing starts it again")));
        assert!(c.warnings.iter().any(|w| w.contains("local network only")));

        // Another chip: neither way is possible, and each says why.
        let f = facts(&format!("os=Darwin\narch=x86_64\nuser=me\n{TS}"));
        let c = plan("mini", &f, &local(), &at(7717));
        assert_eq!(ids(&c), [("launchd", false, false), ("nohup", false, false)]);
        assert!(c.methods[0].reason.contains("different chip"));
        assert!(c.blockers[0].contains("different chip"));
        // A Linux way is not a way on a Mac.
        let c = plan(
            "mini",
            &facts(&format!("os=Darwin\narch=arm64\nuser=me\n{TS}")),
            &local(),
            &with("docker", ""),
        );
        assert!(c.blockers[0].contains("cannot run Bosun as a Docker container"), "{c:?}");
    }

    #[test]
    fn linux_offers_service_docker_and_run_until_restart_each_with_its_reason() {
        let zig = Local { zigbuild: true, ..local() };
        let f = facts(
            "os=Linux\narch=x86_64\nuser=pi\ndocker=ok\nsystemd=yes\ndisk_kb=99999999\nlan=10.0.0.9\nlinger=allowed",
        );
        let c = plan("pi@nas", &f, &zig, &at(7800));
        assert_eq!(ids(&c), [("systemd", true, true), ("docker", true, false), ("nohup", true, false)]);
        assert_eq!((c.network.as_str(), c.listen_ip.as_str()), ("lan", "10.0.0.9"));
        assert!(c.networks[0].reason.contains("Tailscale is not on nas"));
        let opt = &c.methods[0].options[0];
        assert_eq!((opt.id.as_str(), opt.state.as_str()), ("keep_running_without_login", "allowed"));
        assert!(c.warnings.iter().any(|w| w.contains("only while pi is logged in")), "{c:?}");
        // Lingering asked for and allowed: a step, no warning.
        let c = plan("pi@nas", &f, &zig, &Choice { linger: true, ..with("systemd", "lan") });
        assert!(c.steps.iter().any(|s| s.contains("enable-linger")), "{c:?}");
        assert!(c.blockers.is_empty(), "{c:?}");

        // Without cargo-zigbuild here: only Docker, recommended.
        let c = plan("pi@nas", &f, &local(), &at(7800));
        assert_eq!(ids(&c), [("docker", true, true), ("systemd", false, false), ("nohup", false, false)]);
        assert!(c.methods[1].reason.contains("cargo-zigbuild"));
        assert_eq!(c.method, "docker");
        let no_local = Local { docker: false, ..local() };
        let c = plan("pi@nas", &f, &no_local, &with("docker", ""));
        assert!(c.blockers[0].contains("Docker is not running on this Mac"), "{c:?}");

        // No Docker there, no Linux build here: nothing is possible, each says what to do.
        let f = facts("os=Linux\narch=x86_64\nuser=pi\ndocker=missing\nsystemd=yes\nlan=10.0.0.9");
        let c = plan("pi@nas", &f, &local(), &at(7717));
        assert!(c.methods.iter().all(|m| !m.available));
        let docker = c.methods.iter().find(|m| m.id == "docker").unwrap();
        assert!(
            docker.reason.starts_with("Docker is not installed on nas")
                && docker.reason.contains("get.docker.com")
        );
        let f = facts("os=Linux\narch=x86_64\nuser=pi\ndocker=denied\nlan=10.0.0.9");
        let c = plan("pi@nas", &f, &local(), &with("docker", ""));
        assert!(c.blockers[0].contains("usermod -aG docker pi"));
    }

    #[test]
    fn lingering_that_needs_sudo_gives_the_one_command() {
        let zig = Local { zigbuild: true, ..local() };
        let f = facts("os=Linux\narch=x86_64\nuser=pi\nsystemd=yes\nlan=10.0.0.9\nlinger=sudo");
        let c = plan("pi@nas", &f, &zig, &at(7717));
        let opt = &c.methods[0].options[0];
        assert_eq!((opt.state.as_str(), opt.command.as_str()), ("sudo", "sudo loginctl enable-linger pi"));
        let c = plan("pi@nas", &f, &zig, &Choice { linger: true, ..with("systemd", "") });
        assert!(c.blockers[0].contains("`sudo loginctl enable-linger pi`"), "{c:?}");
        // Already on: nothing to do, no warning.
        let f = facts("os=Linux\narch=x86_64\nuser=pi\nsystemd=yes\nlan=10.0.0.9\nlinger=on");
        let c = plan("pi@nas", &f, &zig, &Choice { linger: true, ..with("systemd", "") });
        assert!(c.blockers.is_empty() && !c.steps.iter().any(|s| s.contains("linger")), "{c:?}");
        assert!(!c.warnings.iter().any(|w| w.contains("logged in")));
    }

    #[test]
    fn a_mac_agent_is_never_called_signed_out_from_ssh() {
        let f = facts(
            "os=Darwin\narch=arm64\nuser=me\nagent_claude=/u/claude|2.1.3 (Claude Code)|no\nagent_codex=/u/codex|0.50.0|yes",
        );
        let c = plan("mac", &f, &local(), &at(7717));
        assert_eq!(c.agents.iter().map(|a| a.signed_in).collect::<Vec<_>>(), [None, Some(true)]);
        let f = facts("os=Linux\narch=arm64\nuser=me\nagent_claude=/u/claude|2.1.3|no");
        let c = plan("box", &f, &local(), &at(7717));
        assert_eq!(c.agents[0].signed_in, Some(false));
    }

    #[test]
    fn a_user_name_goes_into_a_command_only_when_it_is_plain() {
        let zig = Local { zigbuild: true, ..local() };
        let f = facts("os=Linux\narch=x86_64\nuser=Pi;rm -rf ~\nsystemd=yes\nlan=10.0.0.9\nlinger=sudo");
        let c = plan("nas", &f, &zig, &at(7717));
        assert_eq!(c.methods[0].options[0].command, "sudo loginctl enable-linger your user");
        assert_eq!(command_user("_svc.bot-1"), "_svc.bot-1");
        assert_eq!(command_user("Admin"), "your user");
        // Run until restart on Linux without lingering may stop at logout.
        let f = facts("os=Linux\narch=x86_64\nuser=pi\nlan=10.0.0.9\nlinger=allowed");
        let c = plan("pi@nas", &f, &zig, &with("nohup", ""));
        assert!(c.warnings.iter().any(|w| w.contains("logs out")), "{c:?}");
        let f = facts("os=Linux\narch=x86_64\nuser=pi\nlan=10.0.0.9\nlinger=on");
        let c = plan("pi@nas", &f, &zig, &with("nohup", ""));
        assert!(!c.warnings.iter().any(|w| w.contains("logs out")), "{c:?}");
    }

    #[test]
    fn no_private_address_needs_the_owner_to_pick_every_network() {
        let f = facts("os=Linux\narch=x86_64\nuser=pi\ndocker=ok\nlan=203.0.113.4");
        let c = plan("vps", &f, &local(), &at(7717));
        assert_eq!(c.network, "");
        assert!(c.blockers[0].contains("public networks"), "{c:?}");
        let c = plan("vps", &f, &local(), &with("docker", "all"));
        assert_eq!((c.method.as_str(), c.listen_ip.as_str(), c.address.as_str()), ("docker", "all", "vps"));
        assert!(c.warnings[0].contains("every network"));
        // A network that is not there is a blocker with its reason.
        let c = plan("vps", &f, &local(), &with("docker", "tailscale"));
        assert!(c.blockers[0].contains("Tailscale is not on vps"), "{c:?}");
    }

    #[test]
    fn a_busy_port_or_a_stopped_service_is_seen() {
        let f = facts(&format!("os=Darwin\narch=arm64\nuser=me\nport_busy=yes\n{TS}"));
        assert!(plan("mini", &f, &local(), &at(7717)).blockers[0].contains("Port 7717 is already in use"));
        // Installed but its service is stopped: install again, not "pair".
        let f = facts(&format!(
            "os=Darwin\narch=arm64\nuser=me\ninstalled_method=launchd\ninstalled_port=7717\ninstalled_version={VERSION}\n{TS}"
        ));
        let c = plan("mini", &f, &local(), &at(7717));
        assert_eq!((c.method.as_str(), c.running.as_str()), ("launchd", ""));
        // Its own port is busy because it runs there: fine.
        let f = facts(&format!(
            "os=Darwin\narch=arm64\nuser=me\nservice=running\nport_busy=yes\ninstalled_method=launchd\ninstalled_port=7717\ninstalled_version=0.0.1\n{TS}"
        ));
        let c = plan("mini", &f, &local(), &with("launchd", ""));
        assert!(c.blockers.is_empty(), "{c:?}");
        // A Docker server on a Tailscale address is warned about reboots.
        let f = facts(&format!("os=Linux\narch=x86_64\nuser=pi\ndocker=ok\n{TS}"));
        assert!(
            plan("nas", &f, &local(), &at(7717)).warnings.iter().any(|w| w.contains("docker start bosund"))
        );
        // An unknown chip is a problem with the machine.
        let f = facts(&format!("os=Linux\narch=riscv64\nuser=pi\ndocker=ok\n{TS}"));
        assert!(plan("nas", &f, &local(), &at(7717)).problems[0].contains("riscv64"));
    }

    #[test]
    fn an_install_already_there_is_paired_or_reinstalled() {
        let f = facts(&format!(
            "os=Darwin\narch=arm64\nuser=me\nrunning=yes\nservice=running\ninstalled_method=launchd\ninstalled_port=7801\ninstalled_version={VERSION}\n{TS}"
        ));
        let c = plan("mini", &f, &local(), &at(7717));
        assert_eq!(ids(&c), [("pair", true, true), ("launchd", true, false), ("nohup", true, false)]);
        assert_eq!((c.method.as_str(), c.running.as_str(), c.port), ("pair", "ours", 7801));
        assert!(c.methods[0].detail.contains("a launchd agent, port 7801"), "{c:?}");
        // Reinstalling another way stops the one there first.
        let c = plan("mini", &f, &local(), &with("nohup", ""));
        assert!(c.steps[2].starts_with("Stop the launchd install"), "{c:?}");
        assert!(c.warnings.iter().any(|w| w.contains("stopped and replaced")));
        // One Bosun did not install: a problem, with what to do.
        let f = facts(&format!("os=Darwin\narch=arm64\nuser=me\nrunning=yes\n{TS}"));
        let c = plan("mini", &f, &local(), &at(7717));
        assert_eq!(c.running, "other");
        assert!(c.problems[0].contains("bosun pair mini.tail.ts.net"));
        // Run until restart, still running: paired too.
        let f = facts(&format!(
            "os=Linux\narch=x86_64\nuser=pi\nnohup=running\ninstalled_method=nohup\ninstalled_port=7717\ninstalled_version={VERSION}\n{TS}"
        ));
        assert_eq!(plan("nas", &f, &local(), &at(7717)).method, "pair");
    }
}
