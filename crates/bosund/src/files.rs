//! A project's files for the app's Files mode: list a folder, read a file, write one back and
//! find files by name.
//!
//! Every path is relative to the project's folder (or one worker's worktree). Each call checks it
//! twice: the words of the path (no `..`, no absolute path, nothing inside `.git`), then the real
//! place it resolves to, symlinks followed, which must still be inside the folder. A folder that
//! is a git repo lists what git tracks plus new files it does not ignore, so `.gitignore` holds.

use std::path::{Component, Path, PathBuf};

use bosun_proto::{FileEntry, FileText};
use serde::Deserialize;
use sha2::{Digest, Sha256};

use crate::Daemon;
use crate::error::{RpcErr, RpcResult};
use crate::git::{GitScope, git_raw};

/// The largest file opened for editing.
pub const MAX_EDIT: u64 = 2 * 1024 * 1024;
/// Entries `file.tree` gives for one folder at most.
const MAX_ENTRIES: usize = 5_000;
/// Folders never listed when the folder is not a git repo.
const SKIP: &[&str] = &[".git", "node_modules", "target", ".DS_Store"];

/// Which folder a `file.*` call is about: a project's (by its id or its bot's), or a worker's
/// worktree of that project.
#[derive(Deserialize, Clone, Default)]
pub struct FileScope {
    #[serde(default)]
    pub project_id: Option<String>,
    #[serde(default)]
    pub bot_id: Option<String>,
    #[serde(default)]
    pub worker_id: Option<String>,
}

#[derive(Deserialize)]
pub struct TreeP {
    #[serde(flatten)]
    pub scope: FileScope,
    #[serde(default)]
    pub path: String,
}

#[derive(Deserialize)]
pub struct ReadP {
    #[serde(flatten)]
    pub scope: FileScope,
    pub path: String,
}

#[derive(Deserialize)]
pub struct WriteP {
    #[serde(flatten)]
    pub scope: FileScope,
    pub path: String,
    pub text: String,
    /// The version the edit started from. When the file on disk is another, nothing is written.
    #[serde(default)]
    pub base_hash: Option<String>,
}

#[derive(Deserialize)]
pub struct FindP {
    #[serde(flatten)]
    pub scope: FileScope,
    pub query: String,
    #[serde(default)]
    pub limit: Option<usize>,
}

/// `.git` in any case.
fn is_git(part: &std::ffi::OsStr) -> bool {
    part.to_str().is_some_and(|p| p.eq_ignore_ascii_case(".git"))
}

/// The words of a path inside the folder: relative, plain parts only, never `.git`. Empty means
/// the folder itself (allowed only where `root_ok`).
fn plain(path: &str, root_ok: bool) -> RpcResult<PathBuf> {
    if path.starts_with('/') || path.starts_with('~') {
        return Err(RpcErr::invalid(format!("not a path inside the project: {path}")));
    }
    let path = path.trim_end_matches('/');
    if path.is_empty() {
        return if root_ok { Ok(PathBuf::new()) } else { Err(RpcErr::invalid("give a file of the project")) };
    }
    if path.chars().any(char::is_control) || path.contains('\\') {
        return Err(RpcErr::invalid(format!("not a path inside the project: {path}")));
    }
    let p = Path::new(path);
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            // Any case: on a case-insensitive disk `.GIT` is `.git`.
            Component::Normal(part) if !is_git(part) => out.push(part),
            Component::Normal(_) => return Err(RpcErr::refused("files inside .git are not opened here")),
            _ => return Err(RpcErr::invalid(format!("not a path inside the project: {path}"))),
        }
    }
    Ok(out)
}

/// The real place of `rel` inside `root` (both canonical), refusing anything that leads out.
fn inside(root: &Path, rel: &Path) -> RpcResult<PathBuf> {
    let full = root.join(rel);
    let real = full.canonicalize().map_err(|_| RpcErr::not_found(&format!("{}", rel.display())))?;
    check_real(root, &real)?;
    Ok(real)
}

fn check_real(root: &Path, real: &Path) -> RpcResult<()> {
    let rel = real.strip_prefix(root).map_err(|_| RpcErr::refused("that path leads outside the project"))?;
    if rel.components().any(|c| is_git(c.as_os_str())) {
        return Err(RpcErr::refused("files inside .git are not opened here"));
    }
    Ok(())
}

