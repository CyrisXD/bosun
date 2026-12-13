//! What a bot is set up with beyond its core fields: its skills folder, its memory files, extra
//! MCP servers, and the words that explain a cron schedule.

use std::path::{Path, PathBuf};
use std::time::Duration;

use bosun_proto::*;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

use crate::Daemon;
use crate::error::{RpcErr, RpcResult};

/// A plain Markdown file name: no folders, nothing hidden.
fn md_name(name: &str) -> RpcResult<&str> {
    let ok = name.ends_with(".md")
        && name.len() > 3
        && !name.starts_with('.')
        && Path::new(name).components().count() == 1
        && !name.contains(['/', '\\']);
    if ok { Ok(name) } else { Err(RpcErr::invalid(format!("\"{name}\" is not a Markdown file name"))) }
}

fn modified_ms(path: &Path) -> i64 {
    std::fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn md_files(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .map(|rd| {
            rd.flatten()
                .filter(|e| e.path().is_file())
                .filter_map(|e| e.file_name().into_string().ok())
                .filter(|n| md_name(n).is_ok())
                .collect()
        })
        .unwrap_or_default();
    names.sort();
    names
}

/// The `description:` line of a skill's front matter, so a bot knows what each skill is for
/// without opening it. Cut short so a long one does not crowd the prompt.
fn skill_description(path: &Path) -> Option<String> {
    let text = std::fs::read_to_string(path).ok()?;
    let line = text.lines().take(40).find_map(|l| l.trim().strip_prefix("description:"))?;
    let full = line.trim().trim_matches('"').trim();
    if full.is_empty() {
        return None;
    }
    let mut d: String = full.chars().take(300).collect();
    if full.chars().count() > 300 {
        d.push('…');
    }
    Some(d)
}

impl Daemon {
    // ---- skills ----
    /// Where a bot's skills live: in its project (`.bosun/skills`), or in its own folder.
    pub fn skills_dir(&self, bot: &Bot) -> PathBuf {
        match bot.project_id.as_ref().and_then(|id| self.db.project(id).ok()) {
            Some(p) => PathBuf::from(p.path).join(".bosun/skills"),
            None => self.config.home.join("bots").join(&bot.id).join("skills"),
        }
    }

    pub fn skills(&self, bot_id: &str) -> RpcResult<Vec<Skill>> {
        let bot = self.db.bot(bot_id)?;
        let dir = self.skills_dir(&bot);
        Ok(md_files(&dir)
            .into_iter()
            .map(|name| {
                let text = std::fs::read_to_string(dir.join(&name)).unwrap_or_default();
                let description = text
                    .lines()
                    .map(str::trim)
                    .find(|l| !l.is_empty() && !l.starts_with('#') && !l.starts_with("---"))
                    .unwrap_or("")
                    .chars()
                    .take(140)
                    .collect();
                Skill { enabled: !bot.settings.skills_off.contains(&name), name, description }
            })
            .collect())
    }

    pub fn skill_read(&self, bot_id: &str, name: &str) -> RpcResult<String> {
        let bot = self.db.bot(bot_id)?;
        std::fs::read_to_string(self.skills_dir(&bot).join(md_name(name)?))
            .map_err(|_| RpcErr::not_found("skill"))
    }

    pub fn skill_write(&self, bot_id: &str, name: &str, text: &str) -> RpcResult<()> {
        let bot = self.db.bot(bot_id)?;
        let dir = self.skills_dir(&bot);
        std::fs::create_dir_all(&dir)?;
        std::fs::write(dir.join(md_name(name)?), text)?;
        self.hub.changed(format!("skills:{bot_id}"));
        Ok(())
    }

    pub fn skill_set(&self, bot_id: &str, name: &str, enabled: bool) -> RpcResult<Vec<Skill>> {
        let mut bot = self.db.bot(bot_id)?;
        md_name(name)?;
        bot.settings.skills_off.retain(|n| n != name);
        if !enabled {
            bot.settings.skills_off.push(name.to_string());
        }
        self.db.save_bot(&bot)?;
        self.hub.changed("bots");
        self.skills(bot_id)
    }

    /// Delete a skill file. A project's skills are shared by its bots, so it goes for all of them.
    pub fn skill_delete(&self, bot_id: &str, name: &str) -> RpcResult<Vec<Skill>> {
        let mut bot = self.db.bot(bot_id)?;
        let file = md_name(name)?;
        let path = self.skills_dir(&bot).join(file);
        if !path.exists() {
            return Err(RpcErr::not_found("skill"));
        }
        std::fs::remove_file(path)?;
        if bot.settings.skills_off.iter().any(|n| *n == file) {
            bot.settings.skills_off.retain(|n| *n != file);
            self.db.save_bot(&bot)?;
            self.hub.changed("bots");
        }
        self.hub.changed(format!("skills:{bot_id}"));
        self.skills(bot_id)
    }

    /// What a bot is told about its skills: the ones switched on, by path.
    pub fn skills_context(&self, bot: &Bot) -> String {
        let dir = self.skills_dir(bot);
        let on: Vec<String> =
            md_files(&dir).into_iter().filter(|n| !bot.settings.skills_off.contains(n)).collect();
        if on.is_empty() {
            return String::new();
        }
        let mut out = String::from(
            "## Skills\nThese are your skills: the tools and know-how the owner gave you. \
             Read a skill file before doing that kind of work. When the owner mentions a tool \
             they gave you, look here first.\n",
        );
        for n in on {
            let path = if bot.project_id.is_some() {
                format!(".bosun/skills/{n}")
            } else {
                dir.join(&n).display().to_string()
            };
            match skill_description(&dir.join(&n)) {
                Some(d) => out.push_str(&format!("- {path}: {d}\n")),
                None => out.push_str(&format!("- {path}\n")),
            }
        }
        out
    }

    // ---- memory files ----
    /// The bot's memory files: the main one first, then other Markdown files next to it.
    pub fn memory_files(&self, bot_id: &str) -> RpcResult<Vec<MemoryFile>> {
        let bot = self.db.bot(bot_id)?;
        let main = self.memory_path(&bot);
        let dir = main.parent().map(Path::to_path_buf).unwrap_or_default();
        let main_name = main.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        let file = |name: String, is_main: bool| {
            let path = dir.join(&name);
            MemoryFile {
                size: std::fs::metadata(&path).map(|m| m.len() as u32).unwrap_or(0),
                updated_at: modified_ms(&path),
                name,
                main: is_main,
            }
        };
        let mut out = vec![file(main_name.clone(), true)];
        out.extend(md_files(&dir).into_iter().filter(|n| n != &main_name).map(|n| file(n, false)));
        Ok(out)
    }

    fn memory_file_path(&self, bot: &Bot, name: Option<&str>) -> RpcResult<PathBuf> {
        let main = self.memory_path(bot);
        match name.filter(|n| !n.is_empty()) {
            None => Ok(main),
            Some(n) => Ok(main.parent().map(Path::to_path_buf).unwrap_or_default().join(md_name(n)?)),
        }
    }

    pub fn memory_file_read(&self, bot_id: &str, name: Option<&str>) -> RpcResult<String> {
        let bot = self.db.bot(bot_id)?;
        Ok(std::fs::read_to_string(self.memory_file_path(&bot, name)?).unwrap_or_default())
    }

    pub fn memory_file_write(&self, bot_id: &str, name: Option<&str>, text: &str) -> RpcResult<()> {
        let bot = self.db.bot(bot_id)?;
        let path = self.memory_file_path(&bot, name)?;
        if path == self.memory_path(&bot) {
            return self.mem_save(&crate::memory::Owner::Bot(Box::new(bot)), text, "owner");
        }
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(path, text)?;
        self.hub.changed(format!("memory:{bot_id}"));
        Ok(())
    }

    pub fn memory_file_delete(&self, bot_id: &str, name: &str) -> RpcResult<()> {
        let bot = self.db.bot(bot_id)?;
        let path = self.memory_file_path(&bot, Some(name))?;
        if path.exists() {
            std::fs::remove_file(path)?;
        }
        self.hub.changed(format!("memory:{bot_id}"));
        Ok(())
    }

    // ---- settings ----
    /// Check and tidy settings before they are stored.
    pub fn clean_settings(&self, mut s: BotSettings) -> RpcResult<BotSettings> {
        s.effort = s.effort.trim().to_lowercase();
        if !["", "low", "medium", "high"].contains(&s.effort.as_str()) {
            return Err(RpcErr::invalid("effort is low, medium or high (or empty for the agent's own)"));
        }
        s.max_workers = s.max_workers.clamp(1, 10);
        s.worker_harness = s.worker_harness.trim().to_string();
        if !s.worker_harness.is_empty() {
            self.harness(&s.worker_harness)?;
        }
        s.worker_model = s.worker_model.trim().to_string();
        let mut seen = std::collections::HashSet::new();
        for m in &mut s.mcp_servers {
            m.name = m.name.trim().to_string();
            m.command = m.command.trim().to_string();
            m.url = m.url.trim().to_string();
            let plain = !m.name.is_empty()
                && m.name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
            if !plain || m.name == "bosun" {
                return Err(RpcErr::invalid(
                    "an MCP server's name is letters, digits, - and _ (and not \"bosun\")",
                ));
            }
            if !seen.insert(m.name.clone()) {
                return Err(RpcErr::invalid(format!("two MCP servers are named {}", m.name)));
            }
            if m.command.is_empty() == m.url.is_empty() {
                return Err(RpcErr::invalid(format!("{} needs a command or a URL, not both", m.name)));
            }
            if !m.url.is_empty() && !(m.url.starts_with("http://") || m.url.starts_with("https://")) {
                return Err(RpcErr::invalid(format!(
                    "{}: the URL must start with http:// or https://",
                    m.name
                )));
            }
            self.check_mcp_vars(m)?;
        }
        s.skills_off.retain(|n| md_name(n).is_ok());
        s.skills_off.dedup();
        Ok(s)
    }
}

// ---- cron in plain words ----

fn clock(h: u32, m: u32) -> String {
    format!("{h:02}:{m:02}")
}

const DAYS: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];

