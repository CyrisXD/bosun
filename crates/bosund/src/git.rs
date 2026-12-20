//! A project's git: its state for the app (branch, sync with its upstream, changed files,
//! worktrees), its history as a drawn graph, diffs, and the few write actions the Source control
//! view offers. Everything goes through the git program; its output is read in `gitparse`.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use bosun_proto::{
    GitBranch, GitCommit, GitCommitDetail, GitDiff, GitDiffFile, GitDiffLine, GitHunk, GitLog, GitOp,
    GitOutcome, GitRef, GitRefs, GitStash, GitStatus, GitTag, GraphLine, ProjectStatus, Worktree,
};
use serde::Deserialize;

use crate::error::{RpcErr, RpcResult};
use crate::{Daemon, gitlog, gitparse, lock};

/// Settings every git Bosun runs on the owner's Mac gets. An agent can write in its folder, and in a
/// VM or a worktree also in git's own files: none of these lets what it wrote there run here, as a
/// file-system monitor git starts by itself, an `ext::` remote, or a dirty-check of a submodule
/// (which runs git again with the submodule's own settings).
pub const SAFE_GIT: [&str; 6] =
    ["-c", "core.fsmonitor=false", "-c", "protocol.ext.allow=never", "-c", "diff.ignoreSubmodules=dirty"];

/// Also no hooks: for git that Bosun runs by itself (a worker's worktree), not on the owner's word.
pub const NO_HOOKS: [&str; 2] = ["-c", "core.hooksPath=/dev/null"];

/// Git Lfs's own filter, as `git lfs install --local` writes it: kept when a repo sets it.
const LFS_FILTER: [(&str, &str); 3] = [
    ("filter.lfs.clean", "git-lfs clean -- %f"),
    ("filter.lfs.smudge", "git-lfs smudge -- %f"),
    ("filter.lfs.process", "git-lfs filter-process"),
];

/// What to run instead when the repo's own settings name a program for `key`: `Some(default)`
/// for a setting with one value, `None` for one git keeps a list of (a credential helper).
/// Diff drivers (`diff.*.textconv`, `diff.*.command`, `diff.external`) are not here: an empty
/// one breaks a diff, so diffs run with `--no-ext-diff --no-textconv` instead.
fn runs_program(key: &str) -> Option<Option<&'static str>> {
    let (section, rest) = key.split_once('.')?;
    let var = rest.rsplit('.').next().unwrap_or(rest);
    let sub = rest.rsplit_once('.').map(|(s, _)| s);
    let section = section.to_ascii_lowercase();
    let var = var.to_ascii_lowercase();
    Some(match (section.as_str(), var.as_str()) {
        ("filter", "clean" | "smudge" | "process") => Some(""),
        // A driver that always fails leaves git's own conflict.
        ("merge", "driver") => Some("false"),
        ("credential", "helper") => None,
        ("gpg", "program") => Some(match sub.map(str::to_ascii_lowercase).as_deref() {
            Some("x509") => "gpgsm",
            Some("ssh") => "ssh-keygen",
            _ => "gpg",
        }),
        ("gpg", "defaultkeycommand") => Some(""),
        ("core", "askpass") => Some(""),
        ("remote", "uploadpack") if sub.is_some() => Some("git-upload-pack"),
        ("remote", "receivepack") if sub.is_some() => Some("git-receive-pack"),
        ("trailer", "command" | "cmd") => Some(""),
        _ => return None,
    })
}

/// The `-c` settings that take away every program a repo's own config (`.git/config`, a
/// worktree's `config.worktree` and what they include) names, from `git config --list
/// --show-scope -z`. The owner's own value for the same setting (global or system) is kept.
pub fn untrusted_overrides(listed: &str) -> Vec<String> {
    let mut entries: Vec<(&str, &str, &str)> = vec![];
    let mut it = listed.split('\0');
    while let (Some(scope), Some(kv)) = (it.next(), it.next()) {
        let (k, v) = kv.split_once('\n').unwrap_or((kv, ""));
        entries.push((scope, k, v));
    }
    let untrusted = |scope: &str| scope == "local" || scope == "worktree";
    let mut out: Vec<String> = vec![];
    let mut done: Vec<String> = vec![];
    for (scope, key, value) in &entries {
        if !untrusted(scope) || done.iter().any(|d| d.eq_ignore_ascii_case(key)) {
            continue;
        }
        let Some(kind) = runs_program(key) else { continue };
        if LFS_FILTER.iter().any(|(k, v)| k.eq_ignore_ascii_case(key) && v == value) {
            continue;
        }
        done.push(key.to_string());
        let owners: Vec<&str> = entries
            .iter()
            .filter(|(s, k, _)| !untrusted(s) && k.eq_ignore_ascii_case(key))
            .map(|(_, _, v)| *v)
            .collect();
        match kind {
            // A list: empty it, then the owner's own back.
            None => {
                out.extend(["-c".into(), format!("{key}=")]);
                for v in owners {
                    out.extend(["-c".into(), format!("{key}={v}")]);
                }
            }
            Some(default) => {
                let v = owners.last().copied().unwrap_or(default);
                out.extend(["-c".into(), format!("{key}={v}")]);
                if key.to_ascii_lowercase().starts_with("filter.") && owners.is_empty() {
                    let driver = &key[..key.rfind('.').unwrap_or(key.len())];
                    let required = format!("{driver}.required=false");
                    if !out.contains(&required) {
                        out.extend(["-c".into(), required]);
                    }
                }
            }
        }
    }
    out
}

/// [`untrusted_overrides`] for the repo `dir` is in (nothing when it is not in one).
pub async fn guard(dir: &Path) -> Vec<String> {
    let out = tokio::process::Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["config", "--list", "--show-scope", "-z"])
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output()
        .await;
    out.map(|o| untrusted_overrides(&String::from_utf8_lossy(&o.stdout))).unwrap_or_default()
}

/// [`guard`], waiting.
pub fn guard_sync(dir: &Path) -> Vec<String> {
    let out = std::process::Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["config", "--list", "--show-scope", "-z"])
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output();
    out.map(|o| untrusted_overrides(&String::from_utf8_lossy(&o.stdout))).unwrap_or_default()
}

/// A diff, a commit shown or a log never runs a program the repo names for a kind of file.
pub fn no_diff_programs(args: &[&str]) -> Vec<String> {
    let mut out: Vec<String> = args.iter().map(|a| a.to_string()).collect();
    if let Some(cmd) = args.first()
        && ["diff", "show", "log"].contains(cmd)
    {
        out.splice(1..1, ["--no-ext-diff".to_string(), "--no-textconv".to_string()]);
    }
    out
}

/// Whether `dir`'s `.git` leads to `repo`'s own repository: `repo` itself, or one of its
/// worktrees, whose `.git` file names a folder in `repo`'s `.git/worktrees` that points back at
/// `repo`'s `.git` (`commondir`). An agent can rewrite a worktree's `.git` file or `commondir`
/// to point at a repository it made, with settings and hooks of its own: git on this machine
/// must not follow that.
pub fn check_git_link(dir: &Path, repo: &Path) -> Result<(), String> {
    let refuse = |why: &str| Err(format!("{}: {why}, so Bosun runs no git there", dir.display()));
    let canon = |p: &Path| std::fs::canonicalize(p).ok();
    let dot = dir.join(".git");
    let Ok(meta) = std::fs::symlink_metadata(&dot) else { return Ok(()) };
    if meta.file_type().is_symlink() {
        return refuse("its .git is a link");
    }
    let repo_git = repo.join(".git");
    if meta.is_dir() {
        return match (canon(dir), canon(repo)) {
            (Some(a), Some(b)) if a == b => Ok(()),
            _ => refuse("it has a repository of its own instead of being a worktree of the project"),
        };
    }
    // The project itself may be a worktree of a repository elsewhere: that is the owner's own.
    if canon(dir) == canon(repo) {
        return Ok(());
    }
    let Some(common) = std::fs::symlink_metadata(&repo_git)
        .ok()
        .filter(|m| m.is_dir())
        .and_then(|_| canon(&repo_git))
        .or_else(|| git_common(&repo_git))
    else {
        return refuse("the project's own .git could not be read");
    };
    let text = std::fs::read_to_string(&dot).unwrap_or_default();
    let Some(target) = text.lines().find_map(|l| l.strip_prefix("gitdir:")).map(str::trim) else {
        return refuse("its .git file names no folder");
    };
    let Some(gitdir) = canon(&dir.join(target)) else {
        return refuse("its .git file names a folder that is not there");
    };
    if gitdir.parent() != Some(&common.join("worktrees")) {
        return refuse("its .git file points outside the project's repository");
    }
    let back = std::fs::read_to_string(gitdir.join("commondir")).unwrap_or_default();
    if canon(&gitdir.join(back.trim())) != Some(common) {
        return refuse("its worktree folder points at another repository");
    }
    Ok(())
}

