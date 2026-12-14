//! iOS simulators and Android emulators on the host, for the owner to watch and use in the app
//! and for bots to drive through MCP tools.
//!
//! iOS: `xcrun simctl` lists, boots and screenshots simulators (it comes with Xcode, which Bosun
//! cannot install). Touch, typing and buttons, and a live MJPEG stream, come from `serve-sim`
//! (Apache 2.0, the helper Orca uses too), which Bosun installs with npm into its own folder.
//!
//! Android: the SDK's `emulator` and `adb`. Setting up installs the command-line tools with
//! Homebrew (and a JDK when there is none), the emulator, platform tools and one system image
//! into `~/Library/Android/sdk`, and makes one virtual device. Emulators run without a window;
//! the app shows them with screenshots.
//!
//! Coordinates are 0..1 from the top left, for both.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bosun_proto::{LocalToolJob, SimDevice, SimPlatform, SimStatus, SimView};
use serde_json::Value;
use tokio::process::Command;
use tokio_util::sync::CancellationToken;

use crate::Daemon;
use crate::error::{RpcErr, RpcResult};
use crate::localtools::find_program;

/// The serve-sim release Bosun installs.
pub const SERVE_SIM: &str = "serve-sim@0.1.50";
/// The Android system image a new virtual device gets (Apple silicon).
const ANDROID_IMAGE: &str = "system-images;android-35;google_apis;arm64-v8a";
pub const ANDROID_AVD: &str = "Bosun_Pixel";
/// What the Android setup downloads, about (emulator, platform tools, the system image).
const ANDROID_BYTES: i64 = 3_000_000_000;
const CMD_TIMEOUT: Duration = Duration::from_secs(60);

#[derive(Default)]
pub struct Sims {
    jobs: Mutex<HashMap<String, (LocalToolJob, CancellationToken)>>,
    /// Live views by device id: serve-sim's stream URL.
    views: Mutex<HashMap<String, String>>,
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn home_dir() -> PathBuf {
    std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default()
}

/// The last non-empty line of a program's output, for an error.
fn last_line(out: &[u8]) -> String {
    let t = String::from_utf8_lossy(out);
    t.lines().map(str::trim).rfind(|l| !l.is_empty()).unwrap_or("").chars().take(300).collect()
}

impl Daemon {
    /// A simulator program: only from `sim_bin` when set, else the usual places.
    fn sim_program(&self, name: &str) -> Option<PathBuf> {
        if let Some(dir) = &self.config.sim_bin {
            let sdk = dir.join("android-sdk");
            let p = match name {
                "emulator" => sdk.join("emulator/emulator"),
                "adb" => sdk.join("platform-tools/adb"),
                _ => dir.join(name),
            };
            return p.is_file().then_some(p);
        }
        match name {
            "xcrun" => Some(PathBuf::from("/usr/bin/xcrun")).filter(|p| p.is_file()),
            "serve-sim" => {
                let p = self.tools_root().join("serve-sim/node_modules/.bin/serve-sim");
                p.exists().then_some(p)
            }
            "adb" => self
                .android_sdk()
                .map(|r| r.join("platform-tools/adb"))
                .filter(|p| p.is_file())
                .or_else(|| find_program("adb")),
            "emulator" => self.android_sdk().map(|r| r.join("emulator/emulator")).filter(|p| p.is_file()),
            "avdmanager" | "sdkmanager" => find_program(name).or_else(|| {
                self.android_sdk()
                    .map(|r| r.join("cmdline-tools/latest/bin").join(name))
                    .filter(|p| p.is_file())
            }),
            _ => find_program(name),
        }
    }

    fn tools_root(&self) -> PathBuf {
        self.config.home.join("tools")
    }

    /// The Android SDK: `ANDROID_HOME`, else where Android Studio and Bosun put it.
    fn android_sdk(&self) -> Option<PathBuf> {
        if let Some(dir) = &self.config.sim_bin {
            return Some(dir.join("android-sdk"));
        }
        ["ANDROID_HOME", "ANDROID_SDK_ROOT"]
            .iter()
            .filter_map(|k| std::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from))
            .chain([home_dir().join("Library/Android/sdk")])
            .find(|p| p.is_dir())
    }

