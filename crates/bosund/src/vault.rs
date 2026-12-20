//! The vault: logins, API keys and cookies, encrypted at rest.
//!
//! - Values are sealed with XChaCha20-Poly1305. The key lives in the macOS Keychain, or in a
//!   key file only the owner can read (`vault.key`, mode 0600) on other systems and in tests.
//! - The model never sees a value. A bot asks to use an entry (`vault_request`), the owner
//!   answers a card, and the daemon then adds the value to requests it makes for the bot
//!   (`http_request`), only when the URL is on the entry's origin.
//! - Values the daemon has used are replaced with `[redacted]` in tool results and bot text.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bosun_proto::*;
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use hmac::{Hmac, Mac};
use reqwest::Url;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha1::Sha1;

use crate::config::VaultKey;
use crate::db::new_id;
use crate::error::{RpcErr, RpcResult};
use crate::turns::TurnCtx;
use crate::{Daemon, lock};

const NONCE_LEN: usize = 24;
/// How long an "allow once" lasts for one bot and entry.
const GRANT_MS: i64 = 15 * 60 * 1000;
const MAX_BODY_CHARS: usize = 20_000;
pub const REDACTED: &str = "[redacted]";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Cookie {
    pub domain: String,
    pub name: String,
    pub value: String,
    pub path: String,
    /// Seconds since 1970; 0 for a session cookie.
    pub expires: i64,
    pub secure: bool,
    pub http_only: bool,
}

/// What is sealed in an entry.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Secret {
    ApiKey { value: String, header: String, prefix: String },
    Login { password: String, totp_seed: Option<String> },
    Cookies { cookies: Vec<Cookie> },
}

/// A stored entry: what clients see plus the sealed secret.
#[derive(Debug, Clone)]
pub struct VaultRow {
    pub entry: VaultEntry,
    pub sealed: Vec<u8>,
}

#[derive(Default)]
pub struct VaultState {
    key: Mutex<Option<[u8; 32]>>,
    /// (bot id, entry id) → until when the bot may use the entry.
    grants: Mutex<HashMap<(String, String), i64>>,
    /// Values the daemon has put into requests. Never shown again.
    used: Mutex<Vec<String>>,
}

// ---- sealing ----
fn random<const N: usize>() -> RpcResult<[u8; N]> {
    let mut buf = [0u8; N];
    getrandom::fill(&mut buf).map_err(|e| RpcErr::internal(format!("no random bytes: {e}")))?;
    Ok(buf)
}

/// Encrypt `plain`. `aad` (the entry id) ties the result to its row. Output: nonce, then ciphertext.
pub fn seal(key: &[u8; 32], aad: &[u8], plain: &[u8]) -> RpcResult<Vec<u8>> {
    let nonce: [u8; NONCE_LEN] = random()?;
    let cipher = XChaCha20Poly1305::new_from_slice(key).map_err(RpcErr::internal)?;
    let sealed = cipher
        .encrypt(&XNonce::from(nonce), Payload { msg: plain, aad })
        .map_err(|_| RpcErr::internal("could not encrypt"))?;
    Ok([nonce.as_slice(), &sealed].concat())
}

pub fn open(key: &[u8; 32], aad: &[u8], sealed: &[u8]) -> RpcResult<Vec<u8>> {
    if sealed.len() < NONCE_LEN {
        return Err(RpcErr::internal("vault entry is damaged"));
    }
    let (nonce, body) = sealed.split_at(NONCE_LEN);
    let nonce: [u8; NONCE_LEN] = nonce.try_into().expect("split at the nonce length");
    let cipher = XChaCha20Poly1305::new_from_slice(key).map_err(RpcErr::internal)?;
    cipher
        .decrypt(&XNonce::from(nonce), Payload { msg: body, aad })
        .map_err(|_| RpcErr::internal(
                "this vault entry can't be opened: it was sealed with a key the vault no longer has, or it is damaged. Remove it and add it again",
            ))
}

fn key_from_hex(text: &str) -> Option<[u8; 32]> {
    hex::decode(text.trim()).ok()?.try_into().ok()
}

fn file_key(path: &std::path::Path) -> RpcResult<[u8; 32]> {
    if let Ok(text) = std::fs::read_to_string(path) {
        return key_from_hex(&text).ok_or_else(|| RpcErr::internal("vault.key is not a valid key"));
    }
    let key: [u8; 32] = random()?;
    crate::write_private(path, &hex::encode(key)).map_err(RpcErr::internal)?;
    Ok(key)
}

/// The key on Linux: in the desktop's keyring when there is one, else in the key file.
///
/// What the home already uses stays: a `vault.key` file is read as before, and a home whose key
/// went to the keyring (it leaves the marker `vault.keyring`) never falls back to a new file key,
/// which could not open what the old one sealed. It says the keyring is locked or gone instead.
pub(crate) fn ring_key(home: &std::path::Path, ring: &dyn crate::keyring::Ring) -> RpcResult<[u8; 32]> {
    let file = home.join("vault.key");
    if file.exists() {
        return file_key(&file);
    }
    let marker = home.join("vault.keyring");
    let kept = marker.exists();
    let account = home.display().to_string();
    let attrs = [("service", "Bosun Vault"), ("account", account.as_str())];
    let mark = || {
        let _ = crate::write_private(&marker, "The vault's key is in this desktop's keyring.\n");
    };
    match ring.find(&attrs) {
        Ok(Some(secret)) => {
            let key = String::from_utf8(secret)
                .ok()
                .and_then(|t| key_from_hex(&t))
                .ok_or_else(|| RpcErr::internal("the vault key in the keyring is not valid"))?;
            if !kept {
                mark();
            }
            Ok(key)
        }
        Ok(None) if kept => Err(RpcErr::refused(
            "The vault's key is no longer in this desktop's keyring, so the vault can't be opened.",
        )),
        Ok(None) => {
            let key: [u8; 32] = random()?;
            match ring.store("Bosun Vault", &attrs, hex::encode(key).as_bytes()) {
                Ok(()) => {
                    mark();
                    Ok(key)
                }
                Err(e) => {
                    tracing::warn!("the keyring did not keep the vault key ({e}); using vault.key");
                    file_key(&file)
                }
            }
        }
        Err(e) if kept => Err(RpcErr::refused(format!(
            "The keyring that holds the vault's key is locked or not running ({e}). Unlock it and try again."
        ))),
        Err(_) => file_key(&file),
    }
}

