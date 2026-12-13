//! Values the app offers so the owner picks instead of typing: git repos on this host, a project's
//! setup script, env files and run commands, the tools a bot can be given rules for, the agents'
//! sign-in folders, and GitHub repositories. Everything here only reads.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};

use bosun_proto::{ProjectSuggestions, RepoChoice, RunCommand};
use serde_json::Value;

use crate::Daemon;
use crate::error::RpcResult;

fn home_dir() -> PathBuf {
    std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default()
}

/// Folders people keep code in, under the home folder.
const CODE_DIRS: &[&str] = &[
    "code",
    "Code",
    "projects",
    "Projects",
    "PROJECTS",
    "dev",
    "Dev",
    "src",
    "Developer",
    "repos",
    "work",
    "git",
    "GitHub",
    "Documents/GitHub",
    "Sites",
    "workspace",
];

/// Claude Code's own tools, which approval rules name.
const AGENT_TOOLS: &[(&str, &str)] = &[
    ("Bash", "Run shell commands"),
    ("Edit", "Change a file"),
    ("Write", "Write a whole file"),
    ("MultiEdit", "Several changes to a file"),
    ("Read", "Read a file"),
    ("Glob", "Find files by name"),
    ("Grep", "Search inside files"),
    ("WebFetch", "Open a web page"),
    ("WebSearch", "Search the web"),
    ("NotebookEdit", "Change a notebook"),
    ("Task", "Start a helper agent"),
];

fn modified(p: &Path) -> i64 {
    std::fs::metadata(p)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// Git repos up to two levels under each code folder (and the home folder's own children),
/// newest first.
fn find_repos(home: &Path, taken: &BTreeSet<PathBuf>) -> Vec<RepoChoice> {
    // The folders as they are really named: on macOS `~/projects` also opens `~/PROJECTS`.
    let wanted: BTreeSet<String> = CODE_DIRS.iter().map(|d| d.to_lowercase()).collect();
    let mut roots: Vec<PathBuf> = std::fs::read_dir(home)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| wanted.contains(&e.file_name().to_string_lossy().to_lowercase()) && e.path().is_dir())
        .map(|e| e.path())
        .collect();
    for nested in CODE_DIRS.iter().filter(|d| d.contains('/')) {
        let p = home.join(nested);
        if p.is_dir() {
            roots.push(p);
        }
    }
    roots.push(home.to_path_buf());
    let mut seen = BTreeSet::new();
    let mut out = vec![];
    let mut look = |dir: &Path, out: &mut Vec<RepoChoice>| {
        let Ok(canon) = dir.canonicalize() else { return };
        if !seen.insert(canon.clone()) || !dir.join(".git").is_dir() || taken.contains(&canon) {
            return;
        }
        let name = dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let path = dir.to_string_lossy().into_owned();
        let short = match dir.strip_prefix(home) {
            Ok(rest) => format!("~/{}", rest.display()),
            Err(_) => path.clone(),
        };
        out.push(RepoChoice { path, short, name, modified: modified(&dir.join(".git")) });
    };
    for root in &roots {
        let depth = if root == home { 1 } else { 2 };
        let mut level = vec![root.clone()];
        for _ in 0..depth {
            let mut next = vec![];
            for dir in level {
                let Ok(entries) = std::fs::read_dir(&dir) else { continue };
                for e in entries.flatten() {
                    let p = e.path();
                    let hidden = e.file_name().to_string_lossy().starts_with('.');
                    if hidden || !e.file_type().map(|t| t.is_dir()).unwrap_or(false) {
                        continue;
                    }
                    if p.join(".git").exists() {
                        look(&p, &mut out);
                    } else {
                        next.push(p);
                    }
                }
            }
            level = next;
        }
    }
    out.sort_by_key(|r| std::cmp::Reverse(r.modified));
    out.truncate(60);
    out
}

/// What sets up a fresh copy of the repo, from the files at its root.
fn setup_scripts(dir: &Path) -> Vec<String> {
    let has = |f: &str| dir.join(f).exists();
    let mut out = vec![];
    if has("pnpm-lock.yaml") {
        out.push("pnpm install".to_string());
    } else if has("bun.lockb") || has("bun.lock") {
        out.push("bun install".into());
    } else if has("yarn.lock") {
        out.push("yarn install".into());
    } else if has("package-lock.json") {
        out.push("npm ci".into());
    } else if has("package.json") {
        out.push("npm install".into());
    }
    if has("Cargo.toml") {
        out.push("cargo build".into());
    }
    if has("uv.lock") {
        out.push("uv sync".into());
    } else if has("poetry.lock") {
        out.push("poetry install".into());
    } else if has("requirements.txt") {
        out.push("pip install -r requirements.txt".into());
    }
    if has("Gemfile") {
        out.push("bundle install".into());
    }
    if has("go.mod") {
        out.push("go mod download".into());
    }
    if has("composer.json") {
        out.push("composer install".into());
    }
    out
}

