//! Add a server over SSH, with a stand-in `ssh` (`tests/fixtures/fake-ssh`) that runs the real
//! remote scripts in a fake home with stand-in `uname`, `launchctl`, `docker`, `systemctl`…
//! Nothing here connects anywhere or touches launchd or Docker.

mod common;

use std::path::{Path, PathBuf};
use std::time::Duration;

use bosun_cli::Client;
use common::*;
use serde_json::{Value, json};

struct Fake {
    dir: tempfile::TempDir,
}

/// The owner's case: an alias `m1` for the Mac `mac-pro` as another user (with its own key), and
/// that Mac on the tailnet too (`fixtures/fake-ssh/local-net/tailscale`).
const SSH_CONFIG: &str = "Host m1\n  HostName mac-pro\n  User m1pro\n  IdentityFile ~/.ssh/id_ed25519\nHost mac-mini linux-box\nHost *.corp\nHost *\n  User me\n";

fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/fake-ssh")
}

impl Fake {
    /// `ssh` and `docker` are links to the checked-in stand-ins, which keep their state next to
    /// the link. Not new scripts: macOS scans each new executable on its first run, one at a time
    /// across the machine, which made these tests wait seconds under load.
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let d = dir.path();
        std::os::unix::fs::symlink(fixture().join("ssh"), d.join("ssh")).unwrap();
        std::os::unix::fs::symlink(fixture().join("local-docker"), d.join("docker")).unwrap();
        std::fs::write(d.join("ssh_config"), SSH_CONFIG).unwrap();
        Self { dir }
    }
    fn path(&self) -> &Path {
        self.dir.path()
    }
    fn remote(&self, host: &str) -> PathBuf {
        self.path().join("remote").join(host).join("home")
    }
    fn calls(&self) -> String {
        std::fs::read_to_string(self.path().join("remote/calls.log")).unwrap_or_default()
    }
    /// A daemon whose `ssh` and Docker are the stand-ins, with binaries to copy.
    async fn start(&self, home: &Path) -> bosund::Handle {
        self.start_bins(home, true).await
    }
    /// Without binaries at hand, a Linux machine without Docker cannot be installed (unless this
    /// Mac happens to have cargo-zigbuild).
    async fn start_bins(&self, home: &Path, bins: bool) -> bosund::Handle {
        self.start_from(home, bins, None).await
    }
    /// As a packaged app: nothing to build from, the binaries come from a release at `url`.
    async fn start_release(&self, home: &Path, url: &str) -> bosund::Handle {
        self.start_from(home, false, Some(url.to_string())).await
    }
    async fn start_from(&self, home: &Path, bins: bool, release: Option<String>) -> bosund::Handle {
        let d = self.path().to_path_buf();
        start_with(home, move |c| {
            c.release_url = release;
            c.ssh_bin = d.join("ssh");
            c.docker_bin = d.join("docker");
            c.ssh_config = Some(d.join("ssh_config"));
            c.server_bins = bins.then(|| fixture().join("bins"));
            // A checked-in stand-in: a script written just now can take seconds to start the
            // first time on macOS, longer than the daemon waits for tailscale.
            c.net_bin = Some(fixture().join("local-net"));
            c.ssh_keyscan_bin = fixture().join("ssh-keyscan");
            c.ssh_known_hosts = Some(d.join("known_hosts"));
        })
        .await
    }
}

impl Drop for Fake {
    fn drop(&mut self) {
        // Stand-in daemons the fake launchctl or systemctl started.
        for host in ["mac-mini", "mac-pro", "nodocker-box", "linux-box"] {
            for f in [".fake/bosund.pid", ".bosun-server/bosund.pid"] {
                if let Ok(pid) = std::fs::read_to_string(self.remote(host).join(f)) {
                    let _ = std::process::Command::new("kill").arg(pid.trim()).status();
                }
            }
        }
    }
}

