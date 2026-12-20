//! One library of skills, MCP servers and local tools. Bots are given items by id: an item is
//! "all" (every bot, new ones too), "some" (a list of bots) or "none". Nothing is copied into a
//! bot, so editing a skill changes it for every bot that has it.
//!
//! - **Skills** are standard `SKILL.md` folders (`name` and `description` at the top, other files
//!   beside it) in `<home>/library/skills/<name>/`. A repo's `.bosun/skills/` holds project skills:
//!   they stay in the repo and show here as items of that project (old single `.md` files too).
//! - **MCP servers** are rows with the server's setup (`McpServer`, secrets as vault ids).
//! - **Tools** are the local tools (`localtools.rs`); a bot that has one gets its generated skill.
//!
//! A turn gets the bot's items: its MCP servers as before (`mcp_for_turn`), and its skills where
//! its agent loads skills itself. Claude Code: a plugin folder of the bot's own
//! (`<home>/bots/<id>/agent-skills`, passed with `--plugin-dir`, so the owner's `~/.claude` is never
//! touched). Pi: each skill with `--skill`. Codex: the same folder's `skills/` as an extra skills
//! root of its app-server (`skills/extraRoots/set`, for that one process). Antigravity has no
//! per-run skill folder, so it keeps the index in the system prompt.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

use bosun_proto::*;
use rusqlite::{OptionalExtension, params};

use crate::Daemon;
use crate::db::new_id;
use crate::error::{RpcErr, RpcResult};

/// The name of the plugin a Claude Code bot's skills are in: they run as `/bosun:<name>`.
pub const PLUGIN_NAME: &str = "bosun";
pub const TOOL_IMAGES: &str = "tool:images";
/// The skill file Bosun used to write into a bot for image generation.
pub const OLD_IMAGES_SKILL: &str = "local-image-generation.md";
/// Longest SKILL.md, and longest folder, a skill may have.
pub const MAX_SKILL_MD: usize = 200_000;
pub const MAX_SKILL_BYTES: u64 = 5 << 20;
pub const MAX_SKILL_FILES: usize = 200;
const MIGRATED: &str = "library.migrated";

/// Bosun's own tools a bot can be without, in groups the owner switches per bot: id, name, what
/// it is for. A bot has them all unless its `settings.builtin_off` names one.
pub const BUILTINS: &[(&str, &str, &str)] = &[
    ("browser", "Agent Browser", "Open, read and click web pages, and sign in with logins from the vault."),
    ("computer", "Dockerized Computer", "Run commands on its own Linux computer and use its screen."),
    ("workers", "Workers", "Start coding agents in worktrees and follow what they do."),
    ("vault", "Vault requests", "Ask the owner for a secret and make web requests that use one."),
    ("messaging", "Messaging other agents", "Ask another agent something and hand work over to it."),
    (
        "run",
        "Run commands",
        "Start, stop and read a project's run commands (dev servers, tests) on this computer.",
    ),
    ("devices", "Simulators", "Boot iOS simulators and Android emulators, install an app and use it."),
];

/// What the main bot always keeps: it reaches the other bots and the vault through them.
pub const MAIN_KEEPS: &[&str] = &["messaging", "vault"];

/// The built-in group a Bosun MCP tool belongs to, if it can be switched off.
pub fn builtin_of(tool: &str) -> Option<&'static str> {
    match tool {
        t if t.starts_with("browser_") => Some("browser"),
        "computer_exec" | "computer_observe" | "computer_act" | "request_takeover" => Some("computer"),
        t if t.starts_with("worker_") => Some("workers"),
        "vault_list" | "vault_request" | "http_request" => Some("vault"),
        "bot_message" | "hand_off" => Some("messaging"),
        t if t.starts_with("run_") => Some("run"),
        t if t.starts_with("sim_") => Some("devices"),
        _ => None,
    }
}

/// Does this bot have this built-in group?
pub fn has_builtin(bot: &Bot, group: &str) -> bool {
    // "Who does the work: Model" means no workers.
    if group == "workers" && bot.settings.work_mode == "self" {
        return false;
    }
    (bot.kind == BotKind::Main && MAIN_KEEPS.contains(&group))
        || !bot.settings.builtin_off.iter().any(|g| g == group)
}

/// Agent tools that change files, taken away from a bot set to always use workers.
pub const EDIT_TOOLS: &[&str] = &["Edit", "Write", "MultiEdit", "NotebookEdit"];

/// Does this bot hand every change to workers (and so edit nothing itself)?
pub fn workers_only(bot: &Bot) -> bool {
    bot.settings.work_mode == "workers" && has_builtin(bot, "workers")
}

/// A stored row of `library_items`.
#[derive(Debug, Clone)]
pub struct Row {
    pub id: String,
    pub kind: String,
    pub name: String,
    pub assign: String,
    pub config: Option<String>,
    pub tokens: i64,
    pub health: String,
    pub health_note: String,
    pub checked_at: Option<i64>,
    pub updated_at: i64,
}

/// A skill a bot has, ready to be laid out for its agent.
#[derive(Debug, Clone)]
pub struct SkillRef {
    pub name: String,
    pub description: String,
    /// The folder holding SKILL.md, when it is one.
    pub dir: Option<PathBuf>,
    /// SKILL.md, or a project's old single `.md` file.
    pub file: PathBuf,
}

/// About how many tokens a text is.
pub fn tokens_of(chars: usize) -> u32 {
    chars.div_ceil(4) as u32
}

