//! Bringing skills into the library: from a folder, a zip, a GitHub link to a skill folder, or
//! the owner's `~/.claude/skills`. A source may hold one skill (a folder with SKILL.md) or several
//! (a folder of such folders).
//!
//! Archives are checked before anything is unpacked: every entry must be a plain file or folder
//! with a path that stays inside (no `..`, nothing absolute, no links), and the whole must be small.
//! What is unpacked is checked again. A folder is copied file by file; links in it are left out.

use std::path::{Path, PathBuf};

use bosun_proto::{LibraryImport, LibraryItem};
use tokio::process::Command;

use crate::Daemon;
use crate::db::new_id;
use crate::error::{RpcErr, RpcResult};
use crate::library::{MAX_SKILL_BYTES, MAX_SKILL_FILES, MAX_SKILL_MD, describe, safe_rel, slug};

/// Largest archive Bosun downloads or opens, and the most it may unpack to.
const MAX_ARCHIVE: u64 = 50 << 20;

/// A GitHub link to a skill folder: owner, repo, ref (if named) and the path in the repo.
#[derive(Debug, PartialEq)]
pub struct GithubRef {
    pub owner: String,
    pub repo: String,
    pub git_ref: Option<String>,
    pub path: String,
}

pub fn parse_github(url: &str) -> RpcResult<GithubRef> {
    let bad =
        || RpcErr::invalid("a GitHub link looks like https://github.com/owner/repo/tree/main/path/to/skill");
    let rest = url.trim().strip_prefix("https://github.com/").ok_or_else(bad)?;
    let rest = rest.split(['?', '#']).next().unwrap_or("").trim_end_matches('/');
    let parts: Vec<&str> = rest.split('/').collect();
    let plain = |s: &str| {
        !s.is_empty()
            && s != "."
            && s != ".."
            && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
    };
    if parts.len() < 2 || !plain(parts[0]) || !plain(parts[1]) {
        return Err(bad());
    }
    let repo = parts[1].trim_end_matches(".git").to_string();
    let (git_ref, path) = match parts.get(2) {
        None => (None, String::new()),
        Some(&"tree") | Some(&"blob") => {
            let r = parts.get(3).filter(|r| plain(r)).ok_or_else(bad)?;
            let mut path: Vec<&str> = parts[4..].to_vec();
            // A link to the SKILL.md itself means its folder.
            if parts[2] == "blob" && path.last().is_some_and(|l| l.eq_ignore_ascii_case("SKILL.md")) {
                path.pop();
            }
            (Some(r.to_string()), path.join("/"))
        }
        _ => return Err(bad()),
    };
    if !path.is_empty() {
        safe_rel(&path)?;
    }
    Ok(GithubRef { owner: parts[0].into(), repo, git_ref, path })
}

/// One entry of an archive's list, as a path inside it. Folders end in `/`.
fn entry_ok(name: &str) -> bool {
    let name = name.trim_end_matches('/');
    name.is_empty() || safe_rel(name).is_ok()
}

async fn run(cmd: &mut Command) -> RpcResult<String> {
    let out = cmd.output().await.map_err(|e| RpcErr::invalid(format!("could not open it: {e}")))?;
    if !out.status.success() {
        return Err(RpcErr::invalid(format!(
            "could not open it: {}",
            String::from_utf8_lossy(&out.stderr).lines().last().unwrap_or("")
        )));
    }
    Ok(String::from_utf8_lossy(&out.stdout).to_string())
}

/// Every file under `dir`, refusing links and anything too big or too many.
fn check_tree(dir: &Path) -> RpcResult<()> {
    let (mut files, mut bytes) = (0usize, 0u64);
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d)?.flatten() {
            let t = e.file_type()?;
            if t.is_symlink() {
                return Err(RpcErr::invalid("it holds a link, which a skill may not"));
            } else if t.is_dir() {
                stack.push(e.path());
            } else {
                files += 1;
                bytes += e.metadata()?.len();
            }
        }
    }
    if bytes > MAX_ARCHIVE || files > 5_000 {
        return Err(RpcErr::invalid("it is too big"));
    }
    Ok(())
}