fn day_list(field: &str) -> Option<String> {
    let mut days = vec![];
    for part in field.split(',') {
        match part.split_once('-') {
            Some((a, b)) => {
                let (a, b) = (a.parse::<usize>().ok()?, b.parse::<usize>().ok()?);
                if a > b || b > 7 {
                    return None;
                }
                days.extend(a..=b);
            }
            None => days.push(part.parse::<usize>().ok().filter(|d| *d <= 7)?),
        }
    }
    let mut days: Vec<usize> = days.into_iter().map(|d| d % 7).collect();
    days.sort_unstable();
    days.dedup();
    Some(match days.as_slice() {
        [1, 2, 3, 4, 5] => "Weekdays".into(),
        [0, 6] => "Weekends".into(),
        [d] => format!("Every {}", DAYS[*d]),
        many => {
            let names: Vec<&str> = many.iter().map(|d| DAYS[*d]).collect();
            let (last, rest) = names.split_last()?;
            format!("Every {} and {last}", rest.join(", "))
        }
    })
}

/// A five-field cron expression in plain words. Shapes it does not know are "Custom schedule".
pub fn cron_words(expr: &str) -> String {
    let f: Vec<&str> = expr.split_whitespace().collect();
    let [min, hour, dom, mon, dow] = f.as_slice() else { return "Custom schedule".into() };
    let step = |s: &str| s.strip_prefix("*/").and_then(|n| n.parse::<u32>().ok()).filter(|n| *n > 0);
    let num = |s: &str| s.parse::<u32>().ok();
    let any = |s: &str| s == "*";
    if !any(mon) {
        return "Custom schedule".into();
    }
    if any(dom) && any(dow) && any(hour) {
        if any(min) {
            return "Every minute".into();
        }
        if let Some(n) = step(min) {
            return if n == 1 { "Every minute".into() } else { format!("Every {n} minutes") };
        }
        if let Some(m) = num(min) {
            return format!("Every hour at :{m:02}");
        }
    }
    if any(dom)
        && any(dow)
        && let (Some(n), Some(m)) = (step(hour), num(min))
    {
        return format!("Every {n} hours at :{m:02}");
    }
    let (Some(h), Some(m)) = (num(hour), num(min)) else { return "Custom schedule".into() };
    if h > 23 || m > 59 {
        return "Custom schedule".into();
    }
    match (any(dom), any(dow)) {
        (true, true) => format!("Every day at {}", clock(h, m)),
        (true, false) => match day_list(dow) {
            Some(days) => format!("{days} at {}", clock(h, m)),
            None => "Custom schedule".into(),
        },
        (false, true) => match num(dom) {
            Some(d) if (1..=31).contains(&d) => format!("On day {d} of every month at {}", clock(h, m)),
            _ => "Custom schedule".into(),
        },
        (false, false) => "Custom schedule".into(),
    }
}

