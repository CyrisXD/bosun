//! Isolation: how a bot's agent is walled in. "Host" runs it as the owner. "Sandboxed" runs the
//! same CLI on this machine inside an OS sandbox: Seatbelt (`sandbox-exec`) on macOS, bubblewrap
//! on Linux. "Isolated VM" runs it in its own small virtual machine (see `vm`).
//!
//! A sandboxed agent:
//! - writes only to its working folder (a worktree, its project, its own folder), the turn's
//!   scratch folder, temp folders, package caches and its agent's own state, plus folders the
//!   owner adds;
//! - cannot write the repository's `.git/hooks` or `.git/config`, its agent's settings, hooks,
//!   commands or skills (they run later, outside the sandbox);
//! - cannot read SSH, cloud and package-registry keys, browser profiles, mail, the keychain files
//!   or Bosun's own data (other bots, the vault), except its own folders;
//! - starts with a clean environment (no `GITHUB_TOKEN`, `AWS_*` and the like from the daemon);
//! - reaches the network only through its egress gate (see `egress`): on macOS everything else
//!   but this machine is refused by the kernel; on Linux it has a network of its own with only
//!   its gate and the daemon's port carried in (see `netrelay`), so everything else is too.
//!
//! macOS refuses a sandbox inside a sandbox, so harnesses with their own (Codex, Claude Code's
//! optional one) turn theirs off when Bosun's is on.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use bosun_proto::{Bot, IsolationSupport};

use crate::Daemon;
use crate::egress::{self, Gate, Policy};
use crate::error::{RpcErr, RpcResult};

pub const HOST: &str = "";
pub const SANDBOXED: &str = "sandboxed";
pub const VM: &str = "vm";
pub const LEVELS: &[&str] = &[HOST, SANDBOXED, VM];

/// Environment variables a sandboxed agent keeps from the daemon's own.
const KEEP_ENV: &[&str] = &["PATH", "HOME", "USER", "LOGNAME", "SHELL", "LANG", "TERM", "TMPDIR", "TZ"];

/// Under the home folder: keys and private data no agent needs.
const SECRET_PATHS: &[&str] = &[
    ".ssh",
    ".gnupg",
    ".aws",
    ".azure",
    ".kube",
    ".docker",
    ".netrc",
    ".npmrc",
    ".pypirc",
    ".git-credentials",
    ".config/gh",
    ".config/gcloud",
    ".config/hub",
    ".terraform.d",
    "Library/Keychains",
    "Library/Cookies",
    "Library/Mail",
    "Library/Messages",
    "Library/Safari",
    "Library/Application Support/Bosun",
    "Library/Application Support/Google/Chrome",
    "Library/Application Support/BraveSoftware",
    "Library/Application Support/Firefox",
    "Library/Application Support/Microsoft Edge",
    "Library/Application Support/Arc",
    ".config/google-chrome",
    ".config/chromium",
    ".mozilla",
];

/// Under the home folder: caches package managers and build tools write.
const CACHE_PATHS: &[&str] = &[
    ".cache",
    "Library/Caches",
    ".npm",
    ".pnpm-store",
    "Library/pnpm",
    ".bun/install/cache",
    ".yarn",
    ".cargo/registry",
    ".cargo/git",
    "go/pkg",
    ".gradle/caches",
    ".m2/repository",
];

/// Under the home folder: where app builds keep their work (Xcode, SwiftPM, Gradle, Android's
/// debug key), so a sandboxed agent can build an iOS or Android app.
const BUILD_PATHS: &[&str] = &[
    "Library/Developer/Xcode/DerivedData",
    "Library/org.swift.swiftpm",
    ".swiftpm",
    ".gradle/wrapper",
    ".gradle/native",
    ".gradle/daemon",
    ".android",
];

/// Under the home folder, what a sandboxed agent may write besides its own folders.
fn home_writes(home: &Path) -> Vec<PathBuf> {
    CACHE_PATHS.iter().chain(BUILD_PATHS).map(|p| home.join(p)).collect()
}

/// Swift runs macro plugins in a sandbox of its own, and a sandbox cannot start inside the one
/// Bosun puts the agent in: SwiftUI's `@State` then fails to build. Xcode applies this file to
/// every build, so the compiler leaves its inner sandbox off; the agent's own wall still holds.
const XCODE_CONFIG: &str = "// Bosun: Swift macros cannot sandbox themselves inside the agent's sandbox.\n\
OTHER_SWIFT_FLAGS = $(inherited) -disable-sandbox\n";

