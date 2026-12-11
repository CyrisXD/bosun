//! Import the owner's cookies from a Chromium browser on this Mac into the vault.
//!
//! The owner picks the browser, the profile and the sites. Chromium keeps cookie values
//! encrypted with a password held in the Keychain ("<Browser> Safe Storage"). Bosun asks the
//! Keychain for it the normal way, so macOS shows its own prompt, and nothing here gets around
//! that. Imported cookies go into the vault like any other secret: bots never see the values.
//!
//! Format ("v10" on macOS): AES-128-CBC, key = PBKDF2-HMAC-SHA1(password, "saltysalt", 1003
//! rounds), IV = 16 spaces. From cookie database version 24 the plain text starts with the
//! SHA-256 of the cookie's host.

use std::path::{Path, PathBuf};

use bosun_proto::*;
use cbc::cipher::block_padding::Pkcs7;
use cbc::cipher::{BlockModeDecrypt, BlockModeEncrypt, KeyIvInit};
use rusqlite::{Connection, OpenFlags};
use sha1::Sha1;
use sha2::{Digest, Sha256};

use crate::Daemon;
use crate::error::{RpcErr, RpcResult};
use crate::vault::{Cookie, Secret};

const SALT: &[u8] = b"saltysalt";
const ROUNDS: u32 = 1003;
const IV: [u8; 16] = [b' '; 16];
/// Cookie databases from this version on prefix values with a hash of the host.
const HASHED_HOST_VERSION: i64 = 24;
/// Microseconds between 1601 (Chromium's epoch) and 1970.
const EPOCH_GAP_MICROS: i64 = 11_644_473_600_000_000;

pub struct Browser {
    pub name: &'static str,
    /// Profile folder under `~/Library/Application Support`.
    pub dir: &'static str,
    /// Keychain item that holds the cookie password.
    pub service: &'static str,
    pub account: &'static str,
}

/// Browsers whose storage names are known. Helium is not listed: its names could not be checked.
pub const BROWSERS: &[Browser] = &[
    Browser { name: "Chrome", dir: "Google/Chrome", service: "Chrome Safe Storage", account: "Chrome" },
    Browser {
        name: "Brave",
        dir: "BraveSoftware/Brave-Browser",
        service: "Brave Safe Storage",
        account: "Brave",
    },
    Browser { name: "Arc", dir: "Arc/User Data", service: "Arc Safe Storage", account: "Arc" },
    Browser {
        name: "Edge",
        dir: "Microsoft Edge",
        service: "Microsoft Edge Safe Storage",
        account: "Microsoft Edge",
    },
    Browser { name: "Chromium", dir: "Chromium", service: "Chromium Safe Storage", account: "Chromium" },
];

fn key_for(password: &str) -> [u8; 16] {
    let mut key = [0u8; 16];
    pbkdf2::pbkdf2_hmac::<Sha1>(password.as_bytes(), SALT, ROUNDS, &mut key);
    key
}

/// Decrypt one cookie value. `hashed_host` says whether the database prefixes values with the
/// SHA-256 of `host`.
pub fn decrypt_v10(
    password: &str,
    encrypted: &[u8],
    host: &str,
    hashed_host: bool,
) -> Result<String, String> {
    let body = encrypted.strip_prefix(b"v10").ok_or("not a v10 cookie value")?;
    let plain = cbc::Decryptor::<aes::Aes128>::new(&key_for(password).into(), &IV.into())
        .decrypt_padded_vec::<Pkcs7>(body)
        .map_err(|_| "wrong cookie password or damaged value".to_string())?;
    let value = if hashed_host {
        let digest = Sha256::digest(host.as_bytes());
        plain.strip_prefix(digest.as_slice()).ok_or("the value does not belong to this host")?.to_vec()
    } else {
        plain
    };
    String::from_utf8(value).map_err(|_| "wrong cookie password or damaged value".to_string())
}

