//! Types shared by the daemon, the CLI and (through generated TypeScript) the apps.
//!
//! Every type here derives `TS`; `cargo test -p bosun-proto` writes
//! `packages/client/src/generated/proto.ts`. Times are milliseconds since the Unix epoch.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use ts_rs::TS;

/// Version of the wire protocol. Bump when a change breaks older clients.
pub const PROTOCOL_VERSION: u32 = 1;

/// JSON-RPC error codes used by the daemon.
pub mod codes {
    pub const PARSE: i32 = -32700;
    pub const INVALID_REQUEST: i32 = -32600;
    pub const METHOD_NOT_FOUND: i32 = -32601;
    pub const INVALID_PARAMS: i32 = -32602;
    pub const INTERNAL: i32 = -32603;
    pub const UNAUTHORIZED: i32 = -32001;
    pub const NOT_FOUND: i32 = -32004;
    pub const REFUSED: i32 = -32010;
    /// A write based on an older version than the one stored (`side.set`): read again and redo.
    pub const CONFLICT: i32 = -32009;
}

fn yes() -> bool {
    true
}

impl Default for AppSettings {
    fn default() -> Self {
        serde_json::from_str("{}").expect("every field has a default")
    }
}

fn default_max_workers() -> u32 {
    3
}

impl Default for BotSettings {
    fn default() -> Self {
        serde_json::from_str("{}").expect("every field has a default")
    }
}

// The `proto!` macro sets the derives, so this one is written out.
#[allow(clippy::derivable_impls)]
impl Default for Usage {
    fn default() -> Self {
        Self {
            input_tokens: 0,
            output_tokens: 0,
            cost_usd: None,
            cache_read_tokens: 0,
            cache_write_tokens: 0,
            model: None,
        }
    }
}

macro_rules! proto {
    ($($item:item)*) => {$(
        #[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
        #[ts(export, export_to = "proto.ts")]
        $item
    )*};
}

