//! Memory in three layers: core memory (one Markdown file, always in the prompt, changed a line
//! at a time), chat summaries (files written when a chat is cleared, listed in the prompt) and the
//! archive of cleared messages (searched with `chat_search`). Plus a history of the core file the
//! bot cannot touch, a journal the daemon keeps, and the nightly tidy-up.

use std::path::PathBuf;
use std::sync::Arc;

use bosun_proto::*;
use serde::{Deserialize, Serialize};

use crate::Daemon;
use crate::error::{RpcErr, RpcResult};

/// Memory past this many characters (about 2k tokens) asks the bot to shrink it.
pub const SOFT_CAP_CHARS: usize = 8000;
/// Lines of core memory loaded into a prompt.
pub const LOAD_CAP_LINES: usize = 150;
/// Versions kept per bot or group.
const HISTORY_KEEP: i64 = 50;
/// A new line this close to one already there is a copy.
const SAME_LINE: f64 = 0.8;
/// Chat summaries listed in the prompt.
const CHAT_INDEX: usize = 10;

/// Whose memory.
#[derive(Debug, Clone)]
pub enum Owner {
    Bot(Box<Bot>),
    Group(String),
}

impl Owner {
    pub fn key(&self) -> String {
        match self {
            Owner::Bot(b) => format!("bot:{}", b.id),
            Owner::Group(id) => format!("group:{id}"),
        }
    }
}

/// The memory a session was started with, or last told about.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Snapshot {
    pub bot: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    /// The "Earlier chats" index and (for agents that don't load skills) the skills list: in the
    /// system prompt too, so kept as the session saw them. `None` in sessions from before.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chats: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skills: Option<String>,
}

impl Snapshot {
    /// What an older snapshot did not keep, taken from `now`.
    pub fn filled(mut self, now: &Snapshot) -> Self {
        if self.chats.is_none() {
            self.chats = now.chats.clone();
        }
        if self.skills.is_none() {
            self.skills = now.skills.clone();
        }
        self
    }
    pub fn to_json(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }
    pub fn from_json(s: &str) -> Option<Self> {
        serde_json::from_str(s).ok()
    }
}

/// The first lines of a memory file, and how many more were left out.
pub fn load_capped(text: &str) -> String {
    let lines: Vec<&str> = text.trim_end().lines().collect();
    if lines.len() <= LOAD_CAP_LINES {
        return text.trim().to_string();
    }
    format!(
        "{}\n(memory has {} more lines not loaded: merge or forget lines to bring them in)",
        lines[..LOAD_CAP_LINES].join("\n").trim(),
        lines.len() - LOAD_CAP_LINES
    )
}

/// What changed between two memories, as "+ line" / "− line", for the next prompt.
pub fn diff_note(before: &Snapshot, now: &Snapshot) -> Option<String> {
    let mut out = vec![];
    let mut lines = |a: &str, b: &str, tag: &str| {
        let old: Vec<&str> = a.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
        let new: Vec<&str> = b.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
        for l in &new {
            if !old.contains(l) {
                out.push(format!("+ {tag}{l}"));
            }
        }
        for l in &old {
            if !new.contains(l) {
                out.push(format!("− {tag}{l}"));
            }
        }
    };
    lines(&before.bot, &now.bot, "");
    lines(before.group.as_deref().unwrap_or(""), now.group.as_deref().unwrap_or(""), "(group) ");
    // Only list entries: their headings are the same each time.
    let entries = |s: &Option<String>| {
        s.as_deref().unwrap_or("").lines().filter(|l| l.starts_with("- ")).collect::<Vec<_>>().join("\n")
    };
    lines(&entries(&before.chats), &entries(&now.chats), "(earlier chats) ");
    lines(&entries(&before.skills), &entries(&now.skills), "(skills) ");
    if out.is_empty() {
        return None;
    }
    // A long diff is cut: the bot can read the whole file with memory_read.
    let more = out.len().saturating_sub(40);
    out.truncate(40);
    if more > 0 {
        out.push(format!("(and {more} more changes; read it all with memory_read)"));
    }
    Some(format!("[Memory changed since we last spoke:\n{}]", out.join("\n")))
}

