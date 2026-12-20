//! Pictures a bot posts in the chat. The app shows `https:`, `data:` and stored shots; a picture
//! on the bot's computer (a file, or a preview server on localhost) is copied into a shot once, so
//! it shows on any host and stays after the server stops.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use bosun_proto::{Block, BotKind};
use sha2::{Digest, Sha256};

use crate::Daemon;
use crate::computers::SHOT_SCHEME;

/// The largest picture the daemon keeps.
pub const MAX_BYTES: usize = 10 * 1024 * 1024;

const NOTHING: &str = "Nothing was posted.";

/// Where a picture comes from.
#[derive(Debug, PartialEq)]
enum Source {
    /// The app can show it as it is.
    Keep,
    /// A loopback URL to fetch.
    Local(reqwest::Url),
    /// A file on this computer.
    File(PathBuf),
}

fn source(url: &str) -> Result<Source, String> {
    let url = url.trim();
    let lower = url.to_ascii_lowercase();
    if url.is_empty() {
        return Err(format!("the image has no url. {NOTHING}"));
    }
    if lower.starts_with("data:image/") || lower.starts_with(SHOT_SCHEME) {
        return Ok(Source::Keep);
    }
    if lower.starts_with("http://") || lower.starts_with("https://") {
        let mut parsed = reqwest::Url::parse(url).map_err(|e| format!("not a valid URL ({e}). {NOTHING}"))?;
        return match loopback(&parsed) {
            // A dev server's "listening on 0.0.0.0" means this computer.
            Some(wildcard) => {
                if wildcard {
                    let _ = parsed.set_host(Some("127.0.0.1"));
                }
                Ok(Source::Local(parsed))
            }
            None if lower.starts_with("https://") => Ok(Source::Keep),
            None => Err(format!("an image URL must be https, or http on localhost. {NOTHING}")),
        };
    }
    if lower.starts_with("file://") {
        let parsed =
            reqwest::Url::parse(url).map_err(|e| format!("not a valid file URL ({e}). {NOTHING}"))?;
        return parsed
            .to_file_path()
            .map(Source::File)
            .map_err(|_| format!("not a local file URL. {NOTHING}"));
    }
    if lower.contains("://") || lower.starts_with("data:") || lower.starts_with("javascript:") {
        return Err(format!("an image URL must be https, http on localhost, or a file path. {NOTHING}"));
    }
    Ok(Source::File(PathBuf::from(url)))
}

/// `Some(is_wildcard)` when the URL names this computer.
fn loopback(url: &reqwest::Url) -> Option<bool> {
    let host = url.host_str()?;
    let host = host.trim_start_matches('[').trim_end_matches(']');
    if host.eq_ignore_ascii_case("localhost") {
        return Some(false);
    }
    let ip = host.parse::<std::net::IpAddr>().ok()?;
    if ip.is_unspecified() { Some(true) } else { ip.is_loopback().then_some(false) }
}