/// The inverse of [`decrypt_v10`]. Bosun never writes to a browser; this builds test fixtures.
pub fn encrypt_v10(password: &str, value: &str, host: &str, hashed_host: bool) -> Vec<u8> {
    let mut plain = vec![];
    if hashed_host {
        plain.extend_from_slice(Sha256::digest(host.as_bytes()).as_slice());
    }
    plain.extend_from_slice(value.as_bytes());
    let body = cbc::Encryptor::<aes::Aes128>::new(&key_for(password).into(), &IV.into())
        .encrypt_padded_vec::<Pkcs7>(&plain);
    [b"v10".as_slice(), &body].concat()
}

fn host_matches(host_key: &str, domain: &str) -> bool {
    let host = host_key.trim_start_matches('.').to_lowercase();
    let domain = domain.trim_start_matches('.').to_lowercase();
    host == domain || host.ends_with(&format!(".{domain}"))
}

/// Read the cookies of `domain` (and its subdomains) from a Chromium `Cookies` database.
pub fn read_cookies(db: &Path, password: &str, domain: &str) -> Result<Vec<Cookie>, String> {
    let conn = Connection::open_with_flags(db, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(|e| format!("could not open the cookie database: {e}"))?;
    let version: i64 = conn
        .query_row("SELECT value FROM meta WHERE key = 'version'", [], |r| r.get::<_, String>(0))
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    let hashed = version >= HASHED_HOST_VERSION;
    let mut stmt = conn
        .prepare("SELECT host_key, name, value, encrypted_value, path, expires_utc, is_secure, is_httponly FROM cookies")
        .map_err(|e| format!("not a Chromium cookie database: {e}"))?;
    let rows = stmt
        .query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, Vec<u8>>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, i64>(5)?,
                r.get::<_, i64>(6)?,
                r.get::<_, i64>(7)?,
            ))
        })
        .map_err(|e| e.to_string())?;
    let mut out = vec![];
    for row in rows {
        let (host, name, plain, encrypted, path, expires_utc, secure, http_only) =
            row.map_err(|e| e.to_string())?;
        if !host_matches(&host, domain) {
            continue;
        }
        let value =
            if encrypted.is_empty() { plain } else { decrypt_v10(password, &encrypted, &host, hashed)? };
        out.push(Cookie {
            domain: host,
            name,
            value,
            path,
            expires: if expires_utc == 0 { 0 } else { (expires_utc - EPOCH_GAP_MICROS) / 1_000_000 },
            secure: secure != 0,
            http_only: http_only != 0,
        });
    }
    Ok(out)
}

fn cookie_db(profile_dir: &Path) -> Option<PathBuf> {
    [profile_dir.join("Network/Cookies"), profile_dir.join("Cookies")].into_iter().find(|p| p.is_file())
}

fn profiles_in(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| cookie_db(&e.path()).is_some())
        .map(|e| e.file_name().to_string_lossy().to_string())
        .collect();
    names.sort();
    names
}

/// The browser's cookie password from the Keychain. macOS asks the owner the first time.
#[cfg(target_os = "macos")]
fn safe_storage_password(browser: &Browser) -> RpcResult<String> {
    let bytes = security_framework::passwords::get_generic_password(browser.service, browser.account)
        .map_err(|e| {
            RpcErr::refused(format!("the Keychain did not give {}'s cookie password: {e}", browser.name))
        })?;
    String::from_utf8(bytes).map_err(RpcErr::internal)
}

#[cfg(not(target_os = "macos"))]
fn safe_storage_password(_browser: &Browser) -> RpcResult<String> {
    Err(RpcErr::refused("cookie import from a browser works on macOS only"))
}