/// A skill's name as agents take it: lower case letters, digits and `-`, 64 at most.
pub fn skill_name_ok(n: &str) -> bool {
    !n.is_empty()
        && n.len() <= 64
        && !n.starts_with('-')
        && n.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// Any name as a skill name: "Deploy notes.md" is `deploy-notes`.
pub fn slug(raw: &str) -> String {
    let raw = raw.strip_suffix(".md").unwrap_or(raw);
    let mut out = String::new();
    for c in raw.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    let out: String = out.trim_matches('-').chars().take(64).collect();
    let out = out.trim_end_matches('-').to_string();
    if out.is_empty() { "skill".into() } else { out }
}

/// The front matter of a SKILL.md: its fields as plain strings (a folded `>` value joined).
pub fn front_matter(text: &str) -> Option<BTreeMap<String, String>> {
    let rest = text.strip_prefix("\u{feff}").unwrap_or(text);
    let rest = rest.strip_prefix("---\n").or_else(|| rest.strip_prefix("---\r\n"))?;
    let mut map = BTreeMap::new();
    let mut key: Option<String> = None;
    for line in rest.lines() {
        if line.trim_end() == "---" {
            return Some(map);
        }
        if line.starts_with([' ', '\t']) {
            if let Some(k) = &key {
                let v: &mut String = map.entry(k.clone()).or_default();
                if !v.is_empty() {
                    v.push(' ');
                }
                v.push_str(line.trim());
            }
            continue;
        }
        if let Some((k, v)) = line.split_once(':') {
            let v = v.trim();
            let v = if matches!(v, ">" | "|" | ">-" | "|-") { "" } else { v };
            let v = v.strip_prefix('"').and_then(|v| v.strip_suffix('"')).unwrap_or(v);
            let v = v.strip_prefix('\'').and_then(|v| v.strip_suffix('\'')).unwrap_or(v);
            map.insert(k.trim().to_string(), v.to_string());
            key = Some(k.trim().to_string());
        }
    }
    None
}

/// The part of a SKILL.md after its front matter.
fn body(text: &str) -> &str {
    if front_matter(text).is_none() {
        return text;
    }
    let after = text.trim_start_matches('\u{feff}');
    let after = &after[after.find('\n').map(|i| i + 1).unwrap_or(0)..];
    match after.find("\n---") {
        Some(i) => after[i + 4..].trim_start_matches(['\r']).strip_prefix('\n').unwrap_or(&after[i + 4..]),
        None => after,
    }
}

fn short(s: &str, n: usize) -> String {
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if s.chars().count() > n { format!("{}…", s.chars().take(n).collect::<String>()) } else { s }
}

/// A skill's name and description, from its front matter or else its first lines.
pub fn describe(text: &str, fallback_name: &str) -> (String, String) {
    let fm = front_matter(text).unwrap_or_default();
    let name = fm.get("name").map(|n| slug(n)).unwrap_or_else(|| slug(fallback_name));
    let description = fm.get("description").filter(|d| !d.trim().is_empty()).cloned().unwrap_or_else(|| {
        body(text)
            .lines()
            .map(str::trim)
            .find(|l| !l.is_empty() && !l.starts_with('#') && !l.starts_with("---"))
            .unwrap_or("")
            .to_string()
    });
    (name, short(&description, 300))
}

/// Front-matter keys a laid-out skill keeps. Everything else is left out: Claude Code acts on
/// keys like `allowed-tools` (pre-approves tools), `hooks` (runs commands), `shell`, `context`
/// with `agent` (a subagent with its own permissions), and `model` / `effort` (Bosun picks those).
/// A list of what is kept, not of what is dropped, so a key Claude Code adds later is dropped too.
pub const KEPT_KEYS: &[&str] = &[
    "name",
    "description",
    "when_to_use",
    "argument-hint",
    "arguments",
    "disable-model-invocation",
    "user-invocable",
    "disallowed-tools",
    "paths",
    "metadata",
    "license",
    "compatibility",
    "version",
];

fn kept_key(k: &str) -> bool {
    let k = k.trim().trim_matches(['"', '\'']);
    KEPT_KEYS.contains(&k)
}

/// The front-matter keys of a SKILL.md that Bosun leaves out when it lays the skill out.
pub fn ignored_keys(text: &str) -> Vec<String> {
    let mut out: Vec<String> = match split_front(text) {
        Some((front, _)) => front
            .iter()
            .filter(|l| {
                !l.starts_with([' ', '\t']) && !l.trim().is_empty() && !l.trim_start().starts_with('#')
            })
            .filter_map(|l| l.split_once(':').map(|(k, _)| k.trim().trim_matches(['"', '\'']).to_string()))
            .filter(|k| !kept_key(k))
            .collect(),
        None => vec![],
    };
    out.dedup();
    out
}

/// A SKILL.md's front-matter lines and its body. `None` when it has no front matter.
fn split_front(text: &str) -> Option<(Vec<&str>, &str)> {
    let rest = text.strip_prefix('\u{feff}').unwrap_or(text);
    let rest = rest.strip_prefix("---\n").or_else(|| rest.strip_prefix("---\r\n"))?;
    let mut lines = vec![];
    let mut at = 0;
    for line in rest.split_inclusive('\n') {
        at += line.len();
        let l = line.trim_end_matches(['\n', '\r']);
        if l.trim_end() == "---" {
            return Some((lines, &rest[at..]));
        }
        lines.push(l);
    }
    None
}

/// A SKILL.md as the agent gets it: front matter with only the kept keys (a key's indented or
/// `- item` lines go with it) and `name` set to the name the agent knows it by.
pub fn for_agent(name: &str, text: &str) -> String {
    let text = if split_front(text).is_some() { text.to_string() } else { to_skill_md(name, text) };
    let Some((front, body)) = split_front(&text) else { return text };
    let mut out = format!("---\nname: {name}\n");
    let mut keep = false;
    for l in front {
        let top = !l.starts_with([' ', '\t']) && !l.starts_with('-') && !l.trim().is_empty();
        if top {
            keep = match l.split_once(':') {
                Some((k, _)) => kept_key(k) && k.trim() != "name",
                None => false,
            };
        }
        if keep {
            out.push_str(l);
            out.push('\n');
        }
    }
    out.push_str("---\n");
    out.push_str(body);
    out
}

/// What a laid-out skill was made from (its files' sizes and times, and its name): when this is
/// unchanged the copy is still fresh.
fn source_stamp(name: &str, src: &Path) -> String {
    use sha2::Digest;
    let mut h = sha2::Sha256::new();
    h.update(format!("v1 {name}\n").as_bytes());
    for rel in files_under(src) {
        let meta = std::fs::symlink_metadata(src.join(&rel)).ok();
        let len = meta.as_ref().map(|m| m.len()).unwrap_or(0);
        let mtime = meta
            .and_then(|m| m.modified().ok())
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        h.update(format!("{rel}\0{len}\0{mtime}\n").as_bytes());
    }
    hex::encode(h.finalize())
}

/// Remove whatever is at a path: a link, a file or a folder.
fn remove_any(p: &Path) -> std::io::Result<()> {
    match std::fs::symlink_metadata(p) {
        Ok(m) if m.is_dir() => std::fs::remove_dir_all(p),
        Ok(_) => std::fs::remove_file(p),
        Err(_) => Ok(()),
    }
}

/// The files of a skill folder that don't fit in `MAX_SKILL_BYTES` (taken in name order): left
/// out of the agent's copy, and named in the Library.
pub fn over_cap(src: &Path) -> Vec<String> {
    let mut total = 0u64;
    let mut out = vec![];
    for rel in files_under(src).into_iter().filter(|r| r != "SKILL.md") {
        let len = std::fs::symlink_metadata(src.join(&rel)).map(|m| m.len()).unwrap_or(0);
        if total + len > MAX_SKILL_BYTES {
            out.push(rel);
        } else {
            total += len;
        }
    }
    out
}

/// Copy a skill's folder for its agent: regular files only (no links), SKILL.md through
/// `for_agent`, at most `MAX_SKILL_BYTES` in all (`over_cap` says what is left out).
fn copy_skill(name: &str, src: &Path, at: &Path) -> std::io::Result<()> {
    remove_any(at)?;
    std::fs::create_dir_all(at)?;
    let left_out = over_cap(src);
    for rel in files_under(src) {
        let from = src.join(&rel);
        let to = at.join(&rel);
        if rel == "SKILL.md" {
            let text = read_skill(&from).unwrap_or_default();
            std::fs::write(&to, for_agent(name, &text))?;
            continue;
        }
        if left_out.contains(&rel) {
            continue;
        }
        if let Some(parent) = to.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::copy(&from, &to)?;
    }
    if !at.join("SKILL.md").exists() {
        std::fs::write(at.join("SKILL.md"), for_agent(name, ""))?;
    }
    Ok(())
}

/// An old skill (a plain `.md` file) as a SKILL.md: front matter added when it has none (or has
/// no name or description), the text kept as it is.
pub fn to_skill_md(stem: &str, text: &str) -> String {
    let fm = front_matter(text);
    let has = fm
        .as_ref()
        .is_some_and(|f| f.contains_key("name") && f.get("description").is_some_and(|d| !d.is_empty()));
    if has {
        return text.to_string();
    }
    let (name, mut description) = describe(text, stem);
    if description.is_empty() {
        let title = body(text)
            .lines()
            .map(str::trim)
            .find_map(|l| l.strip_prefix('#'))
            .map(|t| t.trim_start_matches('#').trim().to_string());
        description = title.filter(|t| !t.is_empty()).unwrap_or_else(|| format!("Know-how: {name}"));
    }
    let description = description.replace(['\n', '\r'], " ");
    let description = if description.contains([':', '#', '"'])
        || description.starts_with(['-', '[', '{', '\'', '*', '&', '!', '|', '>', '%', '@', '`'])
    {
        format!("\"{}\"", description.replace('\\', "\\\\").replace('"', "\\\""))
    } else {
        description
    };
    format!("---\nname: {name}\ndescription: {description}\n---\n\n{}", body(text).trim_start())
}

fn row_of(r: &rusqlite::Row) -> rusqlite::Result<Row> {
    Ok(Row {
        id: r.get(0)?,
        kind: r.get(1)?,
        name: r.get(2)?,
        assign: r.get(3)?,
        config: r.get(4)?,
        tokens: r.get(5)?,
        health: r.get(6)?,
        health_note: r.get(7)?,
        checked_at: r.get(8)?,
        updated_at: r.get(9)?,
    })
}
const COLS: &str = "id, kind, name, assign, config, tokens, health, health_note, checked_at, updated_at";

impl crate::db::Db {
    pub fn lib_rows(&self) -> RpcResult<Vec<Row>> {
        self.with(|c| {
            c.prepare(&format!("SELECT {COLS} FROM library_items ORDER BY kind, name COLLATE NOCASE"))?
                .query_map([], row_of)?
                .collect()
        })
    }
    pub fn lib_row(&self, id: &str) -> RpcResult<Row> {
        self.with(|c| {
            c.query_row(&format!("SELECT {COLS} FROM library_items WHERE id = ?1"), [id], row_of).optional()
        })?
        .ok_or_else(|| RpcErr::not_found("library item"))
    }
    pub fn lib_insert(
        &self,
        id: &str,
        kind: &str,
        name: &str,
        assign: &str,
        config: Option<&str>,
        now: i64,
    ) -> RpcResult<()> {
        self.with(|c| {
            c.execute(
                "INSERT OR IGNORE INTO library_items (id, kind, name, assign, config, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6)",
                params![id, kind, name, assign, config, now],
            )
        })?;
        Ok(())
    }
    pub fn lib_set_config(&self, id: &str, name: &str, config: Option<&str>, now: i64) -> RpcResult<()> {
        self.with(|c| {
            c.execute(
                "UPDATE library_items SET name = ?2, config = ?3, updated_at = ?4 WHERE id = ?1",
                params![id, name, config, now],
            )
        })?;
        Ok(())
    }
    pub fn lib_touch(&self, id: &str, now: i64) -> RpcResult<()> {
        self.with(|c| c.execute("UPDATE library_items SET updated_at = ?2 WHERE id = ?1", params![id, now]))?;
        Ok(())
    }
    pub fn lib_set_health(
        &self,
        id: &str,
        health: &str,
        note: &str,
        tokens: Option<i64>,
        at: i64,
    ) -> RpcResult<()> {
        self.with(|c| {
            c.execute(
                "UPDATE library_items SET health = ?2, health_note = ?3, tokens = COALESCE(?4, tokens), checked_at = ?5 WHERE id = ?1",
                params![id, health, note, tokens, at],
            )
        })?;
        Ok(())
    }
    pub fn lib_delete(&self, id: &str) -> RpcResult<()> {
        self.with(|c| c.execute("DELETE FROM library_items WHERE id = ?1", [id]))?;
        Ok(())
    }
    /// Bots on an item's "some" list.
    pub fn lib_bots(&self) -> RpcResult<HashMap<String, Vec<String>>> {
        let pairs: Vec<(String, String)> = self.with(|c| {
            c.prepare("SELECT item_id, bot_id FROM library_bots ORDER BY rowid")?
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect()
        })?;
        let mut out: HashMap<String, Vec<String>> = HashMap::new();
        for (item, bot) in pairs {
            out.entry(item).or_default().push(bot);
        }
        Ok(out)
    }
    /// Set who has an item.
    pub fn lib_assign(&self, id: &str, assign: &str, bot_ids: &[String], now: i64) -> RpcResult<()> {
        self.with(|c| {
            let tx = c.unchecked_transaction()?;
            tx.execute("UPDATE library_items SET assign = ?2, updated_at = ?3 WHERE id = ?1", params![id, assign, now])?;
            tx.execute("DELETE FROM library_bots WHERE item_id = ?1", [id])?;
            if assign == "some" {
                for b in bot_ids {
                    tx.execute(
                        "INSERT OR IGNORE INTO library_bots (item_id, bot_id) SELECT ?1, id FROM bots WHERE id = ?2",
                        params![id, b],
                    )?;
                }
            }
            tx.commit()
        })
    }
}

/// An MCP server's setup, compared without its name or switch: the same server set up twice.
fn same_server(a: &McpServer, b: &McpServer) -> bool {
    let vars = |v: &[McpVar]| {
        let mut v: Vec<(String, String, String)> =
            v.iter().map(|x| (x.name.to_ascii_lowercase(), x.value.clone(), x.vault.clone())).collect();
        v.sort();
        v
    };
    a.command.trim() == b.command.trim()
        && a.url.trim() == b.url.trim()
        && vars(&a.headers) == vars(&b.headers)
        && vars(&a.env) == vars(&b.env)
        && a.oauth == b.oauth
}

/// A server's one line: where it is.
fn mcp_line(m: &McpServer) -> String {
    if !m.url.is_empty() {
        reqwest::Url::parse(&m.url)
            .ok()
            .and_then(|u| u.host_str().map(str::to_string))
            .unwrap_or_else(|| m.url.clone())
    } else {
        short(&m.command, 80)
    }
}

/// A file's text, if it is small enough to be a skill.
fn read_skill(path: &Path) -> Option<String> {
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() as usize > MAX_SKILL_MD {
        return None;
    }
    std::fs::read_to_string(path).ok()
}

/// Every file under a folder (relative paths), links left out, at most `MAX_SKILL_FILES`.
pub fn files_under(dir: &Path) -> Vec<String> {
    let mut out = vec![];
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            let Ok(t) = e.file_type() else { continue };
            let p = e.path();
            if t.is_dir() {
                stack.push(p);
            } else if t.is_file()
                && let Ok(rel) = p.strip_prefix(dir)
            {
                out.push(rel.to_string_lossy().to_string());
            }
            if out.len() >= MAX_SKILL_FILES {
                break;
            }
        }
    }
    out.sort();
    out
}