/// The folders under `root` that are skills: `root` itself when it has SKILL.md, else each folder
/// in it that has one (links to folders followed only at this level, as `~/.claude/skills` has).
fn skill_dirs(root: &Path) -> Vec<PathBuf> {
    if root.join("SKILL.md").is_file() {
        return vec![root.to_path_buf()];
    }
    let mut out: Vec<PathBuf> = std::fs::read_dir(root)
        .map(|rd| rd.flatten().map(|e| e.path()).filter(|p| p.join("SKILL.md").is_file()).collect())
        .unwrap_or_default();
    out.sort();
    out
}

impl Daemon {
    /// Import skills from a folder, a `.zip`, a GitHub link, or "claude" (`~/.claude/skills`).
    pub async fn library_skill_import(&self, source: &str) -> RpcResult<LibraryImport> {
        let source = source.trim();
        let tmp = self.config.home.join("tmp").join(new_id("import"));
        let result = self.import_inner(source, &tmp).await;
        let _ = std::fs::remove_dir_all(&tmp);
        result
    }

    async fn import_inner(&self, source: &str, tmp: &Path) -> RpcResult<LibraryImport> {
        let root = if source == "claude" || source == "~/.claude/skills" {
            let dir = self
                .config
                .claude_config_dir
                .clone()
                .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".claude")))
                .unwrap_or_default()
                .join("skills");
            if !dir.is_dir() {
                return Err(RpcErr::invalid(format!("there is no {}", dir.display())));
            }
            dir
        } else if source.starts_with("https://") {
            let gh = parse_github(source)?;
            std::fs::create_dir_all(tmp)?;
            let archive = tmp.join("repo.tar.gz");
            self.download_github(&gh, &archive).await?;
            let out = tmp.join("out");
            std::fs::create_dir_all(&out)?;
            untar(&archive, &out, &gh.path).await?
        } else {
            let path = PathBuf::from(crate::ops::expand_home(source));
            if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("zip")) && path.is_file() {
                std::fs::create_dir_all(tmp)?;
                let out = tmp.join("out");
                std::fs::create_dir_all(&out)?;
                unzip(&path, &out).await?;
                // A zip of one folder: look inside it.
                let inner: Vec<PathBuf> = std::fs::read_dir(&out)?
                    .flatten()
                    .map(|e| e.path())
                    .filter(|p| !p.ends_with("__MACOSX"))
                    .collect();
                match inner.as_slice() {
                    [one] if one.is_dir() && !out.join("SKILL.md").exists() => one.clone(),
                    _ => out,
                }
            } else if path.is_dir() {
                path
            } else {
                return Err(RpcErr::invalid(format!("no folder or .zip at {source}")));
            }
        };
        let dirs = skill_dirs(&root);
        if dirs.is_empty() {
            return Err(RpcErr::invalid("no SKILL.md there: a skill is a folder with a SKILL.md in it"));
        }
        let mut out = LibraryImport { added: vec![], skipped: vec![] };
        for dir in dirs {
            let label = dir.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
            match self.import_one(&dir) {
                Ok(Some(item)) => out.added.push(item),
                Ok(None) => out.skipped.push(format!("{label}: already in the library")),
                Err(e) => out.skipped.push(format!("{label}: {}", e.message)),
            }
        }
        self.hub.changed("library");
        Ok(out)
    }

    /// Copy one skill folder in. `None` when the library has it already, word for word.
    fn import_one(&self, src: &Path) -> RpcResult<Option<LibraryItem>> {
        let src = std::fs::canonicalize(src)?;
        let text = std::fs::read_to_string(src.join("SKILL.md"))
            .map_err(|_| RpcErr::invalid("its SKILL.md cannot be read"))?;
        if text.len() > MAX_SKILL_MD {
            return Err(RpcErr::invalid("its SKILL.md is too long"));
        }
        // The files beside it, links left out.
        let mut files: Vec<(PathBuf, PathBuf)> = vec![];
        let mut bytes = 0u64;
        let mut stack = vec![src.clone()];
        while let Some(d) = stack.pop() {
            for e in std::fs::read_dir(&d)?.flatten() {
                let t = e.file_type()?;
                let p = e.path();
                let rel = p.strip_prefix(&src).map(Path::to_path_buf).unwrap_or_default();
                if t.is_dir() {
                    if rel.file_name().is_some_and(|n| n == ".git") {
                        continue;
                    }
                    stack.push(p);
                } else if t.is_file() {
                    bytes += e.metadata()?.len();
                    files.push((p, rel));
                }
                if files.len() > MAX_SKILL_FILES || bytes > MAX_SKILL_BYTES {
                    return Err(RpcErr::invalid("too big for a skill (5 MB and 200 files at most)"));
                }
            }
        }
        let folder_name = src.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        let (name, _) = describe(&text, &folder_name);
        let existing = self.library_items()?;
        for i in existing.iter().filter(|i| i.kind == "skill" && i.source == "library") {
            if std::fs::read_to_string(PathBuf::from(&i.path).join("SKILL.md")).is_ok_and(|t| t == text) {
                return Ok(None);
            }
        }
        let taken: std::collections::HashSet<String> =
            self.db.lib_rows()?.into_iter().filter(|r| r.kind == "skill").map(|r| r.name).collect();
        let base = slug(&name);
        let mut name = base.clone();
        let mut n = 2;
        while taken.contains(&name) || self.skill_folder(&name).exists() {
            name = format!("{base}-{n}");
            n += 1;
        }
        let to = self.skill_folder(&name);
        let made = (|| -> RpcResult<()> {
            for (from, rel) in &files {
                let dest = to.join(rel);
                if let Some(parent) = dest.parent() {
                    std::fs::create_dir_all(parent)?;
                }
                std::fs::copy(from, dest)?;
            }
            Ok(())
        })();
        if let Err(e) = made {
            let _ = std::fs::remove_dir_all(&to);
            return Err(e);
        }
        let id = new_id("skill");
        self.db.lib_insert(&id, "skill", &name, "none", None, self.now())?;
        self.library_item(&id).map(Some)
    }

    async fn download_github(&self, gh: &GithubRef, to: &Path) -> RpcResult<()> {
        let url = format!(
            "{}/repos/{}/{}/tarball{}",
            self.config.github_api.trim_end_matches('/'),
            gh.owner,
            gh.repo,
            gh.git_ref.as_ref().map(|r| format!("/{r}")).unwrap_or_default()
        );
        let client = reqwest::Client::builder()
            .user_agent(format!("bosun/{}", crate::VERSION))
            .timeout(std::time::Duration::from_secs(120))
            .build()
            .map_err(|e| RpcErr::invalid(e.to_string()))?;
        let mut res = client
            .get(&url)
            .send()
            .await
            .map_err(|e| RpcErr::invalid(format!("could not reach GitHub: {}", e.without_url())))?;
        if !res.status().is_success() {
            return Err(RpcErr::invalid(format!(
                "GitHub answered {} for {}/{} (is it public, and the branch right?)",
                res.status(),
                gh.owner,
                gh.repo
            )));
        }
        let mut body = Vec::new();
        while let Some(chunk) = res.chunk().await.map_err(|e| RpcErr::invalid(e.to_string()))? {
            body.extend_from_slice(&chunk);
            if body.len() as u64 > MAX_ARCHIVE {
                return Err(RpcErr::invalid("that repository is too big to download (50 MB at most)"));
            }
        }
        std::fs::write(to, body)?;
        Ok(())
    }
}