    /// Where Bosun installs the Android SDK.
    fn android_sdk_target(&self) -> PathBuf {
        self.android_sdk().unwrap_or_else(|| home_dir().join("Library/Android/sdk"))
    }

    /// A command with a `PATH` that has the simulator programs' folders (serve-sim needs `node`).
    fn sim_cmd(&self, program: &Path) -> Command {
        let mut cmd = Command::new(program);
        let mut dirs: Vec<PathBuf> = Vec::new();
        if let Some(d) = &self.config.sim_bin {
            dirs.push(d.clone());
        }
        for n in ["node", "java"] {
            if let Some(p) = self.sim_program(n).and_then(|p| p.parent().map(Path::to_path_buf)) {
                dirs.push(p);
            }
        }
        dirs.extend(
            std::env::var_os("PATH")
                .map(|p| std::env::split_paths(&p).collect::<Vec<_>>())
                .unwrap_or_default(),
        );
        dirs.extend([PathBuf::from("/opt/homebrew/bin"), PathBuf::from("/usr/local/bin")]);
        if let Ok(path) = std::env::join_paths(dirs) {
            cmd.env("PATH", path);
        }
        if let Some(sdk) = self.android_sdk() {
            cmd.env("ANDROID_HOME", &sdk).env("ANDROID_SDK_ROOT", &sdk);
        }
        if let Some(jdk) = brew_jdk() {
            cmd.env("JAVA_HOME", jdk);
        }
        cmd.stdin(Stdio::null()).kill_on_drop(true);
        cmd
    }

    /// Run a simulator program and give back its output, or what went wrong.
    async fn sim_run(&self, name: &str, args: &[&str]) -> Result<Vec<u8>, String> {
        let program = self.sim_program(name).ok_or_else(|| format!("{name} is not installed"))?;
        let mut cmd = self.sim_cmd(&program);
        cmd.args(args);
        match tokio::time::timeout(CMD_TIMEOUT, cmd.output()).await {
            Err(_) => Err(format!("{name} took too long")),
            Ok(Err(e)) => Err(format!("could not run {name}: {e}")),
            Ok(Ok(o)) if o.status.success() => Ok(o.stdout),
            Ok(Ok(o)) => {
                let line = Some(last_line(&o.stderr))
                    .filter(|l| !l.is_empty())
                    .unwrap_or_else(|| last_line(&o.stdout));
                Err(if line.is_empty() { format!("{name} failed") } else { format!("{name}: {line}") })
            }
        }
    }

    // ---- status ----

    pub async fn sim_status(&self) -> SimStatus {
        SimStatus { ios: self.ios_status().await, android: self.android_status().await }
    }

    fn sim_job(&self, platform: &str) -> Option<LocalToolJob> {
        lock(&self.sims.jobs).get(platform).map(|(j, _)| j.clone())
    }

    async fn ios_devices(&self) -> Result<Vec<SimDevice>, String> {
        let out = self.sim_run("xcrun", &["simctl", "list", "devices", "available", "-j"]).await?;
        let v: Value =
            serde_json::from_slice(&out).map_err(|_| "simctl gave a list Bosun cannot read".to_string())?;
        let mut list = Vec::new();
        for (runtime, devices) in v["devices"].as_object().into_iter().flatten() {
            // "com.apple.CoreSimulator.SimRuntime.iOS-26-2" → "iOS 26.2"; phones and tablets only.
            let Some(os) = runtime.rsplit('.').next().and_then(|r| r.strip_prefix("iOS-")) else { continue };
            for d in devices.as_array().into_iter().flatten() {
                let udid = d["udid"].as_str().unwrap_or_default();
                list.push(SimDevice {
                    id: format!("ios:{udid}"),
                    platform: "ios".into(),
                    name: d["name"].as_str().unwrap_or_default().into(),
                    os: format!("iOS {}", os.replace('-', ".")),
                    state: if d["state"] == "Booted" { "booted" } else { "shutdown" }.into(),
                });
            }
        }
        list.sort_by(|a, b| {
            (b.state == "booted").cmp(&(a.state == "booted")).then(b.os.cmp(&a.os)).then(a.name.cmp(&b.name))
        });
        Ok(list)
    }

