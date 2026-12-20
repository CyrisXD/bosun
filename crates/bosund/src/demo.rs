//! Demo mode: a daemon started with `BOSUN_DEMO=1` gets a home full of sample data, so every part
//! of the app can be seen and shown without the owner's own bots, projects or accounts.
//!
//! The demo home is wiped and seeded on every start, so it always looks the same and its times are
//! always recent. Only a folder this module marked as a demo home (or an empty one) is wiped. In a
//! demo every agent is the fake harness, no routine fires, GitHub is never asked and Claude Code's
//! own settings are never written (see `Config::from_env`).

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

use bosun_proto::*;
use serde_json::{Value, json};

use crate::Daemon;
use crate::computers::SHOT_SCHEME;
use crate::db::{Card, Db, WorkerRow, new_id};
use crate::error::{RpcErr, RpcResult};
use crate::turns::TurnCtx;
use crate::usage::BudgetP;
use crate::workers::StartWorker;

/// The file that says a folder is a demo home and may be wiped.
pub const MARKER: &str = "demo-home";

const MIN: i64 = 60_000;
const HOUR: i64 = 60 * MIN;
const DAY: i64 = 24 * HOUR;

const LUMEN_PNG: &[u8] = include_bytes!("../demo/lumen.jpg");
const TIDEWATER_PNG: &[u8] = include_bytes!("../demo/tidewater.jpg");

/// Make `home` an empty demo home. Refuses a folder that holds anything but a demo home, so a
/// mistake in the environment can never wipe the owner's real data.
pub fn prepare_home(home: &Path) -> anyhow::Result<()> {
    if home.exists() {
        let empty = std::fs::read_dir(home)?.next().is_none();
        if !empty && !home.join(MARKER).is_file() {
            anyhow::bail!(
                "{} is not a demo home (it has no {MARKER} file), so demo mode will not wipe it",
                home.display()
            );
        }
        std::fs::remove_dir_all(home)?;
    }
    std::fs::create_dir_all(home)?;
    std::fs::write(home.join(MARKER), "Bosun demo data. This folder is wiped each time the demo starts.\n")?;
    Ok(())
}

/// Lock the demo home and make it empty, for a daemon about to run on it. The lock file sits
/// next to the home, so wiping the home does not drop it; keep the returned file open for as
/// long as the daemon runs. A second demo daemon on the same home is refused instead of
/// wiping the first one's data. Demo mode also needs the fake agent: without it a turn could
/// only fail, so the daemon refuses to start.
pub fn claim_home(config: &crate::Config) -> anyhow::Result<std::fs::File> {
    if config.fake_harness.is_none() {
        anyhow::bail!("demo mode needs BOSUN_FAKE_HARNESS (the bosun-fake-harness binary)");
    }
    let home = &config.home;
    let name = home.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "demo".into());
    if let Some(parent) = home.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let lock = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(home.with_file_name(format!("{name}.lock")))?;
    if lock.try_lock().is_err() {
        anyhow::bail!("another demo daemon is running on {}", home.display());
    }
    prepare_home(home)?;
    Ok(lock)
}

/// Write why a demo daemon could not start where the app looks for it, since the log file
/// in the home may not exist yet.
pub fn note_failure(home: &Path, err: &anyhow::Error) {
    let name = home.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "demo".into());
    let _ = std::fs::write(home.with_file_name(format!("{name}-error.log")), format!("{err:#}\n"));
}

/// A demo project's open pull requests, in `gh pr list --json` form.
pub fn pulls(db: &Db, project_id: &str) -> Value {
    db.kv_get(&format!("demo_pulls:{project_id}"))
        .ok()
        .flatten()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_else(|| json!([]))
}

/// A worker that runs once the server is up: it needs the daemon's address for its hooks.
pub struct LiveWorker {
    ctx: TurnCtx,
    name: &'static str,
    task: &'static str,
}

/// Fill a fresh demo home. Returns the workers to start once the server listens.
pub fn seed(d: &Arc<Daemon>) -> RpcResult<Vec<LiveWorker>> {
    Seeder { d, now: d.now(), messages: Default::default() }.run()
}

/// Start the live workers. Each runs the fake agent's demo scene in a real worktree.
pub async fn start_workers(d: Arc<Daemon>, workers: Vec<LiveWorker>) {
    for w in workers {
        let started = d
            .start_worker(
                &w.ctx,
                StartWorker {
                    name: w.name.into(),
                    task: w.task.into(),
                    harness: Some("claude".into()),
                    mode: None,
                    repo: None,
                },
            )
            .await;
        if let Err(e) = started {
            tracing::warn!("demo worker {}: {}", w.name, e.message);
        }
    }
}

struct Seeder<'a> {
    d: &'a Arc<Daemon>,
    now: i64,
    /// Messages wait here and go in by time at the end, so a chat reads in order whatever order
    /// they were made in.
    messages: std::cell::RefCell<Vec<Message>>,
}

/// A row of a table block.
fn row(cells: &[&str]) -> Vec<String> {
    cells.iter().map(|c| c.to_string()).collect()
}

fn text(t: &str) -> Block {
    Block::Text { text: t.trim().to_string() }
}

fn tools(steps: &[(&str, &str)], secs: i64) -> Block {
    Block::Tools {
        steps: steps.iter().map(|(n, s)| ToolStep { name: n.to_string(), summary: s.to_string() }).collect(),
        duration_ms: secs * 1000,
    }
}

fn series(name: &str, values: &[f64]) -> ChartSeries {
    ChartSeries { name: name.into(), values: values.to_vec() }
}

fn strs(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

fn git(dir: &Path, args: &[&str], at: i64, author: (&str, &str)) {
    let date = format!("@{} +0000", at / 1000);
    let _ = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["-c", "commit.gpgsign=false", "-c", "tag.gpgsign=false", "-c", "core.hooksPath=/dev/null"])
        .args(args)
        .env("GIT_AUTHOR_NAME", author.0)
        .env("GIT_AUTHOR_EMAIL", author.1)
        .env("GIT_COMMITTER_NAME", author.0)
        .env("GIT_COMMITTER_EMAIL", author.1)
        .env("GIT_AUTHOR_DATE", &date)
        .env("GIT_COMMITTER_DATE", &date)
        .output();
}

const PEOPLE: [(&str, &str); 4] = [
    ("Maya Chen", "maya@lumen.example"),
    ("Jonas Berg", "jonas@lumen.example"),
    ("Priya Natarajan", "priya@lumen.example"),
    ("Bosun", "bosun@example.invalid"),
];

/// A small repo with months of history: features on branches merged back, tags, a branch still
/// open and a few changes not committed yet.
struct Repo<'a> {
    dir: PathBuf,
    now: i64,
    /// (file, first line) of the files the history touches.
    files: &'a [(&'a str, &'a str)],
}

impl Repo<'_> {
    fn write(&self, file: &str, line: &str) {
        let path = self.dir.join(file);
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let mut body = std::fs::read_to_string(&path).unwrap_or_default();
        body.push_str(line);
        body.push('\n');
        let _ = std::fs::write(path, body);
    }

    fn commit(&self, at: i64, who: usize, msg: &str, file: &str) {
        self.write(file, &format!("// {msg}"));
        git(&self.dir, &["add", "-A"], at, PEOPLE[who % PEOPLE.len()]);
        git(&self.dir, &["commit", "-q", "-m", msg], at, PEOPLE[who % PEOPLE.len()]);
    }

    fn build(&self, readme: &str, history: &[&str], features: &[(&str, &[&str])], tags: &[&str]) {
        let _ = std::fs::create_dir_all(&self.dir);
        let first = self.now - 120 * DAY;
        git(&self.dir, &["init", "-q", "-b", "main"], first, PEOPLE[0]);
        let _ = std::fs::write(self.dir.join("README.md"), readme);
        for (file, head) in self.files {
            self.write(file, head);
        }
        git(&self.dir, &["add", "-A"], first, PEOPLE[0]);
        git(&self.dir, &["commit", "-q", "-m", "First commit"], first, PEOPLE[0]);
        // Main moves on through the whole span; each feature branches off, gets a few commits
        // and merges back with a merge commit.
        let span = 118 * DAY;
        let steps = history.len() + features.len();
        let mut tag = 0;
        let (mut h, mut f) = (0, 0);
        for i in 0..steps {
            let at = first + DAY + span * i as i64 / steps as i64;
            let file = self.files[i % self.files.len()].0;
            if i % 3 == 2 && f < features.len() {
                let (branch, commits) = features[f];
                f += 1;
                git(&self.dir, &["checkout", "-q", "-b", branch], at, PEOPLE[0]);
                for (k, c) in commits.iter().enumerate() {
                    self.commit(at + (k as i64 + 1) * 3 * HOUR, f + k, c, file);
                }
                git(&self.dir, &["checkout", "-q", "main"], at, PEOPLE[0]);
                let merged = at + (commits.len() as i64 + 1) * 3 * HOUR;
                git(
                    &self.dir,
                    &["merge", "-q", "--no-ff", "-m", &format!("Merge branch '{branch}'"), branch],
                    merged,
                    PEOPLE[1],
                );
                if i * tags.len() / steps >= tag && tag < tags.len() {
                    git(&self.dir, &["tag", "-a", tags[tag], "-m", tags[tag]], merged, PEOPLE[1]);
                    tag += 1;
                }
            } else if h < history.len() {
                self.commit(at, i, history[h], file);
                h += 1;
            }
        }
        while tag < tags.len() {
            git(&self.dir, &["tag", "-a", tags[tag], "-m", tags[tag]], self.now - DAY, PEOPLE[1]);
            tag += 1;
        }
    }

    /// A branch with work not merged yet, then back on main with changes not committed.
    fn open_branch(&self, branch: &str, commits: &[&str]) {
        let at = self.now - 2 * DAY;
        git(&self.dir, &["checkout", "-q", "-b", branch], at, PEOPLE[2]);
        for (k, c) in commits.iter().enumerate() {
            self.commit(at + k as i64 * HOUR, 2, c, self.files[k % self.files.len()].0);
        }
        git(&self.dir, &["checkout", "-q", "main"], at, PEOPLE[0]);
    }

    fn dirty(&self, staged: &str, unstaged: &[&str]) {
        self.write(staged, "export const releaseChannel = 'beta'");
        git(&self.dir, &["add", staged], self.now, PEOPLE[0]);
        for f in unstaged {
            self.write(f, "// TODO: tidy before the release");
        }
    }
}

struct Bots {
    main: Bot,
    lumen: Bot,
    harbor: Bot,
    tide: Bot,
    notes: Bot,
    atlas: Bot,
    ledger: Bot,
    scout: Bot,
    quill: Bot,
    qa: Bot,
    price: Bot,
    release: Bot,
    // The Product section: everything here went well.
    forge: Bot,
    pipeline: Bot,
    pixel: Bot,
    echo: Bot,
    beacon: Bot,
    compass: Bot,
    lumen_project: Project,
    harbor_project: Project,
    tide_project: Project,
}

