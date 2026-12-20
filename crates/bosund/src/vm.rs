//! Isolated VM: a bot's agent runs in a small Linux virtual machine of its own (microsandbox, on
//! libkrun: Hypervisor.framework on Apple silicon, KVM on Linux). No Docker, no root daemon, no
//! account.
//!
//! Each bot has one VM, `bosun-<bot id>`, made on its first run from `debian:trixie-slim`, with
//! git, curl and Node (with npm and npx, for the tools and MCP servers bots run), and Claude Code
//! and Codex installed from their own releases (both are native programs). Only these host folders
//! are inside it, at the same paths so every path the daemon hands the agent still works:
//! - its working folder (the project, or the bot's own `work` folder) and its bot folder, read
//!   and write;
//! - the folders the owner added, read and write;
//! - Bosun's skill library, read only;
//! - in each of those that is a git repository: its `.git` as a mount of its own (so it can't be
//!   moved away and replaced), with `.git/hooks` and `.git/config` read only: git on this machine
//!   reads them, so what an agent wrote there would run outside its VM;
//! - `<home>/vm/<bot>/state` as `/bosun-state`: the agents' config folders (`CLAUDE_CONFIG_DIR`,
//!   `CODEX_HOME`), so a sign-in made inside outlives a rebuild of the VM. The agents themselves
//!   are installed on the VM's own disk: a shared folder can't run programs.
//!
//! Network: public internet (or only the owner's sites), DNS, and on this machine only the
//! daemon's own port (Bosun's MCP, worker hooks, the API-key proxy), reached as
//! `host.microsandbox.internal`. Private networks, cloud metadata and other local ports are
//! refused by microsandbox's own network stack.
//!
//! The agent runs through `msb exec`, so the harnesses keep reading and writing its stdio as
//! before. A change of folders or sites rebuilds the VM and reinstalls the agents (about a
//! minute); its state folder stays.

use std::path::{Path, PathBuf};

use bosun_proto::{Block, Bot};
use tokio::process::Command;
use tokio::sync::Mutex;

use crate::Daemon;
use crate::error::{RpcErr, RpcResult};
use crate::isolation::{Fence, RunPlace, real};

pub const IMAGE: &str = "debian:trixie-slim";
/// How the VM reaches this machine.
pub const HOST_ALIAS: &str = "host.microsandbox.internal";
const GUEST_HOME: &str = "/root";
const GUEST_STATE: &str = "/bosun-state";
const GUEST_PATH: &str = "/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin";
/// Installs the tools and both agents on the VM's disk and checks they start. Claude Code from
/// its install script (into `/root/.local`, linked onto the PATH), Codex from its latest release.
const INSTALL: &str = "set -e; export DEBIAN_FRONTEND=noninteractive; \
    apt-get update -qq; \
    apt-get install -y -qq --no-install-recommends ca-certificates curl git openssh-client procps ripgrep less >/dev/null; \
    curl -fsSL https://claude.ai/install.sh | bash >/dev/null; \
    ln -sf /root/.local/bin/claude /usr/local/bin/claude; \
    a=$(uname -m)-unknown-linux-musl; \
    curl -fsSL https://github.com/openai/codex/releases/latest/download/codex-$a.tar.gz | tar -xz -C /usr/local/bin; \
    mv /usr/local/bin/codex-$a /usr/local/bin/codex; \
    case $(uname -m) in aarch64|arm64) n=arm64;; *) n=x64;; esac; \
    t=$(curl -fsSL https://nodejs.org/dist/latest-v22.x/SHASUMS256.txt | grep -o \"node-v[0-9.]*-linux-$n.tar.gz\" | head -1); \
    curl -fsSL https://nodejs.org/dist/latest-v22.x/$t | tar -xz -C /usr/local --strip-components=1 --exclude='*/share/doc' --exclude='*/include'; \
    claude --version; codex --version; node --version; npx --version; \
    mkdir -p /bosun-state/claude /bosun-state/codex";
/// Pi, for a VM bot on Pi only: an npm package (Node is there for it).
const PI_INSTALL: &str = "set -e; npm install -g --no-fund --no-audit --loglevel=error @earendil-works/pi-coding-agent >/dev/null; pi --version; mkdir -p /bosun-state/pi";
/// Written to `agents-installed`: a VM installed by an older script is installed again.
const INSTALL_VERSION: &str = "2 node";

/// The variables `msb` itself runs with: inside the VM these are set by value.
const MSB_OWN_ENV: &[&str] = &["PATH", "HOME", "USER", "LOGNAME", "TMPDIR", "MSB_HOME", "LANG"];

/// One `msb create` at a time (each may pull the image), and one installer of microsandbox.
static CREATE: Mutex<()> = Mutex::const_new(());
static INSTALL_MSB: Mutex<()> = Mutex::const_new(());

/// One set-up at a time per VM; other bots' VMs don't wait for it.
fn vm_lock(name: &str) -> std::sync::Arc<Mutex<()>> {
    static LOCKS: std::sync::Mutex<Option<std::collections::HashMap<String, std::sync::Arc<Mutex<()>>>>> =
        std::sync::Mutex::new(None);
    let mut map = LOCKS.lock().unwrap_or_else(|e| e.into_inner());
    map.get_or_insert_with(Default::default).entry(name.to_string()).or_default().clone()
}

/// How long each step of a VM's set-up may take before it is given up (and its `msb` stopped).
const QUICK: std::time::Duration = std::time::Duration::from_secs(60);
const CREATE_TIME: std::time::Duration = std::time::Duration::from_secs(10 * 60);
const INSTALL_TIME: std::time::Duration = std::time::Duration::from_secs(15 * 60);

/// Builds a sign-in's command: program, arguments, whether it runs in a terminal.
type LaunchFn = dyn Fn(&str, &[String], bool) -> crate::isolation::Launch + Send;

/// How one run reaches the bot's VM.
#[derive(Debug, Clone)]
pub struct VmRun {
    pub msb: PathBuf,
    pub name: String,
    /// The working folder, the same path inside.
    pub cwd: PathBuf,
    /// Host folders inside the VM: a host path outside them means nothing there.
    pub mounts: Vec<PathBuf>,
    /// The owner's git name and email, for commits made inside.
    pub git_user: Option<(String, String)>,
    /// The Claude Code token every VM uses (`vm_token.rs`).
    pub claude_token: Option<String>,
    /// The VM's state folder on this machine (`/bosun-state` inside). With it, the values that
    /// would go by name through `msb`'s environment (keys, the token) go in a file there that
    /// is read and removed inside before the program starts: on a Mac any process can read
    /// another's environment, a sandboxed agent's too, and Bosun's folder is hidden from those.
    pub state: Option<PathBuf>,
}