/// The key the Keychain holds, or a new one, but only where a new one can cost nothing.
///
/// `read` gives `Ok(None)` when the Keychain answered and has no such item. A read that failed
/// (the owner said no to the prompt, the Keychain is locked, macOS no longer knows this program)
/// is never taken for "no key yet": a new key written over the old one would leave everything in
/// the vault closed for good. `in_use` says the vault already holds entries, which only the key
/// that sealed them can open, so a missing key is said and not replaced.
pub(crate) fn kept_key(
    read: impl FnOnce() -> Result<Option<Vec<u8>>, String>,
    write: impl FnOnce(&[u8]) -> Result<(), String>,
    in_use: bool,
) -> RpcResult<[u8; 32]> {
    match read() {
        Ok(Some(stored)) => String::from_utf8(stored)
            .ok()
            .and_then(|t| key_from_hex(&t))
            .ok_or_else(|| RpcErr::internal("the vault key in the Keychain is not valid")),
        Ok(None) if in_use => Err(RpcErr::refused(
            "The vault's key is no longer in the Keychain, so what the vault holds can't be opened. Remove those entries and add them again.",
        )),
        Ok(None) => {
            let key: [u8; 32] = random()?;
            write(hex::encode(key).as_bytes())
                .map_err(|e| RpcErr::refused(format!("the Keychain did not store the vault key: {e}")))?;
            Ok(key)
        }
        Err(e) => Err(RpcErr::refused(format!(
            "The Keychain did not give the vault's key ({e}). Allow Bosun to use it, or restart Bosun, and try again."
        ))),
    }
}

/// The key in the login Keychain. macOS decides whether to ask the owner; nothing here gets
/// around that prompt.
#[cfg(target_os = "macos")]
fn keychain_key(account: &str, in_use: bool) -> RpcResult<[u8; 32]> {
    use security_framework::passwords::{get_generic_password, set_generic_password};
    const SERVICE: &str = "Bosun Vault";
    /// `errSecItemNotFound`: the one answer that means there is no key yet.
    const NOT_FOUND: i32 = -25300;
    kept_key(
        || match get_generic_password(SERVICE, account) {
            Ok(stored) => Ok(Some(stored)),
            Err(e) if e.code() == NOT_FOUND => Ok(None),
            Err(e) => Err(e.to_string()),
        },
        |key| set_generic_password(SERVICE, account, key).map_err(|e| e.to_string()),
        in_use,
    )
}

#[cfg(not(target_os = "macos"))]
fn keychain_key(_account: &str, _in_use: bool) -> RpcResult<[u8; 32]> {
    Err(RpcErr::refused("there is no Keychain on this system; use the key file"))
}

// ---- origins ----
/// `scheme://host[:port]` of a URL or bare host (`https` when no scheme is given).
pub fn origin_of(input: &str) -> Result<String, String> {
    let text = input.trim();
    let with_scheme = if text.contains("://") { text.to_string() } else { format!("https://{text}") };
    let url = Url::parse(&with_scheme).map_err(|_| format!("{input:?} is not a site or URL"))?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err("only http and https sites can hold secrets".into());
    }
    let host = url.host_str().ok_or_else(|| format!("{input:?} has no host"))?.to_lowercase();
    Ok(match url.port() {
        Some(port) => format!("{}://{host}:{port}", url.scheme()),
        None => format!("{}://{host}", url.scheme()),
    })
}

/// May this entry's value be sent to `url`? Logins and keys: the exact origin. Cookies: the
/// entry's domain and its subdomains, over the same scheme.
/// Headers a bot may set on a vault request: not the one that carries the value, and none that
/// route the request somewhere else or change how it is framed.
fn header_allowed(name: &str, own: &str) -> bool {
    let n = name.trim().to_ascii_lowercase();
    !(n == own
        || n.starts_with("proxy-")
        || matches!(
            &n[..],
            "host"
                | "connection"
                | "te"
                | "upgrade"
                | "transfer-encoding"
                | "content-length"
                | "cookie"
                | "authorization"
                | "keep-alive"
                | "forwarded"
                | "x-forwarded-host"
                | "x-forwarded-for"
                | "x-forwarded-proto"
                | "x-original-url"
                | "x-rewrite-url"
        ))
}

/// Whether a cookie goes to `host` and `path`. A domain with a leading dot is for the site and
/// its subdomains; without one, the host alone. The path matches by whole segments.
fn cookie_matches(c: &Cookie, host: &str, path: &str) -> bool {
    let on_host = match c.domain.strip_prefix('.') {
        Some(d) => {
            let d = d.to_lowercase();
            host == d || host.ends_with(&format!(".{d}"))
        }
        None => host == c.domain.to_lowercase(),
    };
    let p = if c.path.is_empty() { "/" } else { &c.path };
    let on_path =
        path == p || (path.starts_with(p) && (p.ends_with('/') || path[p.len()..].starts_with('/')));
    on_host && on_path
}

/// A value and the forms it is often echoed in: URL-encoded, JSON-escaped and base64.
fn encodings(v: &str) -> Vec<String> {
    let mut out = vec![v.to_string()];
    let url: String = v
        .bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect();
    let json = serde_json::to_string(v).unwrap_or_default();
    let json = json.trim_matches('"').to_string();
    for form in [url, json, base64(v.as_bytes())] {
        if form.chars().count() >= 4 && !out.contains(&form) {
            out.push(form);
        }
    }
    out
}