/// A relative path inside a skill folder: no `..`, nothing absolute, nothing hidden at the top.
pub fn safe_rel(rel: &str) -> RpcResult<PathBuf> {
    let p = Path::new(rel);
    let ok = !rel.is_empty()
        && rel.len() <= 300
        && !rel.contains(['\\', '\0'])
        && p.components().all(|c| matches!(c, std::path::Component::Normal(_)));
    if ok {
        Ok(p.to_path_buf())
    } else {
        Err(RpcErr::invalid(format!("{rel:?} is not a file name inside the skill")))
    }
}

/// One project skill on disk: a folder with SKILL.md, or an old `.md` file.
struct ProjectSkill {
    id: String,
    project: Project,
    /// The entry's file name in `.bosun/skills`.
    entry: String,
    path: PathBuf,
    text: String,
}

fn project_skill_id(project_id: &str, entry: &str) -> String {
    use sha2::Digest;
    let h = sha2::Sha256::digest(format!("{project_id}/{entry}").as_bytes());
    format!("proj_{}", &hex::encode(h)[..16])
}

impl Daemon {
    pub fn library_dir(&self) -> PathBuf {
        self.config.home.join("library")
    }
    pub fn skill_folder(&self, name: &str) -> PathBuf {
        self.library_dir().join("skills").join(name)
    }
    pub fn tool_skill_file(&self, tool: &str) -> PathBuf {
        self.library_dir().join("tools").join(tool.trim_start_matches("tool:")).join("SKILL.md")
    }

    fn changed_library(&self) {
        self.hub.changed("library");
        self.hub.changed("localtools");
    }

    // ---- project skills ----
    fn project_skills(&self) -> Vec<ProjectSkill> {
        let mut out = vec![];
        for project in self.db.projects().unwrap_or_default() {
            let dir = PathBuf::from(&project.path).join(".bosun/skills");
            let Ok(rd) = std::fs::read_dir(&dir) else { continue };
            let mut entries: Vec<_> = rd.flatten().collect();
            entries.sort_by_key(|e| e.file_name());
            for e in entries {
                let Ok(entry) = e.file_name().into_string() else { continue };
                if entry.starts_with('.') || entry == OLD_IMAGES_SKILL {
                    continue;
                }
                let path = e.path();
                let file = if path.is_dir() {
                    path.join("SKILL.md")
                } else if entry.ends_with(".md") {
                    path.clone()
                } else {
                    continue;
                };
                let Some(text) = read_skill(&file) else { continue };
                out.push(ProjectSkill {
                    id: project_skill_id(&project.id, &entry),
                    project: project.clone(),
                    entry,
                    path,
                    text,
                });
            }
        }
        out
    }