proto! {
    pub struct HostInfo {
        pub id: String,
        pub name: String,
        /// Short label shown next to bots, like "M5" or "Unraid".
        pub tag: String,
        pub version: String,
        pub protocol: u32,
    }

    /// A command the owner can start for a project (a dev server, a test watcher).
    pub struct RunCommand {
        pub name: String,
        pub command: String,
    }

    /// A git repo on a host that could be a project.
    pub struct RepoChoice {
        pub path: String,
        /// The path with the home folder as `~`.
        pub short: String,
        pub name: String,
        /// When its `.git` last changed, in ms since the epoch.
        pub modified: i64,
    }

    /// What a project's settings can offer, read from its folder.
    pub struct ProjectSuggestions {
        /// Commands that set up a fresh copy, from the lockfiles there.
        pub setup: Vec<String>,
        /// Files at its root a worktree would miss, like `.env`.
        pub env_files: Vec<String>,
        /// Commands the repo names: package.json scripts, Makefile targets, Cargo.
        pub commands: Vec<RunCommand>,
    }

    /// A project bot's browser pane: the page the owner's app shows beside its chat.
    pub struct Pane {
        pub bot_id: String,
        pub open: bool,
        /// The page as the owner and the bot name it: a web address, or a file's path in the project.
        pub url: String,
        /// What the app loads: a web address, or a path on the host's own address (`/files/…`).
        pub src: String,
        pub title: String,
        /// Goes up each time someone opens a page or closes the pane (not when the page moves
        /// on by itself). An app loads `src` when this changes.
        pub rev: u32,
    }

    /// Something a bot's tool needs done in the pane, for an app that shows it to carry out.
    pub struct PaneRequest {
        pub id: String,
        pub bot_id: String,
        /// "load" (wait for the page of revision `arg`, answer `{url, title, text, failed, errors}`),
        /// "where" (answer the page's address), "eval" (run `arg` in the page, answer its value),
        /// "type" (type `arg` into the focused field) or "shot" (answer a PNG as base64).
        pub kind: String,
        pub arg: String,
    }

    /// A shell the owner opened in a bot's folder (a project's folder, or the bot's own work
    /// folder): their login shell in a terminal, for what a bot asks them to run by hand.
    pub struct Shell {
        pub id: String,
        pub bot_id: String,
        /// The folder it started in.
        pub cwd: String,
        /// Its terminal (attach at `/term/{term_id}`).
        pub term_id: String,
        pub started_at: i64,
    }

    /// A run command of a project and how its latest run stands.
    pub struct CommandState {
        /// Its name, or the command itself when it has none.
        pub name: String,
        pub command: String,
        /// "running", "stopped" (never started, stopped by the owner, or ended cleanly) or "failed".
        pub status: String,
        /// The hidden terminal of its latest run.
        pub term_id: Option<String>,
        pub started_at: Option<i64>,
        pub exit_code: Option<i32>,
        /// Ports its output says it listens on.
        pub ports: Vec<u16>,
    }

    pub struct PullCheck {
        pub name: String,
        /// "pass", "fail", "pending" or "skipped".
        pub state: String,
        pub url: Option<String>,
    }

    /// An open pull request of a project's repo, as `gh` reports it.
    pub struct PullRequest {
        pub number: u32,
        pub title: String,
        pub branch: String,
        pub author: String,
        pub url: String,
        pub draft: bool,
        pub checks: Vec<PullCheck>,
        /// "passing", "failing", "pending" or "none".
        pub checks_state: String,
        /// "approved", "changes_requested", "review_required" or empty.
        pub review: String,
        /// "yes", "conflicts" or "unknown".
        pub mergeable: String,
        pub updated_at: i64,
        /// The worker whose branch this is.
        pub worker_id: Option<String>,
    }

    pub struct ProjectPulls {
        pub pulls: Vec<PullRequest>,
        pub fetched_at: i64,
        /// Why the list could not be read (no `gh`, not signed in, no GitHub remote).
        pub error: Option<String>,
    }

    /// One checkout of a project's repo: the project folder itself or a worker's worktree.
    pub struct Worktree {
        /// Its folder is gone; pruning forgets it.
        #[serde(default)]
        pub stale: bool,
        pub path: String,
        /// Empty when no branch is checked out.
        pub branch: String,
        /// Short commit id.
        pub head: String,
        /// The project folder itself.
        pub main: bool,
        pub worker_id: Option<String>,
        /// Paths with uncommitted changes, untracked files included.
        pub changed: u32,
        /// What it adds to the default branch, commits and uncommitted edits together.
        pub files: u32,
        pub insertions: u32,
        pub deletions: u32,
    }

    /// Where a project's repo stands: its branch, how it compares with its upstream, what changed.
    pub struct ProjectStatus {
        pub branch: String,
        pub upstream: Option<String>,
        pub ahead: u32,
        pub behind: u32,
        pub changed: u32,
        pub worktrees: Vec<Worktree>,
    }

    /// A line of the commit graph in one row: which lane and which colour.
    pub struct GraphLine {
        pub lane: u32,
        pub colour: u32,
    }

    /// A name that points at a commit.
    pub struct GitRef {
        /// Short name, like `main`, `origin/main` or `v1.0`.
        pub name: String,
        /// "head" (the branch checked out), "branch", "remote" or "tag".
        pub kind: String,
        /// The worker whose branch this is.
        pub worker_id: Option<String>,
        /// Checked out in a worktree other than the one being looked at.
        pub worktree: bool,
    }

    /// One commit and how to draw its row of the graph. A row is drawn top to bottom: `ins` come
    /// from the top edge into the commit's dot, `pass` run straight through, `outs` leave the dot
    /// for the bottom edge.
    pub struct GitCommit {
        pub id: String,
        pub short: String,
        pub parents: Vec<String>,
        pub subject: String,
        pub author: String,
        pub email: String,
        /// When it was written, in ms.
        pub time: i64,
        pub refs: Vec<GitRef>,
        pub lane: u32,
        pub colour: u32,
        pub ins: Vec<GraphLine>,
        pub pass: Vec<GraphLine>,
        pub outs: Vec<GraphLine>,
    }

    pub struct GitLog {
        pub commits: Vec<GitCommit>,
        /// Older commits exist.
        pub more: bool,
        /// How many commits the whole history shown has, when cheap to know.
        pub total: Option<u32>,
    }

    pub struct GitBranch {
        pub name: String,
        pub remote: bool,
        pub head: String,
        pub upstream: Option<String>,
        pub ahead: u32,
        pub behind: u32,
        pub current: bool,
        pub worker_id: Option<String>,
    }

    pub struct GitTag {
        pub name: String,
        pub head: String,
    }

    pub struct GitRefs {
        /// The branch checked out, or empty.
        pub head: String,
        pub branches: Vec<GitBranch>,
        pub tags: Vec<GitTag>,
    }

    /// A path with changes. `staged` and `unstaged` are git's letters (M, A, D, R, C, T, `?` for a
    /// new file git does not track) or empty.
    pub struct GitFile {
        pub path: String,
        /// Where it was before a rename.
        pub orig_path: Option<String>,
        pub staged: String,
        pub unstaged: String,
        pub conflicted: bool,
    }

    /// One entry of a project folder, as `file.tree` lists it.
    pub struct FileEntry {
        pub name: String,
        /// From the folder's root, with `/` between parts.
        pub path: String,
        pub dir: bool,
    }

    /// A file as `file.read` and `file.write` give it back. `text` is empty when the file is
    /// binary or too large to edit here; `hash` says which version this is (for `base_hash`).
    pub struct FileText {
        pub path: String,
        pub text: String,
        pub binary: bool,
        pub too_large: bool,
        pub size: u64,
        pub mtime: i64,
        pub hash: String,
    }

    pub struct GitStatus {
        pub branch: String,
        pub upstream: Option<String>,
        pub ahead: u32,
        pub behind: u32,
        pub files: Vec<GitFile>,
        pub stashes: u32,
        /// A merge, rebase, cherry-pick or revert that stopped part way.
        pub op: Option<GitOp>,
    }

    /// Something git stopped in the middle of, until the owner goes on or gives up.
    pub struct GitOp {
        /// "merge", "rebase", "cherry-pick" or "revert".
        pub kind: String,
        /// What is coming in: the branch merged or rebased onto, else a short commit id.
        pub with: String,
        /// A rebase's commit in hand and how many there are, from 1.
        pub step: Option<u32>,
        pub steps: Option<u32>,
        /// Files still in conflict.
        pub conflicts: u32,
    }

    /// How a pull, merge, rebase or "continue" ended.
    pub struct GitOutcome {
        /// "done", "nothing" (already up to date) or "conflicts" (stopped; see `git.status`'s `op`).
        pub state: String,
        /// Commits the branch gained.
        pub commits: u32,
        pub conflicts: u32,
    }

    pub struct GitDiffLine {
        /// " " (same on both sides), "+" or "-".
        pub kind: String,
        pub text: String,
        pub old: Option<u32>,
        pub new: Option<u32>,
    }

    pub struct GitHunk {
        /// What git prints after the line numbers, often the function the lines are in.
        pub header: String,
        pub old_start: u32,
        pub new_start: u32,
        pub lines: Vec<GitDiffLine>,
    }

    pub struct GitDiffFile {
        pub path: String,
        pub old_path: Option<String>,
        /// "M", "A", "D" or "R".
        pub status: String,
        pub binary: bool,
        pub insertions: u32,
        pub deletions: u32,
        /// Empty when only the counts were asked for.
        pub hunks: Vec<GitHunk>,
    }

    pub struct GitDiff {
        pub files: Vec<GitDiffFile>,
        /// The diff was cut short because it is very large.
        pub truncated: bool,
    }

    pub struct GitCommitDetail {
        pub commit: GitCommit,
        /// The message after its first line.
        pub body: String,
        pub files: Vec<GitDiffFile>,
    }

    pub struct GitStash {
        pub index: u32,
        pub message: String,
        pub time: i64,
    }

    /// A folder with a git repo on this host. It has exactly one bot: its project manager.
    pub struct Project {
        pub id: String,
        pub name: String,
        pub path: String,
        pub colour: String,
        /// A lucide icon name, like "folder-git-2".
        pub icon: String,
        pub default_branch: String,
        /// Where workers' worktrees go. Empty: `.bosun/worktrees` in the repo.
        pub worktree_root: String,
        /// Shell script run in every new worktree before its agent starts.
        pub setup_script: String,
        pub run_commands: Vec<RunCommand>,
        /// Files (paths inside the repo) copied into every new worktree, like `.env`.
        pub env_files: Vec<String>,
        /// On: the manager's workers stay inside this project.
        pub fence: bool,
        pub created_at: i64,
    }

    /// `project.add`: the project and its project manager are made together.
    pub struct ProjectAdd {
        pub path: String,
        #[serde(default)]
        pub name: Option<String>,
        #[serde(default)]
        pub colour: Option<String>,
        #[serde(default)]
        pub icon: Option<String>,
        #[serde(default)]
        pub harness: Option<String>,
        #[serde(default)]
        pub model: Option<String>,
        #[serde(default)]
        pub account: Option<String>,
        #[serde(default)]
        pub approval_mode: Option<ApprovalMode>,
        /// Run `git init` when the folder is not a git repo yet.
        #[serde(default)]
        pub init_git: bool,
        /// Also give the manager its standard routines (weekly digest, issue and PR watchers).
        #[serde(default)]
        pub routines: bool,
        /// Start a first turn in which the manager says hello. Default: yes.
        #[serde(default)]
        pub hello: Option<bool>,
        /// Where the manager runs from its first turn on: "" (this computer), "sandboxed" or "vm".
        #[serde(default)]
        pub isolation: Option<String>,
    }

    pub struct ProjectAdded {
        pub project: Project,
        pub bot: Bot,
    }

    /// Fields left out stay as they are.
    pub struct ProjectUpdate {
        pub id: String,
        #[serde(default)]
        pub name: Option<String>,
        #[serde(default)]
        pub colour: Option<String>,
        #[serde(default)]
        pub icon: Option<String>,
        #[serde(default)]
        pub default_branch: Option<String>,
        #[serde(default)]
        pub worktree_root: Option<String>,
        #[serde(default)]
        pub setup_script: Option<String>,
        #[serde(default)]
        pub run_commands: Option<Vec<RunCommand>>,
        #[serde(default)]
        pub env_files: Option<Vec<String>>,
        #[serde(default)]
        pub fence: Option<bool>,
    }

    /// What `project.check` says about a folder before it is added.
    pub struct ProjectCheck {
        /// The folder's full path, or the text as given when there is no such folder.
        pub path: String,
        pub exists: bool,
        pub is_git: bool,
        /// A name for the project, from the folder.
        pub name: String,
        pub default_branch: String,
        /// This folder is a project here already.
        pub taken: bool,
    }

    /// `project`: the manager of one project, made with it. `personal`: a general assistant with
    /// no project. `automation`: runs routines, has a computer of its own. `main`: the one bot of
    /// a host that manages Bosun itself for the owner (projects, bots, groups).
    #[serde(rename_all = "kebab-case")]
    pub enum BotKind {
        Project,
        Personal,
        Automation,
        Main,
    }

    /// What the bot is doing right now. Drives the face.
    #[serde(rename_all = "snake_case")]
    pub enum BotStatus {
        Idle,
        Thinking,
        Working,
        Coding,
        Waiting,
        Error,
    }

    #[serde(rename_all = "snake_case")]
    pub enum ApprovalMode {
        Ask,
        Auto,
        Never,
    }

    /// One more MCP server a bot's agent is given. Either a command to start or a URL.
    pub struct McpServer {
        pub name: String,
        #[serde(default)]
        pub command: String,
        #[serde(default)]
        pub url: String,
        #[serde(default)]
        pub enabled: bool,
        /// Headers sent to a URL server, like `Authorization`. Bosun adds them on the way: the
        /// agent reaches the server through Bosun and never holds a secret one.
        #[serde(default)]
        pub headers: Vec<McpVar>,
        /// Environment variables a command server starts with, like an API token.
        #[serde(default)]
        pub env: Vec<McpVar>,
        /// A URL server signed in with OAuth (a connector): the key its tokens are kept under,
        /// sealed in the daemon. Bosun adds the access token on the way, as for headers.
        #[serde(default)]
        pub oauth: String,
    }

    /// A header or environment variable of an MCP server: a plain value, or a vault entry
    /// (an API key) whose key is the value.
    pub struct McpVar {
        pub name: String,
        #[serde(default)]
        pub value: String,
        /// The vault entry's id when the value is a secret kept there.
        #[serde(default)]
        pub vault: String,
    }

    /// What a bot is set up with beyond its core fields.
    pub struct BotSettings {
        /// Thinking effort for the agent: "", "low", "medium" or "high".
        #[serde(default)]
        pub effort: String,
        /// Project managers: the agent and model workers get unless a start names another.
        #[serde(default)]
        pub worker_harness: String,
        #[serde(default)]
        pub worker_model: String,
        /// Project managers: how many workers may run at once.
        #[serde(default = "default_max_workers")]
        pub max_workers: u32,
        /// Project managers: workers may push their branch and open a pull request.
        #[serde(default)]
        pub workers_open_prs: bool,
        /// Who does the work, for a bot with workers: "" or "auto" (it decides: small changes
        /// itself, larger ones to workers), "self" (always itself, no workers) or "workers"
        /// (always workers; it doesn't edit files).
        #[serde(default)]
        pub work_mode: String,
        /// Vault entries (by id) this bot may ask for. `null`: any.
        #[serde(default)]
        pub vault_allow: Option<Vec<String>>,
        /// Bots (by id) this bot may message (`bot_message`) or hand work to (`hand_off`).
        /// `null`: any bot.
        #[serde(default)]
        pub message_allow: Option<Vec<String>>,
        /// Old: MCP servers kept in the bot itself. Moved into the library on first start (and
        /// when an old client sends some); always empty after that.
        #[serde(default)]
        pub mcp_servers: Vec<McpServer>,
        /// Old: skill files (by name) the bot was not told about. Read once, by the move into the
        /// library.
        #[serde(default)]
        pub skills_off: Vec<String>,
        /// Bosun's own tool groups this bot goes without (`browser`, `computer`, `workers`,
        /// `vault`, `messaging`): their MCP tools are not offered to it. Empty: it has them all.
        #[serde(default)]
        pub builtin_off: Vec<String>,
        /// Tidy this bot's memory at night (3 to 6 AM) when it changed since the last tidy.
        #[serde(default = "yes")]
        pub nightly_tidy: bool,
        /// How its agent is walled in: "" (host: runs as the owner), "sandboxed" (an OS sandbox
        /// on this machine) or "vm" (its own small virtual machine). A project's workers follow
        /// its manager.
        #[serde(default)]
        pub isolation: String,
        /// Sandboxed: more folders it may change, besides its own and its project's.
        #[serde(default)]
        pub allow_dirs: Vec<String>,
        /// Sandboxed: the only sites it may reach (and their subdomains). Empty: the public
        /// internet, never this network or this machine's other services.
        #[serde(default)]
        pub allow_sites: Vec<String>,
        /// Isolated VM: memory in MiB (0: 2048). Memory it doesn't use goes back to the host.
        #[serde(default)]
        pub vm_memory_mb: u32,
        /// Isolated VM: virtual CPUs (0: 2).
        #[serde(default)]
        pub vm_cpus: u32,
    }

    /// Which isolation levels this host can run, each `None` when it can, or why not.
    pub struct IsolationSupport {
        pub sandboxed: Option<String>,
        pub vm: Option<String>,
        /// The VM level only lacks the microsandbox runtime: `host.vm_setup` installs it.
        #[serde(default)]
        pub vm_setup: bool,
    }

    /// One of a bot's memory files.
    /// One saved version of a bot's or group's main memory. `source`: "bot", "owner", "tidy",
    /// "clear", "restore" or "start" (how it was before history began).
    pub struct MemoryVersion {
        pub id: i64,
        pub at: i64,
        pub source: String,
        pub text: String,
    }

    /// What a memory tidy-up did.
    pub struct TidyResult {
        pub merged: u32,
        pub retired: u32,
        /// One line for the owner: what changed, or why nothing did.
        pub note: String,
    }

    /// A section of the bot list: the top level, in the owner's order.
    pub struct SideSection {
        pub id: String,
        pub name: String,
        /// Kinds whose rows land here until the owner moves them: `project`, `bot`, `automation`,
        /// `group`. Every kind has exactly one home section.
        #[serde(default)]
        pub kinds: Vec<String>,
        /// The picture on its tile in the sections rail: a name from the apps' own set
        /// (`folder`, `briefcase`, `house`…). Empty means the apps pick one from its kinds.
        #[serde(default)]
        pub icon: String,
    }

    /// A folder inside a section.
    pub struct SideFolder {
        pub id: String,
        pub name: String,
        pub section: String,
    }

    /// Where one row sits. `key` is `bot:<id>` (projects by their manager bot) or `group:<id>`.
    pub struct SidePlace {
        pub key: String,
        pub section: String,
        #[serde(default)]
        pub folder: Option<String>,
    }

    /// How the owner arranged the bot list on this host: sections, folders in them and rows in
    /// those. Rows with no place sit loose in the home section of their kind.
    pub struct SideLayout {
        /// Bumped on every save; `side.set` must name the one it changes. 0: never saved.
        pub rev: i64,
        pub sections: Vec<SideSection>,
        pub folders: Vec<SideFolder>,
        pub places: Vec<SidePlace>,
        /// The owner's own order of rows (`bot:…`, `group:…`) and folders (`folder:<id>`), for
        /// the Manual sort. Anything not in it comes after, as it was.
        #[serde(default)]
        pub order: Vec<String>,
    }

    /// Settings the daemon keeps for every app and phone.
    pub struct AppSettings {
        /// Ask before clearing a chat.
        #[serde(default = "yes")]
        pub confirm_clear_chat: bool,
        /// Paired devices (a phone, another Mac) may open and use shells on this computer. Off by
        /// default; only this computer can change it.
        #[serde(default)]
        pub device_shells: bool,
    }

    pub struct MemoryFile {
        pub name: String,
        /// The file the bot's `memory_write` rewrites and every turn reads.
        pub main: bool,
        pub size: u32,
        pub updated_at: i64,
    }

    /// What a cron expression means and when it fires next.
    pub struct CronPreview {
        pub valid: bool,
        /// The schedule in plain words, or what is wrong with the expression.
        pub words: String,
        pub next: Vec<i64>,
    }

    /// A service in the connector catalogue, or a remote server found in the MCP Registry.
    pub struct ConnectorEntry {
        /// The catalogue's id (`linear`), or the registry's name (`com.notion/mcp`).
        pub id: String,
        pub name: String,
        pub description: String,
        pub url: String,
        /// "oauth" (sign in), "token" (paste a key) or "none". "" when not known before trying.
        pub auth: String,
        /// For "token": where to get one.
        #[serde(default)]
        pub help: String,
        /// For "token" or registry headers: the header the key goes in, and what comes before it.
        #[serde(default)]
        pub header: String,
        #[serde(default)]
        pub prefix: String,
        /// The service's site.
        #[serde(default)]
        pub site: String,
        /// The library item already set up for this URL, if any.
        #[serde(default)]
        pub item_id: Option<String>,
    }

    /// What `connector.connect` did: the sign-in page to open, or the item it added at once.
    pub struct ConnectorStart {
        /// Open this in the browser; the item is added when the service sends the browser back.
        #[serde(default)]
        pub auth_url: String,
        /// Where the service sends the browser back. On another machine than the browser, paste
        /// the address the browser ends up on into `connector.finish`.
        #[serde(default)]
        pub redirect: String,
        /// Added at once: a server that needs no sign-in.
        #[serde(default)]
        pub item: Option<LibraryItem>,
    }

    /// The outcome of trying an MCP server.
    pub struct McpTest {
        pub ok: bool,
        pub server: String,
        pub tools: Vec<String>,
        pub error: String,
        /// About how many tokens its tool schemas add to every turn (characters / 4).
        #[serde(default)]
        pub tokens: u32,
    }

    /// One thing in the library: a skill, an MCP server or a local tool. Bots are given items by
    /// id; nothing is copied into a bot.
    pub struct LibraryItem {
        /// Stable: `skill_…`, `mcp_…`, `proj_…` (a project's skill) or `tool:<id>`.
        pub id: String,
        /// "skill", "mcp" or "tool".
        pub kind: String,
        pub name: String,
        /// One line on what it is for.
        pub description: String,
        /// "library", or "project" for a skill that lives in a repo's `.bosun/skills`.
        pub source: String,
        /// The project a project skill is in.
        #[serde(default)]
        pub project_id: Option<String>,
        #[serde(default)]
        pub project_name: String,
        /// Who has it: "all" (new bots too), "some" (`bot_ids`) or "none".
        pub assign: String,
        #[serde(default)]
        pub bot_ids: Vec<String>,
        /// About how many tokens it adds to every turn of a bot that has it: an MCP server's tool
        /// schemas (measured when it was last tested; 0 before), a skill's name and description.
        pub tokens: u32,
        /// "ok", "failing" or "" (not tested) for an MCP server; "installed", "needs_model",
        /// "missing" or "unsupported" for a tool; "" for a skill.
        pub health: String,
        #[serde(default)]
        pub health_note: String,
        /// When an MCP server was last tested.
        #[serde(default)]
        pub checked_at: Option<i64>,
        /// An MCP server's setup. Secrets are vault entries; their values never come back.
        #[serde(default)]
        pub mcp: Option<McpServer>,
        /// A skill's folder (or a project's old `.md` file) on the host.
        #[serde(default)]
        pub path: String,
        pub updated_at: i64,
    }

    /// A library item with what it holds: a skill's SKILL.md and the other files beside it.
    pub struct LibraryDetail {
        pub item: LibraryItem,
        #[serde(default)]
        pub text: String,
        /// Paths of the other files, relative to the skill's folder.
        #[serde(default)]
        pub files: Vec<String>,
        /// What Bosun leaves out when it gives the skill to a bot: front-matter keys (like
        /// `allowed-tools` or `hooks`; the bot still asks before using a tool) and files past
        /// the size a skill may have ("data.bin (past the 5 MB a skill may have)").
        #[serde(default)]
        pub ignored: Vec<String>,
    }

    /// What an import brought in, and what it left out and why.
    pub struct LibraryImport {
        pub added: Vec<LibraryItem>,
        pub skipped: Vec<String>,
    }

    /// A bot's side of the library: every item, and whether this bot has it.
    pub struct BotLibraryItem {
        pub item: LibraryItem,
        pub on: bool,
    }

    /// A skill a bot has, by the name its agent knows it by (`bot.skills`, the `/` picker).
    pub struct BotSkill {
        pub name: String,
        pub description: String,
    }

    pub struct BotLibrary {
        pub items: Vec<BotLibraryItem>,
        /// About how many tokens the items it has add to each turn.
        pub tokens: u32,
        /// The bot's own MCP servers that could not move into the library, and why.
        #[serde(default)]
        pub kept: Vec<KeptMcp>,
    }

    /// One of a bot's own MCP servers left out of the library (it still works for the bot).
    pub struct KeptMcp {
        pub name: String,
        /// Why the library refused it; empty when it would pass now ("Move to Library").
        pub reason: String,
    }

    pub struct Bot {
        pub id: String,
        pub kind: BotKind,
        pub name: String,
        pub colour: String,
        pub instructions: String,
        pub harness: String,
        pub model: Option<String>,
        /// A sign-in this bot is pinned to ("Use a specific sign-in"), by account id. `null`: the
        /// sign-in in use for its agent.
        pub account: Option<String>,
        /// Where its model runs when not on the agent's sign-in: a server on this computer ("ollama",
        /// "splash", "lmstudio") or an API-key source's id (see [`ModelGroup`]). `null`: the sign-in.
        #[serde(default)]
        pub source: Option<String>,
        pub project_id: Option<String>,
        pub approval_mode: ApprovalMode,
        #[serde(default)]
        pub settings: BotSettings,
        /// The bot's own continuous chat.
        pub chat_id: String,
        pub status: BotStatus,
        pub last_message: Option<String>,
        pub last_message_at: Option<i64>,
        /// Finished replies in its chat the owner has not seen (see `chat.read`).
        #[serde(default)]
        pub unread: u32,
        pub created_at: i64,
        /// A turn waits for its sign-in's usage limit to reset, then carries on by itself.
        #[serde(default)]
        pub limited: bool,
        /// When that limit resets, when the agent said.
        #[serde(default)]
        #[ts(type = "number | null")]
        pub limit_resets_at: Option<i64>,
        /// The owner's picture for this bot, by a hash of its bytes (read it with `bot.avatar`).
        /// `null`: the drawn face.
        #[serde(default)]
        pub avatar: Option<String>,
    }

    pub struct BotCreate {
        pub name: String,
        pub colour: String,
        pub kind: BotKind,
        #[serde(default)]
        pub instructions: Option<String>,
        #[serde(default)]
        pub harness: Option<String>,
        #[serde(default)]
        pub model: Option<String>,
        #[serde(default)]
        pub account: Option<String>,
        #[serde(default)]
        pub source: Option<String>,
        #[serde(default)]
        pub project_id: Option<String>,
        /// "researcher", "assistant", "watcher" or "daily-report": instructions and routines to start with.
        #[serde(default)]
        pub template: Option<String>,
        #[serde(default)]
        pub approval_mode: Option<ApprovalMode>,
        /// Start a first turn in which the bot says hello.
        #[serde(default)]
        pub hello: Option<bool>,
        /// Where it runs from its first turn on: "" (this computer), "sandboxed" or "vm".
        #[serde(default)]
        pub isolation: Option<String>,
    }

    /// Fields left out stay as they are. `model`, `account` and `source` accept an empty string to
    /// clear the value. A bot's project cannot be changed. An `account` that names an API-key or
    /// local account is taken as that `source`.
    pub struct BotUpdate {
        pub id: String,
        #[serde(default)]
        pub name: Option<String>,
        #[serde(default)]
        pub colour: Option<String>,
        #[serde(default)]
        pub instructions: Option<String>,
        #[serde(default)]
        pub harness: Option<String>,
        #[serde(default)]
        pub model: Option<String>,
        #[serde(default)]
        pub account: Option<String>,
        #[serde(default)]
        pub source: Option<String>,
        #[serde(default)]
        pub project_id: Option<String>,
        #[serde(default)]
        pub approval_mode: Option<ApprovalMode>,
        /// Replaces all of the bot's settings.
        #[serde(default)]
        pub settings: Option<BotSettings>,
    }

    #[serde(rename_all = "snake_case")]
    pub enum ChatKind {
        Bot,
        Group,
        /// Holds a routine's run reports when they do not go into the bot's chat.
        Runs,
        /// One bot asking another. Not shown as a chat of its own.
        Direct,
    }

    /// A vault entry as clients see it. The secret itself never leaves the daemon.
    pub struct VaultEntry {
        pub id: String,
        /// "api_key", "login" or "cookies".
        pub kind: String,
        pub name: String,
        /// Where the value may be used, like `https://api.example.com`.
        pub origin: String,
        pub username: Option<String>,
        /// A note that is safe to show, like "12 cookies" or "with one-time codes".
        pub detail: String,
        pub created_at: i64,
    }

    pub struct VaultAdd {
        /// "api_key" or "login".
        pub kind: String,
        pub name: String,
        pub origin: String,
        pub username: Option<String>,
        /// The API key or password.
        pub secret: String,
        /// For API keys: the header to send it in (default `Authorization`).
        pub header: Option<String>,
        /// For API keys: text before the key in the header (default `Bearer `).
        pub prefix: Option<String>,
        /// For logins: the secret for one-time codes (2FA), as base32 or an `otpauth://` link.
        pub totp_seed: Option<String>,
    }

    /// Add, change (a secret) or remove (`null` or empty) a login's one-time code secret.
    pub struct VaultSetTotp {
        pub id: String,
        pub totp_seed: Option<String>,
    }

    /// A browser on this machine whose cookies can be imported, with its profiles.
    pub struct BrowserProfiles {
        pub browser: String,
        pub profiles: Vec<String>,
    }

    /// A group chat as the app lists it.
    pub struct Group {
        /// The chat's id.
        pub id: String,
        pub name: String,
        pub bot_ids: Vec<String>,
        pub last_message: Option<String>,
        pub last_message_at: Option<i64>,
        /// Finished replies the owner has not seen (see `chat.read`).
        #[serde(default)]
        pub unread: u32,
        pub created_at: i64,
    }

    pub struct Chat {
        pub id: String,
        pub kind: ChatKind,
        pub title: String,
        pub bot_ids: Vec<String>,
        pub created_at: i64,
    }

    #[serde(rename_all = "snake_case")]
    pub enum Role {
        User,
        Bot,
        System,
    }

    #[serde(rename_all = "snake_case")]
    pub enum MessageStatus {
        Streaming,
        Done,
        Error,
    }

    pub struct Message {
        pub id: String,
        pub chat_id: String,
        pub seq: i64,
        pub role: Role,
        pub bot_id: Option<String>,
        pub blocks: Vec<Block>,
        pub status: MessageStatus,
        pub created_at: i64,
    }

    /// A tag the owner picked in the composer, sent with `chat.send`. `label` is the text after
    /// the `@` in the message.
    pub struct MentionRef {
        /// "bot" or "project".
        pub kind: String,
        pub id: String,
        pub label: String,
    }

    pub struct ToolStep {
        pub name: String,
        pub summary: String,
    }

    pub struct PrCheck {
        pub name: String,
        /// "pass", "fail" or "pending".
        pub status: String,
    }

    pub struct DiffFile {
        pub path: String,
        pub added: u32,
        pub removed: u32,
    }

    pub struct ChartSeries {
        pub name: String,
        pub values: Vec<f64>,
    }

    /// A typed piece of a chat message. The app renders one component per variant.
    #[serde(tag = "type", rename_all = "snake_case")]
    pub enum Block {
        Text { text: String },
        /// Tool steps of a turn. Hidden by default; folds to "N tools · 12s".
        Tools { steps: Vec<ToolStep>, duration_ms: i64 },
        Pr {
            title: String,
            url: String,
            branch: String,
            number: u32,
            /// "open", "merged" or "closed".
            state: String,
            checks: Vec<PrCheck>,
        },
        Worker {
            worker_id: String,
            name: String,
            harness: String,
            branch: String,
            /// "working", "waiting", "done", "failed" or "stopped".
            status: String,
            status_line: String,
        },
        Diff { files: Vec<DiffFile> },
        Table { title: Option<String>, columns: Vec<String>, rows: Vec<Vec<String>> },
        Chart {
            title: Option<String>,
            /// "line" or "bar".
            kind: String,
            labels: Vec<String>,
            series: Vec<ChartSeries>,
        },
        Image { url: String, alt: String },
        /// A question with option buttons. Never blocks the chat. `answer` is the chosen option,
        /// or "expired" or "gone" when it closed without one.
        Decision { card_id: String, question: String, options: Vec<String>, answer: Option<String> },
        /// A permission request from the agent: allow once, always allow, or deny.
        Approval {
            card_id: String,
            tool: String,
            intent: String,
            preview: String,
            /// "allow", "always", "deny", "never", "expired", or "gone" (whoever asked no longer
            /// waits: a worker's request answered in its terminal, or the worker ended) once decided.
            decision: Option<String>,
            expires_at: Option<i64>,
        },
        /// A bot or project has spent its budget: allow this once, raise the budget, or stop.
        Budget {
            card_id: String,
            /// "bot" or "project".
            scope: String,
            name: String,
            /// "today" or "this month".
            period: String,
            spent_usd: f64,
            limit_usd: f64,
            /// What "raise budget" sets the limit to.
            raise_to_usd: f64,
            /// "once", "raise", "stop" or "expired" once decided.
            decision: Option<String>,
            expires_at: Option<i64>,
        },
        /// A request to use a vault entry on one origin. The value is never shown.
        Vault { card_id: String, entry: String, origin: String, decision: Option<String> },
        /// A sign-in on `origin` asks for a code sent by text or email. The owner types it into
        /// the card and Bosun fills it in; the code is never stored or shown to the bot. `answer`
        /// is "given", "declined", "expired" or "gone" once closed.
        /// `page` is the address (no query) that asks for the code, read when the card was posted.
        Code {
            card_id: String,
            entry: String,
            origin: String,
            page: String,
            answer: Option<String>,
            expires_at: Option<i64>,
        },
        Item { item_id: String, title: String, status: ItemStatus },
        /// `direction`: "sent" (Messaged X), "received" (Message from X) or "handoff" (Handed to X).
        BotMessage { direction: String, peer_bot_id: String, peer_name: String, text: String },
        RoutineEvent { routine_id: String, name: String, trigger: String },
        Attachment { name: String, path: String },
        /// A bot or project the owner tagged in this message. The text holds `@label` where the
        /// app draws it as a chip; the bot answering gets the id and name in its turn's context.
        /// `kind` is "bot" or "project".
        Mention { kind: String, id: String, name: String, label: String },
        /// The owner asked for one of the bot's skills with `/name` (`chat.send`'s `skill`). Drawn
        /// as a chip at the start of the bubble; the text after it is the skill's input.
        SkillUse { name: String },
        Error { message: String },
        /// The sign-in a turn runs on hit its usage limit. The turn waits and carries on by itself
        /// once it resets (`resets_at`, when the agent said), or when the owner says "now" or
        /// switches sign-ins. `answer`: "now", "switched", "stop", "resumed" or "gone" once closed.
        Limit {
            card_id: String,
            harness: String,
            /// The sign-in's name; empty for the agent's own.
            signin: String,
            #[ts(type = "number | null")]
            resets_at: Option<i64>,
            answer: Option<String>,
        },
        /// The sign-in a turn runs on is signed out or expired. "Sign in again" runs the agent's
        /// own login for it; the turn then carries on. `answer`: "signin" (started), "signed_in",
        /// "failed", "stop", "expired" or "gone" once closed.
        SignIn {
            card_id: String,
            harness: String,
            /// The sign-in's account id; empty for the agent's own.
            signin_id: String,
            /// The sign-in's name; empty for the agent's own.
            name: String,
            answer: Option<String>,
            /// A bot in its own VM signs in there: the sign-in page to open, once the agent
            /// printed it (only an address on the agents' own sign-in sites).
            #[serde(default)]
            url: String,
            /// Codex in a VM: the one-time code to type on that page.
            #[serde(default)]
            user_code: String,
            /// Claude Code in a VM: the page ends with a code to paste back on the card.
            #[serde(default)]
            paste: bool,
            /// Not signed out yet: the sign-in walled agents run on ends in this many days, and
            /// "Sign in again" makes a new one ahead of time. No turn waits on the card.
            #[serde(default)]
            days_left: Option<u32>,
        },
        /// The chat was cleared here: what the bot saved (`summary`, about 300 words, its first
        /// line is `title`), the file it is in (`path`), and how many messages were archived.
        /// Shown as a divider; the archived messages are read with `chat.archive`.
        Cleared { title: String, summary: String, path: String, count: u32 },
        /// Bosun gave a bot a library item: "Added GitHub MCP to Researcher · Undo". `undone` once
        /// the owner pressed Undo (`library.undo`).
        LibraryAdded {
            item_id: String,
            /// "skill", "mcp" or "tool".
            kind: String,
            name: String,
            bot_id: String,
            bot_name: String,
            #[serde(default)]
            undone: bool,
        },
    }

    #[serde(rename_all = "snake_case")]
    pub enum ItemStatus {
        NeedsYou,
        InProgress,
        Waiting,
        Done,
    }

    pub struct ItemComment {
        pub at: i64,
        pub text: String,
    }

    pub struct Item {
        pub id: String,
        pub bot_id: String,
        pub title: String,
        pub body: String,
        pub status: ItemStatus,
        pub comments: Vec<ItemComment>,
        pub created_at: i64,
        pub updated_at: i64,
    }

    /// When a routine runs.
    #[serde(tag = "type", rename_all = "snake_case")]
    pub enum Trigger {
        /// Five-field cron in the routine's timezone.
        Cron { expr: String },
        /// Once, at a time.
        At { at: i64 },
        /// Once, when a deadline passes without the routine having run.
        Deadline { at: i64 },
        /// POST to `/hooks/<routine id>` signed with the secret.
        Webhook { secret: String },
        /// GitHub events for one repo, read by polling `gh`.
        Github { repo: String, events: Vec<String> },
        /// Run when a command's output or a file changes.
        Watch { command: Option<String>, file: Option<String>, every_secs: u32 },
    }

    pub struct Routine {
        pub id: String,
        pub bot_id: String,
        pub name: String,
        pub prompt: String,
        pub triggers: Vec<Trigger>,
        /// Keywords; an event must contain at least one (when the list is not empty).
        pub filters: Vec<String>,
        pub active: bool,
        pub timezone: String,
        /// Post results in the bot's chat (true) or only as a run report (false).
        pub in_chat: bool,
        pub remember_items: bool,
        /// Approval mode for this routine's runs. `null`: the bot's own.
        pub approval_mode: Option<ApprovalMode>,
        pub next_run_at: Option<i64>,
        pub last_run_at: Option<i64>,
        pub created_at: i64,
    }

    pub struct RoutineCreate {
        pub bot_id: String,
        pub name: String,
        pub prompt: String,
        pub triggers: Vec<Trigger>,
        #[serde(default)]
        pub filters: Vec<String>,
        #[serde(default)]
        pub timezone: Option<String>,
        #[serde(default)]
        pub in_chat: Option<bool>,
        #[serde(default)]
        pub remember_items: Option<bool>,
        #[serde(default)]
        pub active: Option<bool>,
        #[serde(default)]
        pub approval_mode: Option<ApprovalMode>,
    }

    pub struct Run {
        pub id: String,
        pub routine_id: String,
        pub bot_id: String,
        pub trigger: String,
        /// "running", "done", "error" or "skipped".
        pub status: String,
        pub summary: String,
        pub test: bool,
        pub started_at: i64,
        pub finished_at: Option<i64>,
    }

    pub struct Sandbox {
        pub id: String,
        pub bot_id: String,
        pub provider: String,
        /// "running" (its desktop is up), "stopped", "missing" or "none" (the bot never used one).
        pub status: String,
        pub created_at: i64,
        pub last_used_at: Option<i64>,
        /// Name of the sandbox the bot's commands and files are in. Team bots share one.
        /// Its screen and browser are in a sandbox of their own, never shared.
        pub computer: String,
        /// "private" or "team".
        pub mode: String,
        /// The owner holds this screen's mouse and keyboard.
        pub controlled: bool,
    }

    pub struct Worker {
        pub id: String,
        pub bot_id: String,
        pub project_id: String,
        pub name: String,
        pub branch: String,
        pub worktree: String,
        pub harness: String,
        /// What it was asked to do.
        #[serde(default)]
        pub task: String,
        /// "working", "waiting", "done", "failed" or "stopped".
        pub status: String,
        pub status_line: String,
        pub summary: String,
        pub term_id: Option<String>,
        pub pr_url: Option<String>,
        pub created_at: i64,
        pub finished_at: Option<i64>,
    }

    /// A card that waits for the owner, with the block the chat shows for it.
    pub struct PendingCard {
        pub card_id: String,
        /// "decision", "approval", "vault", "trust" or "budget".
        pub kind: String,
        pub chat_id: String,
        pub bot_id: String,
        pub message_id: String,
        pub created_at: i64,
        pub expires_at: Option<i64>,
        pub block: Option<Block>,
    }

    /// A file a client sent to the host, ready to attach to a message.
    pub struct Uploaded {
        pub name: String,
        pub path: String,
    }

    /// How other devices can reach this host, and where it listens for them.
    pub struct NetworkStatus {
        /// The address it listens on besides loopback; "all" when started with `BOSUN_BIND=0.0.0.0`.
        pub listening: Option<String>,
        /// Why the kept choice could not be opened, if it could not.
        pub error: String,
        /// "running", "stopped" or "missing".
        pub tailscale: String,
        pub options: Vec<NetworkOption>,
    }

    /// One way to reach this host.
    pub struct NetworkOption {
        /// "tailscale" or "lan".
        pub kind: String,
        pub label: String,
        /// What goes in the pairing link: a Tailscale name, or the IP.
        pub address: String,
        /// What the host listens on.
        pub ip: String,
        /// The phone app can connect this way (it only allows plain connections inside Tailscale).
        pub phone: bool,
    }

    /// Machines the owner could add as a server: SSH config aliases and Tailscale peers, one row
    /// per machine (an alias that reaches a Tailscale peer is merged with it and is the target).
    pub struct ServerTargets {
        pub machines: Vec<ServerMachine>,
    }

    /// One machine to pick in Add a server.
    pub struct ServerMachine {
        /// What to SSH to: the alias, else the peer's MagicDNS name (or its address).
        pub target: String,
        /// The `Host` alias from `~/.ssh/config`; "" for a Tailscale peer no alias reaches.
        pub alias: String,
        /// Where `ssh` really goes (`ssh -G`): its host name and port.
        pub hostname: String,
        pub port: u16,
        /// Who `ssh` logs in as there (`ssh -G`): the alias's `User`, else this computer's user.
        pub user: String,
        /// "macOS" or "linux" from Tailscale; "" when not known yet.
        pub os: String,
        /// Its MagicDNS name on the tailnet; "" when it is not a Tailscale peer.
        pub tailscale: String,
        /// Its name as Tailscale shows it.
        pub ts_name: String,
        pub ts_ips: Vec<String>,
        /// Online on the tailnet; `None` for a machine only in the SSH config.
        pub online: Option<bool>,
        /// When Tailscale last saw it (ms), for an offline peer.
        pub last_seen: Option<i64>,
    }

    /// Other ways in, after a machine refused this computer's key.
    pub struct ServerAlternatives {
        /// Who `ssh` tried to log in as.
        pub user: String,
        /// Where it really went (`ssh -G`).
        pub hostname: String,
        /// SSH config aliases that reach the same machine (another user or key).
        pub aliases: Vec<ServerMachine>,
        /// The command that adds this computer's key there.
        pub copy_id: String,
    }

    /// What Bosun found on a machine over SSH, and what installing there would do.
    pub struct ServerCheck {
        pub target: String,
        /// "Darwin" or "Linux" (from `uname -s`).
        pub os: String,
        pub os_version: String,
        /// "arm64" or "amd64".
        pub arch: String,
        pub user: String,
        pub hostname: String,
        /// "ok" (usable without sudo), "denied" (there but not usable by this user) or "missing".
        pub docker: String,
        pub disk_free_mb: u64,
        /// Its Tailscale name, when Tailscale runs there.
        pub tailscale: Option<String>,
        /// What the pairing link will name: its Tailscale name, else its address on the network.
        pub address: String,
        /// The one address the daemon listens on for other devices; "all" when the owner chose
        /// every interface.
        pub listen_ip: String,
        pub port: u16,
        /// "" (nothing), "ours" (a server Bosun installed) or "other" (a bosund Bosun did not install).
        pub running: String,
        /// The version of a server Bosun installed there earlier.
        pub installed_version: Option<String>,
        /// How that server runs: "launchd", "systemd", "docker", "nohup"; "" when none.
        pub installed_method: String,
        /// Agent CLIs there, found with its login shell's `PATH`.
        pub agents: Vec<ServerAgent>,
        /// Linux: "on" (lingering already), "allowed" (this user may turn it on), "sudo" (needs the
        /// owner to run a command) or "" (no logind).
        pub linger: String,
        /// Ways to run it there, the recommended first; unavailable ones say why.
        pub methods: Vec<ServerMethod>,
        /// Where it can listen for other devices.
        pub networks: Vec<ServerNetwork>,
        /// The method and network these steps are for: the asked ones, else the recommended.
        pub method: String,
        pub network: String,
        /// Problems with the machine itself, whatever the method (shown before any choice).
        pub problems: Vec<String>,
        /// What installing will do, in order, in words.
        pub steps: Vec<String>,
        /// Where its files go.
        pub files: Vec<String>,
        /// Why it cannot be installed this way now, each with what to do.
        pub blockers: Vec<String>,
        pub warnings: Vec<String>,
    }

    /// An agent CLI found on a server.
    pub struct ServerAgent {
        /// "claude", "codex", "pi" or "antigravity".
        pub harness: String,
        pub name: String,
        pub path: String,
        pub version: String,
        /// `None` when Bosun cannot tell (Pi).
        pub signed_in: Option<bool>,
    }

    /// One way to run Bosun on a server.
    pub struct ServerMethod {
        /// "launchd", "systemd", "docker", "nohup" or "pair".
        pub id: String,
        pub label: String,
        /// The trade-off in a sentence or two.
        pub detail: String,
        pub available: bool,
        /// Why not, with what to do, when it is not available.
        pub reason: String,
        pub recommended: bool,
        pub options: Vec<ServerOption>,
    }

    /// A choice inside a method ("Keep running when nobody is logged in").
    pub struct ServerOption {
        pub id: String,
        pub label: String,
        pub detail: String,
        /// "on" (already so), "allowed" (Bosun can turn it on) or "sudo" (the owner runs `command`).
        pub state: String,
        pub command: String,
    }

    /// Where a server listens for other devices.
    pub struct ServerNetwork {
        /// "tailscale", "lan" or "all".
        pub id: String,
        pub label: String,
        pub detail: String,
        /// What the pairing link names.
        pub address: String,
        pub available: bool,
        pub reason: String,
        pub recommended: bool,
    }

    /// An install or a removal running on the owner's Mac.
    pub struct ServerJob {
        pub id: String,
        pub target: String,
        /// "running", "done" or "failed".
        pub state: String,
        pub steps: Vec<ServerStep>,
        /// The last lines of output (pairing links are never in it).
        pub log: Vec<String>,
        pub error: String,
        /// The server, once it is installed.
        pub server: Option<Server>,
        /// A pairing link waits for `server.take_link`.
        pub link_ready: bool,
        pub started_at: i64,
        pub finished_at: Option<i64>,
    }

    pub struct ServerStep {
        pub key: String,
        pub label: String,
        /// "waiting", "running", "done", "skipped" or "failed".
        pub state: String,
    }

    /// A server Bosun installed over SSH, so it can be stopped and removed again.
    pub struct Server {
        pub id: String,
        /// The SSH target it was installed through.
        pub target: String,
        /// "launchd", "docker", "systemd" or "nohup".
        pub method: String,
        /// What the pairing link named.
        pub address: String,
        pub port: u16,
        /// The id of the host there (`host.info`), to match it with the app's hosts.
        pub host_id: String,
        pub name: String,
        pub added_at: i64,
        /// The Docker image it runs (`docker` only), removed with it.
        #[serde(default)]
        pub image: String,
    }

    /// Another server this host's main bot looks after, through a device token of this host's own.
    pub struct Peer {
        /// The host id there (`host.info`).
        pub id: String,
        pub name: String,
        /// Its RPC address, `ws://…/rpc`.
        pub url: String,
        pub added_at: i64,
    }

    /// A client paired with this host: another machine's app, a phone, a CLI.
    pub struct Device {
        pub id: String,
        pub name: String,
        pub created_at: i64,
        /// When it last connected or disconnected.
        pub last_seen: i64,
        /// Connected right now.
        pub online: bool,
        /// The device whose pairing link added it; none when this machine's own app made the link.
        pub added_by: Option<String>,
        /// May do everything this machine's own app can. Without it a device chats, answers cards
        /// and reads: it can't run commands or shells, change projects, agents, tools, rules or
        /// the vault, or pair other devices. On when paired; only this machine can turn it off.
        pub full_control: bool,
    }

    pub struct Account {
        pub id: String,
        pub name: String,
        pub harness: String,
        /// Config dir for the CLI (`CLAUDE_CONFIG_DIR` / `CODEX_HOME`). Empty = the user's default.
        pub config_dir: String,
        /// Lower runs first when falling back after a usage-limit error.
        pub fallback_order: i64,
        /// "login" (the CLI's own sign-in, usually a subscription) or "api" (an API key).
        #[serde(default)]
        pub kind: String,
        /// For API accounts: "anthropic", "openai", "openrouter" or "compatible"; for a model
        /// server on this machine "ollama", "splash" or "lmstudio" (see [`LocalServer`]).
        #[serde(default)]
        pub provider: String,
        /// For API accounts: the API's address without the `/v1` part. Empty = the provider's own.
        #[serde(default)]
        pub base_url: String,
        /// For API accounts: id of the vault entry that holds the key. A local server may have none.
        #[serde(default)]
        pub vault_key: String,
        /// For API accounts: the model a bot gets when it names none.
        #[serde(default)]
        pub model: String,
        /// For accounts Bosun signed in: who is signed in, as the CLI reports it.
        #[serde(default)]
        pub email: String,
        /// For accounts Bosun signed in: the plan, like "max" or "pro". Empty when not known.
        #[serde(default)]
        pub plan: String,
    }

    /// A program on this machine that serves models over the Anthropic and OpenAI APIs (Ollama,
    /// Splash, LM Studio). An account on it runs a bot's agent on a local model.
    pub struct LocalServer {
        /// "ollama", "splash" or "lmstudio": also the account's provider.
        pub kind: String,
        pub name: String,
        /// The app or its command line is on this machine.
        pub installed: bool,
        /// It answered just now.
        pub running: bool,
        /// Where it listens, without `/v1`.
        pub base_url: String,
        /// What it serves (Splash: the one model it was started with).
        pub models: Vec<ServedModel>,
        /// What to know about it, like "Ollama keeps a short context unless you raise it".
        pub note: String,
    }

    /// A model an agent can run on an account (or a local server serves).
    pub struct ServedModel {
        pub id: String,
        /// The context window in tokens, when the server says.
        #[ts(type = "number | null")]
        pub context: Option<i64>,
        /// It takes pictures, when the server says.
        #[serde(default)]
        pub images: bool,
        /// What a menu calls it, when the agent gives a name of its own ("Opus").
        #[serde(default)]
        pub name: String,
        /// A line about it ("Opus 5.5 · Best for everyday, complex tasks").
        #[serde(default)]
        pub note: String,
        /// The thinking levels the agent takes for it, as the agent spells them. Empty: it does
        /// not think (or the agent cannot set it). When the model's own list is not known, the
        /// agent's levels.
        #[serde(default)]
        pub efforts: Vec<String>,
        /// The level it thinks at when none is set, when the agent says.
        #[serde(default)]
        pub default_effort: String,
        /// What the agent runs on this account when it is not told: one per list.
        #[serde(default)]
        pub default: bool,
    }

    /// A free tool that runs on this machine, which Bosun installs and gives to bots as a skill.
    pub struct LocalTool {
        /// "images".
        pub id: String,
        pub name: String,
        /// What it does, in one line.
        pub summary: String,
        /// The model it runs, like "FLUX.2 Klein 4B".
        pub model: String,
        /// How much it downloads, in bytes, when nothing is there yet.
        pub download_bytes: i64,
        /// Why this machine cannot run it. Empty when it can.
        pub unsupported: String,
        /// Something to know first, like too little memory. Empty when nothing.
        pub warning: String,
        /// "missing", "installed" (the program, not yet its model) or "ready".
        pub state: String,
        /// The installed program's version. Empty when missing.
        pub version: String,
        /// An install running or failed.
        pub job: Option<LocalToolJob>,
        /// Bots that have its skill.
        pub bots: Vec<String>,
        /// Bosun installed it: removing it uninstalls what Bosun put there.
        pub managed: bool,
        /// Models it can run. The one picked (`selected`) is what bots use.
        #[serde(default)]
        pub models: Vec<LocalModel>,
    }

    /// A model a local tool can run.
    pub struct LocalModel {
        /// Like "flux2-klein-4b".
        pub id: String,
        pub name: String,
        /// What it is good at, in one line.
        pub summary: String,
        /// Its licence, like "Apache 2.0".
        pub licence: String,
        /// How much it downloads, in bytes.
        pub download_bytes: i64,
        /// All its files are on this machine.
        pub ready: bool,
        /// Bots use this one.
        pub selected: bool,
        /// Bosun downloaded it, so Bosun may delete it.
        pub managed: bool,
        /// Something to know first, like too little memory for it. Empty when nothing.
        pub warning: String,
    }

    pub struct LocalToolJob {
        /// "running" or "failed".
        pub state: String,
        /// What it is doing, like "Downloading FLUX.2 Klein 4B".
        pub step: String,
        /// The model it is getting.
        #[serde(default)]
        pub model: String,
        pub done_bytes: i64,
        pub total_bytes: i64,
        pub error: String,
    }

    /// One coding agent on this machine: whether it is there, its version, its sign-ins.
    pub struct AgentStatus {
        /// "claude", "codex", "pi", "antigravity" (or "fake" in tests).
        pub harness: String,
        /// "Claude Code", "Codex", "Pi".
        pub name: String,
        /// "missing" (not installed), "old" (too old for Bosun), "signin" (needs a sign-in) or "ready".
        pub state: String,
        /// The installed version, like "2.1.3". Empty when missing.
        pub version: String,
        /// The newest version, when it could be found out. Empty when not known.
        pub latest: String,
        /// A newer version than the installed one is out.
        pub update: bool,
        /// The oldest version Bosun works with.
        pub min_version: String,
        /// Bosun can install and update it with one click.
        pub can_install: bool,
        /// Bosun can run its sign-in and add more sign-ins.
        pub can_sign_in: bool,
        /// Its sign-ins: the agent's own ("System default", id "") first, then the ones Bosun
        /// added. Exactly one is `in_use`.
        pub signins: Vec<AgentSignIn>,
        /// An install, update or sign-in running or just failed.
        pub job: Option<AgentJob>,
        /// What to do next, in plain words, when there is something. Empty when ready.
        pub hint: String,
    }

    pub struct AgentSignIn {
        /// The account id; empty for the agent's own sign-in.
        pub id: String,
        /// "System default" or the account's name.
        pub name: String,
        /// Who is signed in; empty when not signed in (or not known).
        pub email: String,
        pub plan: String,
        /// Bots on this agent use it (unless pinned to another).
        pub in_use: bool,
        /// Bots pinned to it, by name.
        pub pinned: Vec<String>,
        /// What the agent last said about its usage limit.
        pub limit: Option<AccountLimit>,
    }

    pub struct AgentJob {
        /// "install", "update" or "signin".
        pub action: String,
        /// "running", "done" or "failed".
        pub state: String,
        /// The last lines it printed.
        pub log: String,
        pub error: String,
        pub started_at: i64,
    }

    /// The models an agent can run from one place: its sign-in, a server on this computer, OpenRouter
    /// or an API key. Picking a model from a group picks its `source` too.
    pub struct ModelGroup {
        /// "" (the agent's sign-in), a local server's kind ("ollama", "splash", "lmstudio"), or
        /// an API-key source's id.
        pub source: String,
        /// "signin", "local", "openrouter" or "key".
        pub kind: String,
        /// "Claude subscription", "On this computer · Ollama", "OpenRouter", "Anthropic API key".
        pub label: String,
        pub models: Vec<ServedModel>,
    }

    /// A place models run from other than an agent's sign-in, for Settings: a server on this computer
    /// (found by itself), OpenRouter or an API key.
    pub struct ModelSource {
        /// As [`ModelGroup::source`].
        pub id: String,
        /// "local", "openrouter" or "key".
        pub kind: String,
        /// "Ollama", "OpenRouter", "Anthropic API key".
        pub name: String,
        /// "anthropic", "openai", "openrouter", "compatible", "ollama", "splash" or "lmstudio".
        pub provider: String,
        /// One line: "Running · 3 models", "Not running", "key: Work key".
        pub detail: String,
        /// A local server answers; an API source has its key.
        pub ready: bool,
        /// Bots that run on it, by name.
        pub bots: Vec<String>,
    }

    /// The sign-in an agent uses when a bot has no account: the owner's own, outside Bosun.
    pub struct DefaultAccount {
        pub harness: String,
        /// Who is signed in, as the CLI says. Empty = not signed in (or the CLI does not say).
        pub email: String,
        /// Like "max" or "pro". Empty when not known.
        pub plan: String,
    }

    /// iOS simulators and Android emulators on the host, and whether each can be used.
    pub struct SimStatus {
        pub ios: SimPlatform,
        pub android: SimPlatform,
    }

    pub struct SimPlatform {
        /// "ios" or "android".
        pub platform: String,
        /// "ready", "setup" (one click away: Bosun can install what is missing),
        /// "unavailable" (needs something Bosun cannot install, said in `reason`) or "absent"
        /// (this system can never have it, like iOS simulators off a Mac: not shown).
        pub state: String,
        /// What is missing or wrong. Empty when ready.
        pub reason: String,
        /// What setting up installs, in one line, for the button's hint.
        pub setup: String,
        /// About how much setting up downloads, in bytes. 0 when not known.
        pub setup_bytes: i64,
        pub devices: Vec<SimDevice>,
        /// A setup running or failed.
        pub job: Option<LocalToolJob>,
    }

    pub struct SimDevice {
        /// "ios:<udid>" or "android:<avd name>".
        pub id: String,
        pub platform: String,
        pub name: String,
        /// Like "iOS 26.2" or "Android 35".
        pub os: String,
        /// "booted" or "shutdown".
        pub state: String,
    }

    /// A live view of a booted device: an MJPEG stream when there is one, else the app asks for
    /// screenshots.
    pub struct SimView {
        pub id: String,
        /// MJPEG stream on the host (127.0.0.1). Empty: poll `sim.screenshot`.
        pub stream_url: String,
        /// Taps, swipes, typing and buttons work.
        pub input: bool,
    }

    /// A sign-in Bosun runs to add a subscription account: the CLI's own login in a folder
    /// Bosun keeps for the account.
    pub struct SignIn {
        pub id: String,
        pub harness: String,
        /// "waiting", "done", "failed" or "cancelled".
        pub state: String,
        /// The sign-in page. Empty until the CLI gives it.
        pub url: String,
        /// The account it added, once done.
        pub account: Option<Account>,
        pub error: String,
        pub started_at: i64,
    }

    /// Tokens and cost of one turn, or of one model within it.
    pub struct Usage {
        /// Input tokens that were not read from or written to a cache.
        pub input_tokens: i64,
        pub output_tokens: i64,
        pub cost_usd: Option<f64>,
        #[serde(default)]
        pub cache_read_tokens: i64,
        #[serde(default)]
        pub cache_write_tokens: i64,
        #[serde(default)]
        pub model: Option<String>,
    }

    /// One model call or turn, as stored. `source` says where the cost comes from: "reported"
    /// (the provider or CLI gave it), "estimated" (tokens times the price table), "included"
    /// (covered by a subscription; the cost is what the API would have charged),
    /// "reported_by_bot" (the bot told us through `usage_record`) or "unknown" (no price known).
    pub struct UsageRow {
        pub id: String,
        pub at: i64,
        pub bot_id: String,
        pub project_id: String,
        pub chat_id: String,
        pub message_id: String,
        pub worker_id: String,
        pub run_id: String,
        pub harness: String,
        pub provider: String,
        pub account: String,
        pub model: String,
        pub input_tokens: i64,
        pub output_tokens: i64,
        pub cache_read_tokens: i64,
        pub cache_write_tokens: i64,
        pub cost_usd: Option<f64>,
        pub source: String,
        pub request_id: String,
        /// For `usage_record`: what was used, how much, in what unit.
        pub what: String,
        pub quantity: Option<f64>,
        pub unit: String,
    }

    /// Usage added up under one key (a day, a bot, a project, a model or a provider).
    pub struct UsageBucket {
        pub key: String,
        pub name: String,
        pub calls: i64,
        pub input_tokens: i64,
        pub output_tokens: i64,
        pub cache_tokens: i64,
        /// Money that was or will be charged: reported, estimated and bot-reported costs.
        pub cost_usd: f64,
        /// What subscription-covered calls would have cost on the API. Not charged.
        pub included_usd: f64,
        /// Calls whose cost is not known.
        pub unknown_calls: i64,
    }

    pub struct UsageSummary {
        pub from: i64,
        pub to: i64,
        pub total: UsageBucket,
        /// One bucket per day in the host's timezone, oldest first, days without usage included.
        pub days: Vec<UsageBucket>,
        pub bots: Vec<UsageBucket>,
        pub projects: Vec<UsageBucket>,
        pub models: Vec<UsageBucket>,
        pub providers: Vec<UsageBucket>,
        /// By account name; the key is empty for the agents' own default sign-in.
        #[serde(default)]
        pub accounts: Vec<UsageBucket>,
    }

    /// Usage of one message, worker or routine run.
    pub struct UsageTotal {
        pub id: String,
        pub input_tokens: i64,
        pub output_tokens: i64,
        pub cache_tokens: i64,
        pub cost_usd: Option<f64>,
        /// One source, or "mixed".
        pub source: String,
        /// For a message: the prompt size of the turn's last model call (how full the model's
        /// context was), when the agent reports it. Not a sum: a turn's tokens add up every call.
        #[serde(default)]
        pub context_tokens: Option<i64>,
    }

    pub struct Budget {
        /// "bot" or "project".
        pub scope: String,
        pub scope_id: String,
        pub daily_usd: Option<f64>,
        pub monthly_usd: Option<f64>,
    }

    pub struct BudgetState {
        pub budget: Budget,
        pub today_usd: f64,
        pub month_usd: f64,
        pub today_included_usd: f64,
        pub month_included_usd: f64,
        /// "ok", "warn" (80% of a limit is spent) or "over".
        pub state: String,
        /// The limit that set the state: "daily", "monthly" or "".
        pub period: String,
    }

    pub struct BotUsage {
        pub bot: BudgetState,
        pub project: Option<BudgetState>,
    }

    /// What an OpenRouter key has used and may still use.
    pub struct KeyBalance {
        pub account_id: String,
        pub label: String,
        pub usage_usd: f64,
        pub limit_usd: Option<f64>,
        pub remaining_usd: Option<f64>,
        pub is_free_tier: bool,
        pub checked_at: i64,
        /// Why the balance could not be read, if it could not.
        pub error: String,
    }

    /// The usage-limit state a CLI last reported for an account. Nothing is scraped.
    pub struct AccountLimit {
        pub harness: String,
        /// Account name; empty = the CLI's default sign-in.
        pub account: String,
        pub limited: bool,
        pub used_percent: Option<f64>,
        pub resets_at: Option<i64>,
        pub note: String,
        pub seen_at: i64,
    }

    pub struct PriceInfo {
        /// Date of the price table in use.
        pub date: String,
        pub models: u32,
        pub refreshed_at: Option<i64>,
    }

    /// Live events of a chat turn, sent to clients subscribed to the chat.
    #[serde(tag = "type", rename_all = "snake_case")]
    pub enum ChatEvent {
        TurnStarted { message: Message },
        Text { message_id: String, text: String },
        ToolStep { message_id: String, step: ToolStep },
        Block { message_id: String, index: u32, block: Block },
        Done { message: Message, usage: Option<Usage> },
        Error { message_id: String, error: String },
    }

    /// `changed` notification: something under `topic` changed; re-read it.
    pub struct Changed {
        pub topic: String,
    }

    /// `chat.event` notification.
    pub struct ChatEventNote {
        pub chat_id: String,
        pub event: ChatEvent,
    }
}

