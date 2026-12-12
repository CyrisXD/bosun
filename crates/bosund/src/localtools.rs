//! Free tools that run on this machine, installed with one click and given to bots as a skill.
//!
//! The first is image generation: mflux (Apple's MLX) running FLUX.2 Klein 4B, which is Apache 2.0
//! and needs no Hugging Face sign-in. Install is three steps, each skipped when already done:
//! get `uv` (Homebrew, or Astral's own installer), `uv tool install mflux`, then one tiny image,
//! which downloads the model into the Hugging Face cache and proves it runs. Bosun notes what it
//! installed itself, so removing takes away only that, never an mflux or a model the owner had.
//!
//! A bot gets the tool as a skill file (`local-image-generation.md`) that says how to call it.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bosun_proto::{LocalTool, LocalToolJob};
use serde::{Deserialize, Serialize};
use tokio::io::AsyncReadExt;
use tokio::process::Command;
use tokio_util::sync::CancellationToken;

use crate::Daemon;
use crate::error::{RpcErr, RpcResult};

pub const IMAGES: &str = "images";
/// The skill file a bot gets.
pub const IMAGES_SKILL: &str = "local-image-generation.md";
const PROGRAM: &str = "mflux-generate-flux2";
const MODEL_ARG: &str = "flux2-klein-4b";
const MODEL_REPO: &str = "models--black-forest-labs--FLUX.2-klein-4B";
/// What the model's files add up to (measured: 15.98 GB).
const MODEL_BYTES: i64 = 15_980_130_813;
/// The files a complete download has.
const MODEL_FILES: &[&str] = &[
    "transformer/diffusion_pytorch_model.safetensors",
    "text_encoder/model.safetensors.index.json",
    "text_encoder/model-00001-of-00002.safetensors",
    "text_encoder/model-00002-of-00002.safetensors",
    "vae/diffusion_pytorch_model.safetensors",
    "tokenizer/tokenizer.json",
];
/// Below this much memory, generation swaps and crawls.
const MIN_MEMORY: u64 = 16 << 30;
/// Room left over after the download.
const SPARE_DISK: u64 = 2 << 30;
/// Each step of an install may take this long (the download is the long one).
const STEP_TIMEOUT: Duration = Duration::from_secs(3 * 60 * 60);

#[derive(Default)]
pub struct LocalTools {
    jobs: Mutex<HashMap<String, (LocalToolJob, CancellationToken)>>,
}

/// What Bosun itself put on the machine, kept in `<home>/tools/<id>.json`.
#[derive(Default, Serialize, Deserialize)]
struct Installed {
    #[serde(default)]
    program: bool,
    /// The model folder Bosun downloaded, exactly as it was then: the cache may move later.
    #[serde(default)]
    model_dir: Option<PathBuf>,
}

/// Stops a task when dropped, so a cancelled install leaves nothing running.
struct AbortOnDrop(tokio::task::JoinHandle<()>);
impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn home_dir() -> PathBuf {
    std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default()
}

/// A program on `PATH` or where installers put one; the daemon's own `PATH` may be short when
/// the app started it.
pub fn find_program(name: &str) -> Option<PathBuf> {
    let home = home_dir();
    std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).collect::<Vec<_>>())
        .unwrap_or_default()
        .into_iter()
        .chain([
            home.join(".local/bin"),
            home.join(".cargo/bin"),
            PathBuf::from("/opt/homebrew/bin"),
            PathBuf::from("/usr/local/bin"),
        ])
        .map(|d| d.join(name))
        .find(|p| p.is_file())
}

/// Every file under a folder, in bytes. Links are not followed.
fn dir_bytes(dir: &Path) -> i64 {
    let Ok(entries) = std::fs::read_dir(dir) else { return 0 };
    entries
        .flatten()
        .map(|e| match e.file_type() {
            Ok(t) if t.is_dir() => dir_bytes(&e.path()),
            Ok(t) if t.is_file() => e.metadata().map(|m| m.len() as i64).unwrap_or(0),
            _ => 0,
        })
        .sum()
}