/// The file above, written once into the temp folder (which the agent can read).
fn xcode_config() -> Option<PathBuf> {
    static FILE: std::sync::OnceLock<Option<PathBuf>> = std::sync::OnceLock::new();
    FILE.get_or_init(|| {
        let file = std::env::temp_dir().join("bosun-sandboxed.xcconfig");
        std::fs::write(&file, XCODE_CONFIG).ok().map(|_| file)
    })
    .clone()
}

/// A program, its arguments and its whole environment.
pub type Launch = (String, Vec<String>, Vec<(String, String)>);

/// The wall around one sandboxed run.
#[derive(Debug, Clone)]
pub struct Fence {
    /// Broad areas it may write (temp, caches, its agent's state): never inside a hidden folder.
    pub write: Vec<PathBuf>,
    /// May not read or write.
    pub hide: Vec<PathBuf>,
    /// Its own folders (working folder, scratch, its bot folder): readable and writable even
    /// inside a hidden folder.
    pub own: Vec<PathBuf>,
    /// May read even inside a hidden folder (its memory, its skills).
    pub read: Vec<PathBuf>,
    /// May not write, even inside a folder it may write.
    pub lock: Vec<PathBuf>,
    /// `~/.claude.json` and its backups: Claude Code rewrites them, under this prefix.
    pub write_prefix: Vec<PathBuf>,
    /// Its only way out to the network. Kept alive as long as the fence.
    pub gate: Option<Arc<Gate>>,
    /// Linux: the network of its own, with only these ports of this machine carried in, by
    /// `bosund` (the program) as the relay inside.
    pub relay: Option<(Arc<crate::netrelay::HostRelay>, PathBuf)>,
    /// Isolated VM: the run goes into the bot's VM instead, and none of the above applies.
    pub vm: Option<crate::vm::VmRun>,
}

impl Fence {
    /// The fence of a run in a VM.
    pub fn vm(run: crate::vm::VmRun) -> Self {
        Fence {
            write: vec![],
            hide: vec![],
            own: vec![],
            read: vec![],
            lock: vec![],
            write_prefix: vec![],
            gate: None,
            relay: None,
            vm: Some(run),
        }
    }

    /// What to run instead of `program args` with the harness's variables `set`: the program,
    /// its arguments and its whole environment. `tty`: it runs in a terminal (a worker).
    pub fn command(
        &self,
        program: &str,
        args: &[String],
        set: &[(String, String)],
        tty: bool,
    ) -> Result<Launch, String> {
        if let Some(vm) = &self.vm {
            return Ok(vm.command(program, args, set, tty));
        }
        let (p, a) = self.wrap(program, args)?;
        Ok((p, a, self.env(set)))
    }

    /// The command to run instead of `program args`.
    pub fn wrap(&self, program: &str, args: &[String]) -> Result<(String, Vec<String>), String> {
        if cfg!(target_os = "macos") {
            let mut out = vec!["-p".to_string(), self.seatbelt_profile(), program.to_string()];
            out.extend(args.iter().cloned());
            Ok(("/usr/bin/sandbox-exec".into(), out))
        } else if cfg!(target_os = "linux") {
            let bwrap = which("bwrap").ok_or(
                "Sandboxed needs bubblewrap on this machine: install the `bubblewrap` package, or pick Host.",
            )?;
            let mut out = self.bwrap_args();
            out.push("--".into());
            if let Some((relay, bin)) = &self.relay {
                out.push(bin.to_string_lossy().into());
                out.push("net-relay".into());
                out.extend(relay.args());
                out.push("--".into());
            }
            out.push(program.to_string());
            out.extend(args.iter().cloned());
            Ok((bwrap.to_string_lossy().into(), out))
        } else {
            Err("Sandboxed runs on macOS and Linux only.".into())
        }
    }