/// Unpack `sub` (a path inside the repo) of a GitHub tarball into `out`; the folder it ends up in.
pub async fn untar(archive: &Path, out: &Path, sub: &str) -> RpcResult<PathBuf> {
    let names = run(Command::new("tar").arg("-tzf").arg(archive)).await?;
    let listing = run(Command::new("tar").arg("-tvzf").arg(archive)).await?;
    let mut top: Option<String> = None;
    for name in names.lines().filter(|l| !l.is_empty()) {
        if !entry_ok(name) {
            return Err(RpcErr::invalid(format!(
                "refused: the archive has a path outside its folder ({name})"
            )));
        }
        let first = name.split('/').next().unwrap_or("").to_string();
        match &top {
            None => top = Some(first),
            Some(t) if *t != first => return Err(RpcErr::invalid("refused: not one repository folder")),
            _ => {}
        }
    }
    for line in listing.lines().filter(|l| !l.is_empty()) {
        if !line.starts_with(['-', 'd']) {
            return Err(RpcErr::invalid("refused: the archive holds links or special files"));
        }
    }
    let top = top.ok_or_else(|| RpcErr::invalid("the archive is empty"))?;
    let wanted = if sub.is_empty() { top.clone() } else { format!("{top}/{sub}") };
    run(Command::new("tar").arg("-xzf").arg(archive).arg("-C").arg(out).arg(&wanted)).await?;
    check_tree(out)?;
    let dir = out.join(&wanted);
    if !dir.is_dir() {
        return Err(RpcErr::invalid(format!("no folder {sub} in that repository")));
    }
    Ok(dir)
}

