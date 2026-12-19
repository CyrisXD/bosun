//! `bosun`: talk to the daemon from a shell. Bots and tests use the same RPC as the app.

use std::time::Duration;

use bosun_cli::{Client, local_endpoint};
use serde_json::{Value, json};

const HELP: &str = "bosun: talk to the Bosun daemon

Usage: bosun [--home DIR | --link LINK] <command>

Commands:
  status                 show the host this daemon runs on
  agents                 list agents
  send <agent> <text>    send a message to an agent (name or id)
  rpc <method> [json]    call any RPC method and print the result
  watch                  print change signals and chat events as they arrive
  pair [address]         print a link that adds this host to the app on another machine
                         (address: the name or IP this machine is reached at, like its Tailscale name)
  server targets         list machines that could be servers (SSH config and Tailscale, merged)
  server check <ssh-host> [--port N] [--method M] [--network tailscale|lan|all]
                         check a machine over SSH: what it has, and the ways Bosun can run there
  server add <ssh-host> [--port N] [--method M] [--network tailscale|lan|all] [--keep-running]
                         install bosund there over SSH and print a pairing link for the app
                         (M: launchd, systemd, docker, nohup or pair; default: the recommended one;
                         --all-networks is --network all; --keep-running: systemd lingering)
  server list            servers Bosun installed
  server remove <id|ssh-host> [--delete-data]
                         stop it and remove it from that machine (its data stays unless asked)
  version                print versions

Environment: BOSUN_HOME, or BOSUN_URL + BOSUN_TOKEN for a remote daemon.
--link takes a pairing link from `bosun pair` (it works once, for 15 minutes), pairs this
machine with that host and talks to it. After that, --host <address:port> talks to it again.";

/// Write a secret readable by the owner only.
fn write_private(path: &std::path::Path, text: &str) -> std::io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let mut f = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(path)?;
    f.write_all(text.as_bytes())
}

#[tokio::main]
async fn main() {
    if let Err(e) = run().await {
        eprintln!("bosun: {e}");
        std::process::exit(1);
    }
}

