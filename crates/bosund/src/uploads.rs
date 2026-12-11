//! Files a client sends to the host so a bot can read them: a photo from a phone, for one. They
//! are kept under `<home>/uploads` and attached to a message by path, like a file picked on the
//! host itself.
use std::path::Path;

use base64::Engine;
use bosun_proto::Uploaded;

use crate::Daemon;
use crate::db::new_id;
use crate::error::{RpcErr, RpcResult};

/// The largest file a client may send, decoded.
pub const MAX_UPLOAD: usize = 8 * 1024 * 1024;

/// A file name that is safe to create: no folders, no leading dots, nothing odd.
pub fn safe_name(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or("");
    let clean: String = base
        .chars()
        .map(|c| if c.is_alphanumeric() || matches!(c, '.' | '-' | '_' | ' ') { c } else { '_' })
        .collect();
    let clean = clean.trim().trim_start_matches('.').to_string();
    if clean.is_empty() { "file".into() } else { clean.chars().take(120).collect() }
}

impl Daemon {
    /// Keep a file a client sent (`data` is base64). Returns where it is on this host.
    pub fn save_upload(&self, name: &str, data: &str) -> RpcResult<Uploaded> {
        if data.len() > MAX_UPLOAD / 3 * 4 + 4 {
            return Err(RpcErr::invalid("that file is too large: 8 MB at most"));
        }
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(data.trim())
            .map_err(|_| RpcErr::invalid("the file must be sent as base64"))?;
        if bytes.is_empty() {
            return Err(RpcErr::invalid("that file is empty"));
        }
        let name = safe_name(name);
        let dir = self.config.home.join("uploads").join(new_id("up"));
        let path = dir.join(&name);
        let write = || -> std::io::Result<()> {
            std::fs::create_dir_all(&dir)?;
            std::fs::write(&path, &bytes)
        };
        write().map_err(|e| RpcErr::internal(format!("could not keep the file: {e}")))?;
        Ok(Uploaded { name, path: Path::new(&path).to_string_lossy().into_owned() })
    }
}

#[cfg(test)]
mod tests {
    use super::safe_name;

    #[test]
    fn names_lose_their_folders_and_odd_characters() {
        assert_eq!(safe_name("../../etc/passwd"), "passwd");
        assert_eq!(safe_name("C:\\Users\\me\\photo 1.jpg"), "photo 1.jpg");
        assert_eq!(safe_name(".env"), "env");
        assert_eq!(safe_name("a;b|c.png"), "a_b_c.png");
        assert_eq!(safe_name("  "), "file");
    }
}
