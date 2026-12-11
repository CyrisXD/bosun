//! Sandboxes: the machines automation bots work in. One trait, a Docker provider, and an
//! in-memory provider for tests.

use std::collections::HashMap;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::Mutex;
use std::time::Duration;

use async_trait::async_trait;
use sha2::{Digest, Sha256};
use tokio::io::AsyncWriteExt;

/// The image every computer starts from.
pub const DOCKERFILE: &str = include_str!("../../../docker/computer/Dockerfile");

/// A two-way byte stream to something inside a sandbox (its screen socket, its browser).
pub trait Io: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send {}
impl<T: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send> Io for T {}
pub type Tunnel = Box<dyn Io>;

/// A program's standard input and output as one stream. The program dies with the stream.
struct ChildIo {
    io: tokio::io::Join<tokio::process::ChildStdout, tokio::process::ChildStdin>,
    _child: tokio::process::Child,
}

impl tokio::io::AsyncRead for ChildIo {
    fn poll_read(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
        buf: &mut tokio::io::ReadBuf<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        std::pin::Pin::new(&mut self.io).poll_read(cx, buf)
    }
}

impl tokio::io::AsyncWrite for ChildIo {
    fn poll_write(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
        buf: &[u8],
    ) -> std::task::Poll<std::io::Result<usize>> {
        std::pin::Pin::new(&mut self.io).poll_write(cx, buf)
    }
    fn poll_flush(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        std::pin::Pin::new(&mut self.io).poll_flush(cx)
    }
    fn poll_shutdown(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        std::pin::Pin::new(&mut self.io).poll_shutdown(cx)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Running,
    Stopped,
    Missing,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExecOutput {
    pub code: i32,
    /// Standard output and error together.
    pub output: String,
}

/// What a program printed, with its output as bytes (a screenshot, say).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawOutput {
    pub code: i32,
    pub stdout: Vec<u8>,
    pub stderr: String,
}

impl RawOutput {
    /// Standard output as text, or the error text when the program failed.
    pub fn text(self) -> Result<String, String> {
        if self.code == 0 {
            Ok(String::from_utf8_lossy(&self.stdout).to_string())
        } else {
            let out = String::from_utf8_lossy(&self.stdout);
            Err(format!("{}{}", out.trim(), self.stderr.trim()))
        }
    }
}

#[async_trait]
pub trait Sandbox: Send + Sync {
    fn provider(&self) -> &'static str;
    /// Make the sandbox (stopped) with its own persistent disk, mounted at `disk_at`.
    async fn create(&self, name: &str, disk_at: &str) -> Result<(), String>;
    /// Was this sandbox made from an older image than the one in use now?
    async fn outdated(&self, name: &str) -> bool;
    async fn start(&self, name: &str) -> Result<(), String>;
    async fn stop(&self, name: &str) -> Result<(), String>;
    async fn state(&self, name: &str) -> Result<State, String>;
    /// Run a program inside, in `cwd`, with the arguments as given (no shell in between).
    async fn run(
        &self,
        name: &str,
        cwd: &str,
        argv: &[String],
        timeout: Duration,
    ) -> Result<RawOutput, String>;
    /// Start a program inside and hand back its input and output as one stream.
    async fn tunnel(&self, name: &str, argv: &[String]) -> Result<Tunnel, String>;
    async fn write_file(&self, name: &str, path: &str, bytes: &[u8]) -> Result<(), String>;
    async fn read_file(&self, name: &str, path: &str) -> Result<Vec<u8>, String>;
    /// Save the sandbox's system state under a label. Returns the snapshot's id.
    async fn snapshot(&self, name: &str, label: &str) -> Result<String, String>;
    /// Remove the sandbox and, unless `keep_disk`, its disk.
    async fn destroy(&self, name: &str, keep_disk: bool) -> Result<(), String>;
}

/// Arguments as owned strings.
pub fn argv(parts: &[&str]) -> Vec<String> {
    parts.iter().map(|p| p.to_string()).collect()
}

// ---- Docker ----
pub struct DockerSandbox {
    bin: PathBuf,
    /// Written on containers so they can be told apart from other daemons' computers.
    home_label: String,
}

async fn run(
    bin: &PathBuf,
    args: &[&str],
    stdin: Option<&[u8]>,
    timeout: Duration,
) -> Result<ExecOutput, String> {
    let mut child = tokio::process::Command::new(bin)
        .args(args)
        .stdin(if stdin.is_some() { Stdio::piped() } else { Stdio::null() })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| format!("could not run {}: {e}", bin.display()))?;
    if let (Some(bytes), Some(mut pipe)) = (stdin, child.stdin.take()) {
        pipe.write_all(bytes).await.map_err(|e| e.to_string())?;
        drop(pipe);
    }
    let out = tokio::time::timeout(timeout, child.wait_with_output())
        .await
        .map_err(|_| format!("timed out after {} s", timeout.as_secs()))?
        .map_err(|e| e.to_string())?;
    let mut output = String::from_utf8_lossy(&out.stdout).to_string();
    output.push_str(&String::from_utf8_lossy(&out.stderr));
    Ok(ExecOutput { code: out.status.code().unwrap_or(-1), output })
}