impl VmRun {
    /// `msb exec` for `program args`, with `set` (the harness's own variables) passed in by
    /// `-e`. A variable holding a host path the VM can't see is left out; addresses of this
    /// machine become `host.microsandbox.internal`. Returns the program, its arguments and the
    /// environment for `msb` itself.
    pub fn command(
        &self,
        program: &str,
        args: &[String],
        set: &[(String, String)],
        tty: bool,
    ) -> crate::isolation::Launch {
        let mut out: Vec<String> = vec!["exec".into(), self.name.clone()];
        // `--stream`: output as it comes (without it, `msb` holds it back until the program ends).
        out.push(if tty { "-t" } else { "--stream" }.into());
        out.extend(["-w".into(), self.cwd.to_string_lossy().into_owned()]);
        // By name: `msb` takes the value from its own environment, so no value (an API key, a
        // token) is in its arguments, which any process on this machine can read. The names
        // `msb` itself runs with go by value.
        let mut by_name: Vec<(String, String)> = vec![];
        for (k, v) in self.guest_env(set, tty) {
            if MSB_OWN_ENV.contains(&k.as_str()) {
                out.extend(["-e".into(), format!("{k}={v}")]);
            } else {
                out.extend(["-e".into(), k.clone()]);
                by_name.push((k, v));
            }
        }
        if let Some(t) = &self.claude_token {
            by_name.push(("CLAUDE_CODE_OAUTH_TOKEN".into(), t.clone()));
        }
        let program =
            Path::new(program).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let mut host_env: Vec<(String, String)> =
            std::env::vars().filter(|(k, _)| MSB_OWN_ENV.contains(&k.as_str())).collect();
        match self.state.as_deref().and_then(|dir| env_file(dir, &by_name)) {
            Some(name) => {
                // The names were added as `-e NAME` above: take them out again.
                let names: Vec<&str> = by_name.iter().map(|(k, _)| k.as_str()).collect();
                let mut kept = vec![];
                let mut i = 0;
                while i < out.len() {
                    if out[i] == "-e" && out.get(i + 1).is_some_and(|n| names.contains(&n.as_str())) {
                        i += 2;
                        continue;
                    }
                    kept.push(out[i].clone());
                    i += 1;
                }
                out = kept;
                out.extend(["-e".into(), format!("BOSUN_ENV_FILE={GUEST_STATE}/{name}")]);
                out.push("--".into());
                out.extend([
                    "sh".into(),
                    "-c".into(),
                    "f=$BOSUN_ENV_FILE; unset BOSUN_ENV_FILE; . \"$f\" && rm -f \"$f\" && exec \"$0\" \"$@\""
                        .into(),
                    program,
                ]);
            }
            None => {
                if self.claude_token.is_some() {
                    out.extend(["-e".into(), "CLAUDE_CODE_OAUTH_TOKEN".into()]);
                }
                out.push("--".into());
                out.push(program);
                host_env.extend(by_name);
            }
        }
        out.extend(args.iter().map(|a| to_guest(a)));
        (self.msb.to_string_lossy().into_owned(), out, host_env)
    }

    fn guest_env(&self, set: &[(String, String)], tty: bool) -> Vec<(String, String)> {
        let mut env: Vec<(String, String)> = vec![
            ("HOME".into(), GUEST_HOME.into()),
            ("PATH".into(), GUEST_PATH.into()),
            ("CLAUDE_CONFIG_DIR".into(), format!("{GUEST_STATE}/claude")),
            ("CODEX_HOME".into(), format!("{GUEST_STATE}/codex")),
            // The mounted repo belongs to the owner's user, not the VM's root.
            ("GIT_CONFIG_COUNT".into(), "1".into()),
            ("GIT_CONFIG_KEY_0".into(), "safe.directory".into()),
            ("GIT_CONFIG_VALUE_0".into(), "*".into()),
        ];
        if tty {
            env.push(("TERM".into(), "xterm-256color".into()));
        }
        if let Some((name, email)) = &self.git_user {
            for k in ["GIT_AUTHOR_NAME", "GIT_COMMITTER_NAME"] {
                env.push((k.into(), name.clone()));
            }
            for k in ["GIT_AUTHOR_EMAIL", "GIT_COMMITTER_EMAIL"] {
                env.push((k.into(), email.clone()));
            }
        }
        for (k, v) in set {
            if ["PATH", "HOME", "TMPDIR", "USER", "LOGNAME", "SHELL"].contains(&k.as_str()) {
                continue;
            }
            // A host folder the VM doesn't have (the owner's Claude or Codex config): the agent
            // uses its own inside instead.
            if v.starts_with('/') && !self.mounts.iter().any(|m| Path::new(v).starts_with(m)) {
                continue;
            }
            env.retain(|(key, _)| key != k);
            env.push((k.clone(), to_guest(v)));
        }
        env
    }
}

/// Write `vars` as a file of `export` lines in `dir` (owner-only), for the guest to read once.
/// Its name, or `None` when it could not be written.
fn env_file(dir: &Path, vars: &[(String, String)]) -> Option<String> {
    use std::os::unix::fs::OpenOptionsExt;
    let name = format!(".env-{}", uuid::Uuid::new_v4().simple());
    let mut body = String::new();
    for (k, v) in vars {
        if !k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') || k.is_empty() {
            continue;
        }
        body.push_str(&format!("export {k}='{}'\n", v.replace('\'', "'\\''")));
    }
    let mut f =
        std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(dir.join(&name)).ok()?;
    std::io::Write::write_all(&mut f, body.as_bytes()).ok()?;
    Some(name)
}

/// An address of this machine as the VM must write it.
pub fn to_guest(s: &str) -> String {
    s.replace("://127.0.0.1:", &format!("://{HOST_ALIAS}:"))
        .replace("://localhost:", &format!("://{HOST_ALIAS}:"))
        .replace("://[::1]:", &format!("://{HOST_ALIAS}:"))
}

/// Programs a VM has (`INSTALL` puts them there): an MCP server started by one of them runs inside.
const VM_PROGRAMS: &[&str] =
    &["node", "npx", "npm", "corepack", "sh", "bash", "git", "curl", "claude", "codex"];

/// A turn's MCP servers as a VM bot gets them. A server on this machine (`localhost`) is reached
/// through the daemon's own port, the one local port a VM may use. A command server starts inside
/// the VM only when its program is there: a program at a path of this machine, or one the VM
/// lacks, would only fail, and the bot would spend its turn on a broken tool. Desktop Commander
/// and the like control the owner's own computer, so they stay there too. What is left out is
/// written to the log.
pub fn mcp_in_vm(
    list: Vec<bosun_proto::McpServer>,
    port: u16,
    token: &str,
    mounts: &[PathBuf],
) -> Vec<bosun_proto::McpServer> {
    list.into_iter()
        .filter_map(|mut m| {
            if !m.url.is_empty() {
                let local = reqwest::Url::parse(&m.url).ok().is_some_and(|u| {
                    matches!(u.host_str(), Some("127.0.0.1" | "localhost" | "[::1]" | "::1"))
                });
                if local && !m.url.contains("/mcp-ext/") {
                    m.url = format!("http://{HOST_ALIAS}:{port}/mcp-ext/{token}/{}", m.name);
                } else {
                    m.url = to_guest(&m.url);
                }
                return Some(m);
            }
            let program = m.command.split_whitespace().next().unwrap_or("");
            let name = Path::new(program).file_name().and_then(|n| n.to_str()).unwrap_or("");
            let host_only = [&m.name, &m.command].iter().any(|t| {
                let t = t.to_ascii_lowercase().replace(['-', '_', ' '], "");
                t.contains("desktopcommander")
            });
            let runs = if program.contains('/') {
                Path::new(program).is_absolute() && mounts.iter().any(|d| Path::new(program).starts_with(d))
            } else {
                VM_PROGRAMS.contains(&name)
            };
            if host_only || !runs {
                tracing::info!(
                    "MCP server {} left out of a VM: {}",
                    m.name,
                    if host_only {
                        "it works on the owner's own computer"
                    } else {
                        "its program is not in the VM"
                    }
                );
                return None;
            }
            Some(m)
        })
        .collect()
}