    /// Rows for the project skills on disk: a new one goes to the project's bots (unless a bot had
    /// switched that file off), and one whose file is gone is dropped.
    fn sync_project_rows(&self, skills: &[ProjectSkill], rows: &[Row]) -> RpcResult<bool> {
        let have: HashSet<&str> = rows.iter().map(|r| r.id.as_str()).collect();
        let on_disk: HashSet<&str> = skills.iter().map(|s| s.id.as_str()).collect();
        let mut changed = false;
        let bots = self.db.bots()?;
        for s in skills.iter().filter(|s| !have.contains(s.id.as_str())) {
            let (name, _) = describe(&s.text, &s.entry);
            let config = serde_json::json!({ "project_id": s.project.id, "entry": s.entry }).to_string();
            self.db.lib_insert(&s.id, "skill", &name, "some", Some(&config), self.now())?;
            let users: Vec<String> = bots
                .iter()
                .filter(|b| b.project_id.as_deref() == Some(&s.project.id))
                .filter(|b| !b.settings.skills_off.contains(&s.entry))
                .map(|b| b.id.clone())
                .collect();
            self.db.lib_assign(&s.id, "some", &users, self.now())?;
            changed = true;
        }
        for r in rows.iter().filter(|r| r.id.starts_with("proj_") && !on_disk.contains(r.id.as_str())) {
            self.db.lib_delete(&r.id)?;
            changed = true;
        }
        Ok(changed)
    }

    // ---- reading ----
    /// Every item, as the apps show it. Tools are listed by `library_list` (it asks the tools).
    pub fn library_items(&self) -> RpcResult<Vec<LibraryItem>> {
        self.ensure_tool_rows()?;
        let mut rows = self.db.lib_rows()?;
        let projects = self.project_skills();
        if self.sync_project_rows(&projects, &rows)? {
            rows = self.db.lib_rows()?;
        }
        let bots = self.db.lib_bots()?;
        let by_project: HashMap<&str, &ProjectSkill> = projects.iter().map(|p| (p.id.as_str(), p)).collect();
        let mut out = vec![];
        for r in rows {
            let bot_ids =
                if r.assign == "some" { bots.get(&r.id).cloned().unwrap_or_default() } else { vec![] };
            let mut item = LibraryItem {
                id: r.id.clone(),
                kind: r.kind.clone(),
                name: r.name.clone(),
                description: String::new(),
                source: "library".into(),
                project_id: None,
                project_name: String::new(),
                assign: r.assign.clone(),
                bot_ids,
                tokens: r.tokens.max(0) as u32,
                health: r.health.clone(),
                health_note: r.health_note.clone(),
                checked_at: r.checked_at,
                mcp: None,
                path: String::new(),
                updated_at: r.updated_at,
            };
            match r.kind.as_str() {
                "skill" if r.id.starts_with("proj_") => {
                    let Some(p) = by_project.get(r.id.as_str()) else { continue };
                    let (name, description) = describe(&p.text, &p.entry);
                    item.name = name;
                    item.description = description;
                    item.source = "project".into();
                    item.project_id = Some(p.project.id.clone());
                    item.project_name = p.project.name.clone();
                    item.path = p.path.display().to_string();
                    item.tokens = tokens_of(item.name.len() + item.description.len() + 20);
                }
                "skill" => {
                    let dir = self.skill_folder(&r.name);
                    let text = read_skill(&dir.join("SKILL.md")).unwrap_or_default();
                    let (_, description) = describe(&text, &r.name);
                    item.description = description;
                    item.path = dir.display().to_string();
                    item.tokens = tokens_of(item.name.len() + item.description.len() + 20);
                }
                "mcp" => {
                    let m: Option<McpServer> = r.config.as_deref().and_then(|c| serde_json::from_str(c).ok());
                    if let Some(m) = m {
                        item.description = mcp_line(&m);
                        item.mcp = Some(McpServer { name: r.name.clone(), enabled: true, ..m });
                    }
                }
                "tool" => {
                    let file = self.tool_skill_file(&r.id);
                    let text = read_skill(&file).unwrap_or_default();
                    let (_, description) = describe(&text, &r.name);
                    item.description = description;
                    item.path = file.parent().map(|d| d.display().to_string()).unwrap_or_default();
                    item.tokens = tokens_of(item.name.len() + item.description.len() + 20);
                }
                _ => {}
            }
            out.push(item);
        }
        out.extend(self.builtin_items()?);
        Ok(out)
    }

    /// Bosun's own tool groups as library tools (`builtin:<group>`): every bot has one unless
    /// switched off, so "all" until some bot goes without.
    fn builtin_items(&self) -> RpcResult<Vec<LibraryItem>> {
        let bots = self.db.bots()?;
        let mut defs = crate::mcp::tool_defs();
        defs.extend(crate::pane::tool_defs());
        Ok(BUILTINS
            .iter()
            .map(|(id, name, description)| {
                let on: Vec<String> =
                    bots.iter().filter(|b| has_builtin(b, id)).map(|b| b.id.clone()).collect();
                let schema: usize = defs
                    .iter()
                    .filter(|t| t["name"].as_str().and_then(builtin_of) == Some(*id))
                    .map(|t| t.to_string().len())
                    .sum();
                let all = on.len() == bots.len();
                LibraryItem {
                    id: format!("builtin:{id}"),
                    kind: "tool".into(),
                    name: (*name).into(),
                    description: (*description).into(),
                    source: "builtin".into(),
                    project_id: None,
                    project_name: String::new(),
                    assign: if all {
                        "all"
                    } else if on.is_empty() {
                        "none"
                    } else {
                        "some"
                    }
                    .into(),
                    bot_ids: if all { vec![] } else { on },
                    tokens: tokens_of(schema),
                    health: String::new(),
                    health_note: String::new(),
                    checked_at: None,
                    mcp: None,
                    path: String::new(),
                    updated_at: 0,
                }
            })
            .collect())
    }

    /// Switch a built-in group on or off for one bot. The main bot keeps what it needs.
    fn set_builtin(&self, group: &str, bot_id: &str, on: bool) -> RpcResult<()> {
        let mut bot = self.db.bot(bot_id)?;
        if !on && bot.kind == BotKind::Main && MAIN_KEEPS.contains(&group) {
            let name = BUILTINS.iter().find(|b| b.0 == group).map(|b| b.1).unwrap_or(group);
            return Err(RpcErr::refused(format!("{} always keeps {name}: it works through it", bot.name)));
        }
        let off = &mut bot.settings.builtin_off;
        let was = off.clone();
        off.retain(|g| g != group);
        if !on {
            off.push(group.to_string());
            off.sort();
        }
        if *off != was {
            self.db.save_bot(&bot)?;
            self.hub.changed("bots");
        }
        Ok(())
    }

    /// The library as listed: one kind or all, tools with their state.
    pub async fn library_list(&self, kind: Option<&str>) -> RpcResult<Vec<LibraryItem>> {
        let mut items = self.library_items()?;
        if let Some(k) = kind.filter(|k| !k.is_empty()) {
            items.retain(|i| i.kind == k);
        }
        if items.iter().any(|i| i.kind == "tool") {
            let tools = self.local_tools().await.unwrap_or_default();
            for item in items.iter_mut().filter(|i| i.kind == "tool") {
                if let Some(t) = tools.iter().find(|t| format!("tool:{}", t.id) == item.id) {
                    item.name = t.name.clone();
                    item.description = t.summary.clone();
                    item.health = if !t.unsupported.is_empty() {
                        "unsupported".into()
                    } else {
                        match t.state.as_str() {
                            "ready" => "installed",
                            "installed" => "needs_model",
                            _ => "missing",
                        }
                        .into()
                    };
                    item.health_note = if t.version.is_empty() {
                        t.unsupported.clone()
                    } else {
                        format!("version {}", t.version)
                    };
                }
            }
        }
        Ok(items)
    }

    pub fn library_item(&self, id: &str) -> RpcResult<LibraryItem> {
        self.library_items()?
            .into_iter()
            .find(|i| i.id == id)
            .ok_or_else(|| RpcErr::not_found("library item"))
    }

