//! Import the owner's cookies from a Chromium browser on this computer into the vault.
//!
//! The owner picks the browser, the profile and the sites. Chromium keeps cookie values
//! encrypted with a password held in the Keychain ("<Browser> Safe Storage") on macOS, and in
//! the desktop's keyring on Linux. Bosun asks for it the normal way, so the system shows its own
//! prompt, and nothing here gets around that. Imported cookies go into the vault like any other
//! secret: bots never see the values.
//!
//! Format: AES-128-CBC, key = PBKDF2-HMAC-SHA1(password, "saltysalt"), IV = 16 spaces. macOS:
//! values start "v10", 1003 rounds. Linux: 1 round; "v11" values use the keyring's password,
//! "v10" values the fixed password "peanuts" (a browser that found no keyring). From cookie
//! database version 24 the plain text starts with the SHA-256 of the cookie's host.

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
const LINUX_ROUNDS: u32 = 1;
/// What Chromium on Linux seals with when it has no keyring.
const NO_KEYRING: &str = "peanuts";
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
    /// Linux: its profile folders under the home folder (its own, then Flatpak's and Snap's),
    /// and the name of its keyring item. No folders: no Linux build.
    pub linux: &'static [&'static str],
    pub linux_label: &'static str,
}

/// Browsers whose storage names are known. Helium is not listed: its names could not be checked.
pub const BROWSERS: &[Browser] = &[
    Browser {
        name: "Chrome",
        dir: "Google/Chrome",
        service: "Chrome Safe Storage",
        account: "Chrome",
        linux: &[".config/google-chrome", ".var/app/com.google.Chrome/config/google-chrome"],
        linux_label: "Chrome Safe Storage",
    },
    Browser {
        name: "Brave",
        dir: "BraveSoftware/Brave-Browser",
        service: "Brave Safe Storage",
        account: "Brave",
        linux: &[
            ".config/BraveSoftware/Brave-Browser",
            ".var/app/com.brave.Browser/config/BraveSoftware/Brave-Browser",
        ],
        linux_label: "Brave Safe Storage",
    },
    Browser {
        name: "Arc",
        dir: "Arc/User Data",
        service: "Arc Safe Storage",
        account: "Arc",
        linux: &[],
        linux_label: "",
    },
    Browser {
        name: "Edge",
        dir: "Microsoft Edge",
        service: "Microsoft Edge Safe Storage",
        account: "Microsoft Edge",
        linux: &[".config/microsoft-edge", ".var/app/com.microsoft.Edge/config/microsoft-edge"],
        // Edge on Linux keeps Chromium's name for it.
        linux_label: "Chromium Safe Storage",
    },
    Browser {
        name: "Chromium",
        dir: "Chromium",
        service: "Chromium Safe Storage",
        account: "Chromium",
        linux: &[
            ".config/chromium",
            "snap/chromium/common/chromium",
            ".var/app/org.chromium.Chromium/config/chromium",
        ],
        linux_label: "Chromium Safe Storage",
    },
];

/// The keys a browser's cookie values may be sealed with.
pub struct Keys {
    v10: [u8; 16],
    v11: Option<[u8; 16]>,
    /// Why there is no "v11" key, for the owner.
    why: String,
}

impl Keys {
    /// macOS: one password, from the Keychain.
    pub fn mac(password: &str) -> Self {
        Self { v10: key_for(password, ROUNDS), v11: None, why: "not a macOS cookie value".into() }
    }

    /// Linux: the keyring's password when it gave one (`Err` says why not), and the fixed one.
    pub fn linux(keyring: Result<&str, String>) -> Self {
        Self {
            v10: key_for(NO_KEYRING, LINUX_ROUNDS),
            v11: keyring.as_ref().ok().map(|p| key_for(p, LINUX_ROUNDS)),
            why: keyring.err().unwrap_or_default(),
        }
    }
}

fn key_for(password: &str, rounds: u32) -> [u8; 16] {
    let mut key = [0u8; 16];
    pbkdf2::pbkdf2_hmac::<Sha1>(password.as_bytes(), SALT, rounds, &mut key);
    key
}

/// Decrypt one cookie value with the key its prefix names.
fn decrypt(keys: &Keys, encrypted: &[u8], host: &str, hashed_host: bool) -> Result<String, String> {
    let (key, body) = match encrypted {
        [b'v', b'1', b'0', body @ ..] => (keys.v10, body),
        [b'v', b'1', b'1', body @ ..] => (
            keys.v11.ok_or_else(|| {
                format!(
                    "the browser keeps its cookie password in the keyring, which did not give it: {}",
                    keys.why
                )
            })?,
            body,
        ),
        _ => return Err("not a cookie value Bosun can read".into()),
    };
    open_value(&key, body, host, hashed_host)
}

