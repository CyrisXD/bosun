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
//! Three ways in, picked from what the check finds:
//! - **macOS, same chip as this Mac**: copy this Mac's release `bosund` and `bosun` to
//!   `~/.bosun-server/bin` and start them with a per-user launchd agent.
//! - **Linux with Docker**: build the image for its chip here, stream it over (`docker save | gzip
//!   | ssh … docker load`) and run it with `--restart unless-stopped`, published on one address.
//! - **Linux without Docker**: only when `cargo zigbuild` can cross-build here: a static binary and a
//!   `systemd --user` service. Otherwise the check says to install Docker there.
//!
//! The daemon listens on loopback; other devices reach it on the one address picked (Tailscale,
//! else the private network), through `host.listen` or Docker's `-p <ip>:<port>:7717`. Every
//! interface only when the owner says so. The pairing link `bosun pair` prints there is a secret:
//! it is kept in memory for the app to take once and never written to a log.

use std::collections::HashMap;
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use bosun_proto::{Server, ServerCheck, ServerJob, ServerStep, ServerTargets, TailscalePeer};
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
    ssh_args_with(target, remote, &[])
}

/// `ssh_args` with more `-o` options (a test's known_hosts file).
fn ssh_args_with(target: &str, remote: &str, extra: &[String]) -> Vec<String> {
    let mut args: Vec<String> = ["-T", "-x", "-a"].map(String::from).to_vec();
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

/// Linux and macOS machines on the tailnet, from `tailscale status --json`.
pub fn tailscale_peers(json: &str) -> Vec<TailscalePeer> {
    let v: Value = serde_json::from_str(json).unwrap_or_default();
    let mut peers: Vec<TailscalePeer> = v["Peer"]
        .as_object()
        .into_iter()
        .flat_map(|m| m.values())
        .filter(|p| matches!(p["OS"].as_str(), Some("linux" | "macOS")))
        .filter_map(|p| {
            let dns = p["DNSName"].as_str().unwrap_or("").trim_end_matches('.').to_string();
            let ip = p["TailscaleIPs"].as_array()?.first()?.as_str()?.to_string();
            let host = if dns.is_empty() { ip } else { dns };
            valid_target(&host).then(|| TailscalePeer {
                name: p["HostName"].as_str().unwrap_or(&host).to_string(),
                host,
                os: p["OS"].as_str().unwrap_or("").to_string(),
                online: p["Online"].as_bool().unwrap_or(false),
            })
        })
        .collect();
    peers.sort_by(|a, b| b.online.cmp(&a.online).then(a.name.to_lowercase().cmp(&b.name.to_lowercase())));
    peers
}

/// 100.64.0.0/10 or fd7a:115c:a1e0::/48.
fn tailscale_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => v4.octets()[0] == 100 && (v4.octets()[1] & 0xc0) == 64,
        IpAddr::V6(v6) => v6.segments()[..3] == [0xfd7a, 0x115c, 0xa1e0],
    }
}

// ---- remote scripts: fixed text, values only as "$1", "$2"… ----

/// Common to every script: macOS ssh sessions have a short `PATH`.
const PREFIX: &str = r#"umask 077
[ "$(uname -s)" = Darwin ] && PATH="$PATH:/opt/homebrew/bin:/usr/local/bin:/Applications/Tailscale.app/Contents/MacOS"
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

/// `$1` port, `$2` bind address, `$3` version.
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
<key>PATH</key><string>$HOME/.local/bin:/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin</string>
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
if launchctl bootout "gui/$uid/org.bosun.server" >/dev/null 2>&1 || launchctl bootout "user/$uid/org.bosun.server" >/dev/null 2>&1; then sleep 1; fi
if launchctl bootstrap "gui/$uid" "$P" 2>/dev/null; then
  echo "Started in $(id -un)'s login session."