const QUICK: Duration = Duration::from_secs(30);
/// The most a program inside a sandbox may print before it is cut off.
pub const MAX_STDOUT: usize = 32 * 1024 * 1024;
const MAX_STDERR: usize = 1024 * 1024;

/// Read a stream to its end, keeping at most `max` bytes. Past that, either drop the rest
/// (`drop_rest`) or give up.
async fn read_capped(
    mut from: impl tokio::io::AsyncRead + Unpin,
    max: usize,
    drop_rest: bool,
) -> Result<Vec<u8>, String> {
    use tokio::io::AsyncReadExt;
    let mut kept = Vec::new();
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = from.read(&mut buf).await.map_err(|e| e.to_string())?;
        if n == 0 {
            return Ok(kept);
        }
        let room = max.saturating_sub(kept.len());
        kept.extend_from_slice(&buf[..n.min(room)]);
        if n > room && !drop_rest {
            return Err(format!("the program printed more than {} MB", max / (1024 * 1024)));
        }
    }
}

impl DockerSandbox {
    pub fn new(bin: PathBuf, home_label: String) -> Self {
        Self { bin, home_label }
    }

    /// Tag of the computer image: it changes when the Dockerfile does.
    pub fn image() -> String {
        format!("bosun/computer:{}", &hex::encode(Sha256::digest(DOCKERFILE.as_bytes()))[..12])
    }

    async fn ok(&self, args: &[&str], timeout: Duration) -> Result<String, String> {
        let out = run(&self.bin, args, None, timeout).await?;
        if out.code == 0 { Ok(out.output) } else { Err(out.output.trim().to_string()) }
    }

    /// Is the Docker daemon reachable?
    pub async fn available(&self) -> bool {
        self.ok(&["version", "--format", "{{.Server.Version}}"], Duration::from_secs(10)).await.is_ok()
    }

    /// Build the computer image if this machine does not have it yet (minutes, once).
    pub async fn ensure_image(&self) -> Result<String, String> {
        let tag = Self::image();
        if self.ok(&["image", "inspect", "--format", "{{.Id}}", &tag], QUICK).await.is_ok() {
            return Ok(tag);
        }
        let out = run(
            &self.bin,
            &["build", "-q", "-t", &tag, "-"],
            Some(DOCKERFILE.as_bytes()),
            Duration::from_secs(1200),
        )
        .await?;
        if out.code != 0 {
            return Err(format!("could not build the computer image: {}", out.output.trim()));
        }
        Ok(tag)
    }
}

