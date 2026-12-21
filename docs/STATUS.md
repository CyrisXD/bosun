# Bosun status

Updated 2026-12-20. Launch work follows `docs/LAUNCH-PLAN.md` (v1 beta, phases 1 to 9).

| Milestone | Status | Notes |
|---|---|---|
| M0 Repo and toolchain | done | `pnpm check` passes; `bosund --version` runs; dev opens a window |
| M1 Daemon core | done | SQLite + migrations, JSON-RPC over WebSocket, token auth, change signals, `bosun` CLI |
| M2 Agents and MCP | done | Claude Code + Codex harnesses, accounts with fallback, fake harness, Bosun MCP, approval cards. Codex approvals became cards later (see "Codex, finished") |
| M3 Desktop app | done | Electron + Vue app: bot list, chat with streaming and rich blocks, cards, items panel, bot settings, create dialog, palette, find, light/dark. Cold start 0.4 to 1.0 s; typing in a 500-message chat: worst frame 10 ms. Gaps: start-at-login installer written but never run; terminal drawer is empty until M4 |
| M4 Project bots and workers | done | Project bots with memory/chat index/skills in `.bosun/`, worktree workers in a PTY, terminal stream to the app, worker and PR cards, repo fence, project-manager template (its routines arrive with M5). Gaps: terminal state is `alacritty_terminal` (libghostty-vt needs Zig); interactive Claude Code and Codex workers only ran against the fake agent (both ran for real later); no UI for the fence switch |
| M5 Automations | done | Routines with cron (timezone), one-off, deadline, webhook (signed), GitHub (polls `gh`) and watch triggers; filters and seen-item memory before any model call; run history; run now, pause, delete in the bot panel; project-manager template adds its four routines. Gaps: no creation form (bots make routines in chat); GitHub trigger tested on recorded `gh` answers only; webhook secret sits in the database until the vault (M7) |
| M6 Bot groups | done | Group chats of 2 to 10 bots, @mention routing in order, catch-up for each bot, bot-to-bot questions ("Messaged X"), shared group memory, hand-off with an item; groups in the sidebar, a create dialog and a group panel. Gaps: members cannot be changed in the app (RPC only); only tested with the fake agent |
| M7 Vault, approvals, cookies | done | Vault sealed with XChaCha20-Poly1305 (key in the Keychain or a 0600 key file), `vault_request` card, value injected by the daemon on the entry's origin only, redaction; approval modes Ask / Auto / Never with allow and block lists and 30-minute expiry; Chromium cookie import into the vault; vault section in Settings; 2FA for logins: a sealed one-time code secret (base32 or `otpauth://`, SHA-1/256/512, RFC 6238 vectors), added with the login or later from its 2FA button, and `browser_fill_code`, which fills the made code or asks the owner with a code card for a code sent by text or email (never stored, never shown to the bot; Docker test in m8). Gaps: the Keychain path and the real cookie import were never run (by the plan's rule); Helium and Safari are not supported; no UI for the allow and block lists |
| M8 Micro VM computers | done | Reworked after M9 on the Rakazo method (M8 follow-up): a bot's computer is a Linux desktop in hardened Docker containers with no published port; headed Chromium with a kept profile; the bot's shell and its desktop are two containers that share nothing, so the shell cannot reach the screen, the keyboard or the browser's logins; Private (default) or Team shells; shell, browser, whole-screen (`computer_observe`, `computer_act`), `browser_downloads` and `request_takeover` tools over MCP; vault cookies and logins into the browser; start on demand, stop when idle, files kept; live VNC screen in the bot panel (a sleeping computer shows a dimmed desktop sketch that wakes it on click), a large view and a "Computers" overview; "Take control" is an exclusive lease during which the bot can neither act nor look, held until the owner releases it (fixed: the large view used to drop it at once). Gaps: no Apple `container` provider (not installed) and no cloud providers; no terminal or file window on the screen, and the shell cannot open windows there; no file upload from the bot's folder into a web form; Team bots can read each other's files in their shared shell; the screen is plain `ws://` like the rest; the Docker checks are not part of `pnpm check`; `browser_fill_login` and `request_takeover` are untested against a real agent |
| M9 Many hosts | done | The app holds one connection per daemon; bots, groups and chats are listed under their host and every action goes to that host. Add a host by pasting a pairing link (`bosun pair`, or "Copy link for this Mac" in Settings); a wrong token is refused; added hosts are remembered. `bosund` Docker image with a `/data` volume and Claude Code inside. The image builds for amd64 and arm64 (90 s here) and both start. Gaps: no QR code and no `bosun://` handler (the link is pasted); the link carries the host's one token and does not expire; plain `ws://`, so use it over Tailscale only; no real second machine was used (two daemons on this Mac, and one in a container); file attach is hidden for remote hosts; a daemon in the container has no computers (M8) |
| M10 Projects as first-class | done | A project is a folder with a git repo and exactly one bot, its project manager, made and deleted with it (`project.add/get/check/update/remove`; a unique index and daemon rules refuse a second project bot). Older data is migrated: the oldest bot on a project stays its manager, others become personal bots and keep their memory, a project without a bot gets a manager. Sidebar sections Projects (manager face, needs-you badge, live workers), Bots, Automations (next run), Groups; a "+" menu; a New project dialog (folder check, `git init` on request); project tabs Chat, Overview, Source control (empty until M13), Settings; settings as pages. Gaps: run commands are stored but not started yet (M14); a manager renamed after it wrote memory looks for a new memory file (as in M4) |
| M11 Creating, viewing and editing bots | done | New bot is two steps: kind (Personal or Automation, with a link to New project), then name, 8 colours with a live face, template, agent and model, account, approval mode; the bot says hello first. Settings are a page with sections: Profile, Workers (managers), Agent (model, effort, account, fallback accounts), Instructions (Markdown with preview), Memory (files; forget a line), Skills and tools (skill files on/off; MCP servers with a connection test), Routines (form with a cron preview in words and the next 3 runs), Computer (automations), Vault access, Approvals (mode plus allow/block list), Danger. A manager does small changes itself unless the owner picks Workers (see "Who does the work" below), and its worker settings (agent, model, at most N at once, pull requests off by default) shape its next worker. Groups can be renamed and their members changed; `@` in a group composer offers the members. Gaps: the Computer section has status, start/stop and remove, but no disk size and no snapshot list; "workers may open pull requests" is a rule in the worker's task, not a hard block |
| M12 Right panel | done | The right panel is context for what is open, with no forms: a project chat shows the manager, a status line, the branch with ahead/behind and changed files, then Workers (state and +/− lines), Pull requests, Items, Run commands, Routines; a personal bot shows Items and Routines; an automation shows Routines, Computer, Items; a group shows members (editable), memory and the members' items; the Overview tab shows worktrees and recent activity. Sections fold and are remembered per kind of view; the panel resizes from 260 to 420 px and remembers its width; the header button and `⌘.` toggle it. `project.status` reads the repo (read-only git). Gaps: Pull requests lists workers' PR links only and Run commands has no Start/Stop until M14; the Source control tab's panel is filled in M13; the Computer block does not fold |
| M13 Source control view | done | The Source control tab has two panes. Changes: staged and unstaged files with status letters, stage/unstage (one or all), discard (asks first), a commit box with Commit and "Commit and push" (asks first), a branch switcher with "new branch from here", stash and pop. History: the commit graph as coloured lanes with merge curves, labels as pills (branch checked out, branches, remote branches, tags; a worker's branch and a branch in another worktree get an icon), author, date, all/current filter, search by message or hash; only the rows on screen are in the page and older pages load on scroll. A commit fills the right panel (message, author, parents, files with +/−); ⌘-click a second commit shows the diff between the two. The diff viewer has unified and split, syntax colours (shiki, loaded on first use), changed words marked, unchanged stretches folded with a "whole file" switch, and a file list with +/−. The same view opens on a worker's worktree ("Review changes" on the worker card, the panel's worker row and the Overview). The daemon watches each project folder and signals `git:<project>`, so edits and commits made anywhere show up by themselves. Measured on a generated 10,000-commit repo: history first paint 204 ms; scrolling a screen per frame for 2 s: median frame 8.3 ms, p95 9.5 ms, worst 10.3 ms; `git.log` 87 ms for the first page, 107 ms for the page at 9,000 (CLI start included). Gaps: no pull, fetch, merge or rebase buttons; a file in conflict is shown against our side only and cannot be resolved in the app; hunks cannot be staged one by one; a worktree kept outside the project folder is not watched (it refreshes on the next change inside it or on a click); push was only ever run against a bare repo in a temp folder |
| M14 Project control | done | The Overview tab is the project's control page. Workers: name, state, branch, task, +/− lines, age, with Terminal, Review changes, Message, Stop and Remove worktree (asks first). Pull requests: the repo's open PRs from `gh pr list` (title, branch, author, draft, checks, review state, conflicts; a PR on a worker's branch names the worker), read on open, every 5 minutes and on the refresh button; a row opens to its list of checks and "Open in browser". Read-only. Run commands: each command from the settings with Start/Stop, a status dot, its log and links to the ports it printed; the chat's right panel has the same Start/Stop. Items by status. Activity: recent commits, worker starts and finishes, routine runs. Worktrees: every worktree of the repo, also ones not made by Bosun; "Prune stale" (asks first) forgets those whose folder is gone and keeps their branches. Gaps: a run command's state lives in memory, so after a daemon restart it shows as not started and its log is gone (the process is stopped with the daemon); ports are read from the command's output, not from the system; the log is plain text read every 2 s, not a live terminal; `gh` was only ever a script printing a recorded answer in this run, so the real `gh` and a repo without a GitHub remote were not tried; PRs cannot be merged or commented on from the app |
| M15 Real-agent hardening | done | **Folder trust**: before Claude Code works in a project folder its account has not trusted (a project bot's turn, or a Claude Code worker), Bosun shows one card, "Trust <folder> for <bot>'s Claude Code?"; Allow writes `hasTrustDialogAccepted` for the folder (and a worker's worktree) into that account's `.claude.json`, keeping the rest of the file; Deny runs nothing there. **Codex approvals**: Codex now runs through `codex app-server` (JSON-RPC over stdio) instead of `codex exec`; its requests to run a command outside the sandbox or change a file it may not become approval cards (tools `shell` and `edit`), under the bot's rules and approval mode. **Per-device tokens**: every paired client has its own token (only its SHA-256 is stored); a pairing link holds a one-time code, works once and for 15 minutes; Settings > Hosts lists the devices paired with this Mac with last seen and Revoke (asks first), and a revoke closes that device's connections at once; the host's own token only works from the host itself, so links from before are refused with words that say what to do; removing a host in the app hands its access back. The CLI pairs with `--link` and reuses its token with `--host`. **QR code** of the pairing link in Settings > Hosts. **Real runs**: one each, all passed: Codex through app-server ("pong", 5.7 s), two Claude Code bots taking a turn each in a group ("alpha", "beta", 12.6 s), a routine run on Claude Code ("pong", 5.0 s). Gaps: the trust card was only run against temp config dirs with the fake agent standing in for `claude`, so a real interactive Claude Code worker starting without its own trust question is not proven (Bosun treats a folder as trusted when a folder above it is, as Claude Code is understood to); real Codex only did a plain round trip, its approval requests were only seen from the fake app-server; Codex's "request more permissions" and "ask the user" requests are refused, not shown; Codex through app-server no longer ignores the user's global Codex config for isolated bots; a revoke closes the device's RPC and terminal connections but a screen stream already open stays until it ends; any paired device can list and revoke devices and make links |
| M16 Usage and cost | done | **Usage records**: every turn, worker and routine run leaves rows in a `usage` table (bot, project, chat, message, worker, run, agent, provider, account, model, input, output and cache tokens, cost, where the cost comes from, the provider's request id). Claude Code: tokens and cost per model from its result event. Codex: tokens from its events, cost from the price table. A cost is **reported** (the provider or the agent gave it), **estimated** (tokens times the list price), **included** (a subscription covers it; the amount is what the API would have charged), **reported by the bot** (MCP tool `usage_record`) or not known. **API-key accounts** (Anthropic, OpenAI, OpenRouter, OpenAI-compatible with a base URL): the key stays in the vault and the agent never gets it; its model calls go through a proxy in the daemon (`/proxy/<account>/...`) with the turn's own token, and the daemon adds the key, streams the answer back and reads tokens and cost from it (OpenRouter's own `usage.cost` when it sends one). Claude Code gets `ANTHROPIC_BASE_URL` and `ANTHROPIC_AUTH_TOKEN`; Codex gets a Bosun-written `CODEX_HOME/config.toml` with a `bosun` model provider. **OpenRouter balance** and key limit from its key endpoint, at most every 10 minutes. **Price table**: bundled JSON, refreshed from OpenRouter's public models list (once a day at most, or on request); tests use a fixture. **Subscription limits**: what the CLIs report (Claude Code's usage-limit error with its reset time, Codex's rate-limit updates), nothing scraped. **Budgets** per bot and per project, daily and monthly: a warning in the panel at 80%; at 100% the next turn, worker or routine run waits behind a card (Allow this once / Raise budget / Stop); subscription-covered use is not counted. **In the app**: a Usage page (bar-chart button in the sidebar, Settings, command palette) with the total, a bar per day, tables by bot, project, model and provider, range and host filters, OpenRouter balance, CLI limits and CSV export; Usage in the right panel with budget bars; a turn's cost on its message row (`data-cost`, no hover popup); worker and routine-run costs; Accounts in Settings; "Usage and budget" in bot and project settings. **Real OpenRouter or API smoke test: blocked by the plan** (no real API calls or keys in this run; none was made, not even the public models list). Gaps: the proxy, the OpenRouter cost field, the balance and the price refresh are only proven against a stand-in server in tests; whether OpenRouter's Anthropic-style `/v1/messages` answer carries a cost is not known (without one the row is estimated); the bundled price table only has older models whose list prices were certain, so a new model's cost is "not known" until a refresh; a sign-in account is always treated as a subscription; a worker's usage is read from Claude Code's session log when it stops (Codex and API-account workers leave none, and a worker's spend is not seen by a budget until then); a call the client drops mid-stream records nothing; usage has no host column (each daemon keeps its own, the app adds them up); budgets are per host; no model picker (the model is typed) |
| M17 Phone app trial | done | **Capacitor app** (`apps/mobile`, Capacitor 9.1.1 + Vue, reusing `packages/client` and `packages/ui`): pairing by scanned or pasted link with its own device token, hosts in the iOS Keychain; Home (Needs you, Projects with the manager's face and live workers, Bots, Automations, Groups, pull to refresh, live updates); Chat (streaming, every block the desktop draws, cards answered with one tap, `@` for group members, a photo as an attachment); Project (workers with state, branch, +/− and files not committed, pull requests with checks, items, a worker's whole change as a read-only diff, its terminal as text that refreshes); Usage (month, today, budget bars, per bot, OpenRouter balance); Settings (hosts, theme); a banner and a badge for a card that arrives while the app is open. Plain `ws://` is allowed only for Tailscale addresses (`100.64.0.0/10`), `ts.net` names and `127.0.0.1`. New on the daemon for it: `card.pending`, `file.upload`, `git.diff` kind `base`. Shared pieces moved from the desktop into the packages (Markdown, time, cost and diff helpers, how a streaming reply is applied). **iOS**: builds for the simulator with `xcodebuild` on the first try, installs, pairs with a test daemon and keeps the host across restarts (`m17-simulator.png`). **Native spike** (`apps/ios-native`, SwiftUI): pairing by pasted link, Home, Chat with streaming Markdown, a table block, decision cards and a drawn bot face with idle, thinking and working states; its WebSocket client was written from `docs/PROTOCOL.md`, which gained a "Writing a client" section for what was missing. **Trial**: both measured the same way in the iPhone 18 Pro simulator; numbers, screenshots side by side and the recommendation (go on with Capacitor) are in `docs/MOBILE-TRIAL.md`. Push notifications are designed in `docs/MOBILE.md`, not built. Gaps: no real phone (needs an Apple developer team); scrolling and typing were driven by code, not a finger (the tool that taps the simulator needed an approval nobody was there to give), and `xctrace` was not used; the QR scanner and the photo picker were never opened natively (the simulator has no camera; attaching is proven in the web test only); reconnecting after iOS closes the socket was not seen (the simulator kept it open for the minute in the background); the Playwright test runs in Chromium at phone size, not in WebKit; vault and budget cards on the phone are the shared blocks and were not exercised there; a worker's +/− on the Project screen leaves out files not yet committed (they are counted next to it); the phone app has no swipe-back gesture and no screen transitions; the native spike has no tests, no light theme and draws 3 of 17 block kinds |
| M18 Finish | done | The whole app ran once more with screenshots on (desktop 18 passed, phone 1 passed) and every picture in `docs/screenshots` is from that run, except the six simulator pictures from M17's trial. The "Remove first" pass over the phase 2 screens took out two things: the header's worker chip while the panel is open (the panel says it), and a second "Project" heading in a project's settings list; what was kept on purpose is listed in `docs/DESIGN.md`. `docs/PROTOCOL.md` names all 112 methods (the 14 from M1 to M3 that it never named have a table now) and every change topic the daemon sends; `docs/DESIGN.md` describes the phase 2 layout. Gaps: the review was done from screenshots, not by using the app with real agents; no new features, by the plan |

The computer work that was not committed when phase 2 started is on `main`: `8aebffa` (desktops with a live screen, seats and control leases) and `b1fd87d` (M8 follow-up: shell and desktop in separate containers). There is no `wip/computers` branch. Nothing was pushed; the repo has no remote.

## The Mac disk image's install window (2026-12-22)

It was electron-builder's default: a pale window, small icons low down, the volume called
"Bosun 0.1.0-beta.1-arm64". Now: 660 x 420 in the app's dark colours with a soft glow, the app
and Applications at 112 px each on a light tile, an arrow between them and "Drag Bosun to
Applications" under them. The volume is called "Bosun".
- The picture is `apps/desktop/build/dmg-background.svg`, drawn to `background.png` and
  `background@2x.png` by `scripts/dmg-background.mjs` (Electron, offscreen, so the size is exact
  on any screen). Both pictures are in the repo; the script is only for a change to the SVG.
- The tiles are there because Finder writes the names under the icons in black on any
  background of our own, in light and dark appearance (seen here on macOS 26 in dark
  appearance with a dark picture and with a black colour; the DropDMG manual says the same).
- Looked at on a disk image built from the local app (`electron-builder --prepackaged … --mac
  dmg`), in Finder. Not yet built by the release workflow, and not seen in light appearance or
  on an older macOS.

## Developer ID signing, made ready (2026-12-22)

The owner bought the Apple Developer membership. The build already signed and notarized when a
Developer ID was in the environment (never run: there was none). Added before the first signed
build:
- `node scripts/package.mjs --sign`: takes the "Developer ID Application" certificate from this
  Mac's keychain and notarizes with the notarytool profile `bosun-notary` (or
  `APPLE_KEYCHAIN_PROFILE`). No secret is in the environment or the repo. It stops at once, with
  the Xcode steps, when the keychain has no such certificate.
- A signed Mac build is checked by the script: `codesign --verify --deep --strict`, Gatekeeper
  (`spctl --assess`) and the stapled ticket (`stapler validate`).
- `bosund-<version>-macos-<arch>.tar.gz` (what "Add a server" gives a Mac) takes the signed
  daemon and CLI out of the app, so a server's daemon is the same program to its Keychain from
  one version to the next.
- Entitlement `com.apple.security.automation.apple-events`: under the hardened runtime an
  agent's AppleScript is refused without it, whatever the owner allowed.

**First signed build (2026-12-22).** The owner made the certificate and set the five secrets
(`CSC_LINK`, `CSC_KEY_PASSWORD`, `APPLE_ID`, `APPLE_APP_SPECIFIC_PASSWORD`, `APPLE_TEAM_ID`); the
Release workflow, run by hand on `main` (`a0c2d2a`), passed on macOS arm64 and Linux x64 and
arm64. Its Mac files, downloaded and checked here without running them:
- The app: Developer ID, hardened runtime, notarized ("accepted, source=Notarized Developer
  ID"), ticket stapled, the four entitlements.
- `bosund`, `bosun` and the stand-in agent inside it: Developer ID, hardened runtime, each known
  by its name and the team, not by the build, so the Keychain should not ask again after an
  update (not yet seen on a real update).
- The server tarball holds the same signed `bosund` and `bosun`.
- The `.dmg` itself is not signed and has no ticket (electron-builder's default): Gatekeeper
  judges the app inside, which passes.
The README now says the Mac app is signed and updates itself.

Not done: a download and first open on a clean Mac account; the N to N+1 self-update (it needs
two published releases); no macOS x64 build; no local notary profile (`--sign` on this Mac
signs but cannot notarize until `bosun-notary` exists; releases do not need it); no Homebrew
cask.

## The vault key is never replaced by a failed read (2026-12-21)

Found on the owner's Mac: a chat on OpenRouter said "could not decrypt this vault entry". The
daemon had been running for a day (an older build than the one that made the Keychain item);
its first read of the vault key was refused, the code took that for "no key yet", made a new
key and wrote it over the old one. Everything sealed with the old key (two OpenRouter keys, a
connector's header) cannot be opened again; the Mac has no backup of its Keychain.

- Checked with a throwaway Keychain item and two small programs: a program other than the
  item's maker is refused the read (`-25293`) and can still write new data over the item with
  no prompt. Every unsigned or ad-hoc build of `bosund` is "another program" to the Keychain.
- Now (`vault::kept_key`): only `errSecItemNotFound` means there is no key, and a new key is
  made only when the vault holds no entries. A read that failed says "The Keychain did not
  give the vault's key (…). Allow Bosun to use it, or restart Bosun, and try again." A key
  that is gone while entries exist says so and that they have to be added again. Nothing is
  written in either case.
- Linux was already safe: its keyring path leaves a marker file and never falls back to a new
  key once the key went to the keyring.

Tests: `a_keychain_that_does_not_answer_never_gets_a_new_key_written_over_the_old_one`.

Not done:
- An entry sealed with a lost key now says it can't be opened and to remove it and add it
  again (was "could not decrypt this vault entry"), but only when it is used: Settings does
  not mark such entries.
- `pnpm dev` uses a daemon that is already running, and starts `target/release/bosund` before
  `target/debug/bosund`: after a change to the daemon, build the release binary and restart the
  daemon, or the app shows the old code.

## Codex, finished (2026-12-20)

Codex is no longer "preview". Checked against the real Codex CLI 0.153.4 on the owner's
subscription; its protocol and flags were also compared with 0.179.0, the newest release.

**Two bugs that kept Codex workers from running at all.**
- One shot used `codex exec --full-auto`. Codex dropped that flag, so the worker ended at once
  with "unexpected argument". It is now `codex exec -s workspace-write`.
- In a terminal, Codex stopped at its own first screens and never started: "Update available"
  (where Enter runs the update) and "Do you trust the contents of this directory?" for a
  worktree it had not seen. A worker now starts with `check_for_update_on_startup=false` and
  its worktree and repository marked trusted for that run (`-c projects={…}`); nothing is
  written to the owner's `~/.codex`.

**Workers report, ask and are counted.** Codex has hooks now, with Claude Code's events and
answers. A Codex worker gets Bosun's hooks in its own `hooks` setting on the command line:
- Stop: the worker is done, and its summary is what it said last (before: a cut of its screen).
- PermissionRequest: a request to leave its sandbox (the network, a file outside the worktree)
  is a card in its manager's chat. The agent's block and allow lists and approval mode decide
  first; Codex's `Bash` and `apply_patch` go by the names a Codex agent's rules use (`shell`,
  `edit`). While a card is open the terminal shows "Waiting for an answer in Bosun"; with no
  answer from Bosun, Codex asks in its terminal as before.
- UserPromptSubmit and PostToolUse: working again after the owner types or a tool ran.
- Codex runs a hook only when it is trusted, and trust is the hook's hash under its key. Bosun
  asks `codex app-server` (`hooks/list`, in a scratch `CODEX_HOME`) for the keys and hashes of
  its own hooks once and passes them as `hooks.state` in the same flag, so exactly its hooks
  are trusted and the owner's own hook reviews stay theirs. Inside a wall (sandbox or VM) the
  worker gets `--dangerously-bypass-hook-trust` instead: a hook there can do nothing the
  walled agent cannot.
- A worker asks before it leaves its worktree (`-a on-request -s workspace-write`); Auto is
  Codex's own reviewer (`--approve-for-me`).
- Usage: a worker's tokens come from Codex's session log (`sessions/…/rollout-*.jsonl`) of the
  session that ran in its worktree, by model, cached tokens apart, marked included. A sandboxed
  worker's log is read from its manager's own agent folder (Claude Code workers too, which
  read the owner's before).

**Chats.**
- Skills are Codex's own to load: the agent's library skills folder is an extra skills root of
  its app-server for that one process (`skills/extraRoots/set`), and the instructions no
  longer list them. A skill picked with `/` is sent as `$<name> …` with the skill named in the
  turn's input.
- A question from Codex (`item/tool/requestUserInput`) is a decision card with its options and
  what each means; the answer goes back to the waiting turn. A secret, free text or options
  that read the same get no card and no answer.
- A request for more access for the turn (`item/permissions/requestApproval`: the network,
  folders) is an approval card; Allow grants what was asked, Deny nothing.
- An MCP server's form is declined instead of refused as an unknown request.
- The context size of a chat is reported (the latest model call's prompt).
- Bosun needs Codex 0.153.0 or newer (was 0.40.0): Settings › Agents says so for an older one.

Tests: `m44_codex_workers.rs` (a worker starts past Codex's screens, its requests are cards,
rules decide, the report and usage; one shot), `m15_codex.rs` (questions, access, forms,
skills), unit tests for the hook table, the arguments and the session-log reader. The
stand-in Codex runs hooks the way Codex does: only trusted ones, through a shell, the event
on stdin. Real Codex, run once each (`cargo test -p bosund --test smoke_real -- --ignored
codex_`): `codex_round_trips_pong`, `codex_runs_a_library_skill_it_loads_itself`,
`codex_worker_asks_through_a_card_and_reports_back` (the card was "wants to run a command:
curl -sI https://example.com"; allowed, the worker finished and its tokens were recorded).

`pnpm check` passes. The full e2e ran twice on a busy Mac (load 20 to 50 from other apps): 78
passed each time and a different two or three specs timed out each time (faces, library; then
layout, projects, servers); every one of them passes when run with one or two workers.
`agents.spec.ts` now checks that Codex has no Preview tag and Antigravity keeps its own.

Not done, and said so:
- The block list still reaches Codex only where it asks (a request to leave its sandbox). What
  it does inside its sandbox is not checked tool by tool, in chats or workers.
- A Codex worker uses this computer's own Codex sign-in, as a Claude Code worker uses Claude
  Code's: not an API-key account of its manager.
- A question in a Codex worker's terminal has no card (Codex asks none in its default mode).
- Not run for real: a Codex worker inside a sandbox or a VM with the new hooks, one shot
  through Bosun (the stand-in covers it; `codex exec` with the hooks was run by hand), and
  Codex 0.179 end to end (its `hooks/list`, trust flag and protocol types were checked).

## The whole check on Linux, before the first CI run (2026-12-20)
No GitHub workflow has run yet (CI runs on pull requests and by hand; the release workflow on a
tag). So the Linux half of CI was run here: `pnpm check` in the packaging container (Debian 12,
arm64) as an ordinary user with `zip` installed, as a GitHub runner has. It passes, and the Rust
tests pass a second time. What it found:
- **A limit wait looped when the daemon stopped.** Stopping the daemon ended the wait for a
  usage limit as if the limit had reset, so the turn started the agent again, hit the limit,
  and went round until the process was gone; the card closed as "resumed", so the next start
  could not say what the turn had waited for. Now the turn ends with the same line the next
  start writes ("Interrupted: the daemon stopped while this waited for the usage limit…").
- **A pasted sign-in code could be lost.** `claude setup-token` prints the token and exits; when
  the exit was seen before the last of its screen was read, the token was missed and the card
  said the sign-in failed. The screen is now read until the terminal closes (two seconds at most).
- The list of an agent's models was kept by program only, so one program standing in for two
  agents (the tests' stand-in for Pi and Antigravity) could answer with the other's list. Kept
  by agent and program now.
- A Linux-only clippy lint in `pane.rs`; a test that made its bad tarball with BSD tar's `-s`
  (GNU tar reads that as another option) now makes it with Python.
- Both workflows pass `actionlint`. The patched `msb` in `third_party/microsandbox/dist` matches
  the pin in `vm.rs`, so `build.sh publish` uploads it without a rebuild.
- Not run as root: a test that takes write permission from a folder means nothing to root.

The end-to-end run on a busy Mac then found two more, in the app:
- **A starting daemon had ten seconds.** A demo daemon seeds its data before it answers (7 s
  with six starting at once), so demo mode could open on "The demo daemon did not start". The
  app now waits thirty seconds while the daemon is alive, three once it has gone.
- **An older answer could stay on screen.** Two change signals close together started two reads
  of the same topic; answered out of order, the older list won (a sign-in menu without the
  sign-in just added). One read of a topic at a time now, and a signal during a read asks for
  one more after it.
- `pnpm check` passes on macOS and Linux; the full e2e passes twice in a row (83 passed).

And the x64 package, tried for the first time (an x64 container on this Mac, emulated):
- **The `.deb` did not ask for the sound library.** On a lean install the app would not start
  (`libasound.so.2` missing). The package now needs `libasound2t64 | libasound2` (the new name
  first: on Ubuntu 24.04 a bare `libasound2` is met by an OSS stand-in) and `libgbm1`. Checked by
  dry run on Ubuntu 24.04 and Debian 12, and a lean Ubuntu 24.04 install has every library.
- The packaged-app test passes on the x64 `.deb` (installed in Debian 12 x64) and again on arm64.

## Launch phases 6, 8 and 9: Linux desktop, the install count, reports, the launch pieces (2026-12-20)
**Linux desktop (phase 6).** Looked at on a real Ubuntu 26.04 desktop (arm64, GNOME on Wayland),
with the `.deb` built here.
- **Vault key in the desktop's keyring.** On Linux the vault's key now goes to the Secret
  Service (GNOME Keyring, KWallet) when there is one, as it goes to the Keychain on macOS; with
  none (a server, a desktop without a default keyring) it stays the 0600 key file. A home that
  already has a key file keeps it. Once the key is in the keyring a marker says so, and a
  keyring that is then locked or has lost the key refuses the vault with the reason instead of
  quietly making a new key. Pure Rust (`secret-service`), so the static builds stay static.
- **Cookie import on Linux.** Chrome, Chromium, Brave, Edge and Vivaldi profiles are found in
  `~/.config`, the Chromium snap and Flatpak folders. Values sealed with the keyring's
  "Safe Storage" password (`v11`) and with the fixed one a browser uses without a keyring
  (`v10`) both open. Run for real: Chromium 159 (snap) on Ubuntu, a cookie of each kind imported
  into the vault.
- **Simulators.** iOS is not offered off a Mac (a new `absent` state hides its cards and the
  agent's tool says "not on this computer"); Android looks in `~/Android/Sdk` too and says how
  to get an emulator when there is none.
- **Words and keys.** "this Mac" is "this computer" everywhere (the app runs on both); key hints
  read Ctrl, Shift, Alt and Enter off a Mac.
- **The window.** The desktop's own title bar, the menu bar hidden until Alt, no gap for the
  traffic lights. No tray icon: the daemon keeps working when the window is closed, and the
  app's icon opens it again.
- **Names and icon.** The package is `bosun` (it was `desktop`, from the workspace's name), the
  app's data folder is `Bosun` (it was `desktop`; an old folder's files are moved over once,
  seen working on Ubuntu), the window is tied to its launcher entry (`desktopName`), and the
  icon ships in the sizes an icon theme has (16 to 512 px): the lone 1024 px picture landed in a
  folder no desktop reads, so the dock showed a gear.
- **Start at login** on Ubuntu: the button wrote and enabled the systemd user service, and the
  service started the daemon with the app closed (`host.info` answered).
- Not done: Fedora and x86_64 were not looked at on a real desktop (the x64 packages are built
  and their daemon is static); KWallet was not run, only GNOME Keyring.

**The install count (phase 8).** Once a day the app posts to `bosun.sudolabs.nz/api/count`: a
random id made on the computer, the version, the OS and the chip. Nothing else.
- Settings › General › "Count this install" shows the exact values and turns it off; off throws
  the id away. The first count waits ten minutes after start. The first run says so in one line.
- A development build, the tests and a daemon on a server send nothing.
- The endpoint is in the launch page's server (`apps/landing/server.mjs`): one row per id and
  day, anything beyond the four fields refused, no address stored, a per-client limit. `/admin`
  shows installs in use today, in 7 and in 30 days, by version and system.
  **Owner step:** deploy the launch page (`apps/landing/deploy.sh`); until then the app's
  request gets a 404 and is tried again the next day.

**Problem reports (phase 8).** Nothing is sent by itself. "Report this" (on the "could not start
its daemon" screen, after the window crashed and came back, and in Settings › General) drafts
an issue: version, system, what happened, the last 40 lines of the daemon log with home
folders, addresses, emails, keys and tokens taken out. The owner reads and edits it, and
"Open on GitHub" opens it in the browser as a new issue. Crash dumps stay on the computer.
A window that stops by itself is started again (once per 30 s at most) and says so.

**Launch pieces (phase 9).**
- "Beta" tag in the list's footer and on the welcome step; the version row and About already
  said beta. Codex (until it was finished, see "Codex, finished") and Antigravity carry a "Preview" tag in Settings › Agents with what is
  missing. Settings › General has About (licence, Source, Privacy).
- README rewritten for a first visitor: what it is, install on macOS (with the steps for the
  unsigned build) and Linux, a server, privacy, build from source, contributing.
  `docs/PRIVACY.md` lists everything that leaves a computer.
- Issue templates: bug (the fields the app's report fills), idea, and a pointer to private
  security reports.
- The launch page has a second face: with `LAUNCHED=1` it shows "Download the beta" (the
  releases page) in place of the sign-up form.
- **Owner steps, in order:** make the repo public; `sh third_party/microsandbox/build.sh publish`;
  push the tag `v0.1.0-beta.1` (CI builds a draft release); check the files; publish the
  release; set `LAUNCHED=1` for the launch page and deploy it.

- Tests: `vault` (the key goes to a keyring and stays where it is; a real-keyring smoke test
  under `BOSUN_SMOKE_KEYRING=1`, passed on GNOME Keyring), `cookies` (both Linux formats),
  `apps/desktop` unit tests for the count, the report (redaction, the draft, the address) and
  the key hints, `e2e/report.spec.ts` (the count arrives once with four fields and the switch
  turns it off; a report is drafted, edited and opened), the launch page's tests (the count
  endpoint, the launched face). The Linux arm64 package was rebuilt and its packaged test passes.

## Launch phase 5: the VM pieces (2026-12-20)
- **The runtime is installed by Bosun itself, checked.** "Set up" no longer pipes microsandbox's
  install script into a shell. It downloads the pinned release (`0.9.0-rc.2`) for this machine
  from microsandbox's GitHub release, checks its SHA-256 against the one in the source, unpacks
  it into a scratch folder and takes only `msb` and the firmware into `~/.microsandbox`. A wrong
  checksum installs nothing and leaves nothing behind.
- **Our patched `msb`** (gives a VM's freed memory back to the machine; `third_party/microsandbox`
  has the patch, the build script and the licence) is fetched from Bosun's own release
  `microsandbox-0.9.0-rc.2-bosun.1`, checked the same way, and put in place of the stock one
  (kept as `msb.stock`). Apple silicon only: the leak it fixes is in the macOS backend. If that
  download fails the stock runtime stays and a line in the log says so.
  **Owner step:** the release does not exist yet. `sh third_party/microsandbox/build.sh publish`
  makes it (the repo must be public for others to download it). Until then Set up installs stock.
  Upstream issue #1938 is still open; when it ships, drop the patch and the second download.
- **Browser tabs are kept across restarts.** The app's browser pane: the app remembers each
  agent's tabs (address and title, not for the demo or a trial) and the daemon keeps the front
  page per agent in its database, so after a restart the pane opens on the same page with the
  other tabs beside it; those load when clicked. Addresses are checked again when restored, and
  one that may no longer open is dropped. A computer's Chromium starts with its last session
  when it has one. Fixed on the way: a tab no longer in front could overwrite the page the
  daemon held for the pane.
- **A sign-in that is about to end says so.** A walled Claude Code agent runs on a one-year setup
  token. Bosun now notes when a token was made (one from before counts from today). From 14
  days before its end, the next turn of an agent on it leaves a card in that chat: "Sign-in ends
  soon… ends in 9 days", with "Sign in again" (the same one step as after a sign-out: open the
  page, paste the code) and "Not now". One card per token at a time; left alone or put off, it
  comes back three days later. A new token closes the other cards and starts a new year.
- **KVM on real Linux**: on Ubuntu 26.04 arm64 with `/dev/kvm`, the daemon's own Set up
  (`host.vm_setup`) installed the pinned runtime into `~/.microsandbox`, and the real-VM smoke
  test (`smoke_real_vm_runs_claude_code_inside`) made a VM, installed the agents in it and ran
  Claude Code inside up to Bosun's sign-in card (254 s, first run). The Linux machine was itself
  a VM on this Mac with nested virtualisation, so KVM was real but the hardware was not; x86_64
  was not run.
- Tests: `vm_setup` (a stand-in release: wrong checksum refused, a bad patched build keeps
  stock, a good one lays out `msb`, `msb.stock` and the firmware links;
  `BOSUN_SMOKE_REAL_INSTALL=1` fetches the real pins: passed on macOS arm64 and Ubuntu 26.04
  arm64), `pane` (a page is shown again after a restart), `e2e/browser-tabs.spec.ts`,
  `isolation` (`a_sign_in_near_its_end_is_renewed_from_a_card`, on a clock the test moves), a
  card unit test. The real-Docker desktop test (`m8_computers`, ignored by default) had been
  broken since the browser stopped opening `data:` pages; it now serves its pages over http and
  passes, with the tab restore in it.

## Launch phase 4: source control with a remote, and conflicts (done 2026-12-20)
- Source control gained a row under the branch: what it follows and how far apart they are
  ("origin/main · 1 behind, 1 ahead"), with Fetch, Pull and Push. Pull asks "merge or rebase?"
  only when both sides have new commits; Push asks first.
- **Merge or rebase a branch**: the merge button beside the branch picks another branch (local or
  a remote's), then "Merge in" or "Rebase onto it"; the same two are in the right-click menu of a
  commit that a branch ends on.
- **Conflicts**: when git stops, a box says what is under way ("Rebasing main onto origin/main
  (commit 2 of 3)", "Merging feature into main") and how many files are in conflict, with
  Continue and "Cancel the merge" (asks first). The files sit in their own "In conflict" list:
  each opens in the diff, is marked as resolved with one click, or takes one side whole from its
  menu, named by branch. The commit box, the sync row and the branch switch are away until it ends.
- Edits not committed are kept through a pull, merge or rebase. A fetch or pull that gets no
  answer is given up after two minutes.
- Daemon: `git.fetch`, `git.pull`, `git.merge`, `git.rebase`, `git.resolve`, `git.op.continue`,
  `git.op.abort`; `git.status` carries `op`. Not for limited devices.
- The other two items of the phase were already there: the routine form (presets, cron, once,
  webhook, GitHub, watch; `RoutineForm.vue`) and the repo fence switch (project Settings, "Keep
  workers inside this project").
- Tests, on temp repos only: `m13_git.rs` (`fetch_pull_merge_rebase_and_conflicts_settled_or_given_up`),
  `source-sync.spec.ts`. Screenshots: `source-conflict-*`.
- Known: rebasing onto a branch that was merged in before flattens that merge (git's own
  behaviour); the app does not warn.

## Launch phase 3: onboarding (done 2026-12-20)
- **First run** (`FirstRun.vue`), shown until it is finished or skipped: what Bosun is; what runs
  the agents (Claude Code, OpenRouter, or a model on this computer), with install and sign-in on
  the same screen; the first agent (the main agent, or a project folder); where it works (this
  computer, a sandbox, a VM, with the reason when a level can't run here, and a note on servers).
  It ends in the new agent's chat, which says hello.
- New agents and projects can start walled: `bot.create` and `project.add` take `isolation`
  (`""`, `sandboxed`, `vm`); a level this machine can't run is refused before anything is made.
- **Before the first message**: a chat whose agent is missing, too old or signed out shows a card
  above the message box with the one next step (install, update, sign in), the same step as in
  Settings > Agents (`AgentStep.vue`, `lib/agentSteps.ts`).
- **Empty states**: the screen with no agents says what agents and projects are and has "Show
  the setup steps".
- **Try the first run** (Settings > General, and `pnpm dev:fresh`, `BOSUN_FRESH=missing|signin|ready`):
  a throwaway daemon on `<home>/trial` with a stand-in Claude Code that starts missing, signed out
  or ready. Installing only puts the stand-in in place; nothing real is installed, signed in to
  or billed; OpenRouter's sign-in is off there. A bar at the top says it is a trial; "Leave"
  returns to the owner's data, untouched.
- Tests: `onboarding.spec.ts` (trial from a fresh start; trial from Settings and back; a real
  first run with Claude Code missing, an OpenRouter sign-in, a project with a typed model, then the
  fix-it card), `m2_agents.rs` (trial, isolation at creation). Screenshots: `first-run-*`,
  `chat-agent-not-ready-*`.
- Not covered by a test: the local-models branch of the first run (a trial has no local models;
  the page it embeds is tested in `localmodels.spec.ts`).

## Launch phase 2: packaging, releases, updates (2026-12-20)
- `node scripts/package.mjs [--arch arm64|x64]` builds the daemon and the app and packs them with
  electron-builder: macOS `.dmg` and `.zip` (arm64), Linux `.AppImage` and `.deb` (x64, arm64),
  and `bosund-<version>-<os>-<arch>.tar.gz` (the daemon and CLI by themselves, for servers).
  Linux binaries are static (musl, through `cargo zigbuild`), so they run on any distro.
  `sh scripts/package-linux.sh <arch> [test]` does the Linux build in Docker from a Mac.
- The app carries `bosund`, `bosun` and the demo's stand-in agent in its resources and starts its
  own daemon; `packaged.spec.ts` (`BOSUN_PACKAGED=<path to the binary>`) checks that on the packed
  app. Run on macOS arm64 and on Linux arm64 (in a container, under Xvfb).
- **Updates** (`main/updates.ts`): the app checks GitHub Releases at start and every 6 hours.
  An AppImage, and a macOS build signed with a Developer ID, fetch and install the update
  themselves; the ad-hoc signed macOS build and a `.deb` say "Version X is out" with a Download
  button. After an update the app stops the older daemon and starts its own (`updates.spec.ts`).
- **Servers**: a packaged app installs a server's daemon from the same version's release
  (`bosund-<version>-linux-<arch>.tar.gz`, checked against `SHA256SUMS`), not from a source
  tree; its Docker image is built from those binaries. Settings > Servers offers "Update" on a
  server older than this app.
- **Start at login**: launchd on macOS, a `systemd --user` service (or an autostart entry) on Linux.
- macOS builds are ad-hoc signed until there is a Developer ID; with `CSC_LINK` and the Apple
  secrets set, the same build signs with the hardened runtime and notarizes.
- `.github/workflows/release.yml` (on a `v*` tag: macOS arm64, Linux x64 and arm64, a draft
  release with the files and `SHA256SUMS`) and `ci.yml` (`pnpm check` on macOS and Ubuntu).
- **Not run yet**: the two workflows on GitHub; the packed app on a clean macOS account and a
  real Linux desktop; an AppImage updating itself from one release to the next (needs two
  published releases).

## Antigravity as an agent (2026-12-20)
- New agent **Antigravity**: Google's `agy` CLI through `agy acp` (the Agent Client Protocol),
  learned from Rakazo's `antigravity-agent.ts`. It runs on this computer's own Google sign-in, so
  a free, Google AI Pro or AI Ultra plan pays (a Gemini API key or Vertex set in agy's own
  settings also work). Accounts shows it with Install (Google's installer, `~/.local/bin/agy`),
  Update (`agy update`) and Sign in (`agy login`, which opens Google in the browser).
- A turn opens or resumes agy's session with Bosun's MCP server and the agent's others, appends
  Bosun's instructions (`_meta.antigravity.systemPrompt.append`) and sets the exact model,
  thinking level and mode. Auto approval is agy's Auto mode. What agy asks becomes a card, named
  `shell`/`edit` like Codex's, so one rule covers both. Text, tool steps, context size and usage
  (cached tokens apart) come back as with the other agents. A quota error waits for the limit.
- Models come from `agy models`. Thinking levels: none, low, medium, high, xhigh (agy's
  Extra), max.
- Gaps: on the host only (Sandboxed and VM are refused with what to do, because agy keeps its
  sign-in in the system keyring); no workers; one sign-in per computer (no second Antigravity
  account); no Gemini API key through Bosun's proxy. Tested against a fake `agy acp`
  (`tests/m43_antigravity.rs`); the real run is `cargo test -p bosund --test smoke_real
  antigravity -- --ignored` after `agy login`.

## Demo: a calm Product section for screenshots (2026-12-20)
- The demo opens on a new **Product** section: six agents in three folders (Engineering: Forge,
  Pipeline; Design & Support: Pixel, Echo; Growth & Research: Beacon, Compass) and a Release room
  group. Every chat there ends in finished work: merged PRs with green checks, a clean rollout,
  charts, tables, diffs, answered decisions. Scout's Vercel login is now answered, so fewer agents
  wait on Maya.
- Sidebar previews show plain words (no `**` or backticks). Chart axes shorten big numbers
  (12.5k) and line charts keep their first and last labels inside the frame.
- Pictures: `docs/screenshots/showcase-*-{dark,light}.png`. `DEMO_SHOTS=<dir> npx playwright test
  e2e/demo.spec.ts` takes them again.

## Launch phase 1: security (done 2026-12-20)
- Sandboxed agents have an agent folder of their own, `~/.bosun/bots/<id>/agent/<claude|codex|pi>`
  (`CLAUDE_CONFIG_DIR`, `CODEX_HOME`). The owner's `~/.claude`, `~/.codex`, `~/.pi`, a custom
  `CLAUDE_CONFIG_DIR` and `~/.claude.json` (and its backups) are hidden: no shell snapshots,
  settings, memory or transcripts that the owner's own sessions load can be written, none read.
  Only programs some installs keep there (`~/.claude/local`, `~/.pi/agent/bin`) stay readable.
- Claude Code signs in there with a setup token (a year) Bosun keeps, sealed: the machine's own
  one (as VMs use) or one per Bosun-made sign-in. A signed-out run shows "Sign in again", which
  runs `claude setup-token` on this machine (outside the sandbox; nothing of the agent's folder
  is read by it). Codex signs in with its device login into a fresh folder whose `auth.json` is
  then moved in. Pi in a sandbox needs an API account.
- The token reaches Claude Code on file descriptor 3 (`CLAUDE_CODE_OAUTH_TOKEN_FILE_DESCRIPTOR`):
  a 0600 file in the run's scratch folder that a small shell opens and removes before Claude
  Code starts. It is in no environment or argument list.
- macOS: a sandboxed run's tokens (turn token on `/mcp`, `/proxy`, `/mcp-ext`; a worker's hook
  token; its network gate) are taken only from a process in that run's own sandbox. Seatbelt
  can't stop one process reading another's environment (tried `process-info*`, `sysctl-read`),
  so Bosun asks the kernel which process holds the connection (libproc) and whether that
  process's sandbox may read the run's mark file (`sandbox_check`). A VM's tokens are refused
  from any sandboxed process. Linux runs have their own PID and network namespaces already.
- The project setup script runs inside the worker's wall (sandbox or VM): it runs what the
  branch says, which the agent may have written.
- Streamed text holds back an end that could be the start of a secret the vault handed out,
  until the next piece shows it isn't (or it is redacted).
- Tests: `isolation` (own agent folder, sign-in card and fd token, a turn's token refused from
  outside its sandbox, setup script walled), `callers` (socket lookup, own vs other sandbox),
  `vault::a_secret_split_across_pieces_is_held_back`.

Second round, from three reviews (agents and isolation, secrets and connectors, daemon and app):
- Links an agent plants never carry the wall or the daemon's writes: before a sandboxed run,
  every link in the folders Bosun made where the agent can write (its bot folder, agent folder,
  work folder, the project's `.bosun` memory) is removed and those folders are pinned for the
  run. The daemon's own writes there (memory, journal, chat summaries, archive, `.gitignore`,
  skills layout, the agent's `.claude.json` trust, the Xcode config in the temp folder) go
  through `safefs`: links removed, files replaced by rename, appends with `O_NOFOLLOW`, reads
  refused through a link.
- A nested `.git` below the project (whose config the owner's own `git status` runs) can't be
  made by a sandboxed run on macOS (Seatbelt regex); on Linux a new one is moved aside
  (`.git-bosun-quarantine-…`) when the run ends. `.claude/settings.json`, `.mcp.json`,
  `.envrc`, `.vscode/{tasks,settings}.json` and `.git/modules` are locked.
- Package caches are each sandboxed bot's own (`bots/<id>/cache`: cargo, npm, pnpm, yarn, bun,
  go, gradle, maven, pip, uv, poetry, corepack, deno, Android, Electron, Cypress, CocoaPods). The
  owner's `~/.cargo`, `~/.npm`, `~/.gradle`, `~/.cache` are no longer writable;
  `~/Library/Caches` is, except the caches holding programs (Playwright, pip, Homebrew…).
  `~/.microsandbox` is hidden.
- VM runs: keys and the Claude token go to the guest in a one-time 0600 file in the VM's state
  folder (read and removed inside before the program starts), not through `msb`'s environment.
- A remembered good caller is tied to the process holding the connection; worker hook tokens
  work only while that worker's program runs.
- Vault: the bot browser opens only http(s) (no `javascript:` in a page with a filled password);
  `http_request` refuses `Host`, proxy, framing and auth headers, redacts the whole body before
  cutting it, and hides URL-, JSON- and base64-encoded copies; cookies keep host-only and path.
  An API account's key is used only on its own site, and proxy paths can't climb out (`..`).
- Connectors: discovery from a public server never reaches private addresses (issuer, metadata,
  token address, redirects).
- Daemon: `~/.bosun` is 0700 and its database 0600; peer tokens are sealed with the vault key;
  a held cross-server change is kept on the server under a one-time id (`manage.remote_run`
  takes only that); only this Mac reads its browsers' cookies.
- App: a pane session per host; another machine's host can't point the pane at this computer's
  own servers (only ones the owner opened) and can't script or capture them; pictures in chat
  text show as links, never load by themselves.
- Tests: `isolation::links_nested_repos_and_shared_caches_dont_widen_the_wall`, `safefs`,
  `vm::with_a_state_folder_no_value_is_in_msbs_environment`, `cdp::address_tests`,
  `vault::vault_requests_keep_their_shape`, peers (sealed, 0700, forged change refused),
  `markdown.test.ts`. Linux: the `isolation` tests and the lib wall tests pass for real on an
  Ubuntu 26.04 VM (arm64; AppArmor's user-namespace limit on, Ubuntu's own `bwrap` profile lets
  bubblewrap through). VMPal's Agent OS VM is a container that can't make user namespaces, so
  the sandbox tests skip themselves there.
- Left as known: Host agents can read everything the owner can (the vault key file on Linux
  too); a command MCP server's variables are readable by its agent; Xcode's DerivedData stays
  shared. Devices still talk over plain `ws://`: safe on loopback and Tailscale, warned elsewhere.

Device roles (2026-12-20): each paired device records the device whose link added it ("added by"
in Settings › Devices); revoking a device, or a device leaving, revokes the ones it added. Each
device has a Full control switch (on when paired, only this Mac turns it off). Off, it may chat,
answer cards, use the to-do list, upload files and read; it can't open terminals, run commands,
change projects, agents, tools, rules, settings or the vault, or pair devices (`rpc::LIMITED`).
Turning it off closes its connections; a link it made earlier stops working. A pairing link to
an address that isn't loopback or Tailscale (IP or `*.ts.net`) comes with a warning, in the app
and the CLI. Tests: `m15_devices` (who added whom, cascade, limited methods, local-only switch,
warning).

Third round (2026-12-20), the plan's last read-through before launch: two fresh reviews (daemon
RPC, devices, peers, routes, the newest harness; vault, connectors, files, the Electron shell and
what the app draws). Everything found is fixed, with a test that failed before:
- A watch routine runs a command (or reads a file) on the computer itself. An agent adding one
  is asked with a card whatever its approval mode; before, an agent on "never ask" behind a wall
  got a host command that way. The same for a walled agent starting a run command: it asks every
  time, and the card says it runs outside the sandbox (`pane` test).
- A limited device finds no other road to full control: the cross-server change calls
  (`manage.remote`, `manage.remote_run`) are not on its list; it answers a card with yes or no
  once, never "always" or "never" (a rule), a budget raise, or a card about Bosun itself, the
  vault or folder trust; its messages are not the owner's word to the main agent (what the main
  agent would do unasked becomes a card, and stays so when the message is sent or queued
  again); it attaches only files it uploaded. Taking Full control from a device takes it from
  the devices it added (`m15_devices`).
- A host run's token (and a host worker's hook token) is never taken from a sandboxed process:
  on macOS a walled agent can read another process's environment and arguments
  (`isolation::a_host_turns_token_is_refused_from_a_sandboxed_process`).
- Codex and Antigravity take no block list, so a turn without tools (the memory tidy) and an
  agent set to workers only are held to it where they ask (`ask_permission`).
- The browser pane shows web pages only: a host on another machine could point it at
  `file://` and have the page's text sent back. The page's own check, a stop in the main
  process and a refused `file:` scheme in every pane session all say no. Another machine's host
  also no longer reaches this computer's servers through a public name that resolves here.
- A walled agent's own pages (a project file, its dev server) in the owner's pane load, frame,
  fetch, redirect and go to nothing but themselves, so a page it wrote is no road around its
  wall; the owner still goes anywhere from the address bar. Of a page an agent wrote, only its
  own frames are read back to it (`pane-wall.spec.ts`).
- `chat_block` takes a table, chart, diff, PR, picture or text and nothing else: an agent could
  draw a real-looking "signed out, open this page" or budget card. A walled agent's picture is
  a file, not an https address the app would fetch by itself; a diagram that names a picture to
  load stays as its source (`chat_images`, `markdown.test.ts`).
- A sign-in address is read as a browser reads it (`https://evil\.claude.ai` is evil's).
  Connector discovery: the sign-up address gets the token address's rule, and a public server's
  redirect is followed to https on public addresses only, names that resolve privately included.
- A save from the Files editor never goes through a link or out of the project, even when the
  file or its folder is swapped for a link as it is saved (`safefs::write_in_place`).
- Read and found sound: tokens and pairing, the limited gate before every method, local-only
  methods, `/term`, `/screen`, `/files`, the OAuth callbacks, peers, the proxy, the vault
  (sealing, `http_request`, redaction), cookie import, uploads and avatars, the app's IPC and
  navigation guards, what the app draws (one `innerHTML`, behind DOMPurify), and the logs (no
  token, header or body in any).
- Left as known, besides the list above: a webhook's signed body can be sent again by whoever
  captured it (put it behind https; "remember items" drops repeats); another user account on the
  same Mac can read a host Codex run's address from its arguments; connector discovery checks a
  name's addresses a moment before it calls, not at the call.

## Bug pass (2026-12-19)
Three read-through reviews (daemon core, daemon edges, app); fixed:
- App: the window can't be navigated away (a dropped link or page script), and the main process
  answers only the app's own page. A full refresh no longer stops at the first failed read. Scrolling
  up keeps loading older messages after a failed load, and two loads at once no longer duplicate
  rows. Find no longer jumps back to the last match on every streamed frame. What is typed and
  attached stays with its chat (an attachment no longer follows you to another host). A file read
  can't land in another project's tab. A missing picture is asked for again. The budget section no
  longer piles up listeners. A daemon that refuses the app or never answers shows an error with
  Restart instead of a blank window. The client asks a quiet connection whether it is still there
  and closes a half-open one. Escape that closes a dialog no longer also closes the diff behind it.
- Daemon: git runs with `core.fsmonitor=false` and `protocol.ext.allow=never`, and with no hooks for
  worktrees Bosun makes. Files copied into a worktree never follow a link. Vault values used for MCP
  env and headers are redacted, and so are tool steps. Renaming a clashing MCP server no longer
  takes another server's vault entry. Connectors: a sign-in can't be shared by two items, one
  replaced is dropped, a fresh sign-in can't be overwritten by a refresh in flight, calls with a good
  token don't wait on another connector's refresh, discovery only calls allowed addresses and keeps
  `resource` to the server's own site, and a server URL with a query keeps it. Android deep links
  and app ids are quoted for the device shell. `bosun watch` exits when the daemon goes away. A
  local model app started by Bosun is reaped.
- Not fixed in that pass: the project setup script ran unsandboxed; secrets split across two
  streamed chunks showed live. Both closed in "Launch phase 1" above.

## Isolation gaps closed (2026-12-19)
- Git: every git the daemon runs on this machine takes away the programs a repo's own config names
  (`.git/config`, `config.worktree` and what they include): filters, merge drivers, credential
  helpers, gpg programs, `core.askPass`, a remote's upload or receive pack, trailer commands. The
  owner's own value (global or system) is kept, and so is Git LFS's standard filter. Diffs, shown
  commits and logs run with `--no-ext-diff --no-textconv`; submodules are not checked for edits
  (`diff.ignoreSubmodules=dirty`), which would run git with the submodule's settings.
- Git: a worktree whose `.git` file (or `commondir`) leads anywhere but the project's own `.git`
  is refused before any git runs there (Source control, Overview, a worker's files).
- VM: a repository's `.git` is a mount of its own (it can't be moved away and replaced), with
  `hooks` and `config` read only. Existing VMs are rebuilt once (about a minute). An agent's
  `git push -u` in a VM can't record its upstream.
- Sandboxed: `.git` can't be moved or replaced (it could, on macOS, before); a worktree's links
  (`commondir`, `gitdir`) and `config.worktree` are locked. `~/.claude.json` and an account's
  `.claude.json` are locked (Claude Code was checked to start with it read-only), and so are Pi's
  settings, models, MCP servers, extensions, skills, prompts, themes and its own program (`bin`,
  `install`), an npm install of Claude Code (`local`), and more of Codex's (hooks, rules, prompts,
  skills). On Linux what is to be locked but missing is made first, empty, so it can be.
- Sandboxed: a run on a Bosun-made account reads and writes that account's own folder (it was
  hidden with the rest of Bosun's); the lock list follows the harness whose folder it is.
- Network gate: each gate has a token, sent as the proxy's password (`http://bosun:TOKEN@…`) and
  checked in `Proxy-Authorization`; without it, 407. curl, Bun (Claude Code), Node, git, npm and
  reqwest (Codex) all send it. Plain `http://` goes on with `Connection: close` and the `Host` the
  gate checked; another `Host` is refused. Linux relay sockets are in `~/.bosun/net/<run>` (0700),
  hidden from other sandboxes, not in `/tmp`.
- macOS: `open` and Apple events can't start a program outside the sandbox: `lsopen`,
  `appleevent-send` and the LaunchServices and Apple-event Mach services are denied (xcodebuild,
  simctl, swift, node and the keychain still work). `osascript` aimed at an app now waits instead
  of answering. launchd already refused sandboxed jobs.
- VM set-up: every `msb` step has a limit (60 s, `create` 10 min, installs 15 min) and is killed
  when given up; one set-up at a time per VM (only `msb create` waits for other VMs).
- Worker scratch folders (`~/.bosun/run/wrk_*`) are removed when the worker ends, and at start.
- Tests: `git::tests` (overrides, a repo whose config names programs, worktree links),
  `egress::tests` (token, Host, `Connection: close`), `isolation::tests` (pins, `.claude.json`,
  `open` and `osascript`, account folders, placeholders), `vm::tests` (mounts, limits, locks),
  `tests/isolation.rs` (a sandboxed bot can't replace `.git`; reads its own account's sign-in;
  worker scratch removed). Linux (bubblewrap) ran in a Docker container.
- Closed in "Launch phase 1" above: a sandboxed agent writing its agent's folders, and reading
  another run's tokens on macOS.
## Chat look: text size, width, roomy lines (2026-12-18)
- Settings, Appearance, Chat: Text size (Small, Normal, Large, Larger), Chat width (Narrow, Normal,
  Wide, Full) and Roomy lines. They apply to the messages, the find and needs bars, the queue and the
  box you type in, on this device (kept in localStorage). ⌘+ and ⌘- still zoom the whole app.
- The chat's … menu no longer has "Open terminal here" (⌘` and the panel's shell buttons still do it);
  Clear chat has an eraser icon.

## Connectors (2026-12-18)
- Settings, Library: "MCP servers" is now "Connectors". Add shows a catalogue: 15 services that sign
  in with one click (Linear, Notion, Jira & Confluence, Sentry, Vercel, Supabase, Stripe, Canva,
  monday.com, Intercom, Zapier, Webflow, Wix, Cloudflare, Granola), GitHub with a personal token, and
  Hugging Face with no sign-in. The search box also searches the MCP Registry, or takes a server's URL.
- Connect opens the service's sign-in in the browser; the daemon takes the browser back at
  `/oauth/callback`, keeps the tokens sealed (`oauth_tokens`), adds the server to the library, tests
  it, and the page opens it to pick which agents use it. "Sign in again" on a connector redoes it.
- Agents still get only an address on the daemon (`/mcp-ext`); Bosun adds the token there, only for
  the site it was given for, and renews it. Deleting a connector drops its sign-in.
- RPC: `connector.catalog`, `connector.search`, `connector.connect`, `connector.finish`.
- Checked against the real services: each of the 15 registered Bosun and showed its own consent page
  (no account signed in). Not checked: a full sign-in with a real account.
- Tests: `m42_connectors` (fake OAuth server: discovery, registration, PKCE, callback, the token in
  the proxy, renewal on 401, site pinning, delete), `e2e/connectors.spec.ts`.

## Support Bosun (2026-12-18)
- The sidebar's Computers button (a monitor) is gone. Every agent's screen still opens from the palette ("Computers")
  and from "Open the screen large" on an agent's computer.
- A speech bubble before the heart, "Send feedback", opens a new issue on github.com/CyrisXD/bosun in the browser
  (`FEEDBACK_URL` in `lib/support.ts`). That repository is private: others can only file issues once it is public.
- A heart at the end of the sidebar's bottom icon row opens "Support Bosun": a few lines on why funding helps (one
  person builds and maintains Bosun) and a button per way to give, opened in the system browser: GitHub Sponsors,
  Buy Me a Coffee, Patreon, Ko-fi. The links are one constant, `SUPPORT_LINKS` in `apps/desktop/src/renderer/src/lib/support.ts`.
- Test: `e2e/support.spec.ts`; screenshot `docs/screenshots/support-dialog.png`.

## Bosun sets an agent's isolation (2026-12-18)
- `bot_create` and `bot_update` take `isolation` (host, sandboxed or vm). Before, Bosun had no way to set it: asked for
  a sandboxed and a VM tester, it made both on the host and only wrote "you run in a VM" into their instructions.
- A level this machine can't run is refused before any card or agent is made; if walling a new agent in fails, it is
  deleted again. Moving an agent to a weaker level always asks the owner with a card; a stronger one does not.
- Test: `m19_main::the_main_bot_sets_how_an_agent_is_walled_in`.

## All-together list: new sections stay, empty ones show (2026-12-18)
- The first save of the unsaved "All together" list applied the change twice (it read the on-screen copy that already
  held it), the save was refused, and the list fell back to the merge: a new section vanished. It now reads the merge.
- An unsaved merge counted as "never arranged" and hid empty sections, even ones this machine's own list keeps. Those
  now show.
- Merged section ids that clash between machines are now the same on every redraw (`<id>-<host>`), not random.
- Tests: `side.test.ts` (stable ids), `side-all.spec.ts` (empty sections show; a new section stays and is saved once).

## Simulator in each agent's panel; agents really use it (2026-12-18)

- **Panel mode, not a window.** The Devices view and its sidebar button are gone. Each agent's right
  panel has a Simulator mode (phone icon, ⌘7): the device that agent last used (else the owner's
  pick, which becomes the agent's), live, with taps, swipes, typing, Home, Back and Lock, and a
  picker plus Start / Shut down in the panel's top row. When the agent boots, reads or touches a
  device, the panel goes there (or the icon gets a dot), as the browser does. Hidden when the
  agent's Simulators tools are off. Taps are measured on the picture as drawn, so a narrow panel
  that letterboxes it still taps the right spot. Palette and Settings, Tools open it.
- **Found and fixed for real:** iOS taps and typing only worked while the app's view had started
  serve-sim's helper; an agent alone got "No serve-sim server running". The daemon now starts the
  helper itself, and again when it has gone away.
- **`sim_inspect`:** the screen as text from the accessibility tree (serve-sim `ax --refs` on iOS,
  `uiautomator dump` on Android): `@e3 button "Sign In" at 0.50,0.42`. `sim_act` taps by ref
  (`{"type":"tap","ref":"@e3"}`), opens URLs and deep links (`open`), and types any text (non-ASCII
  goes through serve-sim's paste on iOS). RPCs `sim.used` / `sim.use`; signal `sim:<botId>`.
- **Sandboxed agents build iOS and Android apps:** they may write Xcode's DerivedData, SwiftPM's,
  Gradle's wrapper/native/daemon folders and `~/.android`; on macOS they get `XCODE_XCCONFIG_FILE`
  with `OTHER_SWIFT_FLAGS = -disable-sandbox`, because Swift's macro plugins (SwiftUI's `@State`)
  cannot start their own sandbox inside Bosun's.
- **Checked for real on this Mac:** `BOSUN_SMOKE_REAL_SIM=1` (m22): setup installs serve-sim, a
  fake-harness agent boots a real iPhone simulator, opens Settings, reads the screen, taps
  "General" by ref and sees "About", types "wallpaper" into search, pastes " café", opens a URL,
  takes a screenshot. `BOSUN_SMOKE_XCODE=1` (isolation): a real `xcodebuild` of `apps/ios-native`
  for the simulator, walled as a sandboxed agent is, succeeds (and removes its DerivedData).
  Fake-based tests cover inspect, ref taps, open, paste, Android's dump, `sim.used`/`sim.use`; e2e
  `devices.spec.ts` drives the panel and the agent bringing it up.
- **Gaps:** Android was not run for real (its setup is 3 GB); a VM agent cannot build iOS apps
  (Linux) and its paths are not the Mac's, so `sim_install` from a VM needs the build copied out;
  a remote host's devices are screenshots only in the panel; SwiftPM's `swift build` (not
  `xcodebuild`) inside the sandbox still needs `--disable-sandbox` by hand.

## "Bot" is now "agent" in what people read (2026-12-18)

- The app, the daemon's messages, the CLI's help and the bots' own prompts and tool descriptions say
  "agent" for what Bosun runs. Default section "Bots" is "Agents" for new layouts (stored layouts keep
  their names). The CLI command is `bosun agents` (`bosun bots` still works).
- What "agent" used to mean, the program a bot runs on (Claude Code, Codex, Pi), is now "harness"
  everywhere: the panel's Harness fold, the run picker, Default harness, Worker harness, Harnesses.
- Code names stay: `bot_*` tools and params, `bot.*` RPC, `data-testid`s, tables, `bot:<id>` keys.
- Checked: `pnpm check`, full e2e.

## Bot list: by machine or all together (2026-12-18)
- Settings › General › **Bot list**: *By machine* (each machine's sections under its name, as
  before) or *All together*: one set of sections with every machine's bots, arranged by drag and
  drop as one list; each row shows its machine. Kept on this computer's daemon
  (`side.get_all` / `side.set_all`, rows `bot:<host id>/<bot id>`), apart from each machine's
  own list, which it does not change. Never arranged, it starts as every machine's list merged:
  sections and folders of the same name become one, and rows keep their places.
- Tests: `e2e/side-all.spec.ts` (two machines, both automations in one section, a bot of the
  other machine dragged into it and kept there), `side.test.ts` (the merge), `side.rs` (row keys).
- Gaps: phones still show each machine's own list; the choice is this desktop's.

## Browser pane: a phone when narrow (2026-12-18)
- Pages already reflowed with the panel (the page's width is the pane's). Sites that pick their
  layout by the device (user agent, client hints) sent desktop pages squeezed into the pane.
  Under 640 px the pane is now Chrome on Android to sites: its user agent, and `Sec-CH-UA-Mobile:
  ?1` / `Sec-CH-UA-Platform: "Android"` set by the main process. A new page starts at the Browser
  tab's width. When the owner lets go of the panel edge across 640 px, a site's page loads again
  if it does not fit (scrolls sideways) or is a phone page in a wide pane; a page on this machine
  (project file, dev server) is never reloaded by this.
- `e2e/pane-device.spec.ts` (a site that picks by device, behind `BOSUN_E2E_HOST_RULES`); checked
  by hand on Wikipedia (its mobile skin at 420 px). Gap: `navigator.userAgentData` in the page
  still says desktop.

## Owner's list, 2026-12-18
- **VM sign-in**: already done on 2026-12-15: every VM bot uses one Claude Code token from
  `claude setup-token` (valid a year, never refreshed), sealed with the vault key.
- **Right panel width**: one width for every mode again (`bosun.panelW`; the old per-mode widths
  start it from the Overview's), so switching modes never moves the chat.
- **Markdown in the browser pane**: a project's `.md` file opens as a formatted page (tables,
  task lists, code; its raw HTML shown as text; a CSP with no scripts); `?raw` gives the text.
- **Browser tabs**: "+" opens a new tab with the address ready; a strip of tabs shows from two.
  The host still knows one page per bot: the tab in front. A bot's tools act on it and a page a
  bot opens loads there; switching tabs tells the host. Closing the last tab closes the pane.
  An empty tab has no browser until it gets a page. Tabs are this app's own (not kept across
  restarts or seen by another app).
- **Who it can message** fold in a bot's Overview (Running), shown when the bot has "Messaging
  other bots": any bot, or ticked bots. Same `message_allow` as Settings › Tools.
- **Settings › Models**: Agents is now **Harnesses** (the agent cards plus Model providers:
  OpenRouter and API keys); **Local engines** (Ollama, LM Studio, Splash) is a page of its own.
- **VMs have Node**: the install adds Node 22 LTS (with npm and npx) from nodejs.org. A VM set up
  by the older script installs again on its next message (`agents-installed` holds a version).
  Real run: `smoke_real_vm_runs_claude_code_inside` passed in 72 s with the new script.
- **MCP servers in a VM** (`vm::mcp_in_vm`): a URL server on this machine is reached through the
  daemon's port (`/mcp-ext`); a command server starts inside only when its program is there
  (node, npx, npm, sh, git, curl, the agents, or a path in a shared folder); Desktop Commander
  (and any server named so) is left out, as it controls the owner's own computer. Claude Code in
  a VM runs with `--strict-mcp-config` and `ENABLE_CLAUDEAI_MCP_SERVERS=false`, so no claude.ai
  connectors either. What is left out is logged.
- **Pi in a VM**: no longer refused. Pi is installed with npm in the VM the first time a Pi bot
  runs there; its config's addresses point at the host name the VM uses; its agent dir is
  `/bosun-state/pi`. The npm package moved: it is now `@earendil-works/pi-coding-agent` (the old
  `@mariozechner/…` stopped at 0.73 and lacks the flags Bosun uses); the agent list follows.
- **Set up microsandbox**: when the runtime is all a VM lacks, "In its own computer" shows
  **Set up**, which runs microsandbox's own installer (`host.vm_setup`; `vm_setup` in
  `host.isolation`). `BOSUN_SMOKE_REAL_INSTALL=1 cargo test -p bosund --test vm_setup` runs the
  real installer into a temp folder: passed (6 s).
- **No values in `msb` arguments**: every variable a VM run gets goes as `-e NAME`, its value in
  `msb`'s own environment, so API keys and tokens never show in the process list.
- Test fix: `m21_localtools` failed when this Mac had under 35 GB free; the daemon takes a
  `free_disk` from tests.
- **Real runs in a VM on a local model** (Ollama, qwen2.5:0.5b; ignored tests in
  `tests/isolation.rs`, `smoke_real_vm_*_on_a_local_model`): Pi, Codex and Claude Code each
  answered from inside a real microsandbox VM (50–90 s each, a fresh VM). Fixed on the way:
  - Codex in a VM ignored an API or local account and called OpenAI: its `CODEX_HOME` (where
    Bosun writes the provider) is not in the VM. The provider now also goes as `-c` arguments
    (`codex_config_for`), which pass through the VM's address rewrite.
  - Pi asked a local model that cannot think to think (Ollama: "does not support thinking"). A
    local model whose server says it has no thinking is registered with `reasoning: false` and
    gets no effort.
- **Linux Sandboxed: the network is walled by the kernel now.** bubblewrap gives the run its own
  network (`--unshare-net`); `bosund net-relay` inside carries just the gate's port and the
  daemon's port to sockets the daemon serves (`netrelay.rs`), so a tool that ignores the proxy
  variables reaches nothing. Local URL MCP servers go through the daemon's `/mcp-ext`. A hidden
  folder is also read-only now (before, writes landed in a throwaway tmpfs). Checked for real:
  `tests/isolation.rs` (direct connect refused, private address blocked by the gate, Bosun's MCP
  tools listed, worker commits) passed in a Debian trixie container and as an ordinary user on a
  real Linux kernel (6.12, Debian trixie in a microsandbox VM) with the distribution's bubblewrap.
- A server the agent starts itself in a VM or Linux sandbox is walled in with it (and ends with
  its turn there). When `browser_open` of a local address fails for such a bot, it is told to
  add a run command (`run_add`, `run_start`), which runs on the owner's machine and opens in the
  pane.
- Gaps: browser tabs are not kept across restarts.

## Browser pane reads frames (2026-12-16)
- `browser_open` and `browser_read` also return the text of frames inside the page, each under its
  address, so a bot can read an embedded document such as a claude.ai artifact (it lives in a frame
  from another site). The app's main process reads each frame (`bosun:pane-frames`); the daemon asks
  for it with a new pane request kind, `frames`, tied to the checked site like `eval`. Frames on the
  owner's own computer are left out, as such a page is. An older app that has no `frames` gives the
  page's own text as before. Clicking and typing still reach only the top page.
- Tests: `tests/pane.rs` and `e2e/browser.spec.ts` (a frame from another port is read).

## Full model names in the model list (2026-12-15)
- Each row in the model list shows the whole id (wrapped when long) with its note underneath, so
  `openrouter/deepseek/…` models that differ only at the end can be told apart.

## Who does the work, and faster workers (2026-12-15)
- A project manager's Workers card has a three-way switch, "Who does the work": **Auto** (default:
  small changes itself, workers for larger or parallel work), **Model** (no worker tools at all) and
  **Workers** (every change goes to a worker; Edit, Write, MultiEdit and NotebookEdit are blocked for
  the manager only, never for its workers). Setting `work_mode`: `""`, `"self"`, `"workers"`.
- The manager's rules now say: brief a worker fully (goal, files, what is known, how to check), send
  follow-ups to the same worker with `worker_send`, and when it changes files itself, never commit,
  push, switch branches or stash in the owner's checkout. Managers still on the old default
  instructions ("never write code") move to the new ones on start; edited instructions are kept.
- A new worktree gets the main checkout's installed `node_modules` as copy-on-write clones (`cp -c`
  on macOS, `--reflink=auto` on Linux) when every lock file matches; the setup script still runs.
- Gaps: the clone was only tested on small folders here (Bosun's own 800 MB took about 5 s on APFS);
  only JavaScript packages are cloned (no `target/`, `.venv`); whether real models follow the Auto
  rule well is untested.

## Faster checks (2026-12-14, branch `test-speed`)
- `pnpm check` runs in about 46 s (was 2.5 to 8 min): Rust tests run under `cargo nextest` (install it with
  `cargo install cargo-nextest --locked`). The desktop e2e takes about 45 s with 6 workers (was 3.8 min).
- AGENTS.md: while building, run only the tests that apply; run the full check and e2e once, at the end.
- Fixed while making tests parallel: a pull request now shows its worker even when the worker started after
  the last `gh` call.
- Known flaky test: `composer.spec.ts` "a waiting message can be sent now…" (about 1 run in 8, the approval
  card shows as closed late). The retry covers it.

## Faster Rust tests (2026-12-14)
- `cargo nextest run --workspace --exclude bosun-proto`: about 15 s, all passing, 3 runs in a row (was 40 s,
  with 8 `servers` tests timing out under parallel load). The `servers` binary alone: 17 s to 4 s.
- Cause: macOS scans each new executable on its first run, one at a time machine-wide. The fake `ssh` and
  `docker` are now links to the fixtures, and copied binaries on the fake remote become links once their
  bytes match. Shorter fixed sleeps in other tests, each still above what it waits for.
- Real installs: the start check polls every 0.2 s (was 1 s); a restart waits for the old process to go
  instead of a fixed second.

## Add a server over SSH (2026-12-14, branch `add-server`)
Settings › Hosts › **Add a server**: pick a machine (Host aliases from `~/.ssh/config` without
wildcards, Tailscale Linux/macOS peers, or a typed `user@host`), Bosun checks it over SSH (system,
chip, Docker, free disk, a bosund already there, the address to use: Tailscale first, else its
private address) and says what installing will do, or what to run first. Install shows live steps
and the last log lines, then pairs this app with it through the same path as "Add copied host"
(the link never reaches the screen or a log). The done screen shows that host's agents with their
Install / Sign in step and "Create a bot on <host>". Every other host has a red X
that opens one Remove dialog: remove the connection only, stop Bosun and remove the connection
(its bots and chats stay there), or remove Bosun completely (typing the host's name confirms;
the last two only for a host added this way). CLI: `bosun server
targets | check | add | list | remove`. The logic is in the local daemon (`servers.rs`,
`server.*` RPCs, this Mac's app and CLI only).
- **macOS, same chip**: this Mac's release `bosund` + `bosun` (built first when missing) to
  `~/.bosun-server/bin`, a launchd agent (`org.bosun.server`, KeepAlive, data in
  `~/.bosun-server/data`), loopback plus `host.listen` on the picked address.
- **Linux + Docker**: image `bosund:<version>-<arch>` built here with `docker buildx --platform
  linux/<arch> --load` (tag `bosund:<version>-<git hash>-<arch>`, reused only from a clean tree;
  skipped when the server has the same id),
  `docker save | gzip | ssh … docker load`, `docker run -d --restart unless-stopped -p
  <ip>:<port>:7717 -v bosund-data:/data`.
- **Linux without Docker**: a `systemd --user` service with a static build, only when
  `cargo zigbuild` + `zig` + the musl target are here; otherwise "Install Docker on <host>" with
  the command.
- Tests: `crates/bosund/tests/servers.rs` and unit tests in `servers.rs` (13) with a stand-in
  `ssh` (`tests/fixtures/fake-ssh`) that runs the real remote scripts in a fake home with stand-in
  `uname`, `launchctl`, `docker`, `systemctl`; e2e `servers.spec.ts` installs this build's real
  bosund into a fake Mac home, the fake launchctl starts it, and the app pairs with it for real.
  Pictures: `docs/screenshots/server-*`.
- Review fixes: an unknown host key shows its SHA256 fingerprint with "Trust this key" (added to
  `~/.ssh/known_hosts` only if a fresh scan matches; strict checking stays on); the check reports
  a busy port and a stopped service; the release build always runs and images carry the git hash;
  transfer timeouts scale with size; an install can be hidden (it goes on and pairs) or
  cancelled (`server.cancel`); "Remove the connection only" drops a server's record without
  contacting it when the machine is gone (`server.forget`); Docker removal deletes Bosun's image; untaken links drop after 10 minutes;
  a kept listen address is retried for about 2 minutes after a start; local-only paths answer
  the daemon's own bound address (agents with `BOSUN_BIND`).
- Tests: `servers.rs` integration (12): also host-key trust, busy port, stopped service,
  re-install on another port, remove with delete data, a foreign plist and container left alone,
  cancel and forget.
- Gaps: never run against a real remote machine (`ssh localhost` is off on this Mac); the Docker
  and systemd paths ran only against stand-ins; a macOS server's launchd agent starts at login
  (no auto-start before anyone logs in; the check warns); a Docker container published on a
  Tailscale IP may fail to start if Docker comes up before Tailscale after a reboot (the check
  warns: `docker start bosund`); a cancelled install leaves what it did until installing again or
  removing; removal does not revoke this app's device on a server whose data is kept.
- **Wizard and ways to run it** (branch `worktree-agent-a704a0a4d71cace32`): the dialog is a
  stepper (Machine, Connect, How it runs, Review, Install, Done), Back keeps choices, Cancel any
  time. `server.targets` merges an SSH alias with the Tailscale peer it reaches (`ssh -G`), so
  the owner's `m1` (alias to a peer, user `m1pro`) is one row and connects as `m1pro`. A refused
  key offers, in place, the alias that reaches the same host (`server.alternatives`), another
  user, and `ssh-copy-id`. The check lists agent CLIs found with the login shell's PATH (and
  signed in for Claude Code), and ways to run it: macOS Background service (launchd,
  recommended) or Run until restart (nohup); Linux Service (systemd, with "Keep running when
  nobody is logged in": lingering on, allowed without sudo through polkit, or the sudo command),
  Docker container, Run until restart; with Bosun there, "Use the Bosun already running there"
  (pair) with Reinstall. Networks: Tailscale only (recommended), Local network, Every network.
  Installing another way stops the old one first; services get the login shell's PATH (plus
  `~/.local/bin`) so `agent.install` on the server finds `npm`/`curl` installs. CLI: `bosun
  server add <target> --method <m> --network <n> --keep-running`.
- Tests: 17 unit tests in `servers.rs`, 16 in `tests/servers.rs` (merge, alternatives, methods per
  OS, lingering, nohup install/remove, method switch); e2e walks the whole wizard with the fake
  ssh (refused key → alias, going back, install, Make a bot, pair card, Linux cards, host key).
  Pictures: `docs/screenshots/server-wizard-*-{light,dark}.png`.
- Review fixes: pairing later uses the address it listens on (`listen=` in the install file);
  remove stops every way Bosun runs there; a timeout on the login-shell probe; plain user names
  only in copyable commands; one radio style; a Docker row on macOS. Tests: 18 unit, 20
  integration.
- Real run on m1: one row (alias `m1`, user `m1pro`), pair recommended, `bosun server add m1
  --method pair` paired. Fixed after it: a Mac's agent sign-in over SSH is "checked once Bosun
  runs there" (keychain), never "not signed in"; a paired host's own `agent.list` is shown.
- Gaps: still never run against a real remote machine; the login shell, `loginctl`/`pkcheck`
  and agent sign-in checks ran only against stand-ins; in the Docker image Codex and Pi cannot be
  installed from the app (`npm -g` as the non-root `bosun` user), Claude Code comes preinstalled;
  only Claude Code reports signed in (Codex/Pi show the version only).

## Unread replies (2026-12-14)
- Done: the host keeps what the owner has read per chat (`chat_reads`, shared by every app and
  phone of the host); `Bot.unread` / `Group.unread`; `chat.read {chat_id, seq?}` and `chat.unread`
  with `changed` signals; sending in a chat reads it. Desktop: an unread row has a heavier name,
  lighter-to-ink time and preview, and a small cyan dot (amber needs-you wins the slot); a folded
  folder, a tile of another section and the section menu get a dot; the tile's label says
  "N unread"; right-click has Mark as read / Mark as unread (rows and the main bot). A chat is read
  when it is open, the window is focused and the list is at its newest message; the open row never
  flashes while you look at it. The Dock badge counts chats that need you or are unread
  (`app.setBadgeCount`). Phone: Home rows and section chips show it; opening the chat reads it.
- Tests: `crates/bosund/tests/unread.rs`, `apps/desktop/e2e/unread.spec.ts`,
  `apps/mobile/e2e/unread.spec.ts`; screenshots `unread-*.png`.
- Gaps: no system notifications; the phone app's own icon badge is unchanged (it counts cards);
  `chat.read` is not limited to the owner (any paired device can mark).

## Bots: rich cards, model sources, Show, steering (2026-12-14)
- **Rich blocks first**: every bot's prompt says to prefer `chat_block` (tables, charts, diffs, PRs,
  images) and `card_ask` for choices over plain text, unless the owner asks for plain text. The shared
  rules stay under 2,000 characters (unit test in `prompt.rs`).
- **The main bot names where a bot runs**: `bot_create` and `bot_update` take `source` (signin,
  openrouter, ollama/splash/lmstudio, a key's id); a new `model_list` tool shows each place and its
  models. A model several places serve with no place named is refused with "ask the owner" (never a
  silent pick); the reply and the card say "It runs <model> from <place>". Before, `bot_create` had no
  source at all, so a Pi bot ran wherever Pi itself resolved the model name (the owner's local Splash).
- **Where it runs is visible**: the run chip in the composer and the Agent fold's summary show the
  source ("OpenRouter", "Splash on this Mac"); the run menu has tabs (All · Sign-in · OpenRouter ·
  This Mac · API keys, only those with models) above the search.
- **Show works for a bot asked by another bot**: its card used to land in the hidden direct chat
  of the two, so "Show" could not open it. It now goes to the bot's own chat as a message of its own
  ("Bosun asked me something. To answer, I need you:"), closing with the turn as before.
- **The asker no longer hangs**: `bot_message` returns as soon as the bot it asked waits on a card
  ("Qwen is waiting on the owner…"), and the answer comes to the asker later as a new turn.
- **Steering**: the owner's messages sent during a turn wait in a queue the daemon owns
  (`chat.queued`, signal `queue`). Above the message field each shows Send now (stops the running
  turn, closing a card it waits on, and runs this next), Edit (back into the field) and Remove.
- Tests: `model_pick` unit tests, `m31_agents::the_main_bot_puts_a_bot_on_the_source_the_owner_named`,
  `tests/steer.rs` (3), e2e `localmodels.spec.ts` (tabs, chip), `composer.spec.ts` (queue tray),
  `needs.spec.ts` (card from a bot asked by the main bot). Gap: `composer.spec.ts` "quick controls"
  fails on `main` too (the run menu overflows a 920 px window by 48 px); not touched here.

## No popup over the chat (2026-12-14)
- Messages carry no native `title` any more: hovering a reply used to show a tooltip with the time,
  cost and tokens ("Dec 14, 12:05 PM · $3.61, included in a subscription · 495k in, 73.2k out,
  2.4M cached"), which covered the chat, and your own messages showed their time the same way.
  Both are gone. A turn's cost stays on the row (`data-cost`); `usage.spec.ts` now checks that no
  message has a title instead of the old text.

## Panel modes in the panel, a calmer header, the owner's shells (2026-12-14)
- **Mode icons moved into the panel's own top row** (Overview, Browser, Files, Source control,
  Terminal, Computer); the open one sits on the accent fill. The chat header keeps find, the ⋯ menu
  and a panel toggle (⌘.), which reopens the panel on the mode it was left in and carries a dot
  while the panel is hidden and one of its modes has news. ⌘1–⌘6 and ⌘⇧. are unchanged; the
  expanded panel shows its icons too. Under 560 px of panel a mode's tools (address bar, file tabs,
  terminal tabs) take a second row under the icons; wider, they share the row. Overview's filter
  sits beside the expand button.
- **The Overview header, redone** (`panel/BotHero.vue`): no card around it; the live face (56 px)
  with the name (17 px), the state as a dot and a line, and what runs it (agent · model · effort);
  under a hairline, figures divided by hairlines: speed of the last reply (tok/s), context use of
  the last reply when the model says its window size, and today's spend (with the daily budget
  when one is set; amber at 80%). The kind label and the open-items figure are gone (Tracking says
  both). Hovering the face shows a pencil; a click (or a double click on the name) turns the name
  into a field (Enter saves, Esc puts it back) and shows the colour circles with Done. An
  automation that is idle says when it runs next. A group's panel opens on the same kind of header:
  its members' faces (the rename) with "3 bots · 2 open items".
- **Shells for the owner**: `shell.start/list/close/read` run the owner's login shell (`$SHELL -l`,
  `BOSUN_SHELL` in tests) in a PTY in the bot's folder (the project's, or the bot's own work
  folder), streamed over `/term/<id>` like workers. At most 8 at once on a host; `exit` closes one,
  so does deleting its bot or project; they end with the daemon. Terminal mode shows them as tabs
  ("Shell", "Shell 2", + for another) before the picker of workers and run commands; empty, it
  offers "Open a shell". ⌘` and "Open terminal here" in the chat's ⋯ menu open one from anywhere.
- **Middle click closes a tab** in the Terminal (shells) and Files tab strips; a Files tab with
  unsaved edits asks first (new: closing a dirty tab used to drop the edits silently). The Browser
  has one page per bot, so it has no tab strip to close.
- Tests: `crates/bosund/tests/m34_shells.rs`; `e2e/panel-head.spec.ts` (icons, toggle and its
  dot, header and its edit, shells with `echo hi` in the project folder, ⌘`, ⋯ menu, middle
  click, dirty confirm); `panel`, `layout`, `groups`, `bots` specs follow the moves.
  Screenshots `docs/screenshots/panel-hero-*`, `panel-terminal-*` (dark and light, 300/420/600).
- Gaps: ⌘` is checked with Playwright's key events, which skip macOS's own menu handling (macOS
  binds ⌘` to "cycle windows"; Bosun's default menu does not claim it, but it was not tried by
  hand); a terminal's colours are read when it opens, so switching theme with one open keeps the
  old colours until it is reopened (as before); a Files dot from a bot's edit was not provable in
  e2e (the browser's dot is used instead).

## The bot's header at the top of the panel (2026-12-14)
- The Overview now opens on the bot itself instead of a Profile fold: an always-open header with
  the animated face (52 px), the name and kind, a state dot and line, what runs it (agent, model,
  effort) and three figures — the last turn's speed in output tokens a second, open items and
  today's spend. A pencil on the face (shown on hover) edits the name and the colour circles in
  place; a manager's colour stays its project's. The Profile fold and `SectionProfile.vue` are
  gone, and "Settings" in the menus opens Agent.
- Speed is measured in the app (`lib/speed.ts`): from a turn's first streamed words to its `done`,
  over the turn's output tokens, kept per message in memory and shown as a dash until a turn has
  been watched. It does not survive a restart (see `docs/DECISIONS.md`).
- The panel's top row keeps a filter button, so Overview's row is not empty; ⌘F opens the field.
- Tests: `panel.spec.ts` checks the header's figures and the in-place edit; `bots.spec.ts`,
  `colours.spec.ts` and `settings.spec.ts` use the new `openHeroEdit` helper; fold lists and the
  narrow-fit check dropped `profile`.

## Glass bot faces (2026-12-14)
- Settings > Appearance > Bot faces (and the phone's Settings) picks Classic or Glass for every face. Glass is the app icon's tile: near-black, a curved sheen over the top half, a lit rim about a pixel wide at any size, a softer glow, a small shadow. Eyes keep each bot's colour. Kept in `localStorage` (`bosun.faceLook`), default Glass; Classic is kept (tag `faces-classic`).
- `faces.spec.ts` flips it and checks every face follows and the choice survives a reload; `FACE_SHOTS=<dir>` leaves screenshots of both looks in dark and light.

## Panel Overview as accordion cards (2026-12-14)
- The right panel's Overview matches the owner's Claude Design board: fold cards (icon, title,
  what is set under it, chevron) in groups Work (projects and tracked items), Setup and Running,
  Danger at the foot; one card open at a time, remembered per kind of chat. A bot with nothing
  tracked opens on Agent and its top row says "Idle · Nothing tracked". Groups' panels and
  Source control's Worktrees use the same card. See `docs/DESIGN.md` and `docs/DECISIONS.md`.

## Agents instead of accounts (2026-12-13)
- **Settings → Agents** replaces Accounts: one card per agent (Claude Code, Codex, Pi) with its
  state (not installed, too old, needs sign-in, ready), version, a waiting update, who is signed
  in, and one next step: Install, Update or Sign in (no `sudo`; the job's last lines show).
  Under it the agent's sign-ins: "System default" (the CLI's own) plus any Bosun added, one
  **In use** for every bot on that agent, "Use" to switch, "+ Add another sign-in".
- **Model sources** under the cards: servers on this Mac (found by themselves, Start / Get),
  OpenRouter (one-click sign-in, no agent to pick) and API keys from the vault. Every agent that
  fits can use them; each says which bots use it.
- **What runs a bot** is agent → model (grouped by where it runs) → thinking, in the composer
  menu and the bot's Agent settings. The account column and fallback accounts are gone; a quiet
  "Use a specific sign-in" switch pins one bot to a sign-in.
- **Usage limits**: no automatic switching. The turn waits behind a card "Waiting for the limit
  · resets <time>" (Try now / Stop) and goes on by itself after the reset; the bot's status line
  (desktop chat header, right panel, phone) says the same. Switching the sign-in in use ends the
  wait at once.
- **Signed out**: a lost or expired sign-in becomes a card in the chat with "Sign in again"; the
  turn goes on once it worked.
- **Migration** (on start, idempotent, nothing signed out): an API-key or local-server account a
  bot used becomes its source (and the key rows machine-wide); sign-in pins stay; local servers
  get their row on first use.
- New bots get the best ready agent (Claude Code, then Codex, then Pi).
- Tests: `m31_agents` (8: migration, grouping with local detection, proxy routing, pins, limit
  wait and resume, manual switch and stop, sign-in card, install/too old); e2e `agents.spec`
  (new), `composer`, `localmodels`, `openrouter`, `bots`, `settings`, `layout`, `usage` updated.
- Gaps: a limit wait is in memory, so a daemon restart ends it (the card shows "gone"); workers
  still run on the agent's in-use sign-in only; Pi's own sign-in cannot be started from Bosun
  (the card says to run `pi` and `/login`, or add an API key); the npm "latest version" check runs every 6 hours and only
  for npm packages; the real installers were not run in tests (a stand-in installer was).

## Clear chat, and memory that keeps the prompt cache (2026-12-13)
- **Clear chat** (chat header "More" menu, the command palette; phone: the chat's menu). A dialog
  asks first ("Don't show again" turns it off; Settings > General "Ask before clearing a chat"
  turns it back on). Each bot in the chat gets one hidden turn that writes a short summary
  (title, done, decided, still open) and may save facts with its memory tools; the summary goes to
  `chats/<date>-<slug>.md` in the bot's memory folder (a group gets one combined file). The old
  messages are archived (kept, searchable, out of the agent's context), the sessions are dropped,
  and a "Chat cleared · saved to memory" divider shows the title and summary with "Show earlier
  messages". A clear is refused while a turn runs; a message sent while clearing is refused.
  The next session starts with an "Earlier chats" index of the last 10 summaries.
- **Search what was cleared**: the MCP tool `chat_search` (FTS5 over archived messages of the
  bot's chats); with no hit it tells the bot to say "I found no record".
- **Memory in lines**: `memory_add` (dated, with where it came from; a line ≥ 80% like one that is
  there is refused), `memory_replace`, `memory_forget`; `memory_write` puts back any line it
  would drop. Groups have the same (`group_memory_*`). Over 8,000 characters the bot is told to
  merge; only the first 150 lines load.
- **Memory history**: every change keeps a version (50 kept); Settings > Memory lists them with
  Restore. **Tidy up**: "Tidy now" and a nightly tidy (3 to 6 AM, a switch per bot) ask a small
  model for merge/retire steps on line refs; at most a quarter of the lines can go, and retired
  lines go to `archive.md`. Off when the fake agent runs.
- **Prompt cache**: the system prompt holds memory as the session first saw it; a later change
  comes as a short "Memory changed since we last spoke" note before the next message.
- **Journal**: items done, worker results and failed routine runs add a line to
  `journal/YYYY-MM.md`.
- **Moving a bot** to another account or agent: the new session gets the last 20 messages.
- **Idle compaction** (Claude Code only): after a turn whose last model call's prompt was above
  150k tokens, a hidden `/compact` runs once that bot has been quiet in the chat 270 s; its next
  turn there cancels it. `chat.compact` runs
  it at once (hook for the coming `/` picker).
- Tests: `m30_memory` (9), unit tests in `memory.rs` and `clear.rs`, `clear.spec.ts`; pictures
  `clear-dialog.png`, `clear-divider.png`.
- Gaps: summaries, tidy plans and `/compact` were only run with the fake agent (no real quota);
  tidy only
  covers a bot's main memory file; catch-up after a move is not used in groups.

## No "Default" in what runs a bot; the right panel is sections (2026-12-13)
- The message box chip and the menu always show the exact model and thinking level that runs
  ("Claude Code · Opus · High"); there is no "Default" row. The daemon's `model.choices` marks the
  one model each list runs when none is set (`default`: the owner's own setting in the agent's
  settings file, else what the agent calls its default, else the account's model or OpenRouter's
  default) and the level each thinking model runs at (`default_effort`). Picking a model saves its
  level too. At turn time the daemon works out the same exact model and level
  (`choices::resolve`, the app's `resolveRun`) and passes them to the agent, so a level the model
  does not take is never sent. A bot's settings use the same menu instead of four fields.
- The right panel has no tabs: Overview, Browser and Source control (projects) and Settings are
  sections one under the other; one is open and takes the height left, and its header folds it
  back to the overview. The bot's face, name and status sit at the top. A project's overview is
  the old Info and Overview together (repo line, usage, workers, pull requests, run commands with
  suggestions, items, activity, worktrees, routines). Opening another chat or project opens its
  overview. A running command's port opens in the Browser section.
- Tests: `m29_choices` (marks and levels), unit tests for `resolve` and the owner's setting,
  composer/bots/layout/panel/projects/settings e2e updated.
- At turn time the list is asked for at most 5 s; a fallback account runs its own model when it
  does not have the bot's. With no model on an Anthropic or OpenAI key the agent's own default is
  marked; on OpenRouter, OpenRouter's choice. Claude Code not answering gives no list (not the
  aliases alone), so nothing is guessed.
- Gaps: the New bot and New project dialogs still leave the model empty (the bot then runs the
  marked default, and the chip names it); a model typed by hand that the list does not know keeps
  the level that was set; a model on LM Studio or Splash is offered levels (and gets one) since
  those servers do not say whether it thinks; a server on this Mac is asked for its list on every
  turn (not kept). The panel's worker rows lost their right-click menu (the buttons stay), and
  pull requests come only from GitHub's list, not from workers' links.

## Pictures and files into a chat (2026-12-13)
- A picture on the clipboard pastes into the message box (named "Pasted <date time>.png", with a
  small preview); files dragged onto the window are attached wherever they are dropped, and the
  box says "Drop to attach" while they are over it. A file on this Mac is attached where it is; a
  pasted picture (or anything for a host on another machine) is sent with `file.upload` (8 MB at
  most). Words copied with a picture still paste as words. Test: `attach.spec.ts`.
- Fixed with it: the chat could stop following new messages when content grew between a jump to
  the bottom and the scroll event (seen as a flaky `needs.spec.ts`); it now lets go only when the
  owner scrolls up.
- Gaps: a real Finder drag and a real Cmd+V were not done by hand (the test sends the same events
  the window gets).

## One menu for what runs a bot (2026-12-13)
- The message box's agent, model and thinking chips are one chip ("Pi · muse-ember · High") whose
  menu opens upward in four columns: Agent, Account (the agent's own sign-in and its accounts),
  Model, Thinking. Each column shows only what the one before allows; agent and account are tried
  out in the menu and saved when a model or a thinking level is picked. A model that does not
  think says so, and a level it does not take goes back to the model's own.
- The lists come from the daemon (`model.choices`): on the agent's own sign-in or a sign-in
  folder, the agent itself (Claude Code's `initialize` answer with each model's effort levels,
  Codex's `model/list` with each model's reasoning efforts, Pi's `--list-models` thinking column);
  on OpenRouter, its models list (now also kept: which models reason, context, pictures); on a
  server on this Mac, what it serves (Ollama says which models think); a compatible server
  elsewhere has no list (a name can be typed). The settings page's model field uses the same list.
- Tests: `m29_choices.rs` (each source, with stand-ins for Claude Code, Codex, Pi and Ollama),
  `composer.spec.ts`. Checked for real in a temp daemon: Claude Code 5 models, Codex 1, Pi 380.
- Gaps: the settings page's Effort control still offers every level; LM Studio and Splash do not
  say which models think, so their models offer the agent's levels.

## OpenRouter sign-in (2026-12-13)
- Settings > Accounts has "Sign in to OpenRouter": pick the agent (Claude Code, Codex or Pi) and a
  model, then "Continue in browser". OpenRouter's OAuth PKCE page makes a key for Bosun and sends
  the browser back to `http://localhost:<port>/openrouter/callback`; the daemon swaps the code
  for the key, seals it in the vault (origin `https://openrouter.ai`) and adds an OpenRouter API
  account. A host on another device gets a link without a callback; OpenRouter then shows a code
  that is pasted into the card. A sign-in waits 10 minutes; Cancel ends it.
- Claude Code on an OpenRouter account gets OpenRouter's model ids for its Fable, Opus, Sonnet and
  Haiku names (`~anthropic/claude-*-latest`), as OpenRouter's guide says. Defaults: Claude Code
  and Pi `~anthropic/claude-sonnet-latest`, Codex `~openai/gpt-sol-latest`.
- Tests: `m28_openrouter.rs` (a stand-in OpenRouter that checks the S256 challenge: callback, wrong
  state, code reuse, paste, cancel, the key in the proxy call and never in the agent's env or the
  vault list, the cost kept) and `openrouter.spec.ts` (the app's button, form, card and callback).
- Checked for real: the owner signed in with OpenRouter for Pi, and a Pi bot on that account
  answered through Bosun's proxy (`meta/muse-ember-1.1:free`, cost reported by OpenRouter: $0).
- Message box: on a model server on this Mac the model list is what that server serves (it used
  to offer every OpenRouter id, which the server then refused with "model not found"); a typed
  name is also looked for under the agent's other accounts, and picking one moves the bot there.
- Gaps: the paste flow on a real second device was not tried; Claude Code and Codex on a real
  OpenRouter account were not run.

## Pi as an agent (2026-12-13)
- A bot's agent can be Pi (`pi`, set with `BOSUN_PI`). Each turn runs `pi --mode json` and reads
  its events: the reply streams, tool steps show, usage is kept (Pi names the provider), the chat
  resumes Pi's session, and a failed model call is the turn's error.
- Pi has no MCP flag and asks no one before a tool, so Bosun loads a small extension for the turn
  (`-e`): it adds Bosun's MCP server and the bot's other servers, sends every tool but the reading
  ones and Bosun's own to Bosun's approval first (rules, mode, card), and on an API or local account
  adds a provider whose calls go through Bosun's proxy with the turn's token. Project-local Pi files
  are not trusted (`--no-approve`); isolated bots load none of the owner's extensions or skills.
- Accounts: Pi takes any API provider and the models on this Mac; a folder account is Pi's
  `--agent-dir`. No sign-in flow for Pi (its own `/login` or `~/.pi/agent` is used).
- Checked for real: a real Pi turn through Bosun on Splash asked for `echo hi` with a card, ran it
  after Allow, replied "pong / hi", and was recorded at $0 "local"; the next turn used Bosun's MCP
  tools and remembered the first. Tests: `m27_pi.rs` and unit tests in `harness/pi.rs`.
- Security review: 3 Medium found and fixed (tools outside the old list ran unasked; block rules
  missed MCP servers with "-" in the name; isolated bots reached the owner's Pi MCP servers), and
  two Low (a prompt starting with "@" was read as a file; the system prompt could name a file).
  Re-checked for real after the fixes: "@Pia ..." worked, the Bash card came, Deny kept it from
  running.
- Compared with Orca's Pi (which runs it with full access, no approvals): taken from it, the
  extension now reads its config once, deletes the file and the variable (Pi's commands see
  neither the token nor where it was; checked for real with `env` and `find` inside a turn), and
  a bot server Pi refuses is left out instead of stopping the turn. The provider's key is given
  from that config, not an environment variable. New: `harness.models` asks Pi which models it
  can run (`pi --list-models`; 380 here), the model picker shows them with context and whether
  they take pictures, and Accounts says how many Pi has or how to sign in (`pi`, then `/login`),
  and nothing when Pi is not installed. A local model's picture support comes from the server
  (Splash's `/v1/models`, Ollama's `/api/show`, LM Studio's model type); Ollama's and LM Studio's
  were not checked for real (no models downloaded).
- The message box's model list starts with the bot's agent's accounts (an API key, a model on
  this Mac, a sign-in folder) and "Own sign-in"; picking one moves the bot to it. Pi bots also
  get Pi's own model list there. Test: `composer.spec.ts`.
- Not taken from Orca: one long-running Pi per chat (`--mode rpc`), which gives Orca steering
  mid-turn, rewind and fork. Bosun has none of those for any agent; it runs a Pi per turn and
  resumes its session.
- Gaps: Pi cannot run workers yet (no approvals in a worker's terminal); the owner's own Pi MCP
  servers still connect for isolated bots (their calls are blocked); reads anywhere are not asked
  about; Pi on its own sign-in is priced as a subscription.

## Models on this Mac (2026-12-13)
- Settings, Accounts, "Models on this Mac": Ollama, Splash and LM Studio, each found (installed,
  running, the models it serves with their context), with Start for one that is installed but not
  running (the app, or `lms server start`) and a link to get one that is not. Pick a model and an
  agent and "Add account" makes an account on it: no key, and its use is recorded at $0 ("a model
  on this machine").
- Claude Code on such an account gets every model name it uses (Opus, Sonnet, Haiku, side work,
  subagents) pointed at the served model, the model's context when the server says, auto mode's
  server review off, and no web search; the same set-up as `splash claude`. Codex gets its
  Responses API through the proxy, web search off. Bosun answers Claude Code's token-count calls
  itself (Ollama has none). Tests: `m26_local_models.rs`, `localmodels.spec.ts`; screenshots
  `local-models.png`, `local-models-account.png`.
- Checked for real: a real Claude Code turn through Bosun on Splash (Qwen4-35B-A3B, 262k context)
  answered "pong"; the row says 19,465 tokens in, 3 out, $0, "local". Not run for real: Ollama and
  LM Studio (no chat model downloaded), and Codex on a local server. Ollama's default context is
  short; the page says to raise it.
- e2e runs no longer read the owner's own Claude Code and Codex sign-in (`CLAUDE_CONFIG_DIR` and
  `CODEX_HOME` point into the test's folder).

## MCP servers with tokens and headers (2026-12-13)
- Skills and tools, MCP servers: paste the setup text a server's app shows (`claude mcp add …`,
  `agy mcp add …`, `codex mcp add …`, Codex TOML or its `printf … >> config.toml`, Cursor/Claude
  JSON) and the name, URL or command, headers and variables fill in. Rows can be added by hand; a
  lock keeps a value in the vault (on by default for anything that looks like a token). Edit
  changes a server; a kept secret shows as kept, never its value. Test sends the headers.
- A URL server with headers is given to the agent as `/mcp-ext/<turn token>/<name>` on the daemon,
  which adds the headers, so the token never reaches the agent. Command-server variables go into
  that turn's MCP config. Tests: `m25_mcp_headers.rs`, `mcpPaste.test.ts`, `bots.spec.ts`;
  screenshots `mcp-paste.png`, `mcp-servers.png`. Not yet checked: the real Nurb server with a real
  agent turn.

## Pairing without typing (2026-12-13)
- Settings, Hosts: "Pair a phone or another computer" offers this Mac's Tailscale and local-network
  addresses as choices; one click listens there (only there, without this Mac's own agent routes)
  and shows the QR code. Stop closes it. Adding another host is "Add copied host" (clipboard).
  Tests: `m23_network.rs`, `hosts.spec.ts`; screenshots `pair-options.png`, `pair-code.png`.
  Checked for real on this Mac: found its Tailscale name and Wi-Fi IP, listened on the Tailscale
  IP, `/mcp` answered 404 there. Not yet checked: a real iPhone pairing through it.

## After phase 2: first real use (2026-12-12)
Found by using the app with a real project, a real Claude Code worker and a real iPhone:
- **Bots see what each skill is for.** The skills list in a bot's prompt now carries each skill's `description:` line, so a bot told "you have a new tool" finds it. The list is rebuilt every turn: a skill given mid-chat shows on the next message, no new session needed.
- **Free image generation on the Mac, one click.** Settings, Tools > Image generation
  installs mflux with `uv` (getting `uv` first if needed), downloads FLUX.2 Klein 4B (16 GB,
  Apache 2.0, no sign-in) with a progress bar, and checks it with one small image. A switch per
  bot gives it the `local-image-generation.md` skill (make and edit images; about 7 s for
  1024×768 on the M5 Max). Remove takes it from bots and uninstalls only what Bosun installed
  (`crates/bosund/src/localtools.rs`, `localtool.*` RPCs, tests `m21_localtools.rs` with a fake
  `uv` and mflux, e2e in `settings.spec.ts`, screenshots `local-tools-*.png`). Checked for real:
  it found this Mac's own mflux and model as ready, and a bot made an image with the skill.
- **A bot asked to read its own skills.** A bot's skills folder was outside its working folder,
  so Claude Code asked. Bot turns now allow reading (not writing) that folder.
- **Cards answered mid-reply kept their buttons, bots echoed "Concise output style", and a
  reply below a question left its buttons.** All fixed (see DECISIONS 2026-12-12/13).
- **A busy bot looked dead.** Tool steps are hidden by default, so a turn running only tools
  (minutes of Playwright checks) drew just the face, and the owner's next messages seemed
  ignored (they wait for the turn). A streaming reply now always shows "Working" with a light
  sweep (still with reduced motion), the time it has run, and (tools hidden) the current step
  (`working-line`, e2e in `composer.spec.ts`, `docs/screenshots/working-line.png`).
  A message sent while a reply is still being made says "Queued · after the current reply"
  until its own turn starts (`docs/screenshots/queued.png`).
- **A second subscription needed a folder path.** Adding another Anthropic or ChatGPT account
  meant signing in by hand with `CLAUDE_CONFIG_DIR` and typing the folder. Settings > Accounts now
  has **Sign in to Claude** and **Sign in to ChatGPT** (`crates/bosund/src/signin.rs`, RPCs
  `account.signin.start/get/cancel`): Bosun makes `~/.bosun/accounts/<id>/<agent>`, links the
  owner's settings, skills and plugins into it, runs the CLI's own login there and opens the
  browser; the app shows Open, Copy link and Cancel while it waits. The account is named from
  who signed in and the plan (`claude auth status --json`; Codex's ID token claims), the same
  account twice or the default account is refused, and Remove signs it out (Keychain item too)
  and deletes the folder. The folder form is still there under "Use a signed-in folder". Tests:
  `m20_signin.rs` (fake CLIs), e2e `settings.spec.ts`, `docs/screenshots/accounts-signin-*.png`.
  Gaps: a real sign-in needs the owner in the browser; the sign-in page must open on the machine
  the daemon runs on (its CLI waits for the browser on localhost); no plan usage per account yet;
  an API key or hooks in the owner's shared `settings.json` apply to every signed-in account.
- **Second round from first use (2026-12-13):**
  - **Simulators, like Orca's.** A Devices view (phone button in the sidebar, or the palette)
    lists iOS simulators and Android emulators, starts and shuts them down, shows the screen live
    (serve-sim's MJPEG stream for iOS, screenshots for Android) and takes clicks as taps, drags as
    swipes, typing, Home, Back and Lock. Bots get `sim_*` tools for the same devices
    (`crates/bosund/src/simulators.rs`, `sim.*` RPCs, tests `m22_simulators.rs` with fake
    `xcrun`, serve-sim, npm, Homebrew, sdkmanager, avdmanager, adb and emulator; e2e
    `devices.spec.ts`; `docs/screenshots/simulator-panel.png` now). Checked for real on this Mac: listing,
    booting and a screenshot of a real iPhone simulator through the daemon. Gaps: serve-sim was
    never installed or run for real here (taps, typing and the stream are proven against fakes
    only); the Android setup was never run for real (3 GB, needs the owner's go); no
    accessibility tree for bots yet; a remote host's devices are screenshots only.
  - **One-click setup for features.** Settings, Tools now has iOS Simulator and Android
    Emulator cards beside image generation: what is missing, what setup installs and its size,
    progress, Cancel and why it failed. The rule is in DECISIONS.
  - **Image models.** Image generation can download Z-Image Turbo and Qwen-Image 2512 besides
    FLUX.2 Klein 4B, pick the one bots use (their skill follows) and delete the ones Bosun
    downloaded (`m21_localtools.rs`, `settings.spec.ts`, `local-tools-models-*.png`).
  - **Accounts** shows the agents' own sign-in as the Default account, so adding it again is
    explained. **Usage** filters by account and has a By account table. **The app reopens the last
    chat** after a restart. **Pictures in a chat open full size** on a click.
- **The Bosun bot could not add skills** (or change most settings). It has 21 more tools now
  (`crates/bosund/src/manage_fleet.rs`): skills (list, read, write, on/off, delete), bot
  effort, account, approval mode, MCP servers and tool rules, any bot's routines (list, change,
  pause, run, delete), usage reports, budgets, account limits, every worker (list, stop), every
  pending card (read only), other bots' memory, and a project's git status. Test:
  `m19_main.rs` `the_main_bot_manages_skills_settings_routines_budgets_and_oversees_the_fleet`.
- **Auto still showed cards for ordinary work.** Bosun had its own Auto judge (haiku, shown only
  the owner's last message), which sent a project manager's routine STATUS.md write to the owner.
  Auto is now the harness's own mode: Claude Code runs with `--permission-mode auto` (bot turns
  and workers), Codex with `approvalsReviewer: auto_review` (`--approve-for-me` for workers).
  Bosun's judge is gone. What the harness still asks about becomes a card; a bot's block list
  reaches Claude Code as `--disallowedTools` so its auto mode cannot allow those tools.
- **Dialogs took no clicks** when nothing was open behind them: the empty window is a drag
  region, and a drag region takes clicks through anything drawn over it. Dialogs and the new
  menu are cut out of it now (`6baab1f`).
- **A worker sat at Claude Code's "trust this folder?" in its terminal** with nothing in the chat
  saying so. Bosun had counted a trusted folder above the project (`~/PROJECTS`) as trust, and
  Claude Code 2.1 does not: it asks per repository. Bosun now checks the repository itself, and
  no longer asks with a card: a folder added as a project is marked trusted for Claude Code when
  it is added, when the daemon starts, and before a turn or worker of another account runs there.
- **Cards came before the words that explain them** (the agent calls the tool first and writes
  after). A reply's cards are drawn after its other blocks now, on desktop and phone.
- **Cards did not fit the phone**: a long option ran off the screen and the worker card's buttons
  had no room. Every block is at most as wide as its column, long options wrap, and the worker
  card's buttons go under its name when there is no room beside it.
- The phone app is on a real iPhone 16 (signed with a free personal team, good for 7 days) and
  paired over Tailscale.
- **A worker waited at Claude Code's permission dialog in its terminal** and nothing said so:
  the manager looked idle and the chat had no card. Now a Claude Code worker's permission
  request is an approval card in its manager's chat (what it wants and the exact command),
  answered there or in the terminal, whichever comes first; a worker's question is a decision
  card; any other wait is a line in the chat with the way to the terminal. The manager shows
  "Needs you" (face, sidebar, phone Home) until the worker moves on. Checked with a real Claude
  Code 2.1.345 worker: the card appeared, a deny on the card reached the worker, an answer
  in the terminal closed the card, and a question ("Tea or coffee?") was answered on its card
  and the worker got the answer. Allow on a real command was only run against the fake agent.
  A worker's card has Allow and Deny only (no "Always allow"); the manager's own allow list,
  block list and approval mode still decide before a card is made.
  Not covered: Codex workers (done since, see "Codex, finished"), a worker's question with several answers
  allowed and leaving plan mode (both stay in the terminal, with the line in the chat), a
  dialog Claude Code shows before any hook runs (sign-in), and a worker the owner interrupts in
  its terminal (it stays "working" until its next turn ends). A worker started before this
  change keeps its old hooks until it is started again.
- **The desktop layout changed after a day of use** (`feat/desktop-layout`). The chat is always
  the middle column; Overview, Source control and Settings are tabs of the right panel beside
  it (Info is what the panel showed before). Both side columns resize by their edge; the panel
  keeps one width across its tabs. The sidebar
  has folders (per desktop), four sorts and right-click menus; a row that needs the owner shows
  an amber confused face and "Needs you". App settings are a full page with tabs on the left.
  Models are picked from a searched list (`model.list`, new on the daemon; an older daemon
  still gets the short names). No blue focus ring; every dropdown has one chevron.
  Checked by the desktop tests (`e2e/layout.spec.ts` and the older specs, 22 in all) and by
  looking at their screenshots in dark and light. Not checked: the system Cut/Copy/Paste menu
  on text fields (a native menu the tests cannot see), and dragging with a real mouse.
- **Allow did nothing, then went through late** (`fix/approvals-wait`). An approval left
  unanswered for five minutes was dropped by the agent (its HTTP client times out a silent
  call at 300 s; the database shows two cards dropped at exactly 300 s). The card stayed
  open, the bot asked again in a new card, and the old card took the click and did nothing.
  Now a waiting call is kept alive (an event stream with a line every 15 s), a card whose
  asker is gone closes as "No longer waiting", waiting cards left from before are closed
  when the daemon starts, and a pressed card button says "Allowing…" at once and shows the
  error if the answer could not be given. Checked without a model, with the real MCP client
  library (`@modelcontextprotocol/sdk` 1.30.0) under Bun and Node: with the stream off the
  call fails at 300 s ("The operation timed out") and the card closes; with it on the call
  is answered after 320 s and the card shows Allow. Not checked: a real Claude Code turn
  held for more than five minutes.
- **"Needs you" did not say what for.** The sidebar row, the panel and the chat header now
  say the thing itself ("Wants to use Bash", the question, "gfx-tune is waiting in its
  terminal"), and while the card is out of view an amber bar above the message box names it
  with a Show button that scrolls to it (`e2e/needs.spec.ts`).
- **A bot's picture showed as a broken image** (`feat/chat-images`). The bot posted
  `http://127.0.0.1:8080/screenshot.png` from its preview server; the app's CSP only shows
  `https:`, `data:` and `blob:` pictures. Now `chat_block` copies a picture on the bot's
  computer into a stored shot (`bosun-shot:`): a file inside the bot's folder, or a loopback
  `http`/`https` URL (no redirects, 10 s, 10 MiB). Only PNG, JPEG, GIF and WebP are kept, and
  the desktop and phone apps label each by its type. Other hosts over `http`, paths outside the
  folder and anything else are refused with a reason; automations are told their files are in
  their computer. Checked by `crates/bosund/tests/chat_images.rs` and
  `apps/desktop/e2e/images.spec.ts` (three pictures show, and still show after the server stops
  and the app restarts). Not checked: the phone app, and a real Claude Code bot posting one.
- **Old chats showed broken pictures** (`fix/old-chat-images`). Messages saved before the fix
  above still named the bot's computer. At start the daemon (only the one that got the port)
  copies each such picture into a stored shot with the same rules (bot's folder, loopback, type
  and size limits); one whose source is gone gets an empty URL. Desktop and phone show any picture
  that has no URL, fails to load or whose shot cannot be read as a dashed "Picture no longer
  available" card with its description. Checked by `chat_images.rs`
  (`old_messages_get_their_pictures_back`) and `images.spec.ts` (an old message's picture shows
  after a restart; a gone one and a blocked one show the card). Not checked: the phone app.
- **A custom colour** (`feat/custom-colour`). Every colour row (New bot, New project, a bot's
  Profile, a project's settings) is one shared `ColourSwatches` in `packages/ui`: the 8 presets,
  then a circle that opens the system colour picker and wears the picked colour once chosen.
  The face follows the picker at once; settings save once the picker rests (300 ms). The daemon
  now takes any hex colour (`#rgb` or `#rrggbb`, stored as lower-case `#rrggbb`) from the apps
  and from the main bot's tools, and refuses anything else (before, the RPC took any string and
  the main bot only preset names). Checked by `crates/bosund/tests/m11_bots.rs` (kept across a
  restart, junk refused), `m19_main.rs` (main bot with a hex) and `apps/desktop/e2e/colours.spec.ts`
  (picked in all four places, painted on the face and the sidebar, kept after a restart;
  screenshots `custom-colour-*` in dark and light). Not checked: the native macOS colour panel
  itself (the test sets the picker's value as the panel does); the phone apps have no colour
  choice, so nothing changed there.
- **Settings polish** (`claude/settings-polish-8080fb`). Skills can be deleted: a bin on each
  skill turns its row into "Delete deploy? The file is removed." with Cancel and Delete
  (`skill.delete` removes the file from the bot's or project's skills folder and drops its
  switched-off mark; a project skill is said to go for every bot of the project). A narrow
  panel's section dropdown is now a strip of tabs with icons that scrolls sideways, fades at an
  edge with more past it, keeps the open tab in view and steps with the arrow keys; the wide list
  has the same icons. Every settings page (the panel's sections, a project's, the app's) is now
  built from the same parts: group titles and hints, one row height, switches for on/off, one
  segmented control, one icon button size, dashed empty states that say what to do, and one page
  title in the app's Settings instead of a second heading. Removed: the duplicate headings in
  Hosts, Vault and Accounts, and half the Usage and budget explanation. Checked by
  `crates/bosund/tests/m11_bots.rs` (delete, its mark, unknown and unsafe names refused),
  `apps/desktop/e2e/bots.spec.ts` (delete asks, Cancel keeps it, Delete removes it) and the new
  `apps/desktop/e2e/settings.spec.ts` (strip scrolls and keeps the open tab in view, arrow keys,
  wide list, app pages; screenshots `settings-*` in dark and light). Not checked: a real mouse
  wheel on the strip (the test scrolls by clicking), the phone apps (no settings there).
- **Every e2e test that quit the app hung** since demo mode: `will-quit` stopped the demo daemon
  and then called `app.quit()`, which Electron ignores from inside `will-quit`. It calls
  `app.exit(0)` now (also on a real quit after using the demo).
- **No way to tag a bot or project in a chat** (bug 7). `@` in any chat's composer, desktop and
  phone, now offers the host's bots and projects (face or project colour, name, kind; typing
  narrows by name or any word of it; arrows, Enter, Tab or a click pick; on the phone a tap). In
  a group the members come first and still pick who answers. The text keeps `@Name`; the
  message is sent with the tags structured (`chat.send mentions`), stored as `mention` blocks and
  drawn as chips in the bot's or project's colour. Every bot that answers gets the tagged bots'
  and projects' ids and names in its turn context, with how to reach them (`bot_message`,
  `hand_off`; a project through its manager); in the main bot's chat a tagged project tells the
  main bot to pass the request to that project's manager. Checked by
  `crates/bosund/tests/mentions.rs` (context, stored block, refused tags, main-bot routing with a
  real hand-off, group routing kept), `packages/ui/src/lib/mentions.test.ts`,
  `apps/desktop/e2e/mentions.spec.ts` (types `@Res`, picks Researcher, clicks Harbor, sends, chips,
  structured blocks; screenshots `mention-*` light and dark), the updated group test and
  `apps/mobile/e2e/phone.spec.ts`. Not checked: a real agent acting on a tag (only the fake one
  reads the context); the CLI shows no chips.

## Run it
```
pnpm install
pnpm dev        # desktop app
pnpm check      # all gates
pnpm e2e        # Playwright for Electron (temp home, fake agent)
BOSUN_E2E_FOREGROUND=1 pnpm e2e   # same, with windows in front (by default they open behind, with no Dock icon)
BOSUN_SHOTS=1 pnpm e2e   # same, and rewrite docs/screenshots
BOSUN_DOCKER_E2E=1 pnpm e2e computer                      # the computer test (needs Docker)
pnpm e2e:mobile                                           # the phone app at 390×844 (Chromium)
cargo test -p bosund --test m8_computers -- --ignored     # real-container checks (needs Docker)
```

Another machine (or a container) as a host:
```
BOSUN_BIND=0.0.0.0 target/release/bosund       # on that machine: listen beyond loopback
bosun pair <its Tailscale name>                # prints the link; paste it in Settings > Hosts
scripts/docker-bosund.sh                       # or build the image (bosun/bosund) for this chip
scripts/docker-bosund.sh multi                 # build for amd64 and arm64 (nothing is pushed)
docker run -d --name bosund -p 7717:7717 -v bosun-data:/data bosun/bosund
docker exec bosund bosun pair <address>        # the link for the container's daemon
docker exec -it bosund claude                  # sign Claude Code in there, once
```
The phone apps (needs Xcode; no Apple account; more in `docs/MOBILE.md`):
```
pnpm --filter mobile dev                       # the phone app in a browser
sh apps/mobile/scripts/ios-build.sh run        # Capacitor app in the iPhone simulator
sh apps/ios-native/scripts/build.sh run        # the native SwiftUI spike in the simulator
node apps/mobile/scripts/trial.mjs             # test daemon + collector for the trial's measurements
```
In the simulator, pair with the link from `bosun pair` (the Mac is `127.0.0.1` there).

`pnpm dev` starts `target/debug/bosund` if no daemon is running (build it first: `cargo build`).
The daemon keeps its data in `~/.bosun` (`BOSUN_HOME` to change).

## Verified
- M20 (the browser pane): `pnpm check` passed. `cargo test -p bosund --test pane`: 3 passed
  (files only from inside the project, a bot asks before another site, run commands added and
  started with a card). Desktop e2e: 26 passed (one run had `groups.spec.ts` fail on a hover; it passed 3 of 3 alone and the suite passed when run again), with `e2e/browser.spec.ts` in the built app with
  a real page: the owner opens a project file, the bot reads it, clicks, types, takes a picture
  and opens another page, a hidden file is refused, another site asks first, Info > Run adds the
  suggested command, starts it and opens its port. Phone: 2 passed (it has no pane). Fake agent
  only. Not tried: a real agent using the tools, a remote host, a site that needs a login.
- Quick controls in the message box (approvals, agent, model, thinking): `pnpm check` passed.
  Desktop e2e: 24 passed, with `e2e/composer.spec.ts` (pick each by mouse and keyboard, the next
  turn runs with `--model` and `--effort` as picked, Settings shows the same values, a narrow
  box keeps icons, a group has none). Fake agent only. Desktop only: the phone has no controls yet.
- M19 (the main bot): `pnpm check` passed. `cargo test -p bosund --test m19_main`: 4 passed
  (it lists, makes and changes things; removals and adding a project wait for a card; no other
  bot has the tools or reaches it; a turn the owner did not start asks first).
  `BOSUN_DOCKER_E2E=1 BOSUN_SHOTS=1 pnpm e2e`: 23 passed, with the new `main.spec.ts`. The phone
  app's Playwright tests: 2 passed. All with the fake agent: not yet tried with a real model.
- M18: `pnpm check` passed (fmt, clippy, all Rust tests, typecheck, unit tests, the phone app's
  build). `BOSUN_DOCKER_E2E=1 BOSUN_SHOTS=1 pnpm e2e`: 18 passed in 50 s, with the M13 numbers
  on 10,000 commits at first paint 206 ms and scroll frames a median 8.3 ms. The phone app's
  Playwright test passed with screenshots on. `workers.spec.ts` now checks that the header chip
  is away while the panel is open and leads to the terminal when it is closed. A script found no
  method of the typed client missing from `docs/PROTOCOL.md`.
- M17: `crates/bosund/tests/m17_phone.rs`: waiting cards are listed with their block until
  answered and clients are told; a sent file is kept under the host's uploads folder (the name
  cannot leave it), attaches to a message, and bad, empty and oversized uploads are refused.
  `apps/mobile/e2e/phone.spec.ts` (Playwright, Chromium at 390×844 with touch, a test daemon and
  the fake agent): a wrong and an expired link are refused with words; a real link pairs and the
  host lists the device "Bosun on iPhone" with its own token; Home shows Needs you, Projects,
  Bots, Automations and Groups with rows at least 44 px tall; a status report streams in with
  its table, chart and PR card; a decision card and an approval card are answered with one tap;
  a photo is attached and arrives byte for byte on the host; a card raised elsewhere shows the
  banner and the badge; pull to refresh; `@` in a group offers its members; a worker goes from
  working to done, its terminal text and its diff (the new file, +1 −0) open; Usage shows the
  month, today and a budget bar at 85%; the theme switches; a reload stays paired; a revoke on
  the host shows "no longer accepts this phone"; removing the host empties the store.
  Screenshots `m17-home.png`, `m17-chat.png`, `m17-project.png`, `m17-diff.png`, `m17-usage.png`.
  **iOS simulator** (iPhone 18 Pro, iOS 27): `sh apps/mobile/scripts/ios-build.sh` built on the
  first try (8.4 MB); the app was installed, paired with a test daemon over `ws://127.0.0.1` and
  over the Mac's Tailscale address, and kept its host across restarts (`m17-simulator.png`,
  `m17-capacitor-chat.png`, `m17-capacitor-keyboard.png`). The native spike built on the first
  try (1.3 MB) and did the same (`m17-native-chat.png`, `m17-native-keyboard.png`).
  **Measured** (each app on a fresh daemon with the same data, Capacitor then native): cold
  start to Home with data 1.03 s and 0.58 s; opening a chat 24 ms and 119 ms; scrolling 500
  messages with no frame over 34 ms in either; streamed text on screen a median 13 ms and 14 ms
  after it arrived; memory after ten chats 238 MB and 36 MB; app size 8.4 MB and 1.3 MB. The
  full table is in `docs/MOBILE-TRIAL.md`, the raw marks in `docs/trial/`.
  Found by running natively and fixed: an unsigned build could not save the host in the
  Keychain (builds are now signed to run locally); the keyboard covered the composer once the
  keyboard plugin was added; Home said "No bots yet" for a host that refused the phone.
- M16: `crates/bosund/tests/m16_usage.rs`: a recorded Claude Code result event leaves one row per
  model with the CLI's own cost, marked included for a sign-in; recorded Codex events leave
  tokens with cache reads split out and a cost estimated from the fixture price table; an
  OpenRouter account runs through the proxy against a stand-in server: the agent only ever holds
  the turn's token, the stand-in sees the vault key, the row carries the cost from the response
  (0.00417, not the price table) and its request id, a model with no reported cost is estimated,
  a dead token gets 401, the balance comes from the recorded key response and is asked for once
  in 10 minutes, the price table refreshes from the recorded models list; a Codex API account
  gets its provider config and a turn token, never the key; `usage_record` over MCP; a budget
  warns at 80% and holds at 100% with the card, allow once, stop and raise all behave, included
  costs are not counted, a new day starts clean; a routine over budget is held until answered; a
  usage limit the CLI reports is remembered and cleared by a good turn. Unit tests cover the
  price maths, the proxy's reading of JSON and streamed answers, and CSV, ranges and budget
  wording in the app. Playwright `usage.spec.ts` (two hosts, seeded days): a turn's cost on the
  message, a budget set in bot settings, the panel's bar and warning at 85%, the over-budget
  card and "Allow this once", an API key account added in Settings without the key showing, the
  Usage page's total, 30 bars, four tables, host and range filters, and the exported CSV read
  back from disk. Screenshots: `docs/screenshots/m16-usage.png`, `m16-budget-card.png`.
- M15: `crates/bosund/tests/m15_devices.rs`: a pairing link holds a code, not the host's token;
  pairing gives a 64-character token of the device's own and only its hash is in the database;
  the same link and a made-up code are refused; the token opens new connections and moves "last
  seen"; a second device has another token; revoke closes both of the first device's connections,
  its token is refused with "revoked", the other device goes on; a device can leave by itself; a
  link works one second before 15 minutes and not at 15; nothing is answered before pairing or
  auth; the host's own token is the local app from this machine and an "old link" from any other;
  unused links do not survive a restart, paired devices do. `m15_trust.rs` (temp config dirs, fake
  agent as `claude`): a project bot's first turn brings one card naming the folder and the bot;
  Deny runs nothing and writes nothing; Allow writes the flag and the turn goes on; no card the
  next time; another account is asked for itself and its config keeps what it had; a bot without a
  project is not asked; a Claude Code worker is refused on Deny (worktree and branch removed) and
  starts on Allow with project and worktree trusted; the next worker asks nothing. Unit test:
  trust read through parent folders, written without losing other settings, file mode 0600, a
  non-JSON file left alone. `m15_codex.rs` (fake app-server): a turn streams, the next resumes its
  thread, the server is started with Bosun's MCP URL and the account's `CODEX_HOME`, new threads
  get the bot's instructions, a failed turn shows the server's words, a missing program says so; a
  command request becomes a card with the command and reason, Allow runs it and lists the step,
  Deny declines; a file change is its own tool; "Always allow" needs no card next time; the older
  form of the question is answered in its words; an unknown request is refused and the turn goes
  on; a bot that never asks gets no card. Unit tests: notifications to events, failures,
  request and answer mapping. Playwright `hosts.spec.ts` (2 tests): a wrong code and an old-style
  link are refused with their own words, the real link pairs, the other host lists "Bosun on
  Studio" as online, the used link fails for a second machine (CLI), a revoke on the other host
  drops the app's connection and the row says "Access was revoked there"; the QR code in Settings
  is read from its pixels (jsQR) and gives the link, a phone-like client pairs with it and shows
  as online, the code is spent, Revoke (after asking) closes the phone's socket and its token is
  refused. Screenshot `docs/screenshots/m15-devices.png`. Real agents, one run each:
  `cargo test -p bosund --test smoke_real -- --ignored` tests `codex_round_trips_pong`,
  `claude_code_bots_take_a_turn_each_in_a_group`, `claude_code_runs_a_routine`: all passed. Full
  e2e: 17 passed.
- M14: `crates/bosund/tests/m14_control.rs`, on temp repos: a run command starts, its log and
  the port it printed are read, it stops (stopped, not failed), a command that exits non-zero
  shows failed with its code, an unknown name is refused, and after a daemon restart every
  command stands as not started while the old process is gone; removing a project stops its
  commands. Worktrees made by hand are listed, one whose folder was deleted is marked stale,
  pruning forgets only that one and keeps its branch. Pull requests come from a `gh` script that
  prints `tests/fixtures/gh_pr_list.json`: three PRs with checks, review and merge state, the
  worker on a PR's branch named, the answer cached (one call) until a refresh, `gh`'s own refusal
  shown as the error, and a missing `gh` said in plain words. Unit tests: ports found in output,
  recorded `gh` JSON to pull requests. Playwright `overview.spec.ts`: the page shows a working
  worker with its task, branch and +1, three recorded PRs (checks, review, draft, conflicts, the
  worker's name), a PR opened to its three checks, a run command started (log line, port link),
  stopped from the right panel and again from the page, a command that ends by itself, recent
  commits and the worker's start in Activity, four worktrees with the stale one pruned after
  asking (its branch kept), a message sent to the worker, the worker stopped and its worktree
  removed after asking. Screenshot `docs/screenshots/m14-overview.png`. Full e2e: 16 passed.
- M13: Rust unit tests: the lane function on six histories (linear, branch + merge, octopus,
  five parallel branches with lane reuse, criss-cross, a repeated parent), with a check that
  every line leaving a row arrives in the next; `status --porcelain=v2 -z` (renames, conflicts,
  spaces, tabs and accents in names, detached HEAD); unified diffs (renames, binary files, quoted
  names, "no newline" markers, cut at a line limit); `--numstat` joined with `--name-status`;
  labels from `%D`; paths outside the repo refused; which changed paths the watcher ignores.
  `crates/bosund/tests/m13_git.rs`, all on temp repos: status and diffs of an edit and of new
  files; stage, unstage, commit (refused with nothing staged or no message), discard (tracked
  file restored, new file deleted, `../x` and `/etc/hosts` refused and left alone), stash and
  pop, create and switch branch (bad names refused), a staged rename; the history of a repo with
  a merge, a tag and a second worktree (lanes `[0,0,1,0]`, labels, pages cut from one layout,
  current-branch filter, search by words and by hash); one commit (a merge shown against its
  first parent), commit and range diffs, a bad revision refused; a file in conflict marked and
  still readable; the same calls on a worker's worktree; push refused without a remote, then to
  a bare repo in the temp folder (first push sets the upstream; 1 ahead after a commit, 0 after
  the next push); a file edited outside and a commit made outside each send `git:<project>`,
  while files under `target/` and `node_modules/` send nothing, and a removed project is no
  longer watched. `apps/desktop/src/renderer/src/lib/diff.test.ts`: changed words, split rows,
  hidden line counts, token cutting, language by file name.
  `apps/desktop/e2e/source.spec.ts` on a temp repo with a merged branch, an unmerged branch, a
  tag and a second worktree: 8 rows in order, two lines out of the merge, three lanes, the four
  kinds of label; the merge in the panel (body, author, `search.ts +5 −0`), its file's diff,
  Esc back; ⌘-click for the diff between two commits with a file list; an edited file's diff
  (+2 −2, "Ahoy" marked as the changed word, syntax colours, a folded stretch, whole file on
  and off, split with old left and new right); a new file shown whole; stage a file and commit
  through the app, and the commit is on top with the `main` label; unstage; a commit and an edit
  made outside the app appear by themselves; discard asks first and restores the file; new
  branch, switch back, a bad name refused in words; stash and pop; search and the
  current-branch filter; "Commit and push" asks, then the bare repo in the temp folder has the
  commit and the row gets `origin/main`; "Review changes" from the panel, the Overview and the
  worker card opens the worker's worktree (branch `bosun/notes`, its new file, the worker icon
  on its label). A second test generates 10,000 commits with `git fast-import` and measures the
  numbers in the table above. Screenshots `docs/screenshots/m13-graph.png`, `m13-changes.png`,
  `m13-diff.png`.
- M12: `crates/bosund/tests/m12_panel.rs`: on a temp repo with a bare repo as its remote,
  `project.status` gives the branch, no upstream at first, then 2 ahead / 1 behind / 2 changed, and
  a worker's worktree with its worker id and +2 −0 against the default branch.
  `apps/desktop/e2e/panel.spec.ts`: the panel's sections and their order for a personal bot, an
  automation, a project chat (branch `main`, 1 to push, 1 changed, a worker row with +2 −0 that
  opens its terminal), the Overview tab (2 worktrees, activity), Source control, Settings (no
  panel) and a group; folding Items for personal bots leaves a project's open; dragging the edge
  gives 360, 420 (max), 260 (min), 340 px; `⌘.` and the header button toggle; after quitting and
  starting again the width and the folded section are as left. Screenshots
  `docs/screenshots/m12-panel-bot.png`, `m12-panel-project.png`. `pnpm check` passed; all 13 app
  tests passed.
- M11: `crates/bosund/tests/m11_bots.rs` (8 tests): settings are stored, checked (bad effort, a
  server named `bosun`, a bad name, a non-http URL, an unknown worker agent are refused) and
  survive a restart; model, effort and only the switched-on MCP server reach the agent; a bot falls
  back only to the accounts it names; a manager's worker gets the set model and a second worker is
  refused at the limit; the vault allow list hides and refuses other entries; skills on/off reach
  the prompt; memory files are listed, read, written and deleted and paths outside are refused;
  `routine.preview` gives words and 3 run times; `mcp.test` talks to a fake MCP server and reports
  dead ones; templates fill instructions and a paused routine and the bot says hello; a routine's
  own approval mode wins over the bot's. `apps/desktop/e2e/bots.spec.ts` (2 tests): a personal and
  an automation bot are made through the flow and each says hello; the flow offers no project bot;
  every settings section is edited and read back after the app is quit and started again; a cron
  routine is made with the form and shows its next runs; a manager's changed worker settings are
  used by its next worker. `groups.spec.ts`: rename, add and remove a member, `@` autocomplete
  inserts a member. Screenshots `docs/screenshots/m11-new-bot.png`, `m11-settings.png`,
  `m11-routine-form.png`. `pnpm check` passed; all 12 app tests passed (with the Docker one).
- M10: `crates/bosund/tests/m10_projects.rs` (4 tests): a database as M9 left it (two bots on one
  project, a project with no bot, a group bot, an open fence) comes up with one manager per
  project, the second bot personal with its memory, and SQLite refusing a second bot on a project;
  `project.add` makes exactly one manager, which says hello unasked; the same folder twice, a
  project bot through `bot.create` or `bot.update`, moving or deleting a manager are all refused;
  a folder without git is refused until `init_git` (temp folder only); project settings are stored
  and a worker's worktree lands in the set folder with the copied file and the setup script's
  output, and a failing setup script leaves no worktree or branch; `project.remove` leaves the
  repo, the worktree and the branch, and writes the manager's memory to `.bosun/pm-memory-<date>.md`.
  App: `apps/desktop/e2e/projects.spec.ts` (add a project from a temp repo through the dialog, the
  manager says hello, badge and sections in the sidebar, each tab, every project setting, a refused
  path, the manager's settings, a personal bot's settings page and Back, remove with files still
  there); screenshots `docs/screenshots/m10-sidebar.png`, `m10-project.png`, `m10-settings.png`,
  `m10-new-project.png`. One real-agent turn happened by accident while writing the test (the
  dialog first defaulted to Claude Code instead of the default agent): a real manager said hello
  in a temp repo. The dialog now leaves the agent on "Default agent".
- M9: `crates/bosund/tests/m9_hosts.rs` (2 tests): two daemons on different ports and homes keep
  their own bots and both chat; a pairing link opens its host; another host's token and a forged
  link are refused; bad addresses are refused. Link parsing is unit-tested in Rust and TypeScript.
  App: `apps/desktop/e2e/hosts.spec.ts` starts a second daemon, refuses a wrong-token link, adds the
  host with the real link, shows both hosts' bots under their labels, chats on each (each message
  only on its own daemon), finds the host saved with mode 0600 and removes it; screenshot
  `docs/screenshots/m9-hosts.png`. Image, by hand once: built for arm64, `/health` ok, `bosun --link`
  reached it from this Mac, a forged link got "wrong token", host id and token survived a restart,
  `claude --version` ran inside; the container and its volume were removed after.
  `scripts/docker-bosund.sh multi` built both platforms and `bosund --version` ran on each
  (amd64 under emulation).
- M8: `crates/bosund/tests/m8_computers.rs`. In every run, on an in-memory sandbox: a shell and a
  desktop sandbox are made on first use and the command runs in the shell; a bot without a computer
  is refused; idle ones stop and start again on use; a desktop removed behind the daemon's back and
  a sandbox from an older image are made again; deleting the bot removes both. Team bots share a
  shell and keep their own desktops, and removing one wipes its folder even while the shell sleeps.
  A screen key works once, a watcher and a controller get different sockets, control is refused
  while the bot works, and every screen and browser tool of the bot is refused while the owner
  holds control. With Docker (ignored by default, passes here in about 15 s once the image is
  built): both containers' limits and single disk read back from `docker inspect`, no published
  port; from the shell there are no screen sockets, no DevTools port, no browser profile and no
  browser process; a page opened and read, a screenshot, `computer_observe` returns a 1280x800 PNG;
  a small VNC client through `/screen/<key>` gets frames, a watcher's click is ignored and a
  controller's click lands; `file://` and `chrome://` pages are blocked; a download is carried into
  the shell by `browser_downloads`; vault cookies in the browser only after approval; a snapshot;
  idle stop with `/data` kept; two Team bots; every container and volume gone after delete. App
  (Docker): `apps/desktop/e2e/computer.spec.ts` (bot opens a page, the live screen shows it in the
  panel, a watcher's click does nothing, take control, the click lands, hand back, large view, the
  Computers overview, stop, remove, choose Team); screenshots `docs/screenshots/m8-computer.png`,
  `m8-computer-large.png`, `m8-computers.png`. Two reviews (security, whole diff) were run on the
  first version; the security one blocked it and led to the shell/desktop split.
- M7: unit tests in `crates/bosund/src/vault.rs` and `cookies.rs` (seal/open, wrong key, tamper,
  key file mode, redaction, origin rules, RFC 6238 codes, v10 cookie values).
  `crates/bosund/tests/m7_vault.rs` (3 tests): without approval nothing is returned or sent; after
  "allow" the key reaches the entry's site only and is `[redacted]` in the chat; another origin and
  another bot get nothing; login as Basic; "always" skips the card; Auto mode allows a plain call
  lets the harness decide (the fake plays Claude Code's auto mode); "never" blocks the tool; a routine's card expires after 30 minutes;
  cookies imported from a fixture Chromium database made in the test. App:
  `apps/desktop/e2e/vault.spec.ts`; screenshots `docs/screenshots/m7-vault.png`, `m7-vault-card.png`.
  Real smoke: `cargo test -p bosund --test smoke_real claude_auto_mode -- --ignored`
  (an Auto bot on real Claude Code runs a plain shell command with no card).
- M6: `crates/bosund/tests/m6_groups.rs` (3 tests): two mentioned bots reply in mention order, the
  last speaker answers an unaddressed message, `@all`, catch-up text; bot A asks bot B and B's answer
  is in A's turn, no chains, unknown bot refused; group memory written by one member is read by
  another and sits in its system prompt, own memories stay apart, hand-off creates or moves an item
  and starts the other bot. App: `apps/desktop/e2e/groups.spec.ts`; screenshot
  `docs/screenshots/m6-group.png`.
- M5: `crates/bosund/tests/m5_routines.rs` (4 tests): cron fires once per slot with a fake clock,
  survives a restart, skips a missed run, pause stops it; webhook refuses a bad or missing signature,
  a filtered event starts no turn, a repeated item is skipped; GitHub events from recorded `gh` JSON;
  one-off time, watched file, test run, run now, bad cron refused, routine made by a bot over MCP,
  project-manager routines. App: `apps/desktop/e2e/routines.spec.ts` (list, run now, run history,
  pause); screenshot `docs/screenshots/m5-routines.png`.
- M4: `crates/bosund/tests/m4_workers.rs` (4 tests): worktree + branch + copied `.env`, terminal
  snapshot and stream over `/term/<id>`, done card and report turn, follow-up by bot and by keys,
  memory in the repo, remove cleans the worktree, repo fence, failed worker, PR card from a recorded
  `gh` answer, workers closed on restart. App: `apps/desktop/e2e/workers.spec.ts` (chip, sidebar row,
  live terminal, done, remove); screenshots `docs/screenshots/m4-terminal.png`, `m4-worker-done.png`.
  Real smoke passed once: `cargo test -p bosund --test smoke_real claude_code_worker -- --ignored`
  (Claude Code wrote `hello.txt` in its worktree and exited, 4 s).
- M3: `apps/desktop/e2e/app.spec.ts` (3 tests): create a bot, streamed reply with table, chart and PR
  card, answer a decision card, item appears in the panel; palette, find, theme; 500-message chat.
  Screenshots `docs/screenshots/m3-empty.png`, `m3-card.png`, `m3-main.png`, `m3-light.png`, reviewed
  against the calm rules in `docs/DESIGN.md`. Measured: cold start 391 ms and 1036 ms (two runs,
  target 1.5 s); typing: 214 frames, worst 10 ms, none over 34 ms.
- M2: `crates/bosund/tests/m2_agents.rs` (streaming, rich block, card question + resume, approval
  card that blocks nothing else, memory/items over MCP, usage-limit fallback). Real smoke tests
  passed for both CLIs: `cargo test -p bosund --test smoke_real -- --ignored` ("pong" round trip).
- M1: `crates/bosund/tests/m1_core.rs` (signals reach a second client, restart keeps data, wrong token
  refused); `bosund` + `bosun status/bots/send/rpc` run by hand on a temp `BOSUN_HOME`.
- M0: `pnpm check` green; `target/debug/bosund --version` prints `bosund 0.1.0`; `pnpm --filter desktop dev`
  started an Electron process; Playwright screenshot `docs/screenshots/m0-window.png`.

## What failed or was left out
No milestone of phase 1 or phase 2 (M10 to M18) ended partial or blocked. No check was abandoned after three tries. What was not done
or not proven, by milestone, is in the "Gaps" of the table above. The ones that matter most:
- Never run, by the plan's rules: the Keychain path of the vault, a real browser cookie import, the
  start-at-login installer.
- Only run against the fake agent: interactive workers, and Codex's approval requests. Real Claude
  Code and Codex ran in the smoke tests only (a round trip each, one worker, one approval judge,
  one group exchange, one routine run).
- Claude Code folder trust changed after the first real use (see "After phase 2" below): the
  M15 trust card is gone.
- Usage and cost (M16) never touched a real provider: by the plan no real key was used and no
  API or OpenRouter call was made, so the proxy and OpenRouter's reported costs are proven only
  against a stand-in server.
- The phone app (M17) never ran on a real phone: that needs an Apple developer team to sign it.
  In the simulator nobody could tap or scroll by finger (the tool for that asked for an approval
  and nobody was there), so scrolling and typing were driven by code; the QR scanner and the
  photo picker were never opened natively. The native spike's long frames while typing (worst
  39 to 49 ms over three runs) were not explained. No push notifications, by the plan: the design
  is in `docs/MOBILE.md`.
- Source control has no pull, fetch, merge or rebase, and push only ever went to a bare repo in
  a temp folder. Git write actions were never run on Bosun itself or any real project.
- Helium and Safari cookies, the Apple `container` provider and libghostty-vt were not built.
- Docker checks (M8 computers, the daemon image) are not part of `pnpm check`.

## Left on this Mac outside the repo
- Rust toolchain from rustup (`~/.cargo`, `~/.rustup`).
- Docker images `bosun/computer:<hash>` and `bosun/bosund:latest`, and their base images. No
  containers or volumes are left. Remove with `docker rmi`.
- Playwright's Chromium for the phone test, in `~/Library/Caches/ms-playwright`.
- In the "iPhone 18 Pro" simulator: the two trial apps and their Keychain entries (the test
  daemon's host). Remove with `xcrun simctl uninstall "iPhone 18 Pro" dev.bosun.mobile` and the
  same for `dev.bosun.native`. The simulator is shut down.
- Nothing in the Mac's Keychain, nothing in `~/.bosun` from tests (they use temp homes).

## Next three steps
1. Use it for a day with real agents: `cargo build --release`, `pnpm dev`, make one project and
   one automation bot, and note what breaks. Add
   one API key account and check a turn's cost on the Usage page against the provider's own.
2. Put the phone app on a real iPhone: pick an Apple developer team in Xcode for `apps/mobile`,
   pair over Tailscale, and check by hand what the simulator could not show (scrolling by finger,
   the keyboard, the QR scanner, the photo picker, coming back after the socket was closed). Then
   swipe-back and push notifications, path A in `docs/MOBILE.md`.
3. Run the paths this run was not allowed to and close the biggest desktop gaps: the vault key in
   the Keychain, a cookie import from a real browser profile, the start-at-login installer, a
   second real machine paired over Tailscale; then pull and fetch in Source control.
- **Demo mode** (Settings > General): the app switches to a second daemon on `~/.bosun/demo`,
  seeded with four projects (real git repos with history, branches and tags), personal bots,
  automations, two groups, folders in the sidebar, chats that use every block kind, pending
  cards of each kind, live fake workers, usage, budgets, vault entries and devices. Every agent
  is the fake harness; nothing reaches GitHub, real accounts or `~/.claude`. The demo folder is
  wiped and seeded again on every start. Turning it off stops the demo daemon and goes back to
  the owner's own. `e2e/demo.spec.ts` walks it in dark and light (`DEMO_SHOTS=<dir>` keeps the
  pictures). Gaps: the chart's last x label is clipped (as before); the Harbor panel's Pull
  requests lists workers' PR links only, so it is empty there.
- **Chat never grows sideways**: every chat block stays inside the chat column on desktop and the
  phone. A hand-off or "Messaged X" line wraps and shows two lines of its summary until clicked;
  long words and URLs break inside their card; markdown tables and code scroll in their own box;
  tool steps, routine lines and errors are capped to the column. `e2e/wrap.spec.ts` checks a long
  hand-off, a long URL, wide code and a wide table at two window sizes (screenshots
  `docs/screenshots/chat-wrap-{dark,light}.png`). The main bot's rules now say a project's run
  commands are added by its manager with `run_add`, so it hands them over instead of telling the
  owner to paste them in Settings.

## Launch page (2026-12-12)
`apps/landing`: the "get an email at launch" page, live at https://bosun.sudolabs.nz. Black page,
the bot face (a plain-JS port of `BotFace`) as the focus: it follows the pointer, reads along while
an address is typed, looks confused at a bad one, thinks while sending and celebrates when it lands;
left alone it shows thinking, coding, done. One email field. A Node server with no dependencies
keeps addresses in SQLite. Runs as the Dokploy compose app "Launch page" in project Bosun on the control host (domain set in
Dokploy), public through the Control Droplet tunnel. Ship a change with `BOSUN_DEPLOY_HOST=user@address apps/landing/deploy.sh` (the Dokploy host),
then Deploy in Dokploy. The teaser (76 s, 1080p) is on R2 at https://cdn.sudolabs.nz/bosun/bosun-teaser.mp4 (bucket `sudolabs`, with a poster); "Watch the teaser" top right plays it in a dialog and only loads it when pressed. Sign-ups: https://bosun.sudolabs.nz/admin (behind Cloudflare Access, "Allow Cyris Only"; the server checks the Access token too) lists them and downloads a CSV. Share image and icons are rendered from `apps/landing/og/` with `og/render.sh`. The layout is checked from 320×568 to 2560×1440, phones on their side included. Below the form a "Coming soon to" row lists macOS, Windows, Linux, iOS and Android, as the teaser ends; the footer links to https://sudolabs.nz. Sign-ups pass Cloudflare Turnstile (widget "Bosun launch sign-up", invisible unless Cloudflare wants a click); its secret is `TURNSTILE_SECRET` in the Dokploy app's Environment tab. Tests: `pnpm --filter landing test`.
Gaps: no confirmation email, so anyone can add someone else's address.

## One library for skills, MCP servers and tools (2026-12-13)
- **Library** in App settings: Skills, MCP servers and Tools pages. Each has search, a bot filter
  and Add; rows show name, description, a health dot, the token cost and who uses it; an item
  opens beside the list (over it below 1000 px, with Back): Used by (All bots, Some with a switch
  per bot grouped Projects/Bots/Automations, None), Setup (SKILL.md editor with preview; MCP
  fields with vault secrets and Test connection; the tool install page) and Delete asked in place.
  Skills are written new or imported from a folder, a .zip, a GitHub link or `~/.claude/skills`.
- **A bot's Skills and tools section** is switches for what it has, the token total, "Add from
  Library…" and "Open in Library".
- **Turns**: Claude Code loads its skills natively through a per-bot plugin folder, Pi with
  `--skill`; Codex kept a short index in the prompt (it loads them itself now, see "Codex, finished"). MCP servers come from the Library.
- **Main bot**: `library_list`, `library_skill_add`, `library_mcp_add`, `library_give`,
  `library_delete`; quiet changes leave an "Added X to Y · Undo" line.
- **Migration 013** moves old per-bot skills and servers in once (old files kept).
- Tests: `m31_library.rs` (5), updated m11/m15/m19/m21/m25; e2e `library.spec.ts`, updated bots,
  settings and layout specs. Screenshots `docs/screenshots/library-*.png`.
- Gaps: Codex has no native skills (it has since, see "Codex, finished"); a skill's files beside SKILL.md are listed but only SKILL.md
  is edited in the app; private GitHub repos are not importable.

## Settings shell and shared parts (2026-12-14, branch `cleanup-settings`)
- **App Settings**: a nav with group headings (App, Library, Models, Security, Machines) and a
  "Usage and budgets" link; "Find a setting" searches pages and rows by name and other words and
  jumps to the row with a one-time ring. The page column starts at the nav (720 px for forms,
  1100 px for the Library). Below a 900 px window the nav is a drawer behind a menu button.
  Devices (paired with this Mac, pairing) is its own page beside Hosts.
- **Parts**: `SettingsGroup` (title, one line, Learn more), `SettingsRow` (stacks under 420 px),
  `EmptyState`, `ConfirmDelete` (asked in place, now also for vault entries and routines),
  `Disclosure`, `SettingsSheet` with `lib/sheet.ts`, and `lib/summaries.ts` (one line per section
  for folded rows, with unit tests).
- **Library pages**: primary Add opens in the detail column; rows have the kind's icon with the
  health dot; the first item opens beside the list when wide; empty states have Add and, for
  skills, Import from ~/.claude/skills; Tools shows who has a tool once (Used by), with the
  simulators under the list.
- **Sections**: Instructions and Memory show a peek or a count with Edit/Open into the sheet; a
  routine's form opens in the sheet; long hints are one line plus Learn more.
- Tests: `settings-shell.spec.ts` (2), `summaries.test.ts`, `settingsIndex.test.ts`; updated
  bots, projects, settings, layout and hosts specs. Screenshots `docs/screenshots/settings-shell-*`
  and `settings-sheet-*`.
- Gaps: the search index lists app Settings only, not a bot's sections.

## Right panel modes and Files (2026-12-14, branch `cleanup-dec`)
- **Modes from header icons**: Overview, Browser, Files and Source control (projects), Terminal,
  Computer (automations). Open icon in ink; a click on it again hides the panel; ⌘1 to ⌘6, ⌘.
  hides and shows; ⌘⇧. or the expand button gives the panel the whole window with the chat as a
  48 px strip. Width per mode (Overview 420 to start), mode per chat, folds per kind of chat, all
  remembered. A bot opening a page switches to Browser only when the panel is hidden or on
  Overview ("Opened by <bot>" for a few seconds); otherwise the icon gets a dot.
- **Overview** is one column of folds with a summary on each folded row (`lib/summaries.ts`) and a
  quiet "Settings" label before the settings folds; the separate Settings tab (`SettingsPage.vue`)
  and the Activity list are gone. Instructions, memory and routines edit in the sheet.
- **Terminal** and **Computer** are modes (`TerminalDrawer.vue` is gone). Worktrees moved to the
  foot of Source control.
- **Files**: daemon `file.tree`, `file.read`, `file.write`, `file.find` and a `files:<project>`
  signal from the folder watcher; paths stay inside the project (no `..`, absolute, `~`, `.git`,
  no write through a link); a stale save is refused. The app has a tree, tabs and a CodeMirror 6
  editor (its own chunk, loaded on first use), ⌘S, ⌘P, a dirty dot, live reload of a clean file
  and "changed by" with Reload or Keep mine for an edited one.
- **Phone**: a project's screen has a segmented strip: Overview, Files (read only), Terminal.
- Tests: `crates/bosund/tests/files.rs` (2, traversal included); desktop e2e 49 passed, 1 skipped
  (computer skipped without Docker); phone e2e: the files and terminal strip pass; its photo
  attachment step fails on this branch before this change too.
- Gaps: there is no bot tool to open a file, so Files only gets a dot; a worktree outside the
  project folder sends no `files:` signal; "changed by" names the working worker or bot, a guess;
  a group has no Usage fold; with the panel expanded the mode icons are hidden (⌘1 to ⌘6 still work).


## `/` in the message box (2026-12-14)
- **Picker**: `/` at the start of a line lists the bot's skills (from the Library, `bot.skills`,
  with descriptions; in a group each member's, by member) and Bosun's commands: `/clear` (the
  clear dialog), `/compact`, `/model` and `/thinking` (open the run menu), `/approvals` (opens
  its menu), `/remember <fact>` (`memory.add`, no model call), `/forget` (opens Memory), `/usage`
  (the bot's spend in one line), `/stop`. Filtered by name, letters in order or description.
- **Skills**: a picked skill is a chip; `chat.send {skill}` is checked against the bots that
  answer, stored as a `skill_use` block and drawn as a chip in the bubble. Claude Code gets
  `/bosun:<name> <text>` as its prompt (documented for `-p`); Pi is told the skill's
  name and file first (Codex too, until it got `$<name>`: see "Codex, finished"). An unknown `/word` is plain text; `//` sends a literal slash.
- **Phone**: the same list in its composer (skills, `/clear`, `/compact`, `/remember`, `/usage`,
  `/stop`).
- Tests: `m32_slash.rs` (2), `slash.test.ts` (7), `e2e/slash.spec.ts` (2).
- Gaps: the native `/bosun:<name>` prompt was not run against the real Claude Code (no quota);
  the phone picker has no e2e test of its own (typecheck and build only); in a group `/usage`
  opens the Usage page instead of a line.

## Real smoke tests after the cleanup (2026-12-14)
- The shared test start points Claude Code, Codex and Pi at the fake agents, so `smoke_real.rs`
  had been passing on fakes since the run-picker change; it now starts the real CLIs itself.
- `cargo test -p bosund --test smoke_real -- --ignored`: 7 passed on the real Claude Code (Haiku)
  and Codex, including the new `claude_code_cleanup_journey`: a Library skill run natively
  (`/bosun:flamingo` → "FLAMINGO"), clear chat with a real summary that kept the fact, recall after
  the clear ("Teal"), `memory.add`, `memory.tidy` and `chat.compact`.

## Review fixes on the cleanup (2026-12-14)
- Skills are laid out for agents as copies with only harmless front matter (no `allowed-tools`,
  `hooks`, `shell`, `context`, `agent`, `model`); the Library notes what Bosun ignores.
- The Files mode refuses `.git` in any case.
- A project bot's summaries, journal and archive are in `.bosun/memory/<bot>/` (older shared
  files move in); the journal is gitignored. `chat_search` only finds what a group said after the
  bot joined (migration 014).
- Idle compaction measures the last model call's prompt (`message.usage` of the last assistant
  event), not the turn's summed usage, and waits per chat and bot. A quiet `/compact` no longer
  marks a memory change as told.
- A bot's MCP server that fails the library's checks stays its own and keeps working; the start-up
  moves log failures and retry next start instead of stopping the daemon.
- Clear refuses when nothing was said since the last divider. Tidy-up, quiet compaction and a
  clear's summary don't wait on budget, limit or sign-in cards (a clear archives without a
  summary and says why). Tidy runs the cheapest listed model for every agent, low effort; an
  unparseable plan isn't retried until memory changes.
- The earlier-chats index and skills list stay as the session saw them (changes come as a note);
  a restart during a usage-limit wait says what the message waited for.
- **Built-in tools per bot** (CLEANUP-PLAN §3): Browser, Computer, Workers, Vault requests and
  Messaging other bots are items on the Library's Tools page ("Built into Bosun", their tool
  names, a token cost) with the same Used-by switches, and a "Built into Bosun" list with a
  switch each in a bot's Skills and tools. Off: the bot's next turn isn't offered those MCP tools
  and a call is refused. The main bot always keeps Messaging and Vault requests.
- ⌘F in the Files editor is the editor's own find; ⌘F with focus in the Overview filters its folds
  by title and summary; ⌘1–⌘6, ⌘. and ⌘⇧. do nothing while Settings, a sheet or the palette is
  open. `LocalToolsSettings.vue` is `ToolSetup.vue`.
- Papercuts: the Library's narrow Back names its list ("All skills"); a settings list inside a
  panel fold is plain rows with hairlines, not a framed card; the slash picker shows a fade when
  more rows are below; layout shots are `layout-source-mode`, `layout-overview-mode`,
  `layout-settings-fold`.
- Second review round:
  - A bot's own MCP servers that couldn't move into the Library no longer block saving its
    settings (sent back unchanged, not checked again); its Skills and tools fold lists them under
    "Its own MCP servers" with why, Move to Library and Remove (`library.take_mcp`).
  - Run commands (`run_*`) and Simulators (`sim_*`) are built-in groups too (seven in all). A bot
    with something off gets one line in its prompt naming what is off.
  - Start-up: settling projects logs and carries on; each library move step is marked done on
    its own, so a retry never turns back on what the owner switched off. Project memory moves
    once at start (and when a repo is added), not on every path lookup.
  - Tidy's cheap model: only a priced model (above nothing) from the bot's own model's maker and
    cheaper than it; else the bot's own.
  - An older session's snapshot is filled in once and stored.
  - A group clear writes its summary files only after every member is done.
  - Skill files past 5 MB are named in the Library ("Not given to the bot: …").
  - Panel keys also wait while the new bot, project or group dialog is open, or while typing in
    the chat's find bar.
  - Pull requests say "Not on GitHub" / "Not signed in" / "gh not installed" in the fold summary.
    e2e runs a stand-in `gh` by default. Light-mode shots wait for the theme's 150 ms ease (the
    faint buttons in the light Overview shot were a half-drawn frame, not the tokens).
  - The image tool picks its model before its install job ends (a race seen under load).
- Third review round: a clear takes back every summary file when anything after them fails
  (group file, sessions, archive); a project repo that is gone at start is not made again;
  kept servers are listed by their stored name and saving with one switched off works; pricing
  prefers an exact id over a `:free` variant; Remove on a kept server shows its error; the Tools
  page's simulator section is "Simulator devices".
- Tests: `pnpm check` passed (377 Rust tests, 85 unit tests); desktop e2e 51 passed, 1 skipped.

## Sections in the bot list (2026-12-14, branch `sidebar-sections`)
- A sections rail on the far left of the sidebar: a tile a section (icon, name, count or amber
  needs count), the picked one lit, a `+` tile for a new one. The list beside it shows that one
  section: its folders and rows. Tiles are made, edited (name and icon), moved (drag, Alt+↑/↓,
  menu) and deleted (contents move to a section the owner picks). The rail hides and shows (foot
  button, ⌘⇧S, remembered); hidden, the section name above the list switches. Rows and folders
  move by drag onto tiles, folders or rows, or "Move to". Search looks in every section.
  Something made on this desktop lands in the section on screen.
- The layout is on the daemon (`side.get` / `side.set` with a version, `changed {topic: "side"}`,
  sections carry an `icon`), so the phone's Home shows the same sections as a strip of chips.
  Folders kept by the desktop before move to the host on first read. The demo seeds a layout.
- Tests: `crates/bosund/src/side.rs` (checks, icons), `tests/m33_side.rs` (save, version, signal,
  pruning), `packages/ui/src/lib/side.test.ts` (tree, sorts, moves), the desktop's
  `lib/side.test.ts` (carrying old folders), the sidebar e2e in `layout.spec.ts` and the phone e2e.
  Other e2e tests start with one "All" section.
- Gaps: no editing on the phone; a drag cannot move a row to another host; the phone's first e2e
  test fails at the attachment check (an image is now drawn as a picture, not an attachment
  block); this branch does not touch that.

## Review fixes on `todo-batch` (2026-12-14)
- **A paid key always asks**: `bot_create` / `bot_update` from the main bot post a card whenever the
  source they settle on (named, or picked because only a key has the model) is an API key the bot
  was not already on. Sign-in and servers on this Mac don't ask. The card says the key is paid per
  use. Test: `m31_agents::the_main_bot_asks_before_a_bot_runs_on_a_paid_key`.
- **Send now in a group** stops the older message's other responders from running first; they
  answer after the steered message. Send now cancels only the turn running when it was pressed.
  Test: `steer::send_now_in_a_group_goes_before_the_other_responders`.
- **Queue after a restart**: waiting messages under an hour old are queued again; older ones show
  "Not sent · Send again" (`chat.resend`). Test: `steer::waiting_messages_survive_a_restart_and_old_ones_wait_for_send_again`.
- **Queue UI**: a waiting message is only in the tray; it joins the chat when its turn starts
  (`composer.spec.ts`).
- **Shells**: the environment is an allowlist (no `BOSUN_*`, agent keys or proxies); "Allow shells
  from paired devices" in Settings › Devices, off by default, gates `shell.*` and a device's
  terminal stream to a shell; only this Mac can switch it. A test daemon's `BOSUN_SHELL` is a plain
  shell with the prompt `$ ` (no host or user name in pictures). Test: `m34_shells` (env, 9th shell
  refused, device refused until allowed).
- **⌘`** is the app menu's Terminal › New Shell accelerator (IPC to the renderer), with the page's
  own key handler (by `key` or `code`) as a fallback; one press opens one shell. e2e:
  `panel-head.spec.ts`.
- The comment that bots hold no RPC token was wrong: host bots run as the owner and could read
  `~/.bosun/token`. Recorded as a known risk in DECISIONS; not redesigned.
- **Read marks stop at finished messages**: `chat.read` clamps `seq` to the newest finished message,
  and sending reads only up to it, so a reply that was streaming is unread when it ends. Test:
  `unread::a_streaming_reply_is_never_marked_read`.
- **Hero figures**: context is the last model call's prompt size as the agent reported it
  (`UsageTotal.context_tokens`), hidden when unknown; speed is marked "≈" with a tooltip on what it
  measures. Test: `m16_usage::a_reply_keeps_how_full_the_context_was`.
- Round 2: the device-shells hint says it gates interactive terminals only (run commands are not
  affected); read marks stop below a streaming reply even when queued messages follow it; a group
  message half answered at a stop gets its other bots after the restart (under an hour);
  `chat.resend` is one conditional update (two at once send once); the phone shows "Not sent ·
  Send again"; a list's preview skips messages not yet sent; the Terminal menu sits before Window;
  a shell gets `LANG=en_US.UTF-8` when the daemon has none. Tests in `unread.rs`, `steer.rs`,
  `m34_shells.rs`, `panel-head.spec.ts`.

## Isolation: where a bot runs (2026-12-14, in progress)
- **In its own computer (Isolated VM)** now runs (`vm.rs`), on microsandbox (libkrun) through
  its `msb` CLI: one VM per bot (`debian:trixie-slim`, no Node), made on its first run, with
  Claude Code (its install script) and Codex (its musl release) installed on the VM's disk, about
  a minute. A VM made earlier on `node:22-bookworm` is remade on its next message (the image is
  part of its stamp); its sign-ins are in `/bosun-state` and stay.
- **Memory goes back to the Mac**: stock microsandbox never returns a VM's freed memory (issue
  #1938). Patched build (libkrun fork, balloon free-page reporting replaces freed 2 MiB blocks,
  port of libkrun PR #931) at `~/PROJECTS/microsandbox-patch`, installed as
  `~/.microsandbox/bin/msb` (stock kept as `msb.stock`). Measured, 1.5 GB used then freed: stock
  stays at 2.3 GB, patched drops to 261 MB in 40 s. Idle VM about 220 MB; agents idle about
  150 MB; a working Claude Code session 370 to 500 MB. Inside: its working folder and bot folder (read-write, at the same paths),
  the owner's added folders, the skill library (read only), and `/bosun-state` for the agents'
  config. Network: DNS, the public internet or only the owner's sites (matched by TLS name,
  `--net-strict=false`), and on this machine only the daemon's port as
  `host.microsandbox.internal`; private networks, metadata and other local ports are refused.
  The agent runs through `msb exec --stream` (without `--stream` msb holds output until the
  program exits, which hung every turn). A change of folders or sites rebuilds the VM.
- Real run (`smoke_real_vm_runs_claude_code_inside`, ignored by default): the daemon made the VM,
  installed the agents and ran Claude Code inside, which answered "Not logged in" and Bosun showed
  its sign-in card, in 15 s with the image cached. Measured by hand: a VM boots in about 5 s,
  `msb exec` takes 0.4 s.
- **Signing in inside the VM**: a VM bot's "Signed out" card runs the agent's own login inside
  its VM (`claude auth login --claudeai`, or `codex login --device-auth`) and shows the sign-in
  page (only an address on the agents' sign-in sites), Codex's one-time code, or for Claude Code
  a box for the code its page ends with, which goes to the login's input (`card.answer` with
  `code:`). The sign-in is kept in the VM's `/bosun-state`. Tested with the stand-ins end to end
  (paste, signed in, the turn goes on); with the real microsandbox the card got Claude Code's
  claude.ai page and the code box. The owner has since signed in a real VM bot this way. Codex's
  device login was only seen printing its page and code by hand.
- **One Claude Code token for every VM** (`vm_token.rs`): Claude Code's sign-in rotates its
  refresh token, so copies of one sign-in log each other out (the Mac's included). A VM bot's
  "Sign in again" now runs `claude setup-token` in a terminal inside its VM (it shows nothing
  without one), shows the page, takes the pasted code and keeps the one-year token it prints,
  sealed with the vault key outside the vault's entries (no bot can be given it). Every VM turn
  gets it as `CLAUDE_CODE_OAUTH_TOKEN`, passed to `msb` by name only so it is never in a process
  list. A VM's own older sign-in is overridden by it. A token that stops working signs the bot out
  again and the next sign-in replaces it. Tests: `isolation`, `vm_token` unit tests. A real
  setup-token run to the end: not yet (needs the owner).
- While a VM is made or its agents installed, the turn shows "Setting up this bot's own
  computer…"; the reply takes its place. Workers show nothing yet.
- A saved session the agent can't find (a bot that ran on this computer, then moved into its VM)
  no longer fails as `error_during_execution`: the turn starts a new session, told the chat so far.
  Claude Code's own error text (`errors`) is shown when its result has none.
- A VM sees a stale copy of a file the daemon deletes and writes again in a shared folder, so
  each try of a turn writes its MCP config under a new name (the retry above failed with "MCP
  config file not found"). Deleting a bot removes its VM. A failed clear shows its error in its
  own chat only (it used to show in every chat).
- A failed try's own error line ("Not logged in · Please run /login") no longer stays in the reply
  when the turn goes on after a sign-in card, a usage-limit wait or a new session.
- VM gaps: no "Set up" button for microsandbox (the card says it isn't set up);
  Pi can't run in a VM; Codex with an API-key account and Claude Code with a local model don't
  work inside yet; a daemon bound only to a non-loopback address isn't reachable from the VM;
  workers in a VM (terminal through `msb exec -t`) were only run against the stand-in; the
  harness's variables are passed as `msb exec -e` arguments, visible in the process list.
- Each bot has a "Where it runs" choice in its Overview (Running group), written for people who
  have never heard of a sandbox, with a "Learn more" that explains it as a helper in your house:
  **On this computer** (default, as before), **In a sandbox**, **In its own computer** (shown as
  "Coming soon", refused if chosen). The research and plan are in `docs/SANDBOXING.md`.
- **In a sandbox** works for chat turns and workers on macOS (Seatbelt, `sandbox-exec`) and Linux
  (bubblewrap). The agent can write its project, its own bot folder, temp, its agent's config dir,
  package caches, the repo's git dir and any folder the owner adds. It cannot read Bosun's home,
  SSH/GPG/cloud keys, keychains or browser profiles, cannot write the repo's git hooks and config or
  the agents' settings, hooks and instructions, and gets a clean environment (no daemon secrets).
  Its network goes through a per-run gate (`egress.rs`) that refuses this machine and its network
  (loopback, private ranges, link-local and cloud metadata, CGNAT) and, if the owner lists sites,
  anything off the list. Claude Code's and Codex's own sandboxes are turned off inside it (they
  can't nest under Seatbelt).
- `host.isolation` says what a host can run and why not. A level the host can't run is refused
  when chosen.
- Tests: `tests/isolation.rs` (a sandboxed bot loses Bosun's data, env secrets and private
  network and keeps its folder; a sandboxed worker still commits on its branch and can't plant a
  hook), unit tests in `egress.rs` and `isolation.rs` (a real Seatbelt run), `settings.spec.ts`.
- Fixed on the way: a worker's `--model` went before the last argument, which split a one-shot
  Claude Code worker's `-p task`.
- Gaps: (Linux network walled since 2026-12-18, see above); the subscription key swap (agent holds a placeholder,
  the gate swaps the real token) is not built; moving computers to microsandbox is next; never run with a real agent; blockers for running bots elsewhere are listed
  in `docs/SANDBOXING.md`.

## Owner's next list (2026-12-15)
- **Still faces**: Settings > Appearance > "Still faces" stops every bot face blinking, glancing
  and moving (kept in local storage like the face look); a face still shows its state, and a
  still face leaves the shared animation loop. Test in `faces.spec.ts`.
- **Finish sound**: Settings > General > "Sound when a bot finishes" (on by default) and a pick of
  five tones (Chime, Ding, Pop, Bubble, Marimba) made with Web Audio, no files. It plays when a
  bot's status goes from busy to idle on any connected host; picking one plays it. Kept in local
  storage. Test in `sounds.spec.ts`.
- **Bot pictures**: a bot's edit panel (click its face in Overview) has "Upload a picture". A
  crop dialog frames it (drag, wheel or slider zoom up to 4x, arrow keys, turn a quarter, flip,
  dark or bot-colour fill behind see-through parts) with live previews, and saves a 512 px WebP.
  The daemon checks it is PNG, JPEG or WebP under 2 MB, keeps it in `<home>/avatars/<bot id>`
  (outside the bot's folder, so its agent can't change it), and the bot carries a hash
  (`avatar`); the app fetches each picture once per hash (`bot.avatar`) from the bot's own host.
  Every face of that bot shows it, with a ring in the state's colour while it works or waits.
  "Use the face" takes it away; deleting the bot deletes it. Tests: `m1_core` (daemon),
  `avatars.spec.ts`.
- **Who each bot may message**: Settings > Tools > Messaging other bots lists each bot that has
  the tool; open one to keep "Any bot, new ones too" or tick the bots it may reach. Kept as
  `settings.message_allow` (`null`: any). The daemon refuses `bot_message` and `hand_off` to a
  bot off the list and names who it may reach. The main bot is never a target, and it can't
  change these lists (its `bot_update` sets only effort). Tests: `m6_groups`, `messaging.spec.ts`.
- **VM size**: a bot set to Isolated VM shows "Its computer's size": memory 1, 2 (default), 4
  or 8 GB, and 1, 2 (default) or 4 processors (`vm_memory_mb`, `vm_cpus`; 0 is the default).
  A new size is applied on the next message with `msb modify NAME -c N -m XM --restart` (or
  without `--restart`, then `start`, when stopped): the VM keeps its disk, checked by hand up
  and down (2 GB to 6 GB and to 1 GB). The size is left out of the VM's stamp and kept in
  `vm/<bot>/size`, so a VM made before sizes existed is not remade. Tests: `isolation`,
  `vmsize.spec.ts`.
- **Restart Bosun**: Settings › General › Restart Bosun (asked in place) stops this Mac's daemon,
  waits until it is gone (SIGKILL after 10 s), stops a demo daemon too, then relaunches the app,
  which starts a fresh daemon. In development and tests the window reloads instead (electron-vite
  ends with the app). Test: `restart.spec.ts`. The packaged relaunch was not run.
- **One Bosun across servers**: when the app is connected to this Mac and to a server, it gets a
  pairing link from the server (`host.pair_link`) and hands it to this Mac's daemon (`peer.add`),
  which pairs as a device of its own ("Main Bosun on <Mac>", revocable there like any device) and
  keeps that token in its database (`peers`; `peer.list` never shows it). Only this Mac's app and
  CLI can call `peer.*`. The main bot gets `server_list`, `server_message` (work for a bot there,
  marked "[from Bosun on <Mac>]"), and a `server` field on every other tool. The server decides
  under its own rules (`manage.remote`); a change that needs the owner is a card here, carried
  out there on yes (`manage.remote_run`). A linked server's own main bot is left out of the
  sidebar; Settings > Machines says "Managed here" (or why not). Removing the server from the app
  unlinks it (`peer.remove`, which gives up the access there with `device.leave`). A server on an
  older Bosun says so. Tests: `peers` (daemon), `hosts.spec.ts`.