/// The shared `.git` folder a worktree's `.git` file leads to.
fn git_common(dot: &Path) -> Option<PathBuf> {
    let text = std::fs::read_to_string(dot).ok()?;
    let target = text.lines().find_map(|l| l.strip_prefix("gitdir:"))?.trim();
    let gitdir = std::fs::canonicalize(dot.parent()?.join(target)).ok()?;
    let back = std::fs::read_to_string(gitdir.join("commondir")).ok()?;
    std::fs::canonicalize(gitdir.join(back.trim())).ok()
}

/// Run git in a folder and return what it printed, untouched. `Err` carries git's own words.
pub async fn git_raw(dir: &Path, args: &[&str]) -> Result<String, String> {
    git_run(dir, args, false).await
}

/// How long a fetch or a pull may take.
const NET_WAIT: std::time::Duration = std::time::Duration::from_secs(120);

/// `stop`: git is killed when the caller gives up on it (only for commands that wait on a remote;
/// a local write is left to finish, so it leaves no lock behind).
async fn git_run(dir: &Path, args: &[&str], stop: bool) -> Result<String, String> {
    let out = tokio::process::Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["-c", "core.quotepath=false"])
        .args(SAFE_GIT)
        .args(guard(dir).await)
        .args(no_diff_programs(args))
        // Never wait for a password or an editor.
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_SSH_COMMAND", "ssh -oBatchMode=yes")
        .env("GIT_EDITOR", "true")
        .env("GIT_SEQUENCE_EDITOR", "true")
        .env("GIT_PAGER", "cat")
        .env("GIT_PROXY_COMMAND", "")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .stdin(std::process::Stdio::null())
        .kill_on_drop(stop)
        .output()
        .await
        .map_err(|e| format!("git did not run: {e}"))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    } else {
        // Some refusals ("nothing to commit") are printed as plain output.
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        Err(if err.is_empty() { String::from_utf8_lossy(&out.stdout).trim().to_string() } else { err })
    }
}

/// Run git in a folder, without the trailing newline.
pub async fn git(dir: &Path, args: &[&str]) -> Result<String, String> {
    git_raw(dir, args).await.map(|s| s.trim_end().to_string())
}

/// Files changed, lines added and removed, from `git diff --shortstat` output.
pub fn shortstat(line: &str) -> (u32, u32, u32) {
    let mut out = (0, 0, 0);
    for part in line.split(',') {
        let n = part.split_whitespace().next().and_then(|n| n.parse::<u32>().ok()).unwrap_or(0);
        if part.contains("file") {
            out.0 = n;
        } else if part.contains("insertion") {
            out.1 = n;
        } else if part.contains("deletion") {
            out.2 = n;
        }
    }
    out
}

/// How many paths `git status --porcelain` lists.
async fn changed(dir: &Path) -> u32 {
    git(dir, &["status", "--porcelain"])
        .await
        .map(|s| s.lines().filter(|l| !l.trim().is_empty()).count() as u32)
        .unwrap_or(0)
}

/// `git worktree list --porcelain` as (path, head, branch) rows.
fn parse_worktrees(text: &str) -> Vec<(String, String, String)> {
    worktree_rows(text).into_iter().map(|(path, head, branch, _)| (path, head, branch)).collect()
}

/// The same with a fourth field: git calls the worktree prunable (its folder is gone).
fn worktree_rows(text: &str) -> Vec<(String, String, String, bool)> {
    let mut rows = vec![];
    let (mut path, mut head, mut branch, mut stale) = (String::new(), String::new(), String::new(), false);
    for line in text.lines().chain(std::iter::once("")) {
        if let Some(p) = line.strip_prefix("worktree ") {
            path = p.to_string();
        } else if let Some(h) = line.strip_prefix("HEAD ") {
            head = h.chars().take(7).collect();
        } else if let Some(b) = line.strip_prefix("branch ") {
            branch = b.strip_prefix("refs/heads/").unwrap_or(b).to_string();
        } else if line.starts_with("prunable") {
            stale = true;
        } else if line.is_empty() && !path.is_empty() {
            rows.push((
                std::mem::take(&mut path),
                std::mem::take(&mut head),
                std::mem::take(&mut branch),
                std::mem::take(&mut stale),
            ));
        }
    }
    rows
}

impl Daemon {
    /// Where a project's repo stands right now.
    pub async fn project_status(&self, id: &str) -> RpcResult<ProjectStatus> {
        let project = self.db.project(id)?;
        let dir = Path::new(&project.path);
        let branch = git(dir, &["branch", "--show-current"]).await.unwrap_or_default();
        let upstream = git(dir, &["rev-parse", "--abbrev-ref", "--symbolic-full-name", "@{upstream}"])
            .await
            .ok()
            .filter(|u| !u.is_empty());
        let (mut ahead, mut behind) = (0, 0);
        if upstream.is_some()
            && let Ok(counts) = git(dir, &["rev-list", "--left-right", "--count", "HEAD...@{upstream}"]).await
        {
            let mut n = counts.split_whitespace().map(|n| n.parse::<u32>().unwrap_or(0));
            ahead = n.next().unwrap_or(0);
            behind = n.next().unwrap_or(0);
        }
        let workers = self.db.workers(None)?;
        let home = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
        let mut worktrees = vec![];
        let listed = git(dir, &["worktree", "list", "--porcelain"]).await.unwrap_or_default();
        for (path, head, wt_branch, prunable) in worktree_rows(&listed) {
            let at = Path::new(&path);
            if prunable || !at.is_dir() || check_git_link(at, dir).is_err() {
                worktrees.push(Worktree {
                    stale: true,
                    path,
                    branch: wt_branch,
                    head,
                    main: false,
                    worker_id: None,
                    changed: 0,
                    files: 0,
                    insertions: 0,
                    deletions: 0,
                });
                continue;
            }
            let real = std::fs::canonicalize(at).unwrap_or_else(|_| at.to_path_buf());
            let main = real == home;
            // What this worktree adds to the default branch: commits and uncommitted edits.
            let mut stat = (0, 0, 0);
            if !main
                && let Ok(base) = git(at, &["merge-base", &project.default_branch, "HEAD"]).await
                && let Ok(line) = git(at, &["diff", "--shortstat", base.trim()]).await
            {
                stat = shortstat(&line);
            }
            let worker_id = workers
                .iter()
                .find(|r| {
                    std::fs::canonicalize(&r.w.worktree).map(|p| p == real).unwrap_or(r.w.worktree == path)
                })
                .map(|r| r.w.id.clone());
            worktrees.push(Worktree {
                stale: false,
                changed: changed(at).await,
                path,
                branch: wt_branch,
                head,
                main,
                worker_id,
                files: stat.0,
                insertions: stat.1,
                deletions: stat.2,
            });
        }
        Ok(ProjectStatus { branch, upstream, ahead, behind, changed: changed(dir).await, worktrees })
    }
}

/// Which repo folder a `git.*` call is about: the project's, or one worker's worktree.
#[derive(Deserialize, Clone)]
pub struct GitScope {
    pub project_id: String,
    #[serde(default)]
    pub worker_id: Option<String>,
}

#[derive(Deserialize)]
pub struct LogP {
    #[serde(flatten)]
    pub scope: GitScope,
    #[serde(default)]
    pub skip: u32,
    #[serde(default)]
    pub limit: Option<u32>,
    /// Every branch, tag and remote branch (default), or only what the checked-out branch holds.
    #[serde(default)]
    pub all: Option<bool>,
    #[serde(default)]
    pub search: Option<String>,
}

#[derive(Deserialize)]
pub struct DiffP {
    #[serde(flatten)]
    pub scope: GitScope,
    /// "worktree" (unstaged edits), "index" (staged), "commit" or "range".
    pub kind: String,
    #[serde(default)]
    pub path: Option<String>,
    #[serde(default)]
    pub commit: Option<String>,
    #[serde(default)]
    pub from: Option<String>,
    #[serde(default)]
    pub to: Option<String>,
    /// Unchanged lines shown around each change (git's default is 3).
    #[serde(default)]
    pub context: Option<u32>,
}

