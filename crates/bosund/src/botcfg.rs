//! What a bot is set up with beyond its core fields: its memory files, its settings, the words
//! that explain a cron schedule, and trying an MCP server.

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

impl Daemon {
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
    /// `stored`: the bot's settings now. A server the bot already keeps (one that could not move
    /// into the library) comes back unchanged with every save and is not checked again.
    pub fn clean_settings(&self, mut s: BotSettings, stored: Option<&BotSettings>) -> RpcResult<BotSettings> {
        s.effort = s.effort.trim().to_lowercase();
        if !["", "low", "medium", "high"].contains(&s.effort.as_str()) {
            return Err(RpcErr::invalid("effort is low, medium or high (or empty for the harness's own)"));
        }
        s.max_workers = s.max_workers.clamp(1, 10);
        s.worker_harness = s.worker_harness.trim().to_string();
        if !s.worker_harness.is_empty() {
            self.harness(&s.worker_harness)?;
        }
        s.worker_model = s.worker_model.trim().to_string();
        s.work_mode = match s.work_mode.trim().to_lowercase().as_str() {
            "" | "auto" => String::new(),
            m @ ("self" | "workers") => m.to_string(),
            _ => return Err(RpcErr::invalid("work_mode is auto, self or workers")),
        };
        // Old clients may still send servers: checked here, moved into the library once saved.
        let mut seen = std::collections::HashSet::new();
        for m in &mut s.mcp_servers {
            // Equal but for its switch: flipping `enabled` is not a new server.
            let same = |k: &McpServer| McpServer { enabled: m.enabled, ..k.clone() } == *m;
            if !stored.is_some_and(|st| st.mcp_servers.iter().any(same)) {
                self.check_mcp(m)?;
            }
            if !seen.insert(m.name.clone()) {
                return Err(RpcErr::invalid(format!("two MCP servers are named {}", m.name)));
            }
        }
        if s.vm_memory_mb != 0 {
            s.vm_memory_mb = s.vm_memory_mb.clamp(512, 32768);
        }
        if s.vm_cpus != 0 {
            s.vm_cpus = s.vm_cpus.clamp(1, 8);
        }
        if let Some(allow) = &mut s.message_allow {
            allow.sort();
            allow.dedup();
        }
        s.skills_off.retain(|n| md_name(n).is_ok());
        s.skills_off.dedup();
        s.isolation = s.isolation.trim().to_lowercase();
        if !crate::isolation::LEVELS.contains(&s.isolation.as_str()) {
            return Err(RpcErr::invalid("isolation is \"\" (host), \"sandboxed\" or \"vm\""));
        }
        // A level this machine cannot run is refused when chosen, not found out at the next turn.
        if stored.is_none_or(|st| st.isolation != s.isolation) {
            let support = self.isolation_support();
            let why = match s.isolation.as_str() {
                crate::isolation::SANDBOXED => support.sandboxed,
                crate::isolation::VM => support.vm,
                _ => None,
            };
            if let Some(why) = why {
                let level = if s.isolation == crate::isolation::VM { "Isolated VM" } else { "Sandboxed" };
                return Err(RpcErr::refused(format!("{level} can't run here: {why}")));
            }
        }
        let home = std::env::var("HOME").unwrap_or_default();
        let mut dirs = vec![];
        for d in s.allow_dirs.iter().map(|d| d.trim()).filter(|d| !d.is_empty()) {
            let full = match d.strip_prefix("~/") {
                Some(rest) => format!("{home}/{rest}"),
                None if d == "~" => home.clone(),
                None => d.to_string(),
            };
            if !full.starts_with('/') {
                return Err(RpcErr::invalid(format!("{d}: give the whole path, like ~/Documents/notes")));
            }
            let full = full.trim_end_matches('/');
            if full.is_empty() || full == home {
                return Err(RpcErr::invalid(format!(
                    "{d} would let it change everything: pick a folder inside it"
                )));
            }
            if !dirs.iter().any(|x: &String| x == d) {
                dirs.push(d.to_string());
            }
        }
        s.allow_dirs = dirs;
        let mut sites: Vec<String> =
            s.allow_sites.iter().map(|x| crate::egress::clean_site(x)).filter(|x| !x.is_empty()).collect();
        sites.dedup();
        s.allow_sites = sites;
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
        Ok(Ok((server, (tools, tokens)))) => {
            McpTest { ok: true, server, tools, error: String::new(), tokens }
        }
        Ok(Err(error)) => McpTest { ok: false, server: String::new(), tools: vec![], error, tokens: 0 },
        Err(_) => McpTest {
            ok: false,
            server: String::new(),
            tools: vec![],
            error: "No answer within 8 seconds.".into(),
            tokens: 0,
        },
    }
}

fn init_request() -> Value {
    json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
        "protocolVersion": "2025-03-26", "capabilities": {},
        "clientInfo": { "name": "bosun", "version": crate::VERSION } } })
}

/// The tools' names, and about how many tokens their schemas take in an agent's context.
type Tools = (Vec<String>, u32);
fn tool_names(v: &Value) -> Tools {
    let tools = &v["result"]["tools"];
    let names = tools
        .as_array()
        .map(|a| a.iter().filter_map(|t| t["name"].as_str().map(str::to_string)).collect())
        .unwrap_or_default();
    let size = if tools.is_array() { tools.to_string().len() } else { 0 };
    (names, crate::library::tokens_of(size))
}

async fn mcp_test_stdio(command: &str, env: &[bosun_proto::McpVar]) -> Result<(String, Tools), String> {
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

async fn mcp_test_http(url: &str, headers: &[bosun_proto::McpVar]) -> Result<(String, Tools), String> {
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
