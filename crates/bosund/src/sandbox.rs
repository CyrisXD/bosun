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
/// Port inside the computer where the browser's DevTools endpoint listens.
pub const CDP_PORT: u16 = 9223;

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

#[async_trait]
pub trait Sandbox: Send + Sync {
    fn provider(&self) -> &'static str;
    /// Make the sandbox (stopped) with its own persistent disk.
    async fn create(&self, name: &str) -> Result<(), String>;
    async fn start(&self, name: &str) -> Result<(), String>;
    async fn stop(&self, name: &str) -> Result<(), String>;
    async fn state(&self, name: &str) -> Result<State, String>;
    /// Run a shell command inside.
    async fn exec(&self, name: &str, command: &str, timeout: Duration) -> Result<ExecOutput, String>;
    async fn write_file(&self, name: &str, path: &str, bytes: &[u8]) -> Result<(), String>;
    async fn read_file(&self, name: &str, path: &str) -> Result<Vec<u8>, String>;
    /// Save the sandbox's system state under a label. Returns the snapshot's id.
    async fn snapshot(&self, name: &str, label: &str) -> Result<String, String>;
    /// Remove the sandbox and, unless `keep_disk`, its disk.
    async fn destroy(&self, name: &str, keep_disk: bool) -> Result<(), String>;
    /// The port on this host that reaches `port` inside the sandbox.
    async fn forwarded_port(&self, name: &str, port: u16) -> Result<u16, String>;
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

    async fn create(&self, name: &str) -> Result<(), String> {
        let image = self.ensure_image().await?;
        let disk = format!("{name}:/data");
        let label = format!("bosun.home={}", self.home_label);
        let port = format!("127.0.0.1::{CDP_PORT}");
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
                "-p",
                &port,
                "--memory",
                "2g",
                "--shm-size",
                "512m",
                &image,
            ],
            QUICK,
        )
        .await
        .map(|_| ())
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

    async fn exec(&self, name: &str, command: &str, timeout: Duration) -> Result<ExecOutput, String> {
        run(&self.bin, &["exec", "-w", "/data/work", name, "sh", "-lc", command], None, timeout).await
    }

    async fn write_file(&self, name: &str, path: &str, bytes: &[u8]) -> Result<(), String> {
        let script = r#"mkdir -p "$(dirname "$1")" && cat > "$1""#;
        let out = run(
            &self.bin,
            &["exec", "-i", "-w", "/data/work", name, "sh", "-c", script, "sh", path],
            Some(bytes),
            QUICK,
        )
        .await?;
        if out.code == 0 { Ok(()) } else { Err(out.output.trim().to_string()) }
    }

    async fn read_file(&self, name: &str, path: &str) -> Result<Vec<u8>, String> {
        let out = tokio::process::Command::new(&self.bin)
            .args(["exec", "-w", "/data/work", name, "cat", path])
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

    async fn forwarded_port(&self, name: &str, port: u16) -> Result<u16, String> {
        let out = self.ok(&["port", name, &format!("{port}/tcp")], QUICK).await?;
        out.lines()
            .filter_map(|l| l.trim().rsplit(':').next()?.parse().ok())
            .next()
            .ok_or_else(|| format!("port {port} of {name} is not forwarded"))
    }
}

// ---- in memory, for tests ----
#[derive(Default)]
struct Box_ {
    running: bool,
    files: HashMap<String, Vec<u8>>,
}

/// A sandbox that only keeps state: no program runs. `exec` answers `ran: <command>`.
#[derive(Default)]
pub struct MemorySandbox {
    boxes: Mutex<HashMap<String, Box_>>,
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
    async fn create(&self, name: &str) -> Result<(), String> {
        self.log.lock().unwrap_or_else(|e| e.into_inner()).push(format!("create {name}"));
        self.boxes.lock().unwrap_or_else(|e| e.into_inner()).entry(name.to_string()).or_default();
        Ok(())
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
    async fn exec(&self, name: &str, command: &str, _timeout: Duration) -> Result<ExecOutput, String> {
        self.with(name, "exec", |b| {
            if !b.running {
                return Err("not running".into());
            }
            Ok(ExecOutput { code: 0, output: format!("ran: {command}") })
        })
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
        self.boxes.lock().unwrap_or_else(|e| e.into_inner()).remove(name);
        Ok(())
    }
    async fn forwarded_port(&self, _name: &str, _port: u16) -> Result<u16, String> {
        Err("the in-memory sandbox has no network".into())
    }
}