async fn finished(c: &Client, id: &str) -> Value {
    for _ in 0..400 {
        let job = c.call("server.job", json!({ "id": id })).await.unwrap();
        if job["state"] != "running" {
            return job;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("the job did not finish");
}

fn states(job: &Value) -> Vec<(String, String)> {
    job["steps"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| (s["key"].as_str().unwrap().to_string(), s["state"].as_str().unwrap().to_string()))
        .collect()
}

#[tokio::test]
async fn targets_merge_an_alias_with_the_tailscale_peer_it_reaches() {
    let fake = Fake::new();
    let home = tempfile::tempdir().unwrap();
    let h = fake.start(home.path()).await;
    let c = client(&h).await;
    let t = c.call("server.targets", Value::Null).await.unwrap();
    let rows: Vec<String> = t["machines"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| {
            format!(
                "{} {} {}@{} ts={} online={}",
                m["target"].as_str().unwrap(),
                m["os"].as_str().unwrap(),
                m["user"].as_str().unwrap(),
                m["hostname"].as_str().unwrap(),
                m["tailscale"].as_str().unwrap(),
                m["online"]
            )
        })
        .collect();
    // `ssh -G m1` (through the config) reaches mac-pro as m1pro: one row, the alias its target.
    // Online first, then SSH-config-only machines, then offline peers; the phone is not offered.
    assert_eq!(
        rows,
        [
            "m1 macOS m1pro@mac-pro ts=mac-pro.tail.ts.net online=true",
            "linux-box  me@linux-box ts= online=null",
            "mac-mini  me@mac-mini ts= online=null",
            "nas.tail.ts.net linux me@nas.tail.ts.net ts=nas.tail.ts.net online=false",
        ]
    );
    assert_eq!(t["machines"][3]["last_seen"], 1_796_889_600_000i64);
    // Every alias and peer was resolved with `ssh -G`, through the same config file.
    let calls = fake.calls();
    assert!(
        calls.contains(&format!("-G\n-F\n{}\n--\nm1\n--end", fake.path().join("ssh_config").display())),
        "{calls}"
    );
    h.stop().await;
}

#[tokio::test]
async fn a_refused_key_offers_the_alias_another_user_and_the_copy_command() {
    let fake = Fake::new();
    let home = tempfile::tempdir().unwrap();
    let h = fake.start(home.path()).await;
    let c = client(&h).await;
    // mac-pro only lets m1pro in (the alias's user and key).
    std::fs::create_dir_all(fake.path().join("remote/mac-pro")).unwrap();
    std::fs::write(fake.path().join("remote/mac-pro/users"), "m1pro\n").unwrap();

    // Its Tailscale name connects as this computer's user, and is refused.
    let e = c.call("server.check", json!({ "target": "mac-pro.tail.ts.net" })).await.unwrap_err();
    assert!(e.message.contains("did not accept this computer's SSH key"), "{e}");
    let alt = c.call("server.alternatives", json!({ "target": "mac-pro.tail.ts.net" })).await.unwrap();
    assert_eq!((alt["user"].as_str(), alt["hostname"].as_str()), (Some("me"), Some("mac-pro.tail.ts.net")));
    assert_eq!(
        alt["aliases"].as_array().unwrap().iter().map(|m| m["alias"].as_str().unwrap()).collect::<Vec<_>>(),
        ["m1"],
        "{alt}"
    );
    assert_eq!(alt["copy_id"], "ssh-copy-id mac-pro.tail.ts.net");

    // (a) the alias gets in; (b) so does the right user, typed.
    let check = c.call("server.check", json!({ "target": "m1" })).await.unwrap();
    assert_eq!(
        (check["user"].as_str(), check["method"].as_str()),
        (Some("m1pro"), Some("launchd")),
        "{check}"
    );
    let check = c.call("server.check", json!({ "target": "m1pro@mac-pro.tail.ts.net" })).await.unwrap();
    assert_eq!(check["user"], "m1pro");
    // The alias itself refused: nothing else reaches that machine.
    let alt = c.call("server.alternatives", json!({ "target": "m1" })).await.unwrap();
    assert!(alt["aliases"].as_array().unwrap().is_empty(), "{alt}");
    assert!(c.call("server.alternatives", json!({ "target": "-oProxyCommand=x" })).await.is_err());
    h.stop().await;
}

#[tokio::test]
async fn the_check_says_what_it_found_and_what_to_do() {
    let fake = Fake::new();
    let home = tempfile::tempdir().unwrap();
    let h = fake.start_bins(home.path(), false).await;
    let c = client(&h).await;
    let check = |t: &'static str| c.call("server.check", json!({ "target": t }));

    let mac = check("me@mac-mini").await.unwrap();
    assert_eq!(mac["os"], "Darwin");
    assert_eq!(mac["method"], "launchd", "{mac}");
    let ids: Vec<&str> =
        mac["methods"].as_array().unwrap().iter().map(|m| m["id"].as_str().unwrap()).collect();
    assert_eq!(ids, ["launchd", "nohup"]);
    // Its login shell finds Claude Code (its sign-in is not known over SSH on macOS); a plain ssh PATH would not.
    assert_eq!(
        mac["agents"],
        json!([{ "harness": "claude", "name": "Claude Code", "path": format!("{}/agents/claude", fixture().join("stubs").display()), "version": "2.1.3", "signed_in": null }])
    );
    assert_eq!((mac["address"].as_str(), mac["listen_ip"].as_str()), (Some("localhost"), Some("::1")));
    assert_eq!(mac["port"], 7717);

    let linux = check("linux-box").await.unwrap();
    assert_eq!(
        (linux["method"].as_str(), linux["arch"].as_str(), linux["docker"].as_str()),
        (Some("docker"), Some("amd64"), Some("ok"))
    );
    // No agent CLIs there.
    assert_eq!(linux["agents"], json!([]));
    assert_eq!(
        (linux["address"].as_str(), linux["listen_ip"].as_str()),
        (Some("10.0.0.9"), Some("10.0.0.9"))
    );
    assert!(linux["warnings"][0].as_str().unwrap().contains("local network only"));

    let zig =
        std::process::Command::new("sh").args(["-c", "command -v cargo-zigbuild && command -v zig"]).output();
    if !zig.is_ok_and(|o| o.status.success()) {
        let none = check("nodocker-box").await.unwrap();
        assert!(none["methods"].as_array().unwrap().iter().all(|m| m["available"] == false), "{none}");
        assert!(none["blockers"][0].as_str().unwrap().contains("cargo-zigbuild"), "{none}");
        let docker = none["methods"].as_array().unwrap().iter().find(|m| m["id"] == "docker").unwrap();
        assert!(
            docker["reason"].as_str().unwrap().starts_with("Docker is not installed on nodocker-box"),
            "{none}"
        );
    }

    let denied =
        c.call("server.check", json!({ "target": "pi@denied-box", "method": "docker" })).await.unwrap();
    assert!(denied["blockers"][0].as_str().unwrap().contains("sudo usermod -aG docker"), "{denied}");
    // Unknown methods and networks never reach ssh.
    for bad in [
        json!({ "target": "linux-box", "method": "sudo" }),
        json!({ "target": "linux-box", "network": "public" }),
    ] {
        assert_eq!(
            c.call("server.check", bad).await.unwrap_err().code,
            bosun_proto::codes::INVALID_PARAMS as i64
        );
    }

    let locked = check("me@locked-box").await.unwrap_err();
    assert!(locked.message.contains("ssh-copy-id me@locked-box"), "{locked}");
    let hostkey = check("hostkey-box").await.unwrap_err();
    assert!(hostkey.message.contains("does not know hostkey-box's host key"), "{hostkey}");

    // A target that ssh would read as an option never reaches ssh.
    let before = fake.calls();
    for bad in ["-oProxyCommand=touch /tmp/x", "a;b", "$(id)"] {
        let e = c.call("server.check", json!({ "target": bad })).await.unwrap_err();
        assert_eq!(e.code, bosun_proto::codes::INVALID_PARAMS as i64, "{bad}");
    }
    assert_eq!(fake.calls(), before);

    // No Docker on this computer: say so before anything is sent.
    std::fs::create_dir_all(fake.path().join("local-docker")).unwrap();
    std::fs::write(fake.path().join("local-docker/off"), "").unwrap();
    let linux = c.call("server.check", json!({ "target": "linux-box", "method": "docker" })).await.unwrap();
    assert!(
        linux["blockers"][0].as_str().unwrap().contains("Docker is not running on this computer"),
        "{linux}"
    );

    // Every ssh call: no password prompt, no agent or port forwarding, the target after `--`.
    let calls = fake.calls();
    for call in calls.split("--end\n").filter(|c| !c.is_empty()) {
        let args: Vec<&str> = call.lines().collect();
        if args.first() == Some(&"-G") {
            assert_eq!(args[args.len() - 2], "--", "{args:?}");
            continue;
        }
        for must in
            ["BatchMode=yes", "ConnectTimeout=10", "ForwardAgent=no", "ClearAllForwardings=yes", "-a", "-T"]
        {
            assert!(args.contains(&must), "{must} missing in {args:?}");
        }
        assert!(!args.contains(&"-A"));
        let dd = args.iter().position(|a| *a == "--").unwrap();
        assert!(!args[dd + 1].starts_with('-'));
        assert_eq!(args.len(), dd + 3, "one target and one command after --");
    }
    h.stop().await;
}

#[tokio::test]
async fn a_mac_is_installed_with_launchd_paired_once_and_removed() {
    let fake = Fake::new();
    let home = tempfile::tempdir().unwrap();
    let h = fake.start(home.path()).await;
    let c = client(&h).await;

    let job = c.call("server.install", json!({ "target": "me@mac-mini", "port": 7801 })).await.unwrap();
    assert_eq!(job["state"], "running");
    let job = finished(&c, job["id"].as_str().unwrap()).await;
    assert_eq!(job["state"], "done", "{job}");
    assert_eq!(
        states(&job),
        ["check", "build", "send", "start", "listen", "pair"].map(|k| (k.to_string(), "done".to_string()))
    );
    assert_eq!(job["link_ready"], true);
    // The link is not in the job and never in its log.
    assert!(!job.to_string().contains("code="), "{job}");

    // The app takes the link once.
    let link = c.call("server.take_link", json!({ "id": job["id"] })).await.unwrap();
    let link = link["link"].as_str().unwrap();
    assert!(link.starts_with("bosun://pair/localhost:7801?code=2222"), "{link}");
    assert!(c.call("server.take_link", json!({ "id": job["id"] })).await.is_err());

    // On the "remote": binaries in ~/.bosun-server/bin, a launchd agent on loopback and the
    // chosen port, listening on its Tailscale address. Nothing outside the home folder.
    let remote = fake.remote("mac-mini");
    assert!(remote.join(".bosun-server/bin/bosund").is_file());
    assert!(remote.join(".bosun-server/bin/bosun").is_file());
    let plist = std::fs::read_to_string(remote.join("Library/LaunchAgents/org.bosun.server.plist")).unwrap();
    assert!(plist.contains("<key>BOSUN_BIND</key><string>127.0.0.1</string>"), "{plist}");
    assert!(plist.contains("<key>BOSUN_PORT</key><string>7801</string>"));
    assert!(plist.contains("<key>KeepAlive</key><true/>"));
    let rpc = std::fs::read_to_string(remote.join(".fake/rpc.log")).unwrap();
    assert_eq!(rpc.trim(), r#"host.listen {"ip":"::1"}"#);

    let list = c.call("server.list", Value::Null).await.unwrap();
    assert_eq!(list.as_array().unwrap().len(), 1);
    assert_eq!(
        (list[0]["method"].as_str(), list[0]["host_id"].as_str()),
        (Some("launchd"), Some("host_fake1"))
    );
    assert_eq!(list[0]["target"], "me@mac-mini");

    // Again: it is there and running, so it only pairs.
    let again = c.call("server.install", json!({ "target": "me@mac-mini", "port": 7801 })).await.unwrap();
    let again = finished(&c, again["id"].as_str().unwrap()).await;
    assert_eq!(again["state"], "done", "{again}");
    assert_eq!(states(&again).iter().map(|(k, _)| k.as_str()).collect::<Vec<_>>(), ["check", "pair"]);
    assert_eq!(c.call("server.list", Value::Null).await.unwrap().as_array().unwrap().len(), 1);

    // Remove, keeping the data.
    let list = c.call("server.list", Value::Null).await.unwrap();
    let id = list[0]["id"].as_str().unwrap();
    c.call("server.remove", json!({ "id": id, "delete_data": false })).await.unwrap();
    assert!(!remote.join("Library/LaunchAgents/org.bosun.server.plist").exists());
    assert!(!remote.join(".bosun-server/bin").exists());
    assert!(remote.join(".bosun-server/data").is_dir());
    assert!(!remote.join(".fake/bosund.pid").exists());
    assert!(c.call("server.list", Value::Null).await.unwrap().as_array().unwrap().is_empty());
    h.stop().await;
}

#[tokio::test]
async fn linux_with_docker_gets_the_image_streamed_and_run_on_one_address() {
    let fake = Fake::new();
    let home = tempfile::tempdir().unwrap();
    let h = fake.start(home.path()).await;
    let c = client(&h).await;
    let job = c.call("server.install", json!({ "target": "linux-box" })).await.unwrap();
    let job = finished(&c, job["id"].as_str().unwrap()).await;
    assert_eq!(job["state"], "done", "{job}");
    assert_eq!(
        states(&job).iter().map(|(k, _)| k.as_str()).collect::<Vec<_>>(),
        ["check", "build", "send", "start", "pair"]
    );
    let local = std::fs::read_to_string(fake.path().join("local-docker/calls.log")).unwrap();
    let arch_build = local.lines().find(|l| l.starts_with("docker buildx build")).expect("built here");
    assert!(arch_build.contains("--platform linux/amd64 --load"), "{arch_build}");
    // Tagged with the version, the git commit and the chip.
    let tag = arch_build.split(" -t ").nth(1).unwrap().split(' ').next().unwrap().to_string();
    assert!(tag.starts_with("bosund:0.1.0-") && tag.ends_with("-amd64") && tag.len() > 20, "{arch_build}");

    let remote = fake.remote("linux-box").join(".fake/docker");
    assert!(std::fs::read_to_string(remote.join("loaded-bytes")).unwrap().trim().parse::<u64>().unwrap() > 0);
    let run = std::fs::read_to_string(remote.join("run.args")).unwrap();
    let run: Vec<&str> = run.lines().collect();
    for pair in [
        ["-p", "10.0.0.9:7717:7717"],
        ["--restart", "unless-stopped"],
        ["-v", "bosund-data:/data"],
        ["--name", "bosund"],
    ] {
        assert!(run.windows(2).any(|w| w == pair), "{pair:?} in {run:?}");
    }
    let link = c.call("server.take_link", json!({ "id": job["id"] })).await.unwrap();
    assert!(link["link"].as_str().unwrap().starts_with("bosun://pair/10.0.0.9:7717?code="));

    let list = c.call("server.list", Value::Null).await.unwrap();
    assert_eq!(
        (list[0]["method"].as_str(), list[0]["host_id"].as_str()),
        (Some("docker"), Some("host_docker1"))
    );
    c.call("server.remove", json!({ "id": list[0]["id"], "delete_data": true })).await.unwrap();
    assert!(!remote.join("container").exists());
    assert!(remote.join("volume-removed").exists());
    // Our image goes too.
    assert_eq!(std::fs::read_to_string(remote.join("rmi")).unwrap().trim(), tag);
    h.stop().await;
}

#[tokio::test]
async fn linux_without_docker_uses_systemd_when_a_linux_build_is_at_hand() {
    // With Linux binaries to copy (as a cargo-zigbuild build would give), no Docker is needed.
    let fake = Fake::new();
    let home = tempfile::tempdir().unwrap();
    let h = fake.start(home.path()).await;
    let c = client(&h).await;
    let job = c.call("server.install", json!({ "target": "nodocker-box" })).await.unwrap();
    let job = finished(&c, job["id"].as_str().unwrap()).await;
    assert_eq!(job["state"], "done", "{job}");
    let remote = fake.remote("nodocker-box");
    let unit = std::fs::read_to_string(remote.join(".config/systemd/user/bosund.service")).unwrap();
    assert!(unit.contains("Environment=BOSUN_BIND=127.0.0.1"), "{unit}");
    assert!(job["log"].to_string().contains("enable-linger"), "{job}");
    let list = c.call("server.list", Value::Null).await.unwrap();
    c.call("server.remove", json!({ "id": list[0]["id"] })).await.unwrap();
    assert!(!remote.join(".config/systemd/user/bosund.service").exists());
    h.stop().await;
}

#[tokio::test]
async fn a_failed_key_fails_the_job_with_what_to_run() {
    let fake = Fake::new();
    let home = tempfile::tempdir().unwrap();
    let h = fake.start(home.path()).await;
    let c = client(&h).await;
    let job = c.call("server.install", json!({ "target": "me@locked-box" })).await.unwrap();
    let job = finished(&c, job["id"].as_str().unwrap()).await;
    assert_eq!(job["state"], "failed");
    assert!(job["error"].as_str().unwrap().contains("ssh-copy-id me@locked-box"), "{job}");
    assert_eq!(states(&job), [("check".to_string(), "failed".to_string())]);
    h.stop().await;
}

#[tokio::test]
async fn a_paired_device_cannot_add_servers() {
    let fake = Fake::new();
    let home = tempfile::tempdir().unwrap();
    let h = fake.start(home.path()).await;
    let c = client(&h).await;
    let r = c.call("host.pair_link", Value::Null).await.unwrap();
    let (url, code) = bosun_proto::parse_pair_link(r["link"].as_str().unwrap()).unwrap();
    let (device, _) = Client::pair(&url, &code, "Phone").await.unwrap();
    for (m, p) in [
        ("server.targets", Value::Null),
        ("server.check", json!({ "target": "mac-mini" })),
        ("server.install", json!({ "target": "mac-mini" })),
        ("server.list", Value::Null),
        ("server.remove", json!({ "id": "x" })),
    ] {
        let e = device.call(m, p).await.unwrap_err();
        assert_eq!(e.code, bosun_proto::codes::REFUSED as i64, "{m}");
    }
    assert!(fake.calls().is_empty());
    h.stop().await;
}

#[tokio::test]
async fn an_unknown_host_key_is_shown_and_trusted_on_request() {
    let fake = Fake::new();
    let home = tempfile::tempdir().unwrap();
    let h = fake.start(home.path()).await;
    let c = client(&h).await;
    assert!(c.call("server.check", json!({ "target": "hostkey-box" })).await.is_err());

    let key = c.call("server.hostkey", json!({ "target": "hostkey-box" })).await.unwrap();
    assert_eq!(key["fingerprint"], "SHA256:+DiY3wvvV6TuJJhbpZisF/zLDA0zPMSvHdkr4UvCOqU");
    assert_eq!((key["host"].as_str(), key["key_type"].as_str()), (Some("hostkey-box"), Some("ssh-ed25519")));

    // Only the key the owner saw is trusted.
    let known = fake.path().join("known_hosts");
    let wrong = json!({ "target": "hostkey-box", "fingerprint": "SHA256:somethingelse" });
    assert_eq!(c.call("server.trust_key", wrong).await.unwrap_err().code, bosun_proto::codes::REFUSED as i64);
    assert!(!known.exists());

    let right = json!({ "target": "hostkey-box", "fingerprint": key["fingerprint"] });
    c.call("server.trust_key", right.clone()).await.unwrap();
    c.call("server.trust_key", right).await.unwrap();
    let text = std::fs::read_to_string(&known).unwrap();
    assert_eq!(text.lines().count(), 1, "once: {text}");
    assert!(text.starts_with("hostkey-box ssh-ed25519 AAAAC3"), "{text}");
    use std::os::unix::fs::PermissionsExt;
    assert_eq!(std::fs::metadata(&known).unwrap().permissions().mode() & 0o777, 0o600);

    let check = c.call("server.check", json!({ "target": "hostkey-box" })).await.unwrap();
    assert_eq!(check["method"], "docker", "{check}");
    // Strict checking stays on, with the chosen known_hosts file.
    assert!(fake.calls().contains("StrictHostKeyChecking=yes"));
    assert!(fake.calls().contains(&format!("UserKnownHostsFile={}", known.display())));
    h.stop().await;
}

#[tokio::test]
async fn a_busy_port_or_a_stopped_service_shows_in_the_check() {
    let fake = Fake::new();
    let home = tempfile::tempdir().unwrap();
    let h = fake.start(home.path()).await;
    let c = client(&h).await;
    let remote = fake.remote("mac-mini");
    std::fs::create_dir_all(remote.join(".fake")).unwrap();
    std::fs::write(remote.join(".fake/busy-ports"), "7717\n").unwrap();
    let check = c.call("server.check", json!({ "target": "mac-mini" })).await.unwrap();
    assert!(check["blockers"][0].as_str().unwrap().contains("Port 7717 is already in use"), "{check}");
    let other = c.call("server.check", json!({ "target": "mac-mini", "port": 7802 })).await.unwrap();
    assert!(other["blockers"].as_array().unwrap().is_empty(), "{other}");
    std::fs::remove_file(remote.join(".fake/busy-ports")).unwrap();

    // Installed, then its service stopped: the plan installs again rather than only pairing.
    let job = c.call("server.install", json!({ "target": "mac-mini" })).await.unwrap();
    assert_eq!(finished(&c, job["id"].as_str().unwrap()).await["state"], "done");
    let check = c.call("server.check", json!({ "target": "mac-mini" })).await.unwrap();
    assert_eq!(check["method"], "pair", "{check}");
    let pid = std::fs::read_to_string(remote.join(".fake/bosund.pid")).unwrap();
    std::process::Command::new("kill").arg(pid.trim()).status().unwrap();
    for _ in 0..50 {
        if !std::process::Command::new("kill").args(["-0", pid.trim()]).status().unwrap().success() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let check = c.call("server.check", json!({ "target": "mac-mini" })).await.unwrap();
    assert_eq!(check["method"], "launchd", "{check}");
    h.stop().await;
}

#[tokio::test]
async fn installing_again_replaces_the_install_and_remove_can_delete_the_data() {
    let fake = Fake::new();
    let home = tempfile::tempdir().unwrap();
    let h = fake.start(home.path()).await;
    let c = client(&h).await;
    let remote = fake.remote("mac-mini");
    let job = c.call("server.install", json!({ "target": "mac-mini", "port": 7801 })).await.unwrap();
    assert_eq!(finished(&c, job["id"].as_str().unwrap()).await["state"], "done");
    let first = std::fs::read_to_string(remote.join(".fake/bosund.pid")).unwrap();

    // Another port is a new install over the old one: one plist, one server, the new port.
    let job = c
        .call("server.install", json!({ "target": "mac-mini", "port": 7803, "method": "launchd" }))
        .await
        .unwrap();
    let job = finished(&c, job["id"].as_str().unwrap()).await;
    assert_eq!(job["state"], "done", "{job}");
    assert!(states(&job).iter().any(|(k, _)| k == "send"), "{job}");
    let plist = std::fs::read_to_string(remote.join("Library/LaunchAgents/org.bosun.server.plist")).unwrap();
    assert!(plist.contains("<key>BOSUN_PORT</key><string>7803</string>"), "{plist}");
    assert_ne!(std::fs::read_to_string(remote.join(".fake/bosund.pid")).unwrap(), first);
    let list = c.call("server.list", Value::Null).await.unwrap();
    assert_eq!(list.as_array().unwrap().len(), 1, "{list}");
    let link = c.call("server.take_link", json!({ "id": job["id"] })).await.unwrap();
    assert!(link["link"].as_str().unwrap().starts_with("bosun://pair/localhost:7803?"));

    c.call("server.remove", json!({ "id": list[0]["id"], "delete_data": true })).await.unwrap();
    assert!(!remote.join(".bosun-server").exists());
    assert!(!remote.join("Library/LaunchAgents/org.bosun.server.plist").exists());
    h.stop().await;
}

#[tokio::test]
async fn files_and_containers_bosun_did_not_make_are_left_alone() {
    let fake = Fake::new();
    let home = tempfile::tempdir().unwrap();
    let h = fake.start(home.path()).await;
    let c = client(&h).await;

    // A launchd agent with our label that Bosun did not write.
    let remote = fake.remote("mac-mini");
    let plist = remote.join("Library/LaunchAgents/org.bosun.server.plist");
    std::fs::create_dir_all(plist.parent().unwrap()).unwrap();
    std::fs::write(&plist, "<plist>someone else's</plist>\n").unwrap();
    let job = c.call("server.install", json!({ "target": "mac-mini" })).await.unwrap();
    let job = finished(&c, job["id"].as_str().unwrap()).await;
    assert_eq!(job["state"], "failed", "{job}");
    assert!(job["error"].as_str().unwrap().contains("Bosun did not write it"), "{job}");
    assert_eq!(std::fs::read_to_string(&plist).unwrap(), "<plist>someone else's</plist>\n");

    // A container called bosund without our label.
    let docker = fake.remote("linux-box").join(".fake/docker");
    std::fs::create_dir_all(&docker).unwrap();
    std::fs::write(docker.join("container"), "").unwrap();
    std::fs::write(docker.join("foreign"), "").unwrap();
    let job = c.call("server.install", json!({ "target": "linux-box" })).await.unwrap();
    let job = finished(&c, job["id"].as_str().unwrap()).await;
    assert_eq!(job["state"], "failed", "{job}");
    assert!(job["error"].as_str().unwrap().contains("Bosun did not make it"), "{job}");
    assert!(docker.join("container").exists());
    assert!(!std::fs::read_to_string(docker.join("calls.log")).unwrap().contains("docker rm "));
    h.stop().await;
}

#[tokio::test]
async fn an_install_can_be_cancelled_and_a_gone_server_forgotten() {
    let fake = Fake::new();
    let home = tempfile::tempdir().unwrap();
    let h = fake.start(home.path()).await;
    let c = client(&h).await;
    let remote = fake.remote("mac-mini");
    std::fs::create_dir_all(remote.join(".fake")).unwrap();
    std::fs::write(remote.join(".fake/slow"), "").unwrap();
    let job = c.call("server.install", json!({ "target": "mac-mini" })).await.unwrap();
    let id = job["id"].as_str().unwrap().to_string();
    for _ in 0..400 {
        let j = c.call("server.job", json!({ "id": id })).await.unwrap();
        if j["steps"].as_array().unwrap().iter().any(|s| s["key"] == "start" && s["state"] == "running") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    let started = std::time::Instant::now();
    c.call("server.cancel", json!({ "id": id })).await.unwrap();
    let job = finished(&c, &id).await;
    assert!(started.elapsed() < Duration::from_secs(5), "cancel stops the ssh at once");
    assert_eq!(job["state"], "failed");
    assert!(job["error"].as_str().unwrap().starts_with("Cancelled"), "{job}");
    assert!(c.call("server.list", Value::Null).await.unwrap().as_array().unwrap().is_empty());
    assert!(c.call("server.cancel", json!({ "id": "nope" })).await.is_err());

    // A server that is gone can be dropped from the list without contacting it.
    std::fs::remove_file(remote.join(".fake/slow")).unwrap();
    let job = c.call("server.install", json!({ "target": "mac-mini" })).await.unwrap();
    assert_eq!(finished(&c, job["id"].as_str().unwrap()).await["state"], "done");
    let list = c.call("server.list", Value::Null).await.unwrap();
    let before = fake.calls();
    c.call("server.forget", json!({ "id": list[0]["id"] })).await.unwrap();
    assert_eq!(fake.calls(), before, "forget sends nothing");
    assert!(c.call("server.list", Value::Null).await.unwrap().as_array().unwrap().is_empty());
    assert!(remote.join("Library/LaunchAgents/org.bosun.server.plist").exists());
    h.stop().await;
}

#[tokio::test]
async fn run_until_restart_starts_it_in_the_background_and_remove_stops_it() {
    let fake = Fake::new();
    let home = tempfile::tempdir().unwrap();
    let h = fake.start(home.path()).await;
    let c = client(&h).await;
    let remote = fake.remote("mac-mini");
    let job = c
        .call(
            "server.install",
            json!({ "target": "mac-mini", "method": "nohup", "network": "tailscale", "port": 7804 }),
        )
        .await
        .unwrap();
    let job = finished(&c, job["id"].as_str().unwrap()).await;
    assert_eq!(job["state"], "done", "{job}");
    assert_eq!(
        states(&job),
        ["check", "build", "send", "start", "listen", "pair"].map(|k| (k.to_string(), "done".to_string()))
    );
    // No launchd agent; a pid file for a running bosund.
    assert!(!remote.join("Library/LaunchAgents/org.bosun.server.plist").exists());
    let pid = std::fs::read_to_string(remote.join(".bosun-server/bosund.pid")).unwrap();
    assert!(std::process::Command::new("kill").args(["-0", pid.trim()]).status().unwrap().success());
    let install = std::fs::read_to_string(remote.join(".bosun-server/install")).unwrap();
    assert!(install.contains("method=nohup") && install.contains("port=7804"), "{install}");
    let list = c.call("server.list", Value::Null).await.unwrap();
    assert_eq!(list[0]["method"], "nohup");
    // Checked again while it runs: pair with it, or reinstall another way.
    let check = c.call("server.check", json!({ "target": "mac-mini", "port": 7804 })).await.unwrap();
    assert_eq!(check["method"], "pair", "{check}");
    assert_eq!(check["installed_method"], "nohup");

    c.call("server.remove", json!({ "id": list[0]["id"] })).await.unwrap();
    for _ in 0..50 {
        if !std::process::Command::new("kill").args(["-0", pid.trim()]).status().unwrap().success() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(
        !std::process::Command::new("kill").args(["-0", pid.trim()]).status().unwrap().success(),
        "stopped"
    );
    assert!(!remote.join(".bosun-server/bosund.pid").exists());
    assert!(!remote.join(".bosun-server/bin").exists());
    assert!(remote.join(".bosun-server/data").is_dir());
    h.stop().await;
}

#[tokio::test]
async fn another_way_of_running_it_stops_the_one_there_first() {
    let fake = Fake::new();
    let home = tempfile::tempdir().unwrap();
    let h = fake.start(home.path()).await;
    let c = client(&h).await;
    let remote = fake.remote("mac-mini");
    let job = c.call("server.install", json!({ "target": "mac-mini" })).await.unwrap();
    assert_eq!(finished(&c, job["id"].as_str().unwrap()).await["state"], "done");
    assert!(remote.join("Library/LaunchAgents/org.bosun.server.plist").exists());

    let job = c.call("server.install", json!({ "target": "mac-mini", "method": "nohup" })).await.unwrap();
    let job = finished(&c, job["id"].as_str().unwrap()).await;
    assert_eq!(job["state"], "done", "{job}");
    assert_eq!(
        states(&job).iter().map(|(k, _)| k.as_str()).collect::<Vec<_>>(),
        ["check", "build", "send", "stop", "start", "listen", "pair"]
    );
    assert!(!remote.join("Library/LaunchAgents/org.bosun.server.plist").exists());
    assert!(!remote.join(".fake/bosund.pid").exists(), "the launchd one is stopped");
    assert!(remote.join(".bosun-server/bosund.pid").exists());
    let list = c.call("server.list", Value::Null).await.unwrap();
    assert_eq!((list.as_array().unwrap().len(), list[0]["method"].as_str()), (1, Some("nohup")));
    h.stop().await;
}

#[tokio::test]
async fn linux_methods_and_lingering_follow_what_the_machine_allows() {
    let fake = Fake::new();
    let home = tempfile::tempdir().unwrap();
    let h = fake.start(home.path()).await;
    let c = client(&h).await;
    let remote = fake.remote("nodocker-box");
    std::fs::create_dir_all(remote.join(".fake")).unwrap();

    // Lingering needs sudo here: the one command, and asking for it is a blocker.
    let check = c.call("server.check", json!({ "target": "nodocker-box" })).await.unwrap();
    assert_eq!(check["linger"], "sudo");
    let ids: Vec<(&str, bool)> = check["methods"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| (m["id"].as_str().unwrap(), m["available"].as_bool().unwrap()))
        .collect();
    assert_eq!(ids, [("systemd", true), ("nohup", true), ("docker", false)]);
    assert_eq!(check["methods"][0]["options"][0]["command"], "sudo loginctl enable-linger me");
    let asked = json!({ "target": "nodocker-box", "method": "systemd", "keep_running_without_login": true });
    let check = c.call("server.check", asked.clone()).await.unwrap();
    assert!(check["blockers"][0].as_str().unwrap().contains("sudo loginctl enable-linger me"), "{check}");
    let job = c.call("server.install", asked.clone()).await.unwrap();
    let job = finished(&c, job["id"].as_str().unwrap()).await;
    assert_eq!(job["state"], "failed", "a fresh check refuses it: {job}");
    assert!(!remote.join(".config/systemd/user/bosund.service").exists());

    // Allowed for this user: Bosun turns it on while installing.
    std::fs::write(remote.join(".fake/linger-allowed"), "").unwrap();
    let check = c.call("server.check", asked.clone()).await.unwrap();
    assert_eq!(check["linger"], "allowed");
    assert!(check["steps"].to_string().contains("enable-linger"), "{check}");
    let job = c.call("server.install", asked).await.unwrap();
    let job = finished(&c, job["id"].as_str().unwrap()).await;
    assert_eq!(job["state"], "done", "{job}");
    assert!(remote.join(".fake/linger").exists());
    assert!(!job["log"].to_string().contains("stops when"), "{job}");
    // The service gets the login shell's PATH (only plain folders).
    let unit = std::fs::read_to_string(remote.join(".config/systemd/user/bosund.service")).unwrap();
    assert!(unit.contains(&format!("Environment=PATH={}/.local/bin:", remote.display())), "{unit}");
    assert!(unit.contains("/fake-ssh/stubs/systemd:") && unit.contains(":/usr/local/bin\n"), "{unit}");
    assert_eq!(c.call("server.check", json!({ "target": "nodocker-box" })).await.unwrap()["linger"], "on");

    // Docker there and no systemd: Docker is recommended, the service shown but not possible.
    let check = c.call("server.check", json!({ "target": "linux-box" })).await.unwrap();
    let ids: Vec<(&str, bool, bool)> = check["methods"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| {
            (
                m["id"].as_str().unwrap(),
                m["available"].as_bool().unwrap(),
                m["recommended"].as_bool().unwrap(),
            )
        })
        .collect();
    assert_eq!(ids, [("docker", true, true), ("nohup", true, false), ("systemd", false, false)]);
    h.stop().await;
}

#[tokio::test]
async fn pairing_later_uses_the_address_it_listens_on() {
    let fake = Fake::new();
    let home = tempfile::tempdir().unwrap();
    let h = fake.start(home.path()).await;
    let c = client(&h).await;
    let remote = fake.remote("mac-mini");
    std::fs::create_dir_all(remote.join(".fake")).unwrap();
    std::fs::write(remote.join(".fake/lan"), "192.168.1.50\n").unwrap();
    let job = c
        .call(
            "server.install",
            json!({ "target": "mac-mini", "method": "launchd", "network": "lan", "port": 7807 }),
        )
        .await
        .unwrap();
    let job = finished(&c, job["id"].as_str().unwrap()).await;
    assert_eq!(job["state"], "done", "{job}");
    let install = std::fs::read_to_string(remote.join(".bosun-server/install")).unwrap();
    assert!(install.contains("listen=192.168.1.50"), "{install}");

    // Checked again with no choice, Tailscale (recommended) is there: pairing still uses the LAN
    // address it listens on.
    let check = c.call("server.check", json!({ "target": "mac-mini" })).await.unwrap();
    assert_eq!((check["method"].as_str(), check["network"].as_str()), (Some("pair"), Some("lan")), "{check}");
    assert_eq!(check["address"], "192.168.1.50");
    let job = c.call("server.install", json!({ "target": "mac-mini" })).await.unwrap();
    let job = finished(&c, job["id"].as_str().unwrap()).await;
    assert_eq!(job["state"], "done", "{job}");
    let link = c.call("server.take_link", json!({ "id": job["id"] })).await.unwrap();
    assert!(link["link"].as_str().unwrap().starts_with("bosun://pair/192.168.1.50:7807?"), "{link}");

    // An install from before `listen=` was written keeps today's choice.
    std::fs::write(remote.join(".bosun-server/install"), install.replace("listen=192.168.1.50\n", ""))
        .unwrap();
    let check = c.call("server.check", json!({ "target": "mac-mini" })).await.unwrap();
    assert_eq!(
        (check["method"].as_str(), check["network"].as_str()),
        (Some("pair"), Some("tailscale")),
        "{check}"
    );
    h.stop().await;
}

#[tokio::test]
async fn install_checks_again_and_refuses_a_port_taken_since() {
    let fake = Fake::new();
    let home = tempfile::tempdir().unwrap();
    let h = fake.start(home.path()).await;
    let c = client(&h).await;
    let remote = fake.remote("mac-mini");
    let check = c.call("server.check", json!({ "target": "mac-mini", "port": 7806 })).await.unwrap();
    assert!(check["blockers"].as_array().unwrap().is_empty(), "{check}");
    std::fs::create_dir_all(remote.join(".fake")).unwrap();
    std::fs::write(remote.join(".fake/busy-ports"), "7806\n").unwrap();
    let job = c
        .call("server.install", json!({ "target": "mac-mini", "port": 7806, "method": "launchd" }))
        .await
        .unwrap();
    let job = finished(&c, job["id"].as_str().unwrap()).await;
    assert_eq!(job["state"], "failed", "{job}");
    assert!(job["error"].as_str().unwrap().contains("Port 7806 is already in use"), "{job}");
    assert!(!remote.join(".bosun-server/bin").exists(), "nothing was copied");
    h.stop().await;
}

#[tokio::test]
async fn a_hostile_host_name_from_the_ssh_config_is_not_used() {
    let fake = Fake::new();
    let marker = fake.path().join("pwned");
    std::fs::write(
        fake.path().join("ssh_config"),
        format!("Host evil\n  HostName $(touch {});x\nHost *\n  User me\n", marker.display()),
    )
    .unwrap();
    let home = tempfile::tempdir().unwrap();
    let h = fake.start(home.path()).await;
    let c = client(&h).await;
    let t = c.call("server.targets", Value::Null).await.unwrap();
    let evil = t["machines"].as_array().unwrap().iter().find(|m| m["alias"] == "evil").cloned();
    let evil = evil.expect("the alias is listed");
    assert_eq!(evil["hostname"], "evil", "{evil}");
    let alt = c.call("server.alternatives", json!({ "target": "evil" })).await.unwrap();
    assert!(!alt.to_string().contains("touch"), "{alt}");
    assert!(!marker.exists());
    h.stop().await;
}

#[tokio::test]
async fn remove_stops_whatever_runs_after_a_switch_cut_short() {
    let fake = Fake::new();
    let home = tempfile::tempdir().unwrap();
    let h = fake.start(home.path()).await;
    let c = client(&h).await;
    let remote = fake.remote("mac-mini");
    let job = c.call("server.install", json!({ "target": "mac-mini", "method": "launchd" })).await.unwrap();
    assert_eq!(finished(&c, job["id"].as_str().unwrap()).await["state"], "done");
    // A switch to "run until restart" that stopped before writing what it installed: a
    // background bosund with its pid file, while the record still says launchd.
    let mut bg = std::process::Command::new(fixture().join("bins/bosund")).spawn().unwrap();
    std::fs::write(remote.join(".bosun-server/bosund.pid"), bg.id().to_string()).unwrap();
    let list = c.call("server.list", Value::Null).await.unwrap();
    assert_eq!(list[0]["method"], "launchd");
    c.call("server.remove", json!({ "id": list[0]["id"] })).await.unwrap();
    let mut gone = false;
    for _ in 0..50 {
        if bg.try_wait().unwrap().is_some() {
            gone = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(gone, "the background one is stopped too");
    assert!(!remote.join("Library/LaunchAgents/org.bosun.server.plist").exists());
    h.stop().await;
}

/// A release's files on a local address: the Linux archive (the stand-in binaries) and its
/// checksums. `sum` replaces the archive's real checksum.
async fn release(dir: &Path, sum: Option<&str>) -> String {
    use sha2::Digest;
    let version = env!("CARGO_PKG_VERSION");
    let name = format!("bosund-{version}-linux-x64.tar.gz");
    let made = std::process::Command::new("tar")
        .arg("-czf")
        .arg(dir.join(&name))
        .arg("-C")
        .arg(fixture().join("bins/linux-amd64"))
        .args(["bosund", "bosun"])
        .status()
        .unwrap();
    assert!(made.success());
    let real = hex::encode(sha2::Sha256::digest(std::fs::read(dir.join(&name)).unwrap()));
    std::fs::write(dir.join("SHA256SUMS"), format!("{}  {name}\n", sum.unwrap_or(&real))).unwrap();
    let dir = dir.to_path_buf();
    let app = axum::Router::new().route(
        "/{file}",
        axum::routing::get(move |axum::extract::Path(file): axum::extract::Path<String>| {
            let dir = dir.clone();
            async move {
                match std::fs::read(dir.join(&file)) {
                    Ok(body) if !file.contains("..") => Ok(body),
                    _ => Err(axum::http::StatusCode::NOT_FOUND),
                }
            }
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    url
}

#[tokio::test]
async fn a_packaged_app_installs_the_releases_daemon_after_checking_it() {
    let fake = Fake::new();
    let files = tempfile::tempdir().unwrap();
    let url = release(files.path(), None).await;
    let home = tempfile::tempdir().unwrap();
    let h = fake.start_release(home.path(), &url).await;
    let c = client(&h).await;

    // The plan says where the daemon comes from, and needs no build tools here.
    let check = c.call("server.check", json!({ "target": "nodocker-box" })).await.unwrap();
    assert_eq!(check["method"], "systemd", "{check}");
    assert!(check["steps"][0].as_str().unwrap().contains("from this version's release"), "{check}");

    let job = c.call("server.install", json!({ "target": "nodocker-box" })).await.unwrap();
    let job = finished(&c, job["id"].as_str().unwrap()).await;
    assert_eq!(job["state"], "done", "{job}");
    let there = fake.remote("nodocker-box").join(".bosun-server/bin");
    for name in ["bosund", "bosun"] {
        assert_eq!(
            std::fs::read(there.join(name)).unwrap(),
            std::fs::read(fixture().join("bins/linux-amd64").join(name)).unwrap(),
            "{name}"
        );
    }
    // Kept for the next server; nothing of the fetch is left behind.
    let kept = home.path().join("cache/releases").join(env!("CARGO_PKG_VERSION"));
    assert!(kept.join("linux-amd64/bosund").is_file());
    let left: Vec<String> = std::fs::read_dir(&kept)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(left, ["linux-amd64"]);

    // Docker: the image is built from those binaries, not from a source folder.
    let job = c.call("server.install", json!({ "target": "linux-box" })).await.unwrap();
    let job = finished(&c, job["id"].as_str().unwrap()).await;
    assert_eq!(job["state"], "done", "{job}");
    assert!(job["log"].to_string().contains("fetched before"), "{job}");
    let local = std::fs::read_to_string(fake.path().join("local-docker/calls.log")).unwrap();
    let build = local.lines().find(|l| l.starts_with("docker buildx build")).expect("built here");
    let image = kept.join("image-amd64");
    assert!(build.contains(&format!("-f {}", image.join("Dockerfile").display())), "{build}");
    assert!(build.contains(&format!("-t bosund:{}-amd64 ", env!("CARGO_PKG_VERSION"))), "{build}");
    assert!(build.trim_end().ends_with(&image.display().to_string()), "{build}");
    assert!(image.join("bosund").is_file() && image.join("bosun").is_file());
    assert!(
        std::fs::read_to_string(image.join("Dockerfile")).unwrap().contains("COPY --chmod=755 bosund bosun")
    );
    h.stop().await;
}

#[tokio::test]
async fn a_release_file_that_fails_its_checksum_is_not_installed() {
    let fake = Fake::new();
    let files = tempfile::tempdir().unwrap();
    let url = release(files.path(), Some(&"0".repeat(64))).await;
    let home = tempfile::tempdir().unwrap();
    let h = fake.start_release(home.path(), &url).await;
    let c = client(&h).await;
    let job = c.call("server.install", json!({ "target": "nodocker-box" })).await.unwrap();
    let job = finished(&c, job["id"].as_str().unwrap()).await;
    assert_eq!(job["state"], "failed", "{job}");
    assert!(job["error"].as_str().unwrap().contains("does not match the release's checksum"), "{job}");
    assert!(!fake.remote("nodocker-box").join(".bosun-server/bin/bosund").exists());
    let kept = home.path().join("cache/releases").join(env!("CARGO_PKG_VERSION"));
    assert_eq!(std::fs::read_dir(&kept).map(|d| d.count()).unwrap_or(0), 0);

    // A release that is not out (or no network): said plainly.
    let gone = tempfile::tempdir().unwrap();
    let h2 = fake.start_release(gone.path(), "http://127.0.0.1:9").await;
    let c2 = client(&h2).await;
    let job = c2.call("server.install", json!({ "target": "nodocker-box" })).await.unwrap();
    let job = finished(&c2, job["id"].as_str().unwrap()).await;
    assert_eq!(job["state"], "failed", "{job}");
    assert!(job["error"].as_str().unwrap().contains("Could not get the checksums"), "{job}");
    h2.stop().await;
    h.stop().await;
}