impl Seeder<'_> {
    fn ago(&self, ms: i64) -> i64 {
        self.now - ms
    }

    fn say(&self, chat: &str, bot: Option<&Bot>, ago: i64, blocks: Vec<Block>) -> RpcResult<String> {
        let m = Message {
            id: new_id("msg"),
            chat_id: chat.into(),
            seq: 0,
            role: if bot.is_some() { Role::Bot } else { Role::User },
            bot_id: bot.map(|b| b.id.clone()),
            blocks,
            status: MessageStatus::Done,
            created_at: self.ago(ago),
        };
        let id = m.id.clone();
        self.messages.borrow_mut().push(m);
        Ok(id)
    }

    fn flush(&self) -> RpcResult<()> {
        let mut all = self.messages.take();
        all.sort_by_key(|m| m.created_at);
        for mut m in all {
            self.d.db.insert_message(&mut m)?;
        }
        Ok(())
    }

    fn user(&self, chat: &str, ago: i64, t: &str) -> RpcResult<String> {
        self.say(chat, None, ago, vec![text(t)])
    }

    /// A card still waiting for the owner, in a message of its own or added to `blocks`.
    #[allow(clippy::too_many_arguments)]
    fn card(
        &self,
        bot: &Bot,
        chat: &str,
        ago: i64,
        kind: &str,
        payload: Value,
        mut blocks: Vec<Block>,
        make: impl FnOnce(&str) -> Block,
    ) -> RpcResult<()> {
        let id = new_id("card");
        blocks.push(make(&id));
        let message_id = self.say(chat, Some(bot), ago, blocks)?;
        self.d.db.insert_card(&Card {
            id,
            chat_id: chat.into(),
            message_id,
            bot_id: bot.id.clone(),
            kind: kind.into(),
            payload,
            status: "pending".into(),
            answer: None,
            created_at: self.ago(ago),
            expires_at: None,
        })?;
        self.d.set_status(&bot.id, BotStatus::Waiting);
        Ok(())
    }

    fn shot(&self, bytes: &[u8]) -> RpcResult<String> {
        Ok(format!("{SHOT_SCHEME}{}", self.d.keep_shot(bytes).map_err(RpcErr::internal)?))
    }

    fn bot(
        &self,
        kind: BotKind,
        name: &str,
        colour: &str,
        harness: &str,
        model: &str,
        instructions: &str,
    ) -> RpcResult<Bot> {
        self.d.create_bot(BotCreate {
            name: name.into(),
            colour: colour.into(),
            kind,
            instructions: Some(instructions.into()),
            harness: Some(harness.into()),
            model: Some(model.into()),
            account: None,
            source: None,
            project_id: None,
            template: None,
            approval_mode: None,
            hello: Some(false),
            isolation: None,
        })
    }

    fn project(
        &self,
        slug: &str,
        name: &str,
        colour: &str,
        icon: &str,
        model: &str,
    ) -> RpcResult<(Project, Bot)> {
        let dir = self.d.config.home.join("projects").join(slug);
        let added = self.d.add_project(ProjectAdd {
            path: dir.to_string_lossy().into(),
            name: Some(name.into()),
            colour: Some(colour.into()),
            icon: Some(icon.into()),
            harness: Some("claude".into()),
            model: Some(model.into()),
            account: None,
            approval_mode: Some(ApprovalMode::Ask),
            init_git: false,
            routines: false,
            hello: Some(false),
            isolation: None,
        })?;
        Ok((added.project, added.bot))
    }

    fn run(&self) -> RpcResult<Vec<LiveWorker>> {
        self.repos();
        let b = self.bots()?;
        self.accounts_and_vault(&b)?;
        let lumen_start = self.chats(&b)?;
        let live = self.workers(&b, lumen_start)?;
        self.groups(&b)?;
        self.layout(&b)?;
        self.items(&b)?;
        self.routines(&b)?;
        self.usage(&b)?;
        self.extras(&b)?;
        self.flush()?;
        self.d.hub.changed("bots");
        self.d.hub.changed("projects");
        Ok(live)
    }

    fn repos(&self) {
        let root = self.d.config.home.join("projects");
        let lumen = Repo {
            dir: root.join("lumen"),
            now: self.now,
            files: &[
                ("src/app.ts", "import { createApp } from './core'"),
                ("src/search.ts", "export function search(q: string) {}"),
                ("src/settings.ts", "export const settings = {}"),
                ("src/onboarding.ts", "export function onboard() {}"),
                ("package.json", "{ \"name\": \"lumen\", \"private\": true }"),
            ],
        };
        lumen.build(
            "# Lumen\n\nA calm place to read, search and share your notes.\n\n## Develop\n\n`pnpm dev`, then open http://localhost:5173.\n",
            &[
                "Set up Vite, Vue and Tailwind", "Add the note list", "Store notes in IndexedDB", "Add keyboard shortcuts",
                "Fix scroll jump on long notes", "Add sharing links", "Tighten spacing in the editor", "Upgrade to Vue 3.5",
                "Add sign in with email", "Cache search results", "Fix flaky export test", "Speed up first paint",
                "Add the command palette", "Polish empty states", "Add analytics opt-in", "Prepare 2.3 release notes",
                "Fix tag colours in light mode", "Add offline banner", "Bump dependencies", "Write the onboarding copy",
            ],
            &[
                ("feature/search", &["Add full-text search", "Rank search results by recency", "Highlight matches"]),
                ("feature/tags", &["Add tags to notes", "Filter notes by tag"]),
                ("feature/onboarding", &["Add the onboarding checklist", "Track checklist progress", "Celebrate the last step"]),
                ("feature/sync", &["Sync notes between devices", "Resolve sync conflicts"]),
                ("feature/themes", &["Add theme tokens", "Add a high-contrast theme"]),
            ],
            &["v2.1.0", "v2.2.0", "v2.3.0"],
        );
        lumen.open_branch("feature/import-notion", &["Import pages from Notion", "Keep Notion page links"]);
        lumen.dirty("src/settings.ts", &["src/app.ts", "README.md"]);

        let harbor = Repo {
            dir: root.join("harbor-api"),
            now: self.now,
            files: &[
                ("src/main.rs", "fn main() {}"),
                ("src/routes.rs", "pub fn routes() {}"),
                ("src/auth.rs", "pub fn check_token() {}"),
                ("Cargo.toml", "[package]\nname = \"harbor-api\""),
            ],
        };
        harbor.build(
            "# Harbor API\n\nThe sync and sharing service behind Lumen.\n\n## Run\n\n`cargo run`\n",
            &[
                "Start the axum service",
                "Add health checks",
                "Add Postgres pool",
                "Add request tracing",
                "Return 429 with Retry-After",
                "Fix token expiry off by one",
                "Add OpenAPI docs",
                "Bump tokio",
                "Paginate the notes endpoint",
                "Add structured errors",
                "Tune connection pool",
                "Log slow queries",
            ],
            &[
                ("feature/share-links", &["Add share link tokens", "Expire share links"]),
                (
                    "feature/webhooks",
                    &["Add outgoing webhooks", "Sign webhook bodies", "Retry failed webhooks"],
                ),
                ("feature/sso", &["Add SAML login", "Map SSO groups to teams"]),
            ],
            &["v0.9.0", "v1.0.0"],
        );

        let tide = Repo {
            dir: root.join("tidewater"),
            now: self.now,
            files: &[
                ("Tidewater/App.swift", "import SwiftUI"),
                ("Tidewater/TideView.swift", "struct TideView {}"),
                ("Tidewater/Widgets.swift", "import WidgetKit"),
            ],
        };
        tide.build(
            "# Tidewater\n\nTide times and swell for your favourite beaches, on iPhone and Apple Watch.\n",
            &[
                "New SwiftUI app",
                "Add the tide chart",
                "Fetch tide stations",
                "Add favourites",
                "Add the watch app",
                "Fix chart labels on small phones",
                "Add swell height",
                "Add localisations",
                "Cache station data",
            ],
            &[
                ("feature/widgets", &["Add the home screen widget", "Add the lock screen widget"]),
                ("feature/alerts", &["Notify before low tide", "Quiet hours for alerts"]),
            ],
            &["1.0", "1.1"],
        );

        let notes = Repo {
            dir: root.join("field-notes"),
            now: self.now,
            files: &[("docs/index.md", "# Field Notes"), ("docs/guide.md", "# Guide")],
        };
        notes.build(
            "# Field Notes\n\nThe docs site for Lumen and Harbor.\n",
            &[
                "Start the docs site",
                "Write the quick start",
                "Add API reference",
                "Fix broken links",
                "Add search",
            ],
            &[("docs/sync", &["Explain sync", "Add sync diagrams"])],
            &[],
        );
    }

    fn bots(&self) -> RpcResult<Bots> {
        let main =
            self.bot(BotKind::Main, "Bosun", "#44e3ff", "claude", "claude-opus-4-5", crate::prompt::MAIN)?;
        let (lumen_project, lumen) = self.project("lumen", "Lumen", "#44e3ff", "globe", "claude-opus-4-5")?;
        let (harbor_project, harbor) =
            self.project("harbor-api", "Harbor API", "#9a6bff", "server", "claude-sonnet-4-5")?;
        let (tide_project, tide) =
            self.project("tidewater", "Tidewater", "#2fd9c4", "smartphone", "claude-sonnet-4-5")?;
        let (_, notes) =
            self.project("field-notes", "Field Notes", "#ff7a6e", "book-open", "claude-haiku-4-5")?;
        // Projects are tuned the way an owner would: run commands, more workers for the busy one.
        for (p, cmds) in [
            (&lumen_project, vec![("dev", "pnpm dev"), ("test", "pnpm test --watch")]),
            (&harbor_project, vec![("server", "cargo run"), ("db", "docker compose up postgres")]),
        ] {
            let mut p = self.d.db.project(&p.id)?;
            p.run_commands =
                cmds.into_iter().map(|(n, c)| RunCommand { name: n.into(), command: c.into() }).collect();
            self.d.db.save_project(&p)?;
        }
        let mut lumen = self.d.db.bot(&lumen.id)?;
        lumen.settings.max_workers = 4;
        lumen.settings.workers_open_prs = true;
        lumen.settings.effort = "high".into();
        self.d.db.save_bot(&lumen)?;

        let atlas = self.bot(
            BotKind::Personal,
            "Atlas",
            "#3d8bff",
            "claude",
            "claude-opus-4-5",
            "You research questions for Maya. Cite sources and give a recommendation.",
        )?;
        let ledger = self.bot(
            BotKind::Personal,
            "Ledger",
            "#ffa13d",
            "codex",
            "gpt-5-codex",
            "You keep the books for Maya's studio: invoices, spend and runway.",
        )?;
        let scout = self.bot(
            BotKind::Personal,
            "Scout",
            "#ff7ab6",
            "claude",
            "claude-haiku-4-5",
            "You triage Maya's inbox and keep her to-do list.",
        )?;
        let quill = self.bot(
            BotKind::Personal,
            "Quill",
            "#c58cff",
            "claude",
            "claude-sonnet-4-5",
            "You write launch posts, changelogs and replies in Maya's voice.",
        )?;
        let qa = self.bot(
            BotKind::Automation,
            "Nightly QA",
            "#2fd9c4",
            "claude",
            "claude-sonnet-4-5",
            "Click through Lumen's main flows every night and report what broke.",
        )?;
        let price = self.bot(
            BotKind::Automation,
            "Price Watch",
            "#6f74ff",
            "claude",
            "claude-haiku-4-5",
            "Watch hosting and API prices and say when they change.",
        )?;
        let release = self.bot(
            BotKind::Automation,
            "Release Notes",
            "#9a6bff",
            "codex",
            "gpt-5-codex",
            "Write release notes from merged pull requests.",
        )?;
        let p = |name: &str, colour: &str, harness: &str, model: &str, what: &str| {
            self.bot(BotKind::Personal, name, colour, harness, model, what)
        };
        let forge = p(
            "Forge",
            "#3d8bff",
            "claude",
            "claude-opus-4-5",
            "You review pull requests for Lumen and Harbor: correctness first, then clarity. Fix small things yourself.",
        )?;
        let pipeline = p(
            "Pipeline",
            "#2fd9c4",
            "codex",
            "gpt-5-codex",
            "You run builds and deploys, and watch the first hour after every release.",
        )?;
        let pixel = p(
            "Pixel",
            "#ff7ab6",
            "claude",
            "claude-sonnet-4-5",
            "You check built screens against the Figma designs and fix spacing, type and colour.",
        )?;
        let echo = p(
            "Echo",
            "#c58cff",
            "claude",
            "claude-haiku-4-5",
            "You answer Lumen's support queue in Maya's voice and turn repeat questions into docs.",
        )?;
        let beacon = p(
            "Beacon",
            "#44e3ff",
            "claude",
            "claude-sonnet-4-5",
            "You track Lumen's product numbers and explain what moved and why.",
        )?;
        let compass = p(
            "Compass",
            "#6f74ff",
            "claude",
            "claude-opus-4-5",
            "You research markets and competitors. Lead with the answer, cite sources.",
        )?;
        Ok(Bots {
            forge,
            pipeline,
            pixel,
            echo,
            beacon,
            compass,
            main,
            lumen,
            harbor,
            tide,
            notes,
            atlas,
            ledger,
            scout,
            quill,
            qa,
            price,
            release,
            lumen_project,
            harbor_project,
            tide_project,
        })
    }

    fn accounts_and_vault(&self, b: &Bots) -> RpcResult<()> {
        let fake = |s: &str| format!("demo-{s}-not-a-real-secret");
        let router = self.d.vault_add(VaultAdd {
            kind: "api_key".into(),
            name: "OpenRouter".into(),
            origin: "https://openrouter.ai".into(),
            username: None,
            secret: fake("openrouter"),
            header: None,
            prefix: None,
            totp_seed: None,
        })?;
        for (name, origin) in
            [("GitHub token", "https://api.github.com"), ("Stripe (test mode)", "https://api.stripe.com")]
        {
            self.d.vault_add(VaultAdd {
                kind: "api_key".into(),
                name: name.into(),
                origin: origin.into(),
                username: None,
                secret: fake("key"),
                header: None,
                prefix: None,
                totp_seed: None,
            })?;
        }
        for (name, origin, user) in [
            ("Vercel", "https://vercel.com", "maya@lumen.example"),
            ("App Store Connect", "https://appstoreconnect.apple.com", "maya@lumen.example"),
        ] {
            self.d.vault_add(VaultAdd {
                kind: "login".into(),
                name: name.into(),
                origin: origin.into(),
                username: Some(user.into()),
                secret: fake("password"),
                header: None,
                prefix: None,
                totp_seed: Some("JBSWY3DPEHPK3PXP".into()),
            })?;
        }
        let account = |name: &str, harness: &str, order: i64| Account {
            id: String::new(),
            name: name.into(),
            harness: harness.into(),
            config_dir: String::new(),
            fallback_order: order,
            kind: "login".into(),
            provider: String::new(),
            base_url: String::new(),
            vault_key: String::new(),
            model: String::new(),
            email: String::new(),
            plan: String::new(),
        };
        let signed_in = |name: &str, harness: &str, order: i64, email: &str, plan: &str| Account {
            email: email.into(),
            plan: plan.into(),
            ..account(name, harness, order)
        };
        self.d.add_account(signed_in("Claude Max", "claude", 0, "studio@example.com", "max"))?;
        self.d.add_account(signed_in("Claude Team", "claude", 1, "ops@example.com", "team"))?;
        self.d.add_account(signed_in("ChatGPT Pro", "codex", 0, "studio@example.com", "pro"))?;
        let api = self.d.add_account(Account {
            kind: "api".into(),
            provider: "openrouter".into(),
            vault_key: router.id.clone(),
            model: "anthropic/claude-sonnet-4.5".into(),
            ..account("OpenRouter", "claude", 2)
        })?;
        // Atlas and Ledger pay as they go, so their budgets mean something.
        for bot in [&b.atlas, &b.ledger] {
            let mut bot = self.d.db.bot(&bot.id)?;
            bot.source = Some(api.id.clone());
            bot.model = Some("anthropic/claude-sonnet-4.5".into());
            if bot.harness == "codex" {
                bot.harness = "claude".into();
            }
            self.d.db.save_bot(&bot)?;
        }
        self.d.note_limit(AccountLimit {
            harness: "claude".into(),
            account: "Claude Max".into(),
            limited: false,
            used_percent: Some(72.0),
            resets_at: Some(self.now + 3 * HOUR + 20 * MIN),
            note: String::new(),
            seen_at: self.ago(5 * MIN),
        });
        Ok(())
    }

    /// Returns the Lumen message the live workers start from.
    fn chats(&self, b: &Bots) -> RpcResult<String> {
        self.main_chat(b)?;
        let lumen_start = self.lumen_chat(b)?;
        self.harbor_chat(b)?;
        self.tide_chat(b)?;
        self.notes_chat(b)?;
        self.personal_chats(b)?;
        self.automation_chats(b)?;
        self.product_chats(b)?;
        Ok(lumen_start)
    }

    fn main_chat(&self, b: &Bots) -> RpcResult<()> {
        let c = &b.main.chat_id;
        self.user(c, 9 * HOUR, "Morning. What needs me today?")?;
        self.say(c, Some(&b.main), 9 * HOUR - MIN, vec![
            tools(&[("bosun.project_status", "Lumen, Harbor API, Tidewater, Field Notes"), ("bosun.card_list", "3 waiting"), ("bosun.usage", "this month")], 6),
            text("Good morning, Maya. Three things wait for you, and the rest is moving on its own:\n\n- **Lumen** wants a yes to ship 2.4 tonight. QA passed except one flaky checkout test.\n- **Harbor API** asks to run a dry-run publish of `harbor-core`.\n- **Ledger** went over its monthly budget by $2.32.\n\nTwo workers are on Lumen (dark mode, faster search) and one on Harbor (rate limits). Nightly QA found one timeout overnight."),
            Block::Table {
                title: Some("Today".into()),
                columns: strs(&["Where", "What", "Waiting since"]),
                rows: vec![
                    row(&["Lumen", "Ship 2.4 tonight?", "20 min"]),
                    row(&["Harbor API", "Allow cargo publish --dry-run", "1 h"]),
                    row(&["Ledger", "Budget: $52.32 of $50", "3 h"]),
                ],
            },
        ])?;
        self.user(c, 8 * HOUR, "Ask Lumen to hold the release until QA has run the checkout flow twice.")?;
        self.say(
            c,
            Some(&b.main),
            8 * HOUR - MIN,
            vec![
                Block::BotMessage {
                    direction: "sent".into(),
                    peer_bot_id: b.lumen.id.clone(),
                    peer_name: "Lumen".into(),
                    text: "Maya says: hold 2.4 until Nightly QA has run checkout twice in a row.".into(),
                },
                text("Done. Lumen will wait for two clean checkout runs, then ask you again."),
            ],
        )?;
        Ok(())
    }

    fn lumen_chat(&self, b: &Bots) -> RpcResult<String> {
        let c = &b.lumen.chat_id;
        self.user(c, 2 * DAY, "Where are we with 2.4?")?;
        self.say(c, Some(&b.lumen), 2 * DAY - 2 * MIN, vec![
            tools(&[("Bash", "git log v2.3.0..main --oneline"), ("Read", "CHANGELOG.md"), ("bosun.project_pulls", "3 open")], 11),
            text("2.4 is close. Onboarding and tags are merged; dark mode and faster search are the last two. Here is where each piece stands:"),
            Block::Table {
                title: Some("Release 2.4".into()),
                columns: strs(&["Change", "Owner", "State", "Checks"]),
                rows: vec![
                    row(&["Onboarding checklist", "worker onboarding", "Merged", "✓ 14/14"]),
                    row(&["Tag filters", "Jonas", "Merged", "✓ 14/14"]),
                    row(&["Dark mode toggle", "worker dark-mode", "In progress", "—"]),
                    row(&["Search under 100 ms", "worker search-speed", "In progress", "—"]),
                    row(&["Import from Notion", "Priya", "Review", "✗ 1 failing"]),
                ],
            },
            Block::Pr {
                title: "Onboarding checklist".into(),
                url: "https://github.com/maya/lumen/pull/128".into(),
                branch: "bosun/onboarding".into(),
                number: 128,
                state: "merged".into(),
                checks: ["test", "lint", "e2e", "preview"].iter().map(|n| PrCheck { name: n.to_string(), status: "pass".into() }).collect(),
            },
        ])?;
        self.user(c, 3 * HOUR, "Start workers on dark mode and on making search faster.")?;
        // The live workers' cards land in this message when they start.
        let shown = self.say(c, Some(&b.lumen), 3 * HOUR - MIN, vec![text("Starting two workers, each in its own worktree. I'll report back when they have something to review.")])?;
        self.say(
            c,
            Some(&b.lumen),
            2 * HOUR,
            vec![
                text("The onboarding worker is merged. Its change, for the record:"),
                Block::Diff {
                    files: vec![
                        DiffFile { path: "src/onboarding.ts".into(), added: 142, removed: 18 },
                        DiffFile { path: "src/components/Checklist.vue".into(), added: 96, removed: 0 },
                        DiffFile { path: "src/app.ts".into(), added: 6, removed: 2 },
                        DiffFile { path: "e2e/onboarding.spec.ts".into(), added: 58, removed: 0 },
                    ],
                },
            ],
        )?;
        self.user(c, 40 * MIN, "Status report please")?;
        let id = new_id("card");
        let question = "Ship 2.4 to production tonight?";
        let options = strs(&["Ship tonight", "Wait for QA", "Hold the release"]);
        let blocks = vec![
            tools(
                &[
                    ("Bash", "pnpm test"),
                    ("Bash", "pnpm e2e --project chromium"),
                    ("WebFetch", "https://lumen.app/status"),
                ],
                48,
            ),
            text(
                "Everything for 2.4 is green except one flaky checkout test (2 of the last 10 runs). Search p95 dropped from 240 ms to **84 ms** on the worker's branch.",
            ),
            Block::Chart {
                title: Some("Search latency this week (ms)".into()),
                kind: "line".into(),
                labels: strs(&["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"]),
                series: vec![
                    series("p95", &[241.0, 236.0, 198.0, 162.0, 121.0, 97.0, 84.0]),
                    series("p50", &[92.0, 90.0, 81.0, 66.0, 52.0, 44.0, 39.0]),
                ],
            },
            Block::Chart {
                title: Some("Tests by suite".into()),
                kind: "bar".into(),
                labels: strs(&["unit", "component", "e2e", "visual"]),
                series: vec![
                    series("passed", &[412.0, 188.0, 64.0, 31.0]),
                    series("failed", &[0.0, 0.0, 1.0, 0.0]),
                ],
            },
        ];
        let payload = json!({ "question": question, "options": options, "from_owner": true });
        let message_id = self.say(c, Some(&b.lumen), 20 * MIN, {
            let mut v = blocks;
            v.push(Block::Decision {
                card_id: id.clone(),
                question: question.into(),
                options: options.clone(),
                answer: None,
            });
            v
        })?;
        self.d.db.insert_card(&Card {
            id,
            chat_id: c.clone(),
            message_id,
            bot_id: b.lumen.id.clone(),
            kind: "decision".into(),
            payload,
            status: "pending".into(),
            answer: None,
            created_at: self.ago(20 * MIN),
            expires_at: None,
        })?;
        self.d.set_status(&b.lumen.id, BotStatus::Waiting);
        self.d.memory_write(&b.lumen.id, "# Lumen\n\n- Releases go out Tuesday or Thursday evenings, never Friday.\n- Maya reviews every PR that touches billing.\n- Search must stay under 100 ms p95 on the 10k-note fixture.\n- Use pnpm, not npm.\n")?;
        Ok(shown)
    }

    fn harbor_chat(&self, b: &Bots) -> RpcResult<()> {
        let c = &b.harbor.chat_id;
        self.user(c, 5 * HOUR, "Why did CI fail on main last night?")?;
        self.say(c, Some(&b.harbor), 5 * HOUR - 3 * MIN, vec![
            tools(&[("Bash", "gh run view 8812 --log-failed"), ("Read", "src/auth.rs"), ("Grep", "expires_at"), ("Bash", "cargo test auth::")], 37),
            text("Two tests in `auth` fail when the clock crosses midnight UTC: token expiry is compared in local time. It only shows up on the 00:00 run, which is why it looked flaky."),
            Block::Table {
                title: Some("Failing tests".into()),
                columns: strs(&["Test", "Runs failed", "First seen"]),
                rows: vec![
                    row(&["auth::token_expires_at_midnight", "4 of 30", "Dec 2"]),
                    row(&["auth::refresh_keeps_session", "2 of 30", "Dec 5"]),
                ],
            },
            Block::Diff { files: vec![DiffFile { path: "src/auth.rs".into(), added: 9, removed: 4 }, DiffFile { path: "tests/auth.rs".into(), added: 31, removed: 0 }] },
            Block::Error { message: "cargo test: 2 failed, 214 passed (exit code 101)".into() },
        ])?;
        self.user(c, 70 * MIN, "Fix it, then check that the crate still publishes.")?;
        let preview = "{\n  \"command\": \"cargo publish --dry-run -p harbor-core\",\n  \"description\": \"Check that harbor-core still packages after the auth fix\"\n}";
        self.card(
            &b.harbor,
            c,
            60 * MIN,
            "approval",
            json!({ "tool": "Bash", "from_owner": true }),
            vec![text("The fix is in and the tests pass. One more step:")],
            |id| Block::Approval {
                card_id: id.into(),
                tool: "Bash".into(),
                intent: "Harbor API wants to use Bash".into(),
                preview: preview.into(),
                decision: None,
                expires_at: None,
            },
        )?;
        self.d.db.set_approval_rule(&b.harbor.id, "Read", "allow", self.now)?;
        self.d.db.set_approval_rule(&b.harbor.id, "Bash(cargo test*)", "allow", self.now)?;
        self.d.db.set_approval_rule(&b.harbor.id, "Bash(git push*)", "block", self.now)?;
        Ok(())
    }

    fn tide_chat(&self, b: &Bots) -> RpcResult<()> {
        let c = &b.tide.chat_id;
        self.user(c, 26 * HOUR, "How does the new widget look?")?;
        self.say(
            c,
            Some(&b.tide),
            26 * HOUR - 4 * MIN,
            vec![
                text("Here it is on an iPhone 17 Pro in the simulator, with tonight's tide at Piha:"),
                Block::Image {
                    url: self.shot(TIDEWATER_PNG)?,
                    alt: "Tidewater's home screen widget showing the tide chart for Piha".into(),
                },
                Block::Pr {
                    title: "Home and lock screen widgets".into(),
                    url: "https://github.com/maya/tidewater/pull/57".into(),
                    branch: "bosun/widgets".into(),
                    number: 57,
                    state: "open".into(),
                    checks: vec![
                        PrCheck { name: "build".into(), status: "pass".into() },
                        PrCheck { name: "unit tests".into(), status: "pass".into() },
                        PrCheck { name: "UI tests".into(), status: "pending".into() },
                    ],
                },
            ],
        )?;
        self.user(c, 6 * HOUR, "How stable is 1.1 so far?")?;
        self.say(
            c,
            Some(&b.tide),
            6 * HOUR - MIN,
            vec![
                text("1.1 is the steadiest build yet: **99.6%** crash-free sessions, up from 98.1% in 1.0."),
                Block::Chart {
                    title: Some("Crash-free sessions by build (%)".into()),
                    kind: "bar".into(),
                    labels: strs(&["1.0", "1.0.1", "1.0.2", "1.1"]),
                    series: vec![series("crash-free", &[98.1, 98.9, 99.2, 99.6])],
                },
                Block::Item {
                    item_id: new_id("item"),
                    title: "Submit 1.1.1 to App Review".into(),
                    status: ItemStatus::InProgress,
                },
            ],
        )?;
        Ok(())
    }

    fn notes_chat(&self, b: &Bots) -> RpcResult<()> {
        let c = &b.notes.chat_id;
        self.user(c, 3 * DAY, "Any broken links in the docs?")?;
        self.say(
            c,
            Some(&b.notes),
            3 * DAY - 2 * MIN,
            vec![
                tools(&[("Bash", "lychee docs/"), ("Edit", "docs/guide.md")], 19),
                text("Found three and fixed them. The guide pointed at the old `/api/v0` paths."),
                Block::Table {
                    title: Some("Links fixed".into()),
                    columns: strs(&["Page", "Was", "Now"]),
                    rows: vec![
                        row(&["guide.md", "/api/v0/notes", "/api/v1/notes"]),
                        row(&["guide.md", "/api/v0/share", "/api/v1/share-links"]),
                        row(&["index.md", "lumen.app/beta", "lumen.app/download"]),
                    ],
                },
            ],
        )?;
        Ok(())
    }

    fn personal_chats(&self, b: &Bots) -> RpcResult<()> {
        let c = &b.atlas.chat_id;
        self.user(
            c,
            30 * HOUR,
            "Which vector database should Lumen use for semantic search? We have ~2M notes.",
        )?;
        self.say(c, Some(&b.atlas), 30 * HOUR - 6 * MIN, vec![
            tools(&[("WebSearch", "pgvector vs qdrant 2026 benchmark"), ("WebFetch", "qdrant.tech/benchmarks"), ("WebFetch", "github.com/pgvector/pgvector"), ("Bash", "python bench.py --n 2000000")], 312),
            text("Short answer: **stay on Postgres with pgvector** until you pass ~10M vectors. You already run Postgres for Harbor, it is fast enough at 2M, and it keeps one database to back up."),
            Block::Table {
                title: Some("At 2M vectors, 768 dimensions".into()),
                columns: strs(&["", "pgvector (HNSW)", "Qdrant", "LanceDB"]),
                rows: vec![
                    row(&["p95 query", "18 ms", "9 ms", "24 ms"]),
                    row(&["Recall@10", "0.97", "0.98", "0.95"]),
                    row(&["Index build", "41 min", "12 min", "19 min"]),
                    row(&["New service to run", "No", "Yes", "No (embedded)"]),
                    row(&["Monthly cost", "$0 extra", "~$95", "$0 extra"]),
                ],
            },
            Block::Chart {
                title: Some("p95 query time by size (ms)".into()),
                kind: "line".into(),
                labels: strs(&["250k", "500k", "1M", "2M", "5M", "10M"]),
                series: vec![series("pgvector", &[4.0, 6.0, 11.0, 18.0, 39.0, 81.0]), series("Qdrant", &[3.0, 4.0, 6.0, 9.0, 14.0, 22.0])],
            },
            Block::Attachment { name: "vector-benchmarks.csv".into(), path: "~/.bosun/bots/atlas/work/vector-benchmarks.csv".into() },
        ])?;
        self.d.memory_write(&b.atlas.id, "# Atlas\n\n- Maya prefers boring tech she already runs.\n- Always give a one-line answer first.\n")?;

        let c = &b.ledger.chat_id;
        self.user(c, 4 * DAY, "How is spend tracking this quarter?")?;
        self.say(c, Some(&b.ledger), 4 * DAY - 3 * MIN, vec![
            text("Spend is up 18% on last quarter, almost all of it hosting for the Lumen beta. Revenue grew faster, so the margin improved."),
            Block::Chart {
                title: Some("Monthly revenue and spend (USD)".into()),
                kind: "bar".into(),
                labels: strs(&["Jul", "Aug", "Sep", "Oct", "Nov", "Dec"]),
                series: vec![series("revenue", &[4200.0, 4900.0, 5600.0, 6800.0, 7900.0, 8400.0]), series("spend", &[1900.0, 2050.0, 2100.0, 2380.0, 2460.0, 2510.0])],
            },
            Block::Table {
                title: Some("Biggest costs in December".into()),
                columns: strs(&["Vendor", "Amount", "vs Nov"]),
                rows: vec![row(&["Fly.io", "$890", "+12%"]), row(&["Postmark", "$310", "+4%"]), row(&["Figma", "$180", "0%"]), row(&["Apple Developer", "$99", "0%"])],
            },
        ])?;
        self.user(c, 3 * HOUR + 2 * MIN, "Reconcile the December invoices.")?;
        self.card(
            &b.ledger,
            c,
            3 * HOUR,
            "budget",
            json!({ "scope": "bot", "scope_id": b.ledger.id, "period": "monthly", "raise_to": 75.0 }),
            vec![text("Reconciling 38 invoices would take me past this month's budget.")],
            |id| Block::Budget {
                card_id: id.into(),
                scope: "bot".into(),
                name: "Ledger".into(),
                period: "this month".into(),
                spent_usd: 52.32,
                limit_usd: 50.0,
                raise_to_usd: 75.0,
                decision: None,
                expires_at: None,
            },
        )?;

        let c = &b.scout.chat_id;
        self.user(c, 7 * HOUR, "Sweep my inbox and tell me what matters.")?;
        self.say(
            c,
            Some(&b.scout),
            7 * HOUR - 2 * MIN,
            vec![
                text("43 new emails. 39 can wait or are newsletters. These four need you:"),
                Block::Item {
                    item_id: new_id("item"),
                    title: "Reply to Mira about the Harbor API contract".into(),
                    status: ItemStatus::NeedsYou,
                },
                Block::Item {
                    item_id: new_id("item"),
                    title: "Sign the Fly.io enterprise quote".into(),
                    status: ItemStatus::NeedsYou,
                },
                Block::Item {
                    item_id: new_id("item"),
                    title: "Renew lumen.app (expires Jan 3)".into(),
                    status: ItemStatus::InProgress,
                },
                Block::Item {
                    item_id: new_id("item"),
                    title: "Podcast intro with Dev Tools Weekly".into(),
                    status: ItemStatus::Waiting,
                },
            ],
        )?;
        self.user(c, 50 * MIN, "Log in to Vercel and download last month's invoice.")?;
        self.say(
            c,
            Some(&b.scout),
            48 * MIN,
            vec![
                text("I need your Vercel login for that."),
                Block::Vault {
                    card_id: new_id("card"),
                    entry: "Vercel".into(),
                    origin: "https://vercel.com".into(),
                    decision: Some("allow".into()),
                },
            ],
        )?;
        self.say(
            c,
            Some(&b.scout),
            45 * MIN,
            vec![
                tools(&[("browser_open", "https://vercel.com/account/invoices"), ("browser_click", "November 2026"), ("browser_download", "invoice.pdf")], 38),
                text("Done. November's invoice is **$412.80**, the same plan as October. I filed it with Ledger."),
                Block::Attachment { name: "vercel-invoice-2026-11.pdf".into(), path: "~/.bosun/bots/scout/work/vercel-invoice-2026-11.pdf".into() },
            ],
        )?;

        let c = &b.quill.chat_id;
        self.user(c, 20 * HOUR, "Draft the launch post for Lumen 2.4. Short, no hype.")?;
        self.say(c, Some(&b.quill), 20 * HOUR - MIN, vec![text(
            "**Lumen 2.4: dark mode, and search that keeps up with you**\n\nSearch is now 3× faster. On a library of 10,000 notes, results show in under 100 ms, before you finish typing.\n\nAlso new:\n\n- **Dark mode** that follows your system, or not.\n- **Tags** you can filter by, from the sidebar or with `#`.\n- **An onboarding checklist** for new teammates.\n\nUpdate from the app, or download it at lumen.app.",
        )])?;
        self.say(
            c,
            Some(&b.quill),
            20 * HOUR - 2 * MIN,
            vec![Block::Decision {
                card_id: new_id("card"),
                question: "Which headline should lead?".into(),
                options: strs(&[
                    "Search that keeps up with you",
                    "Lumen, now in the dark",
                    "3× faster search",
                ]),
                answer: Some("Search that keeps up with you".into()),
            }],
        )?;
        self.user(c, 19 * HOUR, "The first one. Keep it.")?;
        self.say(
            c,
            Some(&b.quill),
            19 * HOUR - MIN,
            vec![text("Kept. I saved the post to the Launch crew's shared notes.")],
        )?;
        Ok(())
    }

    fn automation_chats(&self, b: &Bots) -> RpcResult<()> {
        let c = &b.qa.chat_id;
        for (days, failed) in [(3, false), (2, false), (1, false)] {
            self.say(
                c,
                Some(&b.qa),
                days * DAY + 7 * HOUR,
                vec![
                    Block::RoutineEvent {
                        routine_id: String::new(),
                        name: "Nightly QA".into(),
                        trigger: "cron 0 2 * * *".into(),
                    },
                    text(if failed { "Checkout failed." } else { "All 12 flows passed." }),
                ],
            )?;
        }
        self.say(
            c,
            Some(&b.qa),
            8 * HOUR,
            vec![
                Block::RoutineEvent {
                    routine_id: String::new(),
                    name: "Nightly QA".into(),
                    trigger: "cron 0 2 * * *".into(),
                },
                tools(
                    &[
                        ("browser_open", "https://staging.lumen.app"),
                        ("browser_click", "Sign in"),
                        ("browser_fill", "email"),
                        ("browser_screenshot", "home"),
                    ],
                    214,
                ),
                text(
                    "11 of 12 flows passed. Checkout timed out once and passed on the retry. The home page:",
                ),
                Block::Image { url: self.shot(LUMEN_PNG)?, alt: "Lumen's home page on staging".into() },
                Block::Table {
                    title: Some("Flows".into()),
                    columns: strs(&["Flow", "Result", "Time"]),
                    rows: vec![
                        row(&["Sign up", "✓ passed", "4.2 s"]),
                        row(&["Sign in", "✓ passed", "1.8 s"]),
                        row(&["New note", "✓ passed", "0.9 s"]),
                        row(&["Search", "✓ passed", "0.4 s"]),
                        row(&["Share link", "✓ passed", "2.1 s"]),
                        row(&["Checkout", "⚠ passed on retry", "31.4 s"]),
                    ],
                },
                Block::Error {
                    message: "Checkout: waiting for #pay-button timed out after 30 s (first try)".into(),
                },
            ],
        )?;

        let c = &b.price.chat_id;
        self.say(c, Some(&b.price), 2 * DAY, vec![
            Block::RoutineEvent { routine_id: String::new(), name: "Hosting prices".into(), trigger: "watch https://fly.io/pricing".into() },
            text("Fly.io cut the price of shared CPU machines by 15% from January. Lumen's staging fleet would save about **$40 a month**."),
            Block::Chart {
                title: Some("shared-cpu-1x, 1 GB (USD a month)".into()),
                kind: "line".into(),
                labels: strs(&["Jul", "Aug", "Sep", "Oct", "Nov", "Dec", "Jan"]),
                series: vec![series("price", &[5.70, 5.70, 5.70, 5.92, 5.92, 5.92, 5.03])],
            },
        ])?;

        let c = &b.release.chat_id;
        self.say(c, Some(&b.release), 30 * HOUR, vec![
            Block::RoutineEvent { routine_id: String::new(), name: "Release notes".into(), trigger: "github maya/lumen pr_merged".into() },
            text("**Lumen 2.4 (draft)**\n\n### New\n- Onboarding checklist for new teammates (#128)\n- Filter notes by tag (#121)\n\n### Fixed\n- Scroll no longer jumps on long notes (#119)\n- Tag colours read well in light mode (#124)"),
        ])?;
        Ok(())
    }

    /// The Product section: a working team of agents where everything went well, for pictures
    /// of Bosun at its calmest.
    fn product_chats(&self, b: &Bots) -> RpcResult<()> {
        let pass = |names: &[&str]| -> Vec<PrCheck> {
            names.iter().map(|n| PrCheck { name: n.to_string(), status: "pass".into() }).collect()
        };

        // Forge: a careful review, small fixes pushed, merged green.
        let c = &b.forge.chat_id;
        self.user(c, 3 * HOUR, "Review Priya's payments refactor before I merge it.")?;
        self.say(c, Some(&b.forge), 3 * HOUR - 9 * MIN, vec![
            tools(&[("Bash", "gh pr checkout 214"), ("Read", "src/billing/invoice.rs"), ("Grep", "round_cents"), ("Bash", "cargo test billing::"), ("Bash", "cargo clippy -- -D warnings")], 284),
            text("**Approved.** The refactor is solid: invoices now go through one `Ledger` type instead of three helpers, and every amount stays in integer cents. I pushed three small fixes so it could merge today:"),
            Block::Table {
                title: Some("Review of #214".into()),
                columns: strs(&["Area", "Finding", "Status"]),
                rows: vec![
                    row(&["Rounding", "Tax was rounded per line, not per invoice", "✓ Fixed"]),
                    row(&["Retries", "Webhook retry could double-charge on timeout", "✓ Fixed, idempotency key"]),
                    row(&["Tests", "No test for a 0-cent invoice", "✓ Added"]),
                    row(&["Naming", "`calc2` and `calc_new`", "✓ Renamed"]),
                ],
            },
            Block::Diff {
                files: vec![
                    DiffFile { path: "src/billing/ledger.rs".into(), added: 214, removed: 0 },
                    DiffFile { path: "src/billing/invoice.rs".into(), added: 38, removed: 94 },
                    DiffFile { path: "src/webhooks/stripe.rs".into(), added: 12, removed: 4 },
                    DiffFile { path: "tests/billing.rs".into(), added: 96, removed: 7 },
                ],
            },
        ])?;
        self.user(c, 2 * HOUR, "Great. Merge it.")?;
        self.say(c, Some(&b.forge), 2 * HOUR - 2 * MIN, vec![
            tools(&[("Bash", "gh pr merge 214 --squash"), ("Bash", "gh run watch")], 166),
            text("Merged. All checks passed on main, and the coverage of `billing` went from 71% to **94%**."),
            Block::Pr {
                title: "One ledger for invoices, refunds and credits".into(),
                url: "https://github.com/maya/harbor-api/pull/214".into(),
                branch: "priya/ledger".into(),
                number: 214,
                state: "merged".into(),
                checks: pass(&["build", "test", "clippy", "coverage", "deploy preview"]),
            },
            Block::Chart {
                title: Some("Billing test coverage (%)".into()),
                kind: "line".into(),
                labels: strs(&["Nov 3", "Nov 10", "Nov 17", "Nov 24", "Dec 1", "Dec 8", "Today"]),
                series: vec![series("billing", &[58.0, 61.0, 64.0, 66.0, 71.0, 83.0, 94.0]), series("whole service", &[79.0, 80.0, 81.0, 82.0, 84.0, 86.0, 88.0])],
            },
        ])?;
        self.d.memory_write(&b.forge.id, "# Forge\n\n- Money is always integer cents.\n- Fix nits myself; ask only about behaviour changes.\n- Priya owns billing, Jonas owns sync.\n")?;

        // Pipeline: a release that rolled out cleanly.
        let c = &b.pipeline.chat_id;
        self.user(c, 90 * MIN, "Ship Harbor 3.2 to production.")?;
        self.say(c, Some(&b.pipeline), 85 * MIN, vec![
            tools(&[("Bash", "cargo build --release"), ("Bash", "fly deploy --strategy canary"), ("Bash", "curl -s https://api.harbor.dev/health")], 412),
            text("3.2 is on the canary, 5% of traffic, in all four regions. Errors are flat and p95 is **12% lower** than 3.1."),
            Block::Decision {
                card_id: new_id("card"),
                question: "Roll 3.2 out to everyone?".into(),
                options: strs(&["Roll out to 100%", "Hold at 5%", "Roll back"]),
                answer: Some("Roll out to 100%".into()),
            },
        ])?;
        self.say(c, Some(&b.pipeline), 35 * MIN, vec![
            tools(&[("Bash", "fly scale count 8 --region syd,sin,iad,fra"), ("Bash", "fly logs --since 30m | grep -c ERROR")], 1840),
            text("**Harbor 3.2 is live everywhere.** 30 minutes in: zero errors, no restarts, and latency settled lower than before."),
            Block::Chart {
                title: Some("Requests served by 3.2 (%)".into()),
                kind: "line".into(),
                labels: strs(&["09:10", "09:15", "09:20", "09:25", "09:30", "09:35", "09:40"]),
                series: vec![series("3.2", &[0.0, 5.0, 5.0, 5.0, 25.0, 60.0, 100.0]), series("3.1", &[100.0, 95.0, 95.0, 95.0, 75.0, 40.0, 0.0])],
            },
            Block::Table {
                title: Some("Regions".into()),
                columns: strs(&["Region", "Machines", "p95", "Health"]),
                rows: vec![
                    row(&["Sydney", "2", "96 ms", "✓ Healthy"]),
                    row(&["Singapore", "2", "121 ms", "✓ Healthy"]),
                    row(&["Virginia", "2", "118 ms", "✓ Healthy"]),
                    row(&["Frankfurt", "2", "124 ms", "✓ Healthy"]),
                ],
            },
            Block::Item { item_id: new_id("item"), title: "Release Harbor 3.2".into(), status: ItemStatus::Done },
        ])?;

        // Pixel: design QA against Figma, all fixed.
        let c = &b.pixel.chat_id;
        self.user(c, 5 * HOUR, "Check the new home page against the Figma file.")?;
        self.say(c, Some(&b.pixel), 5 * HOUR - 14 * MIN, vec![
            tools(&[("figma.get_frame", "Lumen / Home / Desktop"), ("browser_open", "https://staging.lumen.app"), ("browser_screenshot", "1440 × 900"), ("Edit", "src/pages/Home.vue")], 523),
            text("The home page now matches the design. I found five differences and fixed all of them; here it is on staging after the fixes:"),
            Block::Image { url: self.shot(LUMEN_PNG)?, alt: "Lumen's home page on staging, matching the Figma design".into() },
            Block::Table {
                title: Some("Against Figma".into()),
                columns: strs(&["Check", "Was", "Now"]),
                rows: vec![
                    row(&["Hero heading", "48 px / 600", "✓ 56 px / 650"]),
                    row(&["Card gap", "20 px", "✓ 24 px"]),
                    row(&["Button radius", "6 px", "✓ 10 px"]),
                    row(&["Muted text contrast", "3.9 : 1", "✓ 4.8 : 1 (AA)"]),
                    row(&["Mobile nav", "Wrapped at 375 px", "✓ One line"]),
                ],
            },
            Block::Pr {
                title: "Home page matches the new design".into(),
                url: "https://github.com/maya/lumen/pull/142".into(),
                branch: "bosun/home-polish".into(),
                number: 142,
                state: "merged".into(),
                checks: pass(&["test", "lint", "visual", "a11y"]),
            },
        ])?;

        // Echo: the support queue, cleared.
        let c = &b.echo.chat_id;
        self.user(c, 26 * HOUR, "How did support go this week?")?;
        self.say(c, Some(&b.echo), 26 * HOUR - 3 * MIN, vec![
            tools(&[("helpscout.list", "this week"), ("helpscout.reply", "41 conversations"), ("Write", "docs/faq/import.md")], 96),
            text("The queue is empty. I answered **41 conversations**, median first reply 6 minutes, and customers rated the replies **4.9 / 5**. Import from Notion came up nine times, so I wrote an FAQ page for it."),
            Block::Chart {
                title: Some("Conversations resolved per day".into()),
                kind: "bar".into(),
                labels: strs(&["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"]),
                series: vec![series("resolved", &[9.0, 8.0, 7.0, 6.0, 6.0, 3.0, 2.0])],
            },
            Block::Table {
                title: Some("Top topics".into()),
                columns: strs(&["Topic", "Conversations", "Outcome"]),
                rows: vec![
                    row(&["Import from Notion", "9", "✓ FAQ written"]),
                    row(&["Sync between devices", "7", "✓ Answered"]),
                    row(&["Team billing", "6", "✓ Answered"]),
                    row(&["Feature requests", "5", "✓ Added to the roadmap"]),
                ],
            },
            Block::Attachment { name: "import-from-notion.md".into(), path: "docs/faq/import.md".into() },
        ])?;

        // Beacon: the launch numbers.
        let c = &b.beacon.chat_id;
        self.user(c, 50 * MIN, "How did the 2.4 launch go?")?;
        self.say(c, Some(&b.beacon), 47 * MIN, vec![
            tools(&[("posthog.query", "weekly active users, 8 weeks"), ("posthog.funnel", "sign up → first note → invite"), ("stripe.revenue", "MRR")], 74),
            text("**The best launch Lumen has had.** Weekly active users are up **22%** in a week, and more of them stay: day-7 retention rose from 41% to 48%. The onboarding checklist is the main reason: people who finish it invite a teammate twice as often."),
            Block::Chart {
                title: Some("Weekly active users".into()),
                kind: "line".into(),
                labels: strs(&["Oct 27", "Nov 3", "Nov 10", "Nov 17", "Nov 24", "Dec 1", "Dec 8", "Dec 15"]),
                series: vec![series("2.4", &[8120.0, 8390.0, 8610.0, 8950.0, 9400.0, 9870.0, 10230.0, 12480.0])],
            },
            Block::Table {
                title: Some("Before and after 2.4".into()),
                columns: strs(&["", "2.3", "2.4", "Change"]),
                rows: vec![
                    row(&["Sign-up to first note", "64%", "79%", "+15 pts"]),
                    row(&["Day-7 retention", "41%", "48%", "+7 pts"]),
                    row(&["Invites per new user", "0.31", "0.62", "2×"]),
                    row(&["MRR", "$7,900", "$8,400", "+6%"]),
                ],
            },
        ])?;

        // Compass: a sized market, with sources.
        let c = &b.compass.chat_id;
        self.user(c, 2 * DAY, "Is team note-taking worth a push in New Zealand and Australia?")?;
        self.say(c, Some(&b.compass), 2 * DAY - 11 * MIN, vec![
            tools(&[("WebSearch", "ANZ knowledge worker count 2026"), ("WebFetch", "abs.gov.au/labour-force"), ("WebFetch", "stats.govt.nz/business-demography"), ("Bash", "python size_market.py")], 641),
            text("**Yes, start with design and software studios of 5 to 50 people.** They are about 38,000 teams across both countries, most already pay for a notes tool, and none of the big players price for teams that size."),
            Block::Table {
                title: Some("Market size, teams of 5 to 50".into()),
                columns: strs(&["Segment", "Teams", "Seats", "Yearly value"]),
                rows: vec![
                    row(&["Software studios", "14,200", "160k", "$11.5M"]),
                    row(&["Design agencies", "9,800", "84k", "$6.0M"]),
                    row(&["Consultancies", "13,900", "190k", "$13.7M"]),
                    row(&["Total", "37,900", "434k", "$31.2M"]),
                ],
            },
            Block::Chart {
                title: Some("Teams by country (thousands)".into()),
                kind: "bar".into(),
                labels: strs(&["Software", "Design", "Consulting"]),
                series: vec![series("Australia", &[11.1, 7.4, 11.2]), series("New Zealand", &[3.1, 2.4, 2.7])],
            },
            Block::Attachment { name: "anz-market-sizing.xlsx".into(), path: "~/.bosun/bots/compass/work/anz-market-sizing.xlsx".into() },
        ])?;
        Ok(())
    }

    fn workers(&self, b: &Bots, lumen_start: String) -> RpcResult<Vec<LiveWorker>> {
        // Workers that finished earlier, with their branches in the repo.
        let past = [
            (
                &b.lumen,
                &b.lumen_project,
                "onboarding",
                "Add an onboarding checklist for new teammates",
                "done",
                "Merged in #128",
                Some("https://github.com/maya/lumen/pull/128"),
                "merged",
                2 * DAY,
            ),
            (
                &b.harbor,
                &b.harbor_project,
                "flaky-tests",
                "Find out why the auth tests fail at midnight",
                "failed",
                "cargo test exited with 101",
                None,
                "",
                4 * HOUR,
            ),
            (
                &b.tide,
                &b.tide_project,
                "widgets",
                "Add home and lock screen widgets",
                "done",
                "Opened #57",
                Some("https://github.com/maya/tidewater/pull/57"),
                "open",
                27 * HOUR,
            ),
            (
                &b.lumen,
                &b.lumen_project,
                "tag-colours",
                "Fix tag colours in light mode",
                "stopped",
                "Stopped by Maya",
                None,
                "",
                5 * DAY,
            ),
        ];
        for (bot, project, name, task, status, line, pr, pr_state, ago) in past {
            let branch = format!("bosun/{name}");
            let repo = PathBuf::from(&project.path);
            git(&repo, &["branch", &branch, "main~2"], self.now, PEOPLE[3]);
            let id = new_id("wkr");
            let message_id = self.say(
                &bot.chat_id,
                Some(bot),
                ago + 30 * MIN,
                vec![Block::Worker {
                    worker_id: id.clone(),
                    name: name.into(),
                    harness: "claude".into(),
                    branch: branch.clone(),
                    status: status.into(),
                    status_line: line.into(),
                }],
            )?;
            self.d.db.insert_worker(&WorkerRow {
                w: Worker {
                    id: id.clone(),
                    bot_id: bot.id.clone(),
                    project_id: project.id.clone(),
                    name: name.into(),
                    branch,
                    worktree: repo.join(".bosun/worktrees").join(name).to_string_lossy().into(),
                    harness: "claude".into(),
                    task: task.into(),
                    status: status.into(),
                    status_line: line.into(),
                    summary: line.into(),
                    term_id: None,
                    pr_url: pr.map(String::from),
                    created_at: self.ago(ago + 40 * MIN),
                    finished_at: Some(self.ago(ago)),
                },
                repo: project.path.clone(),
                mode: "interactive".into(),
                pr_state: pr_state.into(),
                chat_id: bot.chat_id.clone(),
                message_id,
                hook_token: new_id("hook"),
            })?;
        }
        self.d.db.kv_set(&format!("demo_pulls:{}", b.lumen_project.id), &lumen_pulls().to_string())?;
        self.d.db.kv_set(&format!("demo_pulls:{}", b.harbor_project.id), &harbor_pulls().to_string())?;
        self.d.db.kv_set(
            &format!("demo_pulls:{}", b.tide_project.id),
            &json!([pull(
                57,
                20,
                "Home and lock screen widgets",
                "bosun/widgets",
                "maya",
                false,
                "REVIEW_REQUIRED",
                &["pass", "pass", "pending"]
            )])
            .to_string(),
        )?;

        // Live ones start once the server listens; their cards go in the message that started them.
        let ctx = |bot: &Bot, message_id: String| TurnCtx {
            no_tools: false,
            bot_id: bot.id.clone(),
            chat_id: bot.chat_id.clone(),
            message_id,
            unattended: false,
            approval_mode: None,
            run_id: None,
            from_owner: true,
        };
        let harbor_msg = self.say(
            &b.harbor.chat_id,
            Some(&b.harbor),
            2 * HOUR,
            vec![text("Starting a worker on per-key rate limits while the auth fix is reviewed.")],
        )?;
        Ok(vec![
            LiveWorker {
                ctx: ctx(&b.lumen, lumen_start.clone()),
                name: "dark-mode",
                task: "Add a dark mode toggle to settings",
            },
            LiveWorker {
                ctx: ctx(&b.lumen, lumen_start),
                name: "search-speed",
                task: "Make search results load in under 100 ms",
            },
            LiveWorker {
                ctx: ctx(&b.harbor, harbor_msg),
                name: "rate-limits",
                task: "Add per-key rate limits to the public API",
            },
        ])
    }

    /// The bot list the way an owner might keep it: sections for work and for home, folders in
    /// them, automations on their own.
    fn layout(&self, b: &Bots) -> RpcResult<()> {
        let section = |id: &str, name: &str, kinds: &[&str], icon: &str| SideSection {
            id: id.into(),
            name: name.into(),
            kinds: kinds.iter().map(|k| k.to_string()).collect(),
            icon: icon.into(),
        };
        let folder = |id: &str, name: &str, section: &str| SideFolder {
            id: id.into(),
            name: name.into(),
            section: section.into(),
        };
        let place = |key: String, section: &str, folder: Option<&str>| SidePlace {
            key,
            section: section.into(),
            folder: folder.map(Into::into),
        };
        let bot = |b: &Bot| format!("bot:{}", b.id);
        let mut places = vec![
            place(bot(&b.harbor), "s_work", Some("f_clients")),
            place(bot(&b.notes), "s_work", Some("f_clients")),
            place(bot(&b.ledger), "s_personal", Some("f_studio")),
            place(bot(&b.scout), "s_personal", Some("f_studio")),
            place(bot(&b.forge), "s_product", Some("f_eng")),
            place(bot(&b.pipeline), "s_product", Some("f_eng")),
            place(bot(&b.pixel), "s_product", Some("f_design")),
            place(bot(&b.echo), "s_product", Some("f_design")),
            place(bot(&b.beacon), "s_product", Some("f_growth")),
            place(bot(&b.compass), "s_product", Some("f_growth")),
        ];
        for g in self.d.list_groups()? {
            let home = match g.name.as_str() {
                "Ops room" => "s_work",
                "Release room" => "s_product",
                _ => "s_personal",
            };
            places.push(place(format!("group:{}", g.id), home, None));
        }
        self.d.set_side_layout(SideLayout {
            rev: self.d.side_layout()?.rev,
            sections: vec![
                section("s_product", "Product", &[], "rocket"),
                section("s_work", "Work", &["project"], "briefcase"),
                section("s_personal", "Personal", &["bot", "group"], "house"),
                section("s_automations", "Automations", &["automation"], "clock"),
            ],
            folders: vec![
                folder("f_eng", "Engineering", "s_product"),
                folder("f_design", "Design & Support", "s_product"),
                folder("f_growth", "Growth & Research", "s_product"),
                folder("f_clients", "Client work", "s_work"),
                folder("f_studio", "Studio", "s_personal"),
            ],
            places,
            order: vec![],
        })?;
        Ok(())
    }

    fn groups(&self, b: &Bots) -> RpcResult<()> {
        let crew = self
            .d
            .create_group("Launch crew", &[b.quill.id.clone(), b.atlas.id.clone(), b.scout.id.clone()])?;
        let c = &crew.id;
        self.user(c, 18 * HOUR, "@Atlas pull the numbers for the 2.4 post, @Quill fold them in.")?;
        self.say(
            c,
            Some(&b.atlas),
            18 * HOUR - 2 * MIN,
            vec![
                text("Numbers for the post, all from the last 30 days:"),
                Block::Table {
                    title: None,
                    columns: strs(&["Metric", "Value"]),
                    rows: vec![
                        row(&["Search p95", "84 ms (was 240 ms)"]),
                        row(&["Weekly active", "12,480 (+22%)"]),
                        row(&["Notes created", "1.9M"]),
                    ],
                },
                Block::BotMessage {
                    direction: "handoff".into(),
                    peer_bot_id: b.quill.id.clone(),
                    peer_name: "Quill".into(),
                    text: "Numbers are above. The 3× search claim holds.".into(),
                },
            ],
        )?;
        self.say(
            c,
            Some(&b.quill),
            18 * HOUR - 4 * MIN,
            vec![text(
                "Thanks, Atlas. Updated the post: *“Search is now 3× faster: under 100 ms on 10,000 notes.”*",
            )],
        )?;
        self.say(
            c,
            Some(&b.scout),
            18 * HOUR - 6 * MIN,
            vec![text("I'll queue it for Thursday 9 am and remind Maya the evening before.")],
        )?;
        self.d.group_memory_write(c, "# Launch crew\n\n- Launch posts go out Thursday 9 am NZT.\n- No hype words: \"revolutionary\", \"game-changing\".\n")?;

        let ops =
            self.d.create_group("Ops room", &[b.qa.id.clone(), b.price.id.clone(), b.harbor.id.clone()])?;
        let c = &ops.id;
        self.say(c, Some(&b.qa), 7 * HOUR, vec![text("Checkout timed out once on staging last night. @Harbor API, anything slow on `/billing` around 02:10?")])?;
        self.say(c, Some(&b.harbor), 7 * HOUR - 3 * MIN, vec![
            tools(&[("Bash", "grep 02:1 logs/harbor.log | grep billing")], 4),
            text("Yes: one query on `invoices` took 28 s while a migration held a lock. It is a one-off; the migration is done."),
        ])?;

        let room = self.d.create_group(
            "Release room",
            &[b.forge.id.clone(), b.pipeline.id.clone(), b.beacon.id.clone(), b.pixel.id.clone()],
        )?;
        let c = &room.id;
        self.user(c, 30 * MIN, "Morning team. Where is Harbor 3.2?")?;
        self.say(c, Some(&b.forge), 29 * MIN, vec![text("Reviewed and merged: #214 (the ledger) and #209 (rate limits). Nothing open blocks the release.")])?;
        self.say(
            c,
            Some(&b.pipeline),
            28 * MIN,
            vec![
                text("Live in all four regions since 09:40. Zero errors, p95 down 12%."),
                Block::Table {
                    title: None,
                    columns: strs(&["Check", "Result"]),
                    rows: vec![
                        row(&["Canary (5%)", "✓ 30 min clean"]),
                        row(&["Full rollout", "✓ 8 machines healthy"]),
                        row(&["Smoke tests", "✓ 24 / 24"]),
                    ],
                },
            ],
        )?;
        self.say(
            c,
            Some(&b.pixel),
            27 * MIN,
            vec![text("Visual tests pass on every page. The new home page shipped with it.")],
        )?;
        self.say(c, Some(&b.beacon), 26 * MIN, vec![
            text("Early numbers look good: API errors at a 30-day low, and sync is **18% faster** for Lumen users."),
            Block::BotMessage {
                direction: "handoff".into(),
                peer_bot_id: b.pipeline.id.clone(),
                peer_name: "Pipeline".into(),
                text: "Thanks for the clean rollout. I'll post the one-week numbers on Monday.".into(),
            },
        ])?;
        self.d.group_memory_write(c, "# Release room\n\n- Releases: canary 5% for 30 min, then everyone.\n- Never deploy on Fridays.\n")?;
        Ok(())
    }

    fn items(&self, b: &Bots) -> RpcResult<()> {
        let add = |bot: &Bot, title: &str, body: &str, status: ItemStatus, ago: i64| -> RpcResult<()> {
            let mut item = self.d.add_item(&bot.id, title, body, status)?;
            item.created_at = self.ago(ago);
            item.updated_at = self.ago(ago / 2);
            self.d.db.save_item(&item)
        };
        use ItemStatus::*;
        add(&b.lumen, "Ship 2.4", "Dark mode and fast search, then release on Thursday.", NeedsYou, DAY)?;
        add(&b.lumen, "Dark mode toggle", "Worker dark-mode.", InProgress, 3 * HOUR)?;
        add(&b.lumen, "Search under 100 ms", "Worker search-speed.", InProgress, 3 * HOUR)?;
        add(&b.lumen, "Review the Notion import PR", "#131 by Priya; one failing check.", Waiting, 2 * DAY)?;
        add(&b.lumen, "Onboarding checklist", "Merged in #128.", Done, 2 * DAY)?;
        add(&b.harbor, "Fix midnight token expiry", "", InProgress, 5 * HOUR)?;
        add(&b.harbor, "Per-key rate limits", "Worker rate-limits.", InProgress, 2 * HOUR)?;
        add(&b.tide, "Submit 1.1.1 to App Review", "", InProgress, 6 * HOUR)?;
        add(&b.tide, "Widgets PR #57", "Waiting on UI tests.", Waiting, DAY)?;
        add(&b.scout, "Reply to Mira about the Harbor API contract", "", NeedsYou, 7 * HOUR)?;
        add(&b.scout, "Sign the Fly.io enterprise quote", "", NeedsYou, 7 * HOUR)?;
        add(&b.scout, "Renew lumen.app", "Expires Jan 3.", InProgress, 7 * HOUR)?;
        add(&b.scout, "Podcast intro with Dev Tools Weekly", "Waiting on their dates.", Waiting, 3 * DAY)?;
        add(&b.ledger, "Reconcile December invoices", "", InProgress, 3 * HOUR)?;
        add(&b.ledger, "File GST return", "Due Jan 28.", Waiting, 4 * DAY)?;
        add(&b.qa, "Checkout timeout on staging", "Once in 10 runs.", InProgress, 8 * HOUR)?;
        add(&b.forge, "Review #214, the payments ledger", "Merged with three fixes.", Done, 3 * HOUR)?;
        add(&b.forge, "Review #209, rate limits", "Merged.", Done, DAY)?;
        add(&b.pipeline, "Release Harbor 3.2", "Live in four regions.", Done, 90 * MIN)?;
        add(&b.pipeline, "Move CI to bigger runners", "Builds 2.4× faster.", Done, 3 * DAY)?;
        add(&b.pixel, "Home page matches Figma", "Merged in #142.", Done, 5 * HOUR)?;
        add(&b.echo, "Clear this week's support queue", "41 answered, 4.9 / 5.", Done, DAY)?;
        add(&b.echo, "FAQ: import from Notion", "", Done, DAY)?;
        add(&b.beacon, "2.4 launch report", "", Done, 50 * MIN)?;
        add(&b.compass, "Size the ANZ market", "$31M a year in teams of 5 to 50.", Done, 2 * DAY)?;
        Ok(())
    }

    fn routines(&self, b: &Bots) -> RpcResult<()> {
        let cron = |e: &str| Trigger::Cron { expr: e.into() };
        let make = |bot: &Bot, name: &str, prompt: &str, triggers: Vec<Trigger>, active: bool| {
            self.d.create_routine(RoutineCreate {
                bot_id: bot.id.clone(),
                name: name.into(),
                prompt: prompt.into(),
                triggers,
                filters: vec![],
                timezone: Some("Pacific/Auckland".into()),
                in_chat: Some(true),
                remember_items: Some(false),
                active: Some(active),
                approval_mode: None,
            })
        };
        let qa = make(
            &b.qa,
            "Nightly QA",
            "Run every main flow on staging and report failures with screenshots.",
            vec![cron("0 2 * * *")],
            true,
        )?;
        make(
            &b.price,
            "Hosting prices",
            "Say when a price on these pages changes.",
            vec![Trigger::Watch { command: None, file: Some("pricing-pages.txt".into()), every_secs: 3600 }],
            true,
        )?;
        make(
            &b.release,
            "Release notes",
            "Write release notes for each merged PR.",
            vec![Trigger::Github { repo: "maya/lumen".into(), events: strs(&["pr_merged"]) }],
            true,
        )?;
        make(
            &b.ledger,
            "Monthly close",
            "Reconcile last month's invoices and report the margin.",
            vec![cron("0 9 1 * *")],
            true,
        )?;
        make(
            &b.scout,
            "Morning inbox sweep",
            "Sweep the inbox and list what needs Maya.",
            vec![cron("0 8 * * 1-5")],
            true,
        )?;
        make(
            &b.lumen,
            "Weekly digest",
            "Summarise the week's merged work and open risks.",
            vec![cron("0 16 * * 5")],
            true,
        )?;
        make(
            &b.lumen,
            "Release deadline",
            "If 2.4 is not out by then, say what blocks it.",
            vec![Trigger::Deadline { at: self.now + 2 * DAY }],
            true,
        )?;
        make(&b.quill, "Changelog tidy", "Tidy the changelog wording.", vec![cron("0 10 * * 1")], false)?;
        // Run history for Nightly QA: a week of nights, one that failed.
        for n in 1..=7 {
            let started = self.ago(n * DAY) - (self.now % DAY) + 2 * HOUR;
            let (status, summary) = if n == 4 {
                ("error", "Sign-up flow failed: email never arrived")
            } else {
                ("done", "All main flows passed")
            };
            self.d.db.insert_run(&Run {
                id: new_id("run"),
                routine_id: qa.id.clone(),
                bot_id: b.qa.id.clone(),
                trigger: "cron 0 2 * * *".into(),
                status: status.into(),
                summary: summary.into(),
                test: false,
                started_at: started,
                finished_at: Some(started + 3 * MIN + n * 7_000),
            })?;
        }
        Ok(())
    }

    #[allow(clippy::type_complexity)]
    fn usage(&self, b: &Bots) -> RpcResult<()> {
        // (bot, project, harness, provider, account, model, daily input tokens, output, $ per day, source)
        let plans: Vec<(&Bot, Option<&Project>, &str, &str, &str, &str, i64, i64, f64, &str)> = vec![
            (
                &b.lumen,
                Some(&b.lumen_project),
                "claude",
                "anthropic",
                "Claude Max",
                "claude-opus-4-5",
                2_400_000,
                160_000,
                18.0,
                "included",
            ),
            (
                &b.harbor,
                Some(&b.harbor_project),
                "claude",
                "anthropic",
                "Claude Max",
                "claude-sonnet-4-5",
                1_300_000,
                90_000,
                5.4,
                "included",
            ),
            (
                &b.tide,
                Some(&b.tide_project),
                "claude",
                "anthropic",
                "Claude Team",
                "claude-sonnet-4-5",
                700_000,
                50_000,
                2.9,
                "included",
            ),
            (
                &b.main,
                None,
                "claude",
                "anthropic",
                "Claude Max",
                "claude-opus-4-5",
                300_000,
                20_000,
                2.2,
                "included",
            ),
            (
                &b.release,
                None,
                "codex",
                "openai",
                "ChatGPT Pro",
                "gpt-5-codex",
                400_000,
                40_000,
                1.1,
                "included",
            ),
            (
                &b.scout,
                None,
                "claude",
                "anthropic",
                "Claude Max",
                "claude-haiku-4-5",
                600_000,
                30_000,
                0.75,
                "included",
            ),
            (
                &b.atlas,
                None,
                "claude",
                "openrouter",
                "OpenRouter",
                "anthropic/claude-sonnet-4.5",
                500_000,
                60_000,
                3.6,
                "reported",
            ),
            (
                &b.ledger,
                None,
                "claude",
                "openrouter",
                "OpenRouter",
                "anthropic/claude-sonnet-4.5",
                520_000,
                50_000,
                4.36,
                "reported",
            ),
        ];
        let mut plans = plans;
        for (bot, model, inp, usd) in [
            (&b.forge, "claude-opus-4-5", 1_100_000, 6.4),
            (&b.pixel, "claude-sonnet-4-5", 600_000, 2.1),
            (&b.echo, "claude-haiku-4-5", 900_000, 0.9),
            (&b.beacon, "claude-sonnet-4-5", 400_000, 1.6),
            (&b.compass, "claude-opus-4-5", 500_000, 3.1),
        ] {
            plans.push((
                bot,
                None,
                "claude",
                "anthropic",
                "Claude Max",
                model,
                inp,
                inp / 14,
                usd,
                "included",
            ));
        }
        plans.push((
            &b.pipeline,
            None,
            "codex",
            "openai",
            "ChatGPT Pro",
            "gpt-5-codex",
            700_000,
            50_000,
            2.4,
            "included",
        ));
        let mut seed: u64 = 0x5eed;
        let mut rand = move || {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            ((seed >> 33) as f64) / (u32::MAX as f64 / 2.0)
        };
        let (_, month_start) = self.d.day_and_month_start(self.now);
        for day in 0..30 {
            // Busier on weekdays and growing over the month.
            let weekday = (day % 7) < 5;
            let trend = 0.6 + 0.4 * (30 - day) as f64 / 30.0;
            for (bot, project, harness, provider, account, model, inp, out, usd, source) in &plans {
                let mut f = trend * if weekday { 1.0 } else { 0.45 } * (0.75 + 0.5 * rand());
                // The pay-as-you-go bots sit just under or over their budgets this month.
                if *source == "reported" {
                    f = 1.0;
                }
                let at = self.now - day * DAY - HOUR * (1 + (rand() * 9.0) as i64);
                if *source == "reported" && at < month_start {
                    continue;
                }
                self.d.record_usage(UsageRow {
                    id: String::new(),
                    at,
                    bot_id: bot.id.clone(),
                    project_id: project.map(|p| p.id.clone()).unwrap_or_default(),
                    chat_id: bot.chat_id.clone(),
                    message_id: String::new(),
                    worker_id: String::new(),
                    run_id: String::new(),
                    harness: harness.to_string(),
                    provider: provider.to_string(),
                    account: account.to_string(),
                    model: model.to_string(),
                    input_tokens: (*inp as f64 * f) as i64,
                    output_tokens: (*out as f64 * f) as i64,
                    cache_read_tokens: (*inp as f64 * f * 3.0) as i64,
                    cache_write_tokens: (*inp as f64 * f * 0.2) as i64,
                    cost_usd: Some((usd * f * 100.0).round() / 100.0),
                    source: source.to_string(),
                    request_id: String::new(),
                    what: String::new(),
                    quantity: None,
                    unit: String::new(),
                })?;
            }
        }
        let budget = |scope: &str, id: &str, daily: Option<f64>, monthly: Option<f64>| {
            self.d.set_budget(BudgetP {
                scope: scope.into(),
                scope_id: id.into(),
                daily_usd: daily,
                monthly_usd: monthly,
            })
        };
        budget("bot", &b.ledger.id, None, Some(50.0))?;
        budget("bot", &b.atlas.id, Some(5.0), Some(60.0))?;
        Ok(())
    }

    fn extras(&self, b: &Bots) -> RpcResult<()> {
        for (name, seen) in [("Maya's iPhone", 4 * MIN), ("Studio iPad", 2 * DAY), ("MacBook Air", 6 * DAY)] {
            let device = Device {
                id: new_id("dev"),
                name: name.into(),
                created_at: self.ago(20 * DAY),
                last_seen: self.ago(seen),
                online: false,
                added_by: None,
                full_control: true,
            };
            self.d.db.add_device(&device, &crate::devices::token_hash(&new_id("demo")))?;
        }
        let _ = b;
        Ok(())
    }
}