/// Words of a line, for comparing: lower case, without the date and where it came from.
fn tokens(line: &str) -> Vec<String> {
    let line = line.split(" · from:").next().unwrap_or(line);
    let line = line.trim().trim_start_matches(['-', '*']).trim();
    let line = strip_date(line);
    let mut words: Vec<String> =
        line.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_lowercase).collect();
    words.sort();
    words.dedup();
    words
}

fn strip_date(line: &str) -> &str {
    let b = line.as_bytes();
    let is_date = b.len() >= 10
        && b[..10]
            .iter()
            .enumerate()
            .all(|(i, c)| if i == 4 || i == 7 { *c == b'-' } else { c.is_ascii_digit() });
    if is_date { line[10..].trim_start() } else { line }
}

/// How alike two lines are: shared words over all words (0 to 1).
pub fn similarity(a: &str, b: &str) -> f64 {
    let (a, b) = (tokens(a), tokens(b));
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    let shared = a.iter().filter(|w| b.contains(w)).count() as f64;
    shared / (a.len() + b.len()) as f64 * 2.0
}

/// A line that holds a fact (not a heading or blank).
fn is_fact(line: &str) -> bool {
    let t = line.trim();
    !t.is_empty() && !t.starts_with('#')
}

/// The fact lines that contain every word of `words` (case ignored), with their index.
fn matching<'a>(lines: &'a [String], words: &str) -> Vec<(usize, &'a String)> {
    let want: Vec<String> = words.split_whitespace().map(str::to_lowercase).collect();
    if want.is_empty() {
        return vec![];
    }
    lines
        .iter()
        .enumerate()
        .filter(|(_, l)| is_fact(l))
        .filter(|(_, l)| {
            let low = l.to_lowercase();
            want.iter().all(|w| low.contains(w.as_str()))
        })
        .collect()
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A short stable id for a line, for the tidy-up's references.
pub fn line_hash(line: &str) -> String {
    use sha2::{Digest, Sha256};
    hex::encode(Sha256::digest(line.trim().as_bytes()))[..4].to_string()
}

/// One operation of a tidy-up plan.
#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum TidyOp {
    Merge { refs: Vec<String>, text: String },
    Retire { r#ref: String },
}

/// Apply a tidy-up plan to a memory. Returns the new text, the lines taken out, and how many
/// merges and retirements there were. Refused whole when a reference is unknown or used twice, or
/// when more than a quarter of the fact lines would go.
pub fn apply_tidy(text: &str, ops: &[TidyOp]) -> Result<(String, Vec<String>, u32, u32), String> {
    let lines: Vec<String> = text.lines().map(str::to_string).collect();
    let refs: Vec<(String, usize)> = lines
        .iter()
        .enumerate()
        .filter(|(_, l)| is_fact(l))
        .enumerate()
        .map(|(n, (i, l))| (format!("L{}#{}", n + 1, line_hash(l)), i))
        .collect();
    let facts = refs.len();
    let find = |r: &str| refs.iter().find(|(k, _)| k == r.trim()).map(|(_, i)| *i);
    let mut used = std::collections::HashSet::new();
    let mut replace: std::collections::HashMap<usize, String> = Default::default();
    let mut drop = std::collections::HashSet::new();
    let (mut merged, mut retired) = (0u32, 0u32);
    for op in ops {
        match op {
            TidyOp::Merge { refs: rs, text } => {
                let text = one_line(text);
                if text.is_empty() || rs.len() < 2 {
                    return Err("a merge needs two or more lines and the merged text".into());
                }
                let mut idx = vec![];
                for r in rs {
                    let i = find(r).ok_or_else(|| format!("no line {r}"))?;
                    if !used.insert(i) {
                        return Err(format!("line {r} is used twice"));
                    }
                    idx.push(i);
                }
                idx.sort();
                let line = if text.starts_with("- ") { text } else { format!("- {text}") };
                replace.insert(idx[0], line);
                drop.extend(idx[1..].iter().copied());
                merged += 1;
            }
            TidyOp::Retire { r#ref } => {
                let i = find(r#ref).ok_or_else(|| format!("no line {}", r#ref))?;
                if !used.insert(i) {
                    return Err(format!("line {} is used twice", r#ref));
                }
                drop.insert(i);
                retired += 1;
            }
        }
    }
    let max = facts / 4;
    if drop.len() > max {
        return Err(format!(
            "the plan takes out {} of {facts} lines; at most {max} may go in one tidy-up",
            drop.len()
        ));
    }
    let mut out = vec![];
    let mut removed = vec![];
    for (i, l) in lines.iter().enumerate() {
        if drop.contains(&i) {
            removed.push(l.clone());
        } else if let Some(new) = replace.get(&i) {
            removed.push(l.clone());
            out.push(new.clone());
        } else {
            out.push(l.clone());
        }
    }
    let mut text = out.join("\n");
    if !text.is_empty() {
        text.push('\n');
    }
    Ok((text, removed, merged, retired))
}

/// The JSON array in a model's reply.
pub fn parse_tidy(reply: &str) -> Result<Vec<TidyOp>, String> {
    let (Some(a), Some(b)) = (reply.find('['), reply.rfind(']')) else {
        return Err("the reply had no list of operations".into());
    };
    if b < a {
        return Err("the reply had no list of operations".into());
    }
    serde_json::from_str(&reply[a..=b]).map_err(|e| format!("the operations could not be read: {e}"))
}

/// Should a bot be tidied now: between 3 and 6 AM local time, at its own minute in that window.
pub fn tidy_due(local_hour: u32, local_minute: u32, bot_id: &str) -> bool {
    if !(3..6).contains(&local_hour) {
        return false;
    }
    let slot = bot_id.bytes().fold(0u32, |h, b| h.wrapping_mul(31).wrapping_add(b as u32)) % 170;
    (local_hour - 3) * 60 + local_minute >= slot
}

impl Daemon {
    /// Today in the host's timezone, `YYYY-MM-DD`.
    pub fn local_date(&self) -> String {
        self.local_time().format("%Y-%m-%d").to_string()
    }

    pub fn local_time(&self) -> chrono::DateTime<chrono_tz::Tz> {
        let tz: chrono_tz::Tz = crate::routines::host_timezone().parse().unwrap_or(chrono_tz::UTC);
        chrono::DateTime::from_timestamp_millis(self.now()).unwrap_or_default().with_timezone(&tz)
    }

    /// The folder of a bot's own memory files (chat summaries, the journal and `archive.md`):
    /// `.bosun/memory/<bot>/` in its project (next to `<bot>.md`), or its folder in the Bosun
    /// home. Only works out the path: the move from older layouts is `move_project_memory`.
    pub fn memory_dir(&self, bot: &Bot) -> PathBuf {
        let path = self.memory_path(bot);
        let shared = path.parent().map(PathBuf::from).unwrap_or_default();
        if bot.project_id.is_none() {
            return shared;
        }
        shared.join(path.file_stem().unwrap_or_default())
    }

    /// At start: each project's older shared `.bosun/memory/{chats,journal,archive.md}` move into
    /// its bot's own folder, and older gitignores get the journal line. A session running on
    /// the old paths is told of the new ones by the memory note.
    pub fn move_project_memory(&self) {
        for bot in self.db.bots().unwrap_or_default().into_iter().filter(|b| b.project_id.is_some()) {
            self.move_bot_memory(&bot);
        }
    }

    /// One project bot's move (at start, and when a repo with the older layout is added).
    pub fn move_bot_memory(&self, bot: &Bot) {
        let own = self.memory_dir(bot);
        let Some(shared) = own.parent() else { return };
        // A repo that is gone (deleted, a drive not mounted) is left alone, not made again.
        let Some(repo) = shared.parent().and_then(|p| p.parent()).filter(|r| r.is_dir()) else { return };
        if let Err(e) = crate::workers::ensure_project_dir(repo) {
            tracing::warn!("{}: {e}", repo.display());
        }
        for name in ["chats", "journal", "archive.md"] {
            let old = shared.join(name);
            if old.exists() && !own.join(name).exists() {
                let _ = std::fs::create_dir_all(&own);
                if let Err(e) = std::fs::rename(&old, own.join(name)) {
                    tracing::warn!("{} not moved into {}: {e}", old.display(), own.display());
                }
            }
        }
    }

    fn owner_path(&self, owner: &Owner) -> PathBuf {
        match owner {
            Owner::Bot(b) => self.memory_path(b),
            Owner::Group(id) => self.config.home.join("groups").join(id).join("memory.md"),
        }
    }

    pub fn owner_for(&self, bot_id: Option<&str>, chat_id: Option<&str>) -> RpcResult<Owner> {
        match (bot_id, chat_id) {
            (Some(b), _) => Ok(Owner::Bot(Box::new(self.db.bot(b)?))),
            (None, Some(c)) => {
                self.group_chat(c)?;
                Ok(Owner::Group(c.to_string()))
            }
            _ => Err(RpcErr::invalid("give bot_id or chat_id")),
        }
    }

    pub fn mem_read(&self, owner: &Owner) -> String {
        std::fs::read_to_string(self.owner_path(owner)).unwrap_or_default()
    }

    /// Write a main memory file and keep the version. `source` says who changed it.
    pub fn mem_save(&self, owner: &Owner, text: &str, source: &str) -> RpcResult<()> {
        let before = self.mem_read(owner);
        let path = self.owner_path(owner);
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(RpcErr::internal)?;
        }
        std::fs::write(&path, text).map_err(RpcErr::internal)?;
        if before != text {
            let key = owner.key();
            if self.db.memory_versions(&key)?.is_empty() && !before.trim().is_empty() {
                self.db.add_memory_version(&key, self.now(), "start", &before, HISTORY_KEEP)?;
            }
            self.db.add_memory_version(&key, self.now(), source, text, HISTORY_KEEP)?;
        }
        match owner {
            Owner::Bot(b) => self.hub.changed(format!("memory:{}", b.id)),
            Owner::Group(id) => self.hub.changed(format!("group-memory:{id}")),
        }
        Ok(())
    }

    /// Add one dated fact. Refuses a near-copy of a line already there.
    pub fn memory_add(&self, owner: &Owner, fact: &str, from: Option<&str>) -> Result<String, String> {
        self.memory_add_as(owner, fact, from, "bot")
    }

    /// `memory_add`, with `source` naming who changed it in the history ("bot", "owner").
    pub fn memory_add_as(
        &self,
        owner: &Owner,
        fact: &str,
        from: Option<&str>,
        source: &str,
    ) -> Result<String, String> {
        let fact = one_line(fact.trim().trim_start_matches("- "));
        if fact.is_empty() {
            return Err("give the fact to remember".into());
        }
        let text = self.mem_read(owner);
        if let Some(same) = text.lines().filter(|l| is_fact(l)).find(|l| similarity(l, &fact) >= SAME_LINE) {
            return Err(format!(
                "Not added: memory already has {:?}. Use memory_replace to change that line.",
                same.trim()
            ));
        }
        let from = from.map(|f| format!(" · from: {f}")).unwrap_or_default();
        let line = format!("- {} {fact}{from}", self.local_date());
        let mut new = text.trim_end().to_string();
        if !new.is_empty() {
            new.push('\n');
        }
        new.push_str(&line);
        new.push('\n');
        self.mem_save(owner, &new, source).map_err(|e| e.message)?;
        Ok(match over_cap(&new) {
            Some(note) => format!("Added. {note}"),
            None => "Added.".into(),
        })
    }

    /// Remove the one line that has all these words.
    pub fn memory_forget(&self, owner: &Owner, words: &str) -> Result<String, String> {
        let text = self.mem_read(owner);
        let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
        let i = self.one_match(&lines, words)?;
        let gone = lines.remove(i);
        let mut new = lines.join("\n");
        if !new.is_empty() {
            new.push('\n');
        }
        self.mem_save(owner, &new, "bot").map_err(|e| e.message)?;
        Ok(format!("Forgot {:?}.", gone.trim()))
    }

    /// Put a new line in place of the one that has these words.
    pub fn memory_replace(
        &self,
        owner: &Owner,
        old: &str,
        fact: &str,
        from: Option<&str>,
    ) -> Result<String, String> {
        let fact = one_line(fact.trim().trim_start_matches("- "));
        if fact.is_empty() {
            return Err("give the new line".into());
        }
        let text = self.mem_read(owner);
        let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
        let i = self.one_match(&lines, old)?;
        let from = from.map(|f| format!(" · from: {f}")).unwrap_or_default();
        let was = std::mem::replace(&mut lines[i], format!("- {} {fact}{from}", self.local_date()));
        let mut new = lines.join("\n");
        new.push('\n');
        self.mem_save(owner, &new, "bot").map_err(|e| e.message)?;
        let note = over_cap(&new).map(|n| format!(" {n}")).unwrap_or_default();
        Ok(format!("Replaced {:?}.{note}", was.trim()))
    }

    fn one_match(&self, lines: &[String], words: &str) -> Result<usize, String> {
        let found = matching(lines, words);
        match found.len() {
            0 => Err(format!("No line has all of {words:?}.")),
            1 => Ok(found[0].0),
            _ => Err(format!(
                "{} lines match; give more of the words of the one you mean:\n{}",
                found.len(),
                found.iter().map(|(_, l)| l.trim()).collect::<Vec<_>>().join("\n")
            )),
        }
    }

    /// A bot rewrote a whole memory file. A line it left out is put back (lines go only with
    /// `memory_forget`), so one bad write cannot wipe memory.
    pub fn memory_put_whole(&self, owner: &Owner, text: &str) -> Result<String, String> {
        let old = self.mem_read(owner);
        let kept: Vec<&str> = text.lines().map(str::trim).collect();
        let dropped: Vec<&str> = old.lines().filter(|l| is_fact(l) && !kept.contains(&l.trim())).collect();
        let mut new = text.to_string();
        if !dropped.is_empty() {
            new = text.trim_end().to_string();
            for l in &dropped {
                new.push('\n');
                new.push_str(l);
            }
            new.push('\n');
        }
        self.mem_save(owner, &new, "bot").map_err(|e| e.message)?;
        let mut out = "Memory saved.".to_string();
        if !dropped.is_empty() {
            out.push_str(&format!(
                " {} line(s) you left out were kept; remove a line with memory_forget: {}",
                dropped.len(),
                dropped.iter().map(|l| format!("{:?}", l.trim())).collect::<Vec<_>>().join(", ")
            ));
        }
        if let Some(n) = over_cap(&new) {
            out.push(' ');
            out.push_str(&n);
        }
        Ok(out)
    }

    pub fn memory_history(&self, owner: &Owner) -> RpcResult<Vec<MemoryVersion>> {
        self.db.memory_versions(&owner.key())
    }

    /// Put an earlier version back. It becomes a new version itself, so this can be undone too.
    pub fn memory_restore(&self, owner: &Owner, id: i64) -> RpcResult<()> {
        let v = self
            .db
            .memory_versions(&owner.key())?
            .into_iter()
            .find(|v| v.id == id)
            .ok_or_else(|| RpcErr::not_found("memory version"))?;
        self.mem_save(owner, &v.text, "restore")
    }

    /// Where a line a bot adds in this turn came from, when not the bot's own chat.
    pub fn provenance(&self, ctx: &crate::turns::TurnCtx) -> Option<String> {
        if let Some(run) = &ctx.run_id {
            let name = self
                .db
                .with(|c| {
                    c.query_row(
                        "SELECT r.name FROM runs JOIN routines r ON r.id = runs.routine_id WHERE runs.id = ?1",
                        [run],
                        |r| r.get::<_, String>(0),
                    )
                })
                .unwrap_or_else(|_| "a routine".into());
            return Some(format!("routine {name}"));
        }
        let chat = self.db.chat(&ctx.chat_id).ok()?;
        (chat.kind == ChatKind::Group).then(|| format!("group {}", chat.title))
    }

    // ---- chat summaries ----
    /// Write a chat summary next to the memory and return its path.
    pub fn write_chat_summary(&self, dir: &std::path::Path, title: &str, text: &str) -> RpcResult<PathBuf> {
        let dir = dir.join("chats");
        std::fs::create_dir_all(&dir).map_err(RpcErr::internal)?;
        let stem = format!("{}-{}", self.local_date(), crate::workers::slug(title));
        let mut path = dir.join(format!("{stem}.md"));
        let mut n = 2;
        while path.exists() {
            path = dir.join(format!("{stem}-{n}.md"));
            n += 1;
        }
        std::fs::write(&path, format!("{}\n", text.trim())).map_err(RpcErr::internal)?;
        Ok(path)
    }

    /// The prompt's list of earlier chats: date, title and file, newest first.
    pub fn chat_index(&self, bot: &Bot) -> String {
        let dir = self.memory_dir(bot).join("chats");
        let mut files: Vec<PathBuf> = std::fs::read_dir(&dir)
            .map(|rd| {
                rd.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "md")).collect()
            })
            .unwrap_or_default();
        if files.is_empty() {
            return String::new();
        }
        files.sort();
        files.reverse();
        let total = files.len();
        let mut out = String::from(
            "## Earlier chats\nSummaries of chats that were cleared, newest first. Read a file when you need it; \
             `chat_search` finds the exact words.\n",
        );
        for p in files.iter().take(CHAT_INDEX) {
            let name = p.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
            let date = name.get(..10).unwrap_or("");
            let title = std::fs::read_to_string(p)
                .ok()
                .and_then(|t| {
                    t.lines()
                        .find(|l| !l.trim().is_empty())
                        .map(|l| l.trim_matches(['#', '*', ' ']).to_string())
                })
                .unwrap_or_default();
            out.push_str(&format!("- {date}: {title} ({})\n", p.display()));
        }
        if total > CHAT_INDEX {
            out.push_str(&format!("({} older in {})\n", total - CHAT_INDEX, dir.display()));
        }
        out
    }

    // ---- journal ----
    /// One line in the bot's journal (`journal/YYYY-MM.md`): no model, no cost.
    pub fn journal(&self, bot_id: &str, what: &str, result: &str, link: &str, title: &str) {
        let Ok(bot) = self.db.bot(bot_id) else { return };
        let dir = self.memory_dir(&bot).join("journal");
        if std::fs::create_dir_all(&dir).is_err() {
            return;
        }
        let date = self.local_date();
        let path = dir.join(format!("{}.md", &date[..7]));
        let line = format!("- {date} | {what} | {result} | {link} | {}\n", one_line(title));
        use std::io::Write;
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
            let _ = f.write_all(line.as_bytes());
        }
    }

    // ---- tidy-up ----
    /// Tidy a bot's memory: a run with no tools on the agent's cheapest model proposes merges
    /// and retirements by line id; the daemon checks and applies them.
    pub async fn memory_tidy(self: &Arc<Self>, bot_id: &str) -> RpcResult<TidyResult> {
        let bot = self.db.bot(bot_id)?;
        let owner = Owner::Bot(Box::new(bot.clone()));
        let text = self.mem_read(&owner);
        let mut listed = vec![];
        let mut n = 0;
        for l in text.lines().filter(|l| is_fact(l)) {
            n += 1;
            listed.push(format!("L{n}#{} {}", line_hash(l), l.trim()));
        }
        let done = |note: &str| TidyResult { merged: 0, retired: 0, note: note.into() };
        if n < 2 {
            self.db.kv_set(&format!("tidy:{}", bot.id), &line_hash(&text))?;
            return Ok(done("Nothing to tidy."));
        }
        let prompt = format!(
            "Tidy this memory file. Each line has an id.\n\n{}\n\n\
             Reply with only a JSON array of operations, nothing else:\n\
             - {{\"op\":\"merge\",\"refs\":[\"L1#ab12\",\"L4#cd34\"],\"text\":\"one line that keeps every fact of those lines\"}} \
             for lines that say the same thing or belong together\n\
             - {{\"op\":\"retire\",\"ref\":\"L7#ef56\"}} for a line that is clearly stale or no longer true\n\
             Keep every other line. Never add a fact that is not in the lines. Take out at most a quarter of the lines. \
             Reply [] if nothing needs tidying.",
            listed.join("\n")
        );
        let chat_id = format!("tidy-{}", bot.id);
        self.db.ensure_chat(&chat_id, &ChatKind::Direct, "Memory tidy-up", self.now())?;
        let res = self
            .run_turn(crate::turns::TurnSpec {
                chat_id,
                bot_id: bot.id.clone(),
                prompt,
                unattended: true,
                approval_mode: None,
                extra_system: String::new(),
                run_id: None,
                from_owner: false,
                opts: crate::turns::TurnOpts {
                    hidden: true,
                    fresh: true,
                    raw: true,
                    no_tools: true,
                    cheap: true,
                    ..Default::default()
                },
            })
            .await;
        if let Some(e) = res.error {
            return Err(RpcErr::refused(format!("the tidy-up run failed: {e}")));
        }
        // The memory may have changed while the model thought: refuse a stale plan.
        if self.mem_read(&owner) != text {
            return Err(RpcErr::refused("memory changed during the tidy-up; try again"));
        }
        let ops = match parse_tidy(&res.text) {
            Ok(ops) => ops,
            Err(e) => {
                // Not asked again every night for the same text: only once memory changes.
                self.db.kv_set(&format!("tidy:{}", bot.id), &line_hash(&text))?;
                return Err(RpcErr::refused(e));
            }
        };
        if ops.is_empty() {
            self.db.kv_set(&format!("tidy:{}", bot.id), &line_hash(&text))?;
            return Ok(done("Nothing to tidy."));
        }
        let (new, removed, merged, retired) = apply_tidy(&text, &ops).map_err(RpcErr::refused)?;
        if !removed.is_empty() {
            let path = self.memory_dir(&bot).join("archive.md");
            let mut add = format!("\n## Tidied {}\n", self.local_date());
            for l in &removed {
                add.push_str(l.trim());
                add.push('\n');
            }
            use std::io::Write;
            if let Some(dir) = path.parent() {
                std::fs::create_dir_all(dir).map_err(RpcErr::internal)?;
            }
            let mut f = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&path)
                .map_err(RpcErr::internal)?;
            f.write_all(add.as_bytes()).map_err(RpcErr::internal)?;
        }
        self.mem_save(&owner, &new, "tidy")?;
        self.db.kv_set(&format!("tidy:{}", bot.id), &line_hash(&new))?;
        Ok(TidyResult {
            merged,
            retired,
            note: format!(
                "Merged {merged} and retired {retired}; the old lines are in archive.md. Undo is in the history."
            ),
        })
    }

    /// Has this bot's memory changed since its last tidy-up.
    pub fn memory_changed_since_tidy(&self, bot: &Bot) -> bool {
        let text = self.mem_read(&Owner::Bot(Box::new(bot.clone())));
        let last = self.db.kv_get(&format!("tidy:{}", bot.id)).ok().flatten();
        !text.trim().is_empty() && last.as_deref() != Some(line_hash(&text).as_str())
    }

    /// One pass of the nightly tidy-up: bots whose slot has come, whose memory changed since
    /// their last tidy, that have it on and are not in a turn. At most once a night each.
    pub async fn nightly_tidy_pass(self: &Arc<Self>) {
        let now = self.local_time();
        use chrono::Timelike;
        let today = self.local_date();
        for bot in self.db.bots().unwrap_or_default() {
            if !bot.settings.nightly_tidy || !tidy_due(now.hour(), now.minute(), &bot.id) {
                continue;
            }
            let day_key = format!("tidy_day:{}", bot.id);
            if self.db.kv_get(&day_key).ok().flatten().as_deref() == Some(today.as_str()) {
                continue;
            }
            if self.in_turn(&bot.id) || !self.memory_changed_since_tidy(&bot) {
                continue;
            }
            let _ = self.db.kv_set(&day_key, &today);
            match self.memory_tidy(&bot.id).await {
                Ok(r) => tracing::info!("tidied {}'s memory: {}", bot.name, r.note),
                Err(e) => tracing::warn!("could not tidy {}'s memory: {}", bot.name, e.message),
            }
        }
    }
}