    pub fn library_get(&self, id: &str) -> RpcResult<LibraryDetail> {
        let item = self.library_item(id)?;
        let (text, files) = match item.kind.as_str() {
            "skill" | "tool" => {
                let path = PathBuf::from(&item.path);
                if path.is_dir() {
                    let text = read_skill(&path.join("SKILL.md")).unwrap_or_default();
                    let files = files_under(&path).into_iter().filter(|f| f != "SKILL.md").collect();
                    (text, files)
                } else {
                    (read_skill(&path).unwrap_or_default(), vec![])
                }
            }
            _ => (String::new(), vec![]),
        };
        let mut ignored = if item.kind == "skill" { ignored_keys(&text) } else { vec![] };
        let dir = PathBuf::from(&item.path);
        if item.kind == "skill" && dir.is_dir() {
            let mb = MAX_SKILL_BYTES >> 20;
            ignored.extend(
                over_cap(&dir).into_iter().map(|f| format!("{f} (past the {mb} MB a skill may have)")),
            );
        }
        // A built-in's "files" are the tools it holds.
        let files = match id.strip_prefix("builtin:") {
            Some(group) => {
                let mut defs = crate::mcp::tool_defs();
                defs.extend(crate::pane::tool_defs());
                let mut names: Vec<String> = defs
                    .iter()
                    .filter_map(|t| t["name"].as_str())
                    .filter(|n| builtin_of(n) == Some(group))
                    .map(str::to_string)
                    .collect();
                names.sort();
                names.dedup();
                names
            }
            None => files,
        };
        Ok(LibraryDetail { item, text, files, ignored })
    }

    /// Does this bot have this item?
    fn has(item: &LibraryItem, bot_id: &str) -> bool {
        item.assign == "all" || (item.assign == "some" && item.bot_ids.iter().any(|b| b == bot_id))
    }

    /// Bots that have an item, by id.
    pub fn item_bots(&self, item: &LibraryItem) -> RpcResult<Vec<String>> {
        Ok(match item.assign.as_str() {
            "all" => self.db.bots()?.into_iter().map(|b| b.id).collect(),
            "some" => item.bot_ids.clone(),
            _ => vec![],
        })
    }

    /// A bot's side: every item and whether it has it, and what those add to a turn.
    pub fn bot_library(&self, bot_id: &str) -> RpcResult<BotLibrary> {
        self.db.bot(bot_id)?;
        let items: Vec<BotLibraryItem> = self
            .library_items()?
            .into_iter()
            .map(|item| BotLibraryItem { on: Self::has(&item, bot_id), item })
            .collect();
        let tokens = items.iter().filter(|i| i.on).map(|i| i.item.tokens).sum();
        let kept = self
            .db
            .bot(bot_id)?
            .settings
            .mcp_servers
            .into_iter()
            .map(|m| {
                // Named as stored (check_mcp trims), so Remove finds it.
                let reason = self.check_mcp(&mut m.clone()).err().map(|e| e.message).unwrap_or_default();
                KeptMcp { name: m.name, reason }
            })
            .collect();
        Ok(BotLibrary { items, tokens, kept })
    }

    /// The MCP servers a bot has: the library's it was given, then any of its own that could not
    /// move into the library (`library_take_mcp`), unless a library server has that name.
    pub fn bot_mcp(&self, bot_id: &str) -> Vec<McpServer> {
        let mut out: Vec<McpServer> = self
            .library_items()
            .unwrap_or_default()
            .into_iter()
            .filter(|i| i.kind == "mcp" && Self::has(i, bot_id))
            .filter_map(|i| i.mcp)
            .collect();
        if let Ok(bot) = self.db.bot(bot_id) {
            for m in bot.settings.mcp_servers {
                if !out.iter().any(|o| o.name == m.name) {
                    out.push(m);
                }
            }
        }
        out
    }

    /// The skills a bot has (its tools' skills included), each once by name.
    pub fn bot_skills(&self, bot_id: &str) -> Vec<SkillRef> {
        let mut seen = HashSet::new();
        let mut out = vec![];
        for i in self.library_items().unwrap_or_default() {
            if !(matches!(i.kind.as_str(), "skill" | "tool") && Self::has(&i, bot_id)) {
                continue;
            }
            let path = PathBuf::from(&i.path);
            let (dir, file) =
                if path.is_dir() { (Some(path.clone()), path.join("SKILL.md")) } else { (None, path) };
            if !file.is_file() {
                continue;
            }
            // A tool's skill goes by the name in its SKILL.md.
            let mut name = if i.kind == "tool" {
                describe(&read_skill(&file).unwrap_or_default(), &i.name).0
            } else {
                i.name.clone()
            };
            // Two items of one name (a project's and the library's): the second gets its project's.
            if !seen.insert(name.clone()) {
                name = slug(&format!("{name}-{}", i.project_name));
                if !seen.insert(name.clone()) {
                    continue;
                }
            }
            out.push(SkillRef { name, description: i.description, dir, file });
        }
        out
    }

    // ---- giving ----
    /// Set who has an item: "all", "some" (these bots) or "none".
    pub fn library_assign(&self, id: &str, mode: &str, bot_ids: &[String]) -> RpcResult<LibraryItem> {
        if !matches!(mode, "all" | "some" | "none") {
            return Err(RpcErr::invalid("assign is all, some or none"));
        }
        if let Some(group) = id.strip_prefix("builtin:") {
            if !BUILTINS.iter().any(|b| b.0 == group) {
                return Err(RpcErr::not_found("library item"));
            }
            for b in bot_ids {
                self.db.bot(b)?;
            }
            // New bots always start with it; "none" switches it off for the bots there are.
            for bot in self.db.bots()? {
                let on = mode == "all" || (mode == "some" && bot_ids.contains(&bot.id));
                let keeps = bot.kind == BotKind::Main && MAIN_KEEPS.contains(&group);
                if !keeps {
                    self.set_builtin(group, &bot.id, on)?;
                }
            }
            self.changed_library();
            return self.library_item(id);
        }
        let row = self.db.lib_row(id)?;
        for b in bot_ids {
            self.db.bot(b)?;
        }
        self.db.lib_assign(&row.id, mode, bot_ids, self.now())?;
        self.changed_library();
        self.library_item(id)
    }

    /// Give one bot an item, or take it away. An item every bot has becomes "some" without it.
    pub fn library_toggle(&self, id: &str, bot_id: &str, on: bool) -> RpcResult<LibraryItem> {
        let item = self.library_item(id)?;
        if let Some(group) = id.strip_prefix("builtin:") {
            self.set_builtin(group, bot_id, on)?;
            self.changed_library();
            return self.library_item(id);
        }
        self.db.bot(bot_id)?;
        if Self::has(&item, bot_id) == on {
            return Ok(item);
        }
        let mut list = self.item_bots(&item)?;
        list.retain(|b| b != bot_id);
        if on {
            list.push(bot_id.to_string());
        }
        let mode = if list.is_empty() { "none" } else { "some" };
        self.library_assign(id, mode, &list)
    }

    // ---- skills ----
    /// Write a skill's SKILL.md (and other files). A new one when `id` is empty: its name comes
    /// from `name` or the text's front matter.
    pub fn library_skill_write(
        &self,
        id: Option<&str>,
        name: Option<&str>,
        text: &str,
        files: &[(String, String)],
    ) -> RpcResult<LibraryItem> {
        if text.len() > MAX_SKILL_MD {
            return Err(RpcErr::invalid("that SKILL.md is too long"));
        }
        let mut rels = vec![];
        for (rel, body) in files {
            let p = safe_rel(rel)?;
            if p == Path::new("SKILL.md") {
                return Err(RpcErr::invalid("SKILL.md is the text, not one of the files"));
            }
            if body.len() as u64 > MAX_SKILL_BYTES {
                return Err(RpcErr::invalid(format!("{rel} is too big")));
            }
            rels.push((p, body));
        }
        if rels.len() > MAX_SKILL_FILES {
            return Err(RpcErr::invalid("too many files"));
        }
        let (folder, id) = match id.filter(|i| !i.is_empty()) {
            Some(id) => {
                let item = self.library_item(id)?;
                if item.kind != "skill" {
                    return Err(RpcErr::invalid("that is not a skill"));
                }
                let path = PathBuf::from(&item.path);
                if !path.is_dir() {
                    // A project's old single file: written as it is.
                    if !rels.is_empty() {
                        return Err(RpcErr::invalid("an old single-file skill has no other files"));
                    }
                    std::fs::write(&path, text)?;
                    self.db.lib_touch(id, self.now())?;
                    self.changed_library();
                    return self.library_item(id);
                }
                (path, id.to_string())
            }
            None => {
                let wanted = name
                    .map(str::trim)
                    .filter(|n| !n.is_empty())
                    .map(str::to_string)
                    .unwrap_or_else(|| describe(text, "").0);
                if !skill_name_ok(&wanted) {
                    return Err(RpcErr::invalid("a skill's name is lower case letters, digits and -"));
                }
                if self
                    .db
                    .lib_rows()?
                    .iter()
                    .any(|r| r.kind == "skill" && r.name == wanted && !r.id.starts_with("proj_"))
                {
                    return Err(RpcErr::invalid(format!("the library has a skill called {wanted} already")));
                }
                let id = new_id("skill");
                self.db.lib_insert(&id, "skill", &wanted, "none", None, self.now())?;
                (self.skill_folder(&wanted), id)
            }
        };
        let write = || -> std::io::Result<()> {
            std::fs::create_dir_all(&folder)?;
            std::fs::write(folder.join("SKILL.md"), text)?;
            for (rel, body) in &rels {
                let to = folder.join(rel);
                if let Some(dir) = to.parent() {
                    std::fs::create_dir_all(dir)?;
                }
                std::fs::write(to, body)?;
            }
            Ok(())
        };
        if let Err(e) = write() {
            // A new skill whose folder could not be written is not left as an empty row.
            if id.starts_with("skill_") && !folder.join("SKILL.md").exists() {
                let _ = self.db.lib_delete(&id);
            }
            return Err(e.into());
        }
        self.db.lib_touch(&id, self.now())?;
        self.changed_library();
        self.library_item(&id)
    }

