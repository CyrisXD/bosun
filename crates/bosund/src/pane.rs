//! The browser pane: one page per project bot, shown by the owner's desktop app beside the chat.
//!
//! The daemon holds what the pane should show (open or closed, which page). The owner changes it
//! from the app; the bot changes it with the `browser_*` tools. The browser itself is in the app,
//! so a tool that has to look at the page (read it, click, take a picture) is a request the
//! daemon queues and an app picks up, carries out in its pane and answers.
//!
//! A page is a web address or a file of the project. Files are served by this daemon under
//! `/files/<key>/…`: the key is random, made per folder and handed out only over the
//! authenticated RPC. Pages on this machine and project files are the bot's to open and read.
//! Any other site is asked for through the bot's approval mode, once per site.
//!
//! Project bots also get the project's run commands as tools (`run_*`), so "run it and show me"
//! is one request.

use std::collections::{HashMap, HashSet};
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Router;
use axum::extract::{Path as UrlPath, RawQuery, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use bosun_proto::{Block, Bot, BotKind, Pane, PaneRequest, Project, ProjectUpdate, RunCommand};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::sync::oneshot;

use crate::computers::SHOT_SCHEME;
use crate::control::CommandP;
use crate::db::new_id;
use crate::error::{RpcErr, RpcResult};
use crate::turns::TurnCtx;
use crate::{Daemon, lock};

/// How much of a page's text a bot is given.
const MAX_PAGE_CHARS: usize = 8_000;
/// A page gets this long to load; anything else this long to be done.
const LOAD_WITHIN: Duration = Duration::from_secs(40);
const DONE_WITHIN: Duration = Duration::from_secs(20);
/// The largest file the files route serves.
const MAX_FILE: u64 = 64 * 1024 * 1024;
/// Console errors given back with a page.
const MAX_ERRORS: usize = 10;

/// Where an open pane's page is written down (`kv`), by bot.
const KEPT: &str = "pane:";

#[derive(Default)]
struct PaneState {
    open: bool,
    /// The page as the owner and the bot name it.
    url: String,
    /// What the app loads.
    src: String,
    title: String,
    rev: u32,
    /// Sites other than this machine that the bot was allowed to use, until the daemon stops.
    sites: HashSet<String>,
}

#[derive(Default)]
pub struct Panes {
    by_bot: Mutex<HashMap<String, PaneState>>,
    /// Requests no app has picked up yet.
    queue: Mutex<Vec<PaneRequest>>,
    waiters: Mutex<HashMap<String, oneshot::Sender<Result<Value, String>>>>,
    /// Folders served under `/files/<key>/`.
    roots: Mutex<Vec<(String, PathBuf)>>,
}

#[derive(Deserialize)]
pub struct PaneOpenP {
    pub bot_id: String,
    pub url: String,
}

#[derive(Deserialize)]
pub struct PaneReportP {
    pub bot_id: String,
    pub url: String,
    #[serde(default)]
    pub title: String,
}

#[derive(Deserialize)]
pub struct PaneDoneP {
    pub id: String,
    pub ok: bool,
    #[serde(default)]
    pub value: Value,
}

/// Where a page is.
struct Target {
    url: String,
    src: String,
    /// The site, when it is not this machine or a project file.
    site: Option<String>,
}

/// Why a request to the pane got no answer.
enum PaneErr {
    /// No app picked it up.
    NoApp,
    Failed(String),
}

impl PaneErr {
    fn text(self) -> String {
        match self {
            PaneErr::NoApp => {
                "The browser pane is not on screen: no desktop app is open on this host right now.".into()
            }
            PaneErr::Failed(e) => e,
        }
    }
}

fn cut(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    let head: String = text.chars().take(max).collect();
    format!("{head}\n[cut: the page has more text]")
}

fn js_string(text: &str) -> String {
    serde_json::to_string(text).unwrap_or_else(|_| "\"\"".into())
}

/// A host name that is this machine.
/// How an app names its own computer's `localhost` to a host on another machine.
const APP_DEVICE: &str = "owner-device.invalid";

/// What the app says when the page left the site it was checked on.
fn moved(e: String) -> String {
    match e.strip_prefix("moved:") {
        Some(to) => {
            format!("The page went on to {} just now, so nothing was done. Call the tool again.", site_of(to))
        }
        None => e,
    }
}

/// Only the site of an address: the rest of it may hold what the bot was not let in to see.
fn site_of(url: &str) -> String {
    reqwest::Url::parse(url)
        .ok()
        .and_then(|u| u.host_str().map(str::to_string))
        .unwrap_or_else(|| "another page".into())
}

fn is_local_host(host: &str) -> bool {
    let host = host.trim_start_matches('[').trim_end_matches(']').to_ascii_lowercase();
    host == "localhost" || host == "127.0.0.1" || host == "::1" || host.ends_with(".localhost")
}

/// Text that could show on a card as something other than what it is: control characters, and
/// the marks that reorder or hide text.
fn unsafe_to_show(s: &str) -> bool {
    s.chars().any(|c| {
        c.is_control()
            || matches!(c, '\u{061c}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}')
    })
}

/// `localhost:5173/x` and the like, written without `http://`.
fn bare_local(s: &str) -> bool {
    ["localhost", "127.0.0.1", "[::1]"].iter().any(|h| {
        s.strip_prefix(h)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with(':') || rest.starts_with('/'))
    })
}

/// A path the files route may serve: plain names only, and nothing hidden (`.env`, `.git`).
/// Worktrees live under `.bosun/worktrees`, so that one hidden folder is let through.
fn servable(rel: &Path) -> bool {
    let parts: Vec<&str> = rel
        .components()
        .map(|c| match c {
            Component::Normal(p) => p.to_str().unwrap_or(""),
            _ => "",
        })
        .collect();
    if parts.is_empty() || parts.iter().any(|p| p.is_empty()) {
        return false;
    }
    let rest = if parts.len() > 2 && parts[0] == ".bosun" && parts[1] == "worktrees" {
        &parts[2..]
    } else {
        &parts[..]
    };
    !rest.iter().any(|p| p.starts_with('.'))
}