/// Where `msb` is: `BOSUN_MSB` (tests), `$MSB_HOME/bin/msb`, `~/.microsandbox/bin/msb`, then `PATH`.
pub fn find_msb(configured: Option<&Path>) -> Option<PathBuf> {
    if let Some(p) = configured {
        return Some(p.to_path_buf());
    }
    if let Some(p) = msb_home().map(|h| h.join("bin/msb")).filter(|p| p.is_file()) {
        return Some(p);
    }
    crate::isolation::which("msb")
}

/// Why a VM can't run when only the runtime is missing (`host.vm_setup` fixes it).
pub const NEEDS_MSB: &str = "Needs the microsandbox runtime: set it up first.";
/// The microsandbox release Bosun is tested against. "Set up" installs exactly this one, each
/// file checked against the SHA-256 written here.
const MSB_VERSION: &str = "0.9.0-rc.2";
const MSB_RELEASES: &str = "https://github.com/superradcompany/microsandbox/releases/download";
/// Its bundle (`msb` and `libkrunfw`) per machine, as microsandbox names them.
const MSB_BUNDLES: &[(&str, &str)] = &[
    ("darwin-aarch64", "8aff732f1514d9b02b82cfc8b93244368601355e75d901d64fab546eb59a383c"),
    ("linux-aarch64", "705abb4a6740f5d1d337a71ae4479687c8df730602f05b85c9579df687a140aa"),
    ("linux-x86_64", "65843c3bfd732aa82b746217b0735f1df1605a0b470a76bc75fe9a019af50f3d"),
];
/// Bosun's own `msb` for Apple silicon, which gives a VM's freed memory back to the Mac
/// (`third_party/microsandbox`). It takes the stock one's place; without it VMs still run.
const MSB_PATCHED: (&str, &str) = (
    "https://github.com/CyrisXD/bosun/releases/download/microsandbox-0.9.0-rc.2-bosun.1/msb-darwin-aarch64",
    "4cfb6dd362c83e89fdb70179b117df2dbad7ec1ae1239c77e4b271e5386e0088",
);
/// More than any of these files weighs.
const MSB_MAX: u64 = 200 * 1024 * 1024;

/// The folder microsandbox lives in: `$MSB_HOME`, else `~/.microsandbox`.
fn msb_home() -> Option<PathBuf> {
    std::env::var_os("MSB_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".microsandbox")))
}

/// The release for this machine, or `None` where microsandbox has no build.
fn pinned_msb() -> Option<crate::config::MsbRelease> {
    let os = if cfg!(target_os = "macos") { "darwin" } else { "linux" };
    let arch = if cfg!(target_arch = "aarch64") { "aarch64" } else { "x86_64" };
    let target = format!("{os}-{arch}");
    let (_, sha) = MSB_BUNDLES.iter().find(|(t, _)| *t == target)?;
    Some(crate::config::MsbRelease {
        bundle_url: format!("{MSB_RELEASES}/v{MSB_VERSION}/microsandbox-{target}.tar.gz"),
        bundle_sha: sha.to_string(),
        patched: (target == "darwin-aarch64").then(|| (MSB_PATCHED.0.to_string(), MSB_PATCHED.1.to_string())),
    })
}

/// Put a file in place under a new name first, so a running `msb` keeps its old one.
fn place(from: &Path, to: &Path, mode: u32) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    let tmp =
        to.with_file_name(format!(".{}.new", to.file_name().and_then(|n| n.to_str()).unwrap_or("file")));
    let done = std::fs::copy(from, &tmp)
        .and_then(|_| std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(mode)))
        .and_then(|_| std::fs::rename(&tmp, to));
    done.map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("could not write {}: {e}", to.display())
    })
}

fn link(target: &str, at: &Path) -> Result<(), String> {
    let _ = std::fs::remove_file(at);
    std::os::unix::fs::symlink(target, at).map_err(|e| format!("could not link {}: {e}", at.display()))
}

/// Fetch a microsandbox release, check it, and lay it out as its own installer does: `bin/msb`
/// (also as `microsandbox`), `lib/libkrunfw.*` with its short names. Gives whether Bosun's own
/// `msb` went in.
async fn install_msb(release: &crate::config::MsbRelease, home: &Path) -> Result<bool, String> {
    use crate::fetch::{FetchErr, fetch_checked};
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
    let said = |what: &str, e: FetchErr| match e {
        FetchErr::Unreachable => format!("{what} could not be downloaded. Is this computer online?"),
        FetchErr::TooLarge => format!("{what} is larger than it should be; it was not used"),
        FetchErr::Mismatch => format!("{what} does not match its checksum, so it was not used"),
        FetchErr::Io(e) => e,
    };
    if !home.exists() {
        std::fs::DirBuilder::new().recursive(true).mode(0o700).create(home).map_err(|e| e.to_string())?;
    }
    struct Gone(PathBuf);
    impl Drop for Gone {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    let tmp = Gone(home.join(format!(".bosun-setup-{}", uuid::Uuid::new_v4().simple())));
    let out = tmp.0.join("out");
    std::fs::create_dir_all(&out).map_err(|e| e.to_string())?;
    let bundle = tmp.0.join("bundle.tar.gz");
    fetch_checked(&release.bundle_url, &bundle, &release.bundle_sha, MSB_MAX)
        .await
        .map_err(|e| said("microsandbox", e))?;
    let mut tar = Command::new("tar");
    tar.arg("-xzf").arg(&bundle).arg("-C").arg(&out);
    let ran = bounded(tar, std::time::Duration::from_secs(120)).await?;
    // Only plain files are taken from it: a link inside could point anywhere.
    let whole = |f: &Path| f.symlink_metadata().map(|m| m.is_file()).unwrap_or(false);
    let firmware = std::fs::read_dir(&out)
        .map_err(|e| e.to_string())?
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .find(|n| n.starts_with("libkrunfw.") && whole(&out.join(n)));
    let (true, true, Some(firmware)) = (ran.status.success(), whole(&out.join("msb")), firmware) else {
        return Err("microsandbox's download could not be unpacked".into());
    };
    let (bin, lib) = (home.join("bin"), home.join("lib"));
    for dir in [&bin, &lib] {
        std::fs::create_dir_all(dir)
            .and_then(|_| std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o755)))
            .map_err(|e| format!("could not make {}: {e}", dir.display()))?;
    }
    place(&out.join(&firmware), &lib.join(&firmware), 0o644)?;
    match firmware.strip_prefix("libkrunfw.so.") {
        // Linux: libkrunfw.so.5.6.1, found as libkrunfw.so.5 and libkrunfw.so.
        Some(version) => {
            let abi = format!("libkrunfw.so.{}", version.split('.').next().unwrap_or(version));
            link(&firmware, &lib.join(&abi))?;
            link(&abi, &lib.join("libkrunfw.so"))?;
        }
        // macOS: libkrunfw.5.dylib, found as libkrunfw.dylib.
        None => link(&firmware, &lib.join("libkrunfw.dylib"))?,
    }
    place(&out.join("msb"), &bin.join("msb"), 0o755)?;
    link("msb", &bin.join("microsandbox"))?;
    let Some((url, sha)) = &release.patched else { return Ok(false) };
    let patched = tmp.0.join("msb.patched");
    if let Err(e) = fetch_checked(url, &patched, sha, MSB_MAX).await {
        tracing::warn!("{}; the stock one stays", said("Bosun's build of microsandbox", e));
        return Ok(false);
    }
    place(&out.join("msb"), &bin.join("msb.stock"), 0o755)?;
    place(&patched, &bin.join("msb"), 0o755)?;
    Ok(true)
}