    /// A new library skill from a SKILL.md text, or the one already there with the same text.
    /// Its name is made free with a number when another skill has it.
    pub fn library_skill_add(&self, wanted: &str, text: &str) -> RpcResult<(LibraryItem, bool)> {
        for i in self.library_items()?.into_iter().filter(|i| i.kind == "skill" && i.source == "library") {
            if read_skill(&PathBuf::from(&i.path).join("SKILL.md")).is_some_and(|t| t.trim() == text.trim()) {
                return Ok((i, false));
            }
        }
        let taken: HashSet<String> =
            self.db.lib_rows()?.into_iter().filter(|r| r.kind == "skill").map(|r| r.name).collect();
        let base = slug(wanted);
        let mut name = base.clone();
        let mut n = 2;
        while taken.contains(&name) || self.skill_folder(&name).exists() {
            name = format!("{}-{n}", base.chars().take(60).collect::<String>());
            n += 1;
        }
        Ok((self.library_skill_write(None, Some(&name), text, &[])?, true))
    }

    // ---- MCP servers ----
    /// Check and tidy a server before it is stored (its vault entries included).
    pub fn check_mcp(&self, m: &mut McpServer) -> RpcResult<()> {
        m.name = m.name.trim().to_string();
        m.command = m.command.trim().to_string();
        m.url = m.url.trim().to_string();
        let plain = !m.name.is_empty()
            && m.name.len() <= 40
            && m.name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
        if !plain || m.name == "bosun" {
            return Err(RpcErr::invalid(
                "an MCP server's name is letters, digits, - and _ (and not \"bosun\")",
            ));
        }
        if m.command.is_empty() == m.url.is_empty() {
            return Err(RpcErr::invalid(format!("{} needs a command or a URL, not both", m.name)));
        }
        if m.command.chars().any(|c| c.is_control() && c != '\t') || m.url.chars().any(char::is_control) {
            return Err(RpcErr::invalid(format!("{}: one line, please", m.name)));
        }
        if !m.url.is_empty() && !(m.url.starts_with("http://") || m.url.starts_with("https://")) {
            return Err(RpcErr::invalid(format!("{}: the URL must start with http:// or https://", m.name)));
        }
        if !m.oauth.is_empty() {
            if m.url.is_empty() {
                return Err(RpcErr::invalid(format!("{}: only a URL server signs in", m.name)));
            }
            // Its sign-in must exist and be for this site: a client can't point a token elsewhere.
            self.oauth_header(m)?;
        }
        self.check_mcp_vars(m)
    }

    /// One sign-in belongs to one server: deleting either of two that shared it would sign out both.
    fn oauth_not_shared(&self, server: &McpServer, id: Option<&str>) -> RpcResult<()> {
        if server.oauth.is_empty() {
            return Ok(());
        }
        let shared = self
            .library_items()?
            .into_iter()
            .any(|i| Some(i.id.as_str()) != id && i.mcp.as_ref().is_some_and(|m| m.oauth == server.oauth));
        if shared {
            return Err(RpcErr::invalid(format!(
                "{}: that sign-in belongs to another connector",
                server.name
            )));
        }
        Ok(())
    }

    /// Add an MCP server, or reuse the one already set up the same way; then give it to `bot_ids`.
    /// `rename`: take a free name when another server has this one (else that is refused).
    pub fn library_mcp_add(
        &self,
        mut server: McpServer,
        bot_ids: &[String],
        rename: bool,
    ) -> RpcResult<(LibraryItem, bool)> {
        self.check_mcp(&mut server)?;
        server.enabled = true;
        let items = self.library_items()?;
        let same =
            items.iter().find(|i| i.kind == "mcp" && i.mcp.as_ref().is_some_and(|m| same_server(m, &server)));
        let (id, added) = match same {
            Some(i) => (i.id.clone(), false),
            None => {
                self.oauth_not_shared(&server, None)?;
                let taken: HashSet<&str> =
                    items.iter().filter(|i| i.kind == "mcp").map(|i| i.name.as_str()).collect();
                if taken.contains(server.name.as_str()) {
                    if !rename {
                        return Err(RpcErr::invalid(format!(
                            "the library has an MCP server called {} already",
                            server.name
                        )));
                    }
                    let base = server.name.clone();
                    let mut n = 2;
                    while taken.contains(format!("{base}-{n}").as_str()) {
                        n += 1;
                    }
                    server.name = format!("{base}-{n}");
                    // A variable's vault entry is kept for its server's name. One another server
                    // still uses stays with it: this copy asks for the value again.
                    let in_use = |entry: &str| {
                        items
                            .iter()
                            .filter_map(|i| i.mcp.as_ref())
                            .any(|m| m.env.iter().any(|v| v.vault == entry))
                    };
                    let mut moved = false;
                    for v in server.env.iter_mut().filter(|v| !v.vault.is_empty()) {
                        if in_use(&v.vault) {
                            tracing::info!(
                                "{}: {} is another server's vault entry; it needs its value again",
                                server.name,
                                v.name
                            );
                            v.vault.clear();
                            v.value.clear();
                            continue;
                        }
                        self.db.with(|c| {
                            c.execute(
                                "UPDATE vault_entries SET origin = ?2 WHERE id = ?1",
                                params![v.vault, crate::mcp_ext::env_origin(&server.name)],
                            )
                        })?;
                        moved = true;
                    }
                    if moved {
                        self.hub.changed("vault");
                    }
                }
                let id = new_id("mcp");
                let config = serde_json::to_string(&server)?;
                self.db.lib_insert(&id, "mcp", &server.name, "none", Some(&config), self.now())?;
                (id, true)
            }
        };
        let mut item = self.library_item(&id)?;
        if !bot_ids.is_empty() {
            let mut list = self.item_bots(&item)?;
            let before = list.len();
            for b in bot_ids {
                if !list.contains(b) {
                    list.push(b.clone());
                }
            }
            if item.assign != "all" && list.len() != before {
                item = self.library_assign(&id, "some", &list)?;
            }
        }
        self.changed_library();
        Ok((item, added))
    }

    pub fn library_mcp_update(&self, id: &str, mut server: McpServer) -> RpcResult<LibraryItem> {
        let row = self.db.lib_row(id)?;
        if row.kind != "mcp" {
            return Err(RpcErr::invalid("that is not an MCP server"));
        }
        // A form that doesn't know about sign-ins keeps the one it has, for the same site.
        let had = self.library_item(id)?.mcp.map(|o| (o.oauth, o.url)).unwrap_or_default();
        if server.oauth.is_empty()
            && !had.0.is_empty()
            && reqwest::Url::parse(&had.1).ok().map(|u| u.origin())
                == reqwest::Url::parse(server.url.trim()).ok().map(|u| u.origin())
        {
            server.oauth = had.0.clone();
        }
        self.check_mcp(&mut server)?;
        self.oauth_not_shared(&server, Some(id))?;
        server.enabled = true;
        if self.db.lib_rows()?.iter().any(|r| r.kind == "mcp" && r.name == server.name && r.id != id) {
            return Err(RpcErr::invalid(format!(
                "the library has an MCP server called {} already",
                server.name
            )));
        }
        let config = serde_json::to_string(&server)?;
        self.db.lib_set_config(id, &server.name, Some(&config), self.now())?;
        // A sign-in this server no longer uses is dropped, not left sealed in the database.
        if !had.0.is_empty() && had.0 != server.oauth {
            self.oauth_drop(&had.0);
        }
        // A changed server is untested again.
        self.db.lib_set_health(id, "", "", None, self.now())?;
        self.changed_library();
        self.library_item(id)
    }