#[async_trait]
impl Sandbox for DockerSandbox {
    fn provider(&self) -> &'static str {
        "docker"
    }

    async fn create(&self, name: &str, disk_at: &str) -> Result<(), String> {
        let image = self.ensure_image().await?;
        let disk = format!("{name}:{disk_at}");
        let label = format!("bosun.home={}", self.home_label);
        // The container is the wall around the bot: no extra rights, bounded memory, CPU and
        // process count, and no published port. The daemon reaches inside with `docker exec` only.
        self.ok(
            &[
                "create",
                "--name",
                name,
                "--init",
                "--label",
                "bosun.computer=1",
                "--label",
                &label,
                "-v",
                &disk,
                "--cap-drop",
                "ALL",
                "--security-opt",
                "no-new-privileges",
                "--pids-limit",
                "2048",
                "--memory",
                "2g",
                "--memory-swap",
                "2g",
                "--cpus",
                "2",
                "--shm-size",
                "512m",
                &image,
            ],
            QUICK,
        )
        .await
        .map(|_| ())
    }

    async fn outdated(&self, name: &str) -> bool {
        let args = ["inspect", "--type", "container", "--format", "{{.Config.Image}}", name];
        self.ok(&args, QUICK).await.is_ok_and(|i| i.trim() != Self::image())
    }

    async fn start(&self, name: &str) -> Result<(), String> {
        self.ok(&["start", name], QUICK).await.map(|_| ())
    }

    async fn stop(&self, name: &str) -> Result<(), String> {
        self.ok(&["stop", "-t", "3", name], QUICK).await.map(|_| ())
    }

    async fn state(&self, name: &str) -> Result<State, String> {
        let out = run(
            &self.bin,
            &["inspect", "--type", "container", "--format", "{{.State.Running}}", name],
            None,
            QUICK,
        )
        .await?;
        Ok(match (out.code, out.output.trim()) {
            (0, "true") => State::Running,
            (0, _) => State::Stopped,
            _ if out.output.to_lowercase().contains("no such") => State::Missing,
            _ => return Err(out.output.trim().to_string()),
        })
    }

    async fn run(
        &self,
        name: &str,
        cwd: &str,
        argv: &[String],
        timeout: Duration,
    ) -> Result<RawOutput, String> {
        let mut child = tokio::process::Command::new(&self.bin)
            .args(["exec", "-w", cwd, name])
            .args(argv)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .map_err(|e| format!("could not run {}: {e}", self.bin.display()))?;
        let (Some(stdout), Some(stderr)) = (child.stdout.take(), child.stderr.take()) else {
            return Err("could not read the program's output".into());
        };
        // What runs inside is not trusted: it must not be able to fill the daemon's memory.
        let collect = async {
            let (stdout, stderr) = tokio::try_join!(
                read_capped(stdout, MAX_STDOUT, false),
                read_capped(stderr, MAX_STDERR, true)
            )?;
            let status = child.wait().await.map_err(|e| e.to_string())?;
            Ok::<_, String>(RawOutput {
                code: status.code().unwrap_or(-1),
                stdout,
                stderr: String::from_utf8_lossy(&stderr).to_string(),
            })
        };
        tokio::time::timeout(timeout, collect)
            .await
            .map_err(|_| format!("timed out after {} s", timeout.as_secs()))?
    }

    async fn tunnel(&self, name: &str, argv: &[String]) -> Result<Tunnel, String> {
        let mut child = tokio::process::Command::new(&self.bin)
            .args(["exec", "-i", name])
            .args(argv)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .map_err(|e| format!("could not run {}: {e}", self.bin.display()))?;
        let (Some(stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
            return Err("could not open a stream into the computer".into());
        };
        Ok(Box::new(ChildIo { io: tokio::io::join(stdout, stdin), _child: child }))
    }

    async fn write_file(&self, name: &str, path: &str, bytes: &[u8]) -> Result<(), String> {
        let script = r#"mkdir -p "$(dirname "$1")" && cat > "$1""#;
        let out = run(
            &self.bin,
            &["exec", "-i", "-w", "/", name, "sh", "-c", script, "sh", path],
            Some(bytes),
            QUICK,
        )
        .await?;
        if out.code == 0 { Ok(()) } else { Err(out.output.trim().to_string()) }
    }

    async fn read_file(&self, name: &str, path: &str) -> Result<Vec<u8>, String> {
        let out = tokio::process::Command::new(&self.bin)
            .args(["exec", "-w", "/", name, "cat", "--", path])
            .output()
            .await
            .map_err(|e| e.to_string())?;
        if out.status.success() {
            Ok(out.stdout)
        } else {
            Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
        }
    }

    async fn snapshot(&self, name: &str, label: &str) -> Result<String, String> {
        let tag = format!("bosun/snapshot:{name}-{label}");
        self.ok(&["commit", name, &tag], Duration::from_secs(120)).await.map(|_| tag)
    }

    async fn destroy(&self, name: &str, keep_disk: bool) -> Result<(), String> {
        if self.state(name).await? != State::Missing {
            self.ok(&["rm", "-f", name], QUICK).await?;
        }
        if !keep_disk {
            // The disk may never have been made; that is fine.
            let _ = self.ok(&["volume", "rm", name], QUICK).await;
        }
        Ok(())
    }
}

// ---- in memory, for tests ----
#[derive(Default)]
struct Box_ {
    running: bool,
    files: HashMap<String, Vec<u8>>,
}

/// What the in-memory sandbox's pretend screen says first.
pub const MEMORY_GREETING: &[u8] = b"RFB 003.008\n";