/// Unpack a zip into `out`, after checking every entry.
pub async fn unzip(archive: &Path, out: &Path) -> RpcResult<()> {
    if std::fs::metadata(archive)?.len() > MAX_ARCHIVE {
        return Err(RpcErr::invalid("that zip is too big (50 MB at most)"));
    }
    let names = run(Command::new("unzip").arg("-Z1").arg(archive)).await?;
    for name in names.lines().filter(|l| !l.is_empty()) {
        if !entry_ok(name) {
            return Err(RpcErr::invalid(format!("refused: the zip has a path outside its folder ({name})")));
        }
    }
    // `zipinfo -l`: what each entry unpacks to, and its kind (links start with `l`).
    let info = run(Command::new("unzip").arg("-Z").arg("-l").arg(archive)).await?;
    let mut total = 0u64;
    for line in info.lines() {
        let cols: Vec<&str> = line.split_whitespace().collect();
        if cols.len() >= 9 && cols[0].len() == 10 {
            if !cols[0].starts_with(['-', 'd']) {
                return Err(RpcErr::invalid("refused: the zip holds links or special files"));
            }
            total += cols[3].parse::<u64>().unwrap_or(0);
        }
    }
    if total > MAX_ARCHIVE {
        return Err(RpcErr::invalid("that zip unpacks to too much (50 MB at most)"));
    }
    run(Command::new("unzip").arg("-qq").arg("-o").arg(archive).arg("-d").arg(out)).await?;
    check_tree(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn github_links() {
        let g = parse_github("https://github.com/anthropics/skills/tree/main/skills/pdf").unwrap();
        assert_eq!(
            g,
            GithubRef {
                owner: "anthropics".into(),
                repo: "skills".into(),
                git_ref: Some("main".into()),
                path: "skills/pdf".into()
            }
        );
        let g = parse_github("https://github.com/a/b/blob/v1/x/SKILL.md").unwrap();
        assert_eq!((g.git_ref.as_deref(), g.path.as_str()), (Some("v1"), "x"));
        assert_eq!(parse_github("https://github.com/a/b.git").unwrap().path, "");
        for bad in [
            "http://github.com/a/b",
            "https://github.com/a",
            "https://github.com/a/b/tree/main/../x",
            "https://github.com/a/b/tree/..",
            "https://github.com/a/b/issues/1",
            "https://evil.com/a/b",
        ] {
            assert!(parse_github(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn archive_entries_stay_inside() {
        assert!(entry_ok("skill/SKILL.md") && entry_ok("skill/") && entry_ok("a/b/c.py"));
        assert!(!entry_ok("../x") && !entry_ok("/etc/passwd") && !entry_ok("a/../../x"));
    }
}