else
  launchctl bootstrap "user/$uid" "$P"
  echo "Started in the background. It starts again each time $(id -un) logs in."
fi
printf 'method=launchd\nport=%s\nversion=%s\n' "$1" "$3" > "$B/install"
"#;

/// `$1` port, `$2` bind address, `$3` version.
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
Environment=PATH=$HOME/.local/bin:/usr/local/bin:/usr/bin:/bin
Restart=always
RestartSec=3

[Install]
WantedBy=default.target
EOF
systemctl --user daemon-reload
systemctl --user enable bosund >/dev/null 2>&1
systemctl --user restart bosund
printf 'method=systemd\nport=%s\nversion=%s\n' "$1" "$3" > "$B/install"
if [ "$(loginctl show-user "$(id -un)" -p Linger --value 2>/dev/null)" != yes ]; then echo linger=no; fi
echo "Started with systemd --user."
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

/// `$1` tag, `$2` `-p` spec, `$3` host name, `$4` version, `$5` port.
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
printf 'method=docker\nport=%s\nversion=%s\n' "$5" "$4" > "$B/install"
echo "Started the bosund container."
"#;

/// `$1` "docker" or "bin". Prints `bosun status` once the daemon answers.
const WAIT: &str = r#"# bosun:wait
i=0
while [ $i -lt 30 ]; do
  if [ "$1" = docker ]; then
    docker exec bosund bosun status 2>/dev/null && exit 0
  else
    "$B/bin/bosun" --home "$B/data" status 2>/dev/null && exit 0
  fi
  i=$((i + 1))
  sleep 1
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

/// `$1` method, `$2` "yes" to delete its data too, `$3` the image Bosun sent (Docker).
const REMOVE: &str = r#"# bosun:remove
case "$1" in
  launchd)
    uid=$(id -u)
    P="$HOME/Library/LaunchAgents/org.bosun.server.plist"
    if [ -f "$P" ] && ! grep -q 'bosun:server' "$P"; then echo "$P was not written by Bosun; left alone." >&2; exit 3; fi
    launchctl bootout "gui/$uid/org.bosun.server" >/dev/null 2>&1 || launchctl bootout "user/$uid/org.bosun.server" >/dev/null 2>&1 || true
    rm -f "$P"
    ;;
  systemd)
    U="$HOME/.config/systemd/user/bosund.service"
    if [ -f "$U" ] && ! grep -q 'bosun:server' "$U"; then echo "$U was not written by Bosun; left alone." >&2; exit 3; fi
    systemctl --user disable --now bosund >/dev/null 2>&1 || true
    rm -f "$U"
    systemctl --user daemon-reload >/dev/null 2>&1 || true
    ;;
  docker)
    if [ "$(docker inspect -f '{{index .Config.Labels "org.bosun.server"}}' bosund 2>/dev/null)" = 1 ]; then docker rm -f bosund >/dev/null; fi
    if [ -n "$3" ]; then docker rmi "$3" >/dev/null 2>&1 || true; fi
    if [ "$2" = yes ] && [ "$(docker volume inspect -f '{{index .Labels "org.bosun.server"}}' bosund-data 2>/dev/null)" = 1 ]; then
      docker volume rm bosund-data >/dev/null 2>&1 || true
    fi
    ;;
esac
rm -rf "$B/bin" "$B/logs" "$B/install"
if [ "$2" = yes ]; then rm -rf "$B"; fi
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
}

