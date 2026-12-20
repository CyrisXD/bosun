//! Where the daemon keeps things and how it listens.

use std::net::IpAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};

/// Time source. Tests use [`FakeClock`] so schedules don't wait on real time.
pub trait Clock: Send + Sync {
    fn now_ms(&self) -> i64;
}

pub struct SystemClock;

impl Clock for SystemClock {
    fn now_ms(&self) -> i64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0)
    }
}

/// A clock that only moves when told to.
pub struct FakeClock(AtomicI64);

impl FakeClock {
    pub fn new(start_ms: i64) -> Arc<Self> {
        Arc::new(Self(AtomicI64::new(start_ms)))
    }
    pub fn set(&self, ms: i64) {
        self.0.store(ms, Ordering::SeqCst);
    }
    pub fn advance(&self, ms: i64) {
        self.0.fetch_add(ms, Ordering::SeqCst);
    }
}

impl Clock for FakeClock {
    fn now_ms(&self) -> i64 {
        self.0.load(Ordering::SeqCst)
    }
}

/// Where the vault's key is kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VaultKey {
    /// The macOS login Keychain; on Linux the desktop's keyring when there is one, else the file.
    Keychain,
    /// `vault.key` in the home dir, readable by the owner only.
    File,
}

#[derive(Clone)]
pub struct Config {
    /// `~/.bosun`, or `BOSUN_HOME`.
    pub home: PathBuf,
    /// 0 picks a free port.
    pub port: u16,
    pub bind: IpAddr,
    pub clock: Arc<dyn Clock>,
    /// Path of the fake harness binary. When set, bots with harness "fake" can run.
    pub fake_harness: Option<PathBuf>,
    /// Run background loops (scheduler, idle reaper). Tests that drive time by hand turn this off.
    pub background: bool,
    /// A demo daemon (`BOSUN_DEMO=1`): its home is wiped and seeded with sample data on every
    /// start, and every agent is the fake harness. See `demo.rs`.
    pub demo: bool,
    /// A trial daemon (`BOSUN_TRIAL=ready|signin|missing`, with `BOSUN_FAKE_HARNESS`): a fresh
    /// home for trying the first run. Claude Code is a stand-in that starts in the named state;
    /// nothing is installed, signed in to or downloaded for real.
    pub trial: Option<Trial>,
    /// Name and tag shown for this host. Defaults to the machine's hostname.
    pub host_name: Option<String>,
    /// The `gh` program. Tests point this at a script that prints recorded JSON.
    pub gh_bin: PathBuf,
    /// The Claude Code program. Tests point this at the fake agent.
    pub claude_bin: PathBuf,
    /// The Codex program. Tests point this at a fake app-server.
    pub codex_bin: PathBuf,
    /// The Pi program (`pi`). Tests point this at the fake agent, which speaks Pi's JSON mode
    /// when started with `--mode json`.
    pub pi_bin: PathBuf,
    /// Google's Antigravity CLI (`agy`). Tests point this at the fake agent, which speaks ACP
    /// when started with `acp`.
    pub agy_bin: PathBuf,
    /// Claude Code's config dir for the default account (`CLAUDE_CONFIG_DIR`). `None` = `~`.
    pub claude_config_dir: Option<PathBuf>,
    /// Codex's home for the default account (`CODEX_HOME`). `None` = `~/.codex`.
    pub codex_home: Option<PathBuf>,
    /// The `uv` program local tools install with. `None` = look for it (and install it if missing).
    pub uv_bin: Option<PathBuf>,
    /// Where the simulator programs come from (`xcrun`, `serve-sim`, `npm`, `adb`, `emulator`,
    /// `sdkmanager`, `avdmanager`, `brew`): only this folder when set (tests, demos), else the
    /// usual places. `BOSUN_SIM_BIN`.
    pub sim_bin: Option<PathBuf>,
    /// A folder of stand-in `tailscale`, `route` and `ipconfig` programs, for tests.
    pub net_bin: Option<PathBuf>,
    /// The `ssh` that adds servers (`BOSUN_SSH`, tests only): the system's `ssh` otherwise.
    pub ssh_bin: PathBuf,
    /// The SSH config whose `Host` aliases are offered (`BOSUN_SSH_CONFIG`, tests only).
    /// `None` = `~/.ssh/config`.
    pub ssh_config: Option<PathBuf>,
    /// A folder with `bosund` and `bosun` to copy to a server (`BOSUN_SERVER_BINS`, tests only).
    /// `None` = the Bosun repo's release build, built first when it is missing.
    pub server_bins: Option<PathBuf>,
    /// Where a release's files are fetched from when a server is added (`BOSUN_RELEASE_URL`,
    /// tests only). `None` = this version's GitHub release, and only when this daemon has no
    /// source folder to build from (a packaged app). Set, it is used even next to the source.
    pub release_url: Option<String>,
    /// `ssh-keyscan` (`BOSUN_SSH_KEYSCAN`, tests only).
    pub ssh_keyscan_bin: PathBuf,
    /// The known_hosts a trusted key is added to (`BOSUN_SSH_KNOWN_HOSTS`, tests only; ssh is then
    /// told to use it). `None` = `~/.ssh/known_hosts` and ssh's own default.
    pub ssh_known_hosts: Option<PathBuf>,
    /// Model servers to look for, as (kind, base URL). `None` = Ollama, Splash and LM Studio at
    /// their usual ports. Tests set their own (`BOSUN_LOCAL_MODELS=ollama=http://…,splash=…`, or
    /// `off`): a test never reaches a real server.
    pub local_models: Option<Vec<(String, String)>>,
    /// Where suggestions look instead of the home folder (and `gh` is not asked), for tests.
    pub suggest_home: Option<PathBuf>,
    /// Hugging Face's model cache. `None` = `HF_HUB_CACHE`, `HF_HOME/hub` or `~/.cache/huggingface/hub`.
    pub hf_hub: Option<PathBuf>,
    /// Free disk for model downloads, instead of asking `df` (tests: not this computer's own disk).
    pub free_disk: Option<u64>,
    /// What opens a sign-in page in the browser (`open` on macOS). `None` = never open one:
    /// tests, demos, `BOSUN_OPEN=off`.
    pub open_bin: Option<PathBuf>,
    pub vault_key: VaultKey,
    /// The `docker` program.
    pub docker_bin: PathBuf,
    /// microsandbox's `msb`, when not found by itself (`BOSUN_MSB`).
    pub msb_bin: Option<PathBuf>,
    /// Where "Set up" gets microsandbox from, in place of the releases pinned in `vm.rs` (tests).
    pub msb_release: Option<MsbRelease>,
    /// `bosund` itself, for the relay inside a Linux sandbox (`bosund net-relay`). `None` (tests
    /// that set no other): Sandboxed is refused on Linux.
    pub self_bin: Option<PathBuf>,
    /// A running computer nobody has used for this long is stopped.
    pub computer_idle_ms: i64,
    /// Tests: a sandbox provider to use instead of Docker.
    pub sandbox: Option<Arc<dyn crate::sandbox::Sandbox>>,
    /// Where browsers keep their profiles (`~/Library/Application Support` on macOS).
    pub browser_root: PathBuf,
    /// Tests only: the browser's cookie password, instead of asking the Keychain for it.
    pub safe_storage_password: Option<String>,
    /// Where newer model prices come from (OpenRouter's public models list). `None` = never ask.
    pub price_url: Option<String>,
    /// OpenRouter, for signing in (`BOSUN_OPENROUTER_URL` in debug builds, for tests).
    pub openrouter_url: String,
    /// GitHub's API, where a skill imported from a GitHub link is downloaded from (tests serve
    /// their own).
    pub github_api: String,
    /// Where the newest versions of the agents are looked up (the npm registry). `None` = never.
    pub npm_registry: Option<String>,
    /// Tests only (`BOSUN_AGENT_INSTALLER` in debug builds): a program run as
    /// `<program> install|update <harness>` instead of the agents' own installers.
    pub agent_installer: Option<PathBuf>,
    /// How often a tool call that is still running sends a line to say so (`BOSUN_MCP_KEEPALIVE_MS`).
    /// 0 turns this off: every answer is plain JSON, and a call no one answers for five minutes is lost.
    pub mcp_keepalive_ms: u64,
    /// How long a bot's tool waits for an app to pick up something to do in the browser pane,
    /// before it concludes no app is showing panes.
    pub pane_take_ms: u64,
}