/// The last line a program wrote, for a failure message. Progress bars redraw with `\r`.
fn last_line(out: &[u8]) -> String {
    let text = String::from_utf8_lossy(out);
    text.split(['\n', '\r']).map(str::trim).rfind(|l| !l.is_empty()).unwrap_or("").chars().take(300).collect()
}

/// Memory of this machine, in bytes.
fn memory() -> u64 {
    std::process::Command::new("sysctl")
        .args(["-n", "hw.memsize"])
        .output()
        .ok()
        .and_then(|o| String::from_utf8_lossy(&o.stdout).trim().parse().ok())
        .unwrap_or(0)
}

/// Free space where `path` (or the nearest folder above it that exists) lives, in bytes.
fn free_space(path: &Path) -> Option<u64> {
    let dir = path.ancestors().find(|p| p.exists())?;
    let out = std::process::Command::new("df").arg("-k").arg(dir).output().ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    let kb: u64 = text.lines().nth(1)?.split_whitespace().nth(3)?.parse().ok()?;
    Some(kb * 1024)
}

fn gb(bytes: u64) -> String {
    format!("{:.0} GB", bytes as f64 / 1e9)
}

impl Daemon {
    fn tools_dir(&self) -> PathBuf {
        self.config.home.join("tools")
    }

    /// Hugging Face's model cache, where mflux keeps models.
    pub fn hf_hub(&self) -> PathBuf {
        if let Some(h) = &self.config.hf_hub {
            return h.clone();
        }
        if let Some(h) = std::env::var_os("HF_HUB_CACHE").filter(|v| !v.is_empty()) {
            return PathBuf::from(h);
        }
        if let Some(h) = std::env::var_os("HF_HOME").filter(|v| !v.is_empty()) {
            return PathBuf::from(h).join("hub");
        }
        home_dir().join(".cache/huggingface/hub")
    }

    fn uv(&self) -> Option<PathBuf> {
        self.config.uv_bin.clone().or_else(|| find_program("uv"))
    }

    /// A command with the model cache Bosun was told to use, if any.
    fn tool_cmd(&self, program: &Path) -> Command {
        let mut cmd = Command::new(program);
        if let Some(h) = &self.config.hf_hub {
            cmd.env("HF_HUB_CACHE", h);
        }
        cmd.stdin(Stdio::null()).kill_on_drop(true);
        cmd
    }

    /// Where `uv` puts the programs of the tools it installs.
    async fn uv_bin_dir(&self, uv: &Path) -> PathBuf {
        let out = self.tool_cmd(uv).args(["tool", "dir", "--bin"]).output().await;
        match out {
            Ok(o) if o.status.success() => PathBuf::from(String::from_utf8_lossy(&o.stdout).trim()),
            _ => home_dir().join(".local/bin"),
        }
    }

    /// The image program: the one `uv` installed, else one on `PATH` (unless Bosun was given its
    /// own `uv`, as tests are: then only that one counts).
    async fn program(&self) -> Option<PathBuf> {
        if let Some(uv) = self.uv() {
            let p = self.uv_bin_dir(&uv).await.join(PROGRAM);
            if p.is_file() {
                return Some(p);
            }
        }
        if self.config.uv_bin.is_some() { None } else { find_program(PROGRAM) }
    }

    async fn mflux_version(&self, uv: &Path) -> String {
        let Ok(out) = self.tool_cmd(uv).args(["tool", "list"]).output().await else { return String::new() };
        String::from_utf8_lossy(&out.stdout)
            .lines()
            .find_map(|l| l.strip_prefix("mflux "))
            .map(|v| v.trim().trim_start_matches('v').to_string())
            .unwrap_or_default()
    }