/// A sandbox that only keeps state: no program runs. `run` answers `ran: <arguments>`.
#[derive(Default)]
pub struct MemorySandbox {
    boxes: Mutex<HashMap<String, Box_>>,
    /// Sandboxes a test says come from an older image.
    pub old: Mutex<std::collections::HashSet<String>>,
    /// Everything that was asked of it, like `start bosun-bot-1`.
    pub log: Mutex<Vec<String>>,
}

impl MemorySandbox {
    fn with<T>(
        &self,
        name: &str,
        what: &str,
        f: impl FnOnce(&mut Box_) -> Result<T, String>,
    ) -> Result<T, String> {
        self.log.lock().unwrap_or_else(|e| e.into_inner()).push(format!("{what} {name}"));
        let mut boxes = self.boxes.lock().unwrap_or_else(|e| e.into_inner());
        f(boxes.get_mut(name).ok_or_else(|| format!("no sandbox {name}"))?)
    }
}

#[async_trait]
impl Sandbox for MemorySandbox {
    fn provider(&self) -> &'static str {
        "memory"
    }
    async fn create(&self, name: &str, disk_at: &str) -> Result<(), String> {
        self.log.lock().unwrap_or_else(|e| e.into_inner()).push(format!("create {name} {disk_at}"));
        self.boxes.lock().unwrap_or_else(|e| e.into_inner()).entry(name.to_string()).or_default();
        Ok(())
    }
    async fn outdated(&self, name: &str) -> bool {
        self.old.lock().unwrap_or_else(|e| e.into_inner()).contains(name)
    }
    async fn start(&self, name: &str) -> Result<(), String> {
        self.with(name, "start", |b| {
            b.running = true;
            Ok(())
        })
    }
    async fn stop(&self, name: &str) -> Result<(), String> {
        self.with(name, "stop", |b| {
            b.running = false;
            Ok(())
        })
    }
    async fn state(&self, name: &str) -> Result<State, String> {
        let boxes = self.boxes.lock().unwrap_or_else(|e| e.into_inner());
        Ok(match boxes.get(name) {
            None => State::Missing,
            Some(b) if b.running => State::Running,
            Some(_) => State::Stopped,
        })
    }
    async fn run(
        &self,
        name: &str,
        _cwd: &str,
        argv: &[String],
        _timeout: Duration,
    ) -> Result<RawOutput, String> {
        let line = argv.join(" ");
        self.with(name, &format!("run [{line}]"), |b| {
            if !b.running {
                return Err("not running".into());
            }
            Ok(RawOutput { code: 0, stdout: format!("ran: {line}").into_bytes(), stderr: String::new() })
        })
    }
    /// A pretend screen: it greets like a VNC server, then sends back whatever it gets.
    async fn tunnel(&self, name: &str, argv: &[String]) -> Result<Tunnel, String> {
        self.with(name, &format!("tunnel [{}]", argv.join(" ")), |b| {
            if b.running { Ok(()) } else { Err("not running".to_string()) }
        })?;
        let (ours, mut theirs) = tokio::io::duplex(64 * 1024);
        tokio::spawn(async move {
            use tokio::io::AsyncReadExt;
            if theirs.write_all(MEMORY_GREETING).await.is_err() {
                return;
            }
            let mut buf = [0u8; 4096];
            while let Ok(n) = theirs.read(&mut buf).await {
                if n == 0 || theirs.write_all(&buf[..n]).await.is_err() {
                    break;
                }
            }
        });
        Ok(Box::new(ours))
    }
    async fn write_file(&self, name: &str, path: &str, bytes: &[u8]) -> Result<(), String> {
        self.with(name, "write", |b| {
            b.files.insert(path.to_string(), bytes.to_vec());
            Ok(())
        })
    }
    async fn read_file(&self, name: &str, path: &str) -> Result<Vec<u8>, String> {
        self.with(name, "read", |b| b.files.get(path).cloned().ok_or_else(|| format!("no file {path}")))
    }
    async fn snapshot(&self, name: &str, label: &str) -> Result<String, String> {
        self.with(name, "snapshot", |_| Ok(format!("{name}-{label}")))
    }
    async fn destroy(&self, name: &str, _keep_disk: bool) -> Result<(), String> {
        self.log.lock().unwrap_or_else(|e| e.into_inner()).push(format!("destroy {name}"));
        self.old.lock().unwrap_or_else(|e| e.into_inner()).remove(name);
        self.boxes.lock().unwrap_or_else(|e| e.into_inner()).remove(name);
        Ok(())
    }
}