    /// Test a stored server and keep the result: health, and its tool schemas' size.
    pub async fn library_mcp_test(&self, id: &str) -> RpcResult<McpTest> {
        let item = self.library_item(id)?;
        let server = item.mcp.ok_or_else(|| RpcErr::invalid("that is not an MCP server"))?;
        if !server.oauth.is_empty()
            && let Err(e) = self.oauth_fresh(&server.oauth, false).await
        {
            self.db.lib_set_health(id, "failing", &short(&e.message, 200), None, self.now())?;
            self.changed_library();
            return Ok(McpTest {
                ok: false,
                server: String::new(),
                tools: vec![],
                error: e.message,
                tokens: 0,
            });
        }
        let test = match self.mcp_resolved(&server) {
            Ok(s) => crate::botcfg::mcp_test(&s).await,
            Err(e) => {
                McpTest { ok: false, server: String::new(), tools: vec![], error: e.message, tokens: 0 }
            }
        };
        let note = if test.ok {
            format!("{} {}", test.tools.len(), if test.tools.len() == 1 { "tool" } else { "tools" })
        } else {
            short(&test.error, 200)
        };
        let tokens = test.ok.then_some(test.tokens as i64);
        self.db.lib_set_health(id, if test.ok { "ok" } else { "failing" }, &note, tokens, self.now())?;
        self.changed_library();
        Ok(test)
    }

    pub fn library_delete(&self, id: &str) -> RpcResult<()> {
        let item = self.library_item(id)?;
        if item.source == "builtin" {
            return Err(RpcErr::refused("Bosun's own tools are switched off per agent, not deleted"));
        }
        match item.kind.as_str() {
            "tool" => return Err(RpcErr::refused("a tool is removed in its setup (Remove uninstalls it)")),
            "skill" => {
                let path = PathBuf::from(&item.path);
                if item.source == "library" {
                    // Only ever a folder inside the library.
                    if path.starts_with(self.library_dir().join("skills")) && path.is_dir() {
                        std::fs::remove_dir_all(&path)?;
                    }
                } else if path.is_dir() {
                    std::fs::remove_dir_all(&path)?;
                } else if path.is_file() {
                    std::fs::remove_file(&path)?;
                }
            }
            _ => {}
        }
        self.db.lib_delete(id)?;
        // A connector's sign-in goes with it.
        if let Some(m) = item.mcp.filter(|m| !m.oauth.is_empty()) {
            self.oauth_drop(&m.oauth);
        }
        self.changed_library();
        Ok(())
    }

    // ---- tools ----
    /// Every local tool has its row.
    fn ensure_tool_rows(&self) -> RpcResult<()> {
        self.db.lib_insert(TOOL_IMAGES, "tool", "Image generation", "none", None, self.now())
    }

    /// Bots that have a tool.
    pub fn tool_bots(&self, tool: &str) -> RpcResult<Vec<String>> {
        let item = self.library_item(&format!("tool:{tool}"))?;
        self.item_bots(&item)
    }

    // ---- turns ----
    /// Lay out a bot's skills where its agent loads them: a plugin folder of its own
    /// (`.claude-plugin/plugin.json` and `skills/<name>`, each a copy of the skill's folder with only
    /// harmless front matter, or a SKILL.md made from an old single file). Rewritten only where it
    /// changed. `None` when the bot has no skills.
    pub fn lay_out_skills(&self, bot: &Bot) -> RpcResult<Option<(PathBuf, Vec<SkillRef>)>> {
        let root = self.config.home.join("bots").join(&bot.id).join("agent-skills");
        // The bot's folder is its own: a link it put in place of these folders is removed, never
        // followed (the daemon would otherwise delete and write where it points).
        let home = &self.config.home;
        for p in [root.join(".claude-plugin/plugin.json"), root.join("skills"), root.join(".stamps")] {
            crate::safefs::unlink_below(home, &p)?;
        }
        let skills = self.bot_skills(&bot.id);
        if skills.is_empty() {
            if root.exists() {
                std::fs::remove_dir_all(&root)?;
            }
            return Ok(None);
        }
        let manifest = root.join(".claude-plugin/plugin.json");
        let want = serde_json::json!({
            "name": PLUGIN_NAME,
            "version": "1.0.0",
            "description": "Skills the owner gave this agent in Bosun's library.",
            "author": { "name": "Bosun" },
        })
        .to_string();
        if std::fs::read_to_string(&manifest).ok().as_deref() != Some(want.as_str()) {
            crate::safefs::write(home, &manifest, want.as_bytes())?;
        }
        let dir = root.join("skills");
        crate::safefs::make_dir(home, &dir)?;
        let names: HashSet<&str> = skills.iter().map(|s| s.name.as_str()).collect();
        for e in std::fs::read_dir(&dir)?.flatten() {
            let n = e.file_name().to_string_lossy().to_string();
            if !names.contains(n.as_str()) {
                remove_any(&e.path())?;
                let _ = std::fs::remove_file(root.join(".stamps").join(&n));
            }
        }
        // A copy, never a link: the copy's front matter has only harmless keys, so a skill can't
        // pre-approve tools (`allowed-tools`) or run hooks. Made again when its source changes.
        let stamps = root.join(".stamps");
        crate::safefs::make_dir(home, &stamps)?;
        for s in &skills {
            let at = dir.join(&s.name);
            let stamp_file = stamps.join(&s.name);
            match &s.dir {
                Some(src) => {
                    let stamp = source_stamp(&s.name, src);
                    let fresh = !std::fs::symlink_metadata(&at).is_ok_and(|m| m.is_symlink())
                        && at.join("SKILL.md").is_file()
                        && std::fs::read_to_string(&stamp_file).ok().as_deref() == Some(stamp.as_str());
                    if !fresh {
                        copy_skill(&s.name, src, &at)?;
                        crate::safefs::write(home, &stamp_file, stamp.as_bytes())?;
                    }
                }
                None => {
                    let stem =
                        s.file.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                    let text =
                        for_agent(&s.name, &to_skill_md(&stem, &read_skill(&s.file).unwrap_or_default()));
                    if std::fs::symlink_metadata(&at).is_ok_and(|m| !m.is_dir()) {
                        remove_any(&at)?;
                    }
                    let md = at.join("SKILL.md");
                    if crate::safefs::read(home, &md).as_deref() != Some(text.as_str()) {
                        crate::safefs::write(home, &md, text.as_bytes())?;
                    }
                }
            }
        }
        Ok(Some((root, skills)))
    }

    /// Does this agent load skills itself? Then the system prompt does not list them.
    pub fn loads_skills(&self, harness: &str) -> bool {
        matches!(harness, "claude" | "codex" | "pi" | "fake") || self.config.demo
    }

    /// What a bot whose agent does not load skills itself is told about them, by path.
    pub fn skills_context(&self, bot: &Bot) -> String {
        if self.loads_skills(&bot.harness) {
            return String::new();
        }
        let skills = self.bot_skills(&bot.id);
        if skills.is_empty() {
            return String::new();
        }
        let mut out = String::from(
            "## Skills\nThese are your skills: the tools and know-how the owner gave you. \
             Read a skill's file before doing that kind of work. When the owner mentions a tool \
             they gave you, look here first.\n",
        );
        for s in skills {
            if s.description.is_empty() {
                out.push_str(&format!("- {}: {}\n", s.name, s.file.display()));
            } else {
                out.push_str(&format!("- {} ({}): {}\n", s.name, s.file.display(), s.description));
            }
        }
        out
    }