    /// The environment a sandboxed agent starts with: a few plain variables from the daemon,
    /// then `set` (what the harness itself sets for the run), then the gate as the proxy.
    pub fn env(&self, set: &[(String, String)]) -> Vec<(String, String)> {
        let mut env: Vec<(String, String)> = std::env::vars()
            .filter(|(k, _)| KEEP_ENV.contains(&k.as_str()) || k.starts_with("LC_"))
            .collect();
        if cfg!(target_os = "macos")
            && self.vm.is_none()
            && let Some(file) = xcode_config()
        {
            env.push(("XCODE_XCCONFIG_FILE".into(), file.display().to_string()));
        }
        for (k, v) in set {
            env.retain(|(key, _)| key != k);
            env.push((k.clone(), v.clone()));
        }
        let Some(gate) = &self.gate else { return env };
        let url = gate.url();
        for k in ["HTTPS_PROXY", "HTTP_PROXY", "ALL_PROXY", "https_proxy", "http_proxy", "all_proxy"] {
            env.retain(|(key, _)| key != k);
            env.push((k.into(), url.clone()));
        }
        for k in ["NO_PROXY", "no_proxy"] {
            env.retain(|(key, _)| key != k);
            env.push((k.into(), "localhost,127.0.0.1,::1".into()));
        }
        env
    }

    /// Turn a command the harness built into the same command inside the fence. Call it after
    /// the program, arguments and environment are set, before the folder and pipes.
    pub fn apply(&self, cmd: &mut tokio::process::Command) -> Result<(), String> {
        let std = cmd.as_std();
        let program = std.get_program().to_string_lossy().to_string();
        let args: Vec<String> = std.get_args().map(|a| a.to_string_lossy().to_string()).collect();
        let set: Vec<(String, String)> = std
            .get_envs()
            .filter_map(|(k, v)| Some((k.to_string_lossy().to_string(), v?.to_string_lossy().to_string())))
            .collect();
        let removed: Vec<String> = std
            .get_envs()
            .filter(|(_, v)| v.is_none())
            .map(|(k, _)| k.to_string_lossy().to_string())
            .collect();
        let cwd = std.get_current_dir().map(Path::to_path_buf);
        let (program, args, env) = self.command(&program, &args, &set, false)?;
        let mut fenced = tokio::process::Command::new(program);
        fenced.args(args).env_clear();
        for (k, v) in env {
            if !removed.contains(&k) {
                fenced.env(k, v);
            }
        }
        if let Some(dir) = cwd {
            fenced.current_dir(dir);
        }
        *cmd = fenced;
        Ok(())
    }

    fn seatbelt_profile(&self) -> String {
        let rules = |verb: &str, op: &str, paths: &[PathBuf]| -> String {
            if paths.is_empty() {
                return String::new();
            }
            let list: Vec<String> = paths.iter().map(|p| format!("(subpath {})", sb_str(p))).collect();
            format!("({verb} {op} {})\n", list.join(" "))
        };
        let prefixes: Vec<String> = self
            .write_prefix
            .iter()
            .map(|p| format!("(regex #\"^{}\")", regex_escape(&p.to_string_lossy())))
            .collect();
        let mut p = String::from(
            "(version 1)\n(deny default)\n\
             (allow process-exec process-fork)\n\
             (allow signal (target same-sandbox))\n\
             (allow sysctl-read user-preference-read)\n\
             (allow mach-lookup mach-register)\n\
             (allow ipc-posix-shm* ipc-posix-sem*)\n\
             (allow iokit-open file-ioctl pseudo-tty system-socket)\n\
             (allow file-read*)\n",
        );
        // Later rules win: broad areas, then hidden ones over them, then its own over those.
        p += &rules("allow", "file-write*", &self.write);
        p += "(allow file-write* (subpath \"/dev\"))\n";
        p += &rules("deny", "file-read* file-write*", &self.hide);
        p += &rules("allow", "file-read*", &self.read);
        p += &rules("allow", "file-read* file-write*", &self.own);
        if !prefixes.is_empty() {
            p += &format!("(allow file-read* file-write* {})\n", prefixes.join(" "));
        }
        p += &rules("deny", "file-write*", &self.lock);
        // This machine only: the gate, Bosun's own MCP and API ports, servers the agent starts.
        // Everything else goes through the gate. Name lookups for local names go to
        // mDNSResponder.
        p += "(allow network-bind network-inbound (local ip \"localhost:*\"))\n\
              (allow network-outbound (remote ip \"localhost:*\"))\n\
              (allow network-outbound (literal \"/private/var/run/mDNSResponder\"))\n";
        p
    }