/// Why this machine can't run a VM, or `None` when it can.
pub fn vm_unsupported(configured: Option<&Path>) -> Option<String> {
    if let Some(p) = configured {
        return (!p.is_file()).then(|| NEEDS_MSB.into());
    }
    if cfg!(target_os = "macos") {
        if !cfg!(target_arch = "aarch64") {
            return Some("Needs a Mac with Apple silicon.".into());
        }
    } else if cfg!(target_os = "linux") {
        if !Path::new("/dev/kvm").exists() {
            return Some("This machine has no hardware virtualisation (/dev/kvm).".into());
        }
    } else {
        return Some("Runs on macOS and Linux only for now.".into());
    }
    if find_msb(None).is_none() {
        return Some(NEEDS_MSB.into());
    }
    None
}

/// Run `cmd` to its end, or stop it after `limit`.
async fn bounded(mut cmd: Command, limit: std::time::Duration) -> Result<std::process::Output, String> {
    cmd.stdin(std::process::Stdio::null()).kill_on_drop(true);
    match tokio::time::timeout(limit, cmd.output()).await {
        Ok(out) => out.map_err(|e| format!("could not run it: {e}")),
        Err(_) => Err(format!("it took longer than {} seconds and was stopped", limit.as_secs())),
    }
}

async fn msb(bin: &Path, args: &[String]) -> Result<String, String> {
    let limit = match args.first().map(String::as_str) {
        Some("create") => CREATE_TIME,
        _ => QUICK,
    };
    msb_for(bin, args, limit).await
}

async fn msb_for(bin: &Path, args: &[String], limit: std::time::Duration) -> Result<String, String> {
    let mut cmd = Command::new(bin);
    cmd.args(args);
    let out = bounded(cmd, limit).await?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    } else {
        let err = String::from_utf8_lossy(&out.stderr);
        Err(err.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("failed").trim().to_string())
    }
}

/// The VM's name for a bot.
pub fn vm_name(bot_id: &str) -> String {
    format!("bosun-{}", bot_id.replace('_', "-"))
}

/// A VM's size when the owner hasn't picked one: CPUs and memory in MiB.
pub const DEFAULT_SIZE: (u32, u32) = (2, 2048);

/// The size the owner picked for a bot's VM (0: the default), kept in range.
pub fn vm_size(s: &bosun_proto::BotSettings) -> (u32, u32) {
    let cpus = if s.vm_cpus == 0 { DEFAULT_SIZE.0 } else { s.vm_cpus.clamp(1, 8) };
    let mb = if s.vm_memory_mb == 0 { DEFAULT_SIZE.1 } else { s.vm_memory_mb.clamp(512, 32768) };
    (cpus, mb)
}

/// The repositories among a VM's folders: each folder with a `.git` folder of its own. Their
/// hooks folder is made when it is missing, so it can be mounted read only.
pub fn repos_in(dirs: &[PathBuf]) -> Vec<PathBuf> {
    dirs.iter()
        .filter(|d| {
            let dot = d.join(".git");
            std::fs::symlink_metadata(&dot).is_ok_and(|m| m.is_dir()) && dot.join("config").is_file()
        })
        .inspect(|d| {
            let _ = std::fs::create_dir_all(d.join(".git/hooks"));
        })
        .cloned()
        .collect()
}