async fn run() -> anyhow::Result<()> {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let mut home = None;
    if args.first().map(String::as_str) == Some("--home") && args.len() >= 2 {
        home = Some(std::path::PathBuf::from(args.remove(1)));
        args.remove(0);
    }
    let mut link = None;
    if args.first().map(String::as_str) == Some("--link") && args.len() >= 2 {
        link = Some(args.remove(1));
        args.remove(0);
    }
    let mut host = None;
    if args.first().map(String::as_str) == Some("--host") && args.len() >= 2 {
        host = Some(args.remove(1));
        args.remove(0);
    }
    let cmd = args.first().map(String::as_str).unwrap_or("help");
    if matches!(cmd, "help" | "--help" | "-h") {
        println!("{HELP}");
        return Ok(());
    }
    if matches!(cmd, "version" | "--version" | "-V") {
        println!("bosun {} (protocol {})", env!("CARGO_PKG_VERSION"), bosun_proto::PROTOCOL_VERSION);
        return Ok(());
    }
    let client = match (link, host) {
        // A pairing link works once: pair, and keep this machine's token for `--host` later.
        (Some(link), _) => {
            if bosun_proto::is_old_pair_link(&link) {
                anyhow::bail!(
                    "this link is from an older Bosun; make a new one on the host with `bosun pair`"
                );
            }
            let (url, code) =
                bosun_proto::parse_pair_link(&link).ok_or_else(|| anyhow::anyhow!("not a pairing link"))?;
            let me = std::process::Command::new("hostname")
                .output()
                .ok()
                .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| "a machine".into());
            let (client, token) = Client::pair(&url, &code, &format!("bosun CLI on {me}")).await?;
            let path = bosun_cli::remote_token_path(&bosun_cli::home_dir(home)?, &url);
            if let Some(dir) = path.parent() {
                std::fs::create_dir_all(dir)?;
            }
            write_private(&path, &token)?;
            client
        }
        (None, Some(host)) => {
            let url = format!("ws://{host}/rpc");
            let path = bosun_cli::remote_token_path(&bosun_cli::home_dir(home)?, &url);
            let token = std::fs::read_to_string(&path).map_err(|_| {
                anyhow::anyhow!("not paired with {host}; use --link with a pairing link first")
            })?;
            Client::connect(&url, token.trim()).await?
        }
        (None, None) => {
            let (url, token) = local_endpoint(home)?;
            Client::connect(&url, &token).await?
        }
    };
    match cmd {
        "status" => print(&client.call("host.info", Value::Null).await?),
        "agents" | "bots" => {
            let bots = client.call("bot.list", Value::Null).await?;
            for b in bots.as_array().into_iter().flatten() {
                println!(
                    "{}\t{}\t{}\t{}",
                    b["id"].as_str().unwrap_or(""),
                    b["name"].as_str().unwrap_or(""),
                    b["kind"].as_str().unwrap_or(""),
                    b["status"].as_str().unwrap_or("")
                );
            }
        }
        "send" => {
            let (Some(bot), true) = (args.get(1), args.len() >= 3) else {
                anyhow::bail!("usage: bosun send <agent> <text>");
            };
            let bots = client.call("bot.list", Value::Null).await?;
            let found = bots.as_array().into_iter().flatten().find(|b| {
                b["id"].as_str() == Some(bot)
                    || b["name"].as_str().is_some_and(|n| n.eq_ignore_ascii_case(bot))
            });
            let Some(found) = found else { anyhow::bail!("no agent called {bot}") };
            let text = args[2..].join(" ");
            print(&client.call("chat.send", json!({ "chat_id": found["chat_id"], "text": text })).await?);
        }
        "rpc" => {
            let Some(method) = args.get(1) else { anyhow::bail!("usage: bosun rpc <method> [json]") };
            let params = match args.get(2) {
                Some(raw) => serde_json::from_str(raw)?,
                None => Value::Null,
            };
            print(&client.call(method, params).await?);
        }
        "pair" => {
            let params = match args.get(1) {
                Some(address) => json!({ "address": address }),
                None => Value::Null,
            };
            let r = client.call("host.pair_link", params).await?;
            println!("{}", r["link"].as_str().unwrap_or(""));
            if let Some(w) = r["warning"].as_str() {
                eprintln!("{w}");
            }
            if r["loopback_only"] == true {
                eprintln!(
                    "This daemon only listens on this machine. Start it with BOSUN_BIND=0.0.0.0 (or its Tailscale IP) to reach it from others."
                );
            }
        }
        "server" => server(&client, &args[1..]).await?,
        "watch" => loop {
            let asked = std::time::Instant::now();
            match client.next_note(Duration::from_secs(3600)).await {
                Some((method, params)) => println!("{method} {params}"),
                // Nothing before the hour is up: the daemon closed the connection.
                None if asked.elapsed() < Duration::from_secs(3590) => anyhow::bail!("connection closed"),
                None => {}
            }
        },
        other => anyhow::bail!("unknown command {other}\n\n{HELP}"),
    }
    Ok(())
}

