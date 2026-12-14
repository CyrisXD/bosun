//! A bot's own picture, in place of its drawn face. The app crops it and sends it as a data URL;
//! the daemon keeps the bytes in `<home>/avatars/<bot id>` and the bot carries a hash of them, so a
//! client fetches a picture once per change (`bot.avatar`).

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use bosun_proto::Bot;
use sha2::{Digest, Sha256};

use crate::Daemon;
use crate::error::{RpcErr, RpcResult};

/// Bigger than any cropped picture the app sends (512 px), small enough to keep in memory.
const MAX_BYTES: usize = 2 << 20;

/// The picture's type, from its first bytes: only PNG, JPEG and WebP are taken.
fn mime(b: &[u8]) -> Option<&'static str> {
    if b.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if b.starts_with(b"\xff\xd8\xff") {
        Some("image/jpeg")
    } else if b.len() > 12 && &b[..4] == b"RIFF" && &b[8..12] == b"WEBP" {
        Some("image/webp")
    } else {
        None
    }
}

impl Daemon {
    fn avatar_path(&self, bot_id: &str) -> std::path::PathBuf {
        self.config.home.join("avatars").join(bot_id)
    }

    /// Sets a bot's picture from a data URL, or takes it away (`None` or an empty string).
    pub fn set_avatar(&self, bot_id: &str, data_url: Option<&str>) -> RpcResult<Bot> {
        let bot = self.db.bot(bot_id)?;
        let path = self.avatar_path(&bot.id);
        match data_url.filter(|d| !d.is_empty()) {
            None => {
                let _ = std::fs::remove_file(&path);
                self.db.set_avatar(&bot.id, None)?;
            }
            Some(d) => {
                let b64 = d
                    .split_once(";base64,")
                    .map(|(_, b)| b)
                    .ok_or_else(|| RpcErr::invalid("send the picture as a data URL"))?;
                let bytes = STANDARD
                    .decode(b64.trim())
                    .map_err(|_| RpcErr::invalid("the picture is not valid base64"))?;
                if bytes.len() > MAX_BYTES {
                    return Err(RpcErr::invalid("the picture is over 2 MB"));
                }
                if mime(&bytes).is_none() {
                    return Err(RpcErr::invalid("the picture must be PNG, JPEG or WebP"));
                }
                let hash =
                    Sha256::digest(&bytes).iter().take(8).map(|b| format!("{b:02x}")).collect::<String>();
                std::fs::create_dir_all(path.parent().expect("avatars folder")).map_err(RpcErr::internal)?;
                let tmp = path.with_extension("tmp");
                std::fs::write(&tmp, &bytes)
                    .and_then(|_| std::fs::rename(&tmp, &path))
                    .map_err(RpcErr::internal)?;
                self.db.set_avatar(&bot.id, Some(&hash))?;
            }
        }
        self.hub.changed("bots");
        self.get_bot(&bot.id)
    }

    /// A bot's picture as a data URL, or `None` when it has none.
    pub fn avatar(&self, bot_id: &str) -> RpcResult<Option<String>> {
        let bot = self.db.bot(bot_id)?;
        if bot.avatar.is_none() {
            return Ok(None);
        }
        let Ok(bytes) = std::fs::read(self.avatar_path(&bot.id)) else { return Ok(None) };
        Ok(mime(&bytes).map(|m| format!("data:{m};base64,{}", STANDARD.encode(&bytes))))
    }

    pub(crate) fn drop_avatar(&self, bot_id: &str) {
        let _ = std::fs::remove_file(self.avatar_path(bot_id));
    }
}

#[cfg(test)]
mod tests {
    use super::mime;

    #[test]
    fn only_pictures_are_taken() {
        assert_eq!(mime(b"\x89PNG\r\n\x1a\n...."), Some("image/png"));
        assert_eq!(mime(b"\xff\xd8\xff\xe0"), Some("image/jpeg"));
        assert_eq!(mime(b"RIFF\0\0\0\0WEBPVP8 "), Some("image/webp"));
        assert_eq!(mime(b"<svg onload=x>"), None);
    }
}