#[derive(Deserialize)]
pub struct CommitShowP {
    #[serde(flatten)]
    pub scope: GitScope,
    pub id: String,
}

#[derive(Deserialize)]
pub struct PathsP {
    #[serde(flatten)]
    pub scope: GitScope,
    pub paths: Vec<String>,
}

#[derive(Deserialize)]
pub struct CommitP {
    #[serde(flatten)]
    pub scope: GitScope,
    pub message: String,
}

#[derive(Deserialize)]
pub struct NameP {
    #[serde(flatten)]
    pub scope: GitScope,
    pub name: String,
}

#[derive(Deserialize)]
pub struct PullP {
    #[serde(flatten)]
    pub scope: GitScope,
    /// "merge" (the default) or "rebase".
    #[serde(default)]
    pub mode: Option<String>,
}

#[derive(Deserialize)]
pub struct ResolveP {
    #[serde(flatten)]
    pub scope: GitScope,
    pub paths: Vec<String>,
    /// Take one side whole: "ours" or "theirs", as git names them. None: the file as it is now.
    #[serde(default)]
    pub side: Option<String>,
}

#[derive(Deserialize)]
pub struct StashP {
    #[serde(flatten)]
    pub scope: GitScope,
    #[serde(default)]
    pub message: Option<String>,
    #[serde(default)]
    pub index: Option<u32>,
}

/// Page size of the history.
const PAGE: u32 = 200;
/// Lines of diff sent at most; more than this is cut.
const MAX_DIFF_LINES: usize = 20_000;
/// A new file larger than this is not shown line by line.
const MAX_NEW_FILE: u64 = 1024 * 1024;
const LOG_FORMAT: &str = "--format=%H%x1f%P%x1f%an%x1f%ae%x1f%at%x1f%D%x1f%s%x1e";

fn refused(e: String) -> RpcErr {
    RpcErr::refused(e)
}

/// A path inside the repo: relative, no `..`, nothing git could take for an option.
fn checked_path(path: &str) -> RpcResult<&str> {
    let p = Path::new(path);
    let plain = p.components().all(|c| matches!(c, std::path::Component::Normal(_)));
    if path.is_empty() || !plain || p.is_absolute() {
        return Err(RpcErr::invalid(format!("not a path inside the repo: {path}")));
    }
    Ok(path)
}

/// Names that label commits, by commit, read from `%D` with `--decorate=full`.
fn parse_refs(text: &str, workers: &HashMap<String, String>, elsewhere: &[String]) -> Vec<GitRef> {
    let mut refs = vec![];
    for part in text.split(", ").map(str::trim).filter(|p| !p.is_empty()) {
        let (current, name) = match part.strip_prefix("HEAD -> ") {
            Some(n) => (true, n),
            None => (false, part),
        };
        let r = if let Some(b) = name.strip_prefix("refs/heads/") {
            GitRef {
                name: b.to_string(),
                kind: if current { "head" } else { "branch" }.into(),
                worker_id: workers.get(b).cloned(),
                worktree: !current && elsewhere.iter().any(|e| e == b),
            }
        } else if let Some(r) = name.strip_prefix("refs/remotes/") {
            if r.ends_with("/HEAD") {
                continue;
            }
            GitRef { name: r.to_string(), kind: "remote".into(), worker_id: None, worktree: false }
        } else if let Some(t) = name.strip_prefix("tag: refs/tags/") {
            GitRef { name: t.to_string(), kind: "tag".into(), worker_id: None, worktree: false }
        } else if name == "HEAD" {
            // Detached: nothing but the commit is checked out.
            GitRef { name: "HEAD".into(), kind: "head".into(), worker_id: None, worktree: false }
        } else {
            continue;
        };
        refs.push(r);
    }
    refs
}

/// `ahead 2, behind 1` from for-each-ref's `upstream:track`.
fn parse_track(text: &str) -> (u32, u32) {
    let mut out = (0, 0);
    for part in text.split(',') {
        let mut w = part.split_whitespace();
        match (w.next(), w.next().and_then(|n| n.parse::<u32>().ok())) {
            (Some("ahead"), Some(n)) => out.0 = n,
            (Some("behind"), Some(n)) => out.1 = n,
            _ => {}
        }
    }
    out
}

struct LogRow {
    id: String,
    parents: Vec<String>,
    author: String,
    email: String,
    time: i64,
    refs: String,
    subject: String,
}

fn parse_log(text: &str) -> Vec<LogRow> {
    text.split('\x1e')
        .filter_map(|rec| {
            let mut f = rec.trim_start_matches('\n').splitn(7, '\x1f');
            let id = f.next().filter(|id| !id.is_empty())?.to_string();
            Some(LogRow {
                id,
                parents: f.next()?.split_whitespace().map(str::to_string).collect(),
                author: f.next()?.to_string(),
                email: f.next()?.to_string(),
                time: f.next()?.parse::<i64>().unwrap_or(0) * 1000,
                refs: f.next()?.to_string(),
                subject: f.next().unwrap_or("").to_string(),
            })
        })
        .collect()
}

fn lines(v: &[(u32, u32)]) -> Vec<GraphLine> {
    v.iter().map(|&(lane, colour)| GraphLine { lane, colour }).collect()
}

/// A file git does not track yet, shown as all new lines.
fn new_file_diff(dir: &Path, path: &str) -> GitDiffFile {
    let mut file = GitDiffFile {
        path: path.to_string(),
        old_path: None,
        status: "A".into(),
        binary: false,
        insertions: 0,
        deletions: 0,
        hunks: vec![],
    };
    let at = dir.join(path);
    let size = std::fs::symlink_metadata(&at).map(|m| m.len()).unwrap_or(0);
    let bytes = if size <= MAX_NEW_FILE { std::fs::read(&at).unwrap_or_default() } else { vec![] };
    if size > MAX_NEW_FILE || bytes.contains(&0) {
        file.binary = true;
        return file;
    }
    let text = String::from_utf8_lossy(&bytes);
    let rows: Vec<GitDiffLine> = text
        .lines()
        .enumerate()
        .map(|(i, l)| GitDiffLine {
            kind: "+".into(),
            text: l.to_string(),
            old: None,
            new: Some(i as u32 + 1),
        })
        .collect();
    file.insertions = rows.len() as u32;
    if !rows.is_empty() {
        file.hunks.push(GitHunk { header: String::new(), old_start: 0, new_start: 1, lines: rows });
    }
    file
}

impl Daemon {
    /// The folder a call is about, and the project's id for the change signal.
    pub(crate) fn git_dir(&self, scope: &GitScope) -> RpcResult<PathBuf> {
        let project = self.db.project(&scope.project_id)?;
        let Some(worker_id) = scope.worker_id.as_deref().filter(|w| !w.is_empty()) else {
            let dir = PathBuf::from(project.path);
            check_git_link(&dir, &dir).map_err(RpcErr::refused)?;
            return Ok(dir);
        };
        let row = self.db.worker(worker_id)?;
        if row.w.project_id != project.id {
            return Err(RpcErr::invalid("that worker belongs to another project"));
        }
        let dir = PathBuf::from(&row.w.worktree);
        if !dir.is_dir() {
            return Err(RpcErr::refused(format!("{}'s worktree is gone", row.w.name)));
        }
        check_git_link(&dir, Path::new(&row.repo)).map_err(RpcErr::refused)?;
        Ok(dir)
    }

    fn git_changed(&self, scope: &GitScope) {
        self.hub.changed(format!("git:{}", scope.project_id));
    }

    /// A commit's full id, or a refusal in plain words.
    async fn resolve(dir: &Path, rev: &str) -> RpcResult<String> {
        if rev.is_empty() || rev.starts_with('-') {
            return Err(RpcErr::invalid(format!("not a commit: {rev}")));
        }
        git(dir, &["rev-parse", "--verify", "--quiet", &format!("{rev}^{{commit}}")])
            .await
            .map_err(|_| RpcErr::not_found("commit"))
    }

    /// Worker branches of the project (branch → worker id) and the branches checked out in
    /// worktrees other than `dir`.
    async fn label_context(&self, scope: &GitScope, dir: &Path) -> (HashMap<String, String>, Vec<String>) {
        let workers: HashMap<String, String> = self
            .db
            .workers(None)
            .unwrap_or_default()
            .into_iter()
            .filter(|r| r.w.project_id == scope.project_id && !r.w.branch.is_empty())
            .map(|r| (r.w.branch, r.w.id))
            .collect();
        let here = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
        let listed = git(dir, &["worktree", "list", "--porcelain"]).await.unwrap_or_default();
        let elsewhere = parse_worktrees(&listed)
            .into_iter()
            .filter(|(path, _, branch)| {
                !branch.is_empty() && std::fs::canonicalize(path).map(|p| p != here).unwrap_or(true)
            })
            .map(|(_, _, branch)| branch)
            .collect();
        (workers, elsewhere)
    }