pub const DEFAULT_PORT: u16 = 7717;

/// A microsandbox release to install: its bundle (`msb` and `libkrunfw`), and for Apple silicon
/// Bosun's own `msb` that goes in its place. Each is used only when its SHA-256 matches.
#[derive(Clone, Debug)]
pub struct MsbRelease {
    pub bundle_url: String,
    pub bundle_sha: String,
    /// `(url, sha256)`.
    pub patched: Option<(String, String)>,
}

/// See [`Config::trial`].
#[derive(Clone, Debug)]
pub struct Trial {
    /// How Claude Code starts out: "ready", "signin" (installed, signed out) or "missing".
    pub state: String,
    /// The stand-in agent program.
    pub agent: PathBuf,
}

impl Config {
    /// Config for a given home with a free port. What tests use.
    pub fn for_home(home: impl Into<PathBuf>) -> Self {
        Self {
            home: home.into(),
            port: 0,
            bind: IpAddr::from([127, 0, 0, 1]),
            clock: Arc::new(SystemClock),
            fake_harness: None,
            background: true,
            demo: false,
            trial: None,
            host_name: None,
            gh_bin: PathBuf::from("gh"),
            claude_bin: PathBuf::from("claude"),
            codex_bin: PathBuf::from("codex"),
            pi_bin: PathBuf::from("pi"),
            agy_bin: PathBuf::from("agy"),
            claude_config_dir: None,
            codex_home: None,
            uv_bin: None,
            sim_bin: None,
            net_bin: None,
            ssh_bin: PathBuf::from("ssh"),
            ssh_config: None,
            server_bins: None,
            release_url: None,
            ssh_keyscan_bin: PathBuf::from("ssh-keyscan"),
            ssh_known_hosts: None,
            local_models: Some(vec![]),
            suggest_home: None,
            hf_hub: None,
            free_disk: None,
            open_bin: None,
            npm_registry: None,
            agent_installer: None,
            vault_key: VaultKey::File,
            docker_bin: PathBuf::from("docker"),
            // Tests never find the owner's microsandbox: a VM test points this at a fake.
            msb_bin: None,
            msb_release: None,
            self_bin: None,
            computer_idle_ms: 10 * 60 * 1000,
            sandbox: None,
            // Where browsers keep their profiles: on Linux they are spread under the home folder.
            browser_root: std::env::var_os("HOME")
                .map(PathBuf::from)
                .unwrap_or_default()
                .join(if cfg!(target_os = "macos") { "Library/Application Support" } else { "" }),
            safe_storage_password: None,
            price_url: None,
            openrouter_url: "https://openrouter.ai".into(),
            github_api: "https://api.github.com".into(),
            mcp_keepalive_ms: 15_000,
            pane_take_ms: 6_000,
        }
    }

