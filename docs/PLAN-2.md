---
name: bosun-plan-2
description: Bosun phase 2 build plan (M10-M18) - projects first-class, bot creation and settings, right panel, source control view with commit graph, project control, real-agent hardening, usage and cost, phone app. Written 2026-12-11 for Fable's second overnight goal.
metadata:
  type: project
---

# Bosun: phase 2 build plan (M10 to M18)

Written 2026-12-11 by Bots App for an overnight `/goal` run. Phase 1 (M0 to M9) is done; see `docs/PLAN.md` and `docs/STATUS.md` in `~/PROJECTS/Bosun`.

Theme of this phase: **projects become first-class**, **usage and cost are tracked**, and then a **phone app**. Today a project is only a folder path on a bot (`project.add` from the bot panel). After this phase the owner thinks in projects: each project has one project manager bot that runs its workers, plus branches, pull requests and settings, a source control view with a commit graph, and a clear way to create, view and edit bots and projects.

## 0. How to run this plan

All of phase 1's rules still apply (section 0 of `docs/PLAN.md`): local commits only, never push, never create GitHub repos, never sign into services, never print or commit secrets, fake harness for tests, one real-agent smoke test at most per milestone, `docs/DECISIONS.md` for every unsettled choice, `docs/STATUS.md` current before every commit. Orca and Rakazo stay read-only references.

**Start here:**
1. You may have uncommitted work from after M9 (micro VM / computer changes in `crates/bosund/src/sandbox.rs`, `cdp.rs`, `docker/computer/Dockerfile`). Finish it if it is close: make `pnpm check` pass and commit it as "M8 follow-up: …" with a line in STATUS.md. If it is not close after 3 tries, commit it on a branch `wip/computers` (not `main`), switch back to `main`, and note it in STATUS.md. `main` must be clean before M10.
2. Copy this file to `docs/PLAN-2.md` and commit it.
3. Add rows M10 to M18 to the STATUS.md table, marked "not started".

### Stop rules (same as phase 1)
- **Three tries, then move on.** A check still failing after 3 genuine fix attempts: mark the milestone **partial** with the command, the error and what you tried; commit; go on.
- **External blockers are not retried.** Mark **blocked: <reason>** and continue. Never wait for a person.
- **Dependencies.** M10 first. M11, M12 and M14 need M10. M13 needs M10. M15 needs nothing new. M16 needs M11 (budgets in bot settings) and M12 (panel). M17 (phone app) needs M15 (device tokens, QR) and uses M16 if done. M18 comes last. A milestone whose prerequisite is not done is **blocked: needs Mx**, not started.
- **Never redo finished work** beyond what a milestone below says to change.
- **One pass.** M10 to M18 once, in order. Then the end condition in section 6, then stop.

### Git safety for the source control features
Everything that writes to git (commit, branch, checkout, stash, merge) is tested **only on temporary repos** the tests create. **Never run those actions on `~/PROJECTS/Bosun` itself or any real project from the app during this run.** Push and "open pull request" exist as buttons but are tested only against a local bare repo (push) and recorded `gh` JSON (pull requests). No real `git push`, no real `gh pr create`.

## 1. Model: how bots, projects and hosts fit together (decided)