#[allow(clippy::too_many_arguments)]
fn pull(
    number: u32,
    hours_ago: i64,
    title: &str,
    branch: &str,
    author: &str,
    draft: bool,
    review: &str,
    checks: &[&str],
) -> Value {
    let updated = (chrono::Utc::now() - chrono::Duration::hours(hours_ago))
        .to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    let rollup: Vec<Value> = checks
        .iter()
        .enumerate()
        .map(|(i, c)| {
            let name = ["test", "lint", "e2e", "preview", "build"][i % 5];
            let (status, conclusion) = match *c {
                "pass" => ("COMPLETED", "SUCCESS"),
                "fail" => ("COMPLETED", "FAILURE"),
                _ => ("IN_PROGRESS", ""),
            };
            json!({ "__typename": "CheckRun", "name": name, "status": status, "conclusion": conclusion, "detailsUrl": "" })
        })
        .collect();
    json!({
        "number": number,
        "title": title,
        "headRefName": branch,
        "author": { "login": author },
        "url": format!("https://github.com/maya/lumen/pull/{number}"),
        "isDraft": draft,
        "reviewDecision": review,
        "mergeable": if review == "CHANGES_REQUESTED" { "CONFLICTING" } else { "MERGEABLE" },
        "updatedAt": updated,
        "statusCheckRollup": rollup,
    })
}

