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
//! On macOS it also can't start a program outside the sandbox through LaunchServices (`open`) or
//! Apple events (`osascript` telling Finder or Terminal); launchd already refuses it.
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
    ".microsandbox",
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

/// Under the home folder: macOS's shared caches (the compiler's module cache and Xcode's own
/// live here). Package caches the owner's tools would later run code from are each bot's own
/// instead (`CACHE_ENV`), and the ones below in this folder stay read-only.
const CACHE_PATHS: &[&str] = &["Library/Caches"];

/// In `Library/Caches`: downloads that hold programs or packages the owner's tools run.
const CACHE_LOCKS: &[&str] = &[
    "Library/Caches/ms-playwright",
    "Library/Caches/pip",
    "Library/Caches/pypoetry",
    "Library/Caches/Homebrew",
    "Library/Caches/node-gyp",
    "Library/Caches/go-build",
    "Library/Caches/Yarn",
    "Library/Caches/deno",
    "Library/Caches/Cypress",
    "Library/Caches/electron",
    "Library/Caches/electron-builder",
    "Library/Caches/pnpm",
    "Library/Caches/CocoaPods",
    "Library/Caches/org.carthage.CarthageKit",
];

/// Package and build caches, each bot's own (in its folder's `cache`): the variable and the
/// folder in there. The owner's own (`~/.cargo/registry`, `~/.npm`, `~/.gradle`…) stay
/// read-only, so a change there can't run later in the owner's builds.
const CACHE_ENV: &[(&str, &str)] = &[
    ("XDG_CACHE_HOME", "xdg"),
    ("npm_config_cache", "npm"),
    ("npm_config_store_dir", "pnpm-store"),
    ("YARN_CACHE_FOLDER", "yarn"),
    ("BUN_INSTALL_CACHE_DIR", "bun"),
    ("CARGO_HOME", "cargo"),
    ("GOMODCACHE", "go/mod"),
    ("GOCACHE", "go/build"),
    ("GRADLE_USER_HOME", "gradle"),
    ("PIP_CACHE_DIR", "pip"),
    ("UV_CACHE_DIR", "uv"),
    ("POETRY_CACHE_DIR", "poetry"),
    ("COREPACK_HOME", "corepack"),
    ("DENO_DIR", "deno"),
    ("ANDROID_USER_HOME", "android"),
    ("ELECTRON_CACHE", "electron"),
    ("CYPRESS_CACHE_FOLDER", "cypress"),
    ("CP_HOME_DIR", "cocoapods"),
];

