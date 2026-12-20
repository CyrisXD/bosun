//! Reaching this computer from other devices: the daemon offers its Tailscale and local-network
//! addresses (from stand-in `tailscale`, `route` and `ipconfig`), listens on the one picked, keeps
//! that choice across a restart, keeps this computer's own routes off it, and stops when asked.
//! The "Tailscale" address here is `::1`, the one address a test can always listen on besides
//! 127.0.0.1.

mod common;

use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use bosun_cli::Client;
use common::*;
use serde_json::{Value, json};

fn script(dir: &Path, name: &str, body: &str) {
    let p = dir.join(name);
    std::fs::write(&p, format!("#!/bin/sh\n{body}\n")).unwrap();
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
}

fn fakes(dir: &Path, tailscale_on: bool) {
    let state = if tailscale_on { "Running" } else { "Stopped" };
    script(
        dir,
        "tailscale",
        &format!(r#"echo '{{"BackendState":"{state}","Self":{{"DNSName":"","TailscaleIPs":["::1"]}}}}'"#),
    );
    script(dir, "route", "echo '   route to: default'; echo '  interface: en9'");
    // A private address nothing here can listen on: the error path.
    script(dir, "ipconfig", "echo 10.255.255.254");
}

async fn http(port: u16, method: &str, path: &str) -> u16 {
    let url = format!("http://[::1]:{port}{path}");
    let req = reqwest::Client::new().request(method.parse().unwrap(), url);
    req.send().await.map(|r| r.status().as_u16()).unwrap_or(0)
}

#[tokio::test(flavor = "multi_thread")]
async fn the_owner_picks_an_address_and_paired_devices_reach_it() {
    let home = tempfile::tempdir().unwrap();
    let bin = tempfile::tempdir().unwrap();
    fakes(bin.path(), true);
    let b = bin.path().to_path_buf();
    let h = start_with(home.path(), move |c| c.net_bin = Some(b)).await;
    let c = client(&h).await;
    let port = h.addr.port();

    // Both ways are offered; only Tailscale suits the phone app. Nothing listens yet.
    let s = c.call("host.network", Value::Null).await.unwrap();
    assert_eq!(s["tailscale"], "running");
    assert_eq!(s["listening"], Value::Null);
    let opts = s["options"].as_array().unwrap();
    assert_eq!(opts.len(), 2);
    assert_eq!(
        (&opts[0]["kind"], &opts[0]["ip"], &opts[0]["address"], &opts[0]["phone"]),
        (&json!("tailscale"), &json!("::1"), &json!("[::1]"), &json!(true))
    );
    assert_eq!(
        (&opts[1]["kind"], &opts[1]["ip"], &opts[1]["phone"]),
        (&json!("lan"), &json!("10.255.255.254"), &json!(false))
    );
    assert_eq!(http(port, "GET", "/health").await, 0, "nothing listens on ::1 yet");

    // Only an offered address, and one it can listen on.
    let e = c.call("host.listen", json!({ "ip": "192.0.2.1" })).await.unwrap_err();
    assert!(e.message.contains("not one of this computer's addresses"), "{e:?}");
    let e = c.call("host.listen", json!({ "ip": "10.255.255.254" })).await.unwrap_err();
    assert!(e.message.contains("could not listen on 10.255.255.254"), "{e:?}");

    // Picked: it listens there, and the link points there.
    let s = c.call("host.listen", json!({ "ip": "::1" })).await.unwrap();
    assert_eq!(s["listening"], "::1");
    assert_eq!(s["error"], "");
    assert_eq!(http(port, "GET", "/health").await, 200);
    // This computer's own routes are not on the network listener; they still are on loopback.
    assert_eq!(http(port, "POST", "/mcp/x").await, 404);
    assert_eq!(http(port, "POST", "/proxy/main/v1/messages").await, 404);
    assert_eq!(http(port, "POST", "/worker-hook/x/stop").await, 404);
    let link = c.call("host.pair_link", json!({ "address": "[::1]" })).await.unwrap();
    assert_eq!(link["loopback_only"], false);
    let (url, code) = bosun_proto::parse_pair_link(link["link"].as_str().unwrap()).unwrap();
    assert_eq!(url, format!("ws://[::1]:{port}/rpc"));
    let (phone, _token) = Client::pair(&url, &code, "Phone").await.unwrap();
    assert_eq!(phone.call("host.info", Value::Null).await.unwrap()["name"], "test-host");
    // A paired device cannot move where this computer listens.
    let e = phone.call("host.listen", json!({ "ip": null })).await.unwrap_err();
    assert!(e.message.contains("only this computer"), "{e:?}");

    // Stop: the listener closes, and so does the device's connection through it.
    let s = c.call("host.listen", json!({ "ip": null })).await.unwrap();
    assert_eq!(s["listening"], Value::Null);
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    assert_eq!(http(port, "GET", "/health").await, 0);
    assert!(phone.call("host.info", Value::Null).await.is_err(), "the device is still connected");

    // The choice is kept: listening again, then a restart opens it again.
    c.call("host.listen", json!({ "ip": "::1" })).await.unwrap();
    drop(c);
    h.stop().await;
    let b = bin.path().to_path_buf();
    let h = start_with(home.path(), move |c| c.net_bin = Some(b)).await;
    let c = client(&h).await;
    assert_eq!(c.call("host.network", Value::Null).await.unwrap()["listening"], "::1");
    assert_eq!(http(h.addr.port(), "GET", "/health").await, 200);
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn without_tailscale_it_says_so_and_offers_what_there_is() {
    let home = tempfile::tempdir().unwrap();
    let bin = tempfile::tempdir().unwrap();
    fakes(bin.path(), false);
    let b = bin.path().to_path_buf();
    let h = start_with(home.path(), move |c| c.net_bin = Some(b)).await;
    let c = client(&h).await;
    let s = c.call("host.network", Value::Null).await.unwrap();
    assert_eq!(s["tailscale"], "stopped");
    assert_eq!(
        s["options"].as_array().unwrap().iter().map(|o| o["kind"].clone()).collect::<Vec<_>>(),
        vec![json!("lan")]
    );

    std::fs::remove_file(bin.path().join("tailscale")).unwrap();
    assert_eq!(c.call("host.network", Value::Null).await.unwrap()["tailscale"], "missing");
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_kept_address_that_is_gone_is_not_opened_at_start() {
    let home = tempfile::tempdir().unwrap();
    let bin = tempfile::tempdir().unwrap();
    fakes(bin.path(), true);
    let b = bin.path().to_path_buf();
    let h = start_with(home.path(), move |c| c.net_bin = Some(b)).await;
    client(&h).await.call("host.listen", json!({ "ip": "::1" })).await.unwrap();
    h.stop().await;

    // Tailscale is off at the next start: ::1 is not offered, so nothing listens there.
    fakes(bin.path(), false);
    let b = bin.path().to_path_buf();
    let h = start_with(home.path(), move |c| c.net_bin = Some(b)).await;
    let s = client(&h).await.call("host.network", Value::Null).await.unwrap();
    assert_eq!(s["listening"], Value::Null);
    assert!(s["error"].as_str().unwrap().contains("not one of this computer's addresses"), "{s}");
    assert_eq!(http(h.addr.port(), "GET", "/health").await, 0);
    h.stop().await;
}
