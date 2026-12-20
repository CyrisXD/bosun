//! "Set up" for Isolated VM: when the microsandbox runtime is all this machine lacks,
//! `host.vm_setup` fetches the pinned release, checks it and lays it out, and the level becomes
//! available. A test binary of its own: it changes the process's HOME and MSB_HOME, which other
//! tests must not see.
//!
//! `BOSUN_SMOKE_REAL_INSTALL=1` fetches the real pinned release instead of the stand-in (about
//! 40 MB, into a temp folder): `BOSUN_SMOKE_REAL_INSTALL=1 cargo test -p bosund --test vm_setup`.

mod common;

use std::path::Path;

use common::*;
use serde_json::json;
use sha2::Digest;

const FIRMWARE: &str = if cfg!(target_os = "macos") { "libkrunfw.5.dylib" } else { "libkrunfw.so.5.6.1" };

/// A stand-in release: a bundle with a stock `msb` and the firmware, and a patched `msb`, served
/// from this machine. Gives the bundle's and the patched file's address and SHA-256.
async fn release(dir: &Path) -> ((String, String), (String, String)) {
    let pack = dir.join("pack");
    std::fs::create_dir_all(&pack).unwrap();
    std::fs::write(pack.join("msb"), "#!/bin/sh\necho msb stock\n").unwrap();
    std::fs::write(pack.join(FIRMWARE), "firmware").unwrap();
    // A link in the bundle is never followed out of it.
    std::os::unix::fs::symlink("/etc/hosts", pack.join("libkrunfw.0.link")).unwrap();
    let made = std::process::Command::new("tar")
        .arg("-czf")
        .arg(dir.join("bundle.tar.gz"))
        .arg("-C")
        .arg(&pack)
        .args(["msb", FIRMWARE, "libkrunfw.0.link"])
        .status()
        .unwrap();
    assert!(made.success());
    std::fs::write(dir.join("msb-patched"), "#!/bin/sh\necho msb patched\n").unwrap();
    let sum = |name: &str| hex::encode(sha2::Sha256::digest(std::fs::read(dir.join(name)).unwrap()));
    let sums = (sum("bundle.tar.gz"), sum("msb-patched"));
    let root = dir.to_path_buf();
    let app = axum::Router::new().route(
        "/{file}",
        axum::routing::get(move |axum::extract::Path(file): axum::extract::Path<String>| {
            let root = root.clone();
            async move { std::fs::read(root.join(file)).map_err(|_| axum::http::StatusCode::NOT_FOUND) }
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    ((format!("{base}/bundle.tar.gz"), sums.0), (format!("{base}/msb-patched"), sums.1))
}

#[tokio::test(flavor = "multi_thread")]
async fn set_up_installs_the_checked_runtime_when_it_is_all_a_vm_lacks() {
    // Only where a VM can run at all: Apple silicon, or Linux with KVM.
    let can = (cfg!(target_os = "macos") && cfg!(target_arch = "aarch64"))
        || (cfg!(target_os = "linux") && std::path::Path::new("/dev/kvm").exists());
    if !can {
        return;
    }
    let real = std::env::var_os("BOSUN_SMOKE_REAL_INSTALL").is_some();
    let fake_home = tempfile::tempdir().unwrap();
    let msb_home = fake_home.path().join("msb");
    // SAFETY: this binary has this one test, and these are set before a daemon starts.
    unsafe {
        std::env::set_var("HOME", fake_home.path());
        std::env::set_var("MSB_HOME", &msb_home);
        std::env::set_var("PATH", "/usr/bin:/bin");
    }
    let served = tempfile::tempdir().unwrap();
    let ((bundle_url, bundle_sha), patched) = release(served.path()).await;
    let run = |file: &str| {
        let out =
            std::process::Command::new(msb_home.join("bin").join(file)).arg("--version").output().unwrap();
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    };

    if !real {
        // A bundle that is not the one expected is not installed, and nothing of it is left.
        let home = tempfile::tempdir().unwrap();
        let wrong =
            bosund::MsbRelease { bundle_url: bundle_url.clone(), bundle_sha: "0".repeat(64), patched: None };
        let h = start_with(home.path(), |c| {
            c.msb_bin = None;
            c.msb_release = Some(wrong);
        })
        .await;
        let c = client(&h).await;
        let no = c.call("host.vm_setup", json!({})).await.unwrap_err().to_string();
        assert!(no.contains("does not match its checksum"), "{no}");
        assert!(!msb_home.join("bin").exists());
        assert_eq!(std::fs::read_dir(&msb_home).unwrap().count(), 0, "nothing left behind");
        assert_eq!(c.call("host.isolation", json!({})).await.unwrap()["vm_setup"], json!(true));
        h.stop().await;

        // Bosun's own msb with a wrong checksum is left out; the stock one runs VMs.
        let home = tempfile::tempdir().unwrap();
        let half = bosund::MsbRelease {
            bundle_url: bundle_url.clone(),
            bundle_sha: bundle_sha.clone(),
            patched: Some((patched.0.clone(), "0".repeat(64))),
        };
        let h = start_with(home.path(), |c| {
            c.msb_bin = None;
            c.msb_release = Some(half);
        })
        .await;
        let c = client(&h).await;
        assert!(c.call("host.vm_setup", json!({})).await.unwrap()["vm"].is_null());
        assert_eq!(run("msb"), "msb stock");
        assert!(!msb_home.join("bin/msb.stock").exists());
        h.stop().await;
        std::fs::remove_dir_all(&msb_home).unwrap();
    }

    let home = tempfile::tempdir().unwrap();
    let good = bosund::MsbRelease { bundle_url, bundle_sha, patched: Some(patched) };
    let h = start_with(home.path(), |c| {
        c.msb_bin = None;
        c.msb_release = (!real).then_some(good);
    })
    .await;
    let c = client(&h).await;
    let before = c.call("host.isolation", json!({})).await.unwrap();
    assert_eq!(before["vm_setup"], json!(true), "{before}");
    assert!(before["vm"].as_str().unwrap().contains("microsandbox"), "{before}");

    let after = c.call("host.vm_setup", json!({})).await.unwrap();
    assert!(after["vm"].is_null(), "{after}");
    assert_eq!(after["vm_setup"], json!(false));
    let lib = msb_home.join("lib");
    if real {
        assert!(run("msb").starts_with("msb 0.9.0"), "{}", run("msb"));
    } else {
        // Laid out as microsandbox's own installer does, with Bosun's msb in the stock one's place.
        assert_eq!(run("msb"), "msb patched");
        assert_eq!(run("msb.stock"), "msb stock");
        assert_eq!(run("microsandbox"), "msb patched");
        assert_eq!(std::fs::read_to_string(lib.join(FIRMWARE)).unwrap(), "firmware");
        assert!(!lib.join("libkrunfw.0.link").exists());
    }
    let short = if cfg!(target_os = "macos") { "libkrunfw.dylib" } else { "libkrunfw.so" };
    assert!(std::fs::read(lib.join(short)).is_ok(), "{short} leads to the firmware");
    let left: Vec<_> = std::fs::read_dir(&msb_home).unwrap().flatten().map(|e| e.file_name()).collect();
    assert_eq!(left.len(), 2, "only bin and lib: {left:?}");

    // With the runtime there, there is nothing to set up.
    let again = c.call("host.vm_setup", json!({})).await.unwrap();
    assert!(again["vm"].is_null(), "{again}");
    h.stop().await;
}