    /// The history, newest first, with each row's place in the graph.
    pub async fn git_log(&self, p: LogP) -> RpcResult<GitLog> {
        let dir = self.git_dir(&p.scope)?;
        if git(&dir, &["rev-parse", "--verify", "--quiet", "HEAD"]).await.is_err() {
            return Ok(GitLog { commits: vec![], more: false, total: Some(0) });
        }
        let limit = p.limit.unwrap_or(PAGE).clamp(1, 1000);
        let which: &[&str] =
            if p.all.unwrap_or(true) { &["--branches", "--tags", "--remotes", "HEAD"] } else { &["HEAD"] };
        let (workers, elsewhere) = self.label_context(&p.scope, &dir).await;
        let commit = |row: LogRow, lane: Option<&gitlog::LaneRow>| GitCommit {
            short: row.id.chars().take(7).collect(),
            id: row.id,
            parents: row.parents,
            subject: row.subject,
            author: row.author,
            email: row.email,
            time: row.time,
            refs: parse_refs(&row.refs, &workers, &elsewhere),
            lane: lane.map(|l| l.lane).unwrap_or(0),
            colour: lane.map(|l| l.colour).unwrap_or(0),
            ins: lane.map(|l| lines(&l.ins)).unwrap_or_default(),
            pass: lane.map(|l| lines(&l.pass)).unwrap_or_default(),
            outs: lane.map(|l| lines(&l.outs)).unwrap_or_default(),
        };

        // A search gives a flat list: matching messages, and the commit a typed hash names.
        if let Some(q) = p.search.as_deref().map(str::trim).filter(|q| !q.is_empty()) {
            let grep = format!("--grep={q}");
            let n = format!("-n{}", limit);
            let mut args = vec!["log", "--date-order", "--decorate=full", LOG_FORMAT, "-i", "-F", &grep, &n];
            args.extend_from_slice(which);
            let mut rows = parse_log(&git_raw(&dir, &args).await.map_err(refused)?);
            let hex = q.len() >= 4 && q.len() <= 40 && q.bytes().all(|b| b.is_ascii_hexdigit());
            if hex
                && let Ok(id) = Self::resolve(&dir, q).await
                && !rows.iter().any(|r| r.id == id)
                && let Ok(one) = git_raw(&dir, &["log", "-1", "--decorate=full", LOG_FORMAT, &id]).await
            {
                let mut found = parse_log(&one);
                found.append(&mut rows);
                rows = found;
            }
            let total = rows.len() as u32;
            return Ok(GitLog {
                commits: rows.into_iter().map(|r| commit(r, None)).collect(),
                more: false,
                total: Some(total),
            });
        }

        // Lanes depend on everything above a row, so the layout runs from the top and the page is
        // cut out of it.
        let upto = format!("-n{}", p.skip + limit + 1);
        let mut args = vec!["log", "--date-order", "--decorate=full", LOG_FORMAT, &upto];
        args.extend_from_slice(which);
        let mut rows = parse_log(&git_raw(&dir, &args).await.map_err(refused)?);
        let more = rows.len() as u32 > p.skip + limit;
        rows.truncate((p.skip + limit) as usize);
        let shape: Vec<(String, Vec<String>)> =
            rows.iter().map(|r| (r.id.clone(), r.parents.clone())).collect();
        let layout = gitlog::lanes(&shape);
        let mut count = vec!["rev-list", "--count"];
        count.extend_from_slice(which);
        let total = git(&dir, &count).await.ok().and_then(|n| n.trim().parse::<u32>().ok());
        let commits = rows
            .into_iter()
            .zip(layout.iter())
            .skip(p.skip as usize)
            .map(|(row, lane)| commit(row, Some(lane)))
            .collect();
        Ok(GitLog { commits, more, total })
    }

    /// Branches (local and remote) and tags.
    pub async fn git_refs(&self, scope: GitScope) -> RpcResult<GitRefs> {
        let dir = self.git_dir(&scope)?;
        let (workers, _) = self.label_context(&scope, &dir).await;
        let format = "--format=%(refname)%1f%(objectname:short)%1f%(upstream:short)%1f%(upstream:track,nobracket)%1f%(HEAD)";
        let text = git(&dir, &["for-each-ref", format, "refs/heads", "refs/remotes", "refs/tags"])
            .await
            .map_err(refused)?;
        let mut out = GitRefs {
            head: git(&dir, &["branch", "--show-current"]).await.unwrap_or_default(),
            branches: vec![],
            tags: vec![],
        };
        for line in text.lines() {
            let f: Vec<&str> = line.split('\x1f').collect();
            let [name, head, upstream, track, current] = f[..] else { continue };
            if let Some(b) = name.strip_prefix("refs/heads/") {
                let (ahead, behind) = parse_track(track);
                out.branches.push(GitBranch {
                    name: b.to_string(),
                    remote: false,
                    head: head.to_string(),
                    upstream: Some(upstream.to_string()).filter(|u| !u.is_empty()),
                    ahead,
                    behind,
                    current: current == "*",
                    worker_id: workers.get(b).cloned(),
                });
            } else if let Some(r) = name.strip_prefix("refs/remotes/") {
                if r.ends_with("/HEAD") {
                    continue;
                }
                out.branches.push(GitBranch {
                    name: r.to_string(),
                    remote: true,
                    head: head.to_string(),
                    upstream: None,
                    ahead: 0,
                    behind: 0,
                    current: false,
                    worker_id: None,
                });
            } else if let Some(t) = name.strip_prefix("refs/tags/") {
                out.tags.push(GitTag { name: t.to_string(), head: head.to_string() });
            }
        }
        Ok(out)
    }

    /// What is staged, changed and new.
    pub async fn git_status(&self, scope: GitScope) -> RpcResult<GitStatus> {
        let dir = self.git_dir(&scope)?;
        let text = git_raw(&dir, &["status", "--porcelain=v2", "-z", "--branch", "--untracked-files=all"])
            .await
            .map_err(refused)?;
        let s = gitparse::parse_status(&text);
        let stashes = git(&dir, &["stash", "list", "--format=%gd"])
            .await
            .map(|t| t.lines().count() as u32)
            .unwrap_or(0);
        let conflicts = s.files.iter().filter(|f| f.conflicted).count() as u32;
        let (op, rebased) = match Self::git_op(&dir, conflicts).await {
            Some((op, branch)) => (Some(op), branch),
            None => (None, None),
        };
        Ok(GitStatus {
            // In a rebase no branch is checked out; the one being moved is the one to name.
            branch: if s.branch.is_empty() { rebased.unwrap_or_default() } else { s.branch },
            upstream: s.upstream,
            ahead: s.ahead,
            behind: s.behind,
            files: s.files,
            stashes,
            op,
        })
    }

    /// What git stopped in the middle of in this folder, read from its own state files; and for
    /// a rebase, the branch it is moving.
    async fn git_op(dir: &Path, conflicts: u32) -> Option<(GitOp, Option<String>)> {
        let at = PathBuf::from(git(dir, &["rev-parse", "--absolute-git-dir"]).await.ok()?);
        let read = |name: &str| std::fs::read_to_string(at.join(name)).ok().map(|t| t.trim().to_string());
        // A branch's name for a commit, else its short id.
        let named = |rev: String| async move {
            let name = git(
                dir,
                &[
                    "name-rev",
                    "--name-only",
                    "--no-undefined",
                    "--refs=refs/heads/*",
                    "--refs=refs/remotes/*",
                    "--exclude=refs/remotes/*/HEAD",
                    &rev,
                ],
            )
            .await
            .ok()
            .filter(|n| !n.is_empty() && !n.contains(['~', '^']));
            match name {
                Some(n) => n.strip_prefix("remotes/").unwrap_or(&n).to_string(),
                None => rev.chars().take(7).collect(),
            }
        };
        let rebase = ["rebase-merge", "rebase-apply"].into_iter().find(|d| at.join(d).is_dir());
        let mut branch = None;
        let (kind, with, step, steps) = if let Some(d) = rebase {
            let num = |f: &str, g: &str| {
                read(&format!("{d}/{f}")).or_else(|| read(&format!("{d}/{g}")))?.parse::<u32>().ok()
            };
            let onto = read(&format!("{d}/onto")).unwrap_or_default();
            branch = read(&format!("{d}/head-name"))
                .and_then(|n| n.strip_prefix("refs/heads/").map(str::to_string));
            ("rebase", named(onto).await, num("msgnum", "next"), num("end", "last"))
        } else if let Some(head) = read("MERGE_HEAD") {
            ("merge", named(head.lines().next().unwrap_or_default().to_string()).await, None, None)
        } else if let Some(head) = read("CHERRY_PICK_HEAD") {
            ("cherry-pick", head.chars().take(7).collect(), None, None)
        } else {
            let head = read("REVERT_HEAD")?;
            ("revert", head.chars().take(7).collect(), None, None)
        };
        Some((GitOp { kind: kind.into(), with, step, steps, conflicts }, branch))
    }

