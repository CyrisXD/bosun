//! Pictures a bot posts in the chat. The app shows `https:`, `data:` and stored shots; a picture
//! on the bot's computer (a file, or a preview server on localhost) is copied into a shot once, so
//! it shows on any host and stays after the server stops.

use std::path::{Path, PathBuf};
use std::time::Duration;

use bosun_proto::Block;

use crate::Daemon;
use crate::computers::SHOT_SCHEME;
use crate::db::new_id;

/// The largest picture the daemon keeps.
pub const MAX_BYTES: usize = 10 * 1024 * 1024;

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
    let lower = url.trim().to_ascii_lowercase();
    if lower.starts_with("https://") || lower.starts_with("data:image/") || lower.starts_with(SHOT_SCHEME) {
        return Ok(Source::Keep);
    }
    if lower.starts_with("http://") {
        let parsed = reqwest::Url::parse(url.trim()).map_err(|e| format!("not a valid URL: {e}"))?;
        return if is_loopback(&parsed) {
            Ok(Source::Local(parsed))
        } else {
            Err("an image URL must be https, or http on localhost. Nothing was posted.".into())
        };
    }
    if lower.starts_with("file://") {
        let parsed = reqwest::Url::parse(url.trim()).map_err(|e| format!("not a valid file URL: {e}"))?;
        return parsed.to_file_path().map(Source::File).map_err(|_| "not a local file URL".into());
    }
    if lower.contains("://") || lower.starts_with("data:") || lower.starts_with("javascript:") {
        return Err(
            "an image URL must be https, http on localhost, or a file path. Nothing was posted.".into()
        );
    }
    if url.trim().is_empty() {
        return Err("the image has no url".into());
    }
    Ok(Source::File(PathBuf::from(url.trim())))
}

fn is_loopback(url: &reqwest::Url) -> bool {
    let Some(host) = url.host_str() else { return false };
    let host = host.trim_start_matches('[').trim_end_matches(']');
    host.eq_ignore_ascii_case("localhost")
        || host.parse::<std::net::IpAddr>().is_ok_and(|ip| ip.is_loopback())
}