    async fn ios_status(&self) -> SimPlatform {
        let mut p = SimPlatform {
            platform: "ios".into(),
            state: "ready".into(),
            reason: String::new(),
            setup: format!(
                "Installs serve-sim (Apache 2.0) with npm into Bosun's folder, for touch, typing and a live screen{}.",
                if self.sim_program("npm").is_none() { ", and Node.js with Homebrew first" } else { "" }
            ),
            setup_bytes: 30_000_000,
            devices: Vec::new(),
            job: self.sim_job("ios"),
        };
        if !cfg!(target_os = "macos") && self.config.sim_bin.is_none() {
            p.state = "unavailable".into();
            p.reason = "iOS simulators need a Mac with Xcode.".into();
            return p;
        }
        match self.ios_devices().await {
            Err(_) if self.sim_program("xcrun").is_none() => {
                p.state = "unavailable".into();
                p.reason =
                    "Install Xcode from the App Store and open it once. Bosun cannot install Xcode.".into();
            }
            Err(e) => {
                p.state = "unavailable".into();
                p.reason = format!(
                    "Xcode's simulators do not answer ({e}). Open Xcode once, or select it with `sudo xcode-select --switch /Applications/Xcode.app/Contents/Developer`."
                );
            }
            Ok(devices) if devices.is_empty() => {
                p.state = "unavailable".into();
                p.reason = "No iOS simulators. Add one in Xcode: Settings, Components (or Platforms).".into();
            }
            Ok(devices) => {
                p.devices = devices;
                if self.sim_program("serve-sim").is_none() {
                    p.state = "setup".into();
                    p.reason = "You can see simulators; to tap and type on them, set up the helper.".into();
                }
            }
        }
        p
    }

    async fn android_running(&self) -> HashMap<String, String> {
        // AVD name → adb serial, for the emulators running now.
        let mut map = HashMap::new();
        let Ok(out) = self.sim_run("adb", &["devices"]).await else { return map };
        for line in String::from_utf8_lossy(&out).lines().skip(1) {
            let mut cols = line.split_whitespace();
            let (Some(serial), Some("device")) = (cols.next(), cols.next()) else { continue };
            if !serial.starts_with("emulator-") {
                continue;
            }
            if let Ok(name) = self.sim_run("adb", &["-s", serial, "emu", "avd", "name"]).await {
                let name =
                    String::from_utf8_lossy(&name).lines().next().unwrap_or_default().trim().to_string();
                if !name.is_empty() {
                    map.insert(name, serial.to_string());
                }
            }
        }
        map
    }

