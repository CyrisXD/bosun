//! The Bosun daemon library. `main.rs` is a thin wrapper so tests can run a daemon in-process.

pub mod botcfg;
pub mod cards;
pub mod cdp;
pub mod computers;
pub mod config;
pub mod control;
pub mod cookies;
pub mod db;
pub mod error;
pub mod git;
pub mod gitlog;
pub mod gitparse;
pub mod groups;
pub mod harness;
pub mod hub;
pub mod mcp;
pub mod ops;
pub mod prompt;
pub mod routines;
pub mod rpc;
pub mod sandbox;
pub mod screens;
pub mod term;
pub mod turns;
pub mod vault;
pub mod workers;

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};

use anyhow::Context;
use bosun_proto::{BotStatus, HostInfo, PROTOCOL_VERSION};
use tokio_util::sync::CancellationToken;

pub use config::{Clock, Config, FakeClock, SystemClock, VaultKey};
pub use error::{RpcErr, RpcResult};

/// The daemon version, from Cargo.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// All daemon state. Shared behind an `Arc`.
pub struct Daemon {
    pub config: Config,
    pub db: db::Db,
    pub hub: hub::Hub,
    /// Bearer token clients must present.
    pub token: String,
    pub host: Mutex<HostInfo>,
    /// What each bot is doing right now (not stored).
    pub statuses: Mutex<HashMap<String, BotStatus>>,
    pub turns: turns::Turns,
    /// Live terminals by id (a worker's terminal has the worker's id).
    pub terms: Mutex<HashMap<String, Arc<term::Terminal>>>,
    /// Held while a scheduler pass runs.
    pub scheduler_lock: tokio::sync::Mutex<()>,
    pub vault: vault::VaultState,
    /// Where automation bots' computers run.
    pub sandbox: Arc<dyn sandbox::Sandbox>,
    pub computer_locks: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
    /// Which bots' desktops are up, as last seen.
    pub desktops: Mutex<HashMap<String, bool>>,
    pub screens: screens::Screens,
    /// Run commands' latest runs, by project and name.
    pub commands: Mutex<HashMap<String, control::CommandRun>>,
    /// Each project's open pull requests as last read from `gh`.
    pub pulls: Mutex<HashMap<String, bosun_proto::ProjectPulls>>,
    /// One folder watcher per project, by project id.
    pub watchers: Mutex<HashMap<String, notify::RecommendedWatcher>>,
    pub addr: std::sync::OnceLock<SocketAddr>,
    pub shutdown: CancellationToken,
}

impl Daemon {
    pub fn now(&self) -> i64 {
        self.config.clock.now_ms()
    }
    pub fn host_info(&self) -> HostInfo {
        lock(&self.host).clone()
    }
    /// Port the daemon listens on (0 before it is bound).
    pub fn port(&self) -> u16 {
        self.addr.get().map(|a| a.port()).unwrap_or(0)
    }
    /// A link another machine can paste into its app to add this host. `address` is the name or IP
    /// this machine is reached at (a Tailscale name, say), with or without a port.
    pub fn pair_link(&self, address: Option<&str>) -> Result<serde_json::Value, error::RpcErr> {
        let loopback = self.config.bind.is_loopback();
        let address = match address.map(str::trim).filter(|a| !a.is_empty()) {
            Some(a) => a.to_string(),
            None if self.config.bind.is_unspecified() => machine_name(),
            None => self.config.bind.to_string(),
        };
        let has_port = address.rsplit_once(':').is_some_and(|(_, p)| p.parse::<u16>().is_ok());
        let authority = if has_port { address } else { format!("{address}:{}", self.port()) };
        let link = bosun_proto::pair_link(&authority, &self.token);
        if bosun_proto::parse_pair_link(&link).is_none() {
            return Err(error::RpcErr::invalid("That is not a host name or IP address."));
        }
        Ok(serde_json::json!({ "link": link, "loopback_only": loopback }))
    }
}

/// Lock a mutex, ignoring poisoning: the state is plain data and stays usable.
pub fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// A running daemon.
pub struct Handle {
    pub addr: SocketAddr,
    pub daemon: Arc<Daemon>,
    task: tokio::task::JoinHandle<()>,
}