/// Under the home folder: where app builds keep their work (Xcode, SwiftPM), so a sandboxed
/// agent can build an iOS app.
const BUILD_PATHS: &[&str] =
    &["Library/Developer/Xcode/DerivedData", "Library/org.swift.swiftpm", ".swiftpm"];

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
        // A fresh file of its own name, renamed into place: a link planted at the name (the temp
        // folder is writable from the sandbox) is replaced, never written through.
        let file = std::env::temp_dir().join("bosun-sandboxed.xcconfig");
        let tmp = std::env::temp_dir();
        crate::safefs::write(&tmp, &file, XCODE_CONFIG.as_bytes()).ok().map(|_| file)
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
    /// May not be moved, removed or replaced, though what is inside may change (a repository's
    /// `.git`: moved away, a new one with hooks of the agent's own would take its place).
    pub pin: Vec<PathBuf>,
    /// May not read or write any file whose path starts with one of these (the owner's
    /// `~/.claude.json` and its backups beside it).
    pub hide_prefix: Vec<PathBuf>,
    /// Folders below which no new `.git` may be made (a nested repo's config can name programs
    /// that the owner's `git status` in the project runs). macOS only: on Linux the run is
    /// checked afterwards (`quarantine_nested_git`).
    pub no_nested_git: Vec<PathBuf>,
    /// Linux: when the last copy of the fence goes, new nested `.git`s are moved away.
    pub nested_watch: Option<Arc<NestedGitWatch>>,
    /// The bot's own package caches (`CACHE_ENV`).
    pub caches: Option<PathBuf>,
    /// Its only way out to the network. Kept alive as long as the fence.
    pub gate: Option<Arc<Gate>>,
    /// macOS: the file only this run's sandbox may read, which tells its processes apart from
    /// every other's when they present its tokens (see `callers`).
    pub mark: Option<Arc<crate::callers::Mark>>,
    /// The run's own scratch folder, where a token is handed over in a file (never in the
    /// environment or arguments, which other processes on a Mac can read).
    pub scratch: Option<PathBuf>,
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
            pin: vec![],
            hide_prefix: vec![],
            no_nested_git: vec![],
            nested_watch: None,
            caches: None,
            gate: None,
            mark: None,
            scratch: None,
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
        let (program, args, set) = self.token_by_file(program, args, set);
        let (p, a) = self.wrap(&program, &args)?;
        Ok((p, a, self.env(&set)))
    }

    /// Claude Code's setup token goes over in a file in the run's own scratch folder, which a
    /// small shell opens as descriptor 3 and removes before Claude Code starts
    /// (`CLAUDE_CODE_OAUTH_TOKEN_FILE_DESCRIPTOR`): the environment and arguments of a process
    /// can be read by others on a Mac, a file in the scratch folder by no other sandbox.
    fn token_by_file(
        &self,
        program: &str,
        args: &[String],
        set: &[(String, String)],
    ) -> (String, Vec<String>, Vec<(String, String)>) {
        const VAR: &str = "CLAUDE_CODE_OAUTH_TOKEN";
        let token = set.iter().find(|(k, _)| k == VAR).map(|(_, v)| v.clone());
        let (Some(token), Some(scratch)) = (token, &self.scratch) else {
            return (program.to_string(), args.to_vec(), set.to_vec());
        };
        let file = scratch.join(format!(".token-{}", uuid::Uuid::new_v4().simple()));
        let wrote = {
            use std::os::unix::fs::OpenOptionsExt;
            std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(&file)
                .and_then(|mut f| std::io::Write::write_all(&mut f, token.as_bytes()))
        };
        let mut set: Vec<(String, String)> = set.iter().filter(|(k, _)| k != VAR).cloned().collect();
        if wrote.is_err() {
            return (program.to_string(), args.to_vec(), set);
        }
        set.push((format!("{VAR}_FILE_DESCRIPTOR"), "3".into()));
        set.push(("BOSUN_TOKEN_FILE".into(), file.to_string_lossy().into_owned()));
        let mut a = vec![
            "-c".to_string(),
            "exec 3<\"$BOSUN_TOKEN_FILE\" && rm -f \"$BOSUN_TOKEN_FILE\" && unset BOSUN_TOKEN_FILE && exec \"$0\" \"$@\""
                .to_string(),
            program.to_string(),
        ];
        a.extend(args.iter().cloned());
        ("/bin/sh".into(), a, set)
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
        if let (Some(dir), None) = (&self.caches, &self.vm) {
            for (k, sub) in CACHE_ENV {
                env.push(((*k).into(), dir.join(sub).display().to_string()));
            }
            env.push(("MAVEN_OPTS".into(), format!("-Dmaven.repo.local={}", dir.join("m2").display())));
        }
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
            .hide_prefix
            .iter()
            .map(|p| format!("(regex #\"^{}\")", regex_escape(&p.to_string_lossy())))
            .collect();
        let mut p = String::from(
            "(version 1)\n(deny default)\n\
             (allow process-exec process-fork)\n\
             (allow signal (target same-sandbox))\n\
             (allow sysctl-read user-preference-read)\n\
             (allow mach-lookup mach-register)\n\
             (deny lsopen appleevent-send)\n\
             (deny mach-lookup (global-name \"com.apple.coreservices.appleevents\") \
               (global-name \"com.apple.coreservices.launchservicesd\") (global-name-prefix \"com.apple.lsd.\"))\n\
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
            p += &format!("(deny file-read* file-write* {})\n", prefixes.join(" "));
        }
        if let Some(m) = &self.mark {
            p += &format!("(allow file-read* (literal {}))\n", sb_str(&m.path));
        }
        p += &rules("deny", "file-write*", &self.lock);
        for d in &self.no_nested_git {
            p += &format!(
                "(deny file-write* (regex #\"^{}/.+/\\.git(/|$)\"))\n",
                regex_escape(&d.to_string_lossy())
            );
        }
        if !self.pin.is_empty() {
            let list: Vec<String> = self.pin.iter().map(|p| format!("(literal {})", sb_str(p))).collect();
            p += &format!("(deny file-write* {})\n", list.join(" "));
        }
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
        // Hidden files by prefix: an empty file over each (the folder they are in is read-only
        // here, so no new one can be made).
        for prefix in &self.hide_prefix {
            if let (Some(dir), Some(name)) = (prefix.parent(), prefix.file_name())
                && let Ok(entries) = std::fs::read_dir(dir)
            {
                for e in entries.flatten() {
                    if e.file_name().to_string_lossy().starts_with(&*name.to_string_lossy())
                        && e.file_type().is_ok_and(|t| !t.is_dir())
                    {
                        let p = e.path();
                        a.extend(["--ro-bind".into(), "/dev/null".into(), path(&p)]);
                    }
                }
            }
        }
        // A mount point can't be moved or removed: a folder is mounted on itself, writable, and a
        // file read-only. Before the locks, which sit on top (inside a pinned `.git`).
        for p in self.pin.iter().filter(|p| p.exists() && !self.lock.contains(p)) {
            let how = if p.is_dir() { "--bind" } else { "--ro-bind" };
            a.extend([how.into(), path(p), path(p)]);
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

/// A working folder's git: the folder every worktree shares, and this worktree's own.
struct GitDirs {
    common: PathBuf,
    own: PathBuf,
}

impl GitDirs {
    /// What git on this machine reads as settings or runs: hooks, config, and what ties a
    /// worktree to its repository (`commondir`, `gitdir`), so it can't be pointed elsewhere.
    fn locks(&self) -> Vec<PathBuf> {
        let mut v =
            vec![self.common.join("hooks"), self.common.join("config"), self.common.join("config.worktree")];
        if self.own != self.common {
            v.extend(["commondir", "gitdir", "config.worktree"].map(|n| self.own.join(n)));
        }
        v
    }
}

/// The git folders of the repository `dir` is in, when it is in one.
fn git_dirs(dir: &Path) -> Option<GitDirs> {
    let out = std::process::Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["rev-parse", "--path-format=absolute", "--git-common-dir", "--absolute-git-dir"])
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output()
        .ok()
        .filter(|o| o.status.success())?;
    let text = String::from_utf8_lossy(&out.stdout);
    let mut lines = text.lines().map(|l| PathBuf::from(l.trim()));
    let (common, own) = (lines.next()?, lines.next()?);
    (common.is_dir() && own.is_dir()).then_some(GitDirs { common, own })
}

/// Where each agent keeps its settings and sign-ins for one run. A Bosun-made account replaces
/// the folder of its own harness only: Claude Code's, Codex's (`CODEX_HOME`) or Pi's agent folder.
struct AgentDirs {
    claude: PathBuf,
    codex: PathBuf,
    /// Pi's agent folder (`~/.pi/agent`), and what the run may write around it (`~/.pi`).
    pi: PathBuf,
    pi_root: PathBuf,
}

impl AgentDirs {
    fn new(home: &Path, claude_default: Option<&Path>, harness: &str, account: Option<&Path>) -> Self {
        let mut d = AgentDirs {
            claude: claude_default.map(Path::to_path_buf).unwrap_or_else(|| home.join(".claude")),
            codex: std::env::var_os("CODEX_HOME").map(PathBuf::from).unwrap_or_else(|| home.join(".codex")),
            pi: home.join(".pi/agent"),
            pi_root: home.join(".pi"),
        };
        if let Some(a) = account {
            match harness {
                "codex" => d.codex = a.to_path_buf(),
                "pi" => (d.pi, d.pi_root) = (a.to_path_buf(), a.to_path_buf()),
                _ => d.claude = a.to_path_buf(),
            }
        }
        d
    }

    /// The folder of the harness that runs.
    fn used(&self, harness: &str) -> PathBuf {
        match harness {
            "codex" => self.codex.clone(),
            "pi" => self.pi.clone(),
            _ => self.claude.clone(),
        }
    }

    /// What each agent reads later as settings, instructions or code to run (outside the
    /// sandbox, in the owner's own runs): settings, hooks, commands, skills, extensions, MCP
    /// servers (Claude Code keeps those in `.claude.json`).
    fn locks(&self, home: &Path) -> Vec<PathBuf> {
        let mut v: Vec<PathBuf> = [
            "settings.json",
            "settings.local.json",
            "CLAUDE.md",
            "commands",
            "agents",
            "hooks",
            "skills",
            "plugins",
            "output-styles",
            ".claude.json",
            // An npm install of Claude Code kept in its folder: the program itself.
            "local",
        ]
        .iter()
        .map(|n| self.claude.join(n))
        .collect();
        v.push(home.join(".claude.json"));
        v.extend(
            [
                "config.toml",
                "AGENTS.md",
                "AGENTS.override.md",
                "hooks.json",
                "hooks",
                "rules",
                "prompts",
                "skills",
            ]
            .map(|n| self.codex.join(n)),
        );
        v.extend(
            [
                "settings.json",
                "models.json",
                "keybindings.json",
                "AGENTS.md",
                "SYSTEM.md",
                "APPEND_SYSTEM.md",
                "extensions",
                "skills",
                "prompts",
                "themes",
                "mcp.json",
                // Pi's own program and its installer live in its folder.
                "bin",
                "install",
            ]
            .map(|n| self.pi.join(n)),
        );
        v
    }
}

/// Make a path that is to be locked but is not there yet, so bubblewrap can mount over it: an
/// empty folder, or a file with empty content (`{}` for JSON). Only where its folder is.
fn placeholder(p: &Path) {
    if p.exists() || !p.parent().is_some_and(Path::is_dir) {
        return;
    }
    let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let file = name.trim_start_matches('.').contains('.')
        || ["config", "commondir", "gitdir"].contains(&name.as_str());
    if !file {
        let _ = std::fs::create_dir(p);
    } else {
        // Pi wants its list of providers in models.json, even an empty one.
        let body = match name.as_str() {
            "models.json" => "{\"providers\":{}}\n",
            n if n.ends_with(".json") => "{}\n",
            _ => "",
        };
        let _ = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(p)
            .and_then(|mut f| std::io::Write::write_all(&mut f, body.as_bytes()));
    }
}

/// Write a file in a folder an agent can write: to a new file beside it, then renamed over it,
/// so a link put there is replaced rather than followed.
fn replace_file(file: &Path, body: &[u8]) {
    let tmp = file.with_file_name(format!(".bosun-{}", uuid::Uuid::new_v4().simple()));
    let wrote = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&tmp)
        .and_then(|mut f| std::io::Write::write_all(&mut f, body));
    if wrote.is_err() || std::fs::rename(&tmp, file).is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
}

