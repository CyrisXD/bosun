//! The Bosun daemon library. `main.rs` is a thin wrapper so tests can run a daemon in-process.

pub mod agents;
pub mod avatars;
pub mod botcfg;
pub mod callers;
pub mod cards;
pub mod cdp;
pub mod choices;
pub mod clear;
pub mod computers;
pub mod config;
pub mod connectors;
pub mod control;
pub mod cookies;
pub mod db;
pub mod demo;
pub mod devices;
pub mod egress;
pub mod error;
pub mod fetch;
pub mod files;
pub mod git;
pub mod gitlog;
pub mod gitparse;
pub mod groups;
pub mod harness;
pub mod hub;
pub mod images;
pub mod isolation;
pub mod keyring;
pub mod library;
pub mod library_import;
pub mod localmodels;
pub mod localtools;
pub mod manage;
pub mod mcp;
pub mod mcp_ext;
pub mod memory;
pub mod mentions;
pub mod model_pick;
pub mod netrelay;
pub mod network;
pub mod openrouter;
pub mod ops;
pub mod pane;
pub mod peers;
pub mod prompt;
pub mod proxy;
pub mod routines;
pub mod rpc;
pub mod safefs;
pub mod sandbox;
pub mod screens;
pub mod servers;
pub mod shells;
pub mod side;
pub mod signin;
pub mod simulators;
pub mod suggest;
pub mod term;
pub mod trust;
pub mod turns;
pub mod uploads;
pub mod usage;
pub mod vault;
pub mod vm;
pub mod vm_token;
pub mod workers;

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};

use anyhow::Context;
use bosun_proto::{BotStatus, HostInfo, PROTOCOL_VERSION};
use tokio_util::sync::CancellationToken;

pub use config::{Clock, Config, FakeClock, MsbRelease, SystemClock, Trial, VaultKey};
pub use error::{RpcErr, RpcResult};

/// The daemon version, from Cargo.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// All daemon state. Shared behind an `Arc`.
pub struct Daemon {
    pub config: Config,
    pub db: db::Db,
    pub hub: hub::Hub,
    /// This machine's own token: what the local app and CLI present. Other clients pair and get
    /// a token each (see `devices`).
    pub token: String,
    pub devices: devices::Devices,
    pub host: Mutex<HostInfo>,
    /// What each bot is doing right now (not stored).
    pub statuses: Mutex<HashMap<String, BotStatus>>,
    pub turns: turns::Turns,
    /// Live terminals by id (a worker's terminal has the worker's id).
    pub terms: Mutex<HashMap<String, Arc<term::Terminal>>>,
    /// What running workers are asking the owner, by worker id.
    pub worker_asks: Mutex<HashMap<String, workers::WorkerAsk>>,
    /// Sandboxed runs' tokens (turn, worker hook) and the mark of the run each belongs to: such
    /// a token is taken only from a process in that run's sandbox (see `callers`).
    pub run_marks: Mutex<HashMap<String, Option<Arc<callers::Mark>>>>,
    /// Connections already found to come from the run of a token: (peer, token).
    /// Connections found to come from a run's own sandbox: when, and the process holding it.
    pub run_callers: Mutex<HashMap<(std::net::SocketAddr, String), (i64, i32)>>,
    /// Held while a scheduler pass runs.
    pub scheduler_lock: tokio::sync::Mutex<()>,
    /// Held while the bot list's layout is checked and saved.
    pub side_lock: Mutex<()>,
    pub vault: vault::VaultState,
    /// Where automation bots' computers run.
    pub sandbox: Arc<dyn sandbox::Sandbox>,
    pub computer_locks: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
    /// Which bots' desktops are up, as last seen.
    pub desktops: Mutex<HashMap<String, bool>>,
    pub screens: screens::Screens,
    /// Shells the owner opened, by id (each one's terminal is in `terms` under the same id).
    pub shells: Mutex<HashMap<String, bosun_proto::Shell>>,
    /// Run commands' latest runs, by project and name.
    pub commands: Mutex<HashMap<String, control::CommandRun>>,
    /// Project bots' browser panes.
    pub panes: pane::Panes,
    /// Each project's open pull requests as last read from `gh`.
    pub pulls: Mutex<HashMap<String, bosun_proto::ProjectPulls>>,
    /// One folder watcher per project, by project id.
    pub watchers: Mutex<HashMap<String, notify::RecommendedWatcher>>,
    /// Prices, proxy tokens, budgets that were allowed once, key balances.
    pub usage: usage::UsageState,
    /// Account sign-ins in progress or just finished.
    pub signins: signin::SignIns,
    /// The agents as last found, their installs, and turns waiting for a usage limit.
    pub agents: agents::Agents,
    /// Local tool installs running or failed.
    pub localtools: localtools::LocalTools,
    /// Simulator setups and live views.
    pub sims: simulators::Sims,
    pub connectors: connectors::Connectors,
    /// The listener for other devices, on an address the owner picked.
    pub network: network::Network,
    /// Servers being installed over SSH (`servers.rs`).
    pub servers: servers::Servers,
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

pub(crate) fn machine_name() -> String {
    std::process::Command::new("hostname")
        .arg("-s")
        .output()
        .ok()
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "this-computer".into())
}

/// Only the owner may look inside the home dir: it holds the database, tokens and the bots'
/// folders. The database's own files are made owner-only too, for a home that was opened up.
fn lock_home(home: &std::path::Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(home, std::fs::Permissions::from_mode(0o700));
        for name in ["bosun.db", "bosun.db-wal", "bosun.db-shm", "token", "vault.key", "hosts.json"] {
            let path = home.join(name);
            if path.is_file() {
                let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
            }
        }
    }
    #[cfg(not(unix))]
    let _ = home;
}