/// A path as the part of a URL after `/files/<key>/`.
fn url_path(rel: &Path) -> String {
    rel.components()
        .filter_map(|c| match c {
            Component::Normal(p) => p.to_str(),
            _ => None,
        })
        .map(|seg| {
            seg.bytes()
                .map(|b| match b {
                    b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                        (b as char).to_string()
                    }
                    _ => format!("%{b:02X}"),
                })
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("/")
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = (bytes[i] == b'%' && i + 2 < bytes.len()).then(|| s.get(i + 1..i + 3)).flatten();
        match hex.and_then(|h| u8::from_str_radix(h, 16).ok()) {
            Some(b) => {
                out.push(b);
                i += 3;
            }
            None => {
                out.push(bytes[i]);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn content_type(path: &Path) -> &'static str {
    match path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase().as_str() {
        "html" | "htm" => "text/html; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "js" | "mjs" | "cjs" => "text/javascript; charset=utf-8",
        "json" | "map" => "application/json; charset=utf-8",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "avif" => "image/avif",
        "ico" => "image/x-icon",
        "pdf" => "application/pdf",
        "wasm" => "application/wasm",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "xml" => "application/xml; charset=utf-8",
        "csv" => "text/csv; charset=utf-8",
        "txt" | "md" | "markdown" | "log" | "toml" | "yaml" | "yml" => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}

fn is_markdown(path: &Path) -> bool {
    matches!(
        path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase().as_str(),
        "md" | "markdown" | "mdown" | "mkd"
    )
}

const MD_CSP: &str = "default-src 'none'; img-src 'self' data: https: http:; style-src 'unsafe-inline'";

/// A Markdown file as a plain, readable page. Raw HTML inside it is shown as text, not run.
pub(crate) fn markdown_page(title: &str, text: &str) -> String {
    use pulldown_cmark::{Event, Options, Parser, html};
    let opts = Options::ENABLE_TABLES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_FOOTNOTES
        | Options::ENABLE_HEADING_ATTRIBUTES;
    let events = Parser::new_ext(text, opts).map(|e| match e {
        Event::Html(h) | Event::InlineHtml(h) => Event::Text(h),
        e => e,
    });
    let mut body = String::with_capacity(text.len() * 2);
    html::push_html(&mut body, events);
    let title = title.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    format!(
        r#"<!doctype html><html><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1"><title>{title}</title><style>
:root{{color-scheme:light dark;--fg:#1f2328;--muted:#59636e;--line:#d1d9e0;--code:#f6f8fa}}
@media (prefers-color-scheme:dark){{:root{{--fg:#e6edf3;--muted:#9198a1;--line:#3d444d;--code:#151b23}}}}
body{{font:15px/1.6 -apple-system,BlinkMacSystemFont,"Segoe UI",system-ui,sans-serif;color:var(--fg);max-width:820px;margin:0 auto;padding:24px 28px 64px;word-wrap:break-word}}
h1,h2{{border-bottom:1px solid var(--line);padding-bottom:.3em}}h1,h2,h3,h4{{line-height:1.25;margin:1.4em 0 .6em}}
a{{color:#0969da}}@media (prefers-color-scheme:dark){{a{{color:#4493f8}}}}
code{{font:85% ui-monospace,SFMono-Regular,Menlo,monospace;background:var(--code);padding:.2em .4em;border-radius:6px}}
pre{{background:var(--code);padding:14px 16px;border-radius:8px;overflow:auto}}pre code{{background:none;padding:0}}
blockquote{{margin:0;padding:0 1em;color:var(--muted);border-left:.25em solid var(--line)}}
table{{border-collapse:collapse;display:block;overflow:auto}}th,td{{border:1px solid var(--line);padding:6px 13px}}
img{{max-width:100%}}hr{{border:0;border-top:1px solid var(--line)}}li>input{{margin-right:.4em}}
</style></head><body>{body}</body></html>"#
    )
}

pub fn routes() -> Router<Arc<Daemon>> {
    Router::new().route("/files/{key}/{*path}", get(file))
}

/// One file of a served folder. Reading only; the key in the address is the permission.
async fn file(
    State(d): State<Arc<Daemon>>,
    UrlPath((key, path)): UrlPath<(String, String)>,
    RawQuery(query): RawQuery,
) -> Response {
    let missing = || StatusCode::NOT_FOUND.into_response();
    let Some(root) = d.panes.root(&key) else { return missing() };
    let rel = Path::new(&path);
    if !servable(rel) {
        return missing();
    }
    let Ok(root) = tokio::fs::canonicalize(&root).await else { return missing() };
    let mut full = root.join(rel);
    if tokio::fs::metadata(&full).await.is_ok_and(|m| m.is_dir()) {
        full = full.join("index.html");
    }
    // A link inside the folder may point out of it, or at something hidden.
    let Ok(real) = tokio::fs::canonicalize(&full).await else { return missing() };
    let Ok(inside) = real.strip_prefix(&root) else { return missing() };
    if !servable(inside) {
        return missing();
    }
    let Ok(meta) = tokio::fs::metadata(&real).await else { return missing() };
    if !meta.is_file() {
        return missing();
    }
    if meta.len() > MAX_FILE {
        return StatusCode::PAYLOAD_TOO_LARGE.into_response();
    }
    let Ok(bytes) = tokio::fs::read(&real).await else { return missing() };
    // A Markdown file reads as a page, the way a code host shows a README; `?raw` gives its text.
    let raw = query.as_deref().is_some_and(|q| q.split('&').any(|p| p == "raw" || p.starts_with("raw=")));
    let rendered = is_markdown(&real) && !raw;
    let (kind, bytes) = if rendered {
        let title = real.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        ("text/html; charset=utf-8", markdown_page(&title, &String::from_utf8_lossy(&bytes)).into_bytes())
    } else {
        (content_type(&real), bytes)
    };
    let mut res = (
        [
            (header::CONTENT_TYPE, kind),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            (header::CACHE_CONTROL, "no-store"),
            // The address holds the key: a link out of the page must not carry it along.
            (header::REFERRER_POLICY, "no-referrer"),
        ],
        bytes,
    )
        .into_response();
    if rendered {
        // A rendered Markdown file runs no script and loads nothing but pictures.
        res.headers_mut().insert(header::CONTENT_SECURITY_POLICY, header::HeaderValue::from_static(MD_CSP));
    }
    res
}

impl Panes {
    fn root(&self, key: &str) -> Option<PathBuf> {
        lock(&self.roots).iter().find(|(k, _)| k == key).map(|(_, p)| p.clone())
    }

    /// The key a folder is served under, made the first time it is asked for.
    fn key_for(&self, root: &Path) -> String {
        let mut roots = lock(&self.roots);
        if let Some((k, _)) = roots.iter().find(|(_, p)| p == root) {
            return k.clone();
        }
        let key = format!("{}{}", uuid::Uuid::new_v4().simple(), uuid::Uuid::new_v4().simple());
        roots.push((key.clone(), root.to_path_buf()));
        key
    }

    /// A file path, if `path` (as a URL names it) is under one of the served folders.
    fn file_of(&self, path: &str) -> Option<String> {
        let rest = path.strip_prefix("/files/")?;
        let (key, rel) = rest.split_once('/')?;
        self.root(key).map(|_| percent_decode(rel))
    }
}

impl Daemon {
    /// Whether this bot's browser is the pane in the owner's app (a project bot's is).
    pub fn has_pane(&self, bot_id: &str) -> bool {
        self.db.bot(bot_id).is_ok_and(|b| b.kind == BotKind::Project && b.project_id.is_some())
    }

    fn pane_owner(&self, bot_id: &str) -> RpcResult<(Bot, Project)> {
        let bot = self.db.bot(bot_id)?;
        let project = match (&bot.kind, &bot.project_id) {
            (BotKind::Project, Some(id)) => self.db.project(id)?,
            _ => return Err(RpcErr::refused("only a project's agent has a browser pane")),
        };
        Ok((bot, project))
    }

    /// The owner's own browsing: any bot's panel has a browser; a project's can also open its files.
    fn pane_project(&self, bot_id: &str) -> RpcResult<Option<Project>> {
        let bot = self.db.bot(bot_id)?;
        match (&bot.kind, &bot.project_id) {
            (BotKind::Project, Some(id)) => Ok(Some(self.db.project(id)?)),
            _ => Ok(None),
        }
    }

    fn pane_of(&self, bot_id: &str) -> Pane {
        let panes = lock(&self.panes.by_bot);
        let s = panes.get(bot_id);
        Pane {
            bot_id: bot_id.to_string(),
            open: s.is_some_and(|s| s.open),
            url: s.map(|s| s.url.clone()).unwrap_or_default(),
            src: s.map(|s| s.src.clone()).unwrap_or_default(),
            title: s.map(|s| s.title.clone()).unwrap_or_default(),
            rev: s.map(|s| s.rev).unwrap_or(0),
        }
    }

    pub fn pane(&self, bot_id: &str) -> RpcResult<Pane> {
        self.db.bot(bot_id)?;
        Ok(self.pane_of(bot_id))
    }

    /// The folders of a project a page may come from: the project itself, and where its
    /// worktrees are when that is somewhere else.
    fn pane_roots(project: &Project) -> Vec<PathBuf> {
        let mut roots = vec![PathBuf::from(&project.path)];
        if !project.worktree_root.trim().is_empty() {
            roots.push(PathBuf::from(crate::ops::expand_home(project.worktree_root.trim())));
        }
        roots
    }

    /// A file of the project as a page, or `None` when `input` names no such file.
    fn pane_file(&self, project: &Project, input: &str) -> Option<Target> {
        let cut_at = input.find(['?', '#']).unwrap_or(input.len());
        let (path, tail) = input.split_at(cut_at);
        if path.is_empty() {
            return None;
        }
        let given = Path::new(path);
        let full =
            if given.is_absolute() { given.to_path_buf() } else { Path::new(&project.path).join(given) };
        let mut real = full.canonicalize().ok()?;
        if real.is_dir() {
            real = real.join("index.html").canonicalize().ok()?;
        }
        if !real.is_file() {
            return None;
        }
        for root in Self::pane_roots(project) {
            let Ok(root) = root.canonicalize() else { continue };
            if let Ok(rel) = real.strip_prefix(&root) {
                if !servable(rel) {
                    return None;
                }
                let key = self.panes.key_for(&root);
                return Some(Target {
                    url: format!("{}{tail}", rel.display()),
                    src: format!("/files/{key}/{}{tail}", url_path(rel)),
                    site: None,
                });
            }
        }
        None
    }

    /// Where `input` points: a web address, an address on this machine, or a file of the project.
    fn pane_target(&self, project: Option<&Project>, input: &str) -> Result<Target, String> {
        let s = input.trim();
        if s.is_empty() || s.chars().any(char::is_control) {
            return Err("give a web address or a file of the project".into());
        }
        let web = |address: String| -> Result<Target, String> {
            let url = reqwest::Url::parse(&address).map_err(|_| format!("{s:?} is not a web address"))?;
            if !matches!(url.scheme(), "http" | "https")
                || !url.username().is_empty()
                || url.password().is_some()
            {
                return Err(
                    "only http and https addresses open here, without a name or password in them".into()
                );
            }
            let host = url.host_str().unwrap_or("").to_ascii_lowercase();
            if host.is_empty() {
                return Err(format!("{s:?} is not a web address"));
            }
            // A page of this daemon's own files route is a project file.
            if let Some(file) = self
                .panes
                .file_of(url.path())
                .filter(|_| url.port() == Some(self.port()) && is_local_host(&host))
            {
                return Ok(Target { url: file, src: url.path().to_string(), site: None });
            }
            let site = (!is_local_host(&host)).then_some(host);
            Ok(Target { url: url.to_string(), src: url.to_string(), site })
        };
        if s.starts_with("http://") || s.starts_with("https://") {
            return web(s.to_string());
        }
        if bare_local(s) {
            return web(format!("http://{s}"));
        }
        if s.contains("://") && !s.starts_with("file://") {
            return Err("only http and https addresses open here".into());
        }
        let path = s.strip_prefix("file://").unwrap_or(s);
        if let Some(file) = project.and_then(|project| self.pane_file(project, path)) {
            return Ok(file);
        }
        // `example.com/docs`: a name with a dot and no such file.
        // A name that ends like a file (`report.html`) is a file that is not there.
        let first = s.split('/').next().unwrap_or("");
        let like_file = content_type(Path::new(first)) != "application/octet-stream";
        let like_site = first.contains('.') && !like_file && !s.contains(' ');
        if !s.starts_with("file://") && !s.starts_with(['/', '.']) && like_site {
            return web(format!("https://{s}"));
        }
        Err(format!(
            "there is no file {path:?} in the project (hidden files and files outside it do not open)"
        ))
    }

    /// Write down the page a pane shows, so it is there again after a restart; or that it is closed.
    fn pane_keep(&self, bot_id: &str) {
        let page = {
            let panes = lock(&self.panes.by_bot);
            panes
                .get(bot_id)
                .filter(|s| s.open)
                .map(|s| json!({ "url": s.url, "title": s.title }).to_string())
        };
        let key = format!("{KEPT}{bot_id}");
        let done = match page {
            Some(page) => self.db.kv_set(&key, &page),
            None => self.db.kv_take(&key).map(|_| ()),
        };
        if let Err(e) = done {
            tracing::warn!("could not keep the pane of {bot_id}: {}", e.message);
        }
    }

    /// At start: each pane shows the page it had. An address is read again as if it were typed,
    /// so one that no longer opens (a deleted file, a deleted agent) is dropped.
    pub fn restore_panes(&self) {
        for (key, page) in self.db.kv_prefix(KEPT).unwrap_or_default() {
            let bot_id = &key[KEPT.len()..];
            let page: Value = serde_json::from_str(&page).unwrap_or_default();
            let target = self.pane_project(bot_id).ok().and_then(|project| {
                self.pane_target(project.as_ref(), page["url"].as_str().unwrap_or("")).ok()
            });
            match target {
                Some(t) => {
                    let mut panes = lock(&self.panes.by_bot);
                    let s = panes.entry(bot_id.to_string()).or_default();
                    s.open = true;
                    s.url = t.url;
                    s.src = t.src;
                    s.title = page["title"].as_str().unwrap_or("").to_string();
                    s.rev += 1;
                }
                None => {
                    let _ = self.db.kv_take(&key);
                }
            }
        }
    }

    fn pane_show(&self, bot_id: &str, t: &Target) -> Pane {
        {
            let mut panes = lock(&self.panes.by_bot);
            let s = panes.entry(bot_id.to_string()).or_default();
            s.open = true;
            s.url = t.url.clone();
            s.src = t.src.clone();
            s.title.clear();
            s.rev += 1;
        }
        self.pane_keep(bot_id);
        self.hub.changed(format!("pane:{bot_id}"));
        self.pane_of(bot_id)
    }

    /// The owner opens a page in a bot's pane.
    pub fn pane_open(&self, p: PaneOpenP) -> RpcResult<Pane> {
        let project = self.pane_project(&p.bot_id)?;
        let t = self.pane_target(project.as_ref(), &p.url).map_err(RpcErr::invalid)?;
        Ok(self.pane_show(&p.bot_id, &t))
    }

    pub fn pane_close(&self, bot_id: &str) -> RpcResult<Pane> {
        self.db.bot(bot_id)?;
        let was_open = {
            let mut panes = lock(&self.panes.by_bot);
            let s = panes.entry(bot_id.to_string()).or_default();
            let was = s.open;
            s.open = false;
            s.rev += 1;
            was
        };
        if was_open {
            self.pane_keep(bot_id);
            self.hub.changed(format!("pane:{bot_id}"));
        }
        Ok(self.pane_of(bot_id))
    }

    /// The app says where the page is now (the owner followed a link, or typed an address).
    pub fn pane_report(&self, p: PaneReportP) -> RpcResult<()> {
        let project = self.pane_project(&p.bot_id)?;
        if p.url.chars().count() > 4_000 || p.title.chars().count() > 1_000 {
            return Err(RpcErr::invalid("too long"));
        }
        let Ok(t) = self.pane_target(project.as_ref(), &p.url) else { return Ok(()) };
        {
            let mut panes = lock(&self.panes.by_bot);
            let s = panes.entry(p.bot_id.clone()).or_default();
            if !s.open || (s.url == t.url && s.title == p.title) {
                return Ok(());
            }
            s.url = t.url;
            s.src = t.src;
            s.title = p.title;
        }
        self.pane_keep(&p.bot_id);
        Ok(())
    }

    /// An app takes the requests that wait for a pane.
    pub fn pane_take(&self) -> Vec<PaneRequest> {
        std::mem::take(&mut *lock(&self.panes.queue))
    }

    /// An app answers a request it took.
    pub fn pane_done(&self, p: PaneDoneP) -> RpcResult<()> {
        if let Some(tx) = lock(&self.panes.waiters).remove(&p.id) {
            let _ = tx.send(if p.ok {
                Ok(p.value)
            } else {
                Err(p.value.as_str().unwrap_or("the page could not do that").to_string())
            });
        }
        Ok(())
    }

    /// Ask the app that shows the pane to do something in it, and wait for its answer.
    async fn pane_ask(
        &self,
        bot_id: &str,
        kind: &str,
        arg: String,
        within: Duration,
    ) -> Result<Value, PaneErr> {
        let id = new_id("pane");
        let (tx, mut rx) = oneshot::channel();
        lock(&self.panes.waiters).insert(id.clone(), tx);
        lock(&self.panes.queue).push(PaneRequest {
            id: id.clone(),
            bot_id: bot_id.to_string(),
            kind: kind.into(),
            arg,
        });
        // However this ends (answered, timed out, the bot's call dropped), nothing is left behind.
        struct Asked<'a>(&'a Panes, &'a str);
        impl Drop for Asked<'_> {
            fn drop(&mut self) {
                lock(&self.0.waiters).remove(self.1);
                lock(&self.0.queue).retain(|r| r.id != self.1);
            }
        }
        let _asked = Asked(&self.panes, &id);
        self.hub.changed("pane-requests");
        tokio::select! {
            r = &mut rx => return r.map_err(|_| PaneErr::NoApp)?.map_err(PaneErr::Failed),
            _ = tokio::time::sleep(Duration::from_millis(self.config.pane_take_ms)) => {}
            _ = self.shutdown.cancelled() => return Err(PaneErr::NoApp),
        }
        if lock(&self.panes.queue).iter().any(|r| r.id == id) {
            return Err(PaneErr::NoApp);
        }
        tokio::select! {
            r = &mut rx => r.map_err(|_| PaneErr::NoApp)?.map_err(PaneErr::Failed),
            _ = tokio::time::sleep(within) => Err(PaneErr::Failed("The page did not answer in time.".into())),
            _ = self.shutdown.cancelled() => Err(PaneErr::NoApp),
        }
    }

    /// Run a script in the page, but only if the page is still on the site of `at` (the address
    /// that was just checked): the app tests that in the same step as it runs the script, so a
    /// page that moves on in between is not read or touched.
    async fn pane_eval(&self, bot_id: &str, at: &str, script: String) -> Result<Value, String> {
        let arg = json!({ "at": at, "script": script }).to_string();
        self.pane_ask(bot_id, "eval", arg, DONE_WITHIN).await.map_err(|e| moved(e.text()))
    }

    /// The bot may use the page at `url` if it is on this machine, a project file, or a site the
    /// owner (or the bot's approval mode) said yes to.
    async fn pane_gate(
        &self,
        ctx: &TurnCtx,
        bot: &Bot,
        project: &Project,
        url: &str,
        doing: &str,
    ) -> Result<(), String> {
        if url.is_empty() || url == "about:blank" {
            return Ok(());
        }
        // The app's name for a page on the owner's own computer when this host is another
        // machine: nothing of this host, so never the bot's to use.
        if reqwest::Url::parse(url).is_ok_and(|u| u.host_str() == Some(APP_DEVICE)) {
            return Err("The pane is on a page of your owner's own computer, which you cannot use.".into());
        }
        let t = self
            .pane_target(Some(project), url)
            .map_err(|_| format!("The pane is on {url}, which is not a page you can use."))?;
        let Some(site) = t.site else { return Ok(()) };
        if lock(&self.panes.by_bot).get(&bot.id).is_some_and(|s| s.sites.contains(&site)) {
            return Ok(());
        }
        let intent = format!("{} wants to {doing} {site} in the browser", bot.name);
        let (yes, why) = self.ask_once(ctx, intent, t.url).await.map_err(|e| e.message)?;
        if !yes {
            return Err(if why.is_empty() { format!("The owner said no to {site}.") } else { why });
        }
        lock(&self.panes.by_bot).entry(bot.id.clone()).or_default().sites.insert(site);
        Ok(())
    }

    /// Where the pane is right now, checked against what the bot may use.
    async fn pane_here(&self, ctx: &TurnCtx, doing: &str) -> Result<(Bot, String), String> {
        let (bot, project) = self.pane_owner(&ctx.bot_id).map_err(|e| e.message)?;
        if !self.pane_of(&bot.id).open {
            return Err("Your browser pane is closed. Open a page with browser_open first.".into());
        }
        // The app answers with the address as the host knows it (its own `localhost`, not the
        // address the app reached it by).
        let here =
            self.pane_ask(&bot.id, "where", String::new(), DONE_WITHIN).await.map_err(PaneErr::text)?;
        let here = here.as_str().unwrap_or("").to_string();
        self.pane_gate(ctx, &bot, &project, &here, doing).await?;
        Ok((bot, here))
    }

    pub async fn pane_browser_open(&self, ctx: &TurnCtx, input: &str) -> Result<String, String> {
        let (bot, project) = self.pane_owner(&ctx.bot_id).map_err(|e| e.message)?;
        let t = self.pane_target(Some(&project), input)?;
        self.pane_gate(ctx, &bot, &project, &t.src_or_url(), "open").await?;
        let pane = self.pane_show(&bot.id, &t);
        let page = match self.pane_ask(&bot.id, "load", pane.rev.to_string(), LOAD_WITHIN).await {
            Ok(v) => v,
            Err(PaneErr::NoApp) => {
                return Ok(format!(
                    "{} is now the page of your browser pane, but no desktop app is open to show it, so it could not be read. The owner sees it when they open the app.",
                    t.url
                ));
            }
            Err(e) => return Err(e.text()),
        };
        // The page may have gone on to another site.
        let landed = page["url"].as_str().unwrap_or("");
        if let Err(e) = self.pane_gate(ctx, &bot, &project, landed, "read").await {
            return Ok(format!("Opened {}. It went on to {}. {e}", t.url, site_of(landed)));
        }
        let mut out = format!("Opened: {} ({})", page["title"].as_str().unwrap_or(""), t.url);
        if let Some(failed) = page["failed"].as_str().filter(|f| !f.is_empty()) {
            out.push_str(&format!("\nThe page did not load: {failed}"));
            // A server the agent started itself lives in its own VM or Linux sandbox, which the
            // owner's browser cannot reach: run commands start on this machine instead.
            let walled = match self.isolation_of(&bot).as_str() {
                crate::isolation::VM => true,
                crate::isolation::SANDBOXED => cfg!(target_os = "linux"),
                _ => false,
            };
            let local = reqwest::Url::parse(&t.url)
                .ok()
                .is_some_and(|u| u.host_str().is_some_and(|h| is_local_host(h.trim_matches(['[', ']']))));
            if walled && local {
                out.push_str(
                    "\nA server you start yourself runs walled in with you, where this browser cannot reach it. \
                     Add it as a run command (run_add) and start it with run_start: it then runs on your owner's \
                     computer and opens here.",
                );
            }
        }
        let errors: Vec<&str> = page["errors"]
            .as_array()
            .map(|l| l.iter().filter_map(Value::as_str).take(MAX_ERRORS).collect())
            .unwrap_or_default();
        if !errors.is_empty() {
            out.push_str("\n\nErrors in the page's console:\n");
            out.push_str(&errors.iter().map(|e| format!("- {}", cut(e, 400))).collect::<Vec<_>>().join("\n"));
        }
        let text = page["text"].as_str().unwrap_or("").trim();
        out.push_str(&format!(
            "\n\n{}",
            if text.is_empty() { "(the page shows no text)".into() } else { cut(text, MAX_PAGE_CHARS) }
        ));
        Ok(out)
    }

    pub async fn pane_browser_read(&self, ctx: &TurnCtx) -> Result<String, String> {
        let (bot, here) = self.pane_here(ctx, "read").await?;
        let script = "JSON.stringify({ url: location.href, title: document.title, text: document.body ? document.body.innerText : '' })";
        let v = self.pane_eval(&bot.id, &here, script.into()).await?;
        let v: Value = serde_json::from_str(v.as_str().unwrap_or("{}")).unwrap_or_default();
        // Frames inside the page (an embedded document, such as a claude.ai artifact) are pages
        // of their own, which the script above cannot read: the app reads them. An app from
        // before this could not, and the page's own text is still worth giving.
        let arg = json!({ "at": here }).to_string();
        let frames = match self.pane_ask(&bot.id, "frames", arg, DONE_WITHIN).await {
            Ok(f) => f.as_str().unwrap_or("").trim().to_string(),
            Err(PaneErr::Failed(e)) if e.starts_with("moved:") => return Err(moved(e)),
            Err(_) => String::new(),
        };
        let text = [v["text"].as_str().unwrap_or("").trim(), &frames]
            .into_iter()
            .filter(|t| !t.is_empty())
            .collect::<Vec<_>>()
            .join("\n\n");
        // Named by where the page really is (the tab in front), as the bot would type it.
        let project = self.pane_project(&bot.id).ok().flatten();
        let shown = self.pane_target(project.as_ref(), &here).map(|t| t.url).unwrap_or_default();
        Ok(format!(
            "{} ({})\n\n{}",
            v["title"].as_str().unwrap_or(""),
            if shown.is_empty() { v["url"].as_str().unwrap_or("") } else { &shown },
            cut(&text, MAX_PAGE_CHARS)
        ))
    }

    /// Click the first element that matches a CSS selector, or whose text is `target`.
    pub async fn pane_browser_click(&self, ctx: &TurnCtx, target: &str) -> Result<String, String> {
        let (bot, here) = self.pane_here(ctx, "click on").await?;
        let script = format!(
            "(() => {{ const t = {t}; let el = null; try {{ el = document.querySelector(t) }} catch (e) {{}}
               if (!el) el = [...document.querySelectorAll('a,button,input,[role=button],label,summary')]
                 .find((e) => (e.innerText || e.value || '').trim().toLowerCase() === t.trim().toLowerCase());
               if (!el) return false; el.scrollIntoView({{ block: 'center' }}); el.click(); return true }})()",
            t = js_string(target)
        );
        match self.pane_eval(&bot.id, &here, script).await? {
            Value::Bool(true) => {
                tokio::time::sleep(Duration::from_millis(300)).await;
                Ok(format!("Clicked {target}."))
            }
            _ => Err(format!("nothing on the page matches {target:?}")),
        }
    }

    /// Focus the element for a CSS selector and type into it.
    pub async fn pane_browser_type(
        &self,
        ctx: &TurnCtx,
        selector: &str,
        text: &str,
    ) -> Result<String, String> {
        let (bot, here) = self.pane_here(ctx, "type into").await?;
        // Found, focused and typed into in one step, so the text cannot land on another page.
        let script = format!(
            "(() => {{ const el = document.querySelector({s}); if (!el) return false; el.focus();
               const t = {t};
               if (!document.execCommand('insertText', false, t)) {{
                 if ('value' in el) el.value += t; else el.textContent += t;
                 el.dispatchEvent(new Event('input', {{ bubbles: true }}));
               }}
               return true }})()",
            s = js_string(selector),
            t = js_string(text)
        );
        if self.pane_eval(&bot.id, &here, script).await? != Value::Bool(true) {
            return Err(format!("nothing on the page matches {selector:?}"));
        }
        Ok("Typed.".into())
    }

    /// A picture of the pane: kept, posted in the chat, and given to the bot to look at.
    pub async fn pane_browser_screenshot(&self, ctx: &TurnCtx) -> Result<(String, Vec<u8>), String> {
        use base64::Engine;
        let (bot, here) = self.pane_here(ctx, "take a picture of").await?;
        // The app takes it only if the page is on that site before and after.
        let arg = json!({ "at": here }).to_string();
        let data = self.pane_ask(&bot.id, "shot", arg, DONE_WITHIN).await.map_err(|e| moved(e.text()))?;
        let png = base64::engine::general_purpose::STANDARD
            .decode(data.as_str().unwrap_or(""))
            .ok()
            .filter(|b| b.starts_with(b"\x89PNG") && b.len() <= 24 * 1024 * 1024)
            .ok_or("the app sent no picture")?;
        let id = self.keep_shot(&png)?;
        self.push_block(
            &ctx.chat_id,
            &ctx.message_id,
            Block::Image { url: format!("{SHOT_SCHEME}{id}"), alt: "Screenshot of the browser pane".into() },
        )
        .map_err(|e| e.message)?;
        Ok((format!("The screenshot is in the chat ({id}). This is what the pane shows."), png))
    }

    pub fn pane_browser_close(&self, ctx: &TurnCtx) -> Result<String, String> {
        self.pane_owner(&ctx.bot_id).map_err(|e| e.message)?;
        self.pane_close(&ctx.bot_id).map_err(|e| e.message)?;
        Ok("Closed the browser pane.".into())
    }

    // ---- run commands as tools ----

    fn run_line(c: &bosun_proto::CommandState) -> String {
        let ports = if c.ports.is_empty() {
            String::new()
        } else {
            format!(
                ", on {}",
                c.ports.iter().map(|p| format!("localhost:{p}")).collect::<Vec<_>>().join(", ")
            )
        };
        format!("{}: `{}` ({}{ports})", c.name, c.command, c.status)
    }

    /// The run command a tool call names. With one command, no name is needed.
    fn run_named(&self, project: &Project, args: &Value) -> Result<bosun_proto::CommandState, String> {
        let all = self.list_commands(&project.id).map_err(|e| e.message)?;
        let name = args.get("name").and_then(Value::as_str).unwrap_or("").trim();
        if name.is_empty() && all.len() == 1 {
            return Ok(all[0].clone());
        }
        all.iter().find(|c| c.name.eq_ignore_ascii_case(name)).cloned().ok_or_else(|| {
            if all.is_empty() {
                "This project has no run commands. Add one with run_add.".to_string()
            } else {
                format!(
                    "no run command called {name:?}. There is: {}",
                    all.iter().map(|c| c.name.as_str()).collect::<Vec<_>>().join(", ")
                )
            }
        })
    }

    /// `run_list`, `run_start`, `run_stop`, `run_log`, `run_add`: the project's run commands.
    pub async fn run_tool(
        self: &Arc<Self>,
        ctx: &TurnCtx,
        name: &str,
        args: &Value,
    ) -> Result<String, String> {
        let (bot, project) = self
            .pane_owner(&ctx.bot_id)
            .map_err(|_| "Only a project's agent has run commands.".to_string())?;
        match name {
            "run_list" => {
                let all = self.list_commands(&project.id).map_err(|e| e.message)?;
                Ok(if all.is_empty() {
                    "No run commands. Add one with run_add.".into()
                } else {
                    all.iter().map(Self::run_line).collect::<Vec<_>>().join("\n")
                })
            }
            "run_start" => {
                let c = self.run_named(&project, args)?;
                if c.status == "running" {
                    return Ok(format!("Running already. {}", Self::run_line(&c)));
                }
                let what = json!({ "command": format!("{}: {}", c.name, c.command) });
                // A run command runs on the computer itself, outside the agent's wall, and may
                // run files the agent wrote: for a walled agent the owner is asked every time.
                let asked = if self.isolation_of(&bot) != crate::isolation::HOST {
                    let intent = format!("{} wants to start \"{}\" outside its sandbox", bot.name, c.name);
                    let preview = format!(
                        "{}\n\nThis runs on this computer, not inside the agent's sandbox.",
                        c.command
                    );
                    self.ask_card(ctx, intent, preview).await
                } else {
                    self.ask_permission(ctx, "run_start", &what).await
                };
                let (yes, why) = asked.map_err(|e| e.message)?;
                if !yes {
                    return Err(if why.is_empty() { "The owner said no.".into() } else { why });
                }
                let p = || CommandP { project_id: project.id.clone(), name: c.name.clone(), lines: None };
                self.start_command(p()).map_err(|e| e.message)?;
                // Give it a moment to say where it listens, or to fall over.
                let mut state = c.clone();
                for _ in 0..20 {
                    tokio::time::sleep(Duration::from_millis(400)).await;
                    state = self.run_named(&project, &json!({ "name": c.name }))?;
                    if state.status != "running" || !state.ports.is_empty() {
                        break;
                    }
                }
                Ok(match state.status.as_str() {
                    "running" if state.ports.is_empty() => {
                        format!(
                            "Started. {} It has not said which port it listens on yet: see run_log.",
                            Self::run_line(&state)
                        )
                    }
                    "running" => format!(
                        "Started. {} Show it with browser_open localhost:{}.",
                        Self::run_line(&state),
                        state.ports[0]
                    ),
                    _ => format!(
                        "It ended at once ({}). Its output:\n{}",
                        state.status,
                        self.command_log(p()).map_err(|e| e.message)?
                    ),
                })
            }
            "run_stop" => {
                let c = self.run_named(&project, args)?;
                self.stop_command(CommandP {
                    project_id: project.id.clone(),
                    name: c.name.clone(),
                    lines: None,
                })
                .map_err(|e| e.message)?;
                // A moment for it to end, so the next look at it does not say "running".
                for _ in 0..30 {
                    let gone = !self
                        .list_commands(&project.id)
                        .map_err(|e| e.message)?
                        .iter()
                        .any(|x| x.name == c.name && x.status == "running");
                    if gone {
                        break;
                    }
                    tokio::time::sleep(Duration::from_millis(100)).await;
                }
                Ok(format!("Stopped {}.", c.name))
            }
            "run_log" => {
                let c = self.run_named(&project, args)?;
                let lines = args.get("lines").and_then(Value::as_u64).unwrap_or(80).clamp(1, 400) as usize;
                let log = self
                    .command_log(CommandP {
                        project_id: project.id.clone(),
                        name: c.name.clone(),
                        lines: Some(lines),
                    })
                    .map_err(|e| e.message)?;
                Ok(if log.trim().is_empty() {
                    format!("{} has printed nothing ({}).", c.name, c.status)
                } else {
                    log
                })
            }
            "run_add" => {
                let command = args.get("command").and_then(Value::as_str).unwrap_or("").trim().to_string();
                let label = args.get("name").and_then(Value::as_str).unwrap_or("").trim().to_string();
                // With no name it goes by its command, cut short.
                let label: String = if label.is_empty() { command.chars().take(60).collect() } else { label };
                if command.is_empty()
                    || command.chars().count() > 500
                    || label.chars().count() > 60
                    || unsafe_to_show(&command)
                    || unsafe_to_show(&label)
                {
                    return Err("give a one-line command (and a short name)".into());
                }
                // A run command runs on the owner's machine outside any agent, at a click. The
                // owner sees the exact command before it is kept, whatever the approval mode.
                let old = project.run_commands.iter().find(|c| c.name.eq_ignore_ascii_case(&label));
                let (intent, preview) = match old {
                    Some(c) => (
                        format!("{} wants to change the run command \"{label}\"", bot.name),
                        format!("{command}\n\nNow: {}", c.command),
                    ),
                    None => {
                        (format!("{} wants to add the run command \"{label}\"", bot.name), command.clone())
                    }
                };
                let (yes, why) = self.ask_card(ctx, intent, preview).await.map_err(|e| e.message)?;
                if !yes {
                    return Err(if why.is_empty() { "The owner said no.".into() } else { why });
                }
                let mut list: Vec<RunCommand> =
                    self.db.project(&project.id).map_err(|e| e.message)?.run_commands;
                match list.iter_mut().find(|c| c.name.eq_ignore_ascii_case(&label)) {
                    Some(c) => c.command = command.clone(),
                    None => list.push(RunCommand { name: label.clone(), command: command.clone() }),
                }
                let update: ProjectUpdate =
                    serde_json::from_value(json!({ "id": project.id, "run_commands": list }))
                        .map_err(|e| e.to_string())?;
                self.update_project(update).map_err(|e| e.message)?;
                Ok(format!("Added. Start it with run_start {label}."))
            }
            _ => Err(format!("unknown tool {name}")),
        }
    }

    /// Run commands this project most likely wants, read from what is in its folder. For the
    /// one-click "add" in the app; nothing is added here.
    pub fn suggest_commands(&self, project_id: &str) -> RpcResult<Vec<RunCommand>> {
        let project = self.db.project(project_id)?;
        let root = Path::new(&project.path);
        let has = |name: &str| root.join(name).exists();
        let mut out: Vec<RunCommand> = vec![];
        let package: Option<Value> = std::fs::read_to_string(root.join("package.json"))
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok());
        if let Some(scripts) = package.as_ref().and_then(|p| p["scripts"].as_object()) {
            let pm = if has("pnpm-lock.yaml") {
                "pnpm"
            } else if has("yarn.lock") {
                "yarn"
            } else if has("bun.lock") || has("bun.lockb") {
                "bun"
            } else {
                "npm"
            };
            for script in ["dev", "start", "serve", "preview"] {
                if scripts.contains_key(script) {
                    let command =
                        if pm == "yarn" { format!("yarn {script}") } else { format!("{pm} run {script}") };
                    out.push(RunCommand { name: script.into(), command });
                }
            }
        } else if has("Cargo.toml") && has("src/main.rs") {
            out.push(RunCommand { name: "run".into(), command: "cargo run".into() });
        } else if has("manage.py") {
            out.push(RunCommand { name: "dev".into(), command: "python3 manage.py runserver".into() });
        }
        out.retain(|s| {
            !project.run_commands.iter().any(|c| c.command.trim() == s.command || c.name == s.name)
        });
        out.truncate(2);
        Ok(out)
    }
}

impl Target {
    /// What the gate looks at: a web address as it is, a project file as its files address.
    fn src_or_url(&self) -> String {
        if self.site.is_some() { self.url.clone() } else { String::new() }
    }
}

/// The tools a project bot has for its pane and its run commands. The `browser_*` ones replace
/// the ones of the same name that automation bots have for the browser in their computer.
pub fn tool_defs() -> Vec<Value> {
    let tool = |name: &str, desc: &str, props: Value, required: &[&str]| {
        json!({ "name": name, "description": desc,
            "inputSchema": { "type": "object", "properties": props, "required": required } })
    };
    let s = |desc: &str| json!({ "type": "string", "description": desc });
    vec![
        tool(
            "browser_open",
            "Open a page in the browser pane beside this chat in your owner's app: they see it too. Give a web address (`localhost:5173`, `https://…`) or a file of the project (`dist/index.html`, `report.html`, `NOTES.md`, an image, a PDF; a Markdown file shows formatted). Returns the page's title and text and the errors in its console. Use it to show what you built and to check it. Pages on this machine and project files open freely; another site may ask your owner first.",
            json!({ "url": s("A web address, or a file path in the project.") }),
            &["url"],
        ),
        tool(
            "browser_read",
            "Read the page the browser pane is on: address, title and text.",
            json!({}),
            &[],
        ),
        tool(
            "browser_click",
            "Click something on the page in the browser pane: a CSS selector, or the exact text of a link or button.",
            json!({ "target": s("CSS selector or visible text.") }),
            &["target"],
        ),
        tool(
            "browser_type",
            "Type into a field on the page in the browser pane.",
            json!({ "selector": s("CSS selector of the field."), "text": s("What to type.") }),
            &["selector", "text"],
        ),
        tool(
            "browser_screenshot",
            "Take a picture of the browser pane. It is posted in the chat and given to you to look at.",
            json!({}),
            &[],
        ),
        tool("browser_close", "Close the browser pane.", json!({}), &[]),
        tool(
            "run_list",
            "List the project's run commands (its dev server and the like) with whether each is running and on which ports.",
            json!({}),
            &[],
        ),
        tool(
            "run_start",
            "Start one of the project's run commands. It keeps running after your turn, and your owner sees it in the panel. Returns the ports it listens on: show the result with browser_open.",
            json!({ "name": s("The run command's name. Not needed when there is only one.") }),
            &[],
        ),
        tool("run_stop", "Stop a run command.", json!({ "name": s("The run command's name.") }), &[]),
        tool(
            "run_log",
            "The end of a run command's output.",
            json!({ "name": s("The run command's name."), "lines": { "type": "integer", "description": "Default 80, at most 400." } }),
            &[],
        ),
        tool(
            "run_add",
            "Add a run command to the project (or change the one with that name), such as its dev server. Your owner is asked first and can then start it with one click.",
            json!({ "name": s("Short name, like dev."), "command": s("The command, run in the project's folder.") }),
            &["command"],
        ),
    ]
}

/// Whether `name` is one of the pane's run tools.
pub fn is_run_tool(name: &str) -> bool {
    matches!(name, "run_list" | "run_start" | "run_stop" | "run_log" | "run_add")
}