/// A JSON-RPC 2.0 request or notification.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RpcRequest {
    pub jsonrpc: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<Value>,
    pub method: String,
    #[serde(default)]
    pub params: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RpcError {
    pub code: i32,
    pub message: String,
}

/// A JSON-RPC 2.0 response.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RpcResponse {
    pub jsonrpc: String,
    pub id: Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<RpcError>,
}

/// A pairing link: everything another machine needs to reach this daemon.
/// `bosun://pair/<host:port>#<token>`. Whoever has the link can use the host, so treat it like a password.
pub fn pair_link(authority: &str, code: &str) -> String {
    format!("bosun://pair/{authority}?code={code}")
}

fn pair_link_parts(link: &str, mark: &str) -> Option<(String, String)> {
    let (authority, secret) = link.trim().strip_prefix("bosun://pair/")?.split_once(mark)?;
    let ok_host = !authority.is_empty()
        && authority.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':' | '[' | ']'));
    let ok_secret = secret.len() >= 16 && secret.chars().all(|c| c.is_ascii_alphanumeric());
    (ok_host && ok_secret).then(|| (format!("ws://{authority}/rpc"), secret.to_string()))
}

/// The RPC address and one-time code in a pairing link, or `None` if it is not one.
pub fn parse_pair_link(link: &str) -> Option<(String, String)> {
    pair_link_parts(link, "?code=")
}