/// Decide how to install, from what the remote check printed.
pub fn plan(target: &str, facts: &Facts, local: &Local, port: u16, bind_all: bool) -> ServerCheck {
    let host = host_part(target);
    let os = facts.get("os").to_string();
    let arch = norm_arch(facts.get("arch"));
    let user = facts.get("user").to_string();
    let mut blockers = vec![];
    let mut warnings = vec![];

    // Where it will be reached: Tailscale first, else its private network address.
    let ts: Value = serde_json::from_str(facts.get("tailscale")).unwrap_or_default();
    let ts_running = ts["BackendState"] == "Running";
    let ts_ips: Vec<IpAddr> = ts["Self"]["TailscaleIPs"]
        .as_array()
        .map(|a| a.iter().filter_map(|i| i.as_str()?.parse().ok()).collect())
        .unwrap_or_default();
    let ts_ip = ts_ips
        .iter()
        .filter(|ip| tailscale_ip(**ip) || (local.test_net && ip.is_loopback()))
        .find(|ip| ip.is_ipv4())
        .or_else(|| ts_ips.iter().find(|ip| tailscale_ip(**ip) || (local.test_net && ip.is_loopback())))
        .copied()
        .filter(|_| ts_running);
    let ts_name = ts["Self"]["DNSName"].as_str().unwrap_or("").trim_end_matches('.').to_string();
    let lan: Option<IpAddr> =
        facts.get("lan").parse().ok().filter(|ip| matches!(ip, IpAddr::V4(v4) if v4.is_private()));
    let (address, mut listen_ip) = match (ts_ip, lan) {
        (Some(ip), _) => (
            if ts_name.is_empty() || !valid_address(&ts_name) { ip.to_string() } else { ts_name.clone() },
            ip.to_string(),
        ),
        (None, Some(ip)) => (ip.to_string(), ip.to_string()),
        (None, None) => (host.to_string(), String::new()),
    };
    if bind_all {
        listen_ip = "all".into();
        warnings.push(format!(
            "Bosun will listen on every network of {host}, public ones too. Anyone who can reach port {port} there can try to connect (they still need a pairing code)."
        ));
    } else if listen_ip.is_empty() {
        blockers.push(format!(
            "{host} has no Tailscale or private network address, and Bosun does not listen on public networks by itself. Turn Tailscale on there (recommended), or choose to listen on every network."
        ));
    } else if ts_ip.is_none() {
        warnings.push(format!(
            "{host} is not on Tailscale, so it is reached at {address} on your local network only. The phone app needs Tailscale."
        ));
    }

    // Something there already?
    let installed_version = Some(facts.get("installed_version").to_string()).filter(|v| !v.is_empty());
    let installed_method = facts.get("installed_method");
    let container = facts.get("container");
    let ours_running = match installed_method {
        "docker" => container == "1 true",
        // The service itself, not any bosund process: a stopped agent is not "running".
        "launchd" | "systemd" => facts.get("service") == "running",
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
    // The port is taken, and not by the server Bosun is about to replace on that port.
    if facts.get("port_busy") == "yes" && !(ours_running && installed_method_port(facts) == Some(port)) {
        blockers.push(format!(
            "Port {port} is already in use on {host}. Pick another port under Port and network, then check again."
        ));
    }

    if !["arm64", "amd64"].contains(&arch.as_str()) && !os.is_empty() {
        blockers.push(format!(
            "{host} has a {arch} chip; Bosun installs on Arm (arm64) and Intel/AMD (amd64) only."
        ));
    }
    let mut plan = match os.as_str() {
        "Darwin" => "macos",
        "Linux" if facts.get("docker") == "ok" => "docker",
        "Linux" => "systemd",
        _ => "none",
    };
    if ours_running
        && installed_version.as_deref() == Some(VERSION)
        && installed_method_port(facts) == Some(port)
    {
        plan = "pair";
    } else if running == "other" {
        blockers.push(format!(
            "A Bosun daemon that Bosun did not install already runs on {host}. On {host} run `bosun pair {address}`, copy the link, then use Add copied host."
        ));
    }
    match plan {
        "macos" => {
            if arch != local.arch {
                blockers.push(format!(
                    "{host} has a different chip ({arch}) from this Mac ({}). Build bosund on {host} itself, or add it from a Mac with the same chip.",
                    local.arch
                ));
            }
            if disk_mb > 0 && disk_mb < 300 {
                blockers.push(format!("{host} has {disk_mb} MB free; Bosun needs about 300 MB."));
            }
        }
        "docker" => {
            if !local.docker {
                blockers.push(format!(
                    "Docker is not running on this Mac, and the image for {host} is built here. Start Docker Desktop or OrbStack, then try again."
                ));
            }
            if disk_mb > 0 && disk_mb < 3000 {
                blockers.push(format!("{host} has {disk_mb} MB free; the Bosun image needs about 3 GB."));
            }
        }
        "systemd" => {
            if facts.get("docker") == "denied" {
                blockers.push(format!(
                    "Docker is on {host}, but {user} cannot use it without sudo. On {host} run `sudo usermod -aG docker {user}`, log out and in again, then try again."
                ));
            } else if !local.zigbuild {
                blockers.push(format!(
                    "Install Docker on {host}, then try again. On {host} run: `curl -fsSL https://get.docker.com | sh && sudo usermod -aG docker {user}`"
                ));
            } else if facts.get("systemd") != "yes" {
                blockers.push(format!("{host} has no systemd. Install Docker there, then try again."));
            }
        }
        "pair" => {}
        _ => blockers.push(format!(
            "{host} runs {}; Bosun installs on macOS and Linux only.",
            if os.is_empty() { "an unknown system" } else { &os }
        )),
    }
    if running == "ours" && plan != "pair" {
        warnings.push(format!(
            "Bosun {} is installed on {host}; it will be replaced with {VERSION}. Its chats and settings stay.",
            installed_version.clone().unwrap_or_else(|| "(unknown version)".into())
        ));
    }

    let listen_words = if listen_ip == "all" { "every network".to_string() } else { address.clone() };
    if blockers.is_empty() {
        match plan {
            "macos" => warnings.push(format!(
                "After {host} restarts, Bosun starts again once the user {} logs in (a launchd agent runs in a login session).",
                if user.is_empty() { "its user" } else { &user }
            )),
            "docker" if ts_ip.is_some() && listen_ip != "all" => warnings.push(format!(
                "Docker publishes the port on {host}'s Tailscale address. If Docker starts before Tailscale after a reboot, the container cannot start: run `docker start bosund` there, or add a server again."
            )),
            _ => {}
        }
    }
    let steps: Vec<String> = match plan {
        "macos" => vec![
            if local.have_bins {
                "Build bosund on this Mac (release; seconds when it is up to date)"
            } else {
                "Build bosund on this Mac (release, a few minutes the first time)"
            }
            .into(),
            "Copy bosund and bosun to ~/.bosun-server/bin".into(),
            "Start it with launchd: it starts at login and restarts if it stops".into(),
            format!("Listen for this app on {listen_words}, port {port}"),
            "Pair this app with it".into(),
        ],
        "docker" => vec![
            format!("Build the bosund image for linux/{arch} on this Mac (reused when it is there)"),
            format!("Send the image to {host} over SSH"),
            format!("Run it in Docker (restarts with Docker), published on {listen_words}, port {port}"),
            "Pair this app with it".into(),
        ],
        "systemd" => vec![
            format!("Build a static bosund for Linux ({arch}) on this Mac"),
            "Copy bosund and bosun to ~/.bosun-server/bin".into(),
            "Start it with systemd --user".into(),
            format!("Listen for this app on {listen_words}, port {port}"),
            "Pair this app with it".into(),
        ],
        "pair" => vec!["It is already installed and running: pair this app with it".into()],
        _ => vec![],
    };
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
        tailscale: ts_ip.map(|ip| if ts_name.is_empty() { ip.to_string() } else { ts_name.clone() }),
        address,
        listen_ip,
        port,
        running: running.into(),
        installed_version,
        plan: if blockers.is_empty() { plan.into() } else { "none".into() },
        steps,
        blockers,
        warnings,
    }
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
        ssh_args_with(target, remote, &extra)
    }

    /// Where `ssh` really goes for a target (`ssh -G`): its host name and port.
    async fn ssh_resolve(&self, target: &str) -> RpcResult<(String, u16)> {
        let out = Command::new(&self.config.ssh_bin)
            .args(["-G", "--", target])
            .stdin(Stdio::null())
            .kill_on_drop(true)
            .output();
        let out = tokio::time::timeout(Duration::from_secs(10), out)
            .await
            .map_err(|_| RpcErr::refused("ssh -G took too long"))?
            .map_err(|e| RpcErr::refused(format!("ssh: {e}")))?;
        let text = String::from_utf8_lossy(&out.stdout);
        let get = |k: &str| text.lines().find_map(|l| l.strip_prefix(k).map(|v| v.trim().to_string()));
        let host = get("hostname ").unwrap_or_else(|| host_part(target).to_string());
        let port = get("port ").and_then(|p| p.parse().ok()).unwrap_or(22);
        if !valid_address(&host) {
            return Err(RpcErr::refused(format!("{target} resolves to a host name Bosun does not accept.")));
        }
        Ok((host, port))
    }

    /// The host's keys, as `ssh-keyscan` sees them: `(known_hosts line, type, SHA256 fingerprint)`.
    async fn keyscan(&self, target: &str) -> RpcResult<(String, u16, Vec<(String, String, String)>)> {
        let (host, port) = self.ssh_resolve(target).await?;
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

    pub async fn server_targets(&self) -> ServerTargets {
        let config = self.config.ssh_config.clone().unwrap_or_else(|| {
            std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default().join(".ssh/config")
        });
        let tailscale = match crate::network::output(self, "tailscale", &["status", "--json"]).await {
            Some(json) => tailscale_peers(&json),
            None => vec![],
        };
        ServerTargets { ssh_hosts: ssh_config_hosts(&config), tailscale }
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
            None => {
                crate::localtools::find_program("cargo-zigbuild").is_some()
                    && crate::localtools::find_program("zig").is_some()
                    && rust_target_installed(&triple).await
            }
        };
        Local {
            arch: local_arch(),
            docker,
            zigbuild,
            test_net: self.config.net_bin.is_some(),
            have_bins: self.config.server_bins.is_some() || release_bins(None).is_some(),
        }
    }

    pub async fn server_check(&self, target: &str, port: u16, bind_all: bool) -> RpcResult<ServerCheck> {
        if !valid_target(target) {
            return Err(RpcErr::invalid(
                "Use a name from your SSH config, a host name or user@host (letters, digits and . _ @ : - only).",
            ));
        }
        if port < 1024 {
            return Err(RpcErr::invalid("Pick a port from 1024 to 65535."));
        }
        let out = self
            .remote(None, target, CHECK, &[&port.to_string()], None, Duration::from_secs(40), false)
            .await
            .map_err(RpcErr::refused)?;
        let facts = Facts::parse(&out);
        let local = self.local_facts(&norm_arch(facts.get("arch"))).await;
        Ok(plan(target, &facts, &local, port, bind_all))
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
    pub async fn server_install(
        self: &Arc<Self>,
        target: &str,
        port: u16,
        bind_all: bool,
    ) -> RpcResult<ServerJob> {
        if !valid_target(target) {
            return Err(RpcErr::invalid("That is not an SSH host."));
        }
        if port < 1024 {
            return Err(RpcErr::invalid("Pick a port from 1024 to 65535."));
        }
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
                r = d.install(&job_id, &target, port, bind_all) => r,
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

    async fn install(
        self: &Arc<Self>,
        id: &str,
        target: &str,
        port: u16,
        bind_all: bool,
    ) -> Result<(), String> {
        let host = host_part(target).to_string();
        self.server_step(id, "check", "running");
        let out = self
            .remote(Some(id), target, CHECK, &[&port.to_string()], None, Duration::from_secs(40), false)
            .await?;
        let facts = Facts::parse(&out);
        let local = self.local_facts(&norm_arch(facts.get("arch"))).await;
        let check = plan(target, &facts, &local, port, bind_all);
        if let Some(b) = check.blockers.first() {
            return Err(b.clone());
        }
        for w in &check.warnings {
            self.server_log(id, w);
        }
        let kind = check.plan.clone();
        let steps: Vec<(&str, String)> = match kind.as_str() {
            "macos" => vec![
                ("build", "Get bosund for macOS".into()),
                ("send", format!("Copy it to {host}")),
                ("start", "Start it with launchd".into()),
                (
                    "listen",
                    format!(
                        "Listen on {}",
                        if check.listen_ip == "all" { "every network" } else { &check.address }
                    ),
                ),
                ("pair", "Pair this app".into()),
            ],
            "systemd" => vec![
                ("build", format!("Build bosund for Linux ({})", check.arch)),
                ("send", format!("Copy it to {host}")),
                ("start", "Start it with systemd".into()),
                (
                    "listen",
                    format!(
                        "Listen on {}",
                        if check.listen_ip == "all" { "every network" } else { &check.address }
                    ),
                ),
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
        {
            let mut jobs = lock(&self.servers.jobs);
            if let Some(job) = jobs.get_mut(id) {
                job.view.steps.extend(steps.iter().map(|(k, l)| step(k, l)));
            }
        }
        self.server_step(id, "check", "done");

        let method = match kind.as_str() {
            "macos" => "launchd",
            "systemd" => "systemd",
            "docker" => "docker",
            _ => facts.get("installed_method"),
        }
        .to_string();
        let bind = if check.listen_ip == "all" { "0.0.0.0" } else { "127.0.0.1" };
        let mut image = String::new();
        match kind.as_str() {
            "macos" | "systemd" => {
                self.server_step(id, "build", "running");
                let (bosund, bosun) = self.server_bins(id, &kind, &check.arch).await?;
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
                self.server_step(id, "start", "running");
                let start = if kind == "macos" { LAUNCHD_START } else { SYSTEMD_START };
                let port_s = port.to_string();
                let out = self
                    .remote(
                        Some(id),
                        target,
                        start,
                        &[&port_s, bind, VERSION],
                        None,
                        Duration::from_secs(60),
                        true,
                    )
                    .await?;
                if out.contains("linger=no") {
                    self.server_log(
                        id,
                        &format!("Note: it stops when {} logs out of {host}. To keep it running, run `sudo loginctl enable-linger {}` there.", check.user, check.user),
                    );
                }
            }
            "docker" => {
                self.server_step(id, "build", "running");
                let root = repo_root();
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
                    &[&tag, &publish, &name, VERSION, &port_s],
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
            image: if image.is_empty() {
                list_image(&self.servers().unwrap_or_default(), target)
            } else {
                image
            },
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

    /// `bosund` and `bosun` to copy: the test folder's, else this repo's release build (built
    /// first when it is missing), or a static Linux build through `cargo zigbuild`.
    async fn server_bins(&self, id: &str, kind: &str, arch: &str) -> Result<(PathBuf, PathBuf), String> {
        if let Some(dir) = &self.config.server_bins {
            let dir = if kind == "systemd" { dir.join(format!("linux-{arch}")) } else { dir.clone() };
            return Ok((dir.join("bosund"), dir.join("bosun")));
        }
        let root = repo_root().ok_or_else(|| {
            "This Mac has no Bosun source folder to build bosund from. Run Bosun from its repository, then try again.".to_string()
        })?;
        let cargo = crate::localtools::find_program("cargo").ok_or_else(|| {
            "Rust (cargo) is not installed on this Mac. Install it with rustup, then try again.".to_string()
        })?;
        if kind == "systemd" {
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
        let root = repo_root().ok_or_else(|| {
            "This Mac has no Bosun source folder to build the image from. Run Bosun from its repository, then try again.".to_string()
        })?;
        self.server_log(
            id,
            &format!("Building {tag} for linux/{arch}. The first build takes several minutes…"),
        );
        let mut cmd = Command::new(&self.config.docker_bin);
        let dockerfile = root.join("docker/bosund/Dockerfile");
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
            || !["launchd", "systemd", "docker"].contains(&server.method.as_str())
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
    fn targets_are_checked() {
        for ok in ["mini", "me@mini", "mini.tail9d6074.ts.net", "me@100.64.1.2", "box-1_a", "fe80::1"] {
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
            "a":{"HostName":"nas","DNSName":"nas.tail.ts.net.","OS":"linux","Online":false,"TailscaleIPs":["100.64.0.5"]},
            "b":{"HostName":"phone","DNSName":"phone.tail.ts.net.","OS":"iOS","Online":true,"TailscaleIPs":["100.64.0.6"]},
            "c":{"HostName":"Mini","DNSName":"mini.tail.ts.net.","OS":"macOS","Online":true,"TailscaleIPs":["100.64.0.7"]}}}"#;
        let peers = tailscale_peers(json);
        assert_eq!(
            peers.iter().map(|p| (p.name.as_str(), p.host.as_str(), p.online)).collect::<Vec<_>>(),
            [("Mini", "mini.tail.ts.net", true), ("nas", "nas.tail.ts.net", false)]
        );
    }

    fn facts(lines: &str) -> Facts {
        Facts::parse(lines)
    }

    fn local() -> Local {
        Local { arch: "arm64".into(), docker: true, zigbuild: false, test_net: false, have_bins: true }
    }

    const TS: &str = r#"tailscale={"BackendState":"Running","Self":{"DNSName":"mini.tail.ts.net.","TailscaleIPs":["100.64.0.7","fd7a:115c:a1e0::7"]}}"#;

    #[test]
    fn a_mac_with_the_same_chip_gets_launchd_on_its_tailscale_address() {
        let f = facts(&format!(
            "os=Darwin\narch=arm64\nuser=me\ndocker=missing\ndisk_kb=99999999\n{TS}\nlan=192.168.1.5"
        ));
        let c = plan("me@mini", &f, &local(), 7717, false);
        assert_eq!(c.plan, "macos", "{c:?}");
        assert_eq!((c.address.as_str(), c.listen_ip.as_str()), ("mini.tail.ts.net", "100.64.0.7"));
        assert!(c.blockers.is_empty(), "{c:?}");
        assert_eq!(c.warnings.len(), 1, "{c:?}");
        assert!(c.warnings[0].contains("logs in"));
        // Another chip is a blocker.
        let f = facts(&format!("os=Darwin\narch=x86_64\nuser=me\n{TS}"));
        assert!(plan("mini", &f, &local(), 7717, false).blockers[0].contains("different chip"));
    }

    #[test]
    fn linux_takes_docker_and_says_what_to_do_without_it() {
        let f = facts("os=Linux\narch=x86_64\nuser=pi\ndocker=ok\ndisk_kb=99999999\nlan=10.0.0.9");
        let c = plan("pi@nas", &f, &local(), 7800, false);
        assert_eq!((c.plan.as_str(), c.arch.as_str(), c.listen_ip.as_str()), ("docker", "amd64", "10.0.0.9"));
        assert!(c.warnings[0].contains("not on Tailscale"));
        let no_local = Local { docker: false, ..local() };
        assert!(
            plan("pi@nas", &f, &no_local, 7800, false).blockers[0]
                .contains("Docker is not running on this Mac")
        );
        let f = facts("os=Linux\narch=x86_64\nuser=pi\ndocker=missing\nlan=10.0.0.9");
        let c = plan("pi@nas", &f, &local(), 7717, false);
        assert_eq!(c.plan, "none");
        assert!(c.blockers[0].starts_with("Install Docker on nas"), "{c:?}");
        assert!(c.blockers[0].contains("get.docker.com"));
        let f = facts("os=Linux\narch=x86_64\nuser=pi\ndocker=denied\nlan=10.0.0.9");
        assert!(plan("pi@nas", &f, &local(), 7717, false).blockers[0].contains("usermod -aG docker pi"));
        let zig = Local { zigbuild: true, ..local() };
        let f = facts("os=Linux\narch=aarch64\nuser=pi\ndocker=missing\nsystemd=yes\nlan=10.0.0.9");
        assert_eq!(plan("pi@nas", &f, &zig, 7717, false).plan, "systemd");
    }

    #[test]
    fn no_private_address_needs_the_owner_to_pick_every_network() {
        let f = facts("os=Linux\narch=x86_64\nuser=pi\ndocker=ok\nlan=203.0.113.4");
        let c = plan("vps", &f, &local(), 7717, false);
        assert!(c.blockers[0].contains("public networks"), "{c:?}");
        let c = plan("vps", &f, &local(), 7717, true);
        assert_eq!((c.plan.as_str(), c.listen_ip.as_str(), c.address.as_str()), ("docker", "all", "vps"));
        assert!(c.warnings[0].contains("every network"));
    }

    #[test]
    fn a_busy_port_or_a_stopped_service_is_seen() {
        let f = facts(&format!("os=Darwin\narch=arm64\nuser=me\nport_busy=yes\n{TS}"));
        assert!(plan("mini", &f, &local(), 7717, false).blockers[0].contains("Port 7717 is already in use"));
        // Installed but its service is stopped: install again, not "pair".
        let f = facts(&format!(
            "os=Darwin\narch=arm64\nuser=me\ninstalled_method=launchd\ninstalled_port=7717\ninstalled_version={VERSION}\n{TS}"
        ));
        let c = plan("mini", &f, &local(), 7717, false);
        assert_eq!((c.plan.as_str(), c.running.as_str()), ("macos", ""));
        // Its own port is busy because it runs there: fine.
        let f = facts(&format!(
            "os=Darwin\narch=arm64\nuser=me\nservice=running\nport_busy=yes\ninstalled_method=launchd\ninstalled_port=7717\ninstalled_version=0.0.1\n{TS}"
        ));
        let c = plan("mini", &f, &local(), 7717, false);
        assert_eq!(c.plan, "macos", "{c:?}");
        // A Docker server on a Tailscale address is warned about reboots.
        let f = facts(&format!("os=Linux\narch=x86_64\nuser=pi\ndocker=ok\n{TS}"));
        assert!(plan("nas", &f, &local(), 7717, false).warnings[0].contains("docker start bosund"));
        // An unknown chip is not installed.
        let f = facts(&format!("os=Linux\narch=riscv64\nuser=pi\ndocker=ok\n{TS}"));
        assert!(plan("nas", &f, &local(), 7717, false).blockers[0].contains("riscv64"));
    }

    #[test]
    fn an_install_already_there_is_paired_or_left_alone() {
        let f = facts(&format!(
            "os=Darwin\narch=arm64\nuser=me\nrunning=yes\nservice=running\ninstalled_method=launchd\ninstalled_port=7717\ninstalled_version={VERSION}\n{TS}"
        ));
        let c = plan("mini", &f, &local(), 7717, false);
        assert_eq!((c.plan.as_str(), c.running.as_str()), ("pair", "ours"));
        let f = facts(&format!("os=Darwin\narch=arm64\nuser=me\nrunning=yes\n{TS}"));
        let c = plan("mini", &f, &local(), 7717, false);
        assert_eq!((c.plan.as_str(), c.running.as_str()), ("none", "other"));
        assert!(c.blockers[0].contains("bosun pair mini.tail.ts.net"));
    }
}