/// The note for a memory past the soft cap.
fn over_cap(text: &str) -> Option<String> {
    let n = text.chars().count();
    (n > SOFT_CAP_CHARS).then(|| {
        format!(
            "Your memory is {n} characters, over the {SOFT_CAP_CHARS} limit: merge lines (memory_replace) \
             and forget stale ones (memory_forget) now."
        )
    })
}

/// Start the nightly tidy-up loop.
pub fn spawn_nightly_tidy(d: Arc<Daemon>) {
    tokio::spawn(async move {
        loop {
            tokio::select! {
                _ = d.shutdown.cancelled() => return,
                _ = tokio::time::sleep(std::time::Duration::from_secs(600)) => {}
            }
            d.nightly_tidy_pass().await;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn near_copies_are_alike_and_others_are_not() {
        assert!(similarity("- 2026-12-01 Use pnpm, not npm.", "use pnpm not npm") >= SAME_LINE);
        assert!(
            similarity("- 2026-12-01 Releases go out Tuesday · from: group X", "Releases go out on Tuesday")
                >= 0.8
        );
        assert!(similarity("Use pnpm", "Use npm") < SAME_LINE);
    }

    #[test]
    fn tidy_merges_retires_and_refuses_bad_plans() {
        let text =
            "# Me\n- a one\n- a one again\n- b two\n- c three\n- d four\n- e five\n- f six\n- g seven\n";
        let r = |n: usize, l: &str| format!("L{n}#{}", line_hash(l));
        let ops = vec![
            TidyOp::Merge {
                refs: vec![r(1, "- a one"), r(2, "- a one again")],
                text: "a one (twice)".into(),
            },
            TidyOp::Retire { r#ref: r(8, "- g seven") },
        ];
        let (new, removed, m, t) = apply_tidy(text, &ops).unwrap();
        assert_eq!((m, t), (1, 1));
        assert!(new.starts_with("# Me\n- a one (twice)\n- b two\n"), "{new}");
        assert!(!new.contains("g seven"));
        assert_eq!(removed.len(), 3);
        // Unknown ids, a line used twice, or too much taken out: refused whole.
        assert!(apply_tidy(text, &[TidyOp::Retire { r#ref: "L1#0000".into() }]).is_err());
        let twice =
            vec![TidyOp::Retire { r#ref: r(3, "- b two") }, TidyOp::Retire { r#ref: r(3, "- b two") }];
        assert!(apply_tidy(text, &twice).is_err());
        let many: Vec<TidyOp> = [(3, "- b two"), (4, "- c three"), (5, "- d four")]
            .iter()
            .map(|(n, l)| TidyOp::Retire { r#ref: r(*n, l) })
            .collect();
        assert!(apply_tidy(text, &many).unwrap_err().contains("at most 2"));
        assert_eq!(parse_tidy("Here: [] ok").unwrap().len(), 0);
        assert!(parse_tidy("no plan").is_err());
    }

    #[test]
    fn diff_and_load_cap() {
        let a = Snapshot { bot: "- x\n- y".into(), ..Default::default() };
        let b = Snapshot { bot: "- x\n- z".into(), group: Some("- g".into()), ..Default::default() };
        let n = diff_note(&a, &b).unwrap();
        assert!(n.contains("+ - z") && n.contains("− - y") && n.contains("+ (group) - g"), "{n}");
        assert_eq!(diff_note(&a, &a), None);
        let long: String = (0..200).map(|i| format!("- line {i}\n")).collect();
        let capped = load_capped(&long);
        assert!(capped.contains("- line 149") && !capped.contains("- line 150"));
        assert!(capped.contains("50 more lines not loaded"));
    }

    #[test]
    fn tidy_slots_fall_between_three_and_six() {
        assert!(!tidy_due(2, 59, "bot_a"));
        assert!(!tidy_due(6, 0, "bot_a"));
        assert!(tidy_due(5, 59, "bot_a"));
    }
}