/// A link from before every device had its own token (`bosun://pair/<host>#<token>`). These are
/// refused: the host's one token was in them.
pub fn is_old_pair_link(link: &str) -> bool {
    pair_link_parts(link, "#").is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_are_tagged_by_type() {
        let b = Block::Decision {
            card_id: "c1".into(),
            question: "Ship?".into(),
            options: vec!["Yes".into(), "No".into()],
            answer: None,
        };
        let v = serde_json::to_value(&b).unwrap();
        assert_eq!(v["type"], "decision");
        assert_eq!(serde_json::from_value::<Block>(v).unwrap(), b);
    }

    #[test]
    fn bot_kind_uses_kebab_case() {
        assert_eq!(serde_json::to_string(&BotKind::Personal).unwrap(), "\"personal\"");
    }

    #[test]
    fn pairing_links_round_trip_and_reject_junk() {
        let link = pair_link("mini.tail1234.ts.net:7717", "0123456789abcdef0123456789abcdef");
        assert_eq!(link, "bosun://pair/mini.tail1234.ts.net:7717?code=0123456789abcdef0123456789abcdef");
        assert!(!is_old_pair_link(&link));
        let old = "bosun://pair/mini.tail1234.ts.net:7717#0123456789abcdef0123456789abcdef";
        assert!(is_old_pair_link(old));
        assert_eq!(parse_pair_link(old), None);
        assert_eq!(
            parse_pair_link(&format!("  {link}\n")),
            Some(("ws://mini.tail1234.ts.net:7717/rpc".into(), "0123456789abcdef0123456789abcdef".into()))
        );
        for bad in [
            "",
            "https://example.com",
            "bosun://pair/host:1",
            "bosun://pair/?code=0123456789abcdef",
            "bosun://pair/a b:1?code=0123456789abcdef",
            "bosun://pair/host/x:1?code=0123456789abcdef",
            "bosun://pair/host:1?code=short",
        ] {
            assert_eq!(parse_pair_link(bad), None, "{bad}");
        }
    }
}