    /// A diff: of edits not staged yet, of what is staged, of one commit, between two commits, or
    /// of everything since the folder left the default branch (`base`).
    pub async fn git_diff(&self, p: DiffP) -> RpcResult<GitDiff> {
        let dir = self.git_dir(&p.scope)?;
        let path = p.path.as_deref().filter(|x| !x.is_empty()).map(checked_path).transpose()?;
        let mut args: Vec<String> = vec![];
        let context = format!("-U{}", p.context.unwrap_or(3).min(1_000_000));
        let base = ["--no-color", "--no-ext-diff", "-M", context.as_str()];
        match p.kind.as_str() {
            "worktree" => {
                // A file git does not track has no diff; show it whole.
                if let Some(path) = path {
                    let known = git(&dir, &["ls-files", "--", path]).await.unwrap_or_default();
                    if known.is_empty() && dir.join(path).is_file() {
                        return Ok(GitDiff { files: vec![new_file_diff(&dir, path)], truncated: false });
                    }
                }
                // `--ours`: a file in conflict is compared with our side instead of both at once.
                args.extend(["diff", "--ours"].map(String::from));
            }
            "index" => args.extend(["diff", "--cached"].map(String::from)),
            "commit" => {
                let id = Self::resolve(&dir, p.commit.as_deref().unwrap_or("")).await?;
                // A merge is shown against its first parent: what it brought in.
                args.extend(["show", "--format=", "--diff-merges=first-parent"].map(String::from));
                args.push(id);
            }
            "range" => {
                let from = Self::resolve(&dir, p.from.as_deref().unwrap_or("")).await?;
                let to = Self::resolve(&dir, p.to.as_deref().unwrap_or("")).await?;
                args.push("diff".into());
                args.extend([from, to]);
            }
            "base" => {
                // Everything since this folder left the default branch, committed or not: the
                // whole of a worker's change.
                let project = self.db.project(&p.scope.project_id)?;
                let base =
                    git(&dir, &["merge-base", &project.default_branch, "HEAD"]).await.map_err(refused)?;
                args.push("diff".into());
                args.push(base.trim().to_string());
            }
            other => return Err(RpcErr::invalid(format!("unknown kind of diff: {other}"))),
        }
        let at = if matches!(p.kind.as_str(), "commit" | "range" | "base") {
            args.len() - if p.kind == "range" { 2 } else { 1 }
        } else {
            args.len()
        };
        for (i, flag) in base.iter().enumerate() {
            args.insert(at + i, flag.to_string());
        }
        if let Some(path) = path {
            args.extend(["--".to_string(), path.to_string()]);
            // The old name too, so a rename shows as one.
            if p.kind == "index"
                && let Ok(st) = self.git_status(p.scope.clone()).await
                && let Some(orig) = st.files.iter().find(|f| f.path == path).and_then(|f| f.orig_path.clone())
            {
                args.push(orig);
            }
        }
        let argv: Vec<&str> = args.iter().map(String::as_str).collect();
        let text = git_raw(&dir, &argv).await.map_err(refused)?;
        let (mut files, truncated) = gitparse::parse_diff(&text, MAX_DIFF_LINES);
        // New files git does not track yet are part of the whole change too.
        if p.kind == "base" && path.is_none() {
            let others = git(&dir, &["ls-files", "--others", "--exclude-standard"]).await.unwrap_or_default();
            files.extend(others.lines().filter(|l| !l.is_empty()).take(100).map(|l| new_file_diff(&dir, l)));
        }
        Ok(GitDiff { files, truncated })
    }