/// The `msb create` arguments for a bot's VM. `repos`: folders among `rw` whose `.git` is kept
/// from the agent (see the module's notes).
#[allow(clippy::too_many_arguments)]
pub fn create_args(
    name: &str,
    rw: &[PathBuf],
    ro: &[PathBuf],
    repos: &[PathBuf],
    state: &Path,
    port: u16,
    sites: &[String],
    size: (u32, u32),
) -> Vec<String> {
    // Not strict: a site on the list is matched by the name the TLS handshake asks for (SNI),
    // without microsandbox reading the traffic.
    let mut a: Vec<String> = [
        "create",
        IMAGE,
        "--name",
        name,
        "--replace",
        "-q",
        "--net-strict=false",
        "--net-default-egress",
        "deny",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    // Where the size always was, so a VM made before sizes could be picked is not remade.
    a.splice(6..6, ["-c".into(), size.0.to_string(), "-m".into(), size.1.to_string()]);
    // microsandbox wants the host side resolved; inside, the path is the one Bosun hands out.
    let host = |p: &Path| real(p).to_string_lossy().into_owned();
    for p in rw {
        a.extend(["--mount-dir".into(), format!("{}:{}", host(p), p.to_string_lossy())]);
    }
    for p in ro {
        a.extend(["--mount-dir".into(), format!("{}:{}:ro", host(p), p.to_string_lossy())]);
    }
    // After the folder they are in: each mount sits on top of the one before.
    for r in repos {
        let (dot, hooks, config) = (r.join(".git"), r.join(".git/hooks"), r.join(".git/config"));
        a.extend(["--mount-dir".into(), format!("{}:{}", host(&dot), dot.to_string_lossy())]);
        a.extend(["--mount-dir".into(), format!("{}:{}:ro", host(&hooks), hooks.to_string_lossy())]);
        a.extend(["--mount-file".into(), format!("{}:{}:ro", host(&config), config.to_string_lossy())]);
    }
    a.extend(["--mount-dir".into(), format!("{}:{GUEST_STATE}:uid=0,gid=0", host(state))]);
    let mut rules = vec!["allow@dns".to_string(), format!("allow@host:tcp:{port}")];
    if sites.is_empty() {
        rules.push("allow@public".into());
    } else {
        for s in sites {
            rules.push(format!("allow@{s}:tcp"));
            rules.push(format!("allow@*.{s}:tcp"));
        }
    }
    a.extend(["--net-rule".into(), rules.join(",")]);
    a
}

impl Daemon {
    /// The fence for one run of a bot set to Isolated VM: its VM made, rebuilt or started as
    /// needed, with Claude Code and Codex inside.
    pub(crate) async fn vm_fence(&self, bot: &Bot, place: &RunPlace<'_>) -> RpcResult<Fence> {
        if let Some(why) = vm_unsupported(self.config.msb_bin.as_deref()) {
            return Err(RpcErr::refused(format!(
                "This agent is set to Isolated VM, but {}",
                lower_first(&why)
            )));
        }
        let bin = find_msb(self.config.msb_bin.as_deref())
            .ok_or_else(|| RpcErr::refused("the microsandbox runtime is not set up"))?;
        let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/"));
        let bot_dir = self.config.home.join("bots").join(&bot.id);
        let state = self.config.home.join("vm").join(&bot.id).join("state");
        std::fs::create_dir_all(&state)?;
        // Hand-over files a run never read (its `msb` failed first) go after ten minutes.
        for e in std::fs::read_dir(&state).into_iter().flatten().flatten() {
            let old = e.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok());
            if e.file_name().to_string_lossy().starts_with(".env-")
                && old.is_some_and(|d| d > std::time::Duration::from_secs(600))
            {
                let _ = std::fs::remove_file(e.path());
            }
        }
        std::fs::create_dir_all(&bot_dir)?;

        let project_root = bot
            .project_id
            .as_ref()
            .and_then(|id| self.db.project(id).ok())
            .map(|p| PathBuf::from(p.path))
            .unwrap_or_else(|| place.cwd.to_path_buf());
        let mut rw = vec![project_root, bot_dir];
        rw.extend(
            bot.settings
                .allow_dirs
                .iter()
                .filter(|d| !d.trim().is_empty())
                .map(|d| crate::isolation::expand(&home, d)),
        );
        // At the paths as Bosun hands them out (not resolved: macOS's /var is /private/var), so
        // every path in the agent's arguments is there.
        let mut rw: Vec<PathBuf> = rw.iter().filter(|p| p.exists()).cloned().collect();
        rw.sort();
        rw.dedup();
        // A folder inside another is already there.
        let all = rw.clone();
        rw.retain(|p| !all.iter().any(|q| q != p && p.starts_with(q)));
        let library = self.library_dir();
        let ro: Vec<PathBuf> =
            [library].into_iter().filter(|p| p.exists() && !rw.iter().any(|q| p.starts_with(q))).collect();

        let name = vm_name(&bot.id);
        let port = self.port();
        let size = vm_size(&bot.settings);
        let repos = repos_in(&rw);
        let args = create_args(&name, &rw, &ro, &repos, &state, port, &bot.settings.allow_sites, size);
        let stamp = self.config.home.join("vm").join(&bot.id).join("made-with");
        let installed = self.config.home.join("vm").join(&bot.id).join("agents-installed");
        // The stamp leaves the size out: a new size changes the VM in place, its disk kept.
        let want =
            create_args(&name, &rw, &ro, &repos, &state, port, &bot.settings.allow_sites, DEFAULT_SIZE)
                .join("\n");
        let size_file = self.config.home.join("vm").join(&bot.id).join("size");
        let size_now = format!("{} {}", size.0, size.1);
        let size_was = std::fs::read_to_string(&size_file)
            .unwrap_or_else(|_| format!("{} {}", DEFAULT_SIZE.0, DEFAULT_SIZE.1));
        {
            let lock = vm_lock(&name);
            let _one = lock.lock().await;
            let status = msb(&bin, &["status".into(), name.clone(), "--format".into(), "json".into()]).await;
            let made =
                status.is_ok() && std::fs::read_to_string(&stamp).ok().as_deref() == Some(want.as_str());
            // The first run takes a minute: say so, or the chat looks stuck.
            let current = std::fs::read_to_string(&installed).ok().as_deref() == Some(INSTALL_VERSION);
            let pi_missing = bot.harness == "pi"
                && !self.config.home.join("vm").join(&bot.id).join("pi-installed").exists();
            let note = place.note.filter(|_| !made || !current || pi_missing);
            if let Some((chat, msg)) = note {
                let _ = self.push_block(chat, msg, Block::Text { text: SETUP_NOTE.into() });
            }
            let set_up = async {
                if !made {
                    tracing::info!("making the VM of {}", bot.name);
                    let _ = std::fs::remove_file(&installed);
                    let _made = CREATE.lock().await;
                    msb(&bin, &args)
                        .await
                        .map_err(|e| RpcErr::internal(format!("could not make the VM: {e}")))?;
                    std::fs::write(&stamp, &want)?;
                    std::fs::write(&size_file, &size_now)?;
                } else if size_was.trim() != size_now {
                    tracing::info!("resizing the VM of {} to {size_now}", bot.name);
                    let running = status.as_deref().unwrap_or_default().contains("\"Running\"");
                    let mut m = vec![
                        "modify".into(),
                        name.clone(),
                        "-c".into(),
                        size.0.to_string(),
                        "-m".into(),
                        format!("{}M", size.1),
                    ];
                    if running {
                        m.push("--restart".into());
                    }
                    msb(&bin, &m)
                        .await
                        .map_err(|e| RpcErr::internal(format!("could not resize the VM: {e}")))?;
                    std::fs::write(&size_file, &size_now)?;
                    if !running {
                        msb(&bin, &["start".into(), name.clone()])
                            .await
                            .map_err(|e| RpcErr::internal(format!("could not start the VM: {e}")))?;
                    }
                } else if !status.as_deref().unwrap_or_default().contains("\"Running\"") {
                    msb(&bin, &["start".into(), name.clone()])
                        .await
                        .map_err(|e| RpcErr::internal(format!("could not start the VM: {e}")))?;
                }
                if !made || !current {
                    tracing::info!("installing the harnesses in the VM of {}", bot.name);
                    let run = VmRun {
                        msb: bin.clone(),
                        name: name.clone(),
                        cwd: GUEST_HOME.into(),
                        mounts: vec![],
                        git_user: None,
                        claude_token: None,
                        state: None,
                    };
                    let (p, a, e) = run.command("sh", &["-c".into(), INSTALL.into()], &[], false);
                    let mut cmd = Command::new(p);
                    cmd.args(a).env_clear().envs(e);
                    let out = bounded(cmd, INSTALL_TIME).await.map_err(|e| {
                        RpcErr::internal(format!("could not install the harnesses in the VM: {e}"))
                    })?;
                    if !out.status.success() {
                        return Err(RpcErr::internal(format!(
                            "could not install the harnesses in the VM: {}",
                            String::from_utf8_lossy(&out.stderr).trim()
                        )));
                    }
                    std::fs::write(&installed, INSTALL_VERSION)?;
                }
                let pi_installed = installed.with_file_name("pi-installed");
                if bot.harness == "pi" && (!made || !current || !pi_installed.exists()) {
                    tracing::info!("installing Pi in the VM of {}", bot.name);
                    let run = VmRun {
                        msb: bin.clone(),
                        name: name.clone(),
                        cwd: GUEST_HOME.into(),
                        mounts: vec![],
                        git_user: None,
                        claude_token: None,
                        state: None,
                    };
                    let (p, a, e) = run.command("sh", &["-c".into(), PI_INSTALL.into()], &[], false);
                    let mut cmd = Command::new(p);
                    cmd.args(a).env_clear().envs(e);
                    let out = bounded(cmd, INSTALL_TIME)
                        .await
                        .map_err(|e| RpcErr::internal(format!("could not install Pi in the VM: {e}")))?;
                    if !out.status.success() {
                        return Err(RpcErr::internal(format!(
                            "could not install Pi in the VM: {}",
                            String::from_utf8_lossy(&out.stderr).trim()
                        )));
                    }
                    std::fs::write(&pi_installed, "")?;
                }
                Ok::<(), RpcErr>(())
            }
            .await;
            if let Some((chat, msg)) = note {
                let _ = self.edit_blocks(chat, msg, |b| {
                    if matches!(b, Block::Text { text } if text == SETUP_NOTE) {
                        *b = Block::Text { text: String::new() };
                    }
                });
            }
            set_up?;
        }
        let mut mounts = rw;
        mounts.extend(ro);
        Ok(Fence::vm(VmRun {
            msb: bin,
            name,
            cwd: place.cwd.to_path_buf(),
            mounts,
            git_user: git_user().await,
            claude_token: self.vm_claude_token(),
            state: Some(state),
        }))
    }
}

