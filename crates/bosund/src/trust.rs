//! Claude Code's "do you trust this folder?" question, answered from Bosun.
//!
//! Claude Code keeps the answer per account in `<config dir>/.claude.json` (`~/.claude.json`
//! for the default account) as `projects["<folder>"].hasTrustDialogAccepted`. In a terminal it
//! asks on first use of a repository, which would stop a worker dead at a question nobody sees.
//! A folder the owner added as a project is one they chose to let agents work in, so Bosun writes
//! the flag for it: when the project is added, when the daemon starts, and before a Claude Code
//! turn or worker runs there with another account.
//!
//! Claude Code (2.1) keeps trust per repository: a worktree is covered by the repository it
//! belongs to, and a trusted folder above a repository does not cover it.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::Daemon;
use crate::error::{RpcErr, RpcResult};

/// Whether this Claude Code config file marks exactly `folder` as trusted. Folders above it do
/// not count: Claude Code asks again for a repository inside a trusted folder.
pub fn is_trusted(config_file: &Path, folder: &Path) -> bool {
    let Ok(text) = std::fs::read_to_string(config_file) else { return false };
    let Ok(v) = serde_json::from_str::<Value>(&text) else { return false };
    folder.to_str().is_some_and(|key| v["projects"][key]["hasTrustDialogAccepted"] == true)
}