fn lumen_pulls() -> Value {
    json!([
        pull(
            133,
            0,
            "Dark mode toggle in settings",
            "bosun/dark-mode",
            "bosun-bot",
            true,
            "",
            &["pending", "pass"]
        ),
        pull(
            132,
            1,
            "Search results in under 100 ms",
            "bosun/search-speed",
            "bosun-bot",
            true,
            "",
            &["pass", "pass", "pending"]
        ),
        pull(
            131,
            26,
            "Import pages from Notion",
            "feature/import-notion",
            "priya",
            false,
            "CHANGES_REQUESTED",
            &["pass", "pass", "fail"]
        ),
        pull(
            129,
            50,
            "Bump vite to 8.4",
            "deps/vite",
            "app/dependabot",
            false,
            "APPROVED",
            &["pass", "pass", "pass", "pass"]
        ),
    ])
}

fn harbor_pulls() -> Value {
    json!([
        pull(
            88,
            5,
            "Fix token expiry at midnight UTC",
            "fix/token-midnight",
            "maya",
            false,
            "APPROVED",
            &["pass", "pass"]
        ),
        pull(87, 0, "Per-key rate limits", "bosun/rate-limits", "bosun-bot", true, "", &["pending"]),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_second_demo_daemon_is_refused() {
        let tmp = tempfile::tempdir().unwrap();
        let fake = tmp.path().join("fake");
        let mut config = crate::Config::for_home(tmp.path().join("demo"));
        config.fake_harness = Some(fake);
        let first = claim_home(&config).unwrap();
        std::fs::write(config.home.join("bosun.db"), "seeded").unwrap();
        assert!(claim_home(&config).is_err());
        assert!(config.home.join("bosun.db").exists(), "the running demo's data is kept");
        drop(first);
        // Another test spawning a process at this moment holds a copy of the lock's file until
        // its exec closes it (flock is per open file), so the lock frees within a moment.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while claim_home(&config).is_err() {
            assert!(std::time::Instant::now() < deadline, "the lock was never freed");
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert!(!config.home.join("bosun.db").exists());
        config.fake_harness = None;
        assert!(claim_home(&config).is_err());
    }

    #[test]
    fn only_a_demo_home_is_wiped() {
        let tmp = tempfile::tempdir().unwrap();
        let real = tmp.path().join("real");
        std::fs::create_dir_all(&real).unwrap();
        std::fs::write(real.join("bosun.db"), b"precious").unwrap();
        assert!(prepare_home(&real).is_err());
        assert_eq!(std::fs::read(real.join("bosun.db")).unwrap(), b"precious");

        let demo = tmp.path().join("demo");
        prepare_home(&demo).unwrap();
        std::fs::write(demo.join("bosun.db"), b"old demo").unwrap();
        prepare_home(&demo).unwrap();
        assert!(demo.join(MARKER).is_file());
        assert!(!demo.join("bosun.db").exists());

        let empty = tmp.path().join("empty");
        std::fs::create_dir_all(&empty).unwrap();
        prepare_home(&empty).unwrap();
        assert!(empty.join(MARKER).is_file());
    }
}