    fn bwrap_args(&self) -> Vec<String> {
        let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        let mut a = s(&[
            "--die-with-parent",
            "--new-session",
            "--unshare-pid",
            "--unshare-ipc",
            "--unshare-uts",
            "--unshare-cgroup-try",
        ]);
        if self.relay.is_some() {
            a.push("--unshare-net".into());
        }
        a.extend(s(&["--ro-bind", "/", "/", "--dev", "/dev", "--proc", "/proc"]));
        let path = |p: &PathBuf| p.to_string_lossy().to_string();
        // Later mounts sit on top: broad areas, hidden ones over them, then its own.
        for p in self.write.iter().filter(|p| p.exists()) {
            a.extend(["--bind".into(), path(p), path(p)]);
        }
        for p in self.hide.iter().filter(|p| p.exists()) {
            if p.is_dir() {
                a.extend(["--tmpfs".into(), path(p)]);
            } else {
                a.extend(["--ro-bind".into(), "/dev/null".into(), path(p)]);
            }
        }
        for p in self.read.iter().filter(|p| p.exists()) {
            a.extend(["--ro-bind".into(), path(p), path(p)]);
        }
        for p in self.own.iter().filter(|p| p.exists()) {
            a.extend(["--bind".into(), path(p), path(p)]);
        }
        for prefix in &self.write_prefix {
            if let (Some(dir), Some(name)) = (prefix.parent(), prefix.file_name())
                && let Ok(entries) = std::fs::read_dir(dir)
            {
                for e in entries.flatten() {
                    if e.file_name().to_string_lossy().starts_with(&*name.to_string_lossy()) {
                        let p = e.path();
                        a.extend(["--bind".into(), path(&p), path(&p)]);
                    }
                }
            }
        }
        for p in self.lock.iter().filter(|p| p.exists()) {
            a.extend(["--ro-bind".into(), path(p), path(p)]);
        }
        // A hidden folder is an empty one that cannot be written either (not a scratch area
        // whose writes vanish). Not recursive: its own folders mounted inside stay writable.
        for p in self.hide.iter().filter(|p| p.is_dir()) {
            a.extend(["--remount-ro".into(), path(p)]);
        }
        a
    }
}

/// A path as a Seatbelt string literal.
fn sb_str(p: &Path) -> String {
    format!("\"{}\"", p.to_string_lossy().replace('\\', "\\\\").replace('"', "\\\""))
}

fn regex_escape(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        if "\\.^$|?*+()[]{}\"".contains(c) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// The real path (Seatbelt matches real paths: `/private/tmp`, not `/tmp`). A path that does
/// not exist yet keeps its name under its parent's real path.
pub fn real(p: &Path) -> PathBuf {
    if let Ok(r) = std::fs::canonicalize(p) {
        return r;
    }
    match (p.parent(), p.file_name()) {
        (Some(parent), Some(name)) if parent != p => real(parent).join(name),
        _ => p.to_path_buf(),
    }
}

pub(crate) fn which(name: &str) -> Option<PathBuf> {
    std::env::var_os("PATH")?.to_str()?.split(':').map(|d| Path::new(d).join(name)).find(|p| p.is_file())
}

/// The git folder every worktree of `dir`'s repository shares, when `dir` is in one.
fn git_common_dir(dir: &Path) -> Option<PathBuf> {
    let out = std::process::Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["rev-parse", "--path-format=absolute", "--git-common-dir"])
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output()
        .ok()
        .filter(|o| o.status.success())?;
    let p = PathBuf::from(String::from_utf8_lossy(&out.stdout).trim());
    p.is_dir().then_some(p)
}

/// "~/x" → the home folder's x.
pub(crate) fn expand(home: &Path, s: &str) -> PathBuf {
    match s.trim().strip_prefix("~/") {
        Some(rest) => home.join(rest),
        None if s.trim() == "~" => home.to_path_buf(),
        None => PathBuf::from(s.trim()),
    }
}

/// What a run needs to know to build its fence.
pub struct RunPlace<'a> {
    pub cwd: &'a Path,
    pub scratch: &'a Path,
    /// Folders it may read without writing (its memory, its skills).
    pub read_dirs: &'a [PathBuf],
    /// The agent's own config folder, when not the default.
    pub account_dir: Option<&'a Path>,
    /// The chat and message a turn streams to, for a note while its VM is set up.
    pub note: Option<(&'a str, &'a str)>,
}