/// The picture formats the app can show from a stored shot. SVG is left out on purpose.
fn is_picture(bytes: &[u8]) -> bool {
    bytes.starts_with(b"\x89PNG\r\n\x1a\n")
        || bytes.starts_with(b"\xff\xd8\xff")
        || bytes.starts_with(b"GIF87a")
        || bytes.starts_with(b"GIF89a")
        || (bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP")
}

fn too_big() -> String {
    format!("the image is over {} MiB. {NOTHING}", MAX_BYTES / 1024 / 1024)
}

/// Read a file the bot named, only from inside its own folder. A missing file and one outside
/// the folder get the same answer, so this tells the bot nothing about the rest of the disk.
fn read_file(root: &Path, path: &Path) -> Result<Vec<u8>, String> {
    let shown = path.display();
    let refused = || format!("no picture at {shown} in your folder. Use a path inside it. {NOTHING}");
    let root = root.canonicalize().map_err(|_| refused())?;
    let full = if path.is_absolute() { path.to_path_buf() } else { root.join(path) };
    let full = full.canonicalize().map_err(|_| refused())?;
    if !full.starts_with(&root) {
        return Err(refused());
    }
    // Read through one handle with a cap, so a file that grows after the check is still bounded.
    let file = std::fs::File::open(&full).map_err(|_| refused())?;
    if !file.metadata().is_ok_and(|m| m.is_file()) {
        return Err(refused());
    }
    let mut bytes = Vec::new();
    file.take(MAX_BYTES as u64 + 1).read_to_end(&mut bytes).map_err(|_| refused())?;
    if bytes.len() > MAX_BYTES {
        return Err(too_big());
    }
    Ok(bytes)
}

async fn fetch(url: reqwest::Url) -> Result<Vec<u8>, String> {
    // One answer for every failure: the bot learns nothing about which local ports answer.
    let failed = || format!("could not load a picture from {url}. {NOTHING}");
    // No redirects: the address was checked, a redirect's target was not. Loopback only, so a
    // dev server's own certificate is accepted.
    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(10))
        .no_proxy()
        .tls_danger_accept_invalid_certs(true)
        .build()
        .map_err(|_| failed())?;
    let mut res = client.get(url.clone()).send().await.map_err(|_| failed())?;
    if !res.status().is_success() {
        return Err(failed());
    }
    if res.content_length().is_some_and(|n| n > MAX_BYTES as u64) {
        return Err(too_big());
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = res.chunk().await.map_err(|_| failed())? {
        if bytes.len() + chunk.len() > MAX_BYTES {
            return Err(too_big());
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

/// Whether a picture's URL names this computer: what `settle_image` copies into a shot.
fn is_local(url: &str) -> bool {
    matches!(source(url), Ok(Source::Local(_) | Source::File(_)))
}

impl Daemon {
    /// Keep picture bytes as a shot. Returns the shot's id. The id comes from the bytes, so the
    /// same picture posted again is kept once.
    pub fn keep_shot(&self, bytes: &[u8]) -> Result<String, String> {
        let id = format!("shot_{}", &hex::encode(Sha256::digest(bytes))[..32]);
        let dir = self.config.home.join("shots");
        let path = dir.join(format!("{id}.png"));
        if !path.exists() {
            std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            std::fs::write(path, bytes).map_err(|e| e.to_string())?;
        }
        Ok(id)
    }

    /// A file the owner attached, as a stored shot's URL when it is a picture (by its first
    /// bytes, not its name) and not too big. `None` leaves it a file chip.
    pub fn attached_picture(&self, path: &str) -> Option<String> {
        let meta = std::fs::metadata(path).ok()?;
        if !meta.is_file() || meta.len() as usize > MAX_BYTES {
            return None;
        }
        let bytes = std::fs::read(path).ok()?;
        let picture = bytes.starts_with(b"\x89PNG")
            || bytes.starts_with(b"\xFF\xD8\xFF")
            || bytes.starts_with(b"GIF8")
            || (bytes.len() > 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP");
        if !picture {
            return None;
        }
        self.keep_shot(&bytes).ok().map(|id| format!("{SHOT_SCHEME}{id}"))
    }

    /// An image block as the app can show it: a picture on this computer becomes a stored shot.
    /// Other blocks pass through.
    pub async fn settle_image(&self, bot_id: &str, block: Block) -> Result<Block, String> {
        let Block::Image { url, alt } = block else { return Ok(block) };
        let src = source(&url)?;
        let bot = self.db.bot(bot_id).map_err(|e| e.message)?;
        if src == Source::Keep {
            // The app fetches an https picture by itself, address and all: from behind a wall
            // that would be a way to send anything out. A walled agent's pictures are files.
            if url.trim().to_ascii_lowercase().starts_with("https://")
                && self.isolation_of(&bot) != crate::isolation::HOST
            {
                return Err(format!(
                    "from inside your sandbox a picture is a file in your folder or a \
                     browser_screenshot, not a web address. {NOTHING}"
                ));
            }
            return Ok(Block::Image { url, alt });
        }
        // An automation's files and servers are in its computer, not on this one.
        if bot.kind == BotKind::Automation {
            return Err(format!(
                "your files and servers are in your computer, which the chat cannot read. \
                 Post a picture with browser_screenshot, or use an https URL. {NOTHING}"
            ));
        }
        let bytes = match src {
            Source::Keep => unreachable!(),
            Source::Local(u) => fetch(u).await?,
            Source::File(p) => read_file(&self.bot_cwd(&bot), &p)?,
        };
        if !is_picture(&bytes) {
            return Err(format!("that is not a PNG, JPEG, GIF or WebP image. {NOTHING}"));
        }
        let id = self.keep_shot(&bytes)?;
        Ok(Block::Image { url: format!("{SHOT_SCHEME}{id}"), alt })
    }

    /// Pictures in messages saved before `settle_image` existed still name the bot's computer
    /// (`http://127.0.0.1:...`, a file), which the app cannot show. Copy each into a shot with the
    /// same rules; one whose source is gone gets an empty URL, which the apps show as "picture
    /// no longer available". Runs once at start; a repaired chat is told to re-read.
    pub async fn repair_pictures(self: Arc<Self>) {
        let msgs = match self.db.messages_with_images() {
            Ok(m) => m,
            Err(e) => return tracing::warn!("picture repair: {}", e.message),
        };
        let mut fixed = 0;
        for m in msgs {
            let Some(bot_id) = m.bot_id.as_deref() else { continue };
            let mut changes = Vec::new();
            for (i, b) in m.blocks.iter().enumerate() {
                let Block::Image { url, .. } = b else { continue };
                if !is_local(url) {
                    continue;
                }
                let new = match self.settle_image(bot_id, b.clone()).await {
                    Ok(Block::Image { url, .. }) => url,
                    _ => String::new(),
                };
                changes.push((i, url.clone(), new));
            }
            if changes.is_empty() {
                continue;
            }
            // Re-read, so only the pictures change even if the message moved on meanwhile.
            let Ok(mut now) = self.db.message(&m.id) else { continue };
            for (i, old, new) in changes {
                if let Some(Block::Image { url, .. }) = now.blocks.get_mut(i)
                    && *url == old
                {
                    *url = new;
                    fixed += 1;
                }
            }
            if self.db.save_message(&now).is_ok() {
                self.hub.changed(format!("chat:{}", now.chat_id));
            }
        }
        if fixed > 0 {
            tracing::info!("picture repair: {fixed} old pictures settled");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn local(url: &str) -> String {
        match source(url) {
            Ok(Source::Local(u)) => u.to_string(),
            other => panic!("{url}: {other:?}"),
        }
    }

    #[test]
    fn sources() {
        assert_eq!(source("https://x.dev/a.png"), Ok(Source::Keep));
        assert_eq!(source("data:image/png;base64,AA"), Ok(Source::Keep));
        assert_eq!(source("bosun-shot:shot_1"), Ok(Source::Keep));
        assert_eq!(local("http://127.0.0.1:8080/s.png"), "http://127.0.0.1:8080/s.png");
        assert_eq!(local("http://localhost/s.png"), "http://localhost/s.png");
        assert_eq!(local("http://[::1]:9/s.png"), "http://[::1]:9/s.png");
        assert_eq!(local("http://127.9.9.9/s.png"), "http://127.9.9.9/s.png");
        assert_eq!(local("https://localhost:5173/s.png"), "https://localhost:5173/s.png");
        assert_eq!(local("http://0.0.0.0:3000/s.png"), "http://127.0.0.1:3000/s.png");
        assert_eq!(source("shots/a.png"), Ok(Source::File("shots/a.png".into())));
        assert_eq!(source("/tmp/a.png"), Ok(Source::File("/tmp/a.png".into())));
        assert_eq!(source("file:///tmp/a.png"), Ok(Source::File("/tmp/a.png".into())));
        for bad in [
            "http://example.com/a.png",
            "http://192.168.1.2/a.png",
            "http://localhost.evil.com/a.png",
            "http://127.0.0.1@evil.com/a.png",
            "http://[::ffff:127.0.0.1]/a.png",
            "ftp://localhost/a.png",
            "file://evil.com/a.png",
            "data:text/html,hi",
            "javascript:alert(1)",
            "",
        ] {
            let e = source(bad).expect_err(bad);
            assert!(e.ends_with(NOTHING), "{e}");
        }
    }

    #[test]
    fn pictures() {
        assert!(is_picture(b"\x89PNG\r\n\x1a\nrest"));
        assert!(is_picture(b"\xff\xd8\xff\xe0"));
        assert!(is_picture(b"GIF89a.."));
        assert!(is_picture(b"RIFF\0\0\0\0WEBPVP8 "));
        assert!(!is_picture(b"<svg xmlns='http://www.w3.org/2000/svg'/>"));
        assert!(!is_picture(b"<html>"));
    }

    #[test]
    fn files_stay_in_the_folder() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("work");
        std::fs::create_dir_all(root.join("sub")).unwrap();
        std::fs::write(root.join("sub/a.png"), b"\x89PNG\r\n\x1a\n").unwrap();
        std::fs::write(tmp.path().join("secret.png"), b"\x89PNG\r\n\x1a\n").unwrap();
        std::fs::write(root.join("big.png"), vec![0u8; MAX_BYTES + 1]).unwrap();
        assert!(read_file(&root, Path::new("sub/a.png")).is_ok());
        assert!(read_file(&root, &root.join("sub/a.png")).is_ok());
        // Outside, missing and not a file all read the same.
        let outside = read_file(&root, Path::new("../secret.png")).unwrap_err();
        assert!(outside.starts_with("no picture at ../secret.png in your folder"), "{outside}");
        assert!(read_file(&root, &tmp.path().join("secret.png")).unwrap_err().starts_with("no picture at"));
        assert!(read_file(&root, Path::new("sub")).unwrap_err().starts_with("no picture at"));
        assert!(read_file(&root, Path::new("nope.png")).unwrap_err().starts_with("no picture at"));
        assert!(read_file(&root, Path::new("big.png")).unwrap_err().contains("over 10 MiB"));
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(tmp.path().join("secret.png"), root.join("link.png")).unwrap();
            assert!(read_file(&root, Path::new("link.png")).unwrap_err().starts_with("no picture at"));
        }
    }
}