    /// One commit: its row, the rest of its message and the files it changed.
    pub async fn git_commit_show(&self, p: CommitShowP) -> RpcResult<GitCommitDetail> {
        let dir = self.git_dir(&p.scope)?;
        let id = Self::resolve(&dir, &p.id).await?;
        let (workers, elsewhere) = self.label_context(&p.scope, &dir).await;
        let text =
            git_raw(&dir, &["log", "-1", "--decorate=full", LOG_FORMAT, &id]).await.map_err(refused)?;
        let row = parse_log(&text).into_iter().next().ok_or_else(|| RpcErr::not_found("commit"))?;
        let body = git(&dir, &["log", "-1", "--format=%b", &id]).await.unwrap_or_default();
        let stat = |flag: &'static str| {
            let (dir, id) = (dir.clone(), id.clone());
            async move {
                git_raw(&dir, &["show", "--format=", "--diff-merges=first-parent", "-M", "-z", flag, &id])
                    .await
                    .unwrap_or_default()
            }
        };
        let files = gitparse::parse_stats(&stat("--numstat").await, &stat("--name-status").await);
        Ok(GitCommitDetail {
            commit: GitCommit {
                short: row.id.chars().take(7).collect(),
                id: row.id,
                parents: row.parents,
                subject: row.subject,
                author: row.author,
                email: row.email,
                time: row.time,
                refs: parse_refs(&row.refs, &workers, &elsewhere),
                lane: 0,
                colour: 0,
                ins: vec![],
                pass: vec![],
                outs: vec![],
            },
            body: body.trim().to_string(),
            files,
        })
    }

    pub async fn git_stashes(&self, scope: GitScope) -> RpcResult<Vec<GitStash>> {
        let dir = self.git_dir(&scope)?;
        let text = git(&dir, &["stash", "list", "--format=%gd%x1f%gs%x1f%ct"]).await.unwrap_or_default();
        Ok(text
            .lines()
            .filter_map(|l| {
                let mut f = l.splitn(3, '\x1f');
                let index = f.next()?.strip_prefix("stash@{")?.strip_suffix('}')?.parse().ok()?;
                Some(GitStash {
                    index,
                    message: f.next()?.to_string(),
                    time: f.next()?.parse::<i64>().unwrap_or(0) * 1000,
                })
            })
            .collect())
    }

    // Write actions. Each one tells the app the repo changed.

    async fn git_write(&self, scope: &GitScope, args: &[&str]) -> RpcResult<String> {
        let dir = self.git_dir(scope)?;
        let out = git(&dir, args).await.map_err(refused);
        self.git_changed(scope);
        out
    }

    fn with_paths<'a>(head: &[&'a str], paths: &'a [String]) -> RpcResult<Vec<&'a str>> {
        if paths.is_empty() {
            return Err(RpcErr::invalid("no files given"));
        }
        let mut args = head.to_vec();
        args.push("--");
        for p in paths {
            args.push(checked_path(p)?);
        }
        Ok(args)
    }

    pub async fn git_stage(&self, p: PathsP) -> RpcResult<()> {
        self.git_write(&p.scope, &Self::with_paths(&["add", "-A"], &p.paths)?).await.map(|_| ())
    }

    pub async fn git_unstage(&self, p: PathsP) -> RpcResult<()> {
        let dir = self.git_dir(&p.scope)?;
        // Before the first commit there is no HEAD to restore from.
        let head: &[&str] = if git(&dir, &["rev-parse", "--verify", "--quiet", "HEAD"]).await.is_ok() {
            &["restore", "--staged"]
        } else {
            &["rm", "--cached", "-q"]
        };
        self.git_write(&p.scope, &Self::with_paths(head, &p.paths)?).await.map(|_| ())
    }

    /// Throw away edits that are not staged. A file git does not track is deleted.
    pub async fn git_discard(&self, p: PathsP) -> RpcResult<()> {
        let dir = self.git_dir(&p.scope)?;
        let root = std::fs::canonicalize(&dir).map_err(RpcErr::internal)?;
        let mut tracked = vec![];
        for path in &p.paths {
            let path = checked_path(path)?;
            if !git(&dir, &["ls-files", "--", path]).await.unwrap_or_default().is_empty() {
                tracked.push(path.to_string());
                continue;
            }
            let at = dir.join(path);
            let inside =
                at.parent().and_then(|d| std::fs::canonicalize(d).ok()).is_some_and(|d| d.starts_with(&root));
            let meta = std::fs::symlink_metadata(&at).map_err(|_| RpcErr::not_found("file"))?;
            if !inside || meta.is_dir() {
                return Err(RpcErr::refused(format!("{path} is not a file inside the repo")));
            }
            std::fs::remove_file(&at)
                .map_err(|e| RpcErr::internal(format!("could not delete {path}: {e}")))?;
        }
        if tracked.is_empty() {
            self.git_changed(&p.scope);
            return Ok(());
        }
        self.git_write(&p.scope, &Self::with_paths(&["restore", "--worktree"], &tracked)?).await.map(|_| ())
    }

    /// Commit what is staged. Gives the new commit's id.
    pub async fn git_commit(&self, p: CommitP) -> RpcResult<String> {
        let message = p.message.trim();
        if message.is_empty() {
            return Err(RpcErr::invalid("a commit needs a message"));
        }
        self.git_write(&p.scope, &["commit", "-q", "-m", message]).await?;
        let dir = self.git_dir(&p.scope)?;
        git(&dir, &["rev-parse", "HEAD"]).await.map_err(refused)
    }

    async fn branch_name<'a>(dir: &Path, name: &'a str) -> RpcResult<&'a str> {
        let name = name.trim();
        if name.starts_with('-') || git(dir, &["check-ref-format", "--branch", name]).await.is_err() {
            return Err(RpcErr::invalid(format!("\"{name}\" cannot be a branch name")));
        }
        Ok(name)
    }

    /// Make a branch from where the repo stands and switch to it.
    pub async fn git_branch_create(&self, p: NameP) -> RpcResult<()> {
        let dir = self.git_dir(&p.scope)?;
        let name = Self::branch_name(&dir, &p.name).await?;
        self.git_write(&p.scope, &["switch", "-q", "-c", name]).await.map(|_| ())
    }

    /// Switch to a branch. A remote branch (`origin/x`) gets a local one that follows it.
    pub async fn git_branch_switch(&self, p: NameP) -> RpcResult<()> {
        let dir = self.git_dir(&p.scope)?;
        let name = Self::branch_name(&dir, &p.name).await?;
        let has = |r: String| {
            let dir = dir.clone();
            async move { git(&dir, &["show-ref", "--verify", "--quiet", &r]).await.is_ok() }
        };
        if has(format!("refs/heads/{name}")).await {
            self.git_write(&p.scope, &["switch", "-q", name]).await.map(|_| ())
        } else if has(format!("refs/remotes/{name}")).await {
            self.git_write(&p.scope, &["switch", "-q", "--track", name]).await.map(|_| ())
        } else {
            Err(RpcErr::not_found("branch"))
        }
    }

    /// Put all edits, new files included, on the stash.
    pub async fn git_stash_push(&self, p: StashP) -> RpcResult<()> {
        let mut args = vec!["stash", "push", "-q", "-u"];
        let message = p.message.as_deref().map(str::trim).filter(|m| !m.is_empty());
        if let Some(m) = message {
            args.extend(["-m", m]);
        }
        self.git_write(&p.scope, &args).await.map(|_| ())
    }

    pub async fn git_stash_pop(&self, p: StashP) -> RpcResult<()> {
        let which = format!("stash@{{{}}}", p.index.unwrap_or(0));
        self.git_write(&p.scope, &["stash", "pop", "-q", &which]).await.map(|_| ())
    }

    /// Push the checked-out branch. The first push of a branch sets where it goes.
    pub async fn git_push(&self, scope: GitScope) -> RpcResult<String> {
        let dir = self.git_dir(&scope)?;
        let branch = git(&dir, &["branch", "--show-current"]).await.unwrap_or_default();
        if branch.is_empty() {
            return Err(RpcErr::refused("no branch is checked out, so there is nothing to push"));
        }
        let follows =
            git(&dir, &["rev-parse", "--abbrev-ref", "--symbolic-full-name", "@{upstream}"]).await.is_ok();
        if follows {
            self.git_write(&scope, &["push", "-q"]).await?;
        } else {
            let remotes = git(&dir, &["remote"]).await.unwrap_or_default();
            let remote = remotes
                .lines()
                .find(|r| *r == "origin")
                .or_else(|| remotes.lines().next())
                .ok_or_else(|| RpcErr::refused("this repo has no remote to push to"))?
                .to_string();
            self.git_write(&scope, &["push", "-q", "-u", &remote, &branch]).await?;
        }
        Ok(branch)
    }

    /// A git command that talks to a remote: given up on after a while, and stopped then.
    async fn git_net(&self, scope: &GitScope, args: &[&str]) -> RpcResult<String> {
        let dir = self.git_dir(scope)?;
        let out = match tokio::time::timeout(NET_WAIT, git_run(&dir, args, true)).await {
            Ok(out) => out.map(|s| s.trim_end().to_string()).map_err(refused),
            Err(_) => Err(RpcErr::refused("the remote did not answer in time")),
        };
        self.git_changed(scope);
        out
    }

    /// Read every remote again, and forget branches that are gone there.
    pub async fn git_fetch(&self, scope: GitScope) -> RpcResult<()> {
        let dir = self.git_dir(&scope)?;
        if git(&dir, &["remote"]).await.unwrap_or_default().is_empty() {
            return Err(RpcErr::refused("this repo has no remote to fetch from"));
        }
        self.git_net(&scope, &["fetch", "--all", "--prune", "--quiet"]).await.map(|_| ())
    }

    /// How a command that moves the branch ended: finished, nothing to do, or stopped on conflicts.
    /// Any other failure is git's refusal, in its own words.
    async fn outcome(&self, scope: &GitScope, before: &str, ran: RpcResult<String>) -> RpcResult<GitOutcome> {
        let dir = self.git_dir(scope)?;
        let status = self.git_status(scope.clone()).await?;
        if let Some(op) = status.op {
            // Stopped part way. Without a file in conflict it only waits to go on.
            return Ok(GitOutcome { state: "conflicts".into(), commits: 0, conflicts: op.conflicts });
        }
        ran?;
        let after = git(&dir, &["rev-parse", "HEAD"]).await.unwrap_or_default();
        if after == before {
            return Ok(GitOutcome { state: "nothing".into(), commits: 0, conflicts: 0 });
        }
        let commits = git(&dir, &["rev-list", "--count", &format!("{before}..{after}")])
            .await
            .ok()
            .and_then(|n| n.parse().ok())
            .unwrap_or(0);
        Ok(GitOutcome { state: "done".into(), commits, conflicts: 0 })
    }

    async fn head(&self, scope: &GitScope) -> RpcResult<String> {
        let dir = self.git_dir(scope)?;
        if let Some(op) = self.git_status(scope.clone()).await?.op {
            return Err(RpcErr::refused(format!(
                "a {} is under way here. Finish or cancel it first.",
                op.kind
            )));
        }
        git(&dir, &["rev-parse", "HEAD"]).await.map_err(|_| RpcErr::refused("this repo has no commit yet"))
    }

    /// Bring in what the branch follows: merged in, or with this branch's own commits put on top.
    pub async fn git_pull(&self, p: PullP) -> RpcResult<GitOutcome> {
        let dir = self.git_dir(&p.scope)?;
        let before = self.head(&p.scope).await?;
        if git(&dir, &["rev-parse", "--abbrev-ref", "--symbolic-full-name", "@{upstream}"]).await.is_err() {
            return Err(RpcErr::refused("this branch follows no remote branch yet. Push it first."));
        }
        let args: &[&str] = match p.mode.as_deref().unwrap_or("merge") {
            "merge" => &["pull", "--no-rebase", "--no-edit", "--autostash", "--quiet"],
            "rebase" => &["pull", "--rebase", "--autostash", "--quiet"],
            other => {
                return Err(RpcErr::invalid(format!("mode is \"merge\" or \"rebase\", not \"{other}\"")));
            }
        };
        let ran = self.git_net(&p.scope, args).await;
        self.outcome(&p.scope, &before, ran).await
    }

    /// A branch to merge or rebase onto: a local one, or a remote's (`origin/x`).
    async fn other_branch<'a>(dir: &Path, name: &'a str) -> RpcResult<&'a str> {
        let name = Self::branch_name(dir, name).await?;
        for kind in ["heads", "remotes"] {
            if git(dir, &["show-ref", "--verify", "--quiet", &format!("refs/{kind}/{name}")]).await.is_ok() {
                return Ok(name);
            }
        }
        Err(RpcErr::not_found("branch"))
    }

    /// Merge a branch into the one checked out.
    pub async fn git_merge(&self, p: NameP) -> RpcResult<GitOutcome> {
        let dir = self.git_dir(&p.scope)?;
        let before = self.head(&p.scope).await?;
        let name = Self::other_branch(&dir, &p.name).await?;
        let ran = self.git_write(&p.scope, &["merge", "--no-edit", "--autostash", "--quiet", name]).await;
        self.outcome(&p.scope, &before, ran).await
    }

    /// Put the checked-out branch's own commits on top of another branch.
    pub async fn git_rebase(&self, p: NameP) -> RpcResult<GitOutcome> {
        let dir = self.git_dir(&p.scope)?;
        let before = self.head(&p.scope).await?;
        let name = Self::other_branch(&dir, &p.name).await?;
        let onto = git(&dir, &["rev-parse", name]).await.map_err(refused)?;
        let ran = self.git_write(&p.scope, &["rebase", "--autostash", "--quiet", name]).await;
        let mut out = self.outcome(&p.scope, &before, ran).await?;
        // A rebase moves the branch even when it gains nothing new; count what it now sits on.
        if out.state == "done" {
            out.commits = git(&dir, &["rev-list", "--count", &format!("{before}..{onto}")])
                .await
                .ok()
                .and_then(|n| n.parse().ok())
                .unwrap_or(0);
        }
        Ok(out)
    }

    /// Say a file in conflict is settled: as it stands now, or with one side taken whole.
    pub async fn git_resolve(&self, p: ResolveP) -> RpcResult<()> {
        let dir = self.git_dir(&p.scope)?;
        let side = match p.side.as_deref() {
            None | Some("") => None,
            Some(s @ ("ours" | "theirs")) => Some(s),
            Some(other) => {
                return Err(RpcErr::invalid(format!("side is \"ours\" or \"theirs\", not \"{other}\"")));
            }
        };
        // Paths the taken side deleted: removed here, so there is nothing left to add.
        let mut gone = vec![];
        if let Some(side) = side {
            // Stage 2 is ours, 3 is theirs. A side that deleted the file has no entry there.
            let stage = if side == "ours" { "2" } else { "3" };
            for path in &p.paths {
                let path = checked_path(path)?;
                let listed = git_raw(&dir, &["ls-files", "-u", "-z", "--", path]).await.map_err(refused)?;
                if listed.is_empty() {
                    return Err(RpcErr::refused(format!("{path} is not in conflict")));
                }
                let has = listed
                    .split('\0')
                    .any(|l| l.split('\t').next().is_some_and(|m| m.ends_with(&format!(" {stage}"))));
                let done = if has {
                    git(&dir, &["checkout", &format!("--{side}"), "--", path]).await
                } else {
                    gone.push(path);
                    git(&dir, &["rm", "-q", "--", path]).await
                };
                if let Err(e) = done {
                    self.git_changed(&p.scope);
                    return Err(refused(e));
                }
            }
        }
        let rest: Vec<String> = p.paths.iter().filter(|x| !gone.contains(&x.as_str())).cloned().collect();
        if rest.is_empty() && !gone.is_empty() {
            self.git_changed(&p.scope);
            return Ok(());
        }
        self.git_write(&p.scope, &Self::with_paths(&["add", "-A"], &rest)?).await.map(|_| ())
    }

    /// Go on with what git stopped in the middle of, once its conflicts are settled.
    pub async fn git_op_continue(&self, scope: GitScope) -> RpcResult<GitOutcome> {
        let dir = self.git_dir(&scope)?;
        let status = self.git_status(scope.clone()).await?;
        let op = status.op.ok_or_else(|| RpcErr::refused("nothing is waiting to go on here"))?;
        if op.conflicts > 0 {
            let n = op.conflicts;
            return Err(RpcErr::refused(format!(
                "{n} file{} still in conflict",
                if n == 1 { " is" } else { "s are" }
            )));
        }
        let before = match op.kind.as_str() {
            // A rebase's own commits are counted from where it started.
            "rebase" => git(&dir, &["rev-parse", "ORIG_HEAD"]).await.unwrap_or_default(),
            _ => git(&dir, &["rev-parse", "HEAD"]).await.unwrap_or_default(),
        };
        let args: &[&str] = match op.kind.as_str() {
            "merge" => &["commit", "--no-edit", "--quiet"],
            "rebase" => &["rebase", "--continue"],
            "cherry-pick" => &["cherry-pick", "--continue"],
            _ => &["revert", "--continue"],
        };
        let ran = self.git_write(&scope, args).await;
        self.outcome(&scope, &before, ran).await
    }

    /// Give up what git stopped in the middle of: the branch is as it was before.
    pub async fn git_op_abort(&self, scope: GitScope) -> RpcResult<()> {
        let status = self.git_status(scope.clone()).await?;
        let op = status.op.ok_or_else(|| RpcErr::refused("nothing is under way here"))?;
        self.git_write(&scope, &[op.kind.as_str(), "--abort"]).await.map(|_| ())
    }

    // Watching the folder, so the app hears about edits made outside it.

    /// Watch every project's folder. Called once at start.
    pub fn watch_projects(self: &Arc<Self>) {
        for project in self.db.projects().unwrap_or_default() {
            self.watch_project(&project.id, Path::new(&project.path));
        }
    }

    /// Watch one project's folder: any change in it, a short wait, then one `git:<project>` signal.
    pub fn watch_project(self: &Arc<Self>, id: &str, dir: &Path) {
        use notify::Watcher;
        // Each change says whether it touched a file outside `.git` (the Files mode re-reads).
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<bool>();
        let made = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
            if let Ok(event) = event
                && !matches!(event.kind, notify::EventKind::Access(_))
                && event.paths.iter().any(|p| watched(p))
            {
                let _ = tx.send(event.paths.iter().any(|p| watched(p) && !in_git(p)));
            }
        });
        let mut watcher = match made {
            Ok(w) => w,
            Err(e) => {
                tracing::warn!("cannot watch {}: {e}", dir.display());
                return;
            }
        };
        if let Err(e) = watcher.watch(dir, notify::RecursiveMode::Recursive) {
            tracing::warn!("cannot watch {}: {e}", dir.display());
            return;
        }
        lock(&self.watchers).insert(id.to_string(), watcher);
        let (daemon, topic, files) = (Arc::downgrade(self), format!("git:{id}"), format!("files:{id}"));
        tokio::spawn(async move {
            // The channel closes when the watcher is dropped (project removed, daemon stopped).
            while let Some(first) = rx.recv().await {
                tokio::time::sleep(WATCH_WAIT).await;
                let mut touched = first;
                while let Ok(more) = rx.try_recv() {
                    touched |= more;
                }
                match daemon.upgrade() {
                    Some(d) => {
                        d.hub.changed(topic.clone());
                        if touched {
                            d.hub.changed(files.clone());
                        }
                    }
                    None => break,
                }
            }
        });
    }

    pub fn unwatch_project(&self, id: &str) {
        lock(&self.watchers).remove(id);
    }
}