    /// Config from the environment: `BOSUN_HOME`, `BOSUN_PORT`, `BOSUN_BIND`, `BOSUN_FAKE_HARNESS`,
    /// `BOSUN_PRICE_URL` (`off` = never fetch prices), `BOSUN_HOST_NAME`, `BOSUN_GH`, `BOSUN_CLAUDE`, `BOSUN_CODEX`, `BOSUN_DOCKER`, `BOSUN_OPEN` (`off` = never open a browser), `BOSUN_UV`, `BOSUN_SIM_BIN`, `BOSUN_COMPUTER_IDLE_SECS`, `BOSUN_VAULT_KEY` (`keychain` or `file`; the Keychain is the
    /// default on macOS).
    pub fn from_env() -> Self {
        let home = std::env::var_os("BOSUN_HOME").map(PathBuf::from).unwrap_or_else(default_home);
        let mut c = Self::for_home(home);
        c.port = std::env::var("BOSUN_PORT").ok().and_then(|p| p.parse().ok()).unwrap_or(DEFAULT_PORT);
        if let Some(bind) = std::env::var("BOSUN_BIND").ok().and_then(|b| b.parse().ok()) {
            c.bind = bind;
        }
        c.fake_harness = std::env::var_os("BOSUN_FAKE_HARNESS").map(PathBuf::from);
        c.self_bin = std::env::current_exe().ok();
        c.host_name = std::env::var("BOSUN_HOST_NAME").ok();
        if let Some(docker) = std::env::var_os("BOSUN_DOCKER") {
            c.docker_bin = PathBuf::from(docker);
        }
        if let Some(secs) = std::env::var("BOSUN_COMPUTER_IDLE_SECS").ok().and_then(|s| s.parse::<i64>().ok())
        {
            c.computer_idle_ms = secs * 1000;
        }
        c.vault_key = match std::env::var("BOSUN_VAULT_KEY").as_deref() {
            Ok("file") => VaultKey::File,
            Ok("keychain") => VaultKey::Keychain,
            _ if cfg!(any(target_os = "macos", target_os = "linux")) => VaultKey::Keychain,
            _ => VaultKey::File,
        };
        if let Some(msb) = std::env::var_os("BOSUN_MSB") {
            c.msb_bin = Some(PathBuf::from(msb));
        }
        if let Some(gh) = std::env::var_os("BOSUN_GH") {
            c.gh_bin = PathBuf::from(gh);
        }
        if let Some(claude) = std::env::var_os("BOSUN_CLAUDE") {
            c.claude_bin = PathBuf::from(claude);
        }
        if let Some(codex) = std::env::var_os("BOSUN_CODEX") {
            c.codex_bin = PathBuf::from(codex);
        }
        if let Some(pi) = std::env::var_os("BOSUN_PI") {
            c.pi_bin = PathBuf::from(pi);
        }
        if let Some(agy) = std::env::var_os("BOSUN_AGY") {
            c.agy_bin = PathBuf::from(agy);
        }
        if let Some(ms) = std::env::var("BOSUN_MCP_KEEPALIVE_MS").ok().and_then(|v| v.parse::<u64>().ok()) {
            // 0 turns the stream off. Anything else is kept between a second and five minutes.
            c.mcp_keepalive_ms = if ms == 0 { 0 } else { ms.clamp(1_000, 300_000) };
        }
        c.npm_registry = Some("https://registry.npmjs.org".into());
        c.price_url = match std::env::var("BOSUN_PRICE_URL") {
            Ok(v) if v == "off" || v.is_empty() => None,
            Ok(v) => Some(v),
            Err(_) => Some(crate::usage::PRICE_URL.to_string()),
        };
        c.claude_config_dir =
            std::env::var_os("CLAUDE_CONFIG_DIR").filter(|d| !d.is_empty()).map(PathBuf::from);
        c.codex_home = std::env::var_os("CODEX_HOME").filter(|d| !d.is_empty()).map(PathBuf::from);
        c.uv_bin = std::env::var_os("BOSUN_UV").filter(|v| !v.is_empty()).map(PathBuf::from);
        // Tests only: the free disk a model download sees, not this machine's own.
        #[cfg(debug_assertions)]
        if let Some(n) = std::env::var("BOSUN_FREE_DISK").ok().and_then(|v| v.parse().ok()) {
            c.free_disk = Some(n);
        }
        c.sim_bin = std::env::var_os("BOSUN_SIM_BIN").filter(|v| !v.is_empty()).map(PathBuf::from);
        c.local_models = None;
        // Stand-ins for finding addresses are for tests only: a release build always asks the real ones.
        if cfg!(debug_assertions) {
            if let Ok(url) = std::env::var("BOSUN_OPENROUTER_URL") {
                c.openrouter_url = url;
            }
            c.local_models = match std::env::var("BOSUN_LOCAL_MODELS") {
                Ok(v) if v == "off" || v.is_empty() => Some(vec![]),
                Ok(v) => Some(
                    v.split(',')
                        .filter_map(|p| p.split_once('='))
                        .map(|(k, u)| (k.trim().to_string(), u.trim().to_string()))
                        .collect(),
                ),
                Err(_) => None,
            };
            c.agent_installer =
                std::env::var_os("BOSUN_AGENT_INSTALLER").filter(|v| !v.is_empty()).map(PathBuf::from);
            if let Ok(url) = std::env::var("BOSUN_NPM_REGISTRY") {
                c.npm_registry = Some(url).filter(|u| !u.is_empty() && u != "off");
            }
            c.net_bin = std::env::var_os("BOSUN_NET_BIN").filter(|v| !v.is_empty()).map(PathBuf::from);
            if let Some(ssh) = std::env::var_os("BOSUN_SSH").filter(|v| !v.is_empty()) {
                c.ssh_bin = PathBuf::from(ssh);
            }
            c.ssh_config = std::env::var_os("BOSUN_SSH_CONFIG").filter(|v| !v.is_empty()).map(PathBuf::from);
            c.server_bins =
                std::env::var_os("BOSUN_SERVER_BINS").filter(|v| !v.is_empty()).map(PathBuf::from);
            c.release_url = std::env::var("BOSUN_RELEASE_URL").ok().filter(|v| !v.is_empty());
            if let Some(k) = std::env::var_os("BOSUN_SSH_KEYSCAN").filter(|v| !v.is_empty()) {
                c.ssh_keyscan_bin = PathBuf::from(k);
            }
            c.ssh_known_hosts =
                std::env::var_os("BOSUN_SSH_KNOWN_HOSTS").filter(|v| !v.is_empty()).map(PathBuf::from);
            c.suggest_home =
                std::env::var_os("BOSUN_SUGGEST_HOME").filter(|v| !v.is_empty()).map(PathBuf::from);
        }
        c.open_bin = match std::env::var("BOSUN_OPEN") {
            Ok(v) if v == "off" || v.is_empty() => None,
            Ok(v) => Some(PathBuf::from(v)),
            Err(_) if cfg!(target_os = "macos") => Some(PathBuf::from("open")),
            Err(_) => Some(PathBuf::from("xdg-open")),
        };
        c.demo = std::env::var("BOSUN_DEMO").is_ok_and(|v| v == "1");
        if c.demo {
            // Nothing in a demo reaches the owner's own agents, accounts or GitHub.
            // A folder inside the demo home: usage never reads the owner's `~/.claude`.
            c.claude_config_dir = Some(c.home.join("claude"));
            c.codex_home = Some(c.home.join("codex"));
            c.open_bin = None;
            // Nothing is installed or downloaded from a demo.
            c.uv_bin = Some(PathBuf::from("false"));
            c.sim_bin = Some(c.home.join("no-sim"));
            c.net_bin = Some(c.home.join("no-net"));
            // No servers are added from a demo.
            c.ssh_bin = PathBuf::from("false");
            c.ssh_config = Some(c.home.join("no-ssh-config"));
            c.local_models = Some(vec![]);
            c.hf_hub = Some(c.home.join("hf"));
            c.gh_bin = PathBuf::from("false");
            // No computers (Docker) and no cookie import from the owner's browsers.
            c.docker_bin = PathBuf::from("false");
            c.msb_bin = Some(c.home.join("no-msb"));
            c.browser_root = c.home.join("no-browsers");
            c.price_url = None;
            c.npm_registry = None;
            c.vault_key = VaultKey::File;
            if let Some(fake) = &c.fake_harness {
                c.claude_bin = fake.clone();
                c.codex_bin = fake.clone();
                c.pi_bin = fake.clone();
                c.agy_bin = fake.clone();
            }
        }
        let trial = std::env::var("BOSUN_TRIAL")
            .ok()
            .filter(|v| matches!(v.as_str(), "ready" | "signin" | "missing"));
        if let (Some(state), Some(agent), false) = (trial, c.fake_harness.clone(), c.demo) {
            // The stand-in plays Claude Code; there is no agent called "fake" in a trial.
            c.fake_harness = None;
            let bin = c.home.join("bin");
            c.claude_bin = if state == "missing" { bin.join("claude") } else { agent.clone() };
            c.codex_bin = bin.join("codex");
            c.pi_bin = bin.join("pi");
            c.agy_bin = bin.join("agy");
            c.claude_config_dir = Some(c.home.join("claude"));
            c.codex_home = Some(c.home.join("codex"));
            // As a demo: nothing of the owner's is reached, and nothing is installed or fetched.
            c.open_bin = None;
            c.uv_bin = Some(PathBuf::from("false"));
            c.sim_bin = Some(c.home.join("no-sim"));
            c.ssh_bin = PathBuf::from("false");
            c.ssh_config = Some(c.home.join("no-ssh-config"));
            c.local_models = Some(vec![]);
            c.hf_hub = Some(c.home.join("hf"));
            c.gh_bin = PathBuf::from("false");
            c.docker_bin = PathBuf::from("false");
            c.msb_bin = Some(c.home.join("no-msb"));
            c.browser_root = c.home.join("no-browsers");
            c.price_url = None;
            c.npm_registry = None;
            c.vault_key = VaultKey::File;
            c.trial = Some(Trial { state, agent });
        }
        c
    }

    pub fn db_path(&self) -> PathBuf {
        self.home.join("bosun.db")
    }
    pub fn token_path(&self) -> PathBuf {
        self.home.join("token")
    }
    pub fn daemon_json(&self) -> PathBuf {
        self.home.join("daemon.json")
    }
    pub fn logs_dir(&self) -> PathBuf {
        self.home.join("logs")
    }
}

pub fn default_home() -> PathBuf {
    std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(".")).join(".bosun")
}