impl Handle {
    pub fn url(&self) -> String {
        format!("ws://{}/rpc", self.addr)
    }
    pub fn token(&self) -> &str {
        &self.daemon.token
    }
    /// Stop serving and wait for the server task to end.
    pub async fn stop(self) {
        // Worker programs do not outlive the daemon: their terminals live here.
        for term in lock(&self.daemon.terms).values() {
            term.kill();
        }
        lock(&self.daemon.watchers).clear();
        self.daemon.shutdown.cancel();
        let _ = self.task.await;
    }
    /// Wait until the daemon is asked to stop.
    pub async fn wait(self) {
        let _ = self.task.await;
    }
}

fn load_or_create_token(config: &Config) -> anyhow::Result<String> {
    let path = config.token_path();
    if let Ok(t) = std::fs::read_to_string(&path) {
        let t = t.trim().to_string();
        if t.len() >= 32 {
            return Ok(t);
        }
    }
    let token = format!("{}{}", uuid::Uuid::new_v4().simple(), uuid::Uuid::new_v4().simple());
    write_private(&path, &token)?;
    Ok(token)
}

/// Write a file only the owner can read.
pub fn write_private(path: &std::path::Path, contents: &str) -> anyhow::Result<()> {
    use std::io::Write;
    let mut opts = std::fs::OpenOptions::new();
    opts.create(true).write(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut f = opts.open(path).with_context(|| format!("open {}", path.display()))?;
    f.write_all(contents.as_bytes())?;
    Ok(())
}

fn machine_name() -> String {
    std::process::Command::new("hostname")
        .arg("-s")
        .output()
        .ok()
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "this-computer".into())
}

/// Open the home dir and database, bind the port and serve until stopped.
pub async fn start(config: Config) -> anyhow::Result<Handle> {
    std::fs::create_dir_all(&config.home).with_context(|| format!("create {}", config.home.display()))?;
    std::fs::create_dir_all(config.logs_dir())?;
    let db = db::Db::open(&config.db_path()).context("open database")?;
    db.close_stale_messages()?;
    workers::close_stale_workers(&db, config.clock.now_ms())?;
    let token = load_or_create_token(&config)?;
    let name = config.host_name.clone().unwrap_or_else(machine_name);
    let (id, name, tag) = db.local_host(&name, config.clock.now_ms())?;
    let host = HostInfo { id, name, tag, version: VERSION.into(), protocol: PROTOCOL_VERSION };

    let daemon = Arc::new(Daemon {
        config: config.clone(),
        db,
        hub: hub::Hub::new(),
        token,
        host: Mutex::new(host),
        statuses: Mutex::new(HashMap::new()),
        turns: turns::Turns::default(),
        terms: Mutex::new(HashMap::new()),
        scheduler_lock: tokio::sync::Mutex::new(()),
        vault: vault::VaultState::default(),
        sandbox: config.sandbox.clone().unwrap_or_else(|| {
            Arc::new(sandbox::DockerSandbox::new(
                config.docker_bin.clone(),
                config.home.display().to_string(),
            ))
        }),
        computer_locks: Mutex::new(HashMap::new()),
        desktops: Mutex::new(HashMap::new()),
        screens: screens::Screens::default(),
        watchers: Mutex::new(HashMap::new()),
        commands: Mutex::new(HashMap::new()),
        pulls: Mutex::new(HashMap::new()),
        addr: std::sync::OnceLock::new(),
        shutdown: CancellationToken::new(),
    });

    daemon.settle_projects().context("settle projects")?;
    daemon.watch_projects();

    let listener = tokio::net::TcpListener::bind((config.bind, config.port))
        .await
        .with_context(|| format!("bind {}:{}", config.bind, config.port))?;
    let addr = listener.local_addr()?;
    let _ = daemon.addr.set(addr);
    let info = serde_json::json!({ "port": addr.port(), "pid": std::process::id(), "version": VERSION });
    std::fs::write(config.daemon_json(), info.to_string())?;

    if config.background {
        workers::spawn_pr_poller(daemon.clone());
        routines::spawn_scheduler(daemon.clone());
        computers::spawn_idle_reaper(daemon.clone());
    }
    let app = rpc::router(daemon.clone());
    let shutdown = daemon.shutdown.clone();
    let task = tokio::spawn(async move {
        let serve =
            axum::serve(listener, app).with_graceful_shutdown(async move { shutdown.cancelled().await });
        if let Err(e) = serve.await {
            tracing::error!("server stopped: {e}");
        }
    });
    tracing::info!("bosund {VERSION} listening on {addr}");
    Ok(Handle { addr, daemon, task })
}
