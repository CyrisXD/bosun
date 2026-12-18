//! "Set up" for Isolated VM: when the microsandbox runtime is all this machine lacks,
//! `host.vm_setup` runs its installer and the level becomes available. A test binary of its own:
//! it changes the process's HOME and MSB_HOME, which other tests must not see.
//!
//! `BOSUN_SMOKE_REAL_INSTALL=1` runs microsandbox's real installer instead of the stand-in (it
//! downloads it into a temp folder): `BOSUN_SMOKE_REAL_INSTALL=1 cargo test -p bosund --test vm_setup`.

mod common;

use common::*;
use serde_json::json;

#[tokio::test(flavor = "multi_thread")]
async fn set_up_installs_the_runtime_when_it_is_all_a_vm_lacks() {
    // Only where a VM can run at all: Apple silicon, or Linux with KVM.
    let can = (cfg!(target_os = "macos") && cfg!(target_arch = "aarch64"))
        || (cfg!(target_os = "linux") && std::path::Path::new("/dev/kvm").exists());
    if !can {
        return;
    }
    let home = tempfile::tempdir().unwrap();
    let fake_home = tempfile::tempdir().unwrap();
    let msb_home = fake_home.path().join("msb");
    // A stand-in for microsandbox's installer: it puts `msb` where the real one does.
    let script = format!(
        "mkdir -p '{0}/bin' && printf '#!/bin/sh\\necho msb 0.0.0\\n' > '{0}/bin/msb' && chmod +x '{0}/bin/msb'",
        msb_home.display()
    );
    // SAFETY: this binary has this one test, and these are set before the daemon starts.
    unsafe {
        std::env::set_var("HOME", fake_home.path());
        std::env::set_var("MSB_HOME", &msb_home);
        if std::env::var_os("BOSUN_SMOKE_REAL_INSTALL").is_none() {
            std::env::set_var("BOSUN_MSB_INSTALL", &script);
        }
        std::env::set_var("PATH", "/usr/bin:/bin");
    }
    let h = start_with(home.path(), |c| c.msb_bin = None).await;
    let c = client(&h).await;

    let before = c.call("host.isolation", json!({})).await.unwrap();
    assert_eq!(before["vm_setup"], json!(true), "{before}");
    assert!(before["vm"].as_str().unwrap().contains("microsandbox"), "{before}");

    let after = c.call("host.vm_setup", json!({})).await.unwrap();
    assert!(after["vm"].is_null(), "{after}");
    assert_eq!(after["vm_setup"], json!(false));
    assert!(msb_home.join("bin/msb").is_file());

    // With the runtime there, there is nothing to set up.
    let again = c.call("host.vm_setup", json!({})).await.unwrap();
    assert!(again["vm"].is_null(), "{again}");
    h.stop().await;
}