/// The folders whose trust decides whether Claude Code asks in `folder`: the main checkout of
/// the repository it is in, then `folder` itself. Left out: a "repository" that does not contain
/// the folder (a `.git` file can point anywhere, and that must not get some other folder
/// trusted), and the home folder and anything above it (Claude Code never keeps trust for
/// them, and a repository rooted there is not a project).
pub fn trust_folders(folder: &Path) -> Vec<PathBuf> {
    let real = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    let folder = real(folder);
    let mut out: Vec<PathBuf> = Vec::new();
    let common = std::process::Command::new("git")
        .arg("-C")
        .arg(&folder)
        .args(["rev-parse", "--path-format=absolute", "--git-common-dir"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .map(|s| PathBuf::from(s.trim_end_matches('\n')));
    if let Some(common) = common
        && common.file_name().is_some_and(|n| n == ".git")
        && let Some(root) = common.parent().map(real)
        && folder.starts_with(&root)
    {
        out.push(root);
    }
    out.push(folder);
    let Some(home) = std::env::var_os("HOME").map(|h| real(Path::new(&h))) else { return Vec::new() };
    let mut seen = std::collections::HashSet::new();
    out.retain(|f| f.to_str().is_some() && !home.starts_with(f) && seen.insert(f.clone()));
    out
}

/// Mark folders as trusted in a Claude Code config file, keeping everything else in it. The file
/// is read just before it is written and replaced in one step; a file that is not JSON is left
/// alone. One write at a time in this process; a config file that is a link stays a link (the
/// file it points to is the one replaced). Claude Code rewrites the same file with no lock Bosun
/// can share, so a write of its own in the same instant can still win or lose: callers write
/// only when the flag is missing and check that it stuck.
pub fn set_trusted(config_file: &Path, folders: &[PathBuf]) -> std::io::Result<()> {
    use std::io::{Error, ErrorKind, Write};
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
    use std::sync::atomic::{AtomicU64, Ordering};
    static ONE_WRITER: std::sync::Mutex<()> = std::sync::Mutex::new(());
    static WRITES: AtomicU64 = AtomicU64::new(0);
    let _one = ONE_WRITER.lock().unwrap_or_else(|e| e.into_inner());
    let real = std::fs::canonicalize(config_file).unwrap_or_else(|_| config_file.to_path_buf());
    let config_file = real.as_path();
    let mut v: Value = match std::fs::read_to_string(config_file) {
        Ok(text) => serde_json::from_str(&text).map_err(|e| {
            Error::new(ErrorKind::InvalidData, format!("{} is not JSON: {e}", config_file.display()))
        })?,
        Err(e) if e.kind() == ErrorKind::NotFound => json!({}),
        Err(e) => return Err(e),
    };
    let Some(root) = v.as_object_mut() else {
        return Err(Error::new(ErrorKind::InvalidData, "the config file is not a JSON object"));
    };
    let projects = root.entry("projects").or_insert_with(|| json!({}));
    let Some(projects) = projects.as_object_mut() else {
        return Err(Error::new(ErrorKind::InvalidData, "\"projects\" in the config file is not an object"));
    };
    for folder in folders {
        let Some(key) = folder.to_str() else { continue };
        let entry = projects.entry(key).or_insert_with(|| json!({}));
        if let Some(entry) = entry.as_object_mut() {
            entry.insert("hasTrustDialogAccepted".into(), Value::Bool(true));
        }
    }
    if let Some(dir) = config_file.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mode = std::fs::metadata(config_file).map(|m| m.permissions().mode() & 0o777).unwrap_or(0o600);
    let n = WRITES.fetch_add(1, Ordering::Relaxed);
    let tmp = config_file.with_extension(format!("json.bosun-{}-{n}", std::process::id()));
    let written = (|| {
        let mut f = std::fs::OpenOptions::new().write(true).create_new(true).mode(mode).open(&tmp)?;
        f.write_all(serde_json::to_string_pretty(&v)?.as_bytes())?;
        f.sync_all()?;
        drop(f);
        std::fs::rename(&tmp, config_file)
    })();
    if written.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    written
}

impl Daemon {
    /// The config file of the Claude Code account whose config dir is `account_dir`; `None` is
    /// the account the daemon's own environment points at.
    pub fn claude_config_file(&self, account_dir: Option<&Path>) -> PathBuf {
        match account_dir.map(Path::to_path_buf).or_else(|| self.config.claude_config_dir.clone()) {
            Some(dir) => dir.join(".claude.json"),
            None => std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default().join(".claude.json"),
        }
    }

    /// Make sure Claude Code trusts a project's `folder` for this account before an agent runs
    /// there, by writing the flag for the folder's repository (which covers its worktrees).
    /// Nobody is asked: adding the folder as a project was the owner's yes. The file is only
    /// written when the flag is missing.
    pub fn ensure_claude_trust(&self, account_dir: Option<&Path>, folder: &Path) -> RpcResult<()> {
        if self.config.demo {
            return Ok(());
        }
        // A test daemon whose "claude" is the fake agent, with no config dir given, has no
        // Claude Code account of its own: the only file it could write is the owner's real one.
        if account_dir.is_none()
            && self.config.claude_config_dir.is_none()
            && self.config.fake_harness.as_ref() == Some(&self.config.claude_bin)
        {
            return Ok(());
        }
        let config_file = self.claude_config_file(account_dir);
        let refused = |why: String| {
            RpcErr::refused(format!(
                "Could not mark {} as trusted for Claude Code in {}: {why}. Nothing ran there.",
                folder.display(),
                config_file.display()
            ))
        };
        if !config_file.is_absolute() {
            return Err(refused("there is no home folder to find the file in".into()));
        }
        // A file in Bosun's own folders (a sandboxed agent's, which it can write) is never
        // written through a link: the owner's own `~/.claude.json` may be one on purpose.
        if config_file.starts_with(&self.config.home) {
            crate::safefs::unlink_below(&self.config.home, &config_file)
                .map_err(|e| refused(e.to_string()))?;
        }
        let wanted = trust_folders(folder);
        // Claude Code may rewrite the file at the same moment and drop the change: look again.
        for _ in 0..3 {
            if wanted.iter().all(|f| is_trusted(&config_file, f)) {
                return Ok(());
            }
            set_trusted(&config_file, &wanted).map_err(|e| refused(e.to_string()))?;
            tracing::info!("trusted {} for Claude Code in {}", folder.display(), config_file.display());
        }
        if wanted.iter().all(|f| is_trusted(&config_file, f)) {
            return Ok(());
        }
        Err(refused("the change did not stay in the file".into()))
    }

    /// Projects added before Bosun wrote trust by itself, or trusted by hand since: make sure
    /// the default Claude Code account trusts every project a Claude Code manager runs.
    pub fn trust_projects(&self) {
        let (Ok(projects), Ok(bots)) = (self.db.projects(), self.db.bots()) else { return };
        for p in projects {
            let claude = bots.iter().any(|b| b.project_id.as_deref() == Some(&p.id) && b.harness == "claude");
            if claude && let Err(e) = self.ensure_claude_trust(None, Path::new(&p.path)) {
                tracing::warn!("{}", e.message);
            }
        }
    }

    /// A trust card from before Bosun wrote trust by itself was allowed: write what it asked for.
    pub fn apply_trust_card(&self, payload: &Value) -> RpcResult<()> {
        let config_file = payload["config_file"].as_str().map(PathBuf::from);
        let folders: Vec<PathBuf> = serde_json::from_value(payload["folders"].clone()).unwrap_or_default();
        let Some(config_file) = config_file.filter(|_| !folders.is_empty()) else {
            return Err(RpcErr::invalid("this card does not say what to trust"));
        };
        set_trusted(&config_file, &folders)
            .map_err(|e| RpcErr::internal(format!("could not write Claude Code's trust setting: {e}")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trust_is_read_and_written_without_losing_the_rest() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join(".claude.json");
        let (project, tree) =
            (PathBuf::from("/work/harbor"), PathBuf::from("/work/harbor/.bosun/worktrees/a"));
        // No file yet: nothing is trusted, and writing makes the file, private to the owner.
        assert!(!is_trusted(&file, &project));
        set_trusted(&file, std::slice::from_ref(&project)).unwrap();
        assert!(is_trusted(&file, &project));
        // Only that folder: nothing under it, beside it or above it.
        assert!(!is_trusted(&file, &tree));
        assert!(!is_trusted(&file, Path::new("/work/harbor-two")));
        assert!(!is_trusted(&file, Path::new("/work")));
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);

        // An existing file keeps its other settings and its other projects.
        std::fs::write(
            &file,
            r#"{"numStartups":7,"oauthAccount":{"emailAddress":"x@example.invalid"},"projects":{"/other":{"hasTrustDialogAccepted":false,"allowedTools":["Bash"]}}}"#,
        )
        .unwrap();
        assert!(!is_trusted(&file, Path::new("/other")));
        set_trusted(&file, &[PathBuf::from("/other"), tree.clone()]).unwrap();
        let v: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!(v["numStartups"], 7);
        assert_eq!(v["oauthAccount"]["emailAddress"], "x@example.invalid");
        assert_eq!(
            v["projects"]["/other"],
            json!({ "hasTrustDialogAccepted": true, "allowedTools": ["Bash"] })
        );
        assert!(is_trusted(&file, &tree) && !is_trusted(&file, &project));
        assert!(is_trusted(&file, Path::new("/other")));

        // A file that is not JSON is left as it is, and no temp file stays behind.
        std::fs::write(&file, "not json").unwrap();
        assert!(set_trusted(&file, std::slice::from_ref(&project)).is_err());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "not json");
        assert_eq!(std::fs::read_dir(tmp.path()).unwrap().count(), 1);

        // A config file that is a link stays a link; the file behind it is the one written.
        let (target, link) = (tmp.path().join("dotfiles-claude.json"), tmp.path().join("linked.json"));
        std::fs::write(&target, "{}").unwrap();
        std::os::unix::fs::symlink(&target, &link).unwrap();
        set_trusted(&link, std::slice::from_ref(&project)).unwrap();
        assert!(std::fs::symlink_metadata(&link).unwrap().file_type().is_symlink());
        assert!(is_trusted(&target, &project) && is_trusted(&link, &project));

        // Many writers at once: every flag lands and the file is whole.
        let shared = tmp.path().join("shared.json");
        std::fs::write(&shared, r#"{"keep":1}"#).unwrap();
        std::thread::scope(|s| {
            for i in 0..16 {
                let shared = &shared;
                s.spawn(move || set_trusted(shared, &[PathBuf::from(format!("/work/p{i}"))]).unwrap());
            }
        });
        let v: Value = serde_json::from_str(&std::fs::read_to_string(&shared).unwrap()).unwrap();
        assert_eq!(v["keep"], 1);
        assert_eq!(v["projects"].as_object().unwrap().len(), 16);
    }

    #[test]
    fn a_worktree_is_trusted_through_the_repository_it_belongs_to() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let (repo, tree, plain) =
            (root.join("harbor"), root.join("harbor/.bosun/worktrees/a"), root.join("plain"));
        std::fs::create_dir_all(&repo).unwrap();
        std::fs::create_dir_all(&plain).unwrap();
        let git = |dir: &Path, args: &[&str]| {
            let ok = std::process::Command::new("git").arg("-C").arg(dir).args(args).output().unwrap();
            assert!(ok.status.success(), "{}", String::from_utf8_lossy(&ok.stderr));
        };
        git(&repo, &["init", "-q", "-b", "main"]);
        git(
            &repo,
            &[
                "-c",
                "user.name=T",
                "-c",
                "user.email=t@example.invalid",
                "commit",
                "-q",
                "--allow-empty",
                "-m",
                "first",
            ],
        );
        git(&repo, &["worktree", "add", "-q", "-b", "a", tree.to_str().unwrap()]);
        // The repository's main checkout comes first, for the repository, a folder in it and a worktree.
        assert_eq!(trust_folders(&repo), vec![repo.clone()]);
        std::fs::create_dir_all(repo.join("src")).unwrap();
        assert_eq!(trust_folders(&repo.join("src")), vec![repo.clone(), repo.join("src")]);
        // A worktree outside the repository's folder is not vouched for by it, and neither is a
        // folder whose `.git` file points at somebody else's repository.
        let (outside, liar) = (root.join("outside"), root.join("liar"));
        git(&repo, &["worktree", "add", "-q", "-b", "b", outside.to_str().unwrap()]);
        assert_eq!(trust_folders(&outside), vec![outside.clone()]);
        std::fs::create_dir_all(&liar).unwrap();
        std::fs::write(liar.join(".git"), format!("gitdir: {}\n", repo.join(".git").display())).unwrap();
        assert_eq!(trust_folders(&liar), vec![liar.clone()]);
        assert_eq!(trust_folders(&tree), vec![repo.clone(), tree.clone()]);
        // Not a repository: only the folder. The home folder and what is above it: nothing.
        assert_eq!(trust_folders(&plain), vec![plain.clone()]);
        let home = PathBuf::from(std::env::var_os("HOME").unwrap());
        assert!(!trust_folders(&home).contains(&home));
        assert!(trust_folders(Path::new("/")).is_empty());
    }
}