    async fn android_status(&self) -> SimPlatform {
        let mut p = SimPlatform {
            platform: "android".into(),
            state: "ready".into(),
            reason: String::new(),
            setup: format!(
                "Installs the Android command-line tools with Homebrew{}, then the emulator, platform tools and an Android 15 system image into ~/Library/Android/sdk, and makes a Pixel device. Setting up accepts the Android SDK licence.",
                if java_ok() { "" } else { " (and a Java runtime)" }
            ),
            setup_bytes: ANDROID_BYTES,
            devices: Vec::new(),
            job: self.sim_job("android"),
        };
        let emulator = self.sim_program("emulator");
        let avds = match &emulator {
            Some(_) => self.sim_run("emulator", &["-list-avds"]).await.unwrap_or_default(),
            None => Vec::new(),
        };
        let avds: Vec<String> = String::from_utf8_lossy(&avds)
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty() && !l.starts_with("INFO"))
            .map(String::from)
            .collect();
        if emulator.is_none() || self.sim_program("adb").is_none() || avds.is_empty() {
            if self.sim_program("brew").is_none() {
                p.state = "unavailable".into();
                p.reason =
                    "Install Homebrew (brew.sh) or Android Studio first; Bosun sets up the rest.".into();
            } else {
                p.state = "setup".into();
                p.reason = if emulator.is_none() {
                    "The Android emulator is not installed."
                } else {
                    "There is no Android virtual device yet."
                }
                .into();
            }
            return p;
        }
        let running = self.android_running().await;
        p.devices = avds
            .into_iter()
            .map(|name| SimDevice {
                id: format!("android:{name}"),
                platform: "android".into(),
                state: if running.contains_key(&name) { "booted" } else { "shutdown" }.into(),
                os: "Android".into(),
                name: name.replace('_', " "),
            })
            .collect();
        p
    }

    // ---- one-click setup ----

    pub fn sim_setup(self: &Arc<Self>, platform: &str) -> RpcResult<()> {
        if platform != "ios" && platform != "android" {
            return Err(RpcErr::invalid("platform is ios or android"));
        }
        let cancel = CancellationToken::new();
        {
            let mut jobs = lock(&self.sims.jobs);
            if jobs.get(platform).is_some_and(|(j, _)| j.state == "running") {
                return Err(RpcErr::refused("it is setting up already"));
            }
            let job = LocalToolJob {
                state: "running".into(),
                step: "Getting ready".into(),
                model: String::new(),
                done_bytes: 0,
                total_bytes: 0,
                error: String::new(),
            };
            jobs.insert(platform.to_string(), (job, cancel.clone()));
        }
        self.hub.changed("sims");
        let d = self.clone();
        let platform = platform.to_string();
        tokio::spawn(async move {
            let run = async { if platform == "ios" { d.setup_ios().await } else { d.setup_android().await } };
            let result = tokio::select! {
                r = run => r,
                _ = cancel.cancelled() => Err("cancelled".to_string()),
                _ = d.shutdown.cancelled() => Err("Bosun stopped".to_string()),
            };
            match result {
                Ok(()) => {
                    lock(&d.sims.jobs).remove(&platform);
                }
                Err(_) if cancel.is_cancelled() => {
                    lock(&d.sims.jobs).remove(&platform);
                }
                Err(e) => {
                    if let Some((j, _)) = lock(&d.sims.jobs).get_mut(&platform) {
                        j.state = "failed".into();
                        j.error = e;
                    }
                }
            }
            d.hub.changed("sims");
        });
        Ok(())
    }

    pub fn sim_cancel(&self, platform: &str) -> RpcResult<()> {
        let mut jobs = lock(&self.sims.jobs);
        match jobs.get(platform) {
            Some((j, c)) if j.state == "running" => c.cancel(),
            Some(_) => {
                jobs.remove(platform);
            }
            None => {}
        }
        drop(jobs);
        self.hub.changed("sims");
        Ok(())
    }

    fn sim_step(&self, platform: &str, step: &str) {
        if let Some((j, _)) = lock(&self.sims.jobs).get_mut(platform) {
            j.step = step.into();
        }
        self.hub.changed("sims");
    }

    async fn step(&self, program: &str, args: &[&str], what: &str) -> Result<(), String> {
        let p = self
            .sim_program(program)
            .ok_or_else(|| format!("could not {what}: {program} is not installed"))?;
        let mut cmd = self.sim_cmd(&p);
        cmd.args(args);
        self.run_step(cmd, what).await
    }

    async fn setup_ios(&self) -> Result<(), String> {
        if self.sim_program("npm").is_none() {
            self.sim_step("ios", "Installing Node.js");
            self.step("brew", &["install", "node"], "install Node.js with Homebrew").await?;
        }
        self.sim_step("ios", "Installing serve-sim");
        let dir = self.tools_root().join("serve-sim");
        std::fs::create_dir_all(&dir).map_err(|e| format!("could not make {}: {e}", dir.display()))?;
        let prefix = dir.display().to_string();
        self.step(
            "npm",
            &["install", "--prefix", &prefix, "--no-audit", "--no-fund", SERVE_SIM],
            "install serve-sim",
        )
        .await?;
        if self.sim_program("serve-sim").is_none() {
            return Err("serve-sim was installed but cannot be found".into());
        }
        Ok(())
    }

    async fn setup_android(&self) -> Result<(), String> {
        if self.sim_program("brew").is_none() {
            return Err("Homebrew is needed: install it from brew.sh".into());
        }
        if !java_ok() && self.config.sim_bin.is_none() {
            self.sim_step("android", "Installing a Java runtime");
            self.step("brew", &["install", "openjdk"], "install Java with Homebrew").await?;
        }
        if self.sim_program("sdkmanager").is_none() {
            self.sim_step("android", "Installing the Android command-line tools");
            self.step(
                "brew",
                &["install", "--cask", "android-commandlinetools"],
                "install the Android command-line tools",
            )
            .await?;
        }
        let sdk = self.android_sdk_target();
        std::fs::create_dir_all(&sdk).map_err(|e| format!("could not make {}: {e}", sdk.display()))?;
        let root = format!("--sdk_root={}", sdk.display());
        self.sim_step("android", "Accepting the Android SDK licence");
        let mut cmd = self.sim_cmd(&self.sim_program("sh").unwrap_or_else(|| PathBuf::from("/bin/sh")));
        let sdkmanager = self.sim_program("sdkmanager").ok_or("sdkmanager cannot be found")?;
        cmd.args(["-c", "yes | \"$0\" \"$1\" --licenses >/dev/null"]).arg(&sdkmanager).arg(&root);
        self.run_step(cmd, "accept the Android SDK licence").await?;
        self.sim_step("android", "Downloading the emulator and Android 15 (about 3 GB)");
        self.step(
            "sdkmanager",
            &[&root, "platform-tools", "emulator", ANDROID_IMAGE],
            "download the emulator",
        )
        .await?;
        self.sim_step("android", "Making a Pixel device");
        let mut cmd = self.sim_cmd(&self.sim_program("sh").unwrap_or_else(|| PathBuf::from("/bin/sh")));
        let avdmanager = self.sim_program("avdmanager").ok_or("avdmanager cannot be found")?;
        cmd.args(["-c", "echo no | \"$0\" create avd -n \"$1\" -k \"$2\" -d pixel_7 --force"])
            .arg(&avdmanager)
            .arg(ANDROID_AVD)
            .arg(ANDROID_IMAGE);
        self.run_step(cmd, "make a virtual device").await?;
        Ok(())
    }

    // ---- devices ----

    async fn android_serial(&self, avd: &str) -> Result<String, String> {
        self.android_running()
            .await
            .remove(avd)
            .ok_or_else(|| format!("{} is not running: boot it first", avd.replace('_', " ")))
    }

    pub async fn sim_boot(&self, id: &str) -> Result<(), String> {
        match split(id)? {
            ("ios", udid) => {
                match self.sim_run("xcrun", &["simctl", "boot", udid]).await {
                    Ok(_) => {}
                    Err(e) if e.contains("current state: Booted") => {}
                    Err(e) => return Err(e),
                }
                let _ = self.sim_run("xcrun", &["simctl", "bootstatus", udid]).await;
            }
            (_, avd) => {
                if self.android_running().await.contains_key(avd) {
                    return Ok(());
                }
                let emulator = self.sim_program("emulator").ok_or("the Android emulator is not installed")?;
                let mut cmd = self.sim_cmd(&emulator);
                // No window: the app shows it. It keeps running after this call.
                cmd.args(["-avd", avd, "-no-window", "-no-audio", "-no-boot-anim"])
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .kill_on_drop(false);
                cmd.spawn().map_err(|e| format!("could not start the emulator: {e}"))?;
                // Wait for it to finish booting (a minute or two the first time).
                let started = std::time::Instant::now();
                // Looked at first, then every 2 s.
                loop {
                    if let Ok(serial) = self.android_serial(avd).await
                        && self
                            .sim_run("adb", &["-s", &serial, "shell", "getprop", "sys.boot_completed"])
                            .await
                            .is_ok_and(|o| String::from_utf8_lossy(&o).trim() == "1")
                    {
                        break;
                    }
                    if started.elapsed() > Duration::from_secs(240) {
                        return Err("the emulator did not finish starting in 4 minutes".into());
                    }
                    tokio::time::sleep(Duration::from_secs(2)).await;
                }
            }
        }
        self.hub.changed("sims");
        Ok(())
    }

    pub async fn sim_shutdown(&self, id: &str) -> Result<(), String> {
        match split(id)? {
            ("ios", udid) => {
                if let Some(ss) = self.sim_program("serve-sim") {
                    let _ = self.sim_cmd(&ss).args(["--kill", udid]).output().await;
                }
                self.sim_run("xcrun", &["simctl", "shutdown", udid]).await?;
            }
            (_, avd) => {
                let serial = self.android_serial(avd).await?;
                self.sim_run("adb", &["-s", &serial, "emu", "kill"]).await?;
            }
        }
        lock(&self.sims.views).remove(id);
        self.hub.changed("sims");
        Ok(())
    }

    /// A live view: serve-sim's MJPEG stream for an iOS simulator (started once and kept), else
    /// screenshots.
    pub async fn sim_view(&self, id: &str) -> Result<SimView, String> {
        let (platform, dev) = split(id)?;
        if platform == "android" {
            return Ok(SimView { id: id.into(), stream_url: String::new(), input: true });
        }
        let Some(ss) = self.sim_program("serve-sim") else {
            return Ok(SimView { id: id.into(), stream_url: String::new(), input: false });
        };
        if let Some(url) = lock(&self.sims.views).get(id).cloned() {
            return Ok(SimView { id: id.into(), stream_url: url, input: true });
        }
        let mut cmd = self.sim_cmd(&ss);
        cmd.args(["--detach", "-q", dev]).env("SERVE_SIM_NO_OPEN", "1");
        let out = tokio::time::timeout(Duration::from_secs(90), cmd.output())
            .await
            .map_err(|_| "serve-sim took too long to start".to_string())?
            .map_err(|e| format!("could not start serve-sim: {e}"))?;
        // It prints JSON: {streamUrl, wsUrl, url, ...}. The last JSON line wins.
        let text = String::from_utf8_lossy(&out.stdout);
        let json = text.lines().rev().find_map(|l| serde_json::from_str::<Value>(l.trim()).ok());
        let url = json
            .as_ref()
            .and_then(|j| {
                j["streamUrl"].as_str().map(String::from).or_else(|| {
                    j["url"].as_str().map(|u| format!("{}/stream.mjpeg", u.trim_end_matches('/')))
                })
            })
            .filter(|u| u.starts_with("http://127.0.0.1:") || u.starts_with("http://localhost:"));
        let Some(url) = url else {
            let why = last_line(&out.stderr);
            return Err(if why.is_empty() {
                "serve-sim gave no stream".into()
            } else {
                format!("serve-sim: {why}")
            });
        };
        lock(&self.sims.views).insert(id.into(), url.clone());
        Ok(SimView { id: id.into(), stream_url: url, input: true })
    }

    /// A PNG of the device's screen.
    pub async fn sim_screenshot(&self, id: &str) -> Result<Vec<u8>, String> {
        let png = match split(id)? {
            ("ios", udid) => {
                let dir = self.tools_root().join("sim-shots");
                let _ = std::fs::create_dir_all(&dir);
                let nanos = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_nanos())
                    .unwrap_or(0);
                let file = dir.join(format!("{udid}-{nanos}.png"));
                let path = file.display().to_string();
                let shot =
                    self.sim_run("xcrun", &["simctl", "io", udid, "screenshot", "--type=png", &path]).await;
                let png = std::fs::read(&file);
                let _ = std::fs::remove_file(&file);
                shot?;
                png.map_err(|e| e.to_string())?
            }
            (_, avd) => {
                let serial = self.android_serial(avd).await?;
                self.sim_run("adb", &["-s", &serial, "exec-out", "screencap", "-p"]).await?
            }
        };
        if !png.starts_with(b"\x89PNG") {
            return Err("the screenshot is not a picture: is the device booted?".into());
        }
        Ok(png)
    }

    async fn android_size(&self, serial: &str) -> Result<(f64, f64), String> {
        let out = self.sim_run("adb", &["-s", serial, "shell", "wm", "size"]).await?;
        let text = String::from_utf8_lossy(&out);
        // "Physical size: 1080x2400" (an "Override size" line wins when there is one).
        let size = text
            .lines()
            .filter_map(|l| l.rsplit(':').next())
            .filter_map(|s| s.trim().split_once('x'))
            .next_back();
        size.and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)))
            .ok_or_else(|| "could not read the screen size".into())
    }

    async fn serve_sim(&self, args: &[&str]) -> Result<(), String> {
        if self.sim_program("serve-sim").is_none() {
            return Err(
                "touch and typing on iOS need the helper: set it up in Settings, Tools, iOS Simulator".into(),
            );
        }
        self.sim_run("serve-sim", args).await.map(|_| ())
    }

    /// Tap at x, y (0..1 from the top left).
    pub async fn sim_tap(&self, id: &str, x: f64, y: f64) -> Result<(), String> {
        let (x, y) = (x.clamp(0.0, 1.0), y.clamp(0.0, 1.0));
        match split(id)? {
            ("ios", udid) => {
                self.serve_sim(&["tap", &format!("{x:.4}"), &format!("{y:.4}"), "-d", udid]).await
            }
            (_, avd) => {
                let serial = self.android_serial(avd).await?;
                let (w, h) = self.android_size(&serial).await?;
                let (px, py) = ((x * w).round().to_string(), (y * h).round().to_string());
                self.sim_run("adb", &["-s", &serial, "shell", "input", "tap", &px, &py]).await.map(|_| ())
            }
        }
    }

    /// Drag from one point to another (0..1), for scrolling and swipes.
    pub async fn sim_swipe(&self, id: &str, from: (f64, f64), to: (f64, f64)) -> Result<(), String> {
        let c = |v: f64| v.clamp(0.0, 1.0);
        match split(id)? {
            ("ios", udid) => {
                let steps = 8;
                let points: Vec<Value> = (0..=steps)
                    .map(|i| {
                        let t = i as f64 / steps as f64;
                        let kind = if i == 0 { "begin" } else if i == steps { "end" } else { "move" };
                        serde_json::json!({ "type": kind, "x": c(from.0 + (to.0 - from.0) * t), "y": c(from.1 + (to.1 - from.1) * t) })
                    })
                    .collect();
                self.serve_sim(&["gesture", &Value::Array(points).to_string(), "-d", udid]).await
            }
            (_, avd) => {
                let serial = self.android_serial(avd).await?;
                let (w, h) = self.android_size(&serial).await?;
                let px = |v: f64, size: f64| (c(v) * size).round().to_string();
                self.sim_run(
                    "adb",
                    &[
                        "-s",
                        &serial,
                        "shell",
                        "input",
                        "swipe",
                        &px(from.0, w),
                        &px(from.1, h),
                        &px(to.0, w),
                        &px(to.1, h),
                        "300",
                    ],
                )
                .await
                .map(|_| ())
            }
        }
    }

    /// Type text into the focused field.
    pub async fn sim_type(&self, id: &str, text: &str) -> Result<(), String> {
        if text.is_empty() {
            return Ok(());
        }
        match split(id)? {
            ("ios", udid) => self.serve_sim(&["type", "-d", udid, "--", text]).await,
            (_, avd) => {
                let serial = self.android_serial(avd).await?;
                // `input text` goes through a shell on the device: spaces are %s, the rest quoted.
                let escaped = format!("'{}'", text.replace('\'', "'\\''").replace(' ', "%s"));
                self.sim_run("adb", &["-s", &serial, "shell", "input", "text", &escaped]).await.map(|_| ())
            }
        }
    }

    /// Press a button: home, back (Android), lock, volume_up, volume_down, enter, delete.
    pub async fn sim_button(&self, id: &str, name: &str) -> Result<(), String> {
        match split(id)? {
            ("ios", udid) => {
                let button = match name {
                    "home" => "home",
                    "lock" => "side_button",
                    "enter" => return self.serve_sim(&["type", "-d", udid, "--", "\n"]).await,
                    other => other,
                };
                self.serve_sim(&["button", button, "-d", udid]).await
            }
            (_, avd) => {
                let key = match name {
                    "home" => "KEYCODE_HOME",
                    "back" => "KEYCODE_BACK",
                    "lock" => "KEYCODE_POWER",
                    "volume_up" => "KEYCODE_VOLUME_UP",
                    "volume_down" => "KEYCODE_VOLUME_DOWN",
                    "enter" => "KEYCODE_ENTER",
                    "delete" => "KEYCODE_DEL",
                    "recents" => "KEYCODE_APP_SWITCH",
                    other => return Err(format!("unknown button {other}")),
                };
                let serial = self.android_serial(avd).await?;
                self.sim_run("adb", &["-s", &serial, "shell", "input", "keyevent", key]).await.map(|_| ())
            }
        }
    }

    /// Install an app: a `.app` folder (iOS simulator build) or an `.apk`.
    pub async fn sim_install(&self, id: &str, path: &str) -> Result<(), String> {
        if !Path::new(path).exists() {
            return Err(format!("{path} does not exist"));
        }
        match split(id)? {
            ("ios", udid) => self.sim_run("xcrun", &["simctl", "install", udid, path]).await.map(|_| ()),
            (_, avd) => {
                let serial = self.android_serial(avd).await?;
                self.sim_run("adb", &["-s", &serial, "install", "-r", path]).await.map(|_| ())
            }
        }
    }

    /// Open an installed app by its bundle id (iOS) or package name (Android).
    pub async fn sim_launch(&self, id: &str, app: &str) -> Result<(), String> {
        match split(id)? {
            ("ios", udid) => self
                .sim_run("xcrun", &["simctl", "launch", "--terminate-running-process", udid, app])
                .await
                .map(|_| ()),
            (_, avd) => {
                let serial = self.android_serial(avd).await?;
                self.sim_run(
                    "adb",
                    &[
                        "-s",
                        &serial,
                        "shell",
                        "monkey",
                        "-p",
                        app,
                        "-c",
                        "android.intent.category.LAUNCHER",
                        "1",
                    ],
                )
                .await
                .map(|_| ())
            }
        }
    }

    /// The device a bot means: an id, a name (exact, then contained), or the one booted device.
    pub async fn sim_find(&self, key: Option<&str>) -> Result<SimDevice, String> {
        let status = self.sim_status().await;
        let all: Vec<SimDevice> = status.ios.devices.into_iter().chain(status.android.devices).collect();
        let key = key.map(str::trim).filter(|k| !k.is_empty());
        let found = match key {
            Some(k) => all
                .iter()
                .find(|d| d.id == k || d.name.eq_ignore_ascii_case(k))
                .or_else(|| all.iter().find(|d| d.name.to_lowercase().contains(&k.to_lowercase()))),
            None => {
                let booted: Vec<&SimDevice> = all.iter().filter(|d| d.state == "booted").collect();
                match booted.as_slice() {
                    [one] => Some(*one),
                    [] => {
                        return Err(
                            "no device is booted: boot one with sim_boot (sim_list shows them)".into()
                        );
                    }
                    _ => return Err("several devices are booted: name one".into()),
                }
            }
        };
        found
            .cloned()
            .ok_or_else(|| format!("no device called {:?}: sim_list shows them", key.unwrap_or_default()))
    }
}