/// What an expression means and its next `count` run times after `after_ms`.
pub fn cron_preview(expr: &str, timezone: &str, after_ms: i64, count: usize) -> CronPreview {
    let expr = expr.trim();
    let mut next = vec![];
    let mut at = after_ms;
    for _ in 0..count {
        match crate::routines::cron_next(expr, timezone, at) {
            Ok(t) => {
                next.push(t);
                at = t;
            }
            Err(e) => return CronPreview { valid: false, words: e, next: vec![] },
        }
    }
    CronPreview { valid: true, words: cron_words(expr), next }
}

// ---- trying an MCP server ----

/// Start (or call) an MCP server, shake hands and list its tools. Eight seconds at most.
pub async fn mcp_test(server: &bosun_proto::McpServer) -> McpTest {
    let run = async {
        if !server.url.trim().is_empty() {
            mcp_test_http(server.url.trim(), &server.headers).await
        } else {
            mcp_test_stdio(server.command.trim(), &server.env).await
        }
    };
    match tokio::time::timeout(Duration::from_secs(8), run).await {
        Ok(Ok((server, tools))) => McpTest { ok: true, server, tools, error: String::new() },
        Ok(Err(error)) => McpTest { ok: false, server: String::new(), tools: vec![], error },
        Err(_) => McpTest {
            ok: false,
            server: String::new(),
            tools: vec![],
            error: "No answer within 8 seconds.".into(),
        },
    }
}

