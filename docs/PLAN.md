---
name: bosun-plan
description: The Bosun v1 build plan (stack, scope, milestones, checks) handed to Fable as an overnight goal on 2026-12-11
metadata:
  type: project
---

# Bosun: v1 build plan

Written 2026-12-11 by Bots App for an overnight autonomous run. Working name: **Bosun**.

## 0. How to run this plan

- You are building a new app from scratch in a new repo: `~/PROJECTS/Bosun` (does not exist yet; create it, `git init`, branch `main`). Do not touch any other folder in `~/PROJECTS`. Orca (`~/PROJECTS/Orca`) and Rakazo (`~/PROJECTS/Rakazo`) are **read-only references**: read their code for ideas, never copy their code wholesale, never modify them, never `git pull` them. Rakazo's local clone is old; read upstream with `git -C ~/PROJECTS/Rakazo show origin/main:<path>`.
- Work milestone by milestone, in order. Each milestone ends with its **checks passing** and one or more local commits. A finished earlier milestone is worth more than a half-built later one.
- Nobody is awake to answer questions. When a choice is not settled here, pick the simplest option that keeps the door open, write it in `docs/DECISIONS.md` (date, choice, why, how to change), and continue.
- Don't push to any remote, don't create GitHub repos, don't publish packages, don't sign into new services. Local commits only.
- Never print, log or commit secrets. Tests use fake credentials.
- Spend real agent quota carefully: use the fake harness (M2) for tests; run real Claude Code / Codex only in the one smoke test per milestone that needs it.
- Keep `docs/STATUS.md` current: one line per milestone (done / partial / blocked / not started), plus what is left and how to run the app. Update it before every commit. This is what the owner reads in the morning.

### Stop rules (so the run always ends)
- **Three tries, then move on.** If a milestone's check still fails after 3 genuine fix attempts, stop working on it: mark it **partial** in `docs/STATUS.md` with the failing command, the error and what you tried, commit, and go to the next milestone.
- **External blockers are not retried.** A CLI not signed in, no network, Docker not running, a macOS permission prompt nobody can answer, a crate that won't build on this Mac after its documented fallback: mark that check **blocked: <reason>** and continue. Never wait for a person.
- **Dependencies.** M1 needs M0, M2 needs M1, M3 needs M2. M4 to M9 each need M3 but not each other (M8's cookie loading uses M7's vault; skip that one part if M7 is not done). If a milestone's prerequisite is not done, mark it **blocked: needs Mx** without starting it.
- **Never redo finished work.** A milestone marked done stays done; don't refactor it unless a later milestone's check needs it.
- **Measurements are not gates.** Startup time and frame numbers are measured and written down, never retried until they pass.
- **One pass.** Go through M0 to M9 once. When the last milestone has a status, finish with the end condition in section 6 and stop. Do not start a second pass, polish, or add features beyond this plan.

### Toolchain (checked on this Mac, 2026-12-11)
macOS 26.6 arm64 · Node 26 · pnpm 12 · Bun 1.3 · Docker 29 via OrbStack · gh 2.97 · Claude Code 2.1 · Codex CLI 0.153.
**Rust is not installed.** Install it user-level first: `curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y` then `source ~/.cargo/env`. No sudo anywhere.

## 1. What Bosun is

A bots-first app: you talk to persistent AI bots in a calm chat app; bots do real work with coding agents, browsers and schedules, on your Macs and servers. It merges **Rakazo**'s design, feel and bots-as-teammates model with **Orca**'s coding-agent strengths (Claude Code / Codex in terminals, git worktree workers, project-bound bots, automations). It must feel fast: Orca feels slow because terminals are parsed twice, too much runs in the Electron main process, and the UI re-renders too much. Avoid all three.