/// "ios:<udid>" → ("ios", udid).
fn split(id: &str) -> Result<(&str, &str), String> {
    match id.split_once(':') {
        Some((p @ ("ios" | "android"), rest)) if !rest.is_empty() => Ok((p, rest)),
        _ => Err(format!("{id:?} is not a device id")),
    }
}

/// A working Java runtime (macOS has a `java` stub that only says to install one).
fn java_ok() -> bool {
    brew_jdk().is_some()
        || std::process::Command::new("/usr/libexec/java_home").output().is_ok_and(|o| o.status.success())
}

/// Homebrew's OpenJDK, which is not linked where macOS looks.
fn brew_jdk() -> Option<PathBuf> {
    [
        "/opt/homebrew/opt/openjdk/libexec/openjdk.jdk/Contents/Home",
        "/usr/local/opt/openjdk/libexec/openjdk.jdk/Contents/Home",
    ]
    .iter()
    .map(PathBuf::from)
    .find(|p| p.is_dir())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn device_ids_name_their_platform() {
        assert_eq!(split("ios:ABC-1").unwrap(), ("ios", "ABC-1"));
        assert_eq!(split("android:Bosun_Pixel").unwrap(), ("android", "Bosun_Pixel"));
        assert!(split("windows:x").is_err());
        assert!(split("ios:").is_err());
    }
}