fn init_request() -> Value {
    json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
        "protocolVersion": "2025-03-26", "capabilities": {},
        "clientInfo": { "name": "bosun", "version": crate::VERSION } } })
}

fn tool_names(v: &Value) -> Vec<String> {
    v["result"]["tools"]
        .as_array()
        .map(|a| a.iter().filter_map(|t| t["name"].as_str().map(str::to_string)).collect())
        .unwrap_or_default()
}

async fn mcp_test_stdio(command: &str, env: &[bosun_proto::McpVar]) -> Result<(String, Vec<String>), String> {
    if command.is_empty() {
        return Err("Give a command or a URL.".into());
    }
    let mut child = tokio::process::Command::new("sh")
        .arg("-c")
        .arg(command)
        .envs(env.iter().map(|v| (v.name.as_str(), v.value.as_str())))
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| format!("It did not start: {e}"))?;
    let mut stdin = child.stdin.take().ok_or("no stdin")?;
    let mut lines = BufReader::new(child.stdout.take().ok_or("no stdout")?).lines();
    let mut send =
        async |v: Value| stdin.write_all(format!("{v}\n").as_bytes()).await.map_err(|e| e.to_string());
    send(init_request()).await.map_err(|_| "It stopped before answering.".to_string())?;
    let mut answer = async |id: i64| -> Result<Value, String> {
        loop {
            let line = lines.next_line().await.map_err(|e| e.to_string())?;
            let Some(line) = line else { return Err("It stopped before answering.".into()) };
            if let Ok(v) = serde_json::from_str::<Value>(&line)
                && v["id"] == id
            {
                if let Some(e) = v.get("error") {
                    return Err(e["message"].as_str().unwrap_or("the server answered with an error").into());
                }
                return Ok(v);
            }
        }
    };
    let init = answer(1).await?;
    send(json!({ "jsonrpc": "2.0", "method": "notifications/initialized" })).await?;
    send(json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" })).await?;
    let tools = answer(2).await?;
    let _ = child.kill().await;
    Ok((init["result"]["serverInfo"]["name"].as_str().unwrap_or("").to_string(), tool_names(&tools)))
}

