//! A file fetched from a release: streamed to disk, capped in size, and kept only when its
//! SHA-256 is the one expected. Nothing fetched here is used before that check.

use std::path::Path;
use std::time::Duration;

pub enum FetchErr {
    /// The server did not answer, or not with the file.
    Unreachable,
    TooLarge,
    /// The file is not the one expected.
    Mismatch,
    Io(String),
}

/// Fetch `url` into `dest`. On any error `dest` is removed.
pub async fn fetch_checked(url: &str, dest: &Path, sha256: &str, max: u64) -> Result<(), FetchErr> {
    let got = fetch(url, dest, sha256, max).await;
    if got.is_err() {
        let _ = std::fs::remove_file(dest);
    }
    got
}

async fn fetch(url: &str, dest: &Path, sha256: &str, max: u64) -> Result<(), FetchErr> {
    use sha2::Digest;
    use std::io::Write;
    let client = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(20))
        .timeout(Duration::from_secs(900))
        .build()
        .map_err(|e| FetchErr::Io(e.to_string()))?;
    let mut res = match client.get(url).send().await {
        Ok(r) if r.status().is_success() => r,
        _ => return Err(FetchErr::Unreachable),
    };
    let mut file = std::fs::File::create(dest).map_err(|e| FetchErr::Io(e.to_string()))?;
    let mut hash = sha2::Sha256::new();
    let mut size = 0u64;
    while let Some(chunk) = res.chunk().await.map_err(|_| FetchErr::Unreachable)? {
        size += chunk.len() as u64;
        if size > max {
            return Err(FetchErr::TooLarge);
        }
        hash.update(&chunk);
        file.write_all(&chunk).map_err(|e| FetchErr::Io(e.to_string()))?;
    }
    if !hex::encode(hash.finalize()).eq_ignore_ascii_case(sha256.trim()) {
        return Err(FetchErr::Mismatch);
    }
    Ok(())
}
