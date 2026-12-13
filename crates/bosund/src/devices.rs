//! Paired devices. This machine's own app and CLI use the token file in the home dir, and only
//! from this machine. Every other client pairs once with a link that holds a one-time code, gets
//! its own token, and can be revoked without touching the others.

use std::collections::HashMap;
use std::sync::Mutex;

use bosun_proto::{Device, codes};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio_util::sync::CancellationToken;

use crate::error::{RpcErr, RpcResult};
use crate::{Daemon, lock};

/// How long a pairing link works.
pub const PAIR_CODE_MS: i64 = 15 * 60 * 1000;

#[derive(Default)]
pub struct Devices {
    /// Pairing codes nobody has used yet, and when each stops working.
    codes: Mutex<HashMap<String, i64>>,
    /// Each device's open connections, so a revoke can close them.
    live: Mutex<HashMap<String, Vec<CancellationToken>>>,
}

/// Who a token belongs to.
#[derive(Debug, Clone, PartialEq)]
pub enum Who {
    /// This machine's own app or CLI.
    Local,
    Device(String),
}

fn secret() -> String {
    format!("{}{}", uuid::Uuid::new_v4().simple(), uuid::Uuid::new_v4().simple())
}

pub fn token_hash(token: &str) -> String {
    Sha256::digest(token.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

fn unauthorized(message: &str) -> RpcErr {
    RpcErr::new(codes::UNAUTHORIZED, message)
}

impl Daemon {
    /// A link another machine or phone can use once, within 15 minutes, to pair with this host.
    /// `address` is the name or IP this machine is reached at (a Tailscale name, say), with or
    /// without a port.
    pub fn pair_link(&self, address: Option<&str>) -> RpcResult<Value> {
        let loopback = self.config.bind.is_loopback() && lock(&self.network.open).is_none();
        let address = match address.map(str::trim).filter(|a| !a.is_empty()) {
            Some(a) => a.to_string(),
            None if self.config.bind.is_unspecified() => crate::machine_name(),
            None => self.config.bind.to_string(),
        };
        let has_port = address.rsplit_once(':').is_some_and(|(_, p)| p.parse::<u16>().is_ok());
        let authority = if has_port { address } else { format!("{address}:{}", self.port()) };
        let code = secret();
        let link = bosun_proto::pair_link(&authority, &code);
        if bosun_proto::parse_pair_link(&link).is_none() {
            return Err(RpcErr::invalid("That is not a host name or IP address."));
        }
        let (now, expires_at) = (self.now(), self.now() + PAIR_CODE_MS);
        let mut codes = lock(&self.devices.codes);
        codes.retain(|_, until| *until > now);
        codes.insert(code, expires_at);
        Ok(json!({ "link": link, "loopback_only": loopback, "expires_at": expires_at }))
    }

    /// Trade a pairing code for a device token. The code is spent whether or not this works out.
    pub fn pair(&self, code: &str, name: &str) -> RpcResult<(Device, String)> {
        let until = lock(&self.devices.codes).remove(code);
        if !until.is_some_and(|until| until > self.now()) {
            return Err(unauthorized(
                "This pairing link has expired or was already used. Make a new one on the host.",
            ));
        }
        let name: String = name.trim().chars().filter(|c| !c.is_control()).take(60).collect();
        let token = secret();
        let device = Device {
            id: crate::db::new_id("dev"),
            name: if name.is_empty() { "A device".into() } else { name },
            created_at: self.now(),
            last_seen: self.now(),
            online: false,
        };
        self.db.add_device(&device, &token_hash(&token))?;
        self.hub.changed("devices");
        Ok((device, token))
    }

    /// Whose token this is. This machine's own token only counts from this machine: a link from
    /// before devices had their own tokens carried it, and such a link is refused.
    pub fn check_token(&self, token: &str, from_this_machine: bool) -> RpcResult<Who> {
        if crate::rpc::token_eq(token, &self.token) {
            return if from_this_machine {
                Ok(Who::Local)
            } else {
                Err(unauthorized(
                    "This host gives every device its own token now, and this link is from before that. Make a new pairing link on the host (Settings, Devices) and use it here.",
                ))
            };
        }
        match self.db.device_by_hash(&token_hash(token))? {
            Some(id) => {
                let _ = self.db.touch_device(&id, self.now());
                Ok(Who::Device(id))
            }
            None => Err(unauthorized("This device is not paired with the host, or its access was revoked.")),
        }
    }

    /// A device opened a connection. The returned token is cancelled if the device is revoked.
    pub fn device_joined(&self, id: &str) -> CancellationToken {
        let kick = CancellationToken::new();
        let mut live = lock(&self.devices.live);
        let conns = live.entry(id.to_string()).or_default();
        conns.retain(|c| !c.is_cancelled());
        conns.push(kick.clone());
        drop(live);
        self.hub.changed("devices");
        kick
    }

    /// A device's connection ended.
    pub fn device_left(&self, id: &str, kick: &CancellationToken) {
        kick.cancel();
        let mut live = lock(&self.devices.live);
        if let Some(conns) = live.get_mut(id) {
            conns.retain(|c| !c.is_cancelled());
            if conns.is_empty() {
                live.remove(id);
            }
        }
        drop(live);
        let _ = self.db.touch_device(id, self.now());
        self.hub.changed("devices");
    }

    pub fn devices(&self) -> RpcResult<Vec<Device>> {
        let mut list = self.db.devices()?;
        let live = lock(&self.devices.live);
        for d in &mut list {
            d.online = live.get(&d.id).is_some_and(|c| c.iter().any(|c| !c.is_cancelled()));
        }
        Ok(list)
    }

    /// Take a device's access away and close its connections.
    pub fn revoke_device(&self, id: &str) -> RpcResult<()> {
        if !self.db.revoke_device(id, self.now())? {
            return Err(RpcErr::not_found(&format!("device {id}")));
        }
        for kick in lock(&self.devices.live).remove(id).unwrap_or_default() {
            kick.cancel();
        }
        self.hub.changed("devices");
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hashes_are_hex_sha256() {
        assert_eq!(token_hash("abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        assert_eq!(secret().len(), 64);
        assert_ne!(secret(), secret());
    }
}