    /// The model is all there: every file in a snapshot, nothing half downloaded.
    fn model_ready(&self) -> bool {
        let repo = self.hf_hub().join(MODEL_REPO);
        let complete = std::fs::read_dir(repo.join("snapshots"))
            .into_iter()
            .flatten()
            .flatten()
            .any(|s| MODEL_FILES.iter().all(|f| s.path().join(f).is_file()));
        let partial = std::fs::read_dir(repo.join("blobs"))
            .into_iter()
            .flatten()
            .flatten()
            .any(|b| b.file_name().to_string_lossy().ends_with(".incomplete"));
        complete && !partial
    }

    fn installed(&self, id: &str) -> Installed {
        std::fs::read_to_string(self.tools_dir().join(format!("{id}.json")))
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default()
    }

    fn note_installed(&self, id: &str, f: impl FnOnce(&mut Installed)) {
        let mut i = self.installed(id);
        f(&mut i);
        let _ = std::fs::create_dir_all(self.tools_dir());
        let _ = std::fs::write(
            self.tools_dir().join(format!("{id}.json")),
            serde_json::to_string(&i).unwrap_or_default(),
        );
    }

    /// Bots whose skills folder has the tool's skill.
    fn bots_with_skill(&self) -> RpcResult<Vec<String>> {
        Ok(self
            .db
            .bots()?
            .into_iter()
            .filter(|b| self.skills_dir(b).join(IMAGES_SKILL).is_file())
            .map(|b| b.id)
            .collect())
    }