async fn mcp_test_http(url: &str, headers: &[bosun_proto::McpVar]) -> Result<(String, Vec<String>), String> {
    // No redirects: a header such as X-Api-Key would follow one to another host.
    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|e| e.to_string())?;
    let post = async |body: Value, session: Option<&str>| -> Result<(Value, Option<String>), String> {
        let mut req = client.post(url).header("accept", "application/json, text/event-stream").json(&body);
        if let Some(s) = session {
            req = req.header("mcp-session-id", s);
        }
        for h in headers {
            req = req.header(h.name.as_str(), h.value.as_str());
        }
        let res = req.send().await.map_err(|e| format!("Could not reach it: {e}"))?;
        if !res.status().is_success() {
            return Err(format!("It answered {}.", res.status()));
        }
        let session = res.headers().get("mcp-session-id").and_then(|v| v.to_str().ok()).map(str::to_string);
        let text = res.text().await.map_err(|e| e.to_string())?;
        // Either plain JSON or one server-sent event carrying it.
        let body = text
            .lines()
            .find_map(|l| l.strip_prefix("data:"))
            .map(str::trim)
            .unwrap_or(text.trim())
            .to_string();
        let v: Value =
            serde_json::from_str(&body).map_err(|_| "It did not answer like an MCP server.".to_string())?;
        if let Some(e) = v.get("error") {
            return Err(e["message"].as_str().unwrap_or("the server answered with an error").into());
        }
        Ok((v, session))
    };
    let (init, session) = post(init_request(), None).await?;
    let (tools, _) =
        post(json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" }), session.as_deref()).await?;
    Ok((init["result"]["serverInfo"]["name"].as_str().unwrap_or("").to_string(), tool_names(&tools)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cron_reads_in_plain_words() {
        for (expr, words) in [
            ("* * * * *", "Every minute"),
            ("*/15 * * * *", "Every 15 minutes"),
            ("5 * * * *", "Every hour at :05"),
            ("0 */6 * * *", "Every 6 hours at :00"),
            ("30 8 * * *", "Every day at 08:30"),
            ("0 9 * * 1-5", "Weekdays at 09:00"),
            ("0 10 * * 0,6", "Weekends at 10:00"),
            ("0 9 * * 1", "Every Monday at 09:00"),
            ("0 9 * * 7", "Every Sunday at 09:00"),
            ("15 17 * * 1,3,5", "Every Monday, Wednesday and Friday at 17:15"),
            ("0 7 1 * *", "On day 1 of every month at 07:00"),
            ("0 7 1 6 *", "Custom schedule"),
            ("0 7 1-5 * 2", "Custom schedule"),
            ("nonsense", "Custom schedule"),
        ] {
            assert_eq!(cron_words(expr), words, "{expr}");
        }
    }

    #[test]
    fn a_preview_lists_the_next_runs_or_says_what_is_wrong() {
        // 2026-01-05 00:00 UTC is a Monday.
        let monday = 1_767_571_200_000;
        let p = cron_preview("0 9 * * 1-5", "UTC", monday, 3);
        assert!(p.valid);
        assert_eq!(p.words, "Weekdays at 09:00");
        let hour = 3_600_000;
        assert_eq!(p.next, [monday + 9 * hour, monday + 33 * hour, monday + 57 * hour]);
        let bad = cron_preview("61 * * * *", "UTC", monday, 3);
        assert!(!bad.valid && bad.next.is_empty() && bad.words.contains("bad cron expression"));
    }

    #[test]
    fn only_plain_markdown_names_are_files() {
        for ok in ["notes.md", "MEMORY.md", "a b.md"] {
            assert!(md_name(ok).is_ok(), "{ok}");
        }
        for bad in ["../x.md", "a/b.md", ".md", ".hidden.md", "notes.txt", "", "x\\y.md"] {
            assert!(md_name(bad).is_err(), "{bad}");
        }
    }
}