/// Files at the root that git ignores and a worktree would miss: `.env` and friends.
fn env_files(dir: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(dir) else { return vec![] };
    let mut out: Vec<String> = entries
        .flatten()
        .filter(|e| e.file_type().map(|t| t.is_file()).unwrap_or(false))
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| {
            (n == ".env"
                || n.starts_with(".env.")
                || n.ends_with(".local")
                || n == ".npmrc"
                || n == ".dev.vars")
                && !n.ends_with(".example")
                && !n.ends_with(".sample")
                && !n.ends_with(".template")
        })
        .collect();
    out.sort();
    out
}

/// Commands the repo already names: package.json scripts, Makefile targets, Cargo.
fn run_commands(dir: &Path) -> Vec<RunCommand> {
    let mut out = vec![];
    if let Ok(text) = std::fs::read_to_string(dir.join("package.json")) {
        let runner = if dir.join("pnpm-lock.yaml").exists() {
            "pnpm"
        } else if dir.join("yarn.lock").exists() {
            "yarn"
        } else if dir.join("bun.lockb").exists() || dir.join("bun.lock").exists() {
            "bun run"
        } else {
            "npm run"
        };
        let v: Value = serde_json::from_str(&text).unwrap_or_default();
        if let Some(scripts) = v["scripts"].as_object() {
            for name in scripts.keys().filter(|k| !k.starts_with("pre") && !k.starts_with("post")).take(20) {
                out.push(RunCommand { name: name.clone(), command: format!("{runner} {name}") });
            }
        }
    }
    if let Ok(text) = std::fs::read_to_string(dir.join("Makefile")) {
        for line in text.lines() {
            let Some((target, _)) = line.split_once(':') else { continue };
            let ok = !target.is_empty()
                && !line.starts_with(['\t', ' ', '.', '#'])
                && !line.contains(":=")
                && target.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
            if ok && out.len() < 30 {
                out.push(RunCommand { name: target.into(), command: format!("make {target}") });
            }
        }
    }
    if dir.join("Cargo.toml").exists() {
        for (name, command) in [("test", "cargo test"), ("run", "cargo run")] {
            if !out.iter().any(|c| c.name == name) {
                out.push(RunCommand { name: name.into(), command: command.into() });
            }
        }
    }
    out
}

/// `owner/name` from a GitHub remote URL.
fn github_slug(url: &str) -> Option<String> {
    let rest = url
        .trim()
        .strip_prefix("git@github.com:")
        .or_else(|| url.trim().split_once("github.com/").map(|(_, r)| r))?;
    let slug = rest.trim_end_matches('/').trim_end_matches(".git");
    let (owner, name) = slug.split_once('/')?;
    (!owner.is_empty() && !name.is_empty() && !name.contains('/')).then(|| slug.to_string())
}