impl Daemon {
    /// Install the microsandbox runtime, when it is all a VM lacks here: the release pinned above,
    /// checked against its checksums.
    pub async fn vm_setup(&self) -> RpcResult<bosun_proto::IsolationSupport> {
        let now = self.isolation_support();
        if !now.vm_setup {
            return match now.vm {
                None => Ok(now),
                Some(why) => Err(RpcErr::refused(why)),
            };
        }
        let _one = INSTALL_MSB.lock().await;
        let release = self
            .config
            .msb_release
            .clone()
            .or_else(pinned_msb)
            .ok_or_else(|| RpcErr::refused("microsandbox has no build for this machine"))?;
        let home = msb_home().ok_or_else(|| RpcErr::internal("this account has no home folder"))?;
        tracing::info!("installing the microsandbox runtime into {}", home.display());
        let patched = install_msb(&release, &home)
            .await
            .map_err(|e| RpcErr::internal(format!("could not install microsandbox: {e}")))?;
        tracing::info!("microsandbox is installed ({})", if patched { "Bosun's build" } else { "stock" });
        self.hub.changed("isolation".to_string());
        let after = self.isolation_support();
        match &after.vm {
            Some(why) if after.vm_setup => {
                Err(RpcErr::internal(format!("the installer finished, but {}", lower_first(why))))
            }
            _ => Ok(after),
        }
    }

    /// A deleted bot's VM goes too: stopped, removed, and its sign-ins and stamps with it.
    pub(crate) fn drop_vm(&self, bot_id: &str) {
        let dir = self.config.home.join("vm").join(bot_id);
        if !dir.exists() {
            return;
        }
        let bin = find_msb(self.config.msb_bin.as_deref());
        let name = vm_name(bot_id);
        tokio::spawn(async move {
            if let Some(bin) = bin {
                let _ = msb_for(&bin, &["remove".into(), "-f".into(), "-q".into(), name], QUICK * 2).await;
            }
            let _ = std::fs::remove_dir_all(dir);
        });
    }
}

fn lower_first(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_lowercase().chain(c).collect()).unwrap_or_default()
}

async fn git_user() -> Option<(String, String)> {
    let get = |k: &'static str| async move {
        let out = Command::new("git").args(["config", "--global", k]).output().await.ok()?;
        let v = String::from_utf8_lossy(&out.stdout).trim().to_string();
        (!v.is_empty()).then_some(v)
    };
    Some((get("user.name").await?, get("user.email").await?))
}

/// The sign-ins running in VMs, by card: where a pasted code goes.
type CodeSenders = Option<std::collections::HashMap<String, tokio::sync::mpsc::Sender<String>>>;
static SIGNINS: std::sync::Mutex<CodeSenders> = std::sync::Mutex::new(None);

fn signins() -> std::sync::MutexGuard<'static, CodeSenders> {
    SIGNINS.lock().unwrap_or_else(|e| e.into_inner())
}

/// Terminal colours and the like out of a line of CLI output.
fn plain(line: &str) -> String {
    let mut out = String::new();
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            if chars.peek() == Some(&'[') {
                chars.next();
                for c in chars.by_ref() {
                    if c.is_ascii_alphabetic() {
                        break;
                    }
                }
            }
        } else {
            out.push(c);
        }
    }
    out.trim().to_string()
}

/// Codex's one-time code: `ABCD-12345`.
fn device_code(line: &str) -> Option<String> {
    let (a, b) = line.split_once('-')?;
    let ok = |s: &str, n: std::ops::RangeInclusive<usize>| {
        n.contains(&s.len()) && s.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
    };
    (ok(a, 4..=5) && ok(b, 4..=6)).then(|| line.to_string())
}

/// How long a sign-in in a VM may wait for the owner.
/// Shown in a VM bot's reply while its VM is made and the agents installed.
const SETUP_NOTE: &str = "Setting up this agent's own computer. The first time takes a minute or two…";

const SIGNIN_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(15 * 60);

impl Daemon {
    /// Whether a bot runs in its own VM.
    pub fn in_vm(&self, bot_id: &str) -> bool {
        self.db.bot(bot_id).is_ok_and(|b| b.settings.isolation == crate::isolation::VM)
    }

    /// "Sign in again" on the card of a bot in a VM or a sandbox: the agent's own login runs
    /// inside the VM, where its sign-in is kept, or on this machine for a sandboxed agent. The card shows the page to open (and Codex's one-time code);
    /// Claude Code's page ends with a code the owner pastes back on the card.
    pub fn vm_signin_start(self: &std::sync::Arc<Self>, card: &crate::db::Card) -> RpcResult<()> {
        let harness = card.payload["harness"].as_str().unwrap_or("").to_string();
        let (program, args): (&str, Vec<String>) = match harness.as_str() {
            // The fake agent plays Claude Code's login.
            "claude" | "fake" => ("claude", vec!["auth".into(), "login".into(), "--claudeai".into()]),
            "codex" => ("codex", vec!["login".into(), "--device-auth".into()]),
            other => {
                return Err(RpcErr::refused(format!(
                    "{other} can't sign in here: give the agent an API account"
                )));
            }
        };
        // Sandboxed: the login runs on this machine, outside the agent's sandbox, and nothing of
        // the folder the agent writes is read by it. Claude Code's token is kept by Bosun;
        // Codex signs in to a fresh folder whose sign-in then goes to the agent's own.
        let sandboxed = !self.in_vm(&card.bot_id);
        let signin_id = card.payload["signin_id"].as_str().unwrap_or("").to_string();
        let fresh = self.config.home.join("run").join(format!("signin-{}", card.id));
        let launch: Box<LaunchFn> = if sandboxed {
            let bin = self.agent_bin(&harness).to_string_lossy().into_owned();
            let fresh = fresh.clone();
            let codex = harness == "codex";
            Box::new(move |_program: &str, args: &[String], _tty: bool| {
                let mut env: Vec<(String, String)> = std::env::vars().collect();
                env.retain(|(k, _)| k != "CODEX_HOME" && k != "BROWSER");
                env.push(("BROWSER".into(), "false".into()));
                if codex {
                    env.push(("CODEX_HOME".into(), fresh.to_string_lossy().into_owned()));
                }
                (bin.clone(), args.to_vec(), env)
            })
        } else {
            let msb = find_msb(self.config.msb_bin.as_deref())
                .filter(|p| p.is_file())
                .ok_or_else(|| RpcErr::refused("the microsandbox runtime is not set up"))?;
            let run = VmRun {
                msb,
                name: vm_name(&card.bot_id),
                cwd: GUEST_HOME.into(),
                mounts: vec![],
                git_user: None,
                claude_token: None,
                state: None,
            };
            Box::new(move |program: &str, args: &[String], tty: bool| {
                run.command(program, args, &[("BROWSER".into(), "false".into())], tty)
            })
        };
        if sandboxed && harness == "codex" {
            let _ = std::fs::remove_dir_all(&fresh);
            std::fs::create_dir_all(&fresh).map_err(RpcErr::internal)?;
        }
        // Claude Code: one long-lived token for every VM on this host (`vm_token.rs`), and for
        // sandboxed agents on the sign-in their turn ran on.
        if program == "claude" {
            let exec = launch("claude", &["setup-token".into()], true);
            let (tx, codes) = tokio::sync::mpsc::channel::<String>(4);
            signins().get_or_insert_with(Default::default).insert(card.id.clone(), tx);
            let (d, card) = (self.clone(), card.clone());
            let signin = if sandboxed { signin_id } else { String::new() };
            tokio::spawn(async move {
                let worked = d.vm_setup_token(&card, exec, codes, SIGNIN_TIMEOUT, &signin).await;
                d.vm_signin_done(&card, worked);
            });
            return Ok(());
        }
        // No browser inside: the CLI prints the page instead.
        let (p, a, e) = launch(program, &args, false);
        let mut child = Command::new(p)
            .args(a)
            .env_clear()
            .envs(e)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .map_err(|e| RpcErr::internal(format!("could not start the sign-in: {e}")))?;
        let (tx, mut codes) = tokio::sync::mpsc::channel::<String>(4);
        signins().get_or_insert_with(Default::default).insert(card.id.clone(), tx);

        // Each line of output: the page, Codex's code, or Claude Code asking for one.
        // Claude Code always takes a pasted code once it gave the page (its prompt for one ends
        // without a line break, so it isn't waited for).
        let pastes = program == "claude";
        let show = {
            let d = self.clone();
            let card = card.clone();
            move |line: String| {
                let line = plain(&line);
                let url = crate::signin::find_url(&line);
                let code = device_code(&line);
                let paste = pastes && url.is_some();
                if url.is_none() && code.is_none() && !paste {
                    return;
                }
                let id = card.id.clone();
                let _ = d.edit_blocks(&card.chat_id, &card.message_id, move |b| {
                    if let bosun_proto::Block::SignIn { card_id, url: u, user_code, paste: p, .. } = b
                        && *card_id == id
                    {
                        if let Some(url) = &url
                            && u.is_empty()
                        {
                            *u = url.clone();
                        }
                        if let Some(code) = &code {
                            *user_code = code.clone();
                        }
                        *p |= paste;
                    }
                });
            }
        };
        let watch = |out: Option<Box<dyn tokio::io::AsyncRead + Unpin + Send>>| {
            let show = show.clone();
            tokio::spawn(async move {
                use tokio::io::AsyncBufReadExt;
                let Some(out) = out else { return };
                let mut lines = tokio::io::BufReader::new(out).lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    show(line);
                }
            });
        };
        watch(child.stdout.take().map(|o| Box::new(o) as _));
        watch(child.stderr.take().map(|o| Box::new(o) as _));