/// `bosun server …`: the same daemon calls as Settings › Hosts › Add a server.
async fn server(client: &Client, args: &[String]) -> anyhow::Result<()> {
    let sub = args.first().map(String::as_str).unwrap_or("");
    let flag = |name: &str| args.iter().any(|a| a == name);
    let port = match args.iter().position(|a| a == "--port") {
        Some(i) => Some(
            args.get(i + 1)
                .and_then(|p| p.parse::<u16>().ok())
                .ok_or_else(|| anyhow::anyhow!("--port takes a number"))?,
        ),
        None => None,
    };
    let value = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned();
    let network = if flag("--all-networks") { Some("all".to_string()) } else { value("--network") };
    let target = args.get(1).filter(|t| !t.starts_with("--")).cloned();
    let params = |t: &str| {
        json!({
            "target": t,
            "port": port,
            "method": value("--method"),
            "network": network,
            "keep_running_without_login": flag("--keep-running"),
        })
    };
    match (sub, target) {
        ("targets", _) => print(&client.call("server.targets", Value::Null).await?),
        ("list", _) => print(&client.call("server.list", Value::Null).await?),
        ("check", Some(t)) => {
            let c = client.call("server.check", params(&t)).await?;
            println!(
                "{} {} ({}), Docker: {}, {} MB free",
                c["os"].as_str().unwrap_or(""),
                c["os_version"].as_str().unwrap_or(""),
                c["arch"].as_str().unwrap_or(""),
                c["docker"].as_str().unwrap_or(""),
                c["disk_free_mb"]
            );
            println!("Reached at {}:{}", c["address"].as_str().unwrap_or(""), c["port"]);
            for a in c["agents"].as_array().into_iter().flatten() {
                let signed = match a["signed_in"].as_bool() {
                    Some(true) => ", signed in",
                    Some(false) => ", not signed in",
                    None => "",
                };
                println!(
                    "Harness: {} {}{signed}",
                    a["name"].as_str().unwrap_or(""),
                    a["version"].as_str().unwrap_or("")
                );
            }
            for p in c["problems"].as_array().into_iter().flatten() {
                println!("Problem: {}", p.as_str().unwrap_or(""));
            }
            println!("Ways to run it:");
            for m in c["methods"].as_array().into_iter().flatten() {
                let mark = if m["id"] == c["method"] { "*" } else { " " };
                let state = if m["available"] == true {
                    if m["recommended"] == true { " (recommended)".to_string() } else { String::new() }
                } else {
                    format!(": {}", m["reason"].as_str().unwrap_or(""))
                };
                println!(
                    " {mark} {} ({}){state}",
                    m["id"].as_str().unwrap_or(""),
                    m["label"].as_str().unwrap_or("")
                );
            }
            println!(
                "With {} on {}:",
                c["method"].as_str().unwrap_or(""),
                c["network"].as_str().unwrap_or("")
            );
            for s in c["steps"].as_array().into_iter().flatten() {
                println!("  - {}", s.as_str().unwrap_or(""));
            }
            for w in c["warnings"].as_array().into_iter().flatten() {
                println!("Note: {}", w.as_str().unwrap_or(""));
            }
            for b in c["blockers"].as_array().into_iter().flatten() {
                println!("Cannot install yet: {}", b.as_str().unwrap_or(""));
            }
        }
        ("add", Some(t)) => {
            let job = client.call("server.install", params(&t)).await?;
            let id = job["id"].as_str().unwrap_or("").to_string();
            let (mut last_line, mut shown_steps) =
                (None::<String>, std::collections::HashMap::<String, String>::new());
            let job = loop {
                let job = client.call("server.job", json!({ "id": id })).await?;
                for s in job["steps"].as_array().into_iter().flatten() {
                    let (key, state) = (s["key"].as_str().unwrap_or(""), s["state"].as_str().unwrap_or(""));
                    if shown_steps.get(key).map(String::as_str) != Some(state) && state != "waiting" {
                        println!("[{state}] {}", s["label"].as_str().unwrap_or(""));
                        shown_steps.insert(key.into(), state.into());
                    }
                }
                let log: Vec<&str> =
                    job["log"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
                // The log keeps its last lines only: print what comes after the last one shown.
                let start = match &last_line {
                    Some(last) => log.iter().rposition(|l| l == last).map(|i| i + 1).unwrap_or(0),
                    None => 0,
                };
                for l in &log[start..] {
                    eprintln!("  {l}");
                }
                if let Some(l) = log.last() {
                    last_line = Some(l.to_string());
                }
                if job["state"] != "running" {
                    break job;
                }
                let _ = client.next_note(Duration::from_millis(500)).await;
            };
            if job["state"] != "done" {
                anyhow::bail!("{}", job["error"].as_str().unwrap_or("it failed"));
            }
            let link = client.call("server.take_link", json!({ "id": id })).await?;
            println!("{}", link["link"].as_str().unwrap_or(""));
            eprintln!(
                "That link adds the server in the app (Settings, Hosts, Add copied host). It works once, for 15 minutes."
            );
        }
        ("remove", Some(t)) => {
            let list = client.call("server.list", Value::Null).await?;
            let found = list
                .as_array()
                .into_iter()
                .flatten()
                .find(|s| s["id"] == t.as_str() || s["target"] == t.as_str());
            let Some(found) = found else { anyhow::bail!("no server {t}; see `bosun server list`") };
            client
                .call("server.remove", json!({ "id": found["id"], "delete_data": flag("--delete-data") }))
                .await?;
            println!("Stopped and removed from {}.", found["target"].as_str().unwrap_or(""));
        }
        _ => anyhow::bail!(
            "usage: bosun server targets | check <ssh-host> | add <ssh-host> | list | remove <id|ssh-host>"
        ),
    }
    Ok(())
}

fn print(v: &Value) {
    println!("{}", serde_json::to_string_pretty(v).unwrap_or_default());
}