/// Open the home dir and database, bind the port and serve until stopped.
pub async fn start(config: Config) -> anyhow::Result<Handle> {
    // `bosund` wipes a demo home before it opens its log there; a demo started another way (a
    // test) gets an empty one here.
    if config.demo && !config.home.join(demo::MARKER).is_file() {
        demo::prepare_home(&config.home)?;
    }
    std::fs::create_dir_all(&config.home).with_context(|| format!("create {}", config.home.display()))?;
    std::fs::create_dir_all(config.logs_dir())?;
    // A trial that starts out signed in: the stand-in's sign-in, written once.
    if let (Some(trial), Some(dir)) = (&config.trial, &config.claude_config_dir)
        && !dir.exists()
    {
        std::fs::create_dir_all(dir)?;
        if trial.state == "ready" {
            std::fs::write(dir.join(".fake-login"), "you@example.com\nmax\n")?;
        }
    }
    lock_home(&config.home);
    let db = db::Db::open(&config.db_path()).context("open database")?;
    lock_home(&config.home);
    db.close_stale_messages()?;
    workers::close_stale_workers(&db, config.clock.now_ms())?;
    workers::clear_worker_scratch(&config.home);
    let token = load_or_create_token(&config)?;
    let name = config.host_name.clone().unwrap_or_else(machine_name);
    let (id, name, tag) = db.local_host(&name, config.clock.now_ms())?;
    let host = HostInfo { id, name, tag, version: VERSION.into(), protocol: PROTOCOL_VERSION };

    let daemon = Arc::new(Daemon {
        config: config.clone(),
        db,
        hub: hub::Hub::new(),
        token,
        devices: devices::Devices::default(),
        host: Mutex::new(host),
        statuses: Mutex::new(HashMap::new()),
        turns: turns::Turns::default(),
        terms: Mutex::new(HashMap::new()),
        worker_asks: Mutex::new(HashMap::new()),
        run_marks: Mutex::new(HashMap::new()),
        run_callers: Mutex::new(HashMap::new()),
        scheduler_lock: tokio::sync::Mutex::new(()),
        side_lock: Mutex::new(()),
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
        shells: Mutex::new(HashMap::new()),
        panes: pane::Panes::default(),
        pulls: Mutex::new(HashMap::new()),
        usage: usage::UsageState::new(&config.home),
        signins: signin::SignIns::default(),
        agents: agents::Agents::default(),
        localtools: localtools::LocalTools::default(),
        sims: simulators::Sims::default(),
        connectors: connectors::Connectors::default(),
        network: network::Network::default(),
        servers: servers::Servers::default(),
        addr: std::sync::OnceLock::new(),
        shutdown: CancellationToken::new(),
    });

    // Bots pinned to an API or local account run on it as their model source (safe to repeat).
    // A move that fails is logged and tried again next start; it never keeps the daemon down.
    if let Err(e) = daemon.migrate_agents() {
        tracing::warn!("moving agents to model sources: {}", e.message);
    }
    if let Err(e) = daemon.settle_projects() {
        tracing::warn!("settling projects: {}", e.message);
    }
    daemon.move_project_memory();
    // Bots' own skill files and MCP servers move into the library once.
    if let Err(e) = daemon.library_migrate() {
        tracing::warn!("moving skills and MCP servers into the library: {}", e.message);
    }
    daemon.watch_projects();
    daemon.restore_panes();
    daemon.trust_projects();

    let listener = tokio::net::TcpListener::bind((config.bind, config.port))
        .await
        .with_context(|| format!("bind {}:{}", config.bind, config.port))?;
    let addr = listener.local_addr()?;
    // Only the daemon that got the port closes cards: a second one started by mistake against
    // the same home must not close the cards of the one that is running.
    daemon.close_stale_worker_cards();
    daemon.close_stale_waiting_cards();
    let _ = daemon.addr.set(addr);
    // The owner's messages that waited when the daemon stopped: queued again, or marked not sent.
    if !config.demo {
        daemon.requeue_unsent();
    }
    if !config.demo {
        daemon.open_kept_network().await;
    }
    // Only the daemon that got the port rewrites old messages.
    tokio::spawn(daemon.clone().repair_pictures());
    let live_workers =
        if config.demo { demo::seed(&daemon).map_err(|e| anyhow::anyhow!(e.message))? } else { vec![] };
    let info = serde_json::json!({ "port": addr.port(), "pid": std::process::id(), "version": VERSION });
    std::fs::write(config.daemon_json(), info.to_string())?;

    // A demo is a still picture: no routine fires and nothing polls GitHub.
    if config.background && !config.demo {
        workers::spawn_pr_poller(daemon.clone());
        routines::spawn_scheduler(daemon.clone());
        computers::spawn_idle_reaper(daemon.clone());
        // Tests and app tests run on the fake agent: no tidy-up runs by the clock there, and no
        // real agent is asked about itself.
        if config.fake_harness.is_none() {
            memory::spawn_nightly_tidy(daemon.clone());
            daemon.spawn_agent_check();
        }
    }
    let app = rpc::router(daemon.clone())
        .layer(axum::middleware::from_fn_with_state(daemon.clone(), network::refuse_local_only_remote));
    let shutdown = daemon.shutdown.clone();
    let task = tokio::spawn(async move {
        let serve = axum::serve(listener, app.into_make_service_with_connect_info::<SocketAddr>())
            .with_graceful_shutdown(async move { shutdown.cancelled().await });
        if let Err(e) = serve.await {
            tracing::error!("server stopped: {e}");
        }
    });
    if !live_workers.is_empty() {
        tokio::spawn(demo::start_workers(daemon.clone(), live_workers));
    }
    tracing::info!("bosund {VERSION} listening on {addr}");
    Ok(Handle { addr, daemon, task })
}
