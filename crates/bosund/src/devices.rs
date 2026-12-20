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
    /// Pairing codes nobody has used yet: when each stops working, and the device that made it
    /// (none: this machine's own app or CLI).
    codes: Mutex<HashMap<String, (i64, Option<String>)>>,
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
    /// `by`: the paired device asking for it, which then has added whoever uses it.
    pub fn pair_link(&self, address: Option<&str>, by: Option<&str>) -> RpcResult<Value> {
        let loopback = self.config.bind.is_loopback() && lock(&self.network.open).is_none();
        let address = match address.map(str::trim).filter(|a| !a.is_empty()) {
            Some(a) => a.to_string(),
            None if self.config.bind.is_unspecified() => crate::machine_name(),
            None => self.config.bind.to_string(),
        };
        let warning = (!private_network(&address)).then_some(PLAIN_WARNING);
        let has_port = address.rsplit_once(':').is_some_and(|(_, p)| p.parse::<u16>().is_ok());
        let authority = if has_port { address } else { format!("{address}:{}", self.port()) };
        let code = secret();
        let link = bosun_proto::pair_link(&authority, &code);
        if bosun_proto::parse_pair_link(&link).is_none() {
            return Err(RpcErr::invalid("That is not a host name or IP address."));
        }
        let (now, expires_at) = (self.now(), self.now() + PAIR_CODE_MS);
        let mut codes = lock(&self.devices.codes);
        codes.retain(|_, (until, _)| *until > now);
        codes.insert(code, (expires_at, by.map(str::to_string)));
        Ok(json!({ "link": link, "loopback_only": loopback, "expires_at": expires_at, "warning": warning }))
    }

    /// Trade a pairing code for a device token. The code is spent whether or not this works out.
    pub fn pair(&self, code: &str, name: &str) -> RpcResult<(Device, String)> {
        let found = lock(&self.devices.codes).remove(code);
        let Some((_, added_by)) = found.filter(|(until, _)| *until > self.now()) else {
            return Err(unauthorized(
                "This pairing link has expired or was already used. Make a new one on the host.",
            ));
        };
        // A link from a device that has since lost full control (or was revoked) is no good.
        if let Some(by) = &added_by
            && !self.db.device_full_control(by)?
        {
            return Err(unauthorized("The device that made this pairing link no longer may add devices."));
        }
        let name: String = name.trim().chars().filter(|c| !c.is_control()).take(60).collect();
        let token = secret();
        let device = Device {
            id: crate::db::new_id("dev"),
            name: if name.is_empty() { "A device".into() } else { name },
            created_at: self.now(),
            last_seen: self.now(),
            online: false,
            // Only a device with full control can make a link, so the new one starts with it too;
            // the owner can turn it off on the host.
            full_control: true,
            added_by,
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

    /// Take a device's access away and close its connections, and the same for every device its
    /// pairing links added (and theirs).
    pub fn revoke_device(&self, id: &str) -> RpcResult<()> {
        if !self.db.revoke_device(id, self.now())? {
            return Err(RpcErr::not_found(&format!("device {id}")));
        }
        let mut gone = vec![id.to_string()];
        let mut i = 0;
        while i < gone.len() {
            for child in self.db.devices_added_by(&gone[i])? {
                if self.db.revoke_device(&child, self.now())? {
                    gone.push(child);
                }
            }
            i += 1;
        }
        let mut live = lock(&self.devices.live);
        for d in &gone {
            for kick in live.remove(d).unwrap_or_default() {
                kick.cancel();
            }
        }
        drop(live);
        self.hub.changed("devices");
        Ok(())
    }

    /// Whether a connection's device may do everything (this machine's own app always may).
    pub fn device_full(&self, device: Option<&str>) -> bool {
        device.is_none_or(|id| self.db.device_full_control(id).unwrap_or(false))
    }

    /// Give a device full control, or take it away (this machine's own app only).
    pub fn set_device_full_control(&self, id: &str, on: bool) -> RpcResult<()> {
        if !self.db.set_device_full_control(id, on)? {
            return Err(RpcErr::not_found(&format!("device {id}")));
        }
        // Taking it away also takes it from every device this one's links added (and theirs):
        // they came in on its word.
        let mut changed = vec![id.to_string()];
        let mut i = 0;
        while !on && i < changed.len() {
            for child in self.db.devices_added_by(&changed[i])? {
                if !changed.contains(&child) && self.db.set_device_full_control(&child, false)? {
                    changed.push(child);
                }
            }
            i += 1;
        }
        let mut live = lock(&self.devices.live);
        for d in &changed {
            for kick in live.remove(d).unwrap_or_default() {
                // Its connections start again under the new rule.
                kick.cancel();
            }
        }
        drop(live);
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

/// Said when a pairing link points at an address outside this computer and Tailscale: devices
/// talk to the host over plain ws://, so anyone on that network can watch the traffic.
pub const PLAIN_WARNING: &str = "This address is on a shared network. Bosun's connection is not encrypted, so others on this network could read it. Use Tailscale, or pair only on a network you trust.";

/// True for addresses where plain ws:// is safe enough: this computer itself, or Tailscale
/// (an encrypted WireGuard tunnel), by IP or by its MagicDNS name.
pub fn private_network(address: &str) -> bool {
    let host = address.trim();
    let host = match host.strip_prefix('[') {
        Some(rest) => rest.split(']').next().unwrap_or(""),
        None if host.matches(':').count() == 1 => host.split(':').next().unwrap_or(""),
        None => host,
    };
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    if host == "localhost" || host.ends_with(".localhost") || host.ends_with(".ts.net") {
        return true;
    }
    host.parse::<std::net::IpAddr>().is_ok_and(|ip| ip.is_loopback() || crate::network::tailscale_range(ip))
}

#[cfg(test)]
mod plain_network_tests {
    use super::private_network as p;

    #[test]
    fn only_loopback_and_tailscale_count_as_private() {
        for ok in [
            "127.0.0.1",
            "127.0.0.1:7777",
            "localhost",
            "[::1]:7777",
            "::1",
            "100.101.30.69:7777",
            "mac.tail1234.ts.net",
            "mac.tail1234.ts.net:7777",
            "[fd7a:115c:a1e0::1]:7777",
        ] {
            assert!(p(ok), "{ok}");
        }
        for bad in [
            "192.168.1.5",
            "192.168.1.5:7777",
            "10.0.0.2",
            "my-mac.local",
            "my-mac",
            "example.com",
            "100.128.0.1",
            "ts.net.evil.com",
        ] {
            assert!(!p(bad), "{bad}");
        }
    }
}