impl Daemon {
    /// Browsers found on this machine, with their profiles. Reads folder names only.
    pub fn cookie_browsers(&self) -> Vec<BrowserProfiles> {
        BROWSERS
            .iter()
            .map(|b| BrowserProfiles {
                browser: b.name.to_string(),
                profiles: profiles_in(&self.config.browser_root.join(b.dir)),
            })
            .filter(|b| !b.profiles.is_empty())
            .collect()
    }

    /// Copy the cookies of the given sites from a browser profile into the vault: one entry per
    /// site. Returns the new entries (no values).
    pub fn import_cookies(
        &self,
        browser: &str,
        profile: &str,
        domains: &[String],
    ) -> RpcResult<Vec<VaultEntry>> {
        let b = BROWSERS
            .iter()
            .find(|b| b.name.eq_ignore_ascii_case(browser))
            .ok_or_else(|| RpcErr::invalid(format!("unknown browser {browser}")))?;
        if profile.contains(['/', '\\']) || profile.starts_with('.') {
            return Err(RpcErr::invalid("not a profile name"));
        }
        let domains: Vec<String> = domains
            .iter()
            .map(|d| {
                d.trim()
                    .trim_start_matches("https://")
                    .trim_start_matches("http://")
                    .trim_matches('/')
                    .to_lowercase()
            })
            .filter(|d| !d.is_empty())
            .collect();
        if domains.is_empty() {
            return Err(RpcErr::invalid("name at least one site, like github.com"));
        }
        let source = cookie_db(&self.config.browser_root.join(b.dir).join(profile))
            .ok_or_else(|| RpcErr::not_found(&format!("{} profile {profile}", b.name)))?;
        let password = match &self.config.safe_storage_password {
            Some(p) => p.clone(),
            None => safe_storage_password(b)?,
        };
        // The browser may hold a lock on its database: work on a private copy and remove it after.
        let dir = self.config.home.join("run");
        std::fs::create_dir_all(&dir).map_err(RpcErr::internal)?;
        let copy = dir.join(format!("{}.cookies", crate::db::new_id("import")));
        std::fs::copy(&source, &copy).map_err(RpcErr::internal)?;
        let result = (|| {
            let mut entries = vec![];
            for domain in &domains {
                let cookies = read_cookies(&copy, &password, domain).map_err(RpcErr::refused)?;
                if cookies.is_empty() {
                    continue;
                }
                let name = format!("{} cookies for {domain}", b.name);
                // A new import replaces the old one for the same browser and site.
                if let Some(old) = self.db.vault_rows()?.into_iter().find(|r| r.entry.name == name) {
                    self.vault_delete(&old.entry.id)?;
                }
                let detail = format!("{} cookie{}", cookies.len(), if cookies.len() == 1 { "" } else { "s" });
                entries.push(self.vault_put(&name, domain, None, &detail, &Secret::Cookies { cookies })?);
            }
            Ok(entries)
        })();
        let _ = std::fs::remove_file(&copy);
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_value_round_trips_and_a_wrong_password_fails() {
        for hashed in [false, true] {
            let sealed = encrypt_v10("peanuts", "session=abc123", ".example.com", hashed);
            assert!(sealed.starts_with(b"v10"));
            assert_eq!(decrypt_v10("peanuts", &sealed, ".example.com", hashed).unwrap(), "session=abc123");
            assert!(decrypt_v10("walnuts", &sealed, ".example.com", hashed).is_err());
        }
        // A hashed value moved to another host is refused.
        let sealed = encrypt_v10("peanuts", "v", ".example.com", true);
        assert!(decrypt_v10("peanuts", &sealed, ".evil.test", true).is_err());
        assert!(decrypt_v10("peanuts", b"v11whatever", "h", false).is_err());
    }

    #[test]
    fn hosts_match_a_site_and_its_subdomains_only() {
        assert!(host_matches(".github.com", "github.com"));
        assert!(host_matches("gist.github.com", "github.com"));
        assert!(!host_matches("notgithub.com", "github.com"));
        assert!(!host_matches("github.com.evil.test", "github.com"));
    }
}
