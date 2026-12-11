//! `bosun`: talk to the daemon from a shell. Bots and tests use the same RPC as the app.

use std::time::Duration;

use bosun_cli::{Client, local_endpoint};
use serde_json::{Value, json};

const HELP: &str = "bosun: talk to the Bosun daemon

Usage: bosun [--home DIR | --link LINK] <command>

Commands:
  status                 show the host this daemon runs on
  bots                   list bots
  send <bot> <text>      send a message to a bot (name or id)
  rpc <method> [json]    call any RPC method and print the result
  watch                  print change signals and chat events as they arrive
  pair [address]         print a link that adds this host to the app on another machine
                         (address: the name or IP this machine is reached at, like its Tailscale name)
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
        "bots" => {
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
                anyhow::bail!("usage: bosun send <bot> <text>");
            };
            let bots = client.call("bot.list", Value::Null).await?;
            let found = bots.as_array().into_iter().flatten().find(|b| {
                b["id"].as_str() == Some(bot)
                    || b["name"].as_str().is_some_and(|n| n.eq_ignore_ascii_case(bot))
            });
            let Some(found) = found else { anyhow::bail!("no bot called {bot}") };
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
            if r["loopback_only"] == true {
                eprintln!(
                    "This daemon only listens on this machine. Start it with BOSUN_BIND=0.0.0.0 (or its Tailscale IP) to reach it from others."
                );
            }
        }
        "watch" => loop {
            if let Some((method, params)) = client.next_note(Duration::from_secs(3600)).await {
                println!("{method} {params}");
            }
        },
        other => anyhow::bail!("unknown command {other}\n\n{HELP}"),
    }
    Ok(())
}

fn print(v: &Value) {
    println!("{}", serde_json::to_string_pretty(v).unwrap_or_default());
}