    // ---- the move from bots' own skills and servers ----
    /// Move a bot's own MCP servers (`settings.mcp_servers`) into the library and give them to it.
    pub fn library_take_mcp(&self, bot_id: &str) -> RpcResult<()> {
        let mut bot = self.db.bot(bot_id)?;
        if bot.settings.mcp_servers.is_empty() {
            return Ok(());
        }
        let mut kept = vec![];
        for m in std::mem::take(&mut bot.settings.mcp_servers) {
            let on = m.enabled;
            match self.library_mcp_add(m.clone(), &[], true) {
                Ok((item, _)) => {
                    if on {
                        self.library_toggle(&item.id, bot_id, true)?;
                    }
                }
                // Stricter checks than before (a name, a gone vault entry): it stays the bot's
                // own and keeps working as it did (`bot_mcp`), rather than being lost.
                Err(e) => {
                    tracing::warn!(
                        "MCP server {} of {} stays the agent's own: {}",
                        m.name,
                        bot.name,
                        e.message
                    );
                    kept.push(m);
                }
            }
        }
        bot.settings.mcp_servers = kept;
        self.db.save_bot(&bot)?;
        self.hub.changed("bots");
        Ok(())
    }

    /// First start with the library: every bot's skill files become library skills (one per
    /// text, given to the bots that had it switched on), the image tool's skill becomes the tool,
    /// and every bot's MCP servers become library servers. Old files stay where they are and are
    /// no longer read. Safe to run again: equal skills and servers are reused.
    pub fn library_migrate(&self) -> RpcResult<()> {
        if self.db.kv_get(MIGRATED)?.is_some() {
            return Ok(());
        }
        let failed = self.library_migrate_now()?;
        // A step that failed is tried again on the next start; the rest is not done twice.
        if failed == 0 {
            self.db.kv_set(MIGRATED, &self.now().to_string())?;
        }
        Ok(())
    }

    /// Run the move; returns how many steps failed (each is logged, the rest carries on). Each
    /// step that worked is marked done on its own (`library.migrated.<step>`), so a retry after a
    /// failure only does what failed and never turns back on what the owner has since turned off.
    pub fn library_migrate_now(&self) -> RpcResult<u32> {
        self.ensure_tool_rows()?;
        let mut failed = 0;
        let mut step = |key: String, what: &str, run: &mut dyn FnMut() -> RpcResult<()>| {
            let key = format!("{MIGRATED}.{key}");
            if self.db.kv_get(&key).ok().flatten().is_some() {
                return;
            }
            match run() {
                Ok(()) => {
                    let _ = self.db.kv_set(&key, "1");
                }
                Err(e) => {
                    tracing::warn!("library move: {what}: {}", e.message);
                    failed += 1;
                }
            }
        };
        let mut images_bots = vec![];
        for bot in self.db.bots()? {
            let dir = match bot.project_id.as_ref().and_then(|id| self.db.project(id).ok()) {
                Some(p) => PathBuf::from(p.path).join(".bosun/skills"),
                None => self.config.home.join("bots").join(&bot.id).join("skills"),
            };
            let off = |n: &str| bot.settings.skills_off.iter().any(|x| x == n);
            if dir.join(OLD_IMAGES_SKILL).is_file() && !off(OLD_IMAGES_SKILL) {
                images_bots.push(bot.id.clone());
                let tool_file = self.tool_skill_file(TOOL_IMAGES);
                if !tool_file.exists()
                    && let Some(text) = read_skill(&dir.join(OLD_IMAGES_SKILL))
                {
                    step(
                        format!("images-skill.{}", bot.id),
                        &format!("the image tool's skill of {}", bot.name),
                        &mut || {
                            std::fs::create_dir_all(tool_file.parent().unwrap_or(&tool_file))
                                .and_then(|_| std::fs::write(&tool_file, &text))
                                .map_err(RpcErr::internal)
                        },
                    );
                }
            }
            // A project's skills stay in its repo (they show as its items); a bot's own move.
            if bot.project_id.is_none()
                && let Ok(rd) = std::fs::read_dir(&dir)
            {
                let mut names: Vec<String> = rd
                    .flatten()
                    .filter(|e| e.path().is_file())
                    .filter_map(|e| e.file_name().into_string().ok())
                    .filter(|n| n.ends_with(".md") && !n.starts_with('.') && n != OLD_IMAGES_SKILL)
                    .collect();
                names.sort();
                for n in names {
                    let Some(text) = read_skill(&dir.join(&n)) else { continue };
                    let md = to_skill_md(&n, &text);
                    let (name, _) = describe(&md, &n);
                    step(format!("skill.{}.{n}", bot.id), &format!("skill {n} of {}", bot.name), &mut || {
                        self.library_skill_add(&name, &md).and_then(|(item, _)| {
                            if off(&n) {
                                Ok(())
                            } else {
                                self.library_toggle(&item.id, &bot.id, true).map(|_| ())
                            }
                        })
                    });
                }
            }
            step(format!("mcp.{}", bot.id), &format!("MCP servers of {}", bot.name), &mut || {
                self.library_take_mcp(&bot.id)
            });
        }
        if !images_bots.is_empty() {
            step("images-bots".into(), "the image tool's agents", &mut || {
                self.tool_bots("images").and_then(|mut list| {
                    list.extend(images_bots.iter().cloned());
                    list.sort();
                    list.dedup();
                    self.library_assign(TOOL_IMAGES, "some", &list).map(|_| ())
                })
            });
        }
        // Project skills get their rows (and their bots) now, while `skills_off` is read.
        step("project-skills".into(), "project skills", &mut || self.library_items().map(|_| ()));
        Ok(failed)
    }

    /// Undo "Added X to Y": take the item from the bot again, and mark the line.
    pub fn library_undo(&self, message_id: &str) -> RpcResult<Message> {
        let mut m = self.db.message(message_id)?;
        let mut found = None;
        for b in m.blocks.iter_mut() {
            if let Block::LibraryAdded { item_id, bot_id, undone, .. } = b
                && !*undone
            {
                found = Some((item_id.clone(), bot_id.clone()));
                *undone = true;
            }
        }
        let Some((item_id, bot_id)) = found else { return Err(RpcErr::refused("nothing to undo there")) };
        self.library_toggle(&item_id, &bot_id, false)?;
        self.db.save_message(&m)?;
        self.hub.changed(format!("chat:{}", m.chat_id));
        Ok(m)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_front_matter() {
        assert_eq!(slug("Deploy notes.md"), "deploy-notes");
        assert_eq!(slug("../x"), "x");
        assert_eq!(slug("!!!"), "skill");
        assert!(
            skill_name_ok("deploy-2")
                && !skill_name_ok("Deploy")
                && !skill_name_ok("a/b")
                && !skill_name_ok("")
        );
        let t = "---\nname: draw\ndescription: >\n  Draw pictures\n  on this computer.\n---\n# Draw\nbody\n";
        let fm = front_matter(t).unwrap();
        assert_eq!(fm["name"], "draw");
        assert_eq!(fm["description"], "Draw pictures on this computer.");
        assert_eq!(body(t), "# Draw\nbody\n");
        assert_eq!(describe(t, "x"), ("draw".into(), "Draw pictures on this computer.".into()));
    }

    #[test]
    fn an_old_skill_gets_front_matter_and_keeps_its_text() {
        let md = to_skill_md("Deploy.md", "# Deploy\nHow to ship: run make.\n");
        assert_eq!(
            md,
            "---\nname: deploy\ndescription: \"How to ship: run make.\"\n---\n\n# Deploy\nHow to ship: run make.\n"
        );
        let fm = front_matter(&md).unwrap();
        assert_eq!(fm["description"], "How to ship: run make.");
        let with = "---\nname: x\ndescription: Does x.\n---\nBody";
        assert_eq!(to_skill_md("x.md", with), with);
        let only_title = to_skill_md("t.md", "# Title only\n");
        assert!(only_title.contains("description: Title only"), "{only_title}");
    }

    #[test]
    fn paths_inside_a_skill() {
        assert!(safe_rel("scripts/run.sh").is_ok());
        for bad in ["../x", "/etc/passwd", "a/../../b", "", "a\\b", "./x"] {
            assert!(safe_rel(bad).is_err(), "{bad}");
        }
    }
}