    fn unsupported(&self) -> String {
        if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
            String::new()
        } else {
            "Image generation runs on a Mac with Apple silicon (M1 or later).".into()
        }
    }

    pub async fn local_tools(&self) -> RpcResult<Vec<LocalTool>> {
        let unsupported = self.unsupported();
        let (mut state, mut version) = ("missing".to_string(), String::new());
        if unsupported.is_empty() && self.program().await.is_some() {
            state = if self.model_ready() { "ready" } else { "installed" }.into();
            if let Some(uv) = self.uv() {
                version = self.mflux_version(&uv).await;
            }
        }
        let mem = memory();
        let warning = if mem > 0 && mem < MIN_MEMORY {
            format!(
                "This Mac has {} of memory. Making an image needs about 10 GB, so it may be slow.",
                gb(mem)
            )
        } else {
            String::new()
        };
        let installed = self.installed(IMAGES);
        Ok(vec![LocalTool {
            id: IMAGES.into(),
            name: "Image generation".into(),
            summary: "Concept art, game and UI assets, illustrations. Made on this Mac in seconds, free and offline."
                .into(),
            model: "FLUX.2 Klein 4B".into(),
            download_bytes: MODEL_BYTES,
            unsupported,
            warning,
            state,
            version,
            job: lock(&self.localtools.jobs).get(IMAGES).map(|(j, _)| j.clone()),
            bots: self.bots_with_skill()?,
            managed: installed.program || installed.model_dir.is_some(),
        }])
    }

    fn tool_job(&self, id: &str, f: impl FnOnce(&mut LocalToolJob)) {
        if let Some((job, _)) = lock(&self.localtools.jobs).get_mut(id) {
            f(job);
        }
        self.hub.changed("localtools");
    }

    fn check_tool(id: &str) -> RpcResult<()> {
        if id == IMAGES { Ok(()) } else { Err(RpcErr::not_found("local tool")) }
    }

    /// Install a tool and download its model. Progress shows in `localtool.list`.
    pub fn local_tool_install(self: &Arc<Self>, id: &str) -> RpcResult<()> {
        Self::check_tool(id)?;
        let why = self.unsupported();
        if !why.is_empty() {
            return Err(RpcErr::refused(why));
        }
        if !self.model_ready() {
            let need = MODEL_BYTES as u64 + SPARE_DISK;
            if let Some(free) = free_space(&self.hf_hub())
                && free < need
            {
                return Err(RpcErr::refused(format!(
                    "the model needs {} of disk and {} is free",
                    gb(need),
                    gb(free)
                )));
            }
        }
        let cancel = CancellationToken::new();
        {
            let mut jobs = lock(&self.localtools.jobs);
            if jobs.get(id).is_some_and(|(j, _)| j.state == "running") {
                return Err(RpcErr::refused("it is installing already"));
            }
            let job = LocalToolJob {
                state: "running".into(),
                step: "Getting ready".into(),
                done_bytes: 0,
                total_bytes: 0,
                error: String::new(),
            };
            jobs.insert(id.to_string(), (job, cancel.clone()));
        }
        self.hub.changed("localtools");
        let d = self.clone();
        let id = id.to_string();
        tokio::spawn(async move {
            let result = tokio::select! {
                r = d.install_images() => r,
                _ = cancel.cancelled() => Err("cancelled".to_string()),
                _ = d.shutdown.cancelled() => Err("Bosun stopped".to_string()),
            };
            match result {
                Ok(()) => {
                    lock(&d.localtools.jobs).remove(&id);
                    d.hub.changed("localtools");
                }
                Err(e) if e == "cancelled" => {
                    lock(&d.localtools.jobs).remove(&id);
                    d.hub.changed("localtools");
                }
                Err(e) => d.tool_job(&id, |j| {
                    j.state = "failed".into();
                    j.error = e;
                }),
            }
        });
        Ok(())
    }

    /// Run one step; its output is kept only for the failure message.
    async fn run_step(&self, mut cmd: Command, what: &str) -> Result<(), String> {
        cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut child = cmd.spawn().map_err(|e| format!("could not {what}: {e}"))?;
        let (mut out, mut err) = (child.stdout.take(), child.stderr.take());
        let read = async {
            let (mut a, mut b) = (Vec::new(), Vec::new());
            let _ = tokio::join!(
                async {
                    if let Some(o) = out.as_mut() {
                        let _ = o.read_to_end(&mut a).await;
                    }
                },
                async {
                    if let Some(e) = err.as_mut() {
                        let _ = e.read_to_end(&mut b).await;
                    }
                }
            );
            (a, b)
        };
        let run = async {
            let (o, e) = read.await;
            (child.wait().await, o, e)
        };
        match tokio::time::timeout(STEP_TIMEOUT, run).await {
            Err(_) => Err(format!("could not {what}: it took too long")),
            Ok((Ok(s), _, _)) if s.success() => Ok(()),
            Ok((_, o, e)) => {
                let line = Some(last_line(&e)).filter(|l| !l.is_empty()).unwrap_or_else(|| last_line(&o));
                Err(if line.is_empty() {
                    format!("could not {what}")
                } else {
                    format!("could not {what}: {line}")
                })
            }
        }
    }

    async fn install_images(self: &Arc<Self>) -> Result<(), String> {
        // 1. uv, which installs and keeps mflux apart from everything else.
        let uv = match self.uv() {
            Some(uv) => uv,
            None => {
                self.tool_job(IMAGES, |j| j.step = "Installing uv".into());
                if let Some(brew) = find_program("brew") {
                    let mut cmd = Command::new(brew);
                    cmd.args(["install", "uv"]).stdin(Stdio::null()).kill_on_drop(true);
                    self.run_step(cmd, "install uv with Homebrew").await?;
                } else {
                    // Astral's own installer, into ~/.local/bin; it leaves shell profiles alone.
                    let mut cmd = Command::new("/bin/sh");
                    cmd.args(["-c", "curl -LsSf https://astral.sh/uv/install.sh | sh"])
                        .env("UV_NO_MODIFY_PATH", "1")
                        .stdin(Stdio::null())
                        .kill_on_drop(true);
                    self.run_step(cmd, "install uv").await?;
                }
                self.uv().ok_or("uv was installed but cannot be found")?
            }
        };
        // 2. mflux.
        let bin = self.uv_bin_dir(&uv).await;
        if !bin.join(PROGRAM).is_file() {
            // An mflux the owner had (too old to have FLUX.2) is upgraded, but stays theirs.
            let had_mflux = !self.mflux_version(&uv).await.is_empty();
            self.tool_job(IMAGES, |j| j.step = "Installing mflux".into());
            let mut cmd = self.tool_cmd(&uv);
            cmd.args(["tool", "install", "--upgrade", "mflux"]);
            self.run_step(cmd, "install mflux").await?;
            if !had_mflux {
                self.note_installed(IMAGES, |i| i.program = true);
            }
        }
        let program = self.uv_bin_dir(&uv).await.join(PROGRAM);
        if !program.is_file() {
            return Err(format!("mflux is installed, but {PROGRAM} is not in it: it may be too old"));
        }
        // 3. The model: one small image downloads it and shows it runs.
        let had_model = self.model_ready();
        let repo = self.hf_hub().join(MODEL_REPO);
        let had_any = repo.exists();
        let (step, total) = if had_model {
            ("Checking it runs".to_string(), 0)
        } else {
            ("Downloading FLUX.2 Klein 4B".to_string(), MODEL_BYTES)
        };
        self.tool_job(IMAGES, |j| {
            j.step = step;
            j.total_bytes = total;
        });
        let blobs = repo.join("blobs");
        let _watch = (total > 0).then(|| {
            let d = self.clone();
            let blobs = blobs.clone();
            AbortOnDrop(tokio::spawn(async move {
                let mut last = -1;
                loop {
                    tokio::time::sleep(Duration::from_secs(1)).await;
                    let done = dir_bytes(&blobs).min(MODEL_BYTES);
                    if done != last {
                        last = done;
                        d.tool_job(IMAGES, |j| j.done_bytes = done);
                    }
                }
            }))
        });
        let out_dir = self.tools_dir().join(IMAGES);
        let _ = std::fs::create_dir_all(&out_dir);
        let test_image = out_dir.join("first-image.png");
        let mut cmd = self.tool_cmd(&program);
        cmd.args([
            "-m", MODEL_ARG, "-q", "8", "--steps", "1", "--width", "256", "--height", "256", "--seed", "1",
        ])
        .args(["--prompt", "a red apple on a wooden table"])
        .arg("--output")
        .arg(&test_image);
        // Noted before it runs: a cancelled download still leaves files that Remove should take.
        if !had_any {
            self.note_installed(IMAGES, |i| i.model_dir = Some(repo.clone()));
        }
        let ran = self.run_step(cmd, "make a first image").await;
        ran?;
        if !test_image.is_file() || !self.model_ready() {
            return Err("the first image did not come out".into());
        }
        let _ = std::fs::remove_file(&test_image);
        Ok(())
    }

    pub fn local_tool_cancel(&self, id: &str) -> RpcResult<()> {
        Self::check_tool(id)?;
        match lock(&self.localtools.jobs).get(id) {
            Some((j, cancel)) if j.state == "running" => cancel.cancel(),
            _ => {}
        }
        // A failed install is dismissed.
        let mut jobs = lock(&self.localtools.jobs);
        if jobs.get(id).is_some_and(|(j, _)| j.state == "failed") {
            jobs.remove(id);
        }
        drop(jobs);
        self.hub.changed("localtools");
        Ok(())
    }

    /// The skill a bot gets: how to call the tool, with this machine's own path to it.
    async fn images_skill(&self) -> RpcResult<String> {
        let program =
            self.program().await.ok_or_else(|| RpcErr::refused("install image generation first"))?;
        let bin = program.parent().map(Path::to_path_buf).unwrap_or_default();
        // Single quotes: nothing in the path is expanded by the shell.
        let quote = |p: PathBuf| format!("'{}'", p.display().to_string().replace('\'', "'\\''"));
        let make = quote(bin.join(PROGRAM));
        let edit = quote(bin.join("mflux-generate-flux2-edit"));
        Ok(format!(
            "---
name: local-image-generation
description: Make images on this Mac, free and offline, with FLUX.2 Klein 4B (mflux): concept art, game and UI assets, illustrations, and edits of an image. A few seconds an image. Use for any image request.
---

# Image generation on this Mac

Runs on this Mac with mflux (Apple MLX) and the FLUX.2 Klein 4B model. No account, no cost, no
network. Installed by Bosun (Settings → Local tools). The model is downloaded and ready: no need
to check it (its files sit behind links, so a size check shows only a few MB).

## Make an image
```
{make} -m {MODEL_ARG} -q 8 --steps 4 \\
  --width 1024 --height 768 --seed <n> \\
  --prompt \"<what the image shows>\" --output <folder>/<name>.png
```
- About 7 seconds for 1024×768 on a fast Mac, longer on smaller ones. It uses about 10 GB of
  memory: make one image at a time.
- Sizes are multiples of 16. Wide 1344×768, tall 768×1344, square 1024×1024.
- Several options: `--seed 1 2 3 4` writes one file per seed, named `<name>_seed_<n>.png`.
- Prompts: plain sentences about the subject, setting, style, colours and lighting.
- A game or UI asset: ask for it \"centred on a plain flat white background\", 1024×1024.

## Change an image
```
{edit} -m {MODEL_ARG} -q 8 --steps 4 \\
  --width 1024 --height 768 --seed <n> --image-paths <in>.png \\
  --prompt \"<the change, like: the same cabin in summer>\" --output <folder>/<name>.png
```
It keeps the look of the image it is given. Up to a few images can go after `--image-paths`.

## Where images go
Into the project folder you work for (an `images/` or `concepts/` folder), else your own work
folder, with short file names that say what they are. Tell the owner the paths.

## Looking at your images
An image you open stays in your chat and makes every later turn slower. Look at a small copy:
`sips -Z 512 <name>.png --out /tmp/preview.png`, and open each image once at most.
"
        ))
    }

    /// Give a bot the tool's skill, or take it away.
    pub async fn local_tool_give(&self, id: &str, bot_id: &str, on: bool) -> RpcResult<()> {
        Self::check_tool(id)?;
        if on {
            let ready = self.local_tools().await?.first().is_some_and(|t| t.state == "ready");
            if !ready {
                return Err(RpcErr::refused("install image generation first"));
            }
            self.skill_write(bot_id, IMAGES_SKILL, &self.images_skill().await?)?;
        } else if self.skill_read(bot_id, IMAGES_SKILL).is_ok() {
            self.skill_delete(bot_id, IMAGES_SKILL)?;
        }
        self.hub.changed("localtools");
        Ok(())
    }

    /// Take the tool from every bot, and uninstall what Bosun installed: never the owner's own.
    pub async fn local_tool_remove(&self, id: &str) -> RpcResult<()> {
        Self::check_tool(id)?;
        if lock(&self.localtools.jobs).get(id).is_some_and(|(j, _)| j.state == "running") {
            return Err(RpcErr::refused("it is installing: cancel that first"));
        }
        for bot in self.bots_with_skill()? {
            let _ = self.skill_delete(&bot, IMAGES_SKILL);
        }
        let installed = self.installed(id);
        if installed.program
            && let Some(uv) = self.uv()
        {
            let _ = self.tool_cmd(&uv).args(["tool", "uninstall", "mflux"]).output().await;
        }
        // Only the exact folder Bosun downloaded, and only if it is still the model's folder.
        if let Some(repo) = installed.model_dir
            && repo.is_absolute()
            && repo.file_name().is_some_and(|n| n == MODEL_REPO)
        {
            let _ = std::fs::remove_dir_all(repo);
        }
        let _ = std::fs::remove_file(self.tools_dir().join(format!("{id}.json")));
        self.hub.changed("localtools");
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn last_line_takes_what_a_progress_bar_left() {
        assert_eq!(
            last_line(b"Downloading 10%\rDownloading 50%\rError: no space left\n"),
            "Error: no space left"
        );
        assert_eq!(last_line(b""), "");
    }

    #[test]
    fn folder_sizes_count_every_file() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(d.path().join("a/b")).unwrap();
        std::fs::write(d.path().join("a/b/x"), vec![0u8; 100]).unwrap();
        std::fs::write(d.path().join("y.incomplete"), vec![0u8; 50]).unwrap();
        assert_eq!(dir_bytes(d.path()), 150);
    }
}