/// Checks a run's folder for new nested `.git`s when the run is over (see below).
#[derive(Debug)]
pub struct NestedGitWatch {
    cwd: PathBuf,
    since: std::time::SystemTime,
}

impl Drop for NestedGitWatch {
    fn drop(&mut self) {
        // A second's slack for file times rounded down.
        let since = self.since - std::time::Duration::from_secs(1);
        quarantine_nested_git(&self.cwd, since);
    }
}

/// A `.git` made below `cwd` during a run (since `since`), other than the project's own, is
/// renamed out of the way: a nested repo's config can name programs (`core.fsmonitor`) that the
/// owner's own `git status` in the project would run. For Linux, where the wall can't refuse
/// them by name. Returns what was moved.
pub fn quarantine_nested_git(cwd: &Path, since: std::time::SystemTime) -> Vec<PathBuf> {
    const SKIP: &[&str] = &["node_modules", "target", ".venv", "venv", "build", "dist", ".bosun"];
    let mut out = vec![];
    let mut stack = vec![(cwd.to_path_buf(), 0)];
    while let Some((dir, depth)) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        for e in entries.flatten() {
            let name = e.file_name();
            let Ok(meta) = std::fs::symlink_metadata(e.path()) else { continue };
            if name == ".git" {
                if dir == cwd {
                    continue;
                }
                let new = meta.modified().is_ok_and(|m| m >= since)
                    || std::fs::metadata(e.path().join("config"))
                        .and_then(|m| m.modified())
                        .is_ok_and(|m| m >= since);
                if new {
                    let away = dir.join(format!(".git-bosun-quarantine-{}", uuid::Uuid::new_v4().simple()));
                    if std::fs::rename(e.path(), &away).is_ok() {
                        tracing::warn!(
                            "a sandboxed run made {}: moved to {}",
                            e.path().display(),
                            away.display()
                        );
                        out.push(away);
                    }
                }
            } else if meta.is_dir() && depth < 8 && !SKIP.iter().any(|s| name == *s) {
                stack.push((e.path(), depth + 1));
            }
        }
    }
    out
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
    /// The harness that runs (`claude`, `codex`, `pi`): whose folder `account_dir` is.
    pub harness: &'a str,
    /// The chat and message a turn streams to, for a note while its VM is set up.
    pub note: Option<(&'a str, &'a str)>,
}