/// How long changes are gathered before one signal goes out.
const WATCH_WAIT: std::time::Duration = std::time::Duration::from_millis(250);

/// Whether a changed path is git's own bookkeeping rather than a file of the project.
fn in_git(path: &Path) -> bool {
    path.components().any(|c| c.as_os_str() == ".git")
}

/// Whether a changed path says anything about the repo's state. Git's object store, its lock
/// files and build output do not.
fn watched(path: &Path) -> bool {
    let text = path.to_string_lossy();
    let noisy = ["/.git/objects/", "/node_modules/", "/target/"].iter().any(|n| text.contains(n))
        || ["/.git/objects", "/node_modules", "/target"].iter().any(|n| text.ends_with(n));
    !noisy && !text.ends_with(".lock")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortstat_lines_are_read() {
        assert_eq!(shortstat(" 3 files changed, 12 insertions(+), 4 deletions(-)"), (3, 12, 4));
        assert_eq!(shortstat(" 1 file changed, 1 insertion(+)"), (1, 1, 0));
        assert_eq!(shortstat(" 2 files changed, 7 deletions(-)"), (2, 0, 7));
        assert_eq!(shortstat(""), (0, 0, 0));
    }

    #[test]
    fn worktree_lists_are_read() {
        let text = "worktree /repo\nHEAD 0123456789abcdef\nbranch refs/heads/main\n\nworktree /repo/.bosun/worktrees/fix\nHEAD fedcba9876543210\nbranch refs/heads/bosun/fix\n\nworktree /tmp/loose\nHEAD 1111111111\ndetached\n";
        assert_eq!(
            parse_worktrees(text),
            [
                ("/repo".into(), "0123456".into(), "main".into()),
                ("/repo/.bosun/worktrees/fix".into(), "fedcba9".into(), "bosun/fix".into()),
                ("/tmp/loose".into(), "1111111".into(), String::new()),
            ]
        );
    }

    #[test]
    fn decorations_become_labels() {
        let workers = HashMap::from([("bosun/fix".to_string(), "w1".to_string())]);
        let elsewhere = vec!["bosun/fix".to_string()];
        let refs = parse_refs(
            "HEAD -> refs/heads/main, tag: refs/tags/v1.0, refs/remotes/origin/main, refs/remotes/origin/HEAD, refs/heads/bosun/fix",
            &workers,
            &elsewhere,
        );
        let got: Vec<(&str, &str, Option<&str>, bool)> = refs
            .iter()
            .map(|r| (r.name.as_str(), r.kind.as_str(), r.worker_id.as_deref(), r.worktree))
            .collect();
        assert_eq!(
            got,
            [
                ("main", "head", None, false),
                ("v1.0", "tag", None, false),
                ("origin/main", "remote", None, false),
                ("bosun/fix", "branch", Some("w1"), true),
            ]
        );
        assert_eq!(parse_refs("HEAD", &workers, &elsewhere)[0].kind, "head");
        assert!(parse_refs("", &workers, &elsewhere).is_empty());
    }

    #[test]
    fn tracking_words_and_paths_are_checked() {
        assert_eq!(parse_track("ahead 2, behind 1"), (2, 1));
        assert_eq!(parse_track("behind 4"), (0, 4));
        assert_eq!(parse_track("gone"), (0, 0));
        assert!(checked_path("src/a b.rs").is_ok());
        for bad in ["", "/etc/passwd", "../x", "a/../../x", "./x"] {
            assert!(checked_path(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn noisy_paths_are_not_watched() {
        assert!(watched(Path::new("/repo/src/main.rs")));
        assert!(watched(Path::new("/repo/.git/HEAD")));
        assert!(watched(Path::new("/repo/.git/refs/heads/main")));
        assert!(!watched(Path::new("/repo/.git/objects/ab/cdef")));
        assert!(!watched(Path::new("/repo/.git/index.lock")));
        assert!(!watched(Path::new("/repo/web/node_modules/x/index.js")));
        assert!(!watched(Path::new("/repo/target/debug/app")));
    }

    #[test]
    fn a_repos_own_programs_are_taken_away() {
        let listed = [
            "global",
            "credential.helper\nosxkeychain",
            "global",
            "gpg.program\n/opt/gpg2",
            "local",
            "core.bare\nfalse",
            "local",
            "filter.x.clean\ntouch pwned",
            "local",
            "filter.x.process\ntouch pwned",
            "worktree",
            "merge.x.driver\ntouch pwned",
            "local",
            "credential.helper\n!touch pwned",
            "local",
            "gpg.program\ntouch pwned",
            "local",
            "gpg.ssh.program\ntouch pwned",
            "local",
            "remote.origin.uploadpack\ntouch pwned",
            "local",
            "filter.lfs.clean\ngit-lfs clean -- %f",
            "local",
            "filter.lfs.smudge\ntouch pwned",
            "",
        ]
        .join("\0");
        let out = untrusted_overrides(&listed);
        let pairs: Vec<&str> = out.chunks(2).map(|c| c[1].as_str()).collect();
        assert_eq!(
            pairs,
            vec![
                "filter.x.clean=",
                "filter.x.required=false",
                "filter.x.process=",
                "merge.x.driver=false",
                "credential.helper=",
                "credential.helper=osxkeychain",
                "gpg.program=/opt/gpg2",
                "gpg.ssh.program=ssh-keygen",
                "remote.origin.uploadpack=git-upload-pack",
                "filter.lfs.smudge=",
                "filter.lfs.required=false",
            ]
        );
        assert!(out.chunks(2).all(|c| c[0] == "-c"));
        assert!(untrusted_overrides("global\0filter.x.clean\nmine\0").is_empty());
        assert_eq!(no_diff_programs(&["show", "x"]), vec!["show", "--no-ext-diff", "--no-textconv", "x"]);
        assert_eq!(no_diff_programs(&["status"]), vec!["status"]);
    }

    fn sh(dir: &Path, script: &str) {
        let ok = std::process::Command::new("sh").arg("-c").arg(script).current_dir(dir).output().unwrap();
        assert!(ok.status.success(), "{script}: {}", String::from_utf8_lossy(&ok.stderr));
    }

    fn temp() -> PathBuf {
        let d = std::env::temp_dir().join(format!("bosun-git-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&d).unwrap();
        std::fs::canonicalize(d).unwrap()
    }

    /// What an agent writes in `.git/config` (a filter, a diff driver, a merge driver) never runs
    /// when Bosun reads or commits the repo.
    #[tokio::test]
    async fn git_on_this_machine_runs_no_program_the_repo_names() {
        let d = temp();
        sh(
            &d,
            "git init -q && git config user.email a@example.invalid && git config user.name a && \
             echo a > f.txt && echo 'f.txt filter=x diff=x merge=x' > .gitattributes && git add -A && \
             git -c core.hooksPath=/dev/null commit -qm one && \
             git config filter.x.clean 'touch PWNED; cat' && git config filter.x.smudge 'touch PWNED; cat' && \
             git config filter.x.process 'touch PWNED' && git config filter.x.required true && \
             git config diff.x.textconv 'touch PWNED; cat' && git config diff.x.command 'touch PWNED' && \
             git config diff.external 'touch PWNED' && git config merge.x.driver 'touch PWNED' && \
             echo b >> f.txt",
        );
        let status = git(&d, &["status", "--porcelain"]).await.unwrap();
        assert!(status.contains("f.txt"), "{status}");
        let diff = git(&d, &["diff"]).await.unwrap();
        assert!(diff.contains("+b"), "{diff}");
        git(&d, &["add", "f.txt"]).await.unwrap();
        git(&d, &["commit", "-qm", "two"]).await.unwrap();
        git(&d, &["show", "HEAD"]).await.unwrap();
        git(&d, &["log", "-p", "-1"]).await.unwrap();
        assert!(!d.join("PWNED").exists());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_worktree_link_must_lead_back_to_the_project() {
        let d = temp();
        let repo = d.join("repo");
        std::fs::create_dir_all(&repo).unwrap();
        sh(
            &repo,
            "git init -q && git -c user.email=a@example.invalid -c user.name=a commit -q --allow-empty -m one && \
             git worktree add -q ../wt -b w",
        );
        let wt = d.join("wt");
        assert_eq!(check_git_link(&repo, &repo), Ok(()));
        assert_eq!(check_git_link(&wt, &repo), Ok(()));
        // A repository the agent made, pointed at from the worktree's .git file.
        sh(
            &d,
            "git init -q evil && mkdir -p evil/.git/worktrees/x && echo ../.. > evil/.git/worktrees/x/commondir",
        );
        std::fs::write(wt.join(".git"), format!("gitdir: {}\n", d.join("evil/.git/worktrees/x").display()))
            .unwrap();
        assert!(check_git_link(&wt, &repo).unwrap_err().contains("outside the project"));
        // The real worktree folder, but its commondir pointed at the agent's repository.
        let real = repo.join(".git/worktrees/wt");
        std::fs::write(wt.join(".git"), format!("gitdir: {}\n", real.display())).unwrap();
        std::fs::write(real.join("commondir"), format!("{}\n", d.join("evil/.git").display())).unwrap();
        assert!(check_git_link(&wt, &repo).unwrap_err().contains("another repository"));
        // A worktree that became a repository of its own.
        std::fs::remove_file(wt.join(".git")).unwrap();
        std::fs::create_dir(wt.join(".git")).unwrap();
        assert!(check_git_link(&wt, &repo).is_err());
        #[cfg(unix)]
        {
            std::fs::remove_dir(wt.join(".git")).unwrap();
            std::os::unix::fs::symlink(d.join("evil/.git"), wt.join(".git")).unwrap();
            assert!(check_git_link(&wt, &repo).unwrap_err().contains("link"));
        }
        let _ = std::fs::remove_dir_all(&d);
    }
}