pub fn origin_allows(entry: &VaultEntry, url: &Url) -> bool {
    let Ok(target) = origin_of(url.as_str()) else { return false };
    if entry.kind != "cookies" {
        return target == entry.origin;
    }
    let Ok(home) = Url::parse(&entry.origin) else { return false };
    let (Some(domain), Some(host)) = (home.host_str(), url.host_str()) else { return false };
    let host = host.to_lowercase();
    home.scheme() == url.scheme()
        && home.port() == url.port()
        && (host == domain || host.ends_with(&format!(".{domain}")))
}

// ---- one-time codes ----
fn base32_decode(text: &str) -> Option<Vec<u8>> {
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
    let (mut bits, mut count, mut out) = (0u32, 0u32, vec![]);
    for c in text.bytes().filter(|c| !matches!(c, b' ' | b'-' | b'=')) {
        let v = ALPHABET.iter().position(|a| *a == c.to_ascii_uppercase())? as u32;
        bits = (bits << 5) | v;
        count += 5;
        if count >= 8 {
            count -= 8;
            out.push((bits >> count) as u8);
            bits &= (1 << count) - 1;
        }
    }
    Some(out)
}

/// How a login's one-time codes are made (RFC 6238).
#[derive(Debug, Clone, PartialEq)]
struct TotpSpec {
    key: Vec<u8>,
    digits: u32,
    period: u64,
    algorithm: TotpAlgorithm,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum TotpAlgorithm {
    Sha1,
    Sha256,
    Sha512,
}

/// Read a one-time code secret: a base32 secret, or an `otpauth://totp/...` link from a QR code
/// (its `secret`, and `digits`, `period` and `algorithm` when given).
fn totp_spec(seed: &str) -> Result<TotpSpec, String> {
    let seed = seed.trim();
    let mut spec = TotpSpec { key: vec![], digits: 6, period: 30, algorithm: TotpAlgorithm::Sha1 };
    if seed.len() > 2048 {
        return Err("the one-time code secret is too long".into());
    }
    let secret = if seed.get(..10).is_some_and(|p| p.eq_ignore_ascii_case("otpauth://")) {
        let url = Url::parse(seed).map_err(|_| "the otpauth link is not valid")?;
        if !url.host_str().is_some_and(|h| h.eq_ignore_ascii_case("totp")) {
            return Err("only time-based (totp) otpauth links are supported".into());
        }
        let mut secret = None;
        for (k, v) in url.query_pairs() {
            match k.to_ascii_lowercase().as_str() {
                "secret" => secret = Some(v.to_string()),
                "digits" => {
                    spec.digits =
                        v.parse().ok().filter(|d| (6..=8).contains(d)).ok_or("digits must be 6, 7 or 8")?
                }
                "period" => {
                    spec.period = v
                        .parse()
                        .ok()
                        .filter(|p| (1..=300).contains(p))
                        .ok_or("period must be 1 to 300 seconds")?
                }
                "algorithm" => {
                    spec.algorithm = match v.to_ascii_uppercase().as_str() {
                        "SHA1" => TotpAlgorithm::Sha1,
                        "SHA256" => TotpAlgorithm::Sha256,
                        "SHA512" => TotpAlgorithm::Sha512,
                        _ => return Err("algorithm must be SHA1, SHA256 or SHA512".into()),
                    }
                }
                _ => {}
            }
        }
        secret.ok_or("the otpauth link has no secret")?
    } else {
        seed.to_string()
    };
    spec.key =
        base32_decode(&secret).filter(|k| !k.is_empty()).ok_or("the one-time code secret is not base32")?;
    Ok(spec)
}

fn hotp_digest(algorithm: TotpAlgorithm, key: &[u8], counter: u64) -> Result<Vec<u8>, String> {
    let msg = counter.to_be_bytes();
    Ok(match algorithm {
        TotpAlgorithm::Sha1 => {
            let mut mac = Hmac::<Sha1>::new_from_slice(key).map_err(|e| e.to_string())?;
            mac.update(&msg);
            mac.finalize().into_bytes().to_vec()
        }
        TotpAlgorithm::Sha256 => {
            let mut mac = Hmac::<sha2::Sha256>::new_from_slice(key).map_err(|e| e.to_string())?;
            mac.update(&msg);
            mac.finalize().into_bytes().to_vec()
        }
        TotpAlgorithm::Sha512 => {
            let mut mac = Hmac::<sha2::Sha512>::new_from_slice(key).map_err(|e| e.to_string())?;
            mac.update(&msg);
            mac.finalize().into_bytes().to_vec()
        }
    })
}

/// Is this a one-time code secret Bosun can use?
pub fn totp_check(seed: &str) -> Result<(), String> {
    totp_spec(seed).map(|_| ())
}

/// The code for a one-time code secret (base32 or `otpauth://`) at a time (RFC 6238).
pub fn totp(seed: &str, unix_secs: i64) -> Result<String, String> {
    let spec = totp_spec(seed)?;
    let counter = (unix_secs.max(0) as u64) / spec.period;
    let digest = hotp_digest(spec.algorithm, &spec.key, counter)?;
    let at = (digest[digest.len() - 1] & 0x0f) as usize;
    let code = u32::from_be_bytes([digest[at] & 0x7f, digest[at + 1], digest[at + 2], digest[at + 3]]);
    Ok(format!("{:0width$}", code % 10u32.pow(spec.digits), width = spec.digits as usize))
}

fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let n = (chunk[0] as u32) << 16
            | (*chunk.get(1).unwrap_or(&0) as u32) << 8
            | *chunk.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(ALPHABET[((n >> (18 - 6 * i)) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// Replace every secret in `secrets` with `[redacted]`. Short values (under 4 characters) are
/// left alone: they would blank out ordinary text.
pub fn redact_with(text: &str, secrets: &[String]) -> String {
    let mut out = text.to_string();
    for s in secrets.iter().filter(|s| s.chars().count() >= 4) {
        if out.contains(s.as_str()) {
            out = out.replace(s.as_str(), REDACTED);
        }
    }
    out
}

/// Redact streamed text: the part that can go out now, and the end held back because it could
/// be the start of a secret that the next piece finishes.
pub fn redact_stream(text: &str, secrets: &[String]) -> (String, String) {
    let out = redact_with(text, secrets);
    let longest = secrets.iter().filter(|s| s.chars().count() >= 4).map(|s| s.len()).max().unwrap_or(0);
    // The longest end of the text that begins some secret (and is not all of it).
    let cut = out
        .char_indices()
        .map(|(i, _)| i)
        .filter(|i| out.len() - i < longest)
        .find(|&i| {
            let end = &out[i..];
            secrets.iter().any(|s| s.chars().count() >= 4 && s.len() > end.len() && s.starts_with(end))
        })
        .unwrap_or(out.len());
    (out[..cut].to_string(), out[cut..].to_string())
}

impl Daemon {
    pub(crate) fn vault_key(&self) -> RpcResult<[u8; 32]> {
        if let Some(key) = *lock(&self.vault.key) {
            return Ok(key);
        }
        let home = &self.config.home;
        // On Linux a home whose key is in the keyring keeps it there, however it is started.
        let in_ring = cfg!(target_os = "linux")
            && (self.config.vault_key == VaultKey::Keychain
                || (home.join("vault.keyring").exists() && !home.join("vault.key").exists()));
        let key = match self.config.vault_key {
            _ if in_ring => ring_key(home, &crate::keyring::Desktop)?,
            VaultKey::File => file_key(&home.join("vault.key"))?,
            VaultKey::Keychain => {
                keychain_key(&home.display().to_string(), !self.db.vault_rows()?.is_empty())?
            }
        };
        *lock(&self.vault.key) = Some(key);
        Ok(key)
    }

    pub fn vault_list(&self) -> RpcResult<Vec<VaultEntry>> {
        Ok(self.db.vault_rows()?.into_iter().map(|r| r.entry).collect())
    }

    /// Seal a secret and store it. `detail` is a note that is safe to show.
    pub fn vault_put(
        &self,
        name: &str,
        origin: &str,
        username: Option<String>,
        detail: &str,
        secret: &Secret,
    ) -> RpcResult<VaultEntry> {
        if name.trim().is_empty() {
            return Err(RpcErr::invalid("a vault entry needs a name"));
        }
        if self.db.vault_rows()?.iter().any(|r| r.entry.name.eq_ignore_ascii_case(name.trim())) {
            return Err(RpcErr::invalid(format!("there is already an entry called {}", name.trim())));
        }
        let kind = match secret {
            Secret::ApiKey { .. } => "api_key",
            Secret::Login { .. } => "login",
            Secret::Cookies { .. } => "cookies",
        };
        let entry = VaultEntry {
            id: new_id("vault"),
            kind: kind.into(),
            name: name.trim().to_string(),
            origin: origin_of(origin).map_err(RpcErr::invalid)?,
            username: username.filter(|u| !u.trim().is_empty()),
            detail: detail.to_string(),
            created_at: self.now(),
        };
        let plain = serde_json::to_vec(secret).map_err(RpcErr::internal)?;
        let sealed = seal(&self.vault_key()?, entry.id.as_bytes(), &plain)?;
        self.db.insert_vault(&VaultRow { entry: entry.clone(), sealed })?;
        self.hub.changed("vault");
        Ok(entry)
    }

    /// The owner adds a login or an API key.
    pub fn vault_add(&self, p: VaultAdd) -> RpcResult<VaultEntry> {
        if p.secret.is_empty() {
            return Err(RpcErr::invalid("the secret is empty"));
        }
        match p.kind.as_str() {
            "api_key" => {
                let secret = Secret::ApiKey {
                    value: p.secret,
                    header: p
                        .header
                        .filter(|h| !h.trim().is_empty())
                        .unwrap_or_else(|| "Authorization".into()),
                    prefix: p.prefix.unwrap_or_else(|| "Bearer ".into()),
                };
                self.vault_put(&p.name, &p.origin, None, "", &secret)
            }
            "login" => {
                let seed = p.totp_seed.map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
                if let Some(seed) = &seed {
                    totp_check(seed).map_err(RpcErr::invalid)?;
                }
                let detail = if seed.is_some() { "with one-time codes" } else { "" };
                let secret = Secret::Login { password: p.secret, totp_seed: seed };
                self.vault_put(&p.name, &p.origin, p.username, detail, &secret)
            }
            other => Err(RpcErr::invalid(format!("unknown kind {other}: use api_key or login"))),
        }
    }

    /// Add, change or remove a login's one-time code secret. The password stays as it was.
    pub fn vault_set_totp(&self, id: &str, seed: Option<String>) -> RpcResult<VaultEntry> {
        let row = self
            .db
            .vault_rows()?
            .into_iter()
            .find(|r| r.entry.id == id)
            .ok_or(RpcErr::not_found("vault entry"))?;
        let Secret::Login { password, .. } = self.vault_secret(&row)? else {
            return Err(RpcErr::invalid("only logins have one-time codes"));
        };
        let seed = seed.map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
        if let Some(seed) = &seed {
            totp_check(seed).map_err(RpcErr::invalid)?;
        }
        let detail = if seed.is_some() { "with one-time codes" } else { "" };
        let plain =
            serde_json::to_vec(&Secret::Login { password, totp_seed: seed }).map_err(RpcErr::internal)?;
        let sealed = seal(&self.vault_key()?, row.entry.id.as_bytes(), &plain)?;
        self.db.update_vault_secret(id, detail, &sealed)?;
        // A yes given before the login made codes does not cover the codes: bots ask again.
        lock(&self.vault.grants).retain(|(_, entry), _| entry != id);
        self.hub.changed("vault");
        Ok(VaultEntry { detail: detail.into(), ..row.entry })
    }

    pub fn vault_delete(&self, id: &str) -> RpcResult<()> {
        self.db.delete_vault(id)?;
        lock(&self.vault.grants).retain(|(_, entry), _| entry != id);
        self.hub.changed("vault");
        Ok(())
    }

    /// Open an entry's secret. Daemon-internal: nothing that calls this may hand the value to a
    /// client or a model.
    pub fn vault_secret(&self, row: &VaultRow) -> RpcResult<Secret> {
        let plain = open(&self.vault_key()?, row.entry.id.as_bytes(), &row.sealed)?;
        serde_json::from_slice(&plain).map_err(RpcErr::internal)
    }

    pub(crate) fn vault_find(&self, key: &str) -> Result<VaultRow, String> {
        let key = key.trim();
        self.db
            .vault_rows()
            .map_err(|e| e.message)?
            .into_iter()
            .find(|r| r.entry.id == key || r.entry.name.eq_ignore_ascii_case(key))
            .ok_or_else(|| format!("no vault entry called {key:?}"))
    }

    fn vault_rule_key(entry: &VaultEntry) -> String {
        format!("vault:{}", entry.id)
    }

    /// May this bot use this entry right now?
    /// May this bot ask for this entry at all? (The owner can narrow a bot to some entries.)
    pub fn vault_open_to(&self, bot_id: &str, entry: &VaultEntry) -> bool {
        match self.db.bot(bot_id).map(|b| b.settings.vault_allow) {
            Ok(Some(list)) => list.contains(&entry.id),
            _ => true,
        }
    }

    pub fn vault_granted(&self, bot_id: &str, entry: &VaultEntry) -> bool {
        if !self.vault_open_to(bot_id, entry) {
            return false;
        }
        if self.db.approval_rule(bot_id, &Self::vault_rule_key(entry)).ok().flatten().as_deref()
            == Some("allow")
        {
            return true;
        }
        let until = lock(&self.vault.grants).get(&(bot_id.to_string(), entry.id.clone())).copied();
        until.is_some_and(|t| t > self.now())
    }

    /// A bot asks to use an entry. The owner answers a card; the bot only learns yes or no.
    pub async fn vault_request(
        self: &Arc<Self>,
        ctx: &TurnCtx,
        entry: &str,
        reason: &str,
    ) -> Result<String, String> {
        let row = self.vault_find(entry)?;
        let e = row.entry;
        if !self.vault_open_to(&ctx.bot_id, &e) {
            return Err(format!("The owner has not given you access to {}.", e.name));
        }
        let how = format!(
            "Call `http_request` with vault=\"{}\"; the value is added for you, only on {}. You never see it.",
            e.name, e.origin
        );
        match self.db.approval_rule(&ctx.bot_id, &Self::vault_rule_key(&e)).map_err(|e| e.message)?.as_deref()
        {
            Some("allow") => return Ok(format!("Already approved. {how}")),
            Some("block") => return Err(format!("The owner has blocked {} for you.", e.name)),
            _ => {}
        }
        if self.vault_granted(&ctx.bot_id, &e) {
            return Ok(format!("Already approved. {how}"));
        }
        let bot = self.db.bot(&ctx.bot_id).map_err(|e| e.message)?;
        let intent = format!("{} wants to use {} on {}", bot.name, e.name, e.origin);
        let payload = json!({ "entry_id": e.id, "rule_key": Self::vault_rule_key(&e), "intent": intent, "reason": reason });
        let mut expiry = None;
        let (name, origin) = (e.name.clone(), e.origin.clone());
        let card_id = self
            .post_card(ctx, "vault", payload, |id, expires_at| {
                expiry = expires_at;
                Block::Vault { card_id: id.into(), entry: name, origin, decision: None }
            })
            .map_err(|e| e.message)?;
        let answer = self.wait_card(&card_id, expiry).await;
        self.set_going(&bot.id, BotStatus::Working);
        match answer.as_str() {
            "allow" | "always" => {
                lock(&self.vault.grants).insert((bot.id.clone(), e.id.clone()), self.now() + GRANT_MS);
                Ok(format!("Approved. {how}"))
            }
            "expired" => Err("Nobody answered in time, so you may not use it.".into()),
            _ => Err("The owner said no.".into()),
        }
    }

    /// Make an HTTP request for a bot with a vault entry's value added by the daemon. Nothing is
    /// sent unless the owner approved the entry for this bot and the URL is on its origin.
    pub async fn vault_http(self: &Arc<Self>, ctx: &TurnCtx, args: &Value) -> Result<String, String> {
        let text = |k: &str| args.get(k).and_then(Value::as_str).filter(|s| !s.is_empty());
        let url = Url::parse(text("url").ok_or("missing `url`")?).map_err(|e| format!("bad url: {e}"))?;
        let row = self.vault_find(text("vault").ok_or("missing `vault`: name the entry to use")?)?;
        let e = &row.entry;
        if !self.vault_granted(&ctx.bot_id, e) {
            return Err(format!(
                "Not approved. Ask with vault_request for {:?} first. Nothing was sent.",
                e.name
            ));
        }
        if !origin_allows(e, &url) {
            return Err(format!("{} may only be used on {}. Nothing was sent.", e.name, e.origin));
        }
        let method = reqwest::Method::from_bytes(text("method").unwrap_or("GET").to_uppercase().as_bytes())
            .map_err(|_| "bad method".to_string())?;
        // No redirects: a redirect could carry the value to another site.
        let client = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(30))
            .build()
            .map_err(|e| e.to_string())?;
        let mut req = client.request(method, url.clone());
        if let Some(Value::Object(headers)) = args.get("headers") {
            let own = match &e.kind[..] {
                "api_key" => match self.vault_secret(&row).map_err(|e| e.message)? {
                    Secret::ApiKey { header, .. } => header.to_ascii_lowercase(),
                    _ => String::new(),
                },
                "login" => "authorization".into(),
                _ => "cookie".into(),
            };
            for (k, v) in headers {
                if !header_allowed(k, &own) {
                    return Err(format!("the {k} header can't be set here. Nothing was sent."));
                }
                if let Some(v) = v.as_str() {
                    req = req.header(k.as_str(), v);
                }
            }
        }
        if let Some(body) = text("body") {
            req = req.body(body.to_string());
        }
        let mut used = vec![];
        match self.vault_secret(&row).map_err(|e| e.message)? {
            Secret::ApiKey { value, header, prefix } => {
                req = req.header(header.as_str(), format!("{prefix}{value}"));
                used.push(value);
            }
            Secret::Login { password, .. } => {
                let pair =
                    base64(format!("{}:{password}", e.username.clone().unwrap_or_default()).as_bytes());
                req = req.header("Authorization", format!("Basic {pair}"));
                used.extend([password, pair]);
            }
            Secret::Cookies { cookies } => {
                let host = url.host_str().unwrap_or("").to_lowercase();
                let now = self.now() / 1000;
                let line: Vec<String> = cookies
                    .iter()
                    .filter(|c| {
                        cookie_matches(c, &host, url.path())
                            && (c.expires == 0 || c.expires > now)
                            && (!c.secure || url.scheme() == "https")
                    })
                    .map(|c| format!("{}={}", c.name, c.value))
                    .collect();
                req = req.header("Cookie", line.join("; "));
                used.extend(cookies.into_iter().map(|c| c.value));
            }
        }
        self.vault_note_used(used);
        let res = req.send().await.map_err(|e| self.redact(&format!("the request failed: {e}")))?;
        let status = res.status();
        // Hide values in the whole body first: a cut could fall inside one and show its start.
        let body = self.redact(&res.text().await.unwrap_or_default());
        let shown: String = body.chars().take(MAX_BODY_CHARS).collect();
        let more = if body.chars().count() > MAX_BODY_CHARS { "\n… (cut)" } else { "" };
        Ok(format!("HTTP {}\n{shown}{more}", status.as_u16()))
    }

    /// Remember values that left the vault, so they are hidden wherever they show up.
    pub(crate) fn vault_note_used(&self, values: impl IntoIterator<Item = String>) {
        let mut seen = lock(&self.vault.used);
        for v in values {
            for form in encodings(&v) {
                if !seen.contains(&form) {
                    seen.push(form);
                }
            }
        }
    }

    /// Hide every value the vault has handed out.
    /// `redact_stream` with the values handed out so far.
    pub fn redact_piece(&self, text: &str) -> (String, String) {
        redact_stream(text, &lock(&self.vault.used))
    }

    pub fn redact(&self, text: &str) -> String {
        let used = lock(&self.vault.used);
        if used.is_empty() { text.to_string() } else { redact_with(text, &used) }
    }
}

#[cfg(test)]
mod tests {
    /// An item's attributes and its secret.
    type Kept = (Vec<(String, String)>, Vec<u8>);

    /// A keyring that can be told to stop answering.
    #[derive(Default)]
    struct FakeRing {
        items: std::sync::Mutex<Vec<Kept>>,
        down: std::sync::atomic::AtomicBool,
    }

    impl crate::keyring::Ring for FakeRing {
        fn find(&self, attrs: &[(&str, &str)]) -> Result<Option<Vec<u8>>, String> {
            if self.down.load(std::sync::atomic::Ordering::SeqCst) {
                return Err("no keyring".into());
            }
            let want: Vec<(String, String)> =
                attrs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
            Ok(self.items.lock().unwrap().iter().find(|(a, _)| *a == want).map(|(_, s)| s.clone()))
        }
        fn store(&self, _label: &str, attrs: &[(&str, &str)], secret: &[u8]) -> Result<(), String> {
            if self.down.load(std::sync::atomic::Ordering::SeqCst) {
                return Err("no keyring".into());
            }
            let attrs = attrs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
            self.items.lock().unwrap().push((attrs, secret.to_vec()));
            Ok(())
        }
    }

    #[test]
    fn a_keychain_that_does_not_answer_never_gets_a_new_key_written_over_the_old_one() {
        use super::kept_key;
        use std::cell::Cell;
        let hex_key = "ab".repeat(32);
        let wrote = Cell::new(0);
        let write = |_: &[u8]| {
            wrote.set(wrote.get() + 1);
            Ok(())
        };
        // The key is there: it is the one used, and nothing is written.
        let key = kept_key(|| Ok(Some(hex_key.clone().into_bytes())), write, true).unwrap();
        assert_eq!(key, [0xab; 32]);
        // The read failed (a refused prompt, a locked Keychain): said, and the old key is left alone,
        // with entries in the vault or without.
        for in_use in [true, false] {
            let err = kept_key(|| Err("User interaction is not allowed.".into()), write, in_use).unwrap_err();
            assert!(err.message.contains("did not give the vault's key"), "{}", err.message);
            assert!(err.message.contains("User interaction is not allowed"), "{}", err.message);
        }
        // No key, but the vault holds entries only the old key opens: said, not replaced.
        let err = kept_key(|| Ok(None), write, true).unwrap_err();
        assert!(err.message.contains("no longer in the Keychain"), "{}", err.message);
        assert_eq!(wrote.get(), 0);
        // No key and an empty vault: the first key is made and kept.
        let kept = Cell::new(Vec::new());
        let key = kept_key(
            || Ok(None),
            |k| {
                kept.set(k.to_vec());
                Ok(())
            },
            false,
        )
        .unwrap();
        assert_eq!(kept.take(), hex::encode(key).into_bytes());
        // A Keychain that does not keep the first key: said, with no key to seal under.
        assert!(kept_key(|| Ok(None), |_| Err("no".into()), false).is_err());
    }

    #[test]
    fn the_key_goes_to_the_keyring_when_there_is_one_and_stays_where_it_is() {
        use super::ring_key;
        use std::sync::atomic::Ordering;
        // A keyring: the key is kept there, the same one each time, and no key file is written.
        let (home, ring) = (tempfile::tempdir().unwrap(), FakeRing::default());
        let key = ring_key(home.path(), &ring).unwrap();
        assert_eq!(ring_key(home.path(), &ring).unwrap(), key);
        assert!(!home.path().join("vault.key").exists() && home.path().join("vault.keyring").exists());
        // The keyring is locked or gone later: no new key is made in a file, the vault says why.
        ring.down.store(true, Ordering::SeqCst);
        let e = ring_key(home.path(), &ring).unwrap_err();
        assert!(e.message.contains("locked or not running"), "{}", e.message);
        assert!(!home.path().join("vault.key").exists());
        // The item was removed from the keyring: said too, not replaced.
        ring.down.store(false, Ordering::SeqCst);
        ring.items.lock().unwrap().clear();
        assert!(ring_key(home.path(), &ring).unwrap_err().message.contains("no longer in"));

        // No keyring: the key file, as before. A keyring that turns up later does not take over.
        let (home, ring) = (tempfile::tempdir().unwrap(), FakeRing::default());
        ring.down.store(true, Ordering::SeqCst);
        let key = ring_key(home.path(), &ring).unwrap();
        assert!(home.path().join("vault.key").exists() && !home.path().join("vault.keyring").exists());
        ring.down.store(false, Ordering::SeqCst);
        assert_eq!(ring_key(home.path(), &ring).unwrap(), key);
        assert!(ring.items.lock().unwrap().is_empty());
    }

    /// The session's real keyring: `BOSUN_SMOKE_KEYRING=1 cargo test -p bosund --lib keyring`
    /// on a Linux desktop. Leaves nothing behind.
    #[test]
    fn smoke_the_real_keyring_keeps_and_gives_back_the_key() {
        if std::env::var("BOSUN_SMOKE_KEYRING").as_deref() != Ok("1") {
            return;
        }
        use crate::keyring::Ring;
        let home = tempfile::tempdir().unwrap();
        let probe = crate::keyring::Desktop.find(&[("service", "Bosun Vault"), ("account", "nobody")]);
        assert_eq!(probe, Ok(None), "the keyring did not answer");
        let key = super::ring_key(home.path(), &crate::keyring::Desktop).unwrap();
        assert!(home.path().join("vault.keyring").exists(), "the key went to a file");
        assert_eq!(super::ring_key(home.path(), &crate::keyring::Desktop).unwrap(), key);
        let account = home.path().display().to_string();
        crate::keyring::forget(&[("service", "Bosun Vault"), ("account", &account)]).unwrap();
        assert!(super::ring_key(home.path(), &crate::keyring::Desktop).is_err());
    }

    #[test]
    fn vault_requests_keep_their_shape() {
        use super::{Cookie, cookie_matches, encodings, header_allowed};
        for bad in ["Host", "proxy-authorization", "Connection", "Transfer-Encoding", "X-Api-Key", "cookie"] {
            assert!(!header_allowed(bad, "x-api-key"), "{bad}");
        }
        assert!(header_allowed("Accept", "x-api-key") && header_allowed("Content-Type", "x-api-key"));
        let c = |domain: &str, path: &str| Cookie {
            domain: domain.into(),
            name: "s".into(),
            value: "v".into(),
            path: path.into(),
            expires: 0,
            secure: true,
            http_only: true,
        };
        assert!(cookie_matches(&c("example.com", "/"), "example.com", "/a"));
        assert!(!cookie_matches(&c("example.com", "/"), "user.example.com", "/a"), "host-only");
        assert!(cookie_matches(&c(".example.com", "/"), "user.example.com", "/a"));
        assert!(cookie_matches(&c(".example.com", "/app"), "example.com", "/app/x"));
        assert!(!cookie_matches(&c(".example.com", "/app"), "example.com", "/apple"));
        let forms = encodings("a b/c\"d");
        assert!(forms.contains(&"a%20b%2Fc%22d".to_string()) && forms.contains(&"a b/c\\\"d".to_string()));
    }

    use super::*;

    /// A secret that comes in two pieces is never shown: the first piece's end waits for the
    /// next, and what turns out not to be a secret goes on.
    #[test]
    fn a_secret_split_across_pieces_is_held_back() {
        let secrets = vec!["hunter2-but-longer".to_string()];
        let (out, keep) = redact_stream("the key is hunter2-b", &secrets);
        assert_eq!((out.as_str(), keep.as_str()), ("the key is ", "hunter2-b"));
        let (out, keep) = redact_stream(&format!("{keep}ut-longer, done"), &secrets);
        assert_eq!(out, format!("{REDACTED}, done"));
        assert!(keep.is_empty());
        let (out, keep) = redact_stream("hunter is a word", &secrets);
        assert_eq!((out.as_str(), keep.as_str()), ("hunter is a word", ""));
        let (out, keep) = redact_stream("ends in h", &secrets);
        assert_eq!((out.as_str(), keep.as_str()), ("ends in ", "h"));
        assert_eq!(redact_stream("no secrets", &[]), ("no secrets".to_string(), String::new()));
    }

    #[test]
    fn sealed_values_open_only_with_the_same_key_and_row() {
        let key = [7u8; 32];
        let sealed = seal(&key, b"vault_1", b"hunter2-but-longer").unwrap();
        assert!(!sealed.windows(7).any(|w| w == b"hunter2"), "the plain text is not in the output");
        assert_eq!(open(&key, b"vault_1", &sealed).unwrap(), b"hunter2-but-longer");
        // Another seal of the same text differs (fresh nonce).
        assert_ne!(seal(&key, b"vault_1", b"hunter2-but-longer").unwrap(), sealed);
        assert!(open(&[8u8; 32], b"vault_1", &sealed).is_err(), "wrong key");
        assert!(open(&key, b"vault_2", &sealed).is_err(), "moved to another row");
        let mut bent = sealed.clone();
        *bent.last_mut().unwrap() ^= 1;
        assert!(open(&key, b"vault_1", &bent).is_err(), "tampered");
        assert!(open(&key, b"vault_1", &sealed[..10]).is_err(), "cut short");
    }

    #[test]
    fn the_key_file_is_private_and_stable() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("vault.key");
        let key = file_key(&path).unwrap();
        assert_eq!(file_key(&path).unwrap(), key);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        }
    }

    #[test]
    fn redaction_hides_used_values() {
        let secrets = vec!["sk-test-abc123".to_string(), "pw".to_string()];
        assert_eq!(
            redact_with("got sk-test-abc123, twice: sk-test-abc123", &secrets),
            "got [redacted], twice: [redacted]"
        );
        assert_eq!(redact_with("pw is too short to hide", &secrets), "pw is too short to hide");
        assert_eq!(redact_with("nothing here", &secrets), "nothing here");
    }

    #[test]
    fn origins_are_exact_for_keys_and_by_domain_for_cookies() {
        assert_eq!(origin_of("api.Example.com").unwrap(), "https://api.example.com");
        assert_eq!(origin_of("http://127.0.0.1:8080/path?q=1").unwrap(), "http://127.0.0.1:8080");
        assert!(origin_of("ftp://example.com").is_err());
        let entry = |kind: &str, origin: &str| VaultEntry {
            id: "v".into(),
            kind: kind.into(),
            name: "n".into(),
            origin: origin.into(),
            username: None,
            detail: String::new(),
            created_at: 0,
        };
        let url = |u: &str| Url::parse(u).unwrap();
        let key = entry("api_key", "https://api.example.com");
        assert!(origin_allows(&key, &url("https://api.example.com/v1/me")));
        assert!(!origin_allows(&key, &url("http://api.example.com/v1/me")), "other scheme");
        assert!(!origin_allows(&key, &url("https://api.example.com:8443/")), "other port");
        assert!(!origin_allows(&key, &url("https://example.com/")));
        assert!(!origin_allows(&key, &url("https://api.example.com.evil.test/")));
        let jar = entry("cookies", "https://example.com");
        assert!(origin_allows(&jar, &url("https://example.com/")));
        assert!(origin_allows(&jar, &url("https://app.example.com/")));
        assert!(!origin_allows(&jar, &url("https://notexample.com/")));
        assert!(!origin_allows(&jar, &url("http://example.com/")));
    }

    #[test]
    fn one_time_codes_match_the_rfc() {
        // RFC 6238 test secret "12345678901234567890" in base32.
        let seed = "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ";
        assert_eq!(totp(seed, 59).unwrap(), "287082");
        assert_eq!(totp(seed, 1_111_111_109).unwrap(), "081804");
        assert_eq!(totp("gezd gnbv gy3t qojq gezd gnbv gy3t qojq", 59).unwrap(), "287082");
        assert!(totp("not base32!", 0).is_err());
        // The RFC's eight-digit table for SHA-1, SHA-256 and SHA-512, through otpauth links.
        let sha1 = "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ";
        let sha256 = "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQGEZA====";
        let sha512 = "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQGEZDGNA=";
        let link = |secret: &str, algorithm: &str| {
            format!(
                "otpauth://totp/Example:alice@example.com?secret={secret}&issuer=Example&algorithm={algorithm}&digits=8&period=30"
            )
        };
        for (t, a, b, c) in [
            (59, "94287082", "46119246", "90693936"),
            (1_111_111_109, "07081804", "68084774", "25091201"),
            (1_111_111_111, "14050471", "67062674", "99943326"),
            (1_234_567_890, "89005924", "91819424", "93441116"),
            (2_000_000_000, "69279037", "90698825", "38618901"),
            (20_000_000_000, "65353130", "77737706", "47863826"),
        ] {
            assert_eq!(totp(&link(sha1, "SHA1"), t).unwrap(), a, "SHA1 at {t}");
            assert_eq!(totp(&link(sha256, "SHA256"), t).unwrap(), b, "SHA256 at {t}");
            assert_eq!(totp(&link(sha512, "sha512"), t).unwrap(), c, "SHA512 at {t}");
        }
        // A plain link takes the defaults: six digits, 30 seconds, SHA-1.
        assert_eq!(totp(&format!("otpauth://totp/x?secret={sha1}"), 59).unwrap(), "287082");
        assert!(totp_check("123456789\u{e9}AAAA").is_err(), "no panic on a character across byte 10");
        assert!(totp_check(&"A".repeat(5000)).is_err());
        assert_eq!(totp(&format!("  OTPAUTH://TOTP/x?secret={sha1}&period=60  "), 119).unwrap(), "287082");
        for bad in [
            "otpauth://hotp/x?secret=GEZDGNBV&counter=1",
            "otpauth://totp/x?issuer=Example",
            "otpauth://totp/x?secret=GEZDGNBV&digits=10",
            "otpauth://totp/x?secret=GEZDGNBV&period=0",
            "otpauth://totp/x?secret=GEZDGNBV&algorithm=MD5",
            "otpauth://totp/x?secret=not-base32!",
            "",
        ] {
            assert!(totp_check(bad).is_err(), "{bad:?} is refused");
        }
        assert_eq!(base64(b"user:pass"), "dXNlcjpwYXNz");
        assert_eq!(base64(b"a"), "YQ==");
    }
}