fn slash(p: &Path) -> String {
    p.components().map(|c| c.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/")
}

fn hash(bytes: &[u8]) -> String {
    hex::encode(&Sha256::digest(bytes)[..10])
}

fn mtime(meta: &std::fs::Metadata) -> i64 {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// A file's bytes as text for the editor, or why they are not.
fn text_of(path: &str, bytes: &[u8], meta: &std::fs::Metadata) -> FileText {
    let size = meta.len();
    let mut f = FileText {
        path: path.to_string(),
        text: String::new(),
        binary: false,
        too_large: size > MAX_EDIT,
        size,
        mtime: mtime(meta),
        hash: hash(bytes),
    };
    if f.too_large {
        return f;
    }
    let head = &bytes[..bytes.len().min(8_000)];
    match std::str::from_utf8(bytes) {
        Ok(text) if !head.contains(&0) => f.text = text.to_string(),
        _ => f.binary = true,
    }
    f
}

/// How well `name` (a path) matches what was typed: letters in order, extra points for a match
/// in the file's own name, at the start of a word, and for letters next to each other. `None`
/// when they are not all there.
pub fn fuzzy(query: &str, path: &str) -> Option<i64> {
    let q: Vec<char> = query.to_lowercase().chars().filter(|c| !c.is_whitespace()).collect();
    if q.is_empty() {
        return Some(0);
    }
    let lower: Vec<char> = path.to_lowercase().chars().collect();
    let name_at = path.rfind('/').map(|i| path[..=i].chars().count()).unwrap_or(0);
    let mut score = 0i64;
    let mut qi = 0;
    let mut last: Option<usize> = None;
    for (i, &c) in lower.iter().enumerate() {
        if qi < q.len() && c == q[qi] {
            score += 1;
            if i >= name_at {
                score += 2;
            }
            if i == 0 || matches!(lower[i - 1], '/' | '.' | '-' | '_' | ' ') {
                score += 3;
            }
            if last == Some(i.wrapping_sub(1)) {
                score += 4;
            }
            last = Some(i);
            qi += 1;
        }
    }
    if qi < q.len() {
        return None;
    }
    // Shorter paths first among equals.
    Some(score * 100 - lower.len() as i64)
}

impl Daemon {
    /// The canonical folder a call is about.
    fn files_root(&self, scope: &FileScope) -> RpcResult<PathBuf> {
        let project_id = match (scope.project_id.as_deref().filter(|s| !s.is_empty()), &scope.bot_id) {
            (Some(id), _) => id.to_string(),
            (None, Some(bot)) => self
                .db
                .bot(bot)?
                .project_id
                .ok_or_else(|| RpcErr::refused("only a project's agent has files here"))?,
            (None, None) => return Err(RpcErr::invalid("give project_id or bot_id")),
        };
        let dir = self.git_dir(&GitScope { project_id, worker_id: scope.worker_id.clone() })?;
        dir.canonicalize().map_err(|e| RpcErr::refused(format!("cannot open {}: {e}", dir.display())))
    }

    /// Every file git would show (tracked, and new ones it does not ignore) under `rel`, or
    /// `None` when the folder is not a repo.
    async fn listed(root: &Path, rel: &Path) -> Option<Vec<String>> {
        let spec = if rel.as_os_str().is_empty() { ".".to_string() } else { format!("{}/", slash(rel)) };
        let out =
            git_raw(root, &["ls-files", "-z", "--cached", "--others", "--exclude-standard", "--", &spec])
                .await
                .ok()?;
        Some(out.split('\0').filter(|s| !s.is_empty()).map(str::to_string).collect())
    }

    pub async fn file_tree(&self, p: TreeP) -> RpcResult<Vec<FileEntry>> {
        let root = self.files_root(&p.scope)?;
        let rel = plain(&p.path, true)?;
        let dir = if rel.as_os_str().is_empty() { root.clone() } else { inside(&root, &rel)? };
        if !dir.is_dir() {
            return Err(RpcErr::invalid(format!("{} is not a folder", p.path)));
        }
        let base = slash(&rel);
        let prefix = if base.is_empty() { String::new() } else { format!("{base}/") };
        let mut seen = std::collections::BTreeMap::<String, bool>::new();
        if let Some(files) = Self::listed(&root, &rel).await {
            for f in files {
                let Some(rest) = f.strip_prefix(&prefix) else { continue };
                match rest.split_once('/') {
                    Some((folder, _)) => {
                        seen.insert(folder.to_string(), true);
                    }
                    // A tracked file deleted from the folder is not there to open.
                    None if root.join(&f).symlink_metadata().is_ok() => {
                        seen.entry(rest.to_string()).or_insert(false);
                    }
                    None => {}
                }
            }
        } else {
            let read = std::fs::read_dir(&dir).map_err(|e| RpcErr::refused(e.to_string()))?;
            for e in read.flatten() {
                let name = e.file_name().to_string_lossy().to_string();
                if SKIP.contains(&name.as_str()) {
                    continue;
                }
                seen.insert(name, e.file_type().is_ok_and(|t| t.is_dir()));
            }
        }
        let mut entries: Vec<FileEntry> = seen
            .into_iter()
            .map(|(name, is_dir)| FileEntry { path: format!("{prefix}{name}"), name, dir: is_dir })
            .collect();
        // Folders first, then files, each by name as a person reads it.
        entries.sort_by(|a, b| {
            b.dir.cmp(&a.dir).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        });
        entries.truncate(MAX_ENTRIES);
        Ok(entries)
    }

    pub async fn file_read(&self, p: ReadP) -> RpcResult<FileText> {
        let root = self.files_root(&p.scope)?;
        let rel = plain(&p.path, false)?;
        let real = inside(&root, &rel)?;
        let meta = std::fs::metadata(&real).map_err(|e| RpcErr::refused(e.to_string()))?;
        if !meta.is_file() {
            return Err(RpcErr::invalid(format!("{} is not a file", p.path)));
        }
        if meta.len() > MAX_EDIT {
            return Ok(text_of(&slash(&rel), &[], &meta));
        }
        let bytes = std::fs::read(&real).map_err(|e| RpcErr::refused(e.to_string()))?;
        Ok(text_of(&slash(&rel), &bytes, &meta))
    }

    /// Write a file of the project. The folder it goes in must already be there; a symlink is
    /// never written through.
    pub async fn file_write(&self, p: WriteP) -> RpcResult<FileText> {
        let root = self.files_root(&p.scope)?;
        let rel = plain(&p.path, false)?;
        if p.text.len() as u64 > MAX_EDIT {
            return Err(RpcErr::invalid("that is too large to save from here"));
        }
        let full = root.join(&rel);
        let parent = full.parent().ok_or_else(|| RpcErr::invalid("give a file of the project"))?;
        let parent = parent.canonicalize().map_err(|_| RpcErr::refused("its folder is not there"))?;
        check_real(&root, &parent)?;
        let target =
            parent.join(full.file_name().ok_or_else(|| RpcErr::invalid("give a file of the project"))?);
        if let Ok(meta) = target.symlink_metadata() {
            if meta.file_type().is_symlink() {
                return Err(RpcErr::refused("that file is a link; edit what it points to instead"));
            }
            if !meta.is_file() {
                return Err(RpcErr::invalid(format!("{} is not a file", p.path)));
            }
            if let Some(base) = p.base_hash.as_deref().filter(|b| !b.is_empty()) {
                let now = std::fs::read(&target).map(|b| hash(&b)).unwrap_or_default();
                if now != base {
                    return Err(RpcErr::refused("the file changed on disk since it was opened"));
                }
            }
        }
        // Never through a link, and never outside the project: an agent working in the folder
        // may swap the file or its folder for a link while the owner saves.
        crate::safefs::write_in_place(&root, &target, p.text.as_bytes())
            .map_err(|e| RpcErr::refused(e.to_string()))?;
        let meta = std::fs::metadata(&target).map_err(|e| RpcErr::refused(e.to_string()))?;
        if let Some(id) = self.files_project(&p.scope) {
            self.hub.changed(format!("files:{id}"));
        }
        Ok(text_of(&slash(&rel), p.text.as_bytes(), &meta))
    }

    fn files_project(&self, scope: &FileScope) -> Option<String> {
        scope
            .project_id
            .clone()
            .filter(|s| !s.is_empty())
            .or_else(|| scope.bot_id.as_ref().and_then(|b| self.db.bot(b).ok()?.project_id))
    }

    /// Files whose path matches what was typed, best first.
    pub async fn file_find(&self, p: FindP) -> RpcResult<Vec<String>> {
        let root = self.files_root(&p.scope)?;
        let all = match Self::listed(&root, Path::new("")).await {
            Some(list) => list,
            None => walk(&root),
        };
        let mut hits: Vec<(i64, String)> =
            all.into_iter().filter_map(|f| fuzzy(&p.query, &f).map(|s| (s, f))).collect();
        hits.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
        Ok(hits.into_iter().take(p.limit.unwrap_or(50).min(500)).map(|(_, f)| f).collect())
    }
}

/// Every file under a folder that is not a repo, skipping the usual heavy folders.
fn walk(root: &Path) -> Vec<String> {
    let mut out = Vec::new();
    let mut stack = vec![PathBuf::new()];
    while let Some(rel) = stack.pop() {
        let Ok(read) = std::fs::read_dir(root.join(&rel)) else { continue };
        for e in read.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if SKIP.contains(&name.as_str()) {
                continue;
            }
            let path = rel.join(&name);
            match e.file_type() {
                Ok(t) if t.is_dir() => stack.push(path),
                Ok(t) if t.is_file() => out.push(slash(&path)),
                _ => {}
            }
            if out.len() >= 50_000 {
                return out;
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_are_checked_by_their_words() {
        assert!(plain("src/app.rs", false).is_ok());
        assert!(plain("", true).is_ok());
        for bad in [
            "",
            "../x",
            "src/../../x",
            "/etc/passwd",
            ".git/config",
            "a/.git/HEAD",
            ".GIT",
            ".Git/config",
            "a/.gIt",
            "./a",
            "a\\b",
            "a\nb",
        ] {
            assert!(plain(bad, false).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn a_worktrees_git_file_cant_be_reached_in_another_case() {
        let root = Path::new("/p");
        for bad in ["/p/.GIT", "/p/.Git/config", "/p/a/.git"] {
            assert!(check_real(root, Path::new(bad)).is_err(), "{bad}");
        }
        assert!(check_real(root, Path::new("/p/.github/x.yml")).is_ok());
    }

    #[test]
    fn names_match_in_order() {
        assert!(fuzzy("app", "src/app.rs").is_some());
        assert!(fuzzy("sar", "src/app.rs").is_some());
        assert!(fuzzy("zz", "src/app.rs").is_none());
        // The file's own name beats letters spread over the folders.
        assert!(fuzzy("app", "src/app.rs") > fuzzy("app", "a/p/p/readme.md"));
    }
}
