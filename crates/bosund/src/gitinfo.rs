//! Reading a project's git state for the app: branch, sync with its upstream, changed files and
//! worktrees. Everything here only reads; nothing writes to a repo.

use std::path::Path;

use bosun_proto::{ProjectStatus, Worktree};

use crate::Daemon;
use crate::error::RpcResult;

/// Run git in a folder. `Err` carries git's own words.
pub async fn git(dir: &Path, args: &[&str]) -> Result<String, String> {
    let out = tokio::process::Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        // Never wait for a password or an editor.
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .stdin(std::process::Stdio::null())
        .output()
        .await
        .map_err(|e| format!("git did not run: {e}"))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).trim_end().to_string())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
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
    let mut rows = vec![];
    let (mut path, mut head, mut branch) = (String::new(), String::new(), String::new());
    for line in text.lines().chain(std::iter::once("")) {
        if let Some(p) = line.strip_prefix("worktree ") {
            path = p.to_string();
        } else if let Some(h) = line.strip_prefix("HEAD ") {
            head = h.chars().take(7).collect();
        } else if let Some(b) = line.strip_prefix("branch ") {
            branch = b.strip_prefix("refs/heads/").unwrap_or(b).to_string();
        } else if line.is_empty() && !path.is_empty() {
            rows.push((std::mem::take(&mut path), std::mem::take(&mut head), std::mem::take(&mut branch)));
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
        for (path, head, wt_branch) in parse_worktrees(&listed) {
            let at = Path::new(&path);
            if !at.is_dir() {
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
}