        let d = self.clone();
        let card = card.clone();
        tokio::spawn(async move {
            use tokio::io::AsyncWriteExt;
            let mut stdin = child.stdin.take();
            let deadline = tokio::time::sleep(SIGNIN_TIMEOUT);
            tokio::pin!(deadline);
            let worked = loop {
                tokio::select! {
                    status = child.wait() => break status.is_ok_and(|s| s.success()),
                    Some(code) = codes.recv() => {
                        if let Some(s) = stdin.as_mut() {
                            let _ = s.write_all(format!("{code}\n").as_bytes()).await;
                            let _ = s.flush().await;
                        }
                    }
                    _ = d.shutdown.cancelled() => { let _ = child.kill().await; break false; }
                    _ = &mut deadline => { let _ = child.kill().await; break false; }
                }
            };
            let worked = worked && (!sandboxed || d.sandbox_signin_keep(&card.bot_id, &fresh));
            if sandboxed {
                let _ = std::fs::remove_dir_all(&fresh);
            }
            d.vm_signin_done(&card, worked);
        });
        Ok(())
    }

    /// A sign-in in a VM ended: the card says how, and the turn that waits on it goes on.
    fn vm_signin_done(&self, card: &crate::db::Card, worked: bool) {
        if let Some(map) = signins().as_mut() {
            map.remove(&card.id);
        }
        let heard = if worked { "signed_in" } else { "failed" };
        if let Ok(c) = self.db.card(&card.id) {
            let _ = self.set_card_block(&c, heard);
        }
        if let Some(tx) = crate::lock(&self.turns.waiters).remove(&card.id) {
            let _ = tx.send(heard.to_string());
        }
    }

    /// The code Claude Code's sign-in page showed, pasted on the card of a sign-in in a VM.
    pub fn vm_signin_code(&self, card_id: &str, code: &str) -> RpcResult<()> {
        let code = code.trim();
        if code.is_empty() || code.len() > 500 || code.chars().any(char::is_whitespace) {
            return Err(RpcErr::invalid("paste the code the sign-in page showed"));
        }
        let tx = signins()
            .as_ref()
            .and_then(|m| m.get(card_id).cloned())
            .ok_or_else(|| RpcErr::refused("this sign-in is no longer waiting for a code"))?;
        tx.try_send(code.to_string()).map_err(|_| RpcErr::refused("this sign-in is no longer waiting"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mcp_servers_in_a_vm_are_the_ones_that_work_there() {
        let m = |name: &str, command: &str, url: &str| bosun_proto::McpServer {
            name: name.into(),
            command: command.into(),
            url: url.into(),
            enabled: true,
            headers: vec![],
            env: vec![],
            oauth: String::new(),
        };
        let mounts = vec![PathBuf::from("/Users/me/proj")];
        let out = mcp_in_vm(
            vec![
                m("sculta", "npx -y -p sculta-3d sculta-mcp", ""),
                m("blender", "/Users/me/.local/bin/uvx mcp-for-blender", ""),
                m("tool", "/Users/me/proj/bin/server --stdio", ""),
                m("dc", "npx -y @wonderwhy-er/desktop-commander", ""),
                m("Desktop Commander", "node /x/index.js", ""),
                m("python", "python3 -m server", ""),
                m("nurb", "", "http://127.0.0.1:7373/mcp"),
                m("proxied", "", "http://127.0.0.1:4100/mcp-ext/tok/proxied"),
                m("remote", "", "https://mcp.example.com/sse"),
            ],
            4100,
            "tok",
            &mounts,
        );
        let got: Vec<(&str, &str)> = out.iter().map(|m| (m.name.as_str(), m.url.as_str())).collect();
        assert_eq!(
            got,
            vec![
                ("sculta", ""),
                ("tool", ""),
                ("nurb", "http://host.microsandbox.internal:4100/mcp-ext/tok/nurb"),
                ("proxied", "http://host.microsandbox.internal:4100/mcp-ext/tok/proxied"),
                ("remote", "https://mcp.example.com/sse"),
            ]
        );
    }

    #[test]
    fn the_install_script_is_valid_shell() {
        let out = std::process::Command::new("sh").args(["-n", "-c", INSTALL]).output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        assert!(INSTALL.contains("apt-get update -qq; "), "{INSTALL}");
    }

    #[test]
    fn exec_passes_what_the_vm_can_use() {
        let run = VmRun {
            msb: "/x/msb".into(),
            name: "bosun-bot-1".into(),
            cwd: "/p/repo".into(),
            mounts: vec!["/p/repo".into(), "/h/bots/b1".into()],
            git_user: Some(("Owner".into(), "o@example.invalid".into())),
            claude_token: Some("sk-ant-oat01-secret".into()),
            state: None,
        };
        let set = vec![
            ("CLAUDE_CONFIG_DIR".into(), "/Users/o/.claude".into()),
            ("BOSUN_WORKER_HOOK".into(), "http://127.0.0.1:4100/hook/w1".into()),
            ("BOSUN_PI_CONFIG".into(), "/h/bots/b1/pi.json".into()),
            ("PATH".into(), "/opt/homebrew/bin".into()),
        ];
        let (p, a, e) = run.command(
            "/opt/homebrew/bin/claude",
            &["--mcp-config".into(), "http://localhost:4100/mcp".into()],
            &set,
            false,
        );
        assert_eq!(p, "/x/msb");
        // The shared token goes by name, its value only in msb's own environment.
        assert!(a.windows(2).any(|w| w == ["-e", "CLAUDE_CODE_OAUTH_TOKEN"]), "{a:?}");
        assert!(!a.join(" ").contains("sk-ant-oat01-secret"));
        assert!(e.contains(&("CLAUDE_CODE_OAUTH_TOKEN".into(), "sk-ant-oat01-secret".into())));
        assert_eq!(&a[..6], &["exec", "bosun-bot-1", "--stream", "-w", "/p/repo", "-e"]);
        let joined = a.join(" ");
        // Every variable goes by name; its value is only in msb's own environment.
        let val = |k: &str| e.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
        assert!(a.windows(2).any(|w| w == ["-e", "CLAUDE_CONFIG_DIR"]), "{joined}");
        assert_eq!(val("CLAUDE_CONFIG_DIR"), Some("/bosun-state/claude"));
        assert!(!joined.contains("/Users/o/.claude") && !joined.contains("/bosun-state/claude"), "{joined}");
        assert_eq!(val("BOSUN_WORKER_HOOK"), Some("http://host.microsandbox.internal:4100/hook/w1"));
        assert_eq!(val("BOSUN_PI_CONFIG"), Some("/h/bots/b1/pi.json"));
        assert_eq!(val("GIT_AUTHOR_EMAIL"), Some("o@example.invalid"));
        // The names msb runs with go by value: inside they are the VM's own.
        assert!(joined.contains("-e HOME=/root") && joined.contains("-e PATH=/usr/local/sbin"), "{joined}");
        assert!(!joined.contains("homebrew/bin "), "{joined}");
        assert!(
            joined.ends_with("-- claude --mcp-config http://host.microsandbox.internal:4100/mcp"),
            "{joined}"
        );
    }

    #[test]
    fn with_a_state_folder_no_value_is_in_msbs_environment() {
        let dir = tempfile::tempdir().unwrap();
        let run = VmRun {
            msb: "/x/msb".into(),
            name: "bosun-bot-1".into(),
            cwd: "/p/repo".into(),
            mounts: vec!["/p/repo".into()],
            git_user: None,
            claude_token: Some("sk-ant-oat01-it's".into()),
            state: Some(dir.path().to_path_buf()),
        };
        let set = vec![("OPENROUTER_API_KEY".into(), "sk-or-secret".into())];
        let (_, a, e) = run.command("/opt/homebrew/bin/claude", &["-p".into()], &set, false);
        let joined = a.join(" ");
        assert!(!joined.contains("secret") && !joined.contains("oat01"), "{joined}");
        assert!(!e.iter().any(|(k, v)| k == "CLAUDE_CODE_OAUTH_TOKEN" || v.contains("secret")), "{e:?}");
        assert!(!a.windows(2).any(|w| w == ["-e", "OPENROUTER_API_KEY"]), "{joined}");
        assert!(joined.contains("-e BOSUN_ENV_FILE=/bosun-state/.env-"), "{joined}");
        assert!(joined.ends_with("exec \"$0\" \"$@\" claude -p"), "{joined}");
        let file = std::fs::read_dir(dir.path()).unwrap().next().unwrap().unwrap().path();
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
        // The file, sourced by a shell, gives the values back as they were.
        let out = std::process::Command::new("sh")
            .args(["-c", ". \"$0\" && printf '%s|%s' \"$CLAUDE_CODE_OAUTH_TOKEN\" \"$OPENROUTER_API_KEY\""])
            .arg(&file)
            .output()
            .unwrap();
        assert_eq!(String::from_utf8_lossy(&out.stdout), "sk-ant-oat01-it's|sk-or-secret");
    }

    #[test]
    fn the_vm_gets_its_folders_and_only_the_daemons_port() {
        let a = create_args(
            "bosun-b",
            &["/p/repo".into()],
            &["/h/library".into()],
            &["/p/repo".into()],
            Path::new("/h/vm/b/state"),
            4100,
            &[],
            DEFAULT_SIZE,
        );
        let j = a.join(" ");
        assert!(j.starts_with("create debian:trixie-slim --name bosun-b --replace -q -c 2 -m 2048 "), "{j}");
        assert!(j.contains("--mount-dir /p/repo:/p/repo "), "{j}");
        assert!(j.contains("--mount-dir /h/library:/h/library:ro"), "{j}");
        // Its .git a mount of its own, hooks and config read only, after the repo itself.
        assert!(
            j.contains(
                "--mount-dir /p/repo/.git:/p/repo/.git --mount-dir /p/repo/.git/hooks:/p/repo/.git/hooks:ro \
                 --mount-file /p/repo/.git/config:/p/repo/.git/config:ro"
            ),
            "{j}"
        );
        assert!(j.find("/p/repo:/p/repo").unwrap() < j.find("/p/repo/.git:").unwrap(), "{j}");
        assert!(j.contains("--mount-dir /h/vm/b/state:/bosun-state:uid=0,gid=0"), "{j}");
        assert!(j.contains("--net-default-egress deny"), "{j}");
        assert!(j.ends_with("--net-rule allow@dns,allow@host:tcp:4100,allow@public"), "{j}");
        let a = create_args("bosun-b", &[], &[], &[], Path::new("/r"), 1, &["github.com".into()], (4, 4096));
        assert!(a.join(" ").contains(" -c 4 -m 4096 "), "{a:?}");
        assert!(a.last().unwrap().ends_with("allow@github.com:tcp,allow@*.github.com:tcp"), "{a:?}");
    }

    #[test]
    fn sign_in_output_is_read() {
        assert_eq!(plain("\u{1b}[94m130B-UGT3Z\u{1b}[0m"), "130B-UGT3Z");
        assert_eq!(device_code("130B-UGT3Z").as_deref(), Some("130B-UGT3Z"));
        assert!(device_code("well-known").is_none() && device_code("https://x-y").is_none());
    }

    #[test]
    fn repos_among_the_folders_are_found_and_get_a_hooks_folder() {
        let d = std::env::temp_dir().join(format!("bosun-vm-{}", uuid::Uuid::new_v4().simple()));
        let (repo, plain, wt) = (d.join("repo"), d.join("plain"), d.join("wt"));
        for p in [&repo, &plain, &wt] {
            std::fs::create_dir_all(p).unwrap();
        }
        std::fs::create_dir_all(repo.join(".git")).unwrap();
        std::fs::write(repo.join(".git/config"), "[core]\n").unwrap();
        // A worktree's .git is a file: git on this machine checks where it leads instead.
        std::fs::write(wt.join(".git"), "gitdir: /elsewhere\n").unwrap();
        assert_eq!(repos_in(&[repo.clone(), plain, wt]), vec![repo.clone()]);
        assert!(repo.join(".git/hooks").is_dir());
        let _ = std::fs::remove_dir_all(&d);
    }

    /// A step that hangs is stopped at its limit, its program killed.
    #[tokio::test]
    async fn a_hung_step_is_given_up_and_killed() {
        let d = std::env::temp_dir().join(format!("bosun-vm-hang-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&d).unwrap();
        let marker = d.join("still-running");
        let mut cmd = Command::new("sh");
        cmd.arg("-c").arg(format!("sleep 2; touch {}", marker.display()));
        let started = std::time::Instant::now();
        let e = bounded(cmd, std::time::Duration::from_millis(200)).await.unwrap_err();
        assert!(e.contains("longer than"), "{e}");
        assert!(started.elapsed() < std::time::Duration::from_secs(1));
        tokio::time::sleep(std::time::Duration::from_secs(3)).await;
        assert!(!marker.exists(), "the stopped step went on");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[tokio::test]
    async fn each_vm_has_its_own_lock() {
        let (a, b) = (vm_lock("bosun-a"), vm_lock("bosun-b"));
        let _held = a.lock().await;
        assert!(b.try_lock().is_ok(), "another VM waits for this one");
        assert!(vm_lock("bosun-a").try_lock().is_err());
    }
}