### Three kinds of bot (owner's words, 2026-12-11)
1. **Project bots**: scoped to one project (repo). Their memory, chats, skills and tools are for that project only. They keep the project's docs, issues and status up to date and hand code work to workers in git worktrees.
2. **Bot groups**: several bots in one group that talk to each other and share memory to do a task together (@mentions, hand-offs, a shared group memory).
3. **Automation bots**: run on schedules and events (cron, one-off times, webhooks, GitHub events). Each has **its own micro VM computer** (like Rakazo's computers), a **vault** for passwords and logins, and can **import your current browser cookies** so it is signed in to your sites.

All bots share one model: identity, avatar, instructions, markdown memory, chats, items (needs you / in progress / waiting / done), tools via MCP, and a chosen harness + model + account (superseded by the cleanup's agents: a bot picks agent → model → thinking, and sign-ins belong to the machine; see CLEANUP-PLAN §4).

## 2. Stack (decided)

| Layer | Choice |
|---|---|
| Core | **Rust daemon `bosund`** owns everything: bots, chats, memory, items, PTYs and terminal state, git worktrees, agents, automations, vault, VMs. Tokio. One SQLite database (`rusqlite` or `sqlx`, migrations in repo). Files on disk for memory (markdown). |
| Protocol | **JSON-RPC 2.0 over WebSocket** for control; **binary WebSocket frames** per terminal (snapshot on attach, then raw bytes with sequence numbers). Push model: after a change, the daemon sends a small content-free `changed {topic}` signal and clients re-read (Rakazo pattern), plus streaming events for live chat turns. Auth: bearer token from a pairing step; local connections via a token file. |
| Terminals | `portable-pty` (vendor if needed). Terminal state in the daemon via `libghostty-vt` (Rust bindings `libghostty-rs`), behind a `TerminalState` trait with `alacritty_terminal` as fallback if libghostty won't build. Clients render with **ghostty-web** (WASM, xterm-compatible API); fall back to xterm.js if needed. Draw only visible terminals. |
| Bot tools | The daemon runs an **MCP server** (`rmcp`) that each bot's harness connects to: memory, items, cards (ask / approve / rich blocks), workers, routines, vault requests, messaging other bots, browser. This is how bots act on Bosun. |
| Desktop | **Electron** + **Vue 3 + Vite + TypeScript + Tailwind + shadcn-vue**. No React. The main process stays thin (window, tray, deep links, daemon launch); everything else talks to the daemon. |
| Shared TS | `packages/client` (typed RPC client generated from or checked against the Rust types; use `ts-rs` or `schemars` → JSON Schema → TS), `packages/ui` (tokens, BotFace, chat blocks). |
| VMs | `Sandbox` trait in the daemon. Provider 1: **Docker** (works today: OrbStack on Mac, Docker on Unraid/Linux). Provider 2: **Apple `container`** (lightweight VM per container on macOS 26; install with `brew install container` if missing; optional). Firecracker later for Linux. |
| Later | Phone app with **Capacitor** wrapping the same Vue app; Bun sidecar for TypeScript-only SDKs (Slack Bolt, Linear SDK); Iroh peer-to-peer remote; Windows/Linux desktop builds. Not in this run. |

Repo layout:
```
Bosun/
  Cargo.toml (workspace)  crates/bosund  crates/bosun-proto  crates/bosun-cli
  package.json pnpm-workspace.yaml  apps/desktop  packages/client  packages/ui
  docs/ (PLAN.md = this file, DESIGN.md, DECISIONS.md, STATUS.md, PROTOCOL.md)
  AGENTS.md  justfile or package.json scripts: check, test, dev, e2e
```

## 3. Design (decided)

- **Direction: concept K.** Dark, near-monochrome, **chat-first**. Reference image: `~/Pictures/Imager/bosun/bosun-r3-K-chat-long-report.png` (also see `bosun-r3-I-chat-items-panel.png` for the items panel). Text in those images is impressionistic; use layout and hierarchy only.
- **Layout:** three columns. Left: bot list grouped by host (tags like M5, M1, Unraid, with an online dot); the bot list is the chat list. Centre: the chat, which takes most of the width. Right: a narrow collapsible panel for the selected bot (project and bot settings, items grouped Needs you / In progress / Waiting, routines). Terminals are **not** on screen by default: a small "3 workers running" chip opens a terminal drawer.
- **Rich responses** in chat, as typed blocks rendered by Vue components: PR card (title, branch, checks, merge button), worker card (name, harness, branch, status line), diff summary (files, +/-), table, chart, image, decision card with option buttons, item chip, approval card. Plain short text between them.
- **Calm rules (from Rakazo):** tool steps hidden by default (an opt-in disclosure that folds to "N tools · 12s"); bots send rare, short progress updates (prompt rule); cards never block the chat; colour only for bot identity and status; ink-on-alpha borders, no shadows; body text 14/20; controls 32px; radius 12px; chat bubbles 18px; composer 22px. Port Rakazo's "remove first" design checklist into `docs/DESIGN.md` and run it on screenshots. Tokens use shadcn names so shadcn-vue works directly.
- **Avatars: BotFace (approved).** A code-drawn SVG Vue component: dark squircle, glowing solid eyes (no pupils), 12 states (idle, listening, thinking, working, coding, debugging, testing, success, error, confused, sleeping, celebrating) that ease between presets, random blinks and glances, a small overlay per state, one glow colour per bot. Full working source: `~/.orca/bots/bots-app/memory/botface-demo.md` (live demo https://claude.ai/artifact/EKrjJH59ctcvRptLSmZwMn). Port it to `packages/ui/src/BotFace.vue` with one shared animation loop. Error turns orange; success flashes green briefly then returns to the bot colour. Bot colours: cyan, teal, blue, violet, lavender, pink, indigo, coral (never amber or green). Map runtime status to face state (running turn → working/thinking, worker coding → coding, waiting on owner → confused or a needs-you look, idle → idle, error → error).

## 4. Milestones

Each milestone lists what to build and the **checks** that prove it. Run all earlier checks again before committing.

### M0. Repo and toolchain
Build: install Rust; create the repo and layout above; `AGENTS.md` (how to build, test, run; code rules); copy this plan to `docs/PLAN.md`; `docs/STATUS.md`, `docs/DECISIONS.md`; one `check` command that runs `cargo fmt --check`, `cargo clippy -D warnings`, `cargo test`, `pnpm -r typecheck`, `pnpm -r test`.
Checks: `check` passes on the empty skeleton; `bosund --version` runs; `pnpm --filter desktop dev` opens a window (verify by process + a Playwright screenshot).

### M1. Daemon core
Build: config dir `~/.bosun/` (database, logs, token file; overridable by `BOSUN_HOME` for tests); SQLite migrations; data model: hosts, projects, bots (kind: project | group-member | automation, name, colour, instructions, harness, model, account, project_id), chats, messages (with typed blocks), items, routines, runs, vault entries, sandboxes; JSON-RPC over WebSocket with token auth; `changed {topic}` signals; event stream per chat; `bosun` CLI that calls the same RPC (used by tests and by bots). Write `docs/PROTOCOL.md`.
Checks: Rust integration tests start a daemon on a temp `BOSUN_HOME`, create a bot and project over RPC, see the change signal on a second client; restart keeps data.

### M2. Agents: harness runtime, accounts and the Bosun MCP
Build:
- `Harness` trait with **Claude Code** and **Codex** implementations in structured mode for chat turns: Claude Code `claude -p --output-format stream-json --input-format stream-json --verbose` with `--resume <session>`; Codex `codex app-server` (JSON-RPC) or `codex exec --json` with resume. Map their events to Bosun chat events (text, tool step, ask, done, error, usage).
- **Account per bot** (superseded by the cleanup's agents, CLEANUP-PLAN §4: sign-ins are per agent on the machine, a bot can be pinned to one, and a usage limit waits for its reset instead of switching): an account is a named config dir. Launch with `CLAUDE_CONFIG_DIR` / `CODEX_HOME` set from the bot's account; an ordered fallback list when a run fails with a usage-limit error. Default account = the user's normal config.
- A **fake harness** (a small script or Rust binary speaking the same stream format) for all tests.
- The **Bosun MCP server** exposed to each turn: `memory.read/write`, `item.add/set/comment`, `card.ask` (non-blocking question with options), `card.approve`, `chat.block` (post a rich block), `worker.start/send/read/stop` (M4), `routine.create/list` (M5), `bot.message` (M6), `vault.request` (M7), `computer.*` (M8). Bots get a system prompt with their instructions, memory, and the calm progress rules.
- Agent **permission prompts** (Claude Code permission requests via its permission-prompt tool / hooks; Codex approvals) become **approval cards** (Allow once / Always allow / Deny) that never block other chats.
Checks: test with the fake harness that a chat turn streams text, posts a rich block, asks a card question and resumes after the answer; one real smoke test each for Claude Code and Codex: "reply with the word pong" round-trips through the daemon (skip, and note it in STATUS, if a CLI is not signed in).

### M3. Desktop app (the main experience)
Build the concept K UI against the real daemon:
- Electron shell; on launch, start or connect to the local `bosund` (launchd service install is a button in settings, not automatic).
- Left: bot list by host with BotFace avatars and last message; create-bot dialog (name, colour, kind; job told in chat).
- Centre: chat with streaming text, markdown (tables, code, Mermaid), rich block components, hidden tool steps, non-blocking cards, composer with attachments, find in chat.
- Right panel: bot settings (instructions, harness, model, account, project), items by status, routines (read-only until M5). (The account is superseded by agents; see CLEANUP-PLAN §4.)
- Terminal drawer with ghostty-web, opened from the workers chip (wired in M4).
- Tokens, dark theme first, light theme second; command palette (Cmd+K).
Checks: Playwright for Electron drives the app against a daemon on a temp `BOSUN_HOME` with the fake harness: create a bot, send a message, see streaming reply and a rich block, answer a card, see an item appear. Screenshots of the main screen, a card and the empty state saved to `docs/screenshots/` and reviewed against the calm rules. Measure: cold start to interactive under 1.5 s; typing in the composer has no dropped frames with a 500-message chat (virtualised list).

### M4. Project bots and worktree workers
Build:
- Projects: add a repo folder; a project bot is bound to it. Its memory, chats index and skills live in the repo under `.bosun/` (memory as markdown; add `.bosun/` sensible gitignore entries for private parts). **Project-only tools**: a bound bot's harness gets only the project's and the bot's own MCP servers and skills, not the user's globals (use the harness config dir/flags to isolate).
- Workers: `worker.start` creates a git worktree + branch (`bosun/<slug>`), copies configured gitignored files (`.env`, etc. from `.bosun/worktree.toml`), runs Claude Code or Codex **interactively in a PTY** there, detects status (working / waiting for input / done) from hooks or output, lets the bot read and send to it, and reports done with a summary. **Repo fence**: workers only start inside the bot's own project unless the owner allows it.
- Worker cards in chat and under the bot in the sidebar; terminal drawer shows live worker terminals (daemon-side state, binary frames).
- PR cards: when a worker opens a PR (via `gh`), show its checks and status; refresh by polling `gh pr view --json` from the daemon.
- **Project-manager template**: instructions + default routines (issue opened, PR merged, CI failed → update `STATUS.md`, docs and issues; weekly digest).
Checks: on a temp git repo, a project bot (fake harness) starts a worker; the worktree and branch exist; the terminal streams to the app; the worker finishes and its card updates; removing the worker cleans the worktree; a start outside the project is refused. One real smoke test: Claude Code worker writes a file in its worktree and exits.

### M5. Automations and automation bots
Build:
- **Routine = prompt + triggers** (not a visual workflow). Triggers: cron / RRULE in the user's timezone, one-off time, deadline wait, webhook (local HTTP endpoint with a signing secret), GitHub events by polling `gh` (PR opened/merged, CI finished pass/fail, issue opened) for repos the user picks, watch-for-change (a command's output or a file). **Filters run before any model call.** Missed-run grace window, Run now, run history, test run, "remember items" de-dupe.
- Results go into the bot's chat or a separate run report.
- **Automation bots**: a bot kind whose main surface is its routines and run history; each gets a computer (M8) when it needs a browser or shell.
Checks: with a fake clock, a cron routine fires once per period and survives a daemon restart; a webhook with a bad signature is rejected; a filtered-out event never starts a harness; a GitHub-event trigger fires from a recorded `gh` JSON fixture.

### M6. Bot groups
Build: group chats with 2–10 bots; @mention routing (who answers); bots message each other (`bot.message`, shown as "Messaged X"); a shared group memory every member reads and maintains; hand-off of a task from one bot to another with an item; each bot keeps its own memory and harness.
Checks: with the fake harness, a message mentioning two bots gets two replies in order; bot A asks bot B and B's answer reaches A's turn; group memory written by one member is read by another.

### M7. Vault, approvals and browser cookies
Build:
- **Vault**: secrets encrypted at rest (XChaCha20-Poly1305 or age); key in the macOS Keychain (`security-framework`), a key file with 0600 permissions on Linux. Entries: logins (site, username, password, TOTP seed), API keys, cookies. **The model never sees values**: bots ask with `vault.request`, the owner approves with a card, and the daemon injects the value only into the matching origin (HTTP header, browser autofill in the bot's computer). Redact echoes.
- **Approval modes** per bot: Ask / Auto (the harness's own reviewer: Claude Code's auto mode, Codex's auto review) / Never ask, with allow and block lists that grow from cards; unattended cards (from routines) expire after 30 minutes.
- **Cookie import**: read cookies from the user's local Chromium browsers (Brave, Helium, Chrome, Arc: `Cookies` SQLite in the profile; decrypt with the "<Browser> Safe Storage" key from the Keychain, AES-128-CBC v10 format) and Safari if feasible; the owner picks the browser, profile and sites; cookies are stored in the vault and loaded into a bot's computer browser profile. Ask for Keychain access through the normal macOS prompt; never bypass it.
Checks: unit tests for encrypt/decrypt and redaction; an integration test that a bot's `vault.request` without approval returns nothing and with approval injects only into the right origin; cookie decryption tested against a fixture cookie DB made in the test (not the user's real one). Do not read the owner's real browser cookies during the overnight run.

### M8. Micro VM computers for automation bots
Build: `Sandbox` trait (create, start, stop, exec, files, snapshot, destroy, port forward). **Docker provider** first: an image with Chromium + a CDP endpoint + common CLIs; one persistent volume per computer; computers start on demand and stop when idle. **Apple container provider** second if `container` is available. Bots drive the browser through an MCP browser tool (CDP / Playwright) inside their computer; the vault's cookies and logins load into that browser profile. The app shows a live screenshot of the bot's browser and a "Take control" button (VNC or CDP screencast).
Checks: an automation bot (fake harness) opens a page in its computer and returns a screenshot; the computer stops after idle and keeps its files after restart; a bot without a computer can't reach another bot's computer.

### M9. Many hosts, one app
Build: the desktop app connects to several daemons at once (this Mac plus remote ones over Tailscale): add a host with a pairing link or QR token; bots show grouped by host; actions route to the right daemon. Ship `bosund` as a Docker image (multi-arch) for the M1 and Unraid, with a volume for `BOSUN_HOME`.
Checks: two daemons on different ports with different `BOSUN_HOME`s; the app lists bots from both, tagged by host, and chatting works on each; a wrong token is refused.

## 5. Out of scope for this run
Phone app (Capacitor), Slack / Linear / Google connectors, more harnesses (OpenCode, Pi, ACP), Iroh, Windows/Linux desktop builds, voice, code editor, full diff/review UI, plugin catalogue, i18n, auto-update, billing or multi-user. Leave clean seams for them (harness trait, connector trait, client protocol).

## 6. End condition (the goal is met when all of these are true)
1. `~/PROJECTS/Bosun/docs/STATUS.md` has a line for **every** milestone M0 to M9, each marked **done**, **partial** or **blocked** with a reason. None says "not started" or "in progress". (Not every milestone has to be done; every one has to be attempted or explicitly blocked by the stop rules.)
2. `STATUS.md` also has: the exact commands to run the app, what was verified (with screenshot paths), what failed, and the next three steps.
3. The `check` command passes on `main` (code from a partial milestone that breaks `check` is reverted or disabled behind a flag first).
4. All work is committed locally on `main` and `git status` is clean.

Priority if time is short: M0–M3 done is the minimum useful result; M4 and M5 are the target; M6–M9 are stretch. When the four conditions above are true, stop.