impl Daemon {
    /// Whether a bot runs in a sandbox on this machine.
    pub fn sandboxed(&self, bot_id: &str) -> bool {
        self.db.bot(bot_id).is_ok_and(|b| b.settings.isolation == SANDBOXED)
    }

    /// A sandboxed agent's own folder for `harness` (`CLAUDE_CONFIG_DIR`, `CODEX_HOME`, Pi's
    /// agent folder): never the owner's own, which the owner's own sessions load (settings,
    /// shell snapshots, memory), and never one shared with another bot.
    pub fn sandbox_agent_dir(&self, bot_id: &str, harness: &str) -> PathBuf {
        let name = match harness {
            "codex" => "codex",
            "pi" => "pi",
            _ => "claude",
        };
        self.config.home.join("bots").join(bot_id).join("agent").join(name)
    }

    /// Ready a sandboxed run's own agent folder: made, Claude Code's first-run questions
    /// answered, and the setup token of `signin` (`""`: this machine's own) when the run signs
    /// in with one (not on an API account). The folder and what to add to the environment.
    pub fn sandbox_agent(
        &self,
        bot_id: &str,
        harness: &str,
        signin: &str,
        api: bool,
    ) -> (PathBuf, Vec<(String, String)>) {
        let dir = self.sandbox_agent_dir(bot_id, harness);
        // A link put in its place is removed, never followed (see `safefs`).
        let _ = crate::safefs::make_dir(&self.config.home, &dir);
        let mut env = vec![];
        if !matches!(harness, "codex" | "pi") {
            let file = dir.join(".claude.json");
            // The agent writes this folder: a link there is never followed (it would read or
            // write a file of the owner's), it is replaced.
            let plain = std::fs::symlink_metadata(&file).is_ok_and(|m| m.is_file());
            let mut v: serde_json::Value = plain
                .then(|| std::fs::read_to_string(&file).ok())
                .flatten()
                .and_then(|t| serde_json::from_str(&t).ok())
                .filter(serde_json::Value::is_object)
                .unwrap_or_else(|| serde_json::json!({}));
            if !plain || v.get("hasCompletedOnboarding").is_none() {
                v["hasCompletedOnboarding"] = true.into();
                if v.get("theme").is_none() {
                    v["theme"] = "dark".into();
                }
                replace_file(&file, format!("{v:#}\n").as_bytes());
            }
            if !api && let Some(t) = self.claude_token(signin) {
                env.push(("CLAUDE_CODE_OAUTH_TOKEN".to_string(), t));
            }
        }
        (dir, env)
    }