impl Daemon {
    /// What this machine can run.
    pub fn isolation_support(&self) -> IsolationSupport {
        let sandboxed = if cfg!(target_os = "macos") {
            (!Path::new("/usr/bin/sandbox-exec").exists())
                .then(|| "This Mac has no sandbox-exec.".to_string())
        } else if cfg!(target_os = "linux") {
            match which("bwrap") {
                None => Some("Install the `bubblewrap` package on this machine first.".into()),
                Some(_) if self.config.self_bin.is_none() => {
                    Some("this daemon does not know where its own program is.".into())
                }
                Some(b) => {
                    let ok = std::process::Command::new(b)
                        .args(["--ro-bind", "/", "/", "--unshare-pid", "--unshare-net", "true"])
                        .stdin(std::process::Stdio::null())
                        .stdout(std::process::Stdio::null())
                        .stderr(std::process::Stdio::null())
                        .status()
                        .is_ok_and(|s| s.success());
                    (!ok).then(|| {
                        "bubblewrap cannot start here (user namespaces are off, or this runs inside a container)."
                            .to_string()
                    })
                }
            }
        } else {
            Some("Sandboxed runs on macOS and Linux only.".into())
        };
        let vm = crate::vm::vm_unsupported(self.config.msb_bin.as_deref());
        let vm_setup = vm.as_deref() == Some(crate::vm::NEEDS_MSB) && self.config.msb_bin.is_none();
        IsolationSupport { sandboxed, vm, vm_setup }
    }

    /// The bot whose isolation a run follows: a project's workers follow its manager.
    pub fn isolation_of(&self, bot: &Bot) -> String {
        bot.settings.isolation.clone()
    }

