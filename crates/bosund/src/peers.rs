//! Other servers this host's main bot looks after. When the owner's app is connected to this host
//! and to a server, it gets a pairing link from the server and hands it to this host, which pairs
//! with it as a device of its own ("Bosun on <this machine>"). The owner sees it, and can revoke it,
//! with the server's other devices.
//!
//! What the main bot asks for on a server is decided there (`manage.remote`), under that server's
//! own rules; a change that needs the owner comes back as a card here, and the owner's yes is
//! carried out there (`manage.remote_run`). Tokens stay in this host's database and are never
//! shown to a client or a bot.

use std::time::Duration;

use bosun_cli::Client;
use bosun_proto::Peer;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::Daemon;
use crate::error::{RpcErr, RpcResult};

const KEY: &str = "peers";
const SEALED: &str = "sealed:";
/// How long a server gets to answer before it counts as unreachable.
const TIMEOUT: Duration = Duration::from_secs(20);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Serialize, Deserialize, Clone)]
struct Stored {
    #[serde(flatten)]
    peer: Peer,
    token: String,
}

impl Daemon {
    /// The list is sealed with the vault key, tokens and all. A list kept before sealing (plain
    /// JSON) is still read, and sealed on the next change.
    fn stored_peers(&self) -> Vec<Stored> {
        let Some(text) = self.db.kv_get(KEY).ok().flatten() else { return Vec::new() };
        let plain = match text.strip_prefix(SEALED) {
            Some(b64) => {
                let Ok(sealed) = base64::Engine::decode(&base64::engine::general_purpose::STANDARD, b64)
                else {
                    return Vec::new();
                };
                let Ok(key) = self.vault_key() else { return Vec::new() };
                match crate::vault::open(&key, KEY.as_bytes(), &sealed) {
                    Ok(p) => String::from_utf8(p).unwrap_or_default(),
                    Err(_) => return Vec::new(),
                }
            }
            None => text,
        };
        serde_json::from_str(&plain).unwrap_or_default()
    }

    fn keep_peers(&self, list: &[Stored]) -> RpcResult<()> {
        let plain = serde_json::to_string(list).map_err(RpcErr::internal)?;
        let sealed = crate::vault::seal(&self.vault_key()?, KEY.as_bytes(), plain.as_bytes())?;
        let text =
            format!("{SEALED}{}", base64::Engine::encode(&base64::engine::general_purpose::STANDARD, sealed));
        self.db.kv_set(KEY, &text)?;
        self.hub.changed("peers");
        Ok(())
    }

    /// The servers this host looks after.
    pub fn peers(&self) -> Vec<Peer> {
        self.stored_peers().into_iter().map(|s| s.peer).collect()
    }

    /// Pair with a server from a pairing link made there, and keep its token. Pairing again with
    /// the same server replaces the old token.
    pub async fn peer_add(&self, link: &str) -> RpcResult<Peer> {
        let (url, code) = bosun_proto::parse_pair_link(link)
            .ok_or_else(|| RpcErr::invalid("That is not a pairing link."))?;
        let name = format!("Main Bosun on {}", self.host_info().name);
        let paired = tokio::time::timeout(TIMEOUT, async {
            let (client, token) = Client::pair(&url, &code, &name).await?;
            let info = client.call("host.info", json!({})).await?;
            Ok::<_, bosun_cli::ClientError>((token, info))
        })
        .await
        .map_err(|_| RpcErr::refused("the server did not answer"))?
        .map_err(|e| RpcErr::refused(format!("could not pair with the server: {}", e.message)))?;
        let (token, info) = paired;
        let id = info["id"].as_str().unwrap_or_default().to_string();
        if id.is_empty() || token.is_empty() {
            return Err(RpcErr::refused("the server did not say who it is"));
        }
        if id == self.host_info().id {
            return Err(RpcErr::invalid("That link is for this host itself."));
        }
        let peer = Peer {
            id: id.clone(),
            name: info["name"].as_str().unwrap_or(&id).to_string(),
            url,
            added_at: self.now(),
        };
        let mut list = self.stored_peers();
        let old = list.iter().position(|s| s.peer.id == id).map(|i| list.remove(i));
        list.push(Stored { peer: peer.clone(), token });
        self.keep_peers(&list)?;
        // The token this one replaces is no use any more: it gives up its access there.
        if let Some(old) = old {
            let _ = self.call_stored(&old, "device.leave", json!({})).await;
        }
        Ok(peer)
    }

    /// Stop looking after a server, and take this host's access there away when it can be reached.
    pub async fn peer_remove(&self, id: &str) -> RpcResult<()> {
        let mut list = self.stored_peers();
        let Some(i) = list.iter().position(|s| s.peer.id == id) else { return Ok(()) };
        let gone = list.remove(i);
        self.keep_peers(&list)?;
        let _ = self.call_stored(&gone, "device.leave", json!({})).await;
        Ok(())
    }

    /// A server by its name or id.
    pub(crate) fn find_server(&self, key: &str) -> Result<Peer, String> {
        let key = key.trim();
        let list = self.peers();
        list.iter()
            .find(|p| p.id == key)
            .or_else(|| list.iter().find(|p| p.name.eq_ignore_ascii_case(key)))
            .cloned()
            .ok_or_else(|| {
                let names: Vec<&str> = list.iter().map(|p| p.name.as_str()).collect();
                if names.is_empty() {
                    format!("no server {key:?}: Bosun looks after no other servers")
                } else {
                    format!("no server {key:?}; the servers are {}", names.join(", "))
                }
            })
    }

    /// Call a method on a server.
    pub(crate) async fn peer_call(&self, id: &str, method: &str, params: Value) -> Result<Value, String> {
        let stored = self
            .stored_peers()
            .into_iter()
            .find(|s| s.peer.id == id)
            .ok_or_else(|| "that server is no longer looked after here".to_string())?;
        self.call_stored(&stored, method, params).await
    }

    async fn call_stored(&self, s: &Stored, method: &str, params: Value) -> Result<Value, String> {
        let name = &s.peer.name;
        let client = tokio::time::timeout(CONNECT_TIMEOUT, Client::connect(&s.peer.url, &s.token))
            .await
            .map_err(|_| format!("{name} cannot be reached right now"))?
            .map_err(|e| match e.code {
                0 => format!("{name} cannot be reached right now"),
                _ => format!(
                    "{name} refused this host: {} (the owner can link it again from the app)",
                    e.message
                ),
            })?;
        tokio::time::timeout(TIMEOUT, client.call(method, params))
            .await
            .map_err(|_| format!("{name} did not answer in time"))?
            .map_err(|e| {
                if e.message.contains("unknown method") || e.code == -32601 {
                    format!("{name} runs an older Bosun that cannot be managed from here; update it")
                } else {
                    e.message
                }
            })
    }

    /// The servers, and whether each answers, for the main bot.
    pub(crate) async fn server_list(&self) -> String {
        let list = self.stored_peers();
        if list.is_empty() {
            return "Bosun looks after no other servers. The owner links one by adding it in the app (Settings, Machines)."
                .into();
        }
        let mut lines = vec!["Servers (pass the name as `server`):".to_string()];
        for s in &list {
            let state = match self.call_stored(s, "host.info", json!({})).await {
                Ok(info) => format!("reachable, Bosun {}", info["version"].as_str().unwrap_or("?")),
                Err(e) => e,
            };
            lines.push(format!("- {} ({}): {state}", s.peer.name, s.peer.id));
        }
        lines.join("\n")
    }
}