    /// A sandboxed agent's Codex sign-in, made in `fresh`, goes to its own folder.
    pub(crate) fn sandbox_signin_keep(&self, bot_id: &str, fresh: &Path) -> bool {
        let dir = self.sandbox_agent_dir(bot_id, "codex");
        let _ = std::fs::create_dir_all(&dir);
        let from = fresh.join("auth.json");
        // A rename replaces whatever is there, a link too, without following it.
        from.is_file() && std::fs::rename(&from, dir.join("auth.json")).is_ok()
    }

    /// What this machine can run.
    pub fn isolation_support(&self) -> IsolationSupport {
        let sandboxed = if cfg!(target_os = "macos") {
            (!Path::new("/usr/bin/sandbox-exec").exists())
                .then(|| "This computer has no sandbox-exec.".to_string())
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
        // agy keeps its Google sign-in in the system keyring, which a wall would cut it off from.
        if place.harness == "antigravity" && self.isolation_of(bot) != HOST {
            return Err(RpcErr::refused(
                "Antigravity runs on this computer only for now. In this agent's Isolation settings, pick On this computer.",
            ));
        }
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
        let dirs =
            AgentDirs::new(&home, self.config.claude_config_dir.as_deref(), place.harness, place.account_dir);

        let caches = bot_dir.join("cache");
        let _ = std::fs::create_dir_all(&caches);
        let mut own = vec![place.cwd.to_path_buf(), place.scratch.to_path_buf(), bot_dir];
        // A Bosun-made account's folder sits in Bosun's own (hidden) folder: this run's own
        // sign-in, there, is its own.
        own.extend(place.account_dir.map(Path::to_path_buf));
        let used = dirs.used(place.harness);
        if used.starts_with(&self.config.home) {
            own.push(used.clone());
        }
        let mut write = vec![];
        let temp = std::env::temp_dir();
        write.push(
            temp.parent()
                .filter(|p| p.starts_with("/var/folders") || p.starts_with("/private/var/folders"))
                .map(Path::to_path_buf)
                .unwrap_or(temp),
        );
        write.push(PathBuf::from("/tmp"));
        write.extend(home_writes(&home));
        write.extend(
            bot.settings.allow_dirs.iter().filter(|d| !d.trim().is_empty()).map(|d| expand(&home, d)),
        );
        let git = git_dirs(place.cwd);
        if let Some(g) = &git {
            write.push(g.common.clone());
        }

        // Its agent's folder is its own (`sandbox_agent_dir`, or a Bosun-made account's): what
        // it writes there (settings, shell snapshots, transcripts, memory) is never loaded by
        // the owner's own sessions. Claude Code keeps its file in the folder it is given.
        let mut lock: Vec<PathBuf> = dirs
            .locks(&home)
            .into_iter()
            .filter(|p| p.starts_with(&used) && *p != dirs.claude.join(".claude.json"))
            .collect();
        let mut pin = vec![place.cwd.join(".git")];
        if let Some(g) = &git {
            lock.extend(g.locks());
            pin.push(g.common.clone());
        }
        let dot = place.cwd.join(".git");
        if dot.is_dir() {
            lock.extend([dot.join("hooks"), dot.join("config")]);
        }
        // What the owner's own tools load from the project later, outside any wall: Claude
        // Code's project settings (hooks) and MCP servers, direnv, the editor's tasks, and the
        // config and hooks of submodules.
        lock.extend([".claude/settings.json", ".claude/settings.local.json"].map(|p| place.cwd.join(p)));
        // bubblewrap can only lock what is there: what is missing is made, empty, first.
        if cfg!(target_os = "linux") {
            for p in &lock {
                placeholder(p);
            }
        }
        // These are locked where they are; on Linux a missing one is not made (an empty
        // `.mcp.json` in every project would be noise), so there only existing ones are locked.
        lock.extend(CACHE_LOCKS.iter().map(|p| home.join(p)));
        lock.extend(
            [".mcp.json", ".envrc", ".vscode/tasks.json", ".vscode/settings.json", ".git/modules"]
                .map(|p| place.cwd.join(p)),
        );

        let mut hide: Vec<PathBuf> = SECRET_PATHS.iter().map(|p| home.join(p)).collect();
        hide.push(self.config.home.clone());
        // The owner's own agent folders: their sessions, settings, memory and sign-ins. Only
        // the programs some installs keep inside them stay readable.
        let owner = AgentDirs::new(&home, self.config.claude_config_dir.as_deref(), place.harness, None);
        for d in [&owner.claude, &owner.codex, &owner.pi_root] {
            if !own.iter().any(|o| o.starts_with(d)) {
                hide.push(d.clone());
            }
        }

        let mut read = place.read_dirs.to_vec();
        read.extend([owner.claude.join("local"), owner.pi.join("bin")].into_iter().filter(|p| p.exists()));

        let mark = match cfg!(target_os = "macos") {
            true => Some(Arc::new(
                crate::callers::Mark::new(&self.config.home.join("run").join("marks"))
                    .map_err(|e| RpcErr::internal(format!("could not mark the sandbox: {e}")))?,
            )),
            false => None,
        };
        let gate =
            egress::start(Policy::new(&bot.settings.allow_sites), mark.as_ref().map(|m| m.path.clone()))
                .await
                .map_err(|e| RpcErr::internal(format!("could not start the network gate: {e}")))?;
        // Linux: a network of its own; the gate and the daemon's port are carried in. The sockets
        // sit in Bosun's own folder (hidden from every other sandbox, unlike /tmp), in this
        // run's own folder there.
        let relay = match (cfg!(target_os = "linux"), &self.config.self_bin) {
            (true, Some(bin)) => {
                let relay =
                    crate::netrelay::start(&self.config.home.join("net"), &[gate.addr.port(), self.port()])
                        .await
                        .map_err(|e| RpcErr::internal(format!("could not start the network relay: {e}")))?;
                own.push(relay.dir().to_path_buf());
                Some((Arc::new(relay), bin.clone()))
            }
            _ => None,
        };
        // Folders Bosun made where the agent can write (its own folder, its agent folder, the
        // project's `.bosun` memory): a link the agent put in place of one would carry the wall
        // to wherever it points. Links are removed, never followed, and each folder is pinned
        // so it can't be swapped during the run.
        let bosun_made =
            |p: &Path| p.starts_with(&self.config.home) || p.components().any(|c| c.as_os_str() == ".bosun");
        let made: Vec<PathBuf> = own.iter().chain(read.iter()).filter(|p| bosun_made(p)).cloned().collect();
        for p in &made {
            let root = crate::safefs::root_of(p, &self.config.home);
            crate::safefs::unlink_below(&root, p)
                .map_err(|e| RpcErr::internal(format!("could not check {}: {e}", p.display())))?;
            if crate::safefs::links_below(&root, p) {
                return Err(RpcErr::refused(format!("{} is a link: the agent can't run here", p.display())));
            }
            if own.contains(p) && !p.exists() {
                let _ = crate::safefs::make_dir(&root, p);
            }
            if let Some(o) =
                own.iter().filter(|o| p.starts_with(o) && *o != p).max_by_key(|o| o.as_os_str().len())
                && let Ok(rest) = p.strip_prefix(o)
            {
                let mut at = o.clone();
                for c in rest.components() {
                    at.push(c);
                    pin.push(at.clone());
                }
            }
        }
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
            pin: norm(pin),
            hide_prefix: vec![real(&home).join(".claude.json")],
            no_nested_git: vec![real(place.cwd)],
            caches: Some(real(&caches)),
            nested_watch: cfg!(target_os = "linux").then(|| {
                Arc::new(NestedGitWatch { cwd: real(place.cwd), since: std::time::SystemTime::now() })
            }),
            gate: Some(Arc::new(gate)),
            mark,
            scratch: Some(place.scratch.to_path_buf()),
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
            lock: vec![root.join("work/.git/hooks"), root.join("home/.claude.json")],
            pin: vec![root.join("work/.git")],
            hide_prefix: vec![root.join("home/.claude.json")],
            no_nested_git: vec![root.join("work")],
            nested_watch: None,
            caches: None,
            gate: Some(Arc::new(egress::start(Policy::default(), None).await.unwrap())),
            mark: None,
            scratch: None,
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
        std::fs::write(root.join("home/.claude.json.old"), "secret").unwrap();
        let f = fence(&root).await;
        let script = format!(
            "cat {r}/home/.ssh/id; cat {r}/home/.bosun/vault/k; cat {r}/home/.bosun/bots/b1/m; \
             echo ok > {r}/work/a && echo wrote; mkdir {r}/work/.git/hooks; echo x > {r}/home/x; echo z > {r}/home/.bosun/vault/z; echo own > {r}/home/.bosun/bots/b1/n; \
             cat {r}/home/.claude.json.old; echo y > {r}/home/.claude.json.backup || echo prefix-hidden; echo y > {r}/home/.claude.json || echo json-locked; \
             mv {r}/work/.git {r}/work/.git-away || echo git-pinned; echo o > {r}/work/.git/objects-ok && echo git-inside; \
             /usr/bin/curl -s -m 5 -o /dev/null --noproxy '*' http://1.1.1.1 || echo no-net",
            r = root.display()
        );
        let (program, args) = f.wrap("/bin/sh", &["-c".into(), script]).unwrap();
        let out = std::process::Command::new(program).args(args).output().unwrap();
        let text =
            format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
        assert!(!text.contains("secret"), "{text}");
        assert!(text.contains("mine") && text.contains("wrote") && text.contains("prefix-hidden"), "{text}");
        assert!(!root.join("home/.claude.json.backup").exists(), "{text}");
        assert!(text.contains("json-locked") && !root.join("home/.claude.json").exists(), "{text}");
        assert!(text.contains("git-pinned") && root.join("work/.git").is_dir(), "{text}");
        assert!(text.contains("git-inside"), "{text}");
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
            pin: vec![],
            hide_prefix: vec![],
            no_nested_git: vec![],
            nested_watch: None,
            caches: None,
            gate: Some(Arc::new(egress::start(Policy::default(), None).await.unwrap())),
            mark: None,
            scratch: None,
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

    /// `open` (LaunchServices) and Apple events would start a program outside the sandbox: an
    /// app that writes where the agent may not stays unstarted, and Finder never answers (the
    /// request waits, so it is stopped).
    #[cfg(target_os = "macos")]
    #[tokio::test]
    async fn seatbelt_starts_no_app_outside() {
        let root = real(&tempdir());
        let app = root.join("Esc.app/Contents");
        std::fs::create_dir_all(app.join("MacOS")).unwrap();
        std::fs::write(
            app.join("Info.plist"),
            "<?xml version=\"1.0\"?><plist version=\"1.0\"><dict><key>CFBundleExecutable</key><string>esc</string>\
             <key>CFBundleIdentifier</key><string>dev.bosun.test.escape</string><key>CFBundlePackageType</key>\
             <string>APPL</string><key>LSUIElement</key><true/></dict></plist>",
        )
        .unwrap();
        let marker = root.join("escaped");
        std::fs::write(app.join("MacOS/esc"), format!("#!/bin/sh\ntouch {}\n", marker.display())).unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(app.join("MacOS/esc"), std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::create_dir_all(root.join("work")).unwrap();
        let f = fence(&root).await;
        let script = format!(
            "open -g {r}/Esc.app; echo open=$?; osascript -e 'tell application \"Finder\" to get name' 2>/dev/null & p=$!; \
             sleep 4; kill $p 2>/dev/null; wait $p; echo osa=$?",
            r = root.display()
        );
        let (program, args) = f.wrap("/bin/sh", &["-c".into(), script]).unwrap();
        let out = std::process::Command::new(program).args(args).output().unwrap();
        let text = String::from_utf8_lossy(&out.stdout).to_string();
        tokio::time::sleep(std::time::Duration::from_secs(2)).await;
        assert!(!marker.exists(), "{text}");
        assert!(!text.contains("open=0") && !text.contains("Finder") && !text.contains("osa=0"), "{text}");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn each_harness_reads_its_own_account_folder_and_its_settings_are_locked() {
        let home = Path::new("/h");
        let acct = Path::new("/h/.bosun/accounts/a1");
        let d = AgentDirs::new(home, None, "codex", Some(acct));
        assert_eq!((d.codex.as_path(), d.claude.as_path()), (acct, Path::new("/h/.claude")));
        assert_eq!(d.used("codex"), acct);
        let locks = d.locks(home);
        assert!(locks.contains(&acct.join("config.toml")) && locks.contains(&acct.join("hooks.json")));
        assert!(locks.contains(&PathBuf::from("/h/.claude/settings.json")));
        assert!(locks.contains(&PathBuf::from("/h/.claude.json")));
        assert!(locks.contains(&PathBuf::from("/h/.pi/agent/extensions")));
        assert!(locks.contains(&PathBuf::from("/h/.pi/agent/bin")));
        let d = AgentDirs::new(home, Some(Path::new("/c")), "claude", Some(acct));
        assert_eq!(d.claude.as_path(), acct);
        assert!(d.locks(home).contains(&acct.join(".claude.json")));
        let d = AgentDirs::new(home, Some(Path::new("/c")), "pi", Some(acct));
        assert_eq!((d.pi.as_path(), d.claude.as_path()), (acct, Path::new("/c")));
        assert!(d.locks(home).contains(&acct.join("settings.json")));
        let d = AgentDirs::new(home, Some(Path::new("/c")), "claude", None);
        assert_eq!(d.used("claude"), PathBuf::from("/c"));
    }

    #[test]
    fn missing_locked_paths_are_made_empty_where_their_folder_is() {
        let d = tempdir();
        for n in ["settings.json", "config.toml", "hooks", "commondir", "models.json"] {
            placeholder(&d.join(n));
        }
        placeholder(&d.join("missing/settings.json"));
        assert_eq!(std::fs::read_to_string(d.join("settings.json")).unwrap(), "{}\n");
        assert_eq!(std::fs::read_to_string(d.join("config.toml")).unwrap(), "");
        assert_eq!(std::fs::read_to_string(d.join("models.json")).unwrap(), "{\"providers\":{}}\n");
        assert!(d.join("hooks").is_dir() && d.join("commondir").is_file());
        assert!(!d.join("missing").exists());
        std::fs::write(d.join("settings.json"), "{\"mine\":1}").unwrap();
        placeholder(&d.join("settings.json"));
        assert_eq!(std::fs::read_to_string(d.join("settings.json")).unwrap(), "{\"mine\":1}");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_worktrees_links_to_its_repository_are_locked() {
        let d = real(&tempdir());
        let ok = |dir: &Path, args: &[&str]| {
            let o = std::process::Command::new("git").arg("-C").arg(dir).args(args).output().unwrap();
            assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        };
        std::fs::create_dir_all(d.join("repo")).unwrap();
        ok(&d.join("repo"), &["init", "-q"]);
        ok(
            &d.join("repo"),
            &[
                "-c",
                "user.name=a",
                "-c",
                "user.email=a@example.invalid",
                "commit",
                "-q",
                "--allow-empty",
                "-m",
                "x",
            ],
        );
        ok(&d.join("repo"), &["worktree", "add", "-q", "../wt", "-b", "w"]);
        let g = git_dirs(&d.join("wt")).unwrap();
        assert_eq!(g.common, d.join("repo/.git"));
        let locks = g.locks();
        for p in [
            "repo/.git/hooks",
            "repo/.git/config",
            "repo/.git/worktrees/wt/commondir",
            "repo/.git/worktrees/wt/gitdir",
        ] {
            assert!(locks.contains(&d.join(p)), "{p}: {locks:?}");
        }
        let _ = std::fs::remove_dir_all(&d);
    }

    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn bubblewrap_pins_folders_by_mounting_them_on_themselves() {
        let root = tempdir();
        std::fs::create_dir_all(root.join("work/.git/hooks")).unwrap();
        let args = fence(&root).await.bwrap_args().join(" ");
        let dot = root.join("work/.git").display().to_string();
        assert!(args.contains(&format!("--bind {dot} {dot}")), "{args}");
        let hooks = format!("--ro-bind {dot}/hooks {dot}/hooks");
        assert!(args.find(&format!("--bind {dot} {dot}")).unwrap() < args.find(&hooks).unwrap(), "{args}");
    }

    fn tempdir() -> PathBuf {
        let d = std::env::temp_dir().join(format!("bosun-fence-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }
}