    /// The fence for one run of `bot`'s agent, or `None` when it runs on the host. Refuses a
    /// level this machine cannot run, rather than running it unwalled.
    pub async fn fence_for(&self, bot: &Bot, place: RunPlace<'_>) -> RpcResult<Option<Fence>> {
        match self.isolation_of(bot).as_str() {
            HOST => return Ok(None),
            SANDBOXED => {}
            VM => return self.vm_fence(bot, &place).await.map(Some),
            other => return Err(RpcErr::invalid(format!("unknown isolation {other:?}"))),
        }
        if let Some(why) = self.isolation_support().sandboxed {
            return Err(RpcErr::refused(format!("This agent is set to Sandboxed, but {why}")));
        }
        let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/"));
        let _ = std::fs::create_dir_all(place.scratch);
        let bot_dir = self.config.home.join("bots").join(&bot.id);
        let claude_dir = place
            .account_dir
            .map(Path::to_path_buf)
            .or_else(|| self.config.claude_config_dir.clone())
            .unwrap_or_else(|| home.join(".claude"));
        let codex_dir =
            std::env::var_os("CODEX_HOME").map(PathBuf::from).unwrap_or_else(|| home.join(".codex"));

        let own = vec![place.cwd.to_path_buf(), place.scratch.to_path_buf(), bot_dir];
        let mut write = vec![];
        let temp = std::env::temp_dir();
        write.push(
            temp.parent()
                .filter(|p| p.starts_with("/var/folders") || p.starts_with("/private/var/folders"))
                .map(Path::to_path_buf)
                .unwrap_or(temp),
        );
        write.push(PathBuf::from("/tmp"));
        write.extend([claude_dir.clone(), codex_dir.clone(), home.join(".pi")]);
        write.extend(home_writes(&home));
        write.extend(
            bot.settings.allow_dirs.iter().filter(|d| !d.trim().is_empty()).map(|d| expand(&home, d)),
        );
        let git = git_common_dir(place.cwd);
        if let Some(g) = &git {
            write.push(g.clone());
        }

        let mut lock = vec![];
        for name in [
            "settings.json",
            "settings.local.json",
            "CLAUDE.md",
            "commands",
            "agents",
            "hooks",
            "skills",
            "plugins",
        ] {
            lock.push(claude_dir.join(name));
        }
        lock.extend([codex_dir.join("config.toml"), codex_dir.join("AGENTS.md")]);
        for g in git.iter().chain(std::iter::once(&place.cwd.join(".git"))) {
            lock.extend([g.join("hooks"), g.join("config")]);
        }
        lock.push(place.cwd.join(".claude/settings.local.json"));

        let mut hide: Vec<PathBuf> = SECRET_PATHS.iter().map(|p| home.join(p)).collect();
        hide.push(self.config.home.clone());

        let read = place.read_dirs.to_vec();

        let gate = egress::start(Policy::new(&bot.settings.allow_sites))
            .await
            .map_err(|e| RpcErr::internal(format!("could not start the network gate: {e}")))?;
        // Linux: a network of its own; the gate and the daemon's port are carried in. The sockets
        // sit in /tmp, which it can see (and short enough for a socket's path).
        let relay = match (cfg!(target_os = "linux"), &self.config.self_bin) {
            (true, Some(bin)) => {
                let relay = crate::netrelay::start(Path::new("/tmp"), &[gate.addr.port(), self.port()])
                    .await
                    .map_err(|e| RpcErr::internal(format!("could not start the network relay: {e}")))?;
                Some((Arc::new(relay), bin.clone()))
            }
            _ => None,
        };
        let norm = |v: Vec<PathBuf>| {
            let mut v: Vec<PathBuf> = v.iter().map(|p| real(p)).collect();
            v.sort();
            v.dedup();
            v
        };
        Ok(Some(Fence {
            write: norm(write),
            hide: norm(hide),
            own: norm(own),
            read: norm(read),
            lock: norm(lock),
            write_prefix: vec![real(&home).join(".claude.json")],
            gate: Some(Arc::new(gate)),
            relay,
            vm: None,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn fence(root: &Path) -> Fence {
        Fence {
            // A broad area around a hidden one: the hidden one still wins.
            write: vec![root.join("work"), root.join("home/.bosun")],
            hide: vec![root.join("home/.ssh"), root.join("home/.bosun")],
            own: vec![root.join("home/.bosun/bots/b1")],
            read: vec![],
            lock: vec![root.join("work/.git/hooks")],
            write_prefix: vec![root.join("home/.claude.json")],
            gate: Some(Arc::new(egress::start(Policy::default()).await.unwrap())),
            relay: None,
            vm: None,
        }
    }

    #[test]
    fn regex_and_strings_are_escaped() {
        assert_eq!(regex_escape("/a/.claude.json"), "/a/\\.claude\\.json");
        assert_eq!(sb_str(Path::new("/a \"b\"")), "\"/a \\\"b\\\"\"");
        assert_eq!(expand(Path::new("/h"), "~/x"), PathBuf::from("/h/x"));
        assert_eq!(expand(Path::new("/h"), "/y"), PathBuf::from("/y"));
    }

    #[tokio::test]
    async fn the_environment_is_clean_and_points_at_the_gate() {
        let dir = tempdir();
        let f = fence(&dir).await;
        // SAFETY: tests in this module do not read this variable from other threads.
        unsafe { std::env::set_var("GITHUB_TOKEN", "ghp_secret") };
        let env = f.env(&[("CLAUDE_CONFIG_DIR".into(), "/c".into())]);
        let get = |k: &str| env.iter().find(|(key, _)| key == k).map(|(_, v)| v.clone());
        assert_eq!(get("GITHUB_TOKEN"), None);
        assert_eq!(get("CLAUDE_CONFIG_DIR").as_deref(), Some("/c"));
        assert_eq!(get("HTTPS_PROXY"), Some(f.gate.as_ref().unwrap().url()));
        assert!(get("PATH").is_some());
    }

    #[cfg(target_os = "macos")]
    #[tokio::test]
    async fn seatbelt_walls_in_files_and_network() {
        let root = real(&tempdir());
        for d in ["work/.git", "home/.ssh", "home/.bosun/bots/b1", "home/.bosun/vault"] {
            std::fs::create_dir_all(root.join(d)).unwrap();
        }
        std::fs::write(root.join("home/.ssh/id"), "secret").unwrap();
        std::fs::write(root.join("home/.bosun/vault/k"), "secret").unwrap();
        std::fs::write(root.join("home/.bosun/bots/b1/m"), "mine").unwrap();
        let f = fence(&root).await;
        let script = format!(
            "cat {r}/home/.ssh/id; cat {r}/home/.bosun/vault/k; cat {r}/home/.bosun/bots/b1/m; \
             echo ok > {r}/work/a && echo wrote; mkdir {r}/work/.git/hooks; echo x > {r}/home/x; echo z > {r}/home/.bosun/vault/z; echo own > {r}/home/.bosun/bots/b1/n; \
             echo y > {r}/home/.claude.json && echo prefix; \
             /usr/bin/curl -s -m 5 -o /dev/null --noproxy '*' http://1.1.1.1 || echo no-net",
            r = root.display()
        );
        let (program, args) = f.wrap("/bin/sh", &["-c".into(), script]).unwrap();
        let out = std::process::Command::new(program).args(args).output().unwrap();
        let text =
            format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
        assert!(!text.contains("secret"), "{text}");
        assert!(text.contains("mine") && text.contains("wrote") && text.contains("prefix"), "{text}");
        assert!(!root.join("work/.git/hooks").exists(), "{text}");
        assert!(!root.join("home/x").exists(), "{text}");
        assert!(!root.join("home/.bosun/vault/z").exists(), "{text}");
        assert!(root.join("home/.bosun/bots/b1/n").exists(), "{text}");
        assert!(text.contains("no-net"), "{text}");
    }

    /// A real Xcode build of an iOS app for the simulator, walled in as a sandboxed agent is: its
    /// project folder its own, the rest of the home read-only but for the build areas. Run with
    /// `BOSUN_SMOKE_XCODE=1`.
    #[cfg(target_os = "macos")]
    #[tokio::test]
    async fn smoke_a_sandboxed_agent_builds_an_ios_app() {
        if std::env::var("BOSUN_SMOKE_XCODE").as_deref() != Ok("1") {
            return;
        }
        let root = real(&tempdir());
        let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/ios-native");
        let work = root.join("app");
        let copied = std::process::Command::new("rsync")
            .args([
                "-a",
                "--exclude",
                "DerivedData",
                &format!("{}/", src.display()),
                &work.display().to_string(),
            ])
            .status()
            .unwrap();
        assert!(copied.success());
        let home = real(&PathBuf::from(std::env::var("HOME").unwrap()));
        let temp = std::env::temp_dir();
        let temp = temp
            .parent()
            .filter(|p| p.starts_with("/var/folders") || p.starts_with("/private/var/folders"))
            .map(Path::to_path_buf)
            .unwrap_or(temp);
        let mut write = vec![real(&temp), PathBuf::from("/private/tmp")];
        write.extend(home_writes(&home).iter().map(|p| real(p)));
        let f = Fence {
            write,
            hide: SECRET_PATHS.iter().map(|p| home.join(p)).collect(),
            own: vec![work.clone()],
            read: vec![],
            lock: vec![],
            write_prefix: vec![],
            gate: Some(Arc::new(egress::start(Policy::default()).await.unwrap())),
            relay: None,
            vm: None,
        };
        // As an agent would run it: no -derivedDataPath, so Xcode's own place in the home.
        let script = "xcodebuild -project BosunNative.xcodeproj -scheme BosunNative -configuration Debug \
             -sdk iphonesimulator -destination 'generic/platform=iOS Simulator' \
             CODE_SIGN_IDENTITY=- DEVELOPMENT_TEAM= -quiet build > build.log 2>&1; echo exit=$?; tail -30 build.log";
        let (program, args) = f.wrap("/bin/sh", &["-c".into(), script.into()]).unwrap();
        let out = std::process::Command::new(program)
            .args(args)
            .env_clear()
            .envs(f.env(&[]))
            .current_dir(&work)
            .output()
            .unwrap();
        let text =
            format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
        // Xcode's folder for this build sits in the home: take it away again.
        let derived = home.join("Library/Developer/Xcode/DerivedData");
        for d in std::fs::read_dir(&derived).into_iter().flatten().flatten() {
            let plist = std::fs::read(d.path().join("info.plist")).unwrap_or_default();
            if String::from_utf8_lossy(&plist).contains(&*root.file_name().unwrap().to_string_lossy()) {
                let _ = std::fs::remove_dir_all(d.path());
            }
        }
        let _ = std::fs::remove_dir_all(&root);
        assert!(text.contains("exit=0") && !text.contains("error:"), "{text}");
    }

    fn tempdir() -> PathBuf {
        let d = std::env::temp_dir().join(format!("bosun-fence-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }
}