async fn quiet(program: &Path, args: &[&str], dir: Option<&Path>) -> Option<String> {
    let mut cmd = tokio::process::Command::new(program);
    cmd.args(args).stdin(std::process::Stdio::null()).kill_on_drop(true);
    if let Some(d) = dir {
        cmd.current_dir(d);
    }
    let out = tokio::time::timeout(Duration::from_secs(8), cmd.output()).await.ok()?.ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

impl Daemon {
    /// Git repos on this host that are not projects yet.
    pub fn suggest_repos(&self) -> RpcResult<Vec<RepoChoice>> {
        let taken: BTreeSet<PathBuf> =
            self.db.projects()?.iter().filter_map(|p| Path::new(&p.path).canonicalize().ok()).collect();
        let home = self.config.suggest_home.clone().unwrap_or_else(home_dir);
        Ok(find_repos(&home, &taken))
    }

    /// What a project's settings can offer, read from its folder.
    pub fn suggest_project(&self, id: &str) -> RpcResult<ProjectSuggestions> {
        let p = self.db.project(id)?;
        let dir = Path::new(&p.path);
        Ok(ProjectSuggestions {
            setup: setup_scripts(dir),
            env_files: env_files(dir),
            commands: run_commands(dir),
        })
    }

    /// Tools a bot's approval rules can name: the agent's own, then any it has asked for before.
    pub fn suggest_tools(&self, bot_id: &str) -> RpcResult<Vec<(String, String)>> {
        let mut out: Vec<(String, String)> =
            AGENT_TOOLS.iter().map(|(t, n)| (t.to_string(), n.to_string())).collect();
        let asked: Vec<String> = self.db.with(|c| {
            let mut s = c.prepare(
                "SELECT DISTINCT json_extract(payload, '$.tool') FROM cards
                 WHERE bot_id = ?1 AND kind = 'approval' AND json_extract(payload, '$.tool') IS NOT NULL",
            )?;
            s.query_map([bot_id], |r| r.get::<_, String>(0))?.collect()
        })?;
        for t in asked {
            if !out.iter().any(|(o, _)| *o == t) {
                out.push((t, "Asked for before".into()));
            }
        }
        Ok(out)
    }

    /// Folders where an agent keeps its sign-in, besides its default one: `~/.claude-*` for Claude
    /// Code, `~/.codex-*` for Codex.
    pub fn suggest_config_dirs(&self, harness: &str) -> Vec<String> {
        let (prefix, marks): (&str, &[&str]) = match harness {
            "claude" => (".claude", &[".claude.json", ".credentials.json", "settings.json"]),
            "codex" => (".codex", &["auth.json", "config.toml"]),
            _ => return vec![],
        };
        let home = self.config.suggest_home.clone().unwrap_or_else(home_dir);
        let Ok(entries) = std::fs::read_dir(&home) else { return vec![] };
        let used: BTreeSet<String> =
            self.db.accounts().unwrap_or_default().into_iter().map(|a| a.config_dir).collect();
        let mut out: Vec<String> = entries
            .flatten()
            .filter(|e| e.file_type().map(|t| t.is_dir()).unwrap_or(false))
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| {
                n.len() > prefix.len() + 1
                    && n.starts_with(prefix)
                    && n[prefix.len()..].starts_with(['-', '_', '.'])
            })
            // Only folders the agent has signed in or set up from: other tools use the same prefix.
            .filter(|n| marks.iter().any(|m| home.join(n).join(m).exists()))
            .map(|n| format!("~/{n}"))
            .filter(|p| !used.contains(p) && !used.contains(&p.replacen('~', &home.to_string_lossy(), 1)))
            .collect();
        out.sort();
        out
    }

    /// GitHub repositories the owner works with: the projects' own, then `gh repo list` when the
    /// GitHub CLI is signed in.
    pub async fn suggest_github(&self) -> Vec<String> {
        let mut out: Vec<String> = vec![];
        let git = crate::localtools::find_program("git");
        for p in self.db.projects().unwrap_or_default() {
            let Some(git) = &git else { break };
            if let Some(url) = quiet(git, &["remote", "get-url", "origin"], Some(Path::new(&p.path))).await
                && let Some(slug) = github_slug(&url)
                && !out.contains(&slug)
            {
                out.push(slug);
            }
        }
        if self.config.suggest_home.is_none()
            && let Some(gh) = crate::localtools::find_program("gh")
            && let Some(list) =
                quiet(&gh, &["repo", "list", "--limit", "50", "--json", "nameWithOwner"], None).await
        {
            let v: Value = serde_json::from_str(&list).unwrap_or_default();
            for r in v.as_array().into_iter().flatten() {
                if let Some(s) = r["nameWithOwner"].as_str()
                    && !out.iter().any(|o| o == s)
                {
                    out.push(s.to_string());
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn github_slugs() {
        assert_eq!(github_slug("git@github.com:acme/app.git").as_deref(), Some("acme/app"));
        assert_eq!(github_slug("https://github.com/acme/app").as_deref(), Some("acme/app"));
        assert_eq!(github_slug("https://gitlab.com/acme/app"), None);
    }

    #[test]
    fn a_repo_says_how_to_set_it_up_and_what_it_runs() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("pnpm-lock.yaml"), "").unwrap();
        std::fs::write(
            d.path().join("package.json"),
            r#"{"scripts":{"dev":"vite","predev":"x","test":"vitest"}}"#,
        )
        .unwrap();
        std::fs::write(d.path().join("Makefile"), "build:\n\tcc\n.PHONY: build\nVAR := 1\n").unwrap();
        for f in [".env", ".env.local", ".env.example", "README.md"] {
            std::fs::write(d.path().join(f), "").unwrap();
        }
        assert_eq!(setup_scripts(d.path()), vec!["pnpm install"]);
        assert_eq!(env_files(d.path()), vec![".env", ".env.local"]);
        let cmds: Vec<(String, String)> =
            run_commands(d.path()).into_iter().map(|c| (c.name, c.command)).collect();
        assert_eq!(
            cmds,
            vec![
                ("dev".into(), "pnpm dev".into()),
                ("test".into(), "pnpm test".into()),
                ("build".into(), "make build".into())
            ]
        );
    }

    #[test]
    fn repos_are_found_under_code_folders_but_not_projects() {
        let home = tempfile::tempdir().unwrap();
        for p in [
            "code/app/.git",
            "code/group/api/.git",
            "PROJECTS/site/.git",
            "code/notes",
            "loose/.git",
            "code/tree",
        ] {
            std::fs::create_dir_all(home.path().join(p)).unwrap();
        }
        // A worktree has a .git file, not a folder: it is another copy, not another repo.
        std::fs::write(home.path().join("code/tree/.git"), "gitdir: ../app/.git/worktrees/tree").unwrap();
        let taken: BTreeSet<PathBuf> = [home.path().join("PROJECTS/site").canonicalize().unwrap()].into();
        let mut names: Vec<String> = find_repos(home.path(), &taken).into_iter().map(|r| r.name).collect();
        names.sort();
        assert_eq!(names, vec!["api", "app", "loose"]);
    }
}