/// The picture formats the app can show from a stored shot. SVG is left out on purpose.
fn is_picture(bytes: &[u8]) -> bool {
    bytes.starts_with(b"\x89PNG\r\n\x1a\n")
        || bytes.starts_with(b"\xff\xd8\xff")
        || bytes.starts_with(b"GIF87a")
        || bytes.starts_with(b"GIF89a")
        || (bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP")
}

/// Read a file the bot named, only from inside its own folder.
fn read_file(root: &Path, path: &Path) -> Result<Vec<u8>, String> {
    let root = root.canonicalize().map_err(|e| format!("the bot's folder is missing: {e}"))?;
    let full = if path.is_absolute() { path.to_path_buf() } else { root.join(path) };
    let full =
        full.canonicalize().map_err(|_| format!("no file at {}. Nothing was posted.", full.display()))?;
    if !full.starts_with(&root) {
        return Err(format!(
            "{} is outside your folder ({}). Copy it there first. Nothing was posted.",
            full.display(),
            root.display()
        ));
    }
    let meta = std::fs::metadata(&full).map_err(|e| e.to_string())?;
    if !meta.is_file() {
        return Err(format!("{} is not a file. Nothing was posted.", full.display()));
    }
    if meta.len() > MAX_BYTES as u64 {
        return Err(format!("the image is over {} MiB. Nothing was posted.", MAX_BYTES / 1024 / 1024));
    }
    std::fs::read(&full).map_err(|e| e.to_string())
}

async fn fetch(url: reqwest::Url) -> Result<Vec<u8>, String> {
    // No redirects: the address was checked, a redirect's target was not.
    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(10))
        .no_proxy()
        .build()
        .map_err(|e| e.to_string())?;
    let mut res = client.get(url.clone()).send().await.map_err(|e| format!("could not fetch {url}: {e}"))?;
    if !res.status().is_success() {
        return Err(format!("{url} answered {}. Nothing was posted.", res.status()));
    }
    let too_big = || format!("the image is over {} MiB. Nothing was posted.", MAX_BYTES / 1024 / 1024);
    if res.content_length().is_some_and(|n| n > MAX_BYTES as u64) {
        return Err(too_big());
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = res.chunk().await.map_err(|e| format!("could not fetch {url}: {e}"))? {
        if bytes.len() + chunk.len() > MAX_BYTES {
            return Err(too_big());
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

impl Daemon {
    /// Keep picture bytes as a shot. Returns the shot's id.
    pub fn keep_shot(&self, bytes: &[u8]) -> Result<String, String> {
        let id = new_id("shot");
        let dir = self.config.home.join("shots");
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        std::fs::write(dir.join(format!("{id}.png")), bytes).map_err(|e| e.to_string())?;
        Ok(id)
    }

    /// An image block as the app can show it: a picture on this computer becomes a stored shot.
    /// Other blocks pass through.
    pub async fn settle_image(&self, bot_id: &str, block: Block) -> Result<Block, String> {
        let Block::Image { url, alt } = block else { return Ok(block) };
        let bytes = match source(&url)? {
            Source::Keep => return Ok(Block::Image { url, alt }),
            Source::Local(u) => fetch(u).await?,
            Source::File(p) => {
                let bot = self.db.bot(bot_id).map_err(|e| e.to_string())?;
                read_file(&self.bot_cwd(&bot), &p)?
            }
        };
        if !is_picture(&bytes) {
            return Err("that is not a PNG, JPEG, GIF or WebP image. Nothing was posted.".into());
        }
        let id = self.keep_shot(&bytes)?;
        Ok(Block::Image { url: format!("{SHOT_SCHEME}{id}"), alt })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sources() {
        assert_eq!(source("https://x.dev/a.png"), Ok(Source::Keep));
        assert_eq!(source("data:image/png;base64,AA"), Ok(Source::Keep));
        assert_eq!(source("bosun-shot:shot_1"), Ok(Source::Keep));
        assert!(matches!(source("http://127.0.0.1:8080/s.png"), Ok(Source::Local(_))));
        assert!(matches!(source("http://localhost/s.png"), Ok(Source::Local(_))));
        assert!(matches!(source("http://[::1]:9/s.png"), Ok(Source::Local(_))));
        assert!(matches!(source("http://127.9.9.9/s.png"), Ok(Source::Local(_))));
        assert_eq!(source("shots/a.png"), Ok(Source::File("shots/a.png".into())));
        assert_eq!(source("/tmp/a.png"), Ok(Source::File("/tmp/a.png".into())));
        assert_eq!(source("file:///tmp/a.png"), Ok(Source::File("/tmp/a.png".into())));
        for bad in [
            "http://example.com/a.png",
            "http://192.168.1.2/a.png",
            "http://localhost.evil.com/a.png",
            "http://127.0.0.1@evil.com/a.png",
            "ftp://localhost/a.png",
            "data:text/html,hi",
            "javascript:alert(1)",
            "",
        ] {
            assert!(source(bad).is_err(), "{bad} should be refused");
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
        assert!(read_file(&root, Path::new("sub/a.png")).is_ok());
        assert!(read_file(&root, &root.join("sub/a.png")).is_ok());
        assert!(read_file(&root, Path::new("../secret.png")).unwrap_err().contains("outside"));
        assert!(read_file(&root, &tmp.path().join("secret.png")).unwrap_err().contains("outside"));
        assert!(read_file(&root, Path::new("sub")).unwrap_err().contains("not a file"));
        assert!(read_file(&root, Path::new("nope.png")).unwrap_err().contains("no file"));
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(tmp.path().join("secret.png"), root.join("link.png")).unwrap();
            assert!(read_file(&root, Path::new("link.png")).unwrap_err().contains("outside"));
        }
    }
}