fn open_value(key: &[u8; 16], body: &[u8], host: &str, hashed_host: bool) -> Result<String, String> {
    let plain = cbc::Decryptor::<aes::Aes128>::new(&(*key).into(), &IV.into())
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

fn seal_value(key: &[u8; 16], prefix: &[u8], value: &str, host: &str, hashed_host: bool) -> Vec<u8> {
    let mut plain = vec![];
    if hashed_host {
        plain.extend_from_slice(Sha256::digest(host.as_bytes()).as_slice());
    }
    plain.extend_from_slice(value.as_bytes());
    let body =
        cbc::Encryptor::<aes::Aes128>::new(&(*key).into(), &IV.into()).encrypt_padded_vec::<Pkcs7>(&plain);
    [prefix, &body].concat()
}

/// Decrypt one macOS cookie value. `hashed_host` says whether the database prefixes values with
/// the SHA-256 of `host`.
pub fn decrypt_v10(
    password: &str,
    encrypted: &[u8],
    host: &str,
    hashed_host: bool,
) -> Result<String, String> {
    let body = encrypted.strip_prefix(b"v10").ok_or("not a v10 cookie value")?;
    open_value(&key_for(password, ROUNDS), body, host, hashed_host)
}

/// The inverse of [`decrypt_v10`]. Bosun never writes to a browser; this builds test fixtures.
pub fn encrypt_v10(password: &str, value: &str, host: &str, hashed_host: bool) -> Vec<u8> {
    seal_value(&key_for(password, ROUNDS), b"v10", value, host, hashed_host)
}

/// A value as Chromium on Linux seals it, for test fixtures: with the keyring's password ("v11")
/// or, without one, the fixed password ("v10").
pub fn encrypt_linux(keyring: Option<&str>, value: &str, host: &str, hashed_host: bool) -> Vec<u8> {
    let (password, prefix) = match keyring {
        Some(p) => (p, b"v11"),
        None => (NO_KEYRING, b"v10"),
    };
    seal_value(&key_for(password, LINUX_ROUNDS), prefix, value, host, hashed_host)
}

fn host_matches(host_key: &str, domain: &str) -> bool {
    let host = host_key.trim_start_matches('.').to_lowercase();
    let domain = domain.trim_start_matches('.').to_lowercase();
    host == domain || host.ends_with(&format!(".{domain}"))
}

/// Read the cookies of `domain` (and its subdomains) from a Chromium `Cookies` database.
pub fn read_cookies(db: &Path, keys: &Keys, domain: &str) -> Result<Vec<Cookie>, String> {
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
        let value = if encrypted.is_empty() { plain } else { decrypt(keys, &encrypted, &host, hashed)? };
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
    Err(RpcErr::refused("cookie import from a browser works on macOS and Linux only"))
}

impl Daemon {
    /// Linux folders and keys. Tests that name the cookie password use the macOS ones anywhere.
    fn linux_browsers(&self) -> bool {
        cfg!(target_os = "linux") && self.config.safe_storage_password.is_none()
    }

    /// Where a browser keeps its profiles here: on Linux the first of its folders that has any.
    fn browser_dir(&self, b: &Browser) -> PathBuf {
        let root = &self.config.browser_root;
        if !self.linux_browsers() {
            return root.join(b.dir);
        }
        let all = b.linux.iter().map(|d| root.join(d));
        all.clone().find(|d| !profiles_in(d).is_empty()).or_else(|| all.clone().next()).unwrap_or_default()
    }

    /// Browsers found on this machine, with their profiles. Reads folder names only.
    pub fn cookie_browsers(&self) -> Vec<BrowserProfiles> {
        BROWSERS
            .iter()
            .map(|b| BrowserProfiles {
                browser: b.name.to_string(),
                profiles: profiles_in(&self.browser_dir(b)),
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
        let source = cookie_db(&self.browser_dir(b).join(profile))
            .ok_or_else(|| RpcErr::not_found(&format!("{} profile {profile}", b.name)))?;
        let keys = match &self.config.safe_storage_password {
            Some(p) => Keys::mac(p),
            None if self.linux_browsers() => {
                // The keyring's own prompt, if it is locked. A browser that found no keyring
                // when it started sealed its cookies without one, so this may fail and still work.
                let kept = crate::keyring::find_label(b.linux_label).and_then(|found| {
                    let secret = found.ok_or(format!("it has no \"{}\" item", b.linux_label))?;
                    String::from_utf8(secret).map_err(|_| "its cookie password is not text".to_string())
                });
                Keys::linux(kept.as_deref().map_err(Clone::clone))
            }
            None => Keys::mac(&safe_storage_password(b)?),
        };
        // The browser may hold a lock on its database: work on a private copy and remove it after.
        let dir = self.config.home.join("run");
        std::fs::create_dir_all(&dir).map_err(RpcErr::internal)?;
        let copy = dir.join(format!("{}.cookies", crate::db::new_id("import")));
        std::fs::copy(&source, &copy).map_err(RpcErr::internal)?;
        let result = (|| {
            let mut entries = vec![];
            for domain in &domains {
                let cookies = read_cookies(&copy, &keys, domain).map_err(RpcErr::refused)?;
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
    fn linux_values_open_with_the_keyring_password_or_the_fixed_one() {
        let host = ".example.com";
        let with_ring = encrypt_linux(Some("from-the-keyring"), "a=1", host, true);
        let without = encrypt_linux(None, "b=2", host, true);
        assert!(with_ring.starts_with(b"v11") && without.starts_with(b"v10"));
        let keys = Keys::linux(Ok("from-the-keyring"));
        assert_eq!(decrypt(&keys, &with_ring, host, true).unwrap(), "a=1");
        assert_eq!(decrypt(&keys, &without, host, true).unwrap(), "b=2");
        // No keyring: values sealed without one still open, the others say why they do not.
        let keys = Keys::linux(Err("no keyring is running".into()));
        assert_eq!(decrypt(&keys, &without, host, true).unwrap(), "b=2");
        let e = decrypt(&keys, &with_ring, host, true).unwrap_err();
        assert!(e.contains("no keyring is running"), "{e}");
        assert!(decrypt(&Keys::linux(Ok("another")), &with_ring, host, true).is_err());
        // A macOS value is not opened with Linux keys by accident.
        assert!(decrypt(&keys, &encrypt_v10("peanuts", "c=3", host, true), host, true).is_err());
    }

    #[test]
    fn hosts_match_a_site_and_its_subdomains_only() {
        assert!(host_matches(".github.com", "github.com"));
        assert!(host_matches("gist.github.com", "github.com"));
        assert!(!host_matches("notgithub.com", "github.com"));
        assert!(!host_matches("github.com.evil.test", "github.com"));
    }
}