- **Host** → has many **projects** and many **bots**. A project lives on one host's disk (a remote host's project is a path on that machine).
- **Project**: `id, host, name, path, colour, icon (lucide name), default_branch, worktree_root, setup_script, run_commands[] (name + command), env_files_to_copy[], fence (on/off), created_at`. Stored in the daemon DB; project-level shared notes keep living in the repo's `.bosun/` folder (as M4 did).
- **One project = one project manager bot (owner's rule, 2026-12-11).** Every project has exactly one bot, its project manager (PM). The PM is the owner's single point of contact for that project: it plans, tracks items and **spins up workers** to do the code work. Workers are not bots: they are agent sessions (Claude Code / Codex) in their own worktree and branch, started, followed and cleaned up by the PM (M4's workers). The DB enforces one bot per project (`UNIQUE(project_id)` on project bots).
- **Bot kinds**:
  - **Project bot** = the PM. Created together with its project; never created on its own, never moved to another project. Name defaults to the project's name.
  - **Personal bot**: no project. General assistant.
  - **Automation bot**: no project, has its own computer (M8), routines first.
  - **Group**: a chat of bots (personal, automation and PMs of different projects). Groups are not owned by a project.
- **Adding a project creates its PM** in the same step (no checkbox). Migration of phase 1 data: if several bots share a project path, the oldest becomes its PM and the others become personal bots; write what happened in STATUS.md.
- **Deleting a project** asks first and deletes its PM bot with it (the PM's memory is exported to `.bosun/pm-memory-<date>.md` in the repo first). It never deletes the project's files.

## 2. Layout (decided)

Three columns stay (concept K). What changes:

**Left sidebar** (top to bottom):
- Search, new (+ menu: New project, New bot, New group).
- **Projects**: each project is one row showing its PM's face, the project name and a badge for items that need you. Clicking it opens the **PM chat** (where the owner works). Expanding it shows the PM's live workers (branch, state); clicking a worker opens its terminal or its changes.
- **Bots**: personal bots.
- **Automations**: automation bots, with a small next-run time.
- **Groups** that have no project.
- With more than one host, each section groups by host label as now.

**Main area**: chat stays the default. For a project, the header has tabs: **Chat · Overview · Source control · Settings**, with Chat (the PM) first. Settings covers both the project and its PM. Personal and automation bots get a "Settings" button in the chat header that opens **bot settings** as a full page in the main area (Back returns to the chat). Global settings stay in the gear dialog.

**Right panel** is context for what is open, never settings forms (settings move to pages). Toggle with the header button and `⌘.`; width resizable 260 to 420 px, remembered. Contents:
- **PM chat** (a project): PM face and status line ("Working on …" / idle), then the project's branch and sync state (ahead/behind) and changed files count. Then sections, each collapsible and remembered: **Workers** (live workers: task, branch, state, diff stat; click → terminal or changes), **Pull requests** (open PRs with check dots), **Items**, **Run commands** (Start/Stop, status dot), **Routines** (the PM's).
- **Personal bot chat**: face, status, Items, Routines.
- **Automation bot chat**: face, status, Routines first, Computer, Items.
- No settings forms in the panel; a "Settings" link opens the page.
- **Group chat**: members (with edit), group memory, the group's items.
- **Overview tab**: the panel shows worktrees and recent activity.
- **Source control tab**: the selected commit's details (message, author, date, files changed with + / − counts; click a file → diff).

Keep the calm rules from `docs/DESIGN.md`: monochrome, colour only for bot identity and status, no new accent colours.

## 3. Stack additions (decided; record exact versions in DECISIONS.md)

- **Git in the daemon**: the `git` CLI through a small `git.rs` module (porcelain/`-z` output parsed in Rust). Simpler and matches what the owner's git does. `gix` only if a read becomes too slow (measure, don't gate).
- **Commit graph**: lanes computed in Rust (pure function: commits with parents in topological order → rows with lane index, colour index and edges), rendered as SVG in Vue with virtual scrolling. Unit-test the lane function on fixed histories (linear, branch + merge, octopus, many parallel branches, criss-cross).
- **Diff view**: unified and split views, rendered from the daemon's parsed diff; syntax colours with `shiki` (load languages on demand). No Monaco.
- **File watching** for live status: `notify` crate on the project folder (ignore `.git/objects`, `node_modules`, `target`), debounced, sends a `changed {topic: "git:<project>"}` signal.

## 4. Milestones

### M10. Projects as first-class
**Build**
- DB migration: `projects` table with the fields in section 1; existing bots' project folders are migrated into it (one project per distinct path, named after the folder; one PM each, as section 1 says).
- RPC: `project.list/get/add/update/remove`; `project.add` creates the project and its PM in one transaction. `project.add` takes a path on the host (a local folder picker on this Mac; a typed path for remote hosts, as now) and checks it is a git repo (offer `git init` if not; test that on a temp folder only).
- Sidebar as in section 2: Projects (PM row, expandable to workers), Bots, Automations, Groups; "+" menu.
- New project dialog: folder, project name (from folder), colour, icon, PM agent and model, approval mode. Create → opens the PM chat with a first hello turn.
- Project tabs: Chat, Overview, Source control (empty until M13), Settings. Overview for now: the PM's workers and items by status.
- Settings tab, two parts. **Project**: name, colour, icon, default branch, worktree folder, setup script, run commands, env files to copy, fence switch (closes the M4 "no UI for the fence" gap), delete project (rules in section 1). **Project manager**: the bot settings sections from M11 (added there).
- Rules enforced in the daemon: one project bot per project; a project bot cannot be created without `project.add`, moved, or given a second project; personal and automation bots have no project.

**Checks**
- Rust tests: migration from an M9-shaped DB (including two bots on one path) keeps every bot and makes one PM per project; add creates exactly one PM; a second project bot for the same project is refused; removing a project never touches files and exports PM memory.
- Playwright: add a project from a temp repo, its PM appears in the sidebar and says hello, open each tab, edit settings, remove it (files still there). Screenshots `docs/screenshots/m10-sidebar.png`, `m10-project.png`.

### M11. Creating, viewing and editing bots
**Build**
- **New bot flow** (dialog, 2 steps; project managers are made only by New project, M10):
  1. *What kind*: Personal bot / Automation bot, one line of explanation each, plus a link "Want a bot for a codebase? Add a project".
  2. *Details*: name; colour picker (the 8 BotFace colours) with a live BotFace preview that blinks; template (personal: Researcher, Assistant, Blank; automation: Watcher, Daily report, Blank), which fills instructions and routines; agent (Claude Code / Codex) and model; account; approval mode (Ask / Auto / Never ask). Create → opens the chat with a first hello turn from the bot.
- **PM template**: the PM's instructions say it never writes code itself; it plans, tracks items, starts workers in worktrees, follows them, reviews their changes (M13 view) and reports. Worker settings live on the PM: default worker agent and model, max workers at once (default 3), whether workers may open pull requests (off by default).
- **Bot settings page** (main area, left list of sections, content on the right; for a PM it is the "Project manager" part of the project's Settings tab):
  - **Profile**: name, colour, face preview, kind (a PM shows its project, not changeable).
  - **Workers** (PM only): the worker settings above.
  - **Agent**: harness, model, effort, account and fallback accounts.
  - **Instructions**: the bot's SOUL in a Markdown editor with preview.
  - **Memory**: list of memory files; view, edit, delete; "forget" one line.
  - **Skills and tools**: the bot's skills folder (list, open, enable/disable), extra MCP servers (add by command or URL, enable/disable, test connection with a fake server in tests).
  - **Routines**: list plus a **create/edit routine form** (closes the M5 gap): name, prompt, trigger (cron with a plain-words preview and next 3 run times, one-off date/time, webhook, GitHub event, file watch), filters, approval mode for runs, run now.
  - **Computer** (automation bots): status, start/stop, disk size, reset, snapshot list.
  - **Vault access**: which vault entries this bot may request.
  - **Approvals**: mode plus the allow and block lists editor (closes the M7 gap).
  - **Danger**: delete bot.
- **Group editing** (closes the M6 gap): add/remove members, rename; `@` autocomplete in the composer for group members and in bot chats for other bots.

**Checks**
- Playwright: create a personal and an automation bot through the flow (fake agent), the first hello arrives; the flow offers no project bot; change a PM's worker settings and its next worker uses them; edit every settings section and see it persisted after an app restart; make a cron routine with the form and see its next run times; edit a group's members; `@` autocomplete inserts a member. Screenshots `m11-new-bot.png`, `m11-settings.png`, `m11-routine-form.png`.

### M12. Right panel
**Build**: the right panel as specified in section 2 for PM, personal, automation and group chats, the Overview tab and source control; collapsible sections remembered per kind of view; resizable and remembered; `⌘.` toggle; remove the settings block from the panel (now in the M11 page). Workers section shows live workers with diff stats; Pull requests section reads the same PR data as M14.

**Checks**: Playwright for each view's panel contents, collapse state surviving a restart, resize. Screenshots `m12-panel-bot.png`, `m12-panel-project.png`.

### M13. Source control view (commit graph)
**Build**
- Daemon `git.rs`: log with parents (paged, 200 at a time), branches (local and remote), tags, worktrees, `HEAD`, ahead/behind, status (`--porcelain=v2 -z`), diff of working tree, of index, of a commit and between two refs, stash list. RPC under `git.*`. Live status via file watching (section 3).
- **Source control tab** in the project page, two panes:
  - **Left: Changes**: staged and unstaged files with status letters; click a file → diff; stage/unstage file; discard file (asks first); commit message box with Commit button (and "Commit and push", push gated as in section 0); branch switcher (switch, create from current); stash/pop.
  - **Main: History**: the commit graph (gitgraph-like coloured lanes, merge curves), one row per commit: graph, message, branch/tag/worktree labels as pills (worker branches get a small worker icon), author, relative date. Filter by branch (all / current), search by message or hash. Selecting a commit fills the right panel (M12). Selecting two commits (⌘-click) shows the diff between them.
- **Diff viewer**: unified/split toggle, syntax colours, collapse unchanged regions, file list with +/− counts, word-level highlight within changed lines.
- Each worker worktree has the same view scoped to it (opened from the Work section or worker card: "Review changes").
- Performance (measure, don't gate): first paint of history on a 10,000-commit repo (generate one in the test); scroll frame times.

**Checks**
- Rust unit tests for the lane function (the five histories in section 3) and for porcelain/diff parsing (renames, binary files, spaces and unicode in paths, conflicted files).
- Rust tests on temp repos: stage, unstage, commit, create/switch branch, stash/pop, discard; push to a local bare remote.
- Playwright on a temp repo with branches, a merge and a worktree: graph shows the lanes and labels, commit details in the panel, stage a file and commit through the UI, the new commit appears at the top live, split diff. Screenshots `m13-graph.png`, `m13-changes.png`, `m13-diff.png`.

### M14. Project control
**Build**
- **Overview tab** becomes the project's control page:
  - **Workers**: every worker the PM has started: task, branch, state, diff stat, age; actions: open terminal, review changes (M13 view), send a message, stop, remove worktree (asks first).
  - **Pull requests**: open PRs for the project's repo from `gh` (title, branch, author, checks, review state, mergeable), refreshed on demand and every 5 minutes while open; click → PR card detail with checks list; "Open in browser". Read-only in this run.
  - **Run commands**: each run command from settings with Start/Stop, status dot and a log view (a hidden PTY like workers); ports it opens are shown as links.
  - **Items**: the PM's items, grouped by status.
  - **Activity**: recent commits, worker starts/finishes, routine runs.
- Worktree management: list of the project's worktrees (including ones not made by Bosun), prune stale ones (asks first).

**Checks**: Rust tests for run commands (start, log stream, stop, restart after daemon restart marks them stopped) and worktree listing on a temp repo; PR list from recorded `gh` JSON (no network). Playwright: project page shows workers, PRs (recorded), a run command starting and stopping with logs. Screenshot `m14-overview.png`.

### M15. Real-agent hardening (gaps from phase 1)
**Build**
- **Claude Code folder trust**: when a bot or worker uses a folder its Claude Code account has not trusted, Bosun shows one card ("Trust <folder> for <bot>'s Claude Code?") and on Allow writes the trust flag in that account's config (`CLAUDE_CONFIG_DIR`). Test against a temp config dir only.
- **Codex approvals as cards** through `codex app-server` (closes the M2 gap). Fake app-server in tests; one real smoke test if Codex is signed in, else blocked.
- **Per-device tokens**: each paired client gets its own token; Settings > Hosts lists devices with last seen and Revoke; pairing links expire after 15 minutes and work once. Old single-token links refused with a clear message.
- **QR code** for pairing links (render in the app; scanning is for the future phone app).
- **Real-agent runs**: one scripted real Claude Code session each for a group exchange (2 bots, 1 turn each) and a routine run, if Claude Code is signed in; otherwise blocked. Keep them short.

**Checks**: Rust tests for trust-card flow on a temp config, device tokens (issue, use, revoke, expiry, single use), Codex approval mapping with the fake app-server. Playwright: revoke a device and its connection drops.

### M16. Usage and cost
**Goal**: the owner can see what every bot, project, worker and routine run used and what it cost, where a cost is knowable, and set budgets. This includes bots that run on an external API such as OpenRouter.

**Build**
- **API-key accounts** (next to the existing subscription logins): provider (Anthropic, OpenAI, OpenRouter, or "OpenAI-compatible" with a base URL), the key stored in the vault (M7), default model. A bot's agent can run on one:
  - Claude Code on an API key or on OpenRouter (Anthropic-compatible base URL and auth token through env vars, per OpenRouter's Claude Code docs).
  - Codex on an API key or on OpenRouter (a custom model provider in that account's `CODEX_HOME` config).
  - Check the current docs for both before building and record the exact settings in DECISIONS.md.
- **Usage records**: a `usage` table with one row per model call or turn: time, host, bot, project, worker or routine run, harness, provider, model, input/output/cache tokens, cost in USD, cost source (`reported` by the provider or agent, `estimated` from the price table, `included` in a subscription), request id.
  - Claude Code: read usage and `total_cost_usd` from the stream-json result event (marked `included` when the account is a subscription login, with the API-equivalent cost shown alongside).
  - Codex: token counts from its JSON events, cost estimated from the price table.
  - OpenRouter: the cost OpenRouter reports for each generation (usage accounting in the response, or its generation lookup by id); the account's credit balance and key limit from its key endpoint, refreshed at most every 10 minutes.
  - Anything else a bot pays for (a paid API it calls through a tool): an MCP tool `usage_record {provider, what, quantity, unit, cost_usd}` so the bot can log it; marked `reported_by_bot`.
- **Price table**: a bundled JSON (model → input/output/cache prices per million tokens, with the date) used only for estimates; refreshed from OpenRouter's public models list when online. Tests use a fixture, never the network.
- **Subscription limits**: for Claude Code and Codex logins, show the usage-limit state the CLIs report (rate-limit events and resets) where they report it; no scraping.
- **Budgets**: per bot and per project, daily and monthly, in USD. At 80% a quiet warning in the bot's panel; at 100% the bot's next turn, worker or routine run is held with a card ("Over budget: allow this once / raise budget / stop"). Budgets count `reported` and `estimated` costs, not `included`. Set them in a new **Usage and budget** section of bot settings (M11 page) and project settings (M10 tab).
- **Where it shows**:
  - A **Usage** page (from the gear menu and the command palette): this month's total, a daily cost chart, and tables by bot, project, model and provider, filterable by date range and host. OpenRouter accounts show their balance and limit. Export to CSV.
  - Right panel: today and this month for the bot or project, with its budget bar.
  - A turn's cost and tokens on hover over the message time; a worker card's total; a routine run's cost in run history.
  - Every cost shows its source (reported / estimated / included) in plain words.
- Multi-host: each daemon keeps its own usage; the app adds them up across hosts.

**Checks**
- Rust tests: usage rows from a recorded Claude Code result event, recorded Codex events and a recorded OpenRouter response (cost taken from the response, not the price table); estimate from the fixture price table; `usage_record` over MCP; budget warning at 80% and hold at 100% with the card, allow-once, raise budget; routine held when over budget; OpenRouter balance from a recorded key response. A fake OpenAI-compatible server stands in for OpenRouter; **no real OpenRouter or API calls and no real keys in this run** (mark a real smoke test blocked unless the owner has already put a key in the vault, and even then skip it).
- Playwright: Usage page with seeded data (chart, tables, filters, CSV export), right panel budget bar, over-budget card. Screenshots `m16-usage.png`, `m16-budget-card.png`.

### M17. Phone app trial: Capacitor, measured against native
**Goal**: the owner can check on and talk to every bot from the phone: see what needs them, chat, answer cards, follow workers and costs. Same daemons, same pairing, no new server.

**This is a trial.** The owner has not decided between Capacitor and a native SwiftUI app. Build the Capacitor app so it is genuinely usable, measure how it performs, build a small native SwiftUI spike of the two heaviest screens, measure that the same way, and write the comparison. Keep the phone's logic thin so either path stays cheap: the protocol in `docs/PROTOCOL.md` must be complete enough that a Swift client can be written from it alone.

**Build**
- `apps/mobile`: Capacitor (current stable; record the version) + Vue 3 + Vite + Tailwind, reusing `packages/client` (protocol, multi-host connections) and `packages/ui` (BotFace, message blocks, cards). Move any shared component the phone needs from `apps/desktop` into `packages/ui` rather than copying it.
- **Pairing**: scan the QR code from M15 with the camera (a Capacitor barcode plugin), or paste the link. Each phone gets its own device token (M15) and shows up in Settings > Hosts on the desktop, where it can be revoked. Hosts are stored in the iOS Keychain (Capacitor secure storage plugin), not plain preferences.
- **Network**: daemons are reached over Tailscale with plain `ws://`; allow that in the iOS app's App Transport Security settings only for Tailscale addresses (`100.64.0.0/10` and `*.ts.net`) if iOS allows it, else local networking; write the exact setting and why in DECISIONS.md.
- **Screens** (calm dark design from `docs/DESIGN.md`, safe areas, 44 pt touch targets, one-handed):
  - **Home**: "Needs you" at the top (cards and items waiting on the owner across all hosts), then Projects (PM face, name, live worker count), Bots, Automations, Groups. Pull to refresh; live updates over the socket while open.
  - **Chat**: streaming replies, all rich blocks (tables, charts, PR cards), decision and approval cards answerable with one tap, vault requests answerable, composer with `@` for groups. Attach a photo from the camera roll.
  - **Project**: workers (state, branch, diff stat), pull requests with checks, items, and a read-only diff view per worker (unified only). A worker's terminal as a read-only snapshot that updates.
  - **Usage**: this month's cost, today, per bot, budget bars, OpenRouter balance (from M16).
  - **Settings**: hosts (add, remove, status), theme.
- **Notifications**: in-app only in this run (a badge and banner while the app is open or resumed). Real push needs an Apple developer account and a relay: write the design in `docs/MOBILE.md` but do not build it.
- **Desktop parity is not a goal**: no terminals you type into, no source control actions, no settings pages for bots or projects (view only).

**Checks**
- `pnpm --filter mobile build` and typecheck in `pnpm check`.
- Playwright on the mobile web build at iPhone size (390×844) against a test daemon with the fake agent: pair with a link, see Needs you, chat with streaming, answer a decision card and an approval card, open a project's worker diff, usage page. Screenshots `m17-home.png`, `m17-chat.png`, `m17-project.png`.
- iOS: `npx cap sync ios`, then build for the simulator with `xcodebuild` (no signing, no device, no App Store), boot an iPhone simulator, install and launch the app, take a screenshot with `xcrun simctl io booted screenshot` → `m17-simulator.png`. Xcode 27.2 and iOS 27 simulators are on this Mac. If the native build fails 3 times, mark that part partial; the web-build checks still count.
- Android: out of scope.

**Trial measurements** (on the iPhone simulator, same daemon and seeded data for both; measured and written down, never gates):
- Cold start to Home showing data; Home → chat open time.
- Scrolling a 500-message chat with tables and cards: dropped frames / worst frame (Instruments `xctrace` Core Animation or Animation Hitches template, if it records on the simulator; otherwise the WebView's own frame timing for Capacitor and `CADisplayLink` timing for native).
- Streaming a long reply: time from a token arriving on the socket to it on screen; smoothness while streaming.
- Typing in the composer with the keyboard open; keyboard show/hide and safe-area behaviour.
- Memory after opening 10 chats; app size of the simulator build.
- Reconnect after the app is backgrounded for 1 minute and resumed.

**Native spike** (after the Capacitor app works; stop at 3 tries per check like everything else): `apps/ios-native`, a SwiftUI app with only **pairing by pasted link, Home and Chat** (streaming text and markdown, one table block, decision cards, BotFace drawn in SwiftUI with idle/thinking/working states). A small Swift client for the WebSocket JSON-RPC protocol written from `docs/PROTOCOL.md`; note anything missing from the doc and fix the doc. Not added to `pnpm check`; built with `xcodebuild` for the simulator only.

**Report**: `docs/MOBILE-TRIAL.md` with a table of both apps' numbers, screenshots side by side (`m17-capacitor-chat.png`, `m17-native-chat.png`), what felt or measured worse in each, how much code each needed, what a full native app would cost (screens left, what can't be shared), and a recommendation. The owner decides; do not delete either app.

### M18. Finish
- Run the whole app once more with `BOSUN_SHOTS=1 pnpm e2e`, refresh screenshots, compare against `docs/DESIGN.md` calm rules and fix anything noisy (no new features).
- Update `docs/PROTOCOL.md` for all new RPCs and signals, and `docs/DESIGN.md` for the new layout.
- STATUS.md: phase 2 table complete, how to run, what was verified, gaps, next three steps.

## 5. Out of scope for this run
Push notifications; Android; App Store or TestFlight; signing or installing on a real phone; Iroh; real API calls or keys for usage tests; Apple `container` provider; Helium and Safari cookies; real `git push` or `gh pr create`; merging PRs from the app; editing files in the app (view only); a file tree browser; teams or multiple users; cloud sync.

## 6. End condition (the goal is met when all of these are true)
1. `docs/STATUS.md` has a line for every milestone M10 to M18, each **done**, **partial** or **blocked** with a reason. The post-M9 computer work is either committed on `main` or parked on `wip/computers` and noted.
2. STATUS.md has the commands to run the app, what was verified (with screenshot paths), what failed, and the next three steps.
3. `pnpm check` passes on `main`.
4. All work is committed locally on `main` and `git status` is clean. Nothing was pushed.

Priority if time is short: M10 and M11 are the minimum; M12, M13 and M16 (usage and cost) the target; M14, M15, M17 (phone app) and M18 stretch. When the four conditions are true, stop.
