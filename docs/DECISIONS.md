# Decisions

Each entry: date, choice, why, how to change. Newest last.

## 2026-12-11 The plan is the process for this run
- Choice: follow `docs/PLAN.md` and its stop rules instead of the owner's usual build-review loop.
- Why: the run is unattended; the loop asks before merging, and the plan says never wait for a person.
- Change: run the review loop on any milestone afterwards.

## 2026-12-11 TypeScript 6, not 7
- Choice: pin `typescript@^6.0.3`.
- Why: `vue-tsc` 3.4 fails to start with TypeScript 7 (`ERR_PACKAGE_PATH_NOT_EXPORTED`).
- Change: bump when vue-tsc supports 7.

## 2026-12-11 electron-vite for the desktop build
- Choice: `electron-vite` builds main, preload and renderer. Packages `@bosun/client` and `@bosun/ui`
  are consumed as TypeScript source (no build step).
- Why: one config, fast dev, works with Playwright for Electron.
- Change: add a build step per package if they are ever published.

## 2026-12-11 Electron binary fetched by a script
- Choice: `scripts/ensure-electron.mjs` runs before `dev` and `e2e`.
- Why: pnpm 12 did not run Electron's install script here even with `allowBuilds`.
- Change: drop the script if a later pnpm runs it.

## 2026-12-11 `check` is `pnpm check`
- Choice: `scripts/check.sh`, not a justfile. `just` is not installed.
- Change: add a justfile that calls the same script.

## 2026-12-11 The Bosun MCP server is hand-written, not `rmcp`
- Choice: `crates/bosund/src/mcp.rs` implements MCP's Streamable HTTP transport (JSON responses;
  `initialize`, `tools/list`, `tools/call`) on the daemon's own axum server.
- Why: each turn gets its own URL (`/mcp/<turn token>`) so a call is tied to a bot, chat and message;
  approval prompts hold one call open for a long time; and the fake harness can call it with plain
  HTTP. Doing this by hand was lower risk for an unattended run than fitting it to `rmcp`'s session
  model. Checked against real Claude Code and Codex (both list and call the tools).
- Change: swap `mcp.rs` for an `rmcp` `ServerHandler`; `call_tool` and `tool_defs` stay as they are.

## 2026-12-11 MCP tool names use `_`, not `.`
- Choice: `memory_read`, `card_ask`, `chat_block`, `worker_start`, … (the plan wrote `memory.read`).
- Why: agent CLIs only accept `[a-zA-Z0-9_-]` in tool names.

## 2026-12-11 The turn token is in the MCP URL
- Choice: `http://127.0.0.1:<port>/mcp/<token>`; the token lives for one turn.
- Why: works the same for Claude Code (`--mcp-config`) and Codex (`-c mcp_servers.bosun.url=`)
  with no header support needed. The daemon listens on loopback by default.
- Change: accept `Authorization: Bearer` too and drop the path token.

## 2026-12-11 One CLI process per turn
- Choice: each chat turn starts the CLI, sends one prompt and resumes the stored session id
  (`--resume` / `codex exec resume`). Sessions are stored per chat, bot, harness and account.
- Why: simplest lifecycle; a crash loses one turn; account fallback is just "run again as the next
  account". Start-up cost is a few hundred ms.
- Change: keep a long-lived process per chat (`claude` stream-json input stays open; `codex app-server`).

## 2026-12-11 The fake harness speaks Claude Code's stream format
- Choice: `bosun-fake-harness` is a Rust binary; harness "fake" is the Claude harness pointed at it.
  Prompts script it with `[[do:tool {json}]]`, `[[show:…]]`, `[[permission:…]]`, `[[say:…]]`.
- Why: tests exercise the real Claude stream parser and process handling without quota.

## 2026-12-11 Codex runs through `codex exec --json`
- Choice: not `codex app-server`. The system prompt is sent as a preface on a new session.
- Why: `exec --json` is small and stable. Cost: Codex approval requests are not mapped to cards;
  in `exec` mode commands outside the sandbox fail instead of asking.
- Change: add an app-server harness behind the same `Harness` trait.

## 2026-12-11 Approval rules are per bot and per tool name
- Choice: "Always allow" stores `(bot, tool) → allow`. A block rule denies without asking.
- Change: add argument patterns (for example Bash command prefixes) to the rule key.

## 2026-12-11 Hand-written UI primitives on reka-ui, not the shadcn-vue CLI
- Choice: `packages/ui` has its own small `UiButton`, cards and blocks; dialogs use `reka-ui`
  directly. Tokens keep shadcn names.
- Why: the shadcn-vue CLI wants an interactive init and a Tailwind 3 style config; the app needs a
  handful of controls. Generated components can still be added later because the tokens match.
- Change: run `shadcn-vue init` in `packages/ui` and replace `UiButton`/`ModalShell`.

## 2026-12-11 The chat shows a window of rows instead of a virtual list
- Choice: only the last 60 messages are in the DOM; scrolling up reveals 40 more at a time and then
  pages older ones from the daemon. Find loads the whole chat first.
- Why: chat rows have unknown, changing heights (streaming text, charts, diagrams). A window keeps
  stick-to-bottom exact with no measuring. Typing in a 500-message chat: worst frame 10 ms.
- Change: a measuring virtualiser if chats with thousands of loaded rows become common.

## 2026-12-11 Streamed text is batched per frame
- Choice: text deltas are collected and applied once per animation frame; a finished message
  replaces the streamed one.
- Why: agent CLIs send many small deltas; one DOM update per frame keeps typing smooth.

## 2026-12-11 The fake harness answers a few plain sentences
- Choice: "status report", "should we ship", "track X" run scripted tool calls, so app tests and
  screenshots look like a real chat without directives in the bubbles.

## 2026-12-11 Screenshots are written only with BOSUN_SHOTS=1
- Why: a plain `pnpm e2e` must leave `git status` clean.

## 2026-12-11 Terminal state uses alacritty_terminal, not libghostty-vt
- Choice: `crates/bosund/src/term.rs` keeps screen state with `alacritty_terminal` behind the
  `TerminalState` trait.
- Why: the Rust binding (`mnml-libghostty-vt`) builds libghostty from source and needs Zig, which is
  not installed here. This is the fallback the plan names. Bytes are parsed once in the daemon (for
  state, `worker_read` and snapshots) and once in the client that draws them; the Electron main
  process never touches them.
- Change: install Zig, add a `GhosttyState` that implements `TerminalState`, switch `Terminal::spawn`.

## 2026-12-11 Terminal stream: one binary WebSocket per terminal
- Choice: `/term/<id>`. Client sends `{"token", "resize":[cols,rows]}` first. Frames are
  `[kind u8][seq u64 BE][bytes]`: 0 snapshot, 1 output, 2 exited. A client that falls behind gets a
  fresh snapshot instead of a backlog. The snapshot is plain ANSI (scrollback, screen, cursor).

## 2026-12-11 Worktrees live in `<repo>/.bosun/worktrees/<name>`
- Why: inside the repo they inherit the trust the owner already gave the folder in Claude Code, and
  they are easy to find. `.bosun/.gitignore` hides `worktrees/` and `chats/`; memory and skills
  are meant to be committed.
- Change: move them under `$BOSUN_HOME/worktrees` if nested checkouts confuse a tool.

## 2026-12-11 Workers: interactive by default, oneshot on request
- Choice: `worker_start` runs the agent's normal interactive UI in a PTY (`claude --permission-mode
  acceptEdits`, hooks passed with `--settings` report stop / notification / prompt back to the
  daemon). `mode: "oneshot"` runs `claude -p` / `codex exec --full-auto` in the same PTY and exits.
- Bosun never answers Claude Code's "trust this folder" prompt for the owner. In an untrusted
  folder an interactive worker shows the prompt in its terminal until the owner answers it.
- Verified for real: oneshot only (one smoke run). Interactive Claude Code and both Codex modes
  are built but were only run against the fake agent.

## 2026-12-11 A finished worker reports to its bot as a new turn
- Choice: status comes from the agent's hooks (interactive) or the exit code (oneshot). The report
  is a `[worker report]` message that starts a turn in the bot's chat. The bot's turn that started
  the worker never waits.

## 2026-12-11 The repo fence is a per-bot switch
- Choice: `worker_start` with a `repo` other than the bot's project is refused unless the owner
  set `worker.fence {bot_id, open: true}`. There is no UI for the switch yet.

## 2026-12-11 PR cards come from `gh pr view`
- Choice: when a worker finishes, and every minute for a day or while the PR is open, the daemon runs
  `gh pr view <branch> --json number,title,url,state,headRefName,statusCheckRollup` in the worktree.
  `BOSUN_GH` swaps the program (tests use a script that prints a recorded answer).

## 2026-12-11 Routines are made in chat, not in a form
- Choice: bots create routines with the `routine_create` MCP tool (the owner asks in plain words);
  the app lists them with next run, run now, pause, delete and the last runs. No creation form.
- Change: add a form if asking the bot proves too slow for simple schedules.

## 2026-12-11 Schedules are cron lines with an IANA timezone
- Choice: `croner` parses 5- or 6-field cron; times are worked out in the routine's timezone
  (`chrono-tz`, default: the host's). No RRULE. One-off `at` and `deadline` triggers take an
  ISO time; a deadline fires like a one-off.
- A run missed by more than 10 minutes (daemon was off) is skipped, not replayed. Each cron slot
  fires once: the fired slot is stored in the routine's state, so a restart does not repeat it.

## 2026-12-11 Filters and "remember items" run before any model call
- Choice: an event that fails the routine's filters (plain substrings, any match) or whose key was
  seen before is stored as a run with status `skipped` and starts no turn. Seen keys cap at 500.

## 2026-12-11 Webhooks are signed with a per-routine secret
- Choice: `POST /hooks/<routine id>` needs `X-Bosun-Signature: sha256=<hmac of the body>` (GitHub's
  `X-Hub-Signature-256` also works). The secret is made by the daemon and kept with the routine's
  triggers in the database; it moves to the vault when M7 lands.

## 2026-12-11 GitHub triggers poll `gh`
- Choice: no public webhook endpoint needed. At most once a minute the daemon lists PRs, issues and
  runs with `gh ... --json`; the first poll is a baseline and fires nothing. Tested against recorded
  `gh` answers only (no real GitHub call in tests).

## 2026-12-11 Where a routine's run shows up
- Choice: `in_chat: true` (default) posts a small "routine" line and the bot's reply in the bot's
  chat. `in_chat: false` and test runs go to a hidden report chat `runs_<routine id>`; the run row
  keeps the summary either way.

## 2026-12-11 Who answers in a group
- Choice: the bots a message mentions with `@Name`, in the order they are named, one after
  another. `@all` asks every member. With no mention, the bot that spoke last answers (the first
  member in a new group). A bot answers to its full name, its name without spaces, or its first
  word when no other member shares it.
- Each bot keeps its own session, so before its turn it is shown what the owner and the other
  bots said since it last spoke (last 20 messages, 2,000 characters each).

## 2026-12-11 Bots ask each other in a side chat
- Choice: `bot_message {to, message}` runs the other bot's turn in a hidden chat of the two
  (`direct_<a>_<b>`, kind `direct`) and returns its reply as the tool result. The asking bot's
  message shows "Messaged X". A bot that is answering another bot cannot ask on, so there are no
  loops or chains. Any bot on the host can be asked, not only group members.
- Why a side chat: turns in one chat run one at a time, so the asked bot could not answer in the
  chat the asker is still writing in.

## 2026-12-11 Group memory and hand-off
- Choice: one markdown file per group at `$BOSUN_HOME/groups/<chat id>/memory.md`, read and
  replaced by members with `group_memory_read` / `group_memory_write`, put in each member's system
  prompt in that group, and editable by the owner in the group panel.
- `hand_off {to, task, item?}` gives the other bot an item (a new one, or one of the giver's) and
  starts its turn: in the group when both are members, otherwise in the other bot's own chat.
  The giver does not wait and gets no result.

## 2026-12-11 Vault: sealed values, key in the Keychain or a key file
- Choice: each entry's secret is JSON sealed with XChaCha20-Poly1305 (random 24-byte nonce, the
  entry id as associated data). The 32-byte key is made on first use and kept in the macOS login
  Keychain (service "Bosun Vault", account = the home dir path) through `security-framework`, so
  macOS decides when to prompt. `BOSUN_VAULT_KEY=file` (and every test) uses
  `$BOSUN_HOME/vault.key`, mode 0600, instead.
- Not run: the Keychain path. No test or e2e run touched the real Keychain (checked: no
  "Bosun Vault" item exists after the run).

## 2026-12-11 Bots never hold a secret
- Choice: `vault_request` puts a card in the chat and returns only yes or no. "Allow once" lasts
  15 minutes for that bot and entry; "Always allow" and "Never allow" become rules
  (`vault:<entry id>`). Vault requests always ask, whatever the bot's approval mode.
- The value is used by the daemon, in `http_request`: API key as a header (default
  `Authorization: Bearer …`), login as HTTP Basic, cookies as a `Cookie` header. Keys and logins
  need the exact origin (scheme, host, port); cookies the entry's domain or a subdomain.
  Redirects are not followed.
- Redaction: values the daemon has sent (and a login's Basic pair) are replaced with `[redacted]`
  in every tool result and in bot text, live and stored. Values under 4 characters are not hidden.
- One-time codes: the seed is stored and `vault::totp` makes RFC 6238 codes, but nothing uses
  them until a bot's browser can fill a login form (M8).

## 2026-12-11 Approval modes
- Ask: a card per tool call, unless the tool is on the bot's allow or block list.
- Auto: a small model (`haiku` on Claude Code, the default model on Codex) gets the owner's
  request and the tool call and answers ALLOW or ASK. It can only allow; ASK, a timeout (60 s)
  or anything else becomes a card. It runs with no usable tools.
- Never ask: everything not on the block list runs.
- Cards grow the lists: "Always allow" adds the tool to the allow list, "Never allow" to the
  block list. Cards from routines expire after 30 minutes and the action is not done.

## 2026-12-11 Cookie import
- Choice: Chromium browsers only (Chrome, Brave, Arc, Edge, Chromium). The owner picks browser,
  profile and sites in Settings; the daemon copies the profile's `Cookies` database, asks the
  Keychain for "<Browser> Safe Storage" (macOS shows its own prompt), decrypts the v10 values
  (AES-128-CBC, PBKDF2-SHA1, host hash from database version 24) and stores one vault entry per
  site. The copy is deleted afterwards.
- Tested only on a cookie database built in the test. The owner's real cookies and the Safe
  Storage prompt were never touched.
- Left out: Helium (its folder and Keychain names could not be checked: the web search for them
  was blocked by a safety filter and was not retried) and Safari (needs Full Disk Access and a
  different file format).

## 2026-12-11 Computers are Linux desktops in Docker (the Rakazo method)
- Replaces "Docker containers driven over CDP" and "Take control is clicks and typing on a live
  picture". Studied in Rakazo (`docs/computer-runtime.md`, `infra/sandboxes/computer`), written
  fresh here.
- Choice: a bot's computer has a real desktop: an X display (Xvfb, 1280x800), a window manager
  (fluxbox), a headed Chromium with a profile that is kept, and a view-only VNC server (x11vnc) on
  a Unix socket. The image (`docker/computer/Dockerfile`) is built by the daemon on first use and
  tagged with the file's hash; a container from an older image is made again when it next starts
  and keeps its disk (browser logins from the phase 1 image are not carried over).
- Hardening: no port is published at all. `--cap-drop ALL`, `no-new-privileges`, uid 1000, 2 GB
  memory, 2 CPUs, 2048 processes, `--init`. The `Sandbox` trait runs commands as an argv list (no
  shell string built by the daemon), caps what a command may print (32 MB) and opens a `tunnel`
  (stdio of `docker exec … socat`). The daemon reaches DevTools and the VNC sockets only through
  such tunnels, so the old "DevTools port is open to other programs on this Mac" limit is gone.
- Tools: `computer_exec` and the `browser_*` tools as before, plus `computer_observe` (a picture of
  the whole screen), `computer_act` (mouse and keyboard through xdotool; a fixed list of actions,
  each checked), `browser_downloads` and `request_takeover`.
- Not built: Rakazo's cloud providers (E2B, Daytona, Boat), its terminal and file windows, the
  Apple `container` provider.

## 2026-12-11 The shell and the desktop are two containers
- Where Bosun leaves Rakazo's method. Found by the security review of the first version, where the
  bot's shell ran in the same container and as the same user as its screen and browser. A bot that
  a web page had talked into misbehaving could then log what the owner typed during "Take
  control", put a fake screen in front of them, or read the cookies the vault had put in the
  browser. That breaks "bots never hold a secret".
- Choice: two containers per bot from the one image, sharing no disk, network or processes. The
  **shell** (`bosun-<bot>`, disk at `/data`) runs `computer_exec`. The **desktop**
  (`bosun-<bot>-desk`, disk at `/seat`) has the display, the VNC sockets, Chromium, its DevTools
  port and its profile. No tool runs a bot's command in the desktop. The desktop has no terminal,
  an empty window-manager menu and no key bindings (fluxbox's defaults include a run dialog).
- Chromium policy in the image blocks `file://`, `chrome://`, `devtools://` and `view-source:`
  however they are asked for (a tool, the address bar typed through `computer_act`, F12), so what
  drives the browser cannot read its stored logins. Tried `DeveloperToolsAvailability: 2` too: it
  also refuses the daemon's own DevTools connection (HTTP 403), so it is not used.
- Files cross only when the daemon carries them: `browser_downloads` moves finished downloads
  (up to 25 MB each, names cleaned) from the desktop into `downloads/` in the bot's folder.
- Cost: a bot's shell cannot open windows on its screen, and a web form cannot upload a file from
  the bot's folder yet.
- Known limits: Chromium runs with `--no-sandbox` (it has no capabilities to build its own), so
  the desktop container is the only wall around a hostile web page, and such a page could reach
  that desktop's own logins. The bot chooses what page is on the screen: look at the address bar
  before typing a password during "Take control". A login the owner types stays in that bot's
  browser, which the bot then uses as them. That is what it is for.

## 2026-12-11 Private and Team computers
- Choice: Private is the default: a shell and disk of its own per bot. Team is a switch per bot:
  Team bots on a host share one shell (`bosun-team-<host id>`), each with its own folder
  `/data/bots/<bot id>`, plus `/data/shared`. Desktops are never shared: every bot has its own, so
  a Team bot cannot reach another bot's screen, browser or logins.
- Why Private by default: Team bots run as the same Linux user in one shell, so one can read
  another's files. Team is for bots that work together; the app says so next to the switch.
- The switch only works while the bot has no computer ("Remove this computer" in the bot panel),
  so no data moves silently between disks.

## 2026-12-11 Who has a computer and when it runs
- Choice: only automation bots. No tool takes a computer's name, so a bot can only ever touch its
  own seat; other bots get "You have no computer". A computer is made and started the first time
  its bot uses a computer or `browser_*` tool, stopped after 10 idle minutes
  (`BOSUN_COMPUTER_IDLE_SECS`), and removed with its disk when the bot is deleted.
- Vault: `browser_use_cookies` and `browser_fill_login` need the same approval as `http_request`;
  a login is only filled on its own site. One-time codes are made from the stored seed.

## 2026-12-11 Live screen: the daemon is the gateway
- Choice: the app asks `computer.screen` over the signed-in connection and gets a path
  `/screen/<key>` on the daemon's own port. The key is 256 random bits, works once and for 30
  seconds. The daemon then carries the VNC bytes between that WebSocket and the desktop's socket.
  The app draws it with noVNC (`@novnc/novnc`, MPL-2.0, no dependencies of its own). Works the
  same for a remote host; nothing extra is opened.
- Watching is view-only at the VNC server, not just in the app. "Take control" is a lease: one
  owner connection at a time, refused while the bot is thinking or working, and the input-accepting
  socket only exists while the lease is held. While the owner holds it the bot can neither act on
  the screen nor look at it (`browser_read`, `computer_observe` and screenshots are refused too):
  what the owner types there is theirs. A bot that needs hands (a captcha, a login) calls
  `request_takeover`, which posts a card.
- "Computers" (sidebar, command palette) shows every running computer live, across hosts.
- Known limit: like the rest of the protocol this is plain `ws://`; use Tailscale for remote hosts.

## 2026-12-11 Screenshots in chat are fetched over RPC
- Choice: `browser_screenshot` stores a PNG under `$BOSUN_HOME/shots` and posts an image block
  with the URL `bosun-shot:<id>`. Apps fetch it with `shot.get` from the bot's host, so it works
  the same for a remote host and needs no extra HTTP route.

## 2026-12-11 Pairing is a link that carries the host's token
- Choice: `bosun pair [address]` (or "Copy link for this Mac" in Settings) gives
  `bosun://pair/<host:port>#<token>`. Pasting it into Settings on another machine adds the host. The
  app tries the link first and only keeps it if the daemon accepts the token. No QR code, no
  `bosun://` URL handler: the link is pasted.
- The token in the link is the daemon's one token, so the link is as good as a password and does
  not expire. Deleting `$BOSUN_HOME/token` and restarting the daemon makes a new one.
- Change: per-device tokens that can be revoked one by one, and a QR code for the phone app.

## 2026-12-11 Remote hosts are remembered by the app, not the daemon
- Choice: the app keeps added hosts in `hosts.json` in its own data folder (mode 0600), not in the
  Keychain, so adding a host never raises a system prompt. Each host's bots, chats and secrets stay
  on that host; the app holds one connection per host and every action goes to the host its bot
  lives on.
- Plain `ws://`: fine over Tailscale, which encrypts the link. Not for the open internet.
- On a remote host the app hides file attach and asks for a typed folder path, since paths there
  are not this Mac's.

## 2026-12-11 The daemon image
- Choice: `docker/bosund/Dockerfile` builds `bosund` and `bosun` from source and runs them as a
  plain user on Node's Debian image with Claude Code installed from npm (`--build-arg AGENTS=""`
  for none). Data, token and the agent's sign-in live in the `/data` volume. Built here only;
  nothing is pushed.
- Not in the image: Docker itself, so automation bots on such a host have no computer (M8).

## 2026-12-12 One project, one project manager (M10)
- The owner's rule from the phase 2 plan. In the database: a unique index on `bots.project_id`. In
  the daemon: only `project.add` makes a project bot; `bot.create` with kind `project` or a
  `project_id` is refused, `bot.update` cannot change a bot's project, `bot.delete` refuses a
  manager (delete the project instead).
- Migration (`005_projects.sql` plus `Daemon::settle_projects` at start): for each project the
  oldest bot stays as its manager; any other bot on it becomes a personal bot and its memory file
  is copied from the repo into the Bosun home; a project with no bot gets a manager named after it;
  kind `group-member` (and `project` without a project) becomes `personal`. The per-bot "fence
  open" switch moves to the project.
- The kind is called `personal` on the wire. The old name `group-member` is not accepted any more:
  the only client is in this repo.
- A project and its manager share one colour (changing the project's changes the manager's).
- The manager's standard routines (weekly digest, GitHub watchers) are not added on their own:
  they would spend agent quota the owner did not ask for. `project.add {routines: true}` adds them.
- `git init` is offered, never done silently: `project.add` refuses a folder without a repo unless
  `init_git` is set, and the dialog shows it as a tick box.
- Removing a project never deletes files, so workers' worktrees and branches stay on disk. Their
  programs are stopped. The manager's memory file also stays in `.bosun/memory/`; the dated copy
  in `.bosun/pm-memory-<date>.md` is what the plan asks for.
- Project settings reach workers: worktrees go to `worktree_root` when set, `env_files` are copied
  in next to what `.bosun/worktree.toml` lists, and `setup_script` runs with `sh -c` in the new
  worktree before the agent starts (five minutes at most; a failure stops the worker and removes
  the worktree). Run commands are stored now and started from the app in M14.
- Icons: twelve lucide icons to pick from, stored by lucide name (`lucide-vue-next`, already in
  the app). The "+" menu is reka-ui's dropdown menu (already in the app).

## 2026-12-12 Settings are pages, not panel forms (M10)
- The bot settings form left the right panel. A project's Settings tab has the project's settings
  and its manager's; a personal or automation bot has a Settings button in its chat header that
  opens the same form as a page, with Back. The panel keeps a "Settings" link.
- Found on the way: an unlayered `* { border-color }` rule in the app's stylesheet beat every
  Tailwind border colour utility, so selected swatches and inputs never showed their own border.
  It is in `@layer base` now.


## 2026-12-12 Bot settings and the settings page (M11)
- Everything a bot is set up with beyond its core fields is one JSON value, `bots.settings`
  (`BotSettings`): effort, fallback accounts, worker agent/model/limit/pull requests, vault allow
  list, extra MCP servers, skills switched off. `bot.update {settings}` replaces the whole value;
  the app sends the old value with its change. New fields get defaults, so no migration per field.
- Templates are in the daemon (`prompt::template`): Researcher, Assistant, Watcher, Daily report.
  A template's routine is created paused: a new bot must not start spending agent quota on a
  schedule before the owner has said what to watch or report.
- The hello turn is asked for by the caller (`bot.create {hello: true}`; the app sets it). Over
  plain RPC it is off, so scripts and tests make quiet bots. `project.add` keeps hello on by default.
- The dialog's agent select starts on "Default agent" (empty), never on the first installed
  agent, for the same reason as in M10: no surprise real-agent turns.
- Worker settings live on the manager, not the project. A `worker_start` that names an agent still
  wins; otherwise the manager's worker agent, then the manager's own. The model is passed as
  `--model` (claude, fake) or `-m` (codex). The limit counts workers that are working or waiting
  and is clamped to 1..10. "Workers may open pull requests" is a sentence added to the worker's
  task (and the manager's prompt), not a technical block: a worker with a shell can still run `gh`.
- Effort is passed to Claude Code as `--effort` and to Codex as `model_reasoning_effort`.
  Extra MCP servers go into the turn's MCP config (Claude) or `-c mcp_servers.<name>` (Codex);
  their tools are allowed like Bosun's own and still go through approvals.
- Skills are Markdown files: a manager's in the repo (`.bosun/skills`), another bot's in the Bosun
  home (`bots/<id>/skills`). Off means "not listed in the prompt"; the file stays.
- Memory "files" are the main memory file plus other `.md` files next to it. "Forget a line"
  rewrites the file without that line; there is no separate store of facts.
- The vault allow list narrows what a bot may ask for (`null`: any). It does not grant anything:
  every use still needs the owner's yes.
- A routine can carry its own approval mode (`null`: the bot's). The form edits a routine's first
  trigger and keeps any others a bot gave it.
- The cron preview is the daemon's (`routine.preview`): same parser and timezone rules as the
  scheduler, so the app cannot show a time the scheduler would not use. Shapes it cannot put in
  words are "Custom schedule" and still get run times.
- Settings sections are one page with a list on the left (`SettingsPage.vue`). A project's
  Settings tab is the same page with "Project" first and the manager's sections under "Project
  manager". Not built: disk size and snapshot list for a computer (no daemon support yet).

## 2026-12-12 The right panel (M12)
- One frame (`PanelShell`) for every panel; what is inside depends on the view: `project`,
  `personal`, `automation`, `group`, `overview`, `source`. A section's folded state is stored as
  `<kind>:<section>` in the app's local storage, so folding Items for personal bots does not fold
  a project's. Width (260 to 420 px) and open/closed are stored the same way: they are this
  window's look, not the daemon's data.
- The repo's state comes from `project.status`, plain `git` commands that only read
  (`GIT_OPTIONAL_LOCKS=0`, no prompts). The app asks when a project comes on screen, when its
  workers change, when the window gets focus, and every 5 seconds while it is visible. No file
  watcher: a few `git` calls per 5 seconds are cheap and need no new dependency.
- A worker's diff stat is its worktree against the merge base with the project's default branch,
  uncommitted edits included, so it shows work before the worker commits.
- "Recent activity" is put together in the app from what it already has (workers, items, routine
  runs). No activity log table yet.
- A group has no items of its own; its panel shows its members' open items, each with its bot's
  colour dot.
- The panel toggle moved into the shared view header, so Overview and Source control have it too.

## 2026-12-12 Source control (M13)
- Git goes through the `git` program (2.54 here), as the plan says; `gix` was not needed: on
  10,000 commits a page of history takes about 0.1 s. `git.rs` runs it with no prompts, no
  editor, `ssh -oBatchMode=yes`, `GIT_OPTIONAL_LOCKS=0` (so reading never writes the index and
  never wakes the file watcher) and `core.quotepath=false`. Output is parsed in `gitparse.rs`.
- Versions: `notify` 8.2.2 (file watching), `shiki` 4.6.1 (syntax colours; core build with the
  JavaScript regex engine, the `github-dark-default` and `github-light-default` themes, each
  language's grammar fetched the first time a file of that kind is shown),
  `@tanstack/vue-virtual` 3.13.60 (only the rows on screen are in the page).
- The graph's layout is a pure function in `gitlog.rs`: each row has its lane and colour, the
  lines that come in from the top, pass straight through, and leave at the bottom. A lane keeps
  its column until the commit it waits for arrives; freed columns are reused. The first parent
  not already waited for continues the commit's lane and colour. Because a row's lanes depend on
  everything above it, the daemon lays out `skip + limit` commits and cuts the page out; the app
  asks for 200 at a time. History order is `--date-order`. "All branches" means branches, tags,
  remote branches and HEAD (not the stash). A search gives a flat list without lines.
- Lane colours are the eight bot colours in turn. No new accent colours.
- A merge is shown against its first parent (what it brought in), in the panel and in its diff.
- A file git does not track yet has no diff, so the daemon reads it and shows it as all new
  lines (binary or over 1 MB: named only). A diff is cut at 20,000 lines and says so. A file in
  conflict is compared with our side (`--ours`).
- Unchanged stretches are folded by asking git for 3 lines of context; "Whole file" asks again
  with all of them. Changed words are found by cutting away the words a removed line and its
  added partner start and end with; lines that share under 30% get no marks.
- Syntax colours are worked out per hunk and per side, after the first paint. Files over 4,000
  diff lines stay plain; files over 1,500 start folded.
- Write actions: stage is `git add -A -- paths`, unstage `git restore --staged` (`git rm
  --cached` before the first commit), discard `git restore --worktree` for tracked files and a
  plain delete for new ones (paths must be relative with no `..`, and the file's folder must
  resolve inside the repo), commit `git commit -m` (hooks run), stash `git stash push -u`.
  Branch names are checked with `git check-ref-format --branch`. Push is plain `git push`, or
  `git push -u <origin or the first remote> <branch>` for a branch with no upstream. Discard
  and push ask first in the app. During this run push only ever ran against bare repos in temp
  folders, and no write action ran on Bosun's own repo or any real project.
- In a worker's worktree the view hides the branch switcher and the stash: changing a worker's
  branch under it would break the worker.
- Each project folder has one recursive watcher. Paths under `.git/objects`, `node_modules` and
  `target`, and `*.lock` files, are ignored; other changes are gathered for 250 ms and sent as
  one `changed {topic: "git:<project>"}`. The app then reads status, refs and the loaded part of
  the history again. The right panel's 5-second poll stays as a fallback.

## 2026-12-12 Project control (M14)
- A run command runs as `$SHELL -lc <command>` in the project's folder, in a hidden terminal
  like a worker's, so it gets the owner's PATH. Its state (running, stopped, failed with the
  exit code) is kept in memory only: a dev server should not outlive the daemon, and nothing
  needs its history. After a restart every command stands as not started.
- Ports are read from the last 400 lines of a command's output (`localhost:N`, `127.0.0.1:N`,
  `0.0.0.0:N`, `[::1]:N`) and shown only while it runs. Asking the system which ports a process
  tree holds would be exact but needs `lsof` per poll; the output is what dev servers print anyway.
- The log on the Overview is plain text read every two seconds while open, not a terminal view:
  it is read-only, selectable and cheap. The terminal id is in the state for a later live view.
- Pull requests are `gh pr list --state open --limit 50 --json …` run in the project's folder,
  cached per project for five minutes; the app asks again on the refresh button and every five
  minutes while the Overview is open. A failure keeps `gh`'s own words. Nothing writes to
  GitHub. In this run `gh` was always a script printing a recorded answer.
- A worker keeps the task it was started with (`workers.task`, migration 007) so the Overview
  can show what each worker is for; workers from before show their status line.
- "Remove worktree" and "Prune stale" ask with a second click on the same button, as discard
  does in Source control. Prune is `git worktree prune`: it forgets worktrees whose folder is
  gone and never deletes a folder or a branch.
- The Overview's right panel still lists worktrees and recent activity (M12). The page now has
  both in full; the panel stays as the short view.

## 2026-12-12 Devices, trust and Codex approvals (M15)
- **One token per device.** A pairing link is `bosun://pair/<host:port>?code=<one-time code>`.
  The code lives in memory for 15 minutes and is spent on first use, whether pairing works or
  not. The client sends `pair {code, name}` and gets a 64-character token; the host stores only
  its SHA-256. Unused codes do not survive a daemon restart.
- **The host's own token stays, for the host only.** The app and CLI on the same machine read
  `~/.bosun/token` as before. From any other address that token is refused: it was inside every
  link made before M15, so this is what turns old links off. A client behind a proxy on the host
  itself (ssh tunnel, `tailscale serve`) counts as the host.
- **Any paired device may list and revoke devices and make links.** Devices are the owner's own;
  a phone should be able to cut off a lost laptop. A stricter split (owner vs guest) is for when
  there is a second kind of user.
- **Revoke closes connections through a cancel handle per connection**, kept per device. The RPC
  socket and terminal streams end at once. A screen stream opened with a one-time address before
  the revoke runs to its end; closing it too is left for later.
- **QR code** is drawn in the app (`qrcode-generator`, level M) as black on white whatever the
  theme. The e2e test reads it back from a screenshot with `jsqr`.
- **Claude Code trust.** The flag is `projects["<folder>"].hasTrustDialogAccepted` in
  `<CLAUDE_CONFIG_DIR>/.claude.json` (`~/.claude.json` for the default account), checked on this
  Mac's own file (key names only). Bosun asks for project folders only: a project bot's turn and
  a Claude Code worker. A bot without a project runs in a folder Bosun made, in print mode, and is
  not asked. Deny stops the turn or the worker; the card comes back next time. A folder counts as
  trusted when a folder above it is; on Allow for a worker the worktree is written too, in case
  Claude Code does not look upward. The file is re-read, changed and replaced in one rename, and
  a file that is not JSON is left alone. Claude Code running at that moment could still overwrite
  the change; then the card comes back.
- **Codex runs through `codex app-server`.** One server process per turn: `initialize`,
  `thread/start` (the bot's prompt as developer instructions) or `thread/resume`, `turn/start`,
  then notifications until `turn/completed`. Threads start with `approvalPolicy: "on-request"` and
  `sandbox: "workspace-write"`: Codex works freely inside the folder and asks to leave it, which
  is the question worth a card. Requests map to tools `shell` (commands) and `edit` (file
  changes), so the bot's allow and block lists and approval modes apply as for Claude Code. The
  shapes were read from `codex app-server generate-ts` of codex-cli 0.153.4; the server calls
  itself experimental, so a Codex update may need changes here. `codex exec` is no longer used for
  chat turns (workers still start `codex` in a terminal).
- **Real runs**: one each, on the owner's signed-in CLIs, small prompts, Claude on `haiku`.

## 2026-12-12 Usage and cost (M16)
- **Where a cost comes from** is stored with every row: `reported` (the provider or the CLI gave
  the amount), `estimated` (tokens times the price table), `included` (a subscription covers it),
  `reported_by_bot` (the `usage_record` tool) or `unknown` (no price for the model). A sign-in
  account, and the CLI's default sign-in, count as a subscription: the amount shown is what the
  API would have charged, and budgets skip it. Budgets count everything else, including what a
  bot reports itself.
- **API-key accounts go through a proxy in the daemon**, not straight to the provider. The agent
  gets a base URL on the daemon (`http://127.0.0.1:<port>/proxy/<account>`) and the turn's own
  token; the daemon swaps in the key from the vault (`x-api-key` for Anthropic, a bearer token
  for the others), streams the answer back and reads tokens, cost and the request id from it.
  Why: the bot never holds the key (the vault's rule), the token dies with the turn, and usage
  is exact per call instead of a total at the end. When the proxy has rows for a turn, the CLI's
  own totals for that turn are not stored again.
- **Claude Code on an API account**: `ANTHROPIC_BASE_URL=<proxy base>`,
  `ANTHROPIC_AUTH_TOKEN=<turn token>`, `ANTHROPIC_API_KEY=""`. For OpenRouter directly (per its
  docs, and what the proxy forwards to) the settings are `ANTHROPIC_BASE_URL=https://openrouter.ai/api`
  (not `/api/v1`), `ANTHROPIC_AUTH_TOKEN=<OpenRouter key>`, `ANTHROPIC_API_KEY=""` (set and
  empty, so a saved Anthropic login is not used); models are chosen with
  `ANTHROPIC_DEFAULT_OPUS_MODEL`, `ANTHROPIC_DEFAULT_SONNET_MODEL`, `ANTHROPIC_DEFAULT_HAIKU_MODEL`
  and `CLAUDE_CODE_SUBAGENT_MODEL`, or the account's default model as `--model`.
- **Codex on an API account**: a `CODEX_HOME` Bosun owns (`<home>/accounts/<id>/codex`), with a
  `config.toml` written before each turn: `model_provider = "bosun"`, `model = "<default>"`, and
  `[model_providers.bosun]` with `name`, `base_url = "<proxy base>/v1"`,
  `env_key = "BOSUN_API_TOKEN"`, `wire_api = "responses"`. The turn token is in
  `BOSUN_API_TOKEN`. The installed Codex (0.153) refuses `wire_api = "chat"`, so the provider
  must speak the Responses API; OpenRouter does. The provider keys were read from the installed
  binary because the docs pages did not list them.
- **Base URLs** are stored without `/v1` (Anthropic `https://api.anthropic.com`, OpenAI
  `https://api.openai.com`, OpenRouter `https://openrouter.ai/api`); a typed `/v1` is dropped.
  Claude Code takes Anthropic, OpenRouter or a compatible API; Codex takes OpenAI, OpenRouter or
  a compatible API.
- **OpenRouter**: the cost is `usage.cost` in the answer (Chat Completions and Responses API);
  balance and limit are `GET <base>/v1/key`, cached for 10 minutes; prices are
  `GET https://openrouter.ai/api/v1/models` (`pricing.prompt`, `completion`,
  `input_cache_read`, `input_cache_write`, US dollars per token).
- **Price table**: `crates/bosund/prices.json` is bundled with only models whose list price was
  certain; a refresh is kept in `<home>/prices.json` and wins. It refreshes when the Usage page
  is opened and the table is over a day old, or on request. `BOSUN_PRICE_URL=off` turns that
  off; tests never use the network.
- **Budgets hold, they do not kill**: a running turn is never stopped. The check is before a turn,
  a worker start and a routine run. "Allow this once" covers that one turn (and a worker it
  starts); "Raise budget" doubles the limit that was hit until it is above what is spent; an
  unanswered card on a routine run expires after 30 minutes and the run ends as an error.
- **Subscription limits** are only what the CLIs say: Claude Code's usage-limit error (with its
  reset time) and Codex's `account/rateLimits/updated`. Nothing is scraped.
- **Workers**: an interactive worker has no result event, so its usage is read from Claude Code's
  session log for the worktree when the worker stops.
- **Hosts**: each daemon keeps its own usage and budgets; the app adds hosts up on the Usage page
  and writes the host's name in the CSV.
- **The chart** is plain HTML bars (charged on top of subscription-covered), no chart library.
- **CSV export** is built in the app and saved through a save dialog (`BOSUN_SAVE_DIR` in tests).

## 2026-12-12 The phone app trial (M17)
- **Capacitor 9.1.1** (`@capacitor/core`, `cli`, `ios`), the stable line on the day, with the iOS
  project on Swift Package Manager (Capacitor's default now; no CocoaPods). Plugins:
  `@capacitor/barcode-scanner` 4.0.1 (QR), `capacitor-secure-storage-plugin` 0.15.0 (Keychain),
  `@capacitor/keyboard` 9.0.0. The `ios/` folder is committed (it holds `Info.plist`); the copied
  web build, DerivedData and generated config are ignored.
- **Plain `ws://`, only where it is safe.** iOS blocks unencrypted connections unless
  `Info.plist` allows them. Since iOS 17, `NSExceptionDomains` takes IP ranges, so the apps allow
  exactly: `100.64.0.0/10` (every Tailscale address), `ts.net` with `NSIncludesSubdomains`
  (MagicDNS names), and `127.0.0.1` (the simulator reaching the Mac), each with
  `NSExceptionAllowsInsecureHTTPLoads`. No `NSAllowsArbitraryLoads`, no
  `NSAllowsLocalNetworking`. Tailscale already encrypts the path, which is why plain `ws://` is
  acceptable there and nowhere else. On iOS 16 the range key is not understood, but iOS 16 allows
  bare IP addresses anyway. Checked in the simulator: paired over `127.0.0.1` and over the Mac's
  own `100.x` address. The native spike has the same keys and targets iOS 18.
- **Simulator builds are signed "to run locally"** (`CODE_SIGN_IDENTITY=-`, no team, no account).
  A fully unsigned build (`CODE_SIGNING_ALLOWED=NO`) runs but has no Keychain access, so the
  phone forgot its host on every restart. Found by running it, not by the web tests. The app now
  also says so in Settings if a save fails.
- **Storage**: hosts and tokens in the Keychain on iOS, `localStorage` in a browser (tests and
  `pnpm dev` only). The Keychain outlives an uninstall, so a reinstalled app can come back with
  a token its host no longer knows: Home then says the host no longer accepts this phone.
- **Shared code moved, not copied**: Markdown rendering, time, cost and diff helpers and the chat
  CSS went from `apps/desktop` to `packages/ui`; how a streaming reply is applied to a chat went
  to `packages/client` (`chat.ts`). The desktop uses them from there.
- **The phone has its own small store**, not the desktop's. The desktop store carries panes,
  tabs, settings forms and terminals the phone does not have; what is truly shared is the
  protocol client and the chat event rules, and those are in the packages.
- **Navigation**: three tabs at the thumb (Home, Usage, Settings) and screens pushed over them.
  No router library and no page transitions: a pushed screen is simply on top.
- **Keyboard**: the web view keeps its size (`Keyboard.resize: none`); the page makes room from
  the keyboard height the plugin reports, drops the home-indicator gap, and hides iOS's form
  bar (arrows and a tick) that a web view gets by default. The first try, relying on the visual
  viewport alone, stopped working once the keyboard plugin was installed.
- **Photos**: a plain file input (`accept="image/*"`), which gives iOS's own picker and camera
  with no extra permission code; sent with the new `file.upload` (8 MB at most; larger photos
  are redrawn as JPEG, 2000 px on the long side).
- **New daemon calls for the phone**: `card.pending` (so "Needs you" is one call), `file.upload`,
  and `git.diff` kind `base` (all a worker changed since it branched, untracked files included).
- **In-app notifications only**: a banner and a badge. Real push is designed in
  `docs/MOBILE.md` and not built (it needs an Apple developer account).
- **The native spike** (`apps/ios-native`): SwiftUI, iOS 18, no third-party packages; the Xcode
  project is generated by xcodegen from `project.yml` and committed. The chat list is a flipped
  `ScrollView` + `LazyVStack` (newest at offset 0), the usual way to keep a chat pinned to its
  end. Markdown: SwiftUI only parses inline Markdown, so headings, bullets and code fences are
  split by hand; charts, PRs and the other blocks are placeholders. Its WebSocket client was
  written from `docs/PROTOCOL.md`; the gaps that showed up became that doc's "Writing a client".
- **Measuring**: each app has a script inside it (`src/trial.ts`, `Trial.swift`) that walks the
  same path and posts timings to a collector on the Mac (`apps/mobile/scripts/trial.mjs`), which
  also runs the test daemon with the same seeded data. It is only active in a measurement build
  (`VITE_MEASURE_URL`) or when started with `BOSUN_TRIAL_URL`. Scrolling and typing were driven
  by code, not a finger: the tool that taps the simulator needed an approval nobody was there to
  give. Frame times come from `requestAnimationFrame` and `CADisplayLink`; `xctrace` was not used.

## 2026-12-12 Finish (M18)
- **The worker chip hides while the panel is open.** A project chat said "1 worker running" in
  the header, again under the manager's face in the panel, and listed the worker right below.
  The chip stays for a closed panel, where nothing else in the middle says it. The other choice,
  taking the count out of the panel's status line, would leave "Idle" under a face whose project
  is busy.
- **Empty panel sections stay.** Hiding "Pull requests: None open." and "Routines: No routines."
  was weighed and dropped: the panel's order is fixed so nothing jumps when a first row arrives,
  and a fixed order is what the panel test checks.
- **A gap, not a heading, above "Danger"** in a project's settings list. "Project" already heads
  the list; Danger stays last because it is the rarest action.
- **Core methods got a table in the protocol doc** instead of prose, because a client author
  looks them up by name. The check is a script: every key of the typed client's method map must
  appear in `docs/PROTOCOL.md`.
- **No new features in M18**, as planned. Things the review found that are features (pull and
  fetch, swipe-back on the phone, hiding empty sections behind a setting) went to the gaps and
  next steps in `docs/STATUS.md`.

## 2026-12-12 Folder trust without a card, cards after text (first real use)
- **A project's folder is trusted for Claude Code without asking.** The owner chose the folder
  when adding the project and already lets its manager and workers read, edit and run files
  there; a second question said nothing new, and when it was missed (as it was, in a worker's
  terminal) the worker just sat there. The M15 card is gone. The flag is written at
  `project.add` (when the manager is Claude Code), at daemon start for every such project, and
  before a turn or worker runs there with another account.
- **Trust is checked on the repository, not on folders above it.** Claude Code 2.1.345 showed
  its question for a worktree of a repository under a trusted `~/PROJECTS`, and its own text
  says "Saying yes trusts that whole repository". So the key is the repository's main checkout
  (found with `git rev-parse --git-common-dir`). The worktree's own path is not written: when
  the owner answered the question in a worker's terminal, Claude Code wrote one key, the
  repository, and then no longer asked in the worktree. Checked the other way round too: a temp
  repo made Claude Code ask in its worktree; after `project.add` on a daemon with this change
  the key was there and it did not ask. How Claude Code decides is not documented.
- **A repository only vouches for folders inside it.** A `.git` file can name any repository as
  its own; git's answer is used only when the project folder is inside that repository's main
  checkout. A project in a subfolder of a bigger repository trusts that whole repository, as
  Claude Code's own question says it would.
- **Writes to Claude Code's config are rare and careful.** Only when the flag is missing (so
  not per worker), one at a time in the daemon, through a temp file of its own, to the real
  file when the config is a link, and checked afterwards (Claude Code rewrites the same file
  and shares no lock, so the change is looked for again, up to three times). From a security
  review of this change; its low findings left as they are: git and the file are read on the
  async thread (a few ms per turn).
- **Never the home folder.** Claude Code does not keep trust for it, so a repository rooted at
  home or above is left out and only the project's own folder is written.
- **Test daemons cannot reach the owner's config.** A daemon on the fake agent with no Claude
  config dir given skips the write: the only file it could touch is the real `~/.claude.json`.
- **Cards are moved at draw time, not in the message.** The stored order is what happened; the
  drawn order is what reads well (words, then the thing to press). Only cards move (`decision`,
  `approval`, `vault`, `budget`, `worker`, `pr`); tables, charts and images stay where the
  agent put them. The native SwiftUI spike was not changed.
- **Card widths are `min(<its width>, 100%)`** so a block can never be wider than its column,
  instead of separate phone styles.

## 2026-12-12 What a worker needs is a card in the chat (first real use)
- **The hook, not the screen.** Claude Code's `PermissionRequest` hook fires the moment it wants
  to ask, with the tool and its input, and what the hook prints is the decision. Bosun's hook is
  one `curl` to the daemon that stays open until the owner answers. Reading the terminal's
  screen for dialogs was not needed.
- **The terminal's dialog stays.** Claude Code shows its own dialog while the hook waits and
  takes whichever answers first (seen on 2.1.345). So the card is one more place to answer, and
  if the daemon is away the worker still works the old way.
- **`exec curl`.** When the dialog is answered Claude Code stops the hook, but only the hook's
  own process: with `curl … || true` the shell died and curl lived on, so the daemon never saw
  the request end and the card stayed open. With `exec` curl is the hook's process. A unit test
  holds the command to that.
- **A closed request closes its card.** The daemon learns the asker is gone by the HTTP request
  being dropped. The card then says "No longer waiting" (`gone`), not "expired": the thing may
  well have been done.
- **The manager's rules apply to its workers.** A worker is its manager's hands: the manager's
  block list, allow list and approval mode (ask, auto, never) decide before a card is made.
  The mode is the one of the turn that started the worker: a routine that asks keeps asking
  through its workers, and its cards run out when nobody is there. (Auto used to be judged
  here by Bosun's own model; see "Auto is the harness's own auto mode".)
  A worker's card has Allow and Deny only. "Always allow" was dropped after review: a rule for
  "Bash" made from one worker's request would let every later worker run anything.
  Claude Code's own deny rules still win over an allow from the hook.
- **Questions are cards too.** `AskUserQuestion` reaches the same hook, and an allow with the
  answers filled in answers it. One decision card per question; the answer goes to the worker
  and the manager gets no turn. Multi-select questions stay in the terminal: the decision card
  has one answer.
- **The manager's face follows its workers.** A bot needs the owner when one of its cards is
  open or one of its workers waits. One function decides it (`needs_owner`), used when a card
  closes, when a worker's state changes and at the end of a turn.
- **Only real waits count.** Claude Code's idle notice comes a minute after every finished turn;
  it used to flip a finished worker to "waiting". Only the permission and elicitation notices
  count now, and not while a request of that worker is being decided or has a card.
- **A tool that ran means the wait is over.** Answering a dialog in the terminal fires no hook
  of its own, so `PostToolUse` and `PostToolUseFailure` (background hooks, no body) tell the
  daemon the worker moved.
- **The hook route is for this machine only**, as the protocol always said; the code did not
  check it. This machine is loopback, or the daemon's one address when `BOSUN_BIND` names one:
  hooks, the agent's tools and the model proxy are then told that address instead of
  `127.0.0.1`, where nothing would answer. The desktop app still needs loopback, so pairing a
  phone uses `BOSUN_BIND=0.0.0.0`.
- **"Needs you" holds through the manager's turn.** Progress in a turn used to set the status
  back to working, so a worker's card that came mid-turn lost the face within a second.
- Left out: Codex workers, multi-select questions, plan mode, dialogs before hooks run. See
  STATUS.

## 2026-12-12 The chat stays; the rest moved to the panel (first real use)
- **One place for the chat.** The middle column used to swap between Chat, Overview, Source
  control and Settings, so reading a diff meant losing the conversation. Now those are tabs of
  the right panel and the chat never leaves. `app.view` kept its name and values; it is the
  panel's tab now (`chat` is the Info tab), so the old test ids still work.
- **One kind of section in the panel.** Each tab had grown its own: faint 12 px labels on Info,
  13 px grey headings over bordered lists on the Overview, panes on Source, a wrap of thirteen
  pills on Settings. Titles were the quietest text on screen and the gap between two sections
  was the gap inside one, so nothing read as a block. Now `PanelSection` is the only section:
  a full-width hairline, a medium-ink title, rows without boxes. The Overview lost its second
  activity list (item events moved into the one that stays), Info lost its "Settings" and
  "All usage" rows (a tab and a title action say the same), and the settings pills became one
  picker while the panel is narrow.
- **One width for the panel, not one per tab.** The first try gave each tab its own width
  (Info 320 px, a diff 700). In use the panel's edge and the chat jumped on every tab change,
  which felt like four panels. Now the panel has one width the owner sets (420 px to start,
  300 px at least, at most the window less the sidebar and 380 px for the chat), the way a side
  bar or an inspector works in an editor. The content does the adapting: the panel's body is a
  CSS container, Source control stacks below 900 px, a diff is unified below 560 px (the split
  choice comes back with the room), settings rows put the control under its label, the Overview
  drops secondary text. A test walks every tab and every settings section at 300 px and fails
  if anything is drawn past the panel's edge.
- **Folders and sorts live in the desktop, not the daemon** (as in Orca's sidebar folders). They
  only change how one screen lists things, so they are `localStorage` (`bosun.side`), keyed by
  host and bot id. A folder holds rows of one host. The pure logic is in `lib/side.ts` with unit
  tests.
- **"Needs you" is worked out in the app** from what it already has: the bot waits, one of its
  workers waits, or an item is marked `needs_you`. It works against a daemon that does not yet
  set the bot's own state for a waiting worker. The face's `confused` state is amber whatever
  the bot's colour: colour is the first thing seen in a list.
- **The model list is a help, never a limit.** It comes from the host's price table plus the
  agent's short names (`opus`, `sonnet`…). Any typed name is kept: new models appear before
  price tables know them.
- **No focus ring.** `--ring` is neutral ink now. A field in focus gets a stronger border; a
  button reached with the keyboard gets a light tint laid over its own fill. The blue outline
  on whatever happened to take focus when a page opened looked like a fault.
- **App settings became a page.** A dialog with everything in one scroll does not grow. The page
  covers the window, with tabs on the left; it is still a dialog underneath, so Esc and focus
  work as before.
- **A main bot manages Bosun itself.** One bot per host (kind `main`, a unique index keeps it to
  one) that the owner talks to first. It has eleven tools no other bot has: `fleet_list`, and
  add, change and remove for projects, bots, groups, plus `bot_routine_add`. It is made on first
  open, not at daemon start: no unasked model calls, and the owner chooses to have one. The
  pattern is the common one (a "front door" agent that owns the fleet); the risk that comes with
  it is the confused deputy, so the rules are in the daemon (`manage.rs`), not in the prompt:
  - The tools are listed for the main bot only and refused to every other bot, and they work
    only in its own chat with the owner.
  - No bot can message it or hand it work, and it cannot be in a group. Only the owner's words
    reach its chat. It may still ask other bots and hand them work.
  - A turn is "the owner's" when their own message started it, or their answer to a card that
    such a turn asked. In the owner's turn, making and changing bots and groups runs at once.
    In any other turn (a routine) every change waits for a card that expires like other
    unattended cards.
  - Removing anything, and adding a project (it trusts a folder for the agent), always waits for
    a card, whoever asked. So does changing what a bot does (instructions, agent, model, a new
    routine) when that bot is not in Ask mode or has an "always allow" for some tool: whoever
    writes those words gets that bot's freedom. The card says exactly what happens, in full, with each target's id and kind; it
    holds ids resolved when it was asked, and the daemon makes the change itself on Allow. A
    card is answered once (the database closes it only if it still waits). Nothing remembers a
    yes.
  - Once the main bot has asked another bot something (`bot_message`), that bot's words are in
    the turn, so the rest of the turn asks before any change.
  - A routine it gives a bot (or itself) starts from the clock or GitHub only. A watch runs a
    command on the Mac by itself and a webhook lets in whoever has its address: the owner adds
    those. Names are one line of at most 60 characters, so a card cannot be made to say
    something else.
  - Out of its reach: approval modes, vault access, budgets, accounts, bot settings, a project's
    scripts, fence and env files, a routine's approval mode, and changing or deleting itself
    (the owner does that in its Settings tab). Bots it makes start in Ask mode.
  What is left: text the main bot reads in the owner's own turn (a web page, a file) could talk
  it into making a bot or group, or changing a bot that asks before it acts. It cannot remove
  anything, add a folder, or steer a bot that acts by itself that way, and what it makes shows
  up in the sidebar at once. Another bot's reply ends "the owner's turn" for that turn only: the
  agent's own conversation carries on into the next one. Handing work to a bot that acts by
  itself (`hand_off`, `bot_message`) is not carded, for the main bot as for every bot. And, as
  before this change, an agent that is allowed a shell on the
  Mac can read the daemon's own token: these rules hold against bots, not against code the
  owner let run as them.
- **A card lives as long as someone waits for it.** A bot's approval is one MCP call held open
  until the owner answers. Claude Code's HTTP client gives up on a call that sends nothing for
  300 seconds (seen in real use: two cards, each dropped at exactly 300 s; `MCP_TOOL_TIMEOUT`
  does not change it). The bot then asked again in a new card and the old one stayed open, so
  Allow on it did nothing and the bot showed "Needs you" for good. Two fixes, both in the
  daemon: a held call is answered as an event stream with a keep-alive line every 15 s, so it
  can wait for hours; and the wait has a drop guard, so a card whose asker is gone closes as
  "gone" at once (workers already had this). A turn that ends closes its waiting cards too,
  whatever its connections are doing. The daemon also closes waiting cards when it starts,
  once it has its port. Codex gives a tool call 60 s by default (`tool_timeout_sec`), so
  Bosun's server is given a day there as well. Polling (answer "pending" and have the agent call again) was not chosen: it costs
  model turns and the agent may not call again.
- **"Needs you" names the thing.** The app holds the host's open cards (`card.pending`, kept
  fresh on the `cards` topic) and works out a list of needs per bot: its cards oldest first,
  then a waiting worker, then `needs_you` items. The first one is the line shown everywhere;
  the chat's bar and header jump to it. No daemon change.
- **No bot gives itself more than the owner gave it through a routine** (found in the main bot's
  security review; it was true of every bot). `routine_create` drops an `approval_mode` in the
  call, and a watch trigger, which runs a command or reads a file on the Mac outside any agent,
  is asked for through the bot's approval mode, with a card that has no "always": a yes is for
  that one command.

## 2026-12-12 The browser pane (M20)
- **One pane per project bot, held by the host.** The bot shows what it builds beside its chat:
  a dev server, a built page, a report, an image. The host keeps where the pane points; the app
  draws it. So the bot's tools and the owner's clicks change the same thing, and a second app
  shows the same page. It is in memory only: a restart closes panes.
- **The page is Electron's `<webview>`.** A WebContentsView sits above everything the app
  draws, so menus, dialogs and the panel's drag handle would go under it; a `<webview>` is an
  element, so they stack as usual. An iframe was out: most sites refuse to be framed, and it
  shares the app's process. All open panes live in one fixed layer so a page is never reloaded
  when the owner changes tabs; the one in view is placed over the Browser tab, the others stay
  in the window at 1280×800, see-through and under everything, so they are still painted and
  their bots can read them and take pictures (moved off screen they are not painted, and a
  picture never comes).
- **A pane is a stranger.** No preload, no Node, sandboxed, its own cookie jar
  (`persist:bosun-pane`), http(s) only, no permissions (camera, location, notifications), no
  downloads, new windows load in the same pane. The main process enforces this when a webview
  is attached, whatever the page that asked for it says.
- **Same tool names as the computer's browser.** Automation bots already had `browser_*` for
  the Chromium in their computer. Project bots get the same names, pointed at the pane, so an
  agent has one way to browse. Run commands got tools too (`run_*`), because showing a preview
  starts with starting the server.
- **What needs a yes.** Local pages and project files: nothing, that is the bot's own work.
  Another site: once per site per daemon run. Starting a run command: like any tool. Adding a
  run command: always, since it is a command line the owner will later start with one click.
  Project files are served under a random key per project, never dot-files, never outside the
  folder; the bot could read those files anyway, so the gain for it is nil and the page is kept
  from the rest of the disk.
- **Checked and done in one step** (from the security review). A page can move to another site
  between "where is it" and "read it", so each script the bot's tools run carries the address
  that was checked, and the app tests the page's site inside the page as the script starts. A
  page that moved gives the bot nothing and the tool says to call again. Typing is part of that
  one script. A picture is thrown away unless the page was on that site before and after.
- **A remote host does not get the app's own localhost** (same review). With the host on
  another machine, a redirect to `localhost` lands on the owner's laptop, not the host. The app
  names such a page `owner-device.invalid` to the host, and the host never lets a bot use it.
  A host reached through a port of the owner's computer (an ssh tunnel) has only that port; a
  dev server on it needs its own tunnel, which this cut does not make.
- **A local page shares the pane's cookies.** A page the bot wrote can send the browser to
  another site with the owner's sign-ins there (it cannot read the answer). Sign in to sites in
  the pane only when the bot should work with them.
- **Known and left** (low, same review): the files key is in the page's address, so a page's
  own scripts and "open in my own browser" see it, and it lasts for the daemon's run; all
  projects' files share the daemon's origin; the files route resolves a path and then reads it
  (a link swapped in between could be read) and reads a file whole, up to 64 MB; a picture
  includes frames from other sites that a local page embeds. All panes share one cookie jar;
  the empty Browser tab can clear it.
- **Shortcuts where the owner looks.** Info > Run lists the commands with Start, Stop and
  Open (once a port is printed). With none set, Bosun reads the project and offers the likely
  one for one click. The empty Browser tab offers the same, so "start it and show me" is two
  clicks from either place. The chat header has a globe for the tab.
- **Not in this cut:** tabs, a real tunnel for a remote host's ports (the app loads the host's
  address instead of `localhost`, which works when the server listens beyond loopback), and
  the phone app (it has no pane; a bot's tools say no app is showing the pane).

## 2026-12-12 A bot's local pictures are copied into the chat

- **Copy, not a looser CSP.** Allowing `http:` in `img-src` would show the picture only while
  the bot's preview server runs, and never on another host's app or the phone (their
  `127.0.0.1` is not the bot's). The daemon reads the picture once and keeps it as a shot,
  like browser screenshots.
- **Only the bot's own folder and loopback.** A file must resolve (symlinks followed) inside
  the bot's working folder; an `http` or `https` URL must name `localhost`, `127.0.0.0/8`,
  `::1` or `0.0.0.0` (read as `127.0.0.1`), with no redirects and a dev server's own
  certificate accepted. Other `https` URLs are kept as they were. A worktree kept outside the
  project folder has to be copied in first.
- **It does add some reach, on purpose.** `chat_block` needs no approval, so a bot in Ask mode
  can now GET a loopback URL, or read a picture in its folder, without a card. What it gets
  back is small: the bytes go only to the owner's chat, every failed fetch reads the same
  ("could not load a picture"), and a missing file reads the same as one outside the folder,
  so it cannot map ports or the disk. A GET with side effects on a local server is the risk
  left.
- **Not for automations.** Their files and servers are in their computer (a container), not on
  the host, so the daemon refuses and points them to `browser_screenshot`.
- **Only PNG, JPEG, GIF and WebP**, by their first bytes; SVG is refused so no markup is kept.
  Shots are named by a hash of their bytes (the same picture is kept once) and still stored as
  `.png`; the apps label each one by its first bytes.
- **Known and left:** remote `https` pictures still load straight from the site (as before):
  a bot could put data in such a URL. Markdown images in a text block are not copied.

## 2026-12-12 Demo mode is a second daemon, not fake data in the app

- **A separate daemon on `~/.bosun/demo` with `BOSUN_DEMO=1`.** Every screen then shows real
  daemon state through the real RPC, so the demo is what the app looks like, and the owner's
  database is never opened. The app keeps a separate sidebar layout key and does not save hosts
  while in demo.
- **Wiped on every start**, so it always looks the same and its times are relative to now.
  `prepare_home` only empties a folder that holds the `demo-home` marker or nothing at all; any
  other folder is refused, so a wrong `BOSUN_HOME` cannot delete real data.
- **Nothing real runs in demo.** Every harness maps to the fake one, `gh` is `false`, Claude
  trust files are not written, the scheduler and pollers are off, the price refresh is off, PR
  lists come from seeded JSON and the OpenRouter balance is canned. Vault values are visibly
  fake (`demo-…-not-a-real-secret`).
- **One demo daemon per demo home.** It holds a lock on `demo.lock` next to the home (outside
  what is wiped) for its whole life; a second one is refused and writes why to
  `demo-error.log`, which the app shows. The app also waits for a start already under way
  instead of spawning again, and stops the demo daemon when it quits, so each demo is fresh.
- **Demo forces its own safety**, whatever the environment: price refresh off, vault key in a
  file, no Docker (`docker_bin=false`), no browser profiles for cookie import, Claude config
  inside the demo home, and no start without the fake agent. The owner's daemon is always
  started without `BOSUN_DEMO`.

## 2026-12-12 A custom colour is any hex, checked by the daemon

- **One shared row, `ColourSwatches`**, so the four places that pick a colour cannot drift. The
  last circle is a hidden `<input type="color">` behind a radio button: the system picker, no
  new dependency. It shows a ring of the preset hues until a custom colour is picked.
- **The daemon checks colours**: only `#rgb` or `#rrggbb`, stored as lower-case `#rrggbb`. The
  apps paint colours into styles and SVG, so a colour can never be free text. Lower case keeps
  a stored preset equal to its swatch.
- **Settings save when the picker rests (300 ms)**, not on every move, because the system picker
  sends a value for each step of a drag; the face shows each step at once. A pick still pending
  when another bot or project is opened is saved for the one it was picked for.
- **An empty colour on update means "no change"** (it used to clear the colour); a bot made with
  no colour still gets none, which the face draws as cyan.

## 2026-12-12 Desktop tests run in the background

- Under `BOSUN_E2E` the window is see-through (opacity 0), click-through and not focusable, and opens with `showInactive()`, the app is an accessory app on macOS
  (no Dock icon, never made active) and background throttling is off, so a test run never takes
  focus from the owner and animations and timers still run at full speed. Playwright drives the
  page over CDP, which needs no OS focus. `BOSUN_E2E_FOREGROUND=1` brings the old behaviour back
  for watching a run.

## 2026-12-12 Chat blocks wrap; tables scroll

- **The bot column lays blocks out `items-start`**, so a block's width is its content's. Text that
  cannot wrap (a `truncate` line, a long URL) then pushed the column wider than the window. Line
  blocks now carry `max-w-full`, and `content.css` gives every `[data-block]` `overflow-wrap:
  anywhere`, so a long word breaks inside its card.
- **Tables are the exception**: breaking table cells anywhere squeezes columns to one letter.
  Table blocks and markdown tables keep cells whole and scroll sideways inside their own box.
- **A hand-off shows two lines of its summary, all of it on click.** One truncated line hid what
  the bot actually asked; the whole paragraph made a quiet line loud.

## Old chats' pictures are repaired once at start, and a gone one is emptied

Messages saved before `chat_block` copied pictures still hold `http://127.0.0.1:...` or file
URLs. `repair_pictures` runs in the background when the daemon gets its port: it scans messages
with image blocks and puts each local picture through `settle_image` (same folder, loopback, type
and size rules). One that cannot be copied gets an empty URL instead of being retried at every
start: a dead preview server would cost a fetch (up to 10 s) per picture on every start, and the
old URL could never be shown anyway. The scan is cheap once nothing local is left. Pictures the
rules refuse outright (e.g. `http://example.com`) are left as they are; the app shows any picture
that fails to load as "Picture no longer available", so they read the same.

## 2026-12-12 Control in the large view is reset by the computer, not by the row

- **Bug**: "Take control" in the large computer view switched straight back. Taking control
  makes the daemon send `changed computers`; the app re-reads the list, so the view's `focus`
  (built from that list) is a new object, and the `watch(focus)` meant to reset control when
  another computer is opened set it back to watching. That closed the control connection, and
  a closed control connection gives the lease back. The daemon was right all along.
- **Fix**: the view watches the computer's key (`host:bot`), so only opening a different
  computer resets control. A daemon test holds control across seconds, re-reads and a bot's
  refused screen action; the Docker e2e holds it in the large view for four seconds.
- **A sleeping computer shows a dimmed sketch of a desktop** (inline SVG in `currentColor`, so
  it follows the theme) that wakes the computer on click; Start stays in the header.

## 2026-12-12 Settings: a strip of tabs, not a dropdown; switches; skills can be deleted

- **A narrow panel's settings sections are a strip of tabs that scrolls sideways**, not a native
  `<select>`. A dropdown hides where you are and every other section behind a click; a wrapped
  grid of pills took four rows for a project. The strip shows the open section and its
  neighbours, says there is more by fading at the edge, and reads as a second level under the
  panel's own tabs because it is underlined, not filled.
- **On/off settings that save at once are switches**, still `<input type="checkbox">` underneath
  so labels, keyboard and tests stay as they were. Lists where you pick some of many keep
  checkboxes.
- **Deleting a skill deletes its file** (`skill.delete`). A project's skills are in its
  `.bosun/skills` and shared by its bots, so the question says it goes for every bot of the
  project. The bot's switched-off mark for it is dropped too, so a new skill of the same name
  starts on.

## 2026-12-12 Sign-in codes (2FA) for vault logins
- Choice: a login may hold a one-time code secret, sealed inside the same entry as the password.
  It is taken as base32 or as the `otpauth://totp/...` link from a QR code; the link's `digits`,
  `period` and `algorithm` are honoured. Own RFC 6238 code (about 60 lines, the existing `hmac`,
  `sha1` and `sha2` crates) tested against the RFC's table, instead of another crate.
- `browser_fill_code` is a separate tool for the page that asks for the code after the password.
  Same rules as `browser_fill_login`: an approved grant, the page on the login's exact origin, and
  the origin is checked again after any wait. Code fields are found by `autocomplete=one-time-code`
  or otp/mfa/2fa/verif/code names, never postcode or coupon fields; a row of one-character boxes
  gets one character each.
- Without a secret, the owner gets a `code` card and types the code from the text or email. The
  code goes from the RPC answer straight to the waiting tool call over its channel: the card
  stores and shows only "given" or "declined", and a card nobody waits on any more refuses the
  code. Answers are checked (4 to 12 letters, digits or dashes). Bots cannot post a `code` block
  through `chat_block`. Every filled code joins the redaction list like a password.
- Security review fixes: the site check runs inside the same page script that fills (no gap for
  a navigation between check and fill, for passwords too); `browser_click` and `browser_type`
  refuse selectors that test `[value` (a yes/no oracle for filled values); setting or changing a
  code secret clears earlier "allow once" grants for that login; the code card shows the page
  that asks and warns that a code for a payment or account change would approve that instead.
- Known limits: screenshots (`computer_observe`, `browser_screenshot`) can show a filled code or
  password a site leaves visible, and redaction cannot reach images; filled codes stay on the
  redaction list, so a later number equal to an old code is blanked; a code card can still be
  posted in an unattended turn (it expires after 30 minutes like other cards).

## 2026-12-12 Tagging bots and projects in a chat
- A tag is sent structured (`chat.send mentions: [{kind, id, label}]`), not parsed from text by the
  daemon: the composer knows exactly what was picked or typed. The text keeps `@label`, and the
  message keeps one `mention` block per tag, so any client can draw chips without guessing.
- A tag does not start a turn by itself. It puts the tagged bot or project (id, name, path, its
  manager) in the turn context of every bot that answers, and the bot decides whether to ask
  (`bot_message`) or hand over (`hand_off`). One reason: an owner who tags `@Researcher` while
  talking to another bot usually wants that bot to involve it, not a second reply.
- A project stands for its manager: managers are not offered on their own (they share the
  project's name), and a tagged project's context names its manager. In the main bot's chat a
  tagged project is the owner saying where the work goes; the main bot is told to pass it to the
  manager (its rules already forbid doing project work itself) rather than the daemon handing
  over behind its back, so the main bot can still choose between a question and a task.
- Not offered: the chat's own bot, its own project, and the main bot (no bot can reach it).
  Group members keep their first-name handles and still route by `@` in the text, as in M6.

## 2026-12-12 Launch page
- Plain HTML, CSS and JS with no build, not Vue: one page, and the face is ported to DOM calls
  (`apps/landing/public/face.js`) so the page ships no framework. Keep its poses in step with
  `packages/ui/src/botface.ts` by hand.
- Sign-ups in SQLite (`node:sqlite`) in a Docker volume: no database service for one table.
- Security: only a fixed list of files is served; strict CSP with nothing from other origins;
  POST must be JSON or a form, at most 1 KB, from `ALLOWED_ORIGINS`; 8 tries an hour per client
  (CF-Connecting-IP) and 600 an hour in all; a hidden field catches simple bots; a known address
  gets the same answer as a new one, so the form says nothing about who signed up. The container
  is read-only, non-root, no capabilities, 128 MB. Add Turnstile if bots get through.
- Deployed as a Dokploy compose app with a raw compose file that runs a locally built image
  (`deploy.sh` builds it on the host): Dokploy cannot build a raw compose from local files, and
  the repo has no remote to point it at. Sign-ups live in the external volume
  `bosun-landing_signups`, so a redeploy keeps them.
- The sign-up list is at `/admin`, behind a Cloudflare Access app for that path that reuses the
  "Allow Cyris Only" policy. The server also verifies the `Cf-Access-Jwt-Assertion` token (RS256
  against the team's certs, audience, issuer, expiry), so a request that skips Cloudflare gets 403.
  Without `ACCESS_TEAM_DOMAIN` and `ACCESS_AUD` the admin routes are off (404). CSV cells that
  start with = + - @ get a leading quote so a spreadsheet never runs them.
- Security review (2026-12-12): sign-up tries are counted per IPv4 address and per IPv6 /56 (one
  holder controls at least a /64), only tries let through count toward the site's 600 an hour, and
  the client table is capped at 20,000; plain http GETs move to https and http POSTs are refused
  (Cloudflare's `CF-Visitor`); email local parts are ASCII only; an unknown Access key id refetches
  the certs at most once a minute. The origin is reachable only through the tunnel (ports 80/443
  on the public IP are closed upstream). Left open: a botnet with many networks can still use up
  the hourly allowance and anyone can sign up someone else's address; Turnstile and a confirmation
  email would close both.
- Turnstile on sign-up (2026-12-12): the server sends each token to siteverify and stores the
  address only when Cloudflare says yes for this hostname and the action `signup`; if siteverify
  can't be reached the sign-up is refused (503), not let through. Turnstile tokens are about 2 KB,
  so the body limit is 4 KB. The secret is `TURNSTILE_SECRET` in Dokploy's Environment tab; the
  compose uses `${TURNSTILE_SECRET:?}` so a deploy without it fails instead of running unchecked.

## 2026-12-12 Auto is the harness's own auto mode
- **Bosun no longer judges tool calls itself.** Auto used to send each permission request to a
  small model of ours with only the owner's last message, which knew nothing of the session or
  the bot's standing instructions and so asked about routine work. The owner's rule: rely on the
  models' and harnesses' own solutions.
- **Claude Code:** `--permission-mode auto` for bot turns and for workers (in place of
  `acceptEdits`). Its classifier sees the whole session. A blocked call is told to Claude with a
  reason and Claude carries on; the host (our permission tool or PermissionRequest hook) is asked
  only for what auto mode leaves to a person (ask rules, interactive-only tools, after 3 blocks in
  a row or 20 in all). Those become cards. Checked on Claude Code 2.1.345: plain and explicitly
  asked-for calls ran with no host prompt; injected commands were refused by the model.
- **Codex:** `approvalsReviewer: "auto_review"` on the app-server thread; `--approve-for-me` for
  workers run as the CLI. Requests its reviewer escalates still reach Bosun's approver.
- **Block list:** passed to Claude Code as `--disallowedTools=A,B` (one `=` argument: the flag
  takes a list and would swallow the task after it), so auto mode cannot allow a blocked tool.
  Codex has no such flag; its escalations still meet the block list in Bosun.
- **Bosun's own asks** (a new site in the browser, starting a run, a routine that watches the
  computer) are not tool calls a harness reviews, so in Auto they are cards, as in Ask.
- Claude Code's auto mode needs a supported model (Opus 4.6+, Sonnet 4.6+, Haiku 5.5, Fable).

## 2026-12-12 The Bosun bot manages skills, settings, routines and budgets
- The owner asked for it after the bot said it could not add skills. Earlier the main bot was
  kept away from approval modes, budgets and accounts; now it may ask for them, and the daemon
  still decides when the owner must see a card.
- **Runs at once** (in a turn the owner started): reading anything (skills, routines, usage,
  budgets, account limits, workers, pending cards, memory, git status); writing a skill or a
  memory, turning a skill on or off, effort, a block rule, removing an MCP server, changing or
  pausing or running a routine, stopping a worker.
- **Always a card:** an approval mode, an account, an "always allow" or clearing a rule (it
  widens what a bot may do), an MCP server (a command on this computer), a budget, deleting a
  skill or a routine.
- **A card when the bot acts without asking:** a skill, turning a skill on, its memory, a
  routine's prompt or triggers. Those steer the bot like its instructions do.
- Still the owner's alone: vault access, a project's scripts, watch and webhook triggers (a
  routine with one keeps its triggers), answering cards, and anything on the main bot itself.
- Its tools for the whole fleet are named `bot_routines`, `fleet_workers` and
  `fleet_worker_stop`: every bot already has `routine_list`, `worker_list` and `worker_stop` for
  its own.


## 2026-12-12 Subscription accounts are signed in by Bosun, in folders it keeps
- The owner had to sign in with `CLAUDE_CONFIG_DIR` in a terminal and type the folder. Orca's
  way is better: make a folder per account and run the CLI's own login in it. No tokens of our
  own, nothing scraped: `claude auth login --claudeai` / `codex login`.
- **Folder:** `~/.bosun/accounts/<account id>/claude` (or `codex`), stored as the canonical
  path the login used. Claude Code names its Keychain item after a hash of the config dir, so a
  turn must pass the very same string or it finds no sign-in.
- **Shared setup:** settings, CLAUDE.md, skills, plugins, agents, commands, hooks, output styles
  and keybindings (Codex: config.toml, AGENTS.md, skills, prompts, rules) are symlinks to the
  owner's own. The sign-in, `.claude.json`, sessions and history stay the account's own.
- **Browser:** `BROWSER` is a script that writes the page's address to a file and opens it, so
  the app can offer Open again and Copy link. The CLI waits on localhost for the browser, so the
  page opens on the daemon's machine. `BOSUN_OPEN=off` (tests, demos) opens nothing.
- **Who:** `claude auth status --json` (email, subscriptionType); for Codex only the email and
  plan claims of `auth.json`'s ID token are read. An account Bosun already has, or the default
  sign-in, is refused and signed out, so a mistaken pick in the browser costs nothing.
- **Remove** of a folder Bosun made runs the CLI's logout (which deletes the Keychain item)
  before deleting the folder. Folders the owner gave are left alone.
- **Safety** (from the security review): only the exact folder `<home>/accounts/<account id>/<agent>`
  counts as Bosun's, and only it is deleted; `account.add` refuses any folder under
  `<home>/accounts` or with `..`. One sign-in per agent waits at a time. Only addresses on the
  sign-in hosts (claude.ai, claude.com, anthropic.com, openai.com, chatgpt.com) are shown or
  opened. One account per person per agent (a unique index).
- **Left as is:** any paired device may start a sign-in, as it may change everything else; the
  page's callback is on the host's localhost, so only a browser on the host can finish it. The
  owner's `settings.json` is shared, so an API key set there applies to every account.

## 2026-12-12 Bot turns use Claude Code's default output style

- **Why:** a bot's Claude Code reads the owner's own `~/.claude/settings.json`. An output style
  set there (like "Concise") adds a reminder to every turn, and on a turn with nothing to say
  (a card answer) the model replied with the reminder itself.
- **How:** bot turns pass `--settings {"outputStyle":"default"}`. Workers keep the owner's style:
  they are the owner's own coding sessions.
- **Also:** a block changed in a message that is still streaming (an answered card) goes to apps
  as a block event. Apps keep their own copy of a streaming message and skip re-reads of it, so
  the card kept its buttons after it was answered.

## 2026-12-13 A reply below a question closes it

- **Why:** a bot's options may not fit. When the owner writes their own answer instead of
  pressing one, the old buttons should not stay around to be pressed later.
- **How:** an owner's message closes that chat's open question cards (status expired, answer
  "skipped", shown as "You replied instead"). Approval cards and questions a worker waits on stay:
  something is blocked on those.

## 2026-12-13 Local tools: Bosun installs free tools and gives them to bots as skills

- **What:** Settings > Local tools. The first is image generation: mflux (Apple MLX) running
  FLUX.2 Klein 4B. Chosen because it is Apache 2.0, needs no Hugging Face sign-in, is 16 GB and
  makes a 1024×768 image in about 7 s with about 10 GB of memory (measured on an M5 Max).
- **How it installs:** fixed commands only. `uv` from `PATH` or the usual folders (the app's
  daemon has a short `PATH`); if missing, `brew install uv`, else Astral's own installer. Then
  `uv tool install --upgrade mflux`, then one 256 px image that downloads the model and proves it
  runs. Progress is the size of the model's blobs folder.
- **What Bosun owns:** `<home>/tools/images.json` records whether Bosun installed mflux and the
  exact model folder it downloaded. Remove uninstalls and deletes only those, never an mflux or
  model the owner had. uv stays.
- **Bots:** a bot gets the tool as a skill file with this machine's own program path, in single
  quotes. Bot turns allow reading their skills folder with a `Read(//<dir>/**)` rule rather than
  `--add-dir`, which would also allow writing there.
- **Left as is:** mflux and the model are not pinned to a version (the same trust as running the
  commands by hand). Any paired device may install or remove, as it may change skills.

## 2026-12-13 Local tools hold several models; the owner picks the one bots use

- **What:** image generation offers FLUX.2 Klein 4B (16 GB, fast, edits), Z-Image Turbo (33 GB,
  photographic) and Qwen-Image 2512 (58 GB, text and layouts). All Apache 2.0 and ungated on
  Hugging Face, all run by mflux 0.19 (`-m <id>` names them). Sizes are the files mflux fetches
  (transformer, text encoder, VAE, tokenizer), summed from Hugging Face's API on 2026-12-13.
- **Left out:** FLUX.2 Klein 9B and Krea 2 are gated (a Hugging Face sign-in and licence click),
  which breaks one-click.
- **How:** a download is the same install job with a model; when it finishes that model is picked.
  `<home>/tools/images.json` keeps the pick and every folder Bosun downloaded; Delete removes only
  those. Picking or deleting rewrites the skill of every bot that has the tool.

## 2026-12-13 Every feature that needs software on the Mac sets itself up with one click

- **Rule:** a feature that needs a program or model installs it from the app: a card in Settings >
  Local tools with what it installs, about how much it downloads, progress, Cancel, and a failure
  that says why. Only what Bosun cannot install (Xcode, Homebrew) is a sentence that says so.
- **Simulators (like Orca's):** iOS lists, boots and screenshots with `xcrun simctl` (Xcode). Touch,
  typing, buttons and a live MJPEG stream come from serve-sim (Apache 2.0, what Orca bundles),
  which setup installs with npm into `<home>/tools/serve-sim` (Node from Homebrew if missing).
  Android setup installs the command-line tools with Homebrew (and OpenJDK), then platform tools,
  the emulator and an Android 15 arm64 image into `~/Library/Android/sdk`, and makes `Bosun_Pixel`.
  It runs `sdkmanager --licenses`, so the card says setting up accepts the Android SDK licence.
  Emulators run with `-no-window`; the app shows them with screenshots and drives them with
  `adb shell input`. Coordinates are 0..1 on both.
- **Bots:** MCP tools `sim_list`, `sim_boot`, `sim_shutdown`, `sim_screenshot` (a picture),
  `sim_act` (tap, swipe, type, button, wait), `sim_install`, `sim_launch`. The owner sees the same
  device in the Devices view.
- **Left as is:** the stream is served on the host's 127.0.0.1, so a remote host's devices show as
  screenshots. Gestures go through `serve-sim gesture` (Orca sends them over serve-sim's WebSocket).

## 2026-12-13 Small things from first use

- **The Default account:** the agents' own sign-in (what a bot without an account uses) is listed
  at the top of Accounts as "Default", read from `claude auth status` and Codex's `auth.json`
  (`account.defaults`), so "this account is already here" makes sense.
- **Usage by account:** `usage.summary` and `usage.list` take an `account` (a name; empty is the
  default sign-in), and the summary has a By account table.
- **The last chat:** the app keeps what was open in `localStorage` (`bosun.last`) and opens it on
  start, waiting up to 4 s for its host's list.
- **Pictures:** a picture in a chat opens full size on a click; Escape or a click outside closes it.

## 2026-12-13 Pairing is a choice of address, and the daemon listens only there

- **Choice:** Settings, Hosts lists how other devices can reach this Mac (`host.network`): its
  Tailscale address (from `tailscale status --json`, shown by its MagicDNS name) and its address on
  the network of the default route (`route -n get default`, `ipconfig getifaddr`). The owner picks
  one and clicks "Show pairing code": the daemon opens a second listener on exactly that IP and the
  same port (`host.listen`), then makes the link. No text box, no restart, no `BOSUN_BIND`.
- **Why one address, not 0.0.0.0:** loopback stays the only way in for this Mac's own app, agents,
  hooks and model proxy. The extra listener refuses `/mcp/`, `/worker-hook/` and `/proxy/` with a
  404; everything else still needs a device token. Stop closes the listener and the RPC sockets
  that came through it.
- **Only this Mac moves it:** a paired device cannot call `host.listen`. The choice is kept in the
  key-value table and opened again at start; if the address is gone (Tailscale off), the status
  says why and the choice waits.
- **The phone app needs Tailscale:** its iOS rules allow plain connections only to `100.64.0.0/10`
  and `*.ts.net`, so "This network" is labelled for another computer. Without Tailscale the card
  says so with Get Tailscale and Check again.
- **Adding a host takes the copied link:** "Add copied host" asks the main process for the
  clipboard, which hands back only text that is a `bosun://pair/` link.
- **Tests:** `BOSUN_NET_BIN` names stand-in `tailscale`, `route` and `ipconfig`; the stand-in
  Tailscale address is `::1`, which a test can listen on beside 127.0.0.1. e2e tests get an empty
  folder by default so none calls the real programs.

## 2026-12-13 MCP tokens stay in the daemon
- **Choice:** an extra MCP server can have headers (URL servers) and environment variables
  (command servers). A value marked secret is saved as a vault API key and the server keeps only
  the entry's id. A URL server with headers is not handed to the agent: the agent gets
  `http://127.0.0.1:<port>/mcp-ext/<turn token>/<name>`, and the daemon forwards each request with
  the headers added (the agent's own `Authorization` is dropped), streaming the answer back.
- **Why:** the same rule as API-key accounts (`/proxy/`): a secret the agent never holds cannot be
  printed, logged or sent somewhere else by it. The turn token ends with the turn, and the route is
  refused on the network listener.
- **The vault's origin rule holds here too:** a header's key must be kept for the server's own
  origin, and it is checked again on every use, so changing a server's URL never carries a token
  to the new host (the owner types it again). A variable's key is kept under
  `https://<server>.mcp-env.invalid`, a site that does not exist, so only that server can use it
  and no other vault path can send it anywhere. `mcp.test` follows the same rule, so no RPC can
  aim a stored key at another URL. Redirects are not followed.
- **What passes the forward:** only MCP's own request headers (`accept`, `content-type`,
  `mcp-session-id`, `mcp-protocol-version`, `last-event-id`, `user-agent`) go on, and the server's
  headers replace any of the same name; only `content-type`, `mcp-session-id`, `cache-control` and
  `www-authenticate` come back (no cookies on 127.0.0.1).
- **Command servers are weaker:** the agent starts the program itself, so it gets the variables for
  that turn: in the 0600 MCP config for Claude Code; for Codex in its environment under
  `BOSUN_MCP_<SERVER>_<n>`, passed on with `env_vars` and set by the start script, never in the
  arguments, where `ps` would show them.
- **Paste instead of typing:** the form reads the setup text other apps print rather than asking for
  each header. It only reads the text; nothing pasted is run.

## 2026-12-13 Local model servers are API accounts with no key
- **Choice:** Ollama, Splash and LM Studio are providers of an API account (`ollama`, `splash`,
  `lmstudio`), not a new kind of thing. All three serve the Anthropic Messages API and the OpenAI
  Responses API, so the agent runs through the same proxy as any API account: usage is read from
  each answer, the turn token is checked, and the agent's set-up is one code path.
- **Why the proxy and not the server directly:** usage rows, budgets and the per-turn token stay
  the same; and the proxy can answer `count_tokens`, which Ollama does not have (Claude Code's
  calls to it hang), with a rough count of its own.
- **Claude Code's other model names:** it asks for Haiku and others for side work; a local server
  serves one model, so every `ANTHROPIC_*_MODEL` points at it, as Splash's own launcher does.
- **Starting a server:** only the app or LM Studio's command, never a model download: models are
  large, and each app has its own place to pick them.
- **Cost:** recorded as $0 with the source "local", so it counts as use, not as money.
- **Only on this Mac:** a local provider's base URL must be 127.0.0.1 or localhost, so "no cost"
  is true and budgets are right. A model server on another machine (over Tailscale, say) is an
  OpenAI-compatible account. Start opens the exact app found in Applications, once at a time.

## 2026-12-13 Pi runs with a Bosun extension, not a fork of its config
- **Choice:** each Pi turn loads a Bosun-written extension with `-e`, which registers Bosun's MCP
  server, the bot's servers and (on API accounts) a `bosun` provider, and gates tool calls with
  Pi's `tool_call` event by asking Bosun's `approval_prompt` tool, the same one Claude Code asks.
- **Why:** Pi reads MCP servers only from its config files and has no permission prompt. Writing
  into `~/.pi/agent` would change the owner's own Pi; a per-turn extension changes nothing outside
  the turn's scratch folder.
- **Secrets:** the turn's MCP address (with its token), server headers and variables are in a 0600
  JSON file named by `BOSUN_PI_CONFIG`, never in the arguments. The provider's key is the turn
  token; the real key stays in the daemon.
- **Asked about: everything but an allowlist.** Only `read`, `grep`, `find`, `ls`, codemode,
  tool search, MCP resource tools and Bosun's own tools pass without asking; any other tool
  (Pi's built-ins, another extension's, other servers' MCP tools) goes to Bosun, so a tool added
  later is gated by default. Built-ins take Claude Code's names (Bash, Edit, Write, Glob...) and
  MCP tools the real server name, so rules and cards read the same; `--exclude-tools` gets Pi's
  spelling of a blocked tool. Auto mode asks like Ask: Pi has no reviewer of its own.
- **Reads are not asked about,** anywhere on disk, as with Codex's sandbox; Claude Code asks for
  reads outside the folder. Accepted for now.
- **Isolated bots:** none of the owner's extensions, skills, templates or context files (the
  project's AGENTS.md is put in the system prompt instead), and the extension blocks MCP calls to
  servers that are not Bosun's or the bot's (the owner's `~/.pi/agent/mcp.json` still connects).
- **Prompt and system prompt** go on stdin and in a 0600 file: Pi reads an argument starting
  with `@` as a file, and a system prompt that names a file as that file.
- **Owner-trusted code:** the owner's own Pi extensions run after Bosun's check and could change
  a call after it was approved; a server named `bosun` in the owner's own Pi config would win over
  Bosun's. Both are the owner's own setup, not the agent's, so they are left as they are.
- **Chat completions for compatible providers:** OpenRouter, compatible servers and the models on
  this Mac use Pi's `openai-completions`; Anthropic uses its Messages API, OpenAI Responses.
- **Like Orca, with approvals:** Orca's Pi refuses anything but full access. Bosun keeps Pi under
  the bot's rules and approval mode through the extension, and takes Orca's care with it: config
  read once and removed (file and variable), each extra MCP server registered on its own so one
  refusal does not stop Pi.
- **Model list from Pi itself** (`--list-models`, run in a temp folder with project files
  untrusted), kept 5 minutes (30 s when empty) with calls at the same time sharing one run; `null`
  means Pi is not installed, so the app does not tell such owners to sign in.

## 2026-12-13 OpenRouter sign-in is OAuth PKCE through the daemon
- **PKCE, not a pasted key:** OpenRouter's PKCE flow makes a key per app with one click and no
  client secret. The verifier never leaves the daemon; only its S256 challenge goes in the URL.
- **Callback on the daemon, local only:** `/openrouter/callback` is served only to this Mac (like
  `/proxy/`), on `localhost`, which OpenRouter allows on any port. It acts only on a pending
  sign-in whose random `state` matches (compared in constant time), and each sign-in is used once.
  It answers only a peer on this Mac with a `Host` of `localhost` or `127.0.0.1` at the daemon's
  port (no DNS rebinding), with `no-store`. A daemon bound to one non-loopback address uses paste
  mode. Left as is (Low): the browser may try `[::1]` for `localhost` first, where the daemon does
  not listen, so another local user holding that port could catch the code and state; PKCE keeps
  the code useless to them, but they could spoil the sign-in.
- **Paste mode for other devices:** a browser on another device cannot reach this Mac's
  localhost, so its link has no callback and OpenRouter shows the code; the code is sent with
  `account.signin.code` and swapped the same way. The verifier still stays in the daemon.
- **Key in the vault, account is an ordinary API account:** the proxy, usage, cost, balance and
  budgets already work for OpenRouter accounts, so sign-in only makes one.
- **Claude Code model names:** Claude Code asks for its own model names; on OpenRouter they are
  mapped with `ANTHROPIC_DEFAULT_*_MODEL` to OpenRouter's `~anthropic/...-latest` ids.
- **Test seams:** `BOSUN_OPENROUTER_URL` is read only in debug builds; e2e runs record the URL the
  app would open (only with `BOSUN_E2E`) instead of opening a browser.

## 2026-12-13 What runs a bot is one menu, and the agents say what they can run
- **One menu, four columns:** agent, account, model and thinking depend on each other (an
  account belongs to an agent, a model to an account, levels to a model), so they are picked in
  one place where each column narrows the next. Approvals stay a chip of their own.
- **Saved on a model or a level:** trying another agent or account in the menu changes nothing
  until a model or level is picked, so looking does not move the bot.
- **The agent's own list:** Claude Code (stream-json `initialize`) and Codex (`app-server`
  `model/list`) answer with their models and the levels each takes; asked in a temp folder with
  no settings sources or MCP servers, then stopped; no model is called. Kept five minutes.
- **The daemon builds the lists** (`model.choices`), not the app, so the phone and CLI can use
  them and the price table, local servers and CLIs are read in one place.

## 2026-12-13 No "Default": the exact model and level, and the right panel as sections
- **Exact values, worked out in one rule:** an empty model or level meant "whatever the agent
  does", which the app could not show. The daemon now marks each list's default model and each
  model's level, and both the daemon (at turn time) and the app apply the same rule: the bot's
  own model, else the marked default; its level if the model takes it, else the model's own; none
  for a model that does not think. Stored bots keep empty fields; they resolve the same way.
- **Whose default:** the owner's own agent settings win (Claude `settings.json` model and
  effortLevel, Codex `config.toml` model and model_reasoning_effort, Pi `settings.json`
  defaultProvider/defaultModel/defaultThinkingLevel), because that is what the agent would run;
  a setting the list lacks ("opus[1m]") is added as a model. The fake agents in tests skip this,
  so tests never read the owner's files.
- **Level when no one says:** "high" for Claude Code, else "medium", else the
  middle level.
- **Turn cost:** resolving at turn time uses the same cached list as the menu (five minutes);
  an empty list (not answering, demo) passes the bot's values as they are.
- **Right panel:** tabs that scrolled sideways are now stacked sections with one open, so every
  part is one click away at any width and nothing hides past the edge. A project's Info and
  Overview showed the same workers, items and commands twice; they are one Overview now.

## 2026-12-13 Clear chat and memory
- **The summary turn is hidden and deleted**: it runs as a normal turn (same agent, same session,
  so it sees the whole chat) but sends no chat events, and its message is removed after; the
  summary lives in the divider and the `chats/` file. Storing it archived would have put Bosun's
  own instruction into search results.
- **Archive, not delete**: cleared messages get `archived_at`; `messages()` and group catch-up
  skip them; `chat.archive` pages them for "Show earlier messages"; FTS5 indexes them for
  `chat_search`. Live messages are not indexed (the agent already has them).
- **Memory seen vs told**: each session stores the memory it started with (`memory_seen`) and the
  last version it was told (`memory_told`). The system prompt is built from `seen`, so a memory
  write no longer changes it and busts the prompt cache; the difference is a short note before
  the next message. Group memory is part of the same snapshot.
- **`memory_write` stays** for whole-file edits but puts back any line it would drop, so a bot
  cannot lose memory by rewriting from a stale copy; removing is `memory_forget`.
- **Dedupe at 0.8**: token overlap (Dice) between a new line and each line there; simple and
  local, no model call.
- **Tidy is checked, not trusted**: the model answers with JSON steps on `L<n>#<hash>` refs; a
  stale or unknown ref refuses the whole plan; at most a quarter of the lines can go; history keeps
  the before. Haiku on Claude Code to keep it cheap. Nightly tidy is off under the fake agent so
  tests stay deterministic.
- **Compaction**: Claude Code headless takes `/compact` on a resumed session (per the Agent SDK
  slash-command docs), so Bosun sends it as a hidden raw turn after 270 s quiet, under the 5-minute
  cache life, only when the last turn was past 150k tokens. Other agents are left alone.
- **Catch-up on a move** only in bot chats; groups already send each bot what it missed.


## 2026-12-13 One library for skills, MCP servers and tools
- **Storage**: a library skill is a folder `<home>/library/skills/<name>/SKILL.md` (Agent Skills
  layout, files beside it allowed); servers are rows in `library_items` (config JSON); who has
  what is `assign` (`all`/`some`/`none`) plus `library_bots`. `all` covers bots made later.
- **Project skills stay in the repo** (`.bosun/skills`), shown in the Library with their project,
  not copied into `<home>/library`. The plan said migrate them; copying would split one file in
  two and stop them travelling with the repo. They start as `some`, given to the project's bots
  (minus the old `skills_off`).
- **Migration** (once, kv `library.migrated`, safe to rerun): personal bots' `.md` skills become
  library skills (`<name>/SKILL.md` with front matter), identical texts merge into one item given
  to every bot that had it, a different text under a taken name becomes `<name>-2`; `skills_off`
  is respected; each bot's MCP servers move in, equal servers (name aside) merge, a clashing name
  becomes `-2` and its vault entries' origin follows; the old "local image generation" skill
  becomes `tool:images`. Old files are left where they were and no longer read;
  `settings.mcp_servers` is emptied.
- **Native skills**: Claude Code gets a per-bot plugin folder (`<home>/bots/<id>/agent-skills`,
  `.claude-plugin/plugin.json` + `skills/<name>` copies, see the review fixes below) via `--plugin-dir`; checked with `claude
  plugin validate`. It never touches the owner's `~/.claude`. Skills show as `bosun:<name>`.
  Pi gets `--skill <dir>` per skill (loads even with `--no-skills`). Codex reads skills only from
  its own home, which for accounts links to the owner's, so it keeps the old index in the prompt.
- **Token cost**: a skill is its name + description (what loads until used), a server is its
  tool list from the last test; both as characters / 4. No tokenizer call.
- **Health**: servers from `mcp.test` (stored when tested by id); tools from `localtool.list`.
  No "needs update" state yet: nothing reports one.
- **Imports** use the system `tar` and `unzip`: entries are listed and checked (paths, link types,
  sizes) before extracting, and the result is walked again refusing links. GitHub is https only,
  public repos, through the tarball API (50 MB cap).
- **MCP setup text** is still parsed in the client (`mcpPaste.ts`); the daemon checks the result.
- **Main bot**: adding a skill and giving an item to a free bot need no card (an Undo line
  instead); MCP servers and deletes always ask, since a server runs code with the bot's rights.
- **UI**: the Library is three App settings pages (Skills, MCP servers, Tools; Tools replaced
  Local tools and keeps its install page under the list). A bot's "Skills and tools" section only
  switches items on and off; making and setting up is in the Library.

## 2026-12-13 Agents instead of accounts
- **The `accounts` table stays**: sign-ins are its `login` rows and model sources its `api` rows
  (`harness` "" = machine-wide). A new table would have meant moving keys, usage rows and
  proxy routes for no gain; the meaning changed, the storage did not.
- **`bots.source` is added in `Db::open`** (checked with `pragma_table_info`), not as a numbered
  migration, so it cannot collide with a migration number another branch adds at the same time.
- **The in-use sign-in is a kv key** (`agent.in_use.<harness>`, "" = System default), not a
  column: one value per agent, and the CLI's own sign-in has no row to mark.
- **No automatic switching on a limit**: switching silently moved spend and context between
  sign-ins. The turn waits on a card and wakes 5 s after the reset the agent reported (15 min when
  it gave none). The wait lives in memory; a restart ends it rather than resuming a stale turn.
- **A lost sign-in is a card, not a Settings error**, and "Sign in again" logs the same folder in
  again in a temp run folder; a failure signs nothing out and deletes nothing.
- **Sign-ins are listed by name**, System default first, so the list does not jump when one is
  put in use.
- **Installs never use `sudo`**: Claude Code's own installer (user-local), npm global for Codex
  and Pi (Homebrew for a brew-installed Codex). If npm's global folder needs root the job fails
  and says so. Tests run a stand-in installer (`BOSUN_AGENT_INSTALLER`, debug builds only).
- **Pi has no Sign in button**: its sign-ins and keys live in Pi's own setup; the card says to run
  `pi` and `/login`, or add an API key. Pi counts as ready when it lists at least one model.

## 2026-12-14 Settings shell and shared settings parts
- **Nav groups follow what exists**: App (General, Appearance), Library, Models (Agents; model
  sources stay on the Agents page), Security (Vault), Machines (Hosts, Devices). There is no
  Notifications or Approval defaults page because there are no such settings yet. Usage is not a
  page here: a link at the nav's foot opens the Usage sheet, so it has no heading of its own (a
  heading "Usage" over one link "Usage" said the same thing twice).
- **Devices split from Hosts**: Hosts is the machines this app talks to; Devices is what is paired
  with this Mac and pairing another. Same component (`HostsSettings`, `part` prop).
- **The search index is a static list** (`lib/settingsIndex.ts`), not a scan of the drawn pages:
  pages are drawn one at a time. An e2e test walks the index and checks every entry's
  `data-setting` is on its page, so the list cannot drift silently.
- **Narrow is decided by the window** (`matchMedia('(max-width: 899px)')`), not a container
  query: the nav itself is what changes, and it is the window that sets it.
- **The Library's two columns start at an 880 px page**, not 1000: with the 240 px nav, 1000
  would have kept a 1280 px window to one column. **It opens its first item when wide**, so the
  right column is never empty; narrower, nothing opens by itself.
- **Tools have one Used by**: the install card lost its "Bots that can use it" switches;
  `localtool.give` stays in the daemon for the main bot and old clients.
- **Long editing is a sheet, not the fold**: `lib/sheet.ts` holds one open sheet (a component and
  a props getter that follows the bot); `SettingsSheet.vue` is mounted once in `App.vue`.
  `openInstructions(host, botId)`, `openMemory(host, botId)` and `openRoutine(host, botId,
  routine|null)` are the ways in. The old full editors moved: `SectionInstructions` and
  `SectionMemory` keep their names and props (`host`, `bot`) but now show the first lines / a
  count with Edit or Open; the editors are `InstructionsEditor.vue` and `MemoryEditor.vue`.
  `SectionRoutines` opens `RoutineForm` in the sheet. No Section*.vue props or emits changed.
- **Summaries are pure functions** (`lib/summaries.ts`) that take what the caller already has
  (a bot, `BotLibrary`, `BudgetState`, routines, vault entries), so the panel can show folded
  rows without each section loading its data twice.

## 2026-12-14 Right panel modes and the Files mode
- **Modes, not tabs and sections**: the header icons pick one mode; Settings is not a mode but the
  lower half of Overview, so a bot's whole state is one scroll. ⌘n follows the icon's position for
  the chat, so ⌘3 is Files in a project and Terminal for a personal bot.
- **Attention never steals a mode the owner chose**: only a hidden panel or Overview switches to
  Browser; anything else gets a dot. File edits by bots only ever dot Files.
- **Every bot has a browser for the owner** (`pane_project()` may be none); only a project's pane
  opens project files and is driven by the bot's browser tools.
- **File security in the daemon**: a path is checked in words first (no leading `/` or `~`, no
  `..`, no backslash or control characters, no `.git`) and then canonicalised and required to stay
  under the project root; a write refuses a symlink target and a missing parent; `base_hash`
  refuses a save over a file changed on disk. Listing uses `git ls-files` so `.gitignore` holds.
- **CodeMirror 6, lazy**: `FilesMode` is an async component so the editor and its languages are
  their own chunk; languages are imported per file type on first use.
- **Removed**: the Activity fold (the chat and Source control's history say the same), the
  per-panel Settings strip/nav, `SettingsPage.vue`, `TerminalDrawer.vue`, the old compact usage
  rows (the Usage fold shows `SectionBudget`), `SectionRoutines.vue` (one routines list,
  `RoutineList`, with Edit and New in the sheet). Run commands are edited in the Project fold.
- **The sidebar stays when the panel is expanded**: navigation keeps working; the chat is the
  48 px strip.

## `/` in the message box (2026-12-14)
- **Claude Code runs a picked skill natively**: its headless docs ("Run Claude Code
  programmatically", `-p` notes) say user-invoked skills work when the prompt starts with
  `/skill-name`, and plugin skills are named `<plugin>:<skill>`. Bosun already sends `/compact`
  the same way over stream-json, so a skill turn's prompt is `/bosun:<name> <text>`. Not run
  against the real CLI (no quota in tests); the fake agent stands in and echoes the prompt.
  Anything Bosun puts before the owner's words (memory changes, a catch-up, a group's recent
  messages) comes after the command, as part of the skill's input, so the command stays first.
- **Other agents** (Pi, Codex) get "Use your skill `<name>` (<SKILL.md path>) for this:" before
  the prompt. Pi has `/skill:name` in its own UI, but Bosun drives it in JSON mode, where that is
  not documented.
- **`skill` is a field, not parsed text**, checked against every bot that answers (in a group,
  each tagged member). Picking a member's skill in a group tags that member.
- **Commands run in the app** with methods that already exist (`chat.clear` through the clear
  dialog, `chat.compact`, `chat.cancel`, `usage.bot`) plus a new `memory.add` for `/remember`.
  The daemon has no command parser, so an unknown `/word` can never be eaten: it is sent as typed.
  A command is only one when it is the whole message (`/stop now` is plain text); `//` sends a
  literal slash.
- **`/forget` opens Memory** (a bot's Settings → Memory, a group's panel) rather than guessing a
  line to remove. **`/usage`** is a quiet line under the field for a bot; in a group it opens the
  Usage page. The phone runs `/clear`, `/compact`, `/remember`, `/usage` and `/stop`; model,
  approvals and memory stay on the desktop, where their controls are.

## Review fixes on the cleanup (2026-12-14)
- **A skill can't grant its bot anything.** Claude Code acts on SKILL.md front matter:
  `allowed-tools` pre-approves tools while the skill runs, `hooks` runs commands, `shell` picks the
  interpreter of `` !`cmd` `` blocks, `context: fork` + `agent` runs a subagent, `model`/`effort`
  change the turn (checked on code.claude.com/docs/en/skills). The main bot may give an Ask bot a
  skill without a card, so a skill with `allowed-tools: Bash` was card-free Bash. Now each skill
  is laid out as a **copy** (regular files only, links not followed, 5 MB cap) whose front matter
  keeps only a list of harmless keys (`name`, `description`, `when_to_use`, `argument-hint`,
  `arguments`, `disable-model-invocation`, `user-invocable`, `disallowed-tools`, `paths`,
  `metadata`, `license`, `compatibility`, `version`). An allow list, so a key Claude Code adds
  later is dropped too. The copy is made again when the source's files (paths, sizes, mtimes)
  change (a stamp in `agent-skills/.stamps/`). `` !`cmd` `` blocks are left as they are: without
  `allowed-tools` Claude Code aborts any that its permission rules don't already allow, which is
  "the bot still asks". `library.get` returns `ignored` (the keys left out) and the skill's Setup
  says "Not given to the bot: allowed-tools." Pi gets the same copies. Files past the 5 MB a skill
  may have are left out of the copy and named there too.
- **`.git` in any case** is refused by the Files mode (`.GIT` is `.git` on APFS).
- **A project bot's own memory folder.** The review said project bots share
  `.bosun/memory/` and see each other's summaries. A project has exactly one bot (a unique
  index), so that can't happen today, but the plan's layout is cheap and safe if that rule ever
  changes: chat summaries, the journal and `archive.md` live in `.bosun/memory/<bot>/` next to
  `<bot>.md`. An older shared `chats/`, `journal/` or `archive.md` moves in on first use.
  `.bosun/.gitignore` gets `memory/**/journal/` (added to older ones too): the journal is a log
  of this Mac's work, not project knowledge.
- **`chat_search` starts when a bot joined.** `chat_members.joined_at` (a group's creation time,
  or when a member was added; members from before the column keep 0 and see what they saw).
  A bot added to a group can't read the archive from before it joined.
- **Context size = the last call's prompt.** A turn's usage (Claude Code's `modelUsage`) adds up
  every call, so a 20-call turn at 20k context reads as 400k and nearly every tool-heavy turn
  scheduled a hidden compaction. The harness now sends `Context(n)` for each top-level assistant
  event with `message.usage` (input + cache read + cache write; subagents' calls left out) and the
  last one decides. Without one (another agent) nothing is compacted.
- **A server that can't move stays the bot's own.** The library's checks are stricter than the
  old per-bot ones (a name of letters, digits, `-`, `_`; vault entries that exist). A bot's server
  that fails them is no longer dropped: it stays in `settings.mcp_servers` and `bot_mcp` still
  gives it to the bot's turns (after the library's, unless one has its name), so it works as it
  did. It is not shown in the Library; the log names it.
- **Start-up moves never stop the daemon.** `migrate_agents` and `library_migrate` log what fails
  per bot and step and carry on; the library move is marked done only when no step failed, so a
  failed step is tried again on the next start (equal skills and servers are reused, so nothing
  doubles). A new skill whose folder could not be written no longer leaves an empty row.
- **Clear needs something said.** "Nothing to clear" unless a user or bot message is live after
  the last divider, so clearing twice runs no summary turn and writes no empty file.
- **Hidden unattended turns never wait on a card** (tidy-up, quiet `/compact`, a clear's summary):
  over budget, a usage limit or a lost sign-in ends them at once (`TurnResult.held`). Nobody sees
  those cards, and the nightly tidy pass would stop behind one. A clear whose summary turn was
  held archives anyway, with "Archived without a summary from <bot>: <why>" in the divider
  ("Chat cleared", no "saved to memory"); any other failure still refuses the clear as before.
- **Tidy-up on the cheapest model of the bot's own route** (`TurnOpts.cheap`): by the price table
  when it lists the models, else by a small-model name (haiku, mini, flash, nano…), at the lowest
  thinking level it takes (Pi's `off`, Codex's `minimal`/`low`). Nothing cheaper found: the bot's
  model. A reply that is not a plan stores the memory's hash, so the nightly pass waits for a
  change instead of asking every night.
- **The "Earlier chats" index and the skills list are part of the session snapshot.** They sit in
  the system prompt, so a summary written by a clear elsewhere (a group the bot is in) changed
  every other session's prompt and broke its cache. They are kept with the memory a session
  started with (`Snapshot.chats`, `.skills`); a change comes in the next user turn as
  "+ (earlier chats) …" / "(skills)" lines of the memory note. Sessions from before keep what
  they have (the missing fields are filled from now, so no note and no cache break).
- **A restart during a limit wait says so**: the stale message gets "Interrupted: the daemon
  stopped while this waited for the usage limit (resets 3:00 pm). Send it again." (from its
  limit card), not the plain "interrupted".
- **Built-in tools are library tools with no row** (`builtin:<group>`, `source: "builtin"`):
  five groups (browser, computer, workers, vault requests + `http_request`, messaging +
  `hand_off`), each switched per bot in `BotSettings.builtin_off`, so a new bot has them all.
  Memory, items, cards, blocks, routines, usage, run commands and simulators always stay: the
  bot's basics, or (simulators) a Library tool already. "None" switches a group off for the
  bots there are; new bots still start with it. The main bot keeps Messaging and Vault requests
  (the daemon refuses, the switch is disabled). The filter is in the Bosun MCP's `tools/list`,
  and `tools/call` refuses an off tool, so it takes effect on the bot's next turn; the system
  prompt does not change. The tool list is part of the cached prefix, so switching busts that
  bot's cache once, like any MCP change. The main bot giving a built-in back is always a card,
  like an MCP server. Token cost is the group's tool schemas (characters / 4) and counts in a
  bot's total.
- **⌘F**: the window's handler skips keys a page part already took (`defaultPrevented`) and
  leaves ⌘F to CodeMirror inside `.cm-editor`. In the panel's Overview it opens a filter field
  over the folds (title + summary); Esc closes it. ⌘K, ⌘N and ⌘, still work from the editor.
- **No boxes inside folds**: `LIST` and `EMPTY` carry `settings-list` / `settings-empty`
  markers; `PanelSection`'s body drops their frame and pulls rows to the fold's edge. The same
  sections keep their framed lists in the Settings sheet and the app's Settings page.
- **Library Back is named for the list** ("All skills", "All MCP servers") so, next to Settings'
  own Back, the two don't read as the same control.
- **Kept MCP servers are not checked again on save**: `clean_settings` skips `check_mcp` for a
  server equal to one already stored on the bot (the app sends the whole settings back). A
  changed or new one is checked as before.
- **Run commands and Simulators are their own built-in groups** (`run_*` → `run`, `sim_*` →
  `devices`), not part of Computer: Computer is the bot's Linux VM; run commands and simulators
  are on the owner's Mac.
- **Off groups in the prompt**: one line after the rules ("The owner switched these Bosun tools
  off for you: …"), only when something is off. It changes only when a switch changes, so the
  cache holds otherwise.
- **Library move steps are marked one by one** (`library.migrated.<step>`: per bot's skill file,
  per bot's servers, the image tool's skill and bots, project skills). `library.migrated` is set
  once none failed. A retry runs only the failed steps.
- **Tidy's cheap model** needs a list price above nothing, the maker of the bot's own model (by
  the price table's `maker/model` key; Claude aliases by the newest priced model of that name)
  and a lower price than the bot's own. A free, local, unpriced or other maker's model is never
  picked; the bot's own model runs instead.
- **Pull request errors in plain words**: gh's "auth login" and "no git remotes" / "known GitHub
  host" answers become "Not signed in to GitHub…" and "This project has no GitHub remote."; the
  fold summary shortens them. Anything else is gh's own line.
- **The chat's find bar covers panel keys only while focus is in it**: it stays open beside the
  chat, so ⌘1–⌘6 still work once the owner clicks elsewhere.

## 2026-12-14 Sections in the bot list
- **The layout lives on the daemon** (`side.get` / `side.set`, kv key `side_layout`), not in the
  desktop's storage as folders did. Why: the phone and a second Mac should show the same list, and
  AGENTS.md has the daemon own state. The sort and what is folded stay per app: they are how one
  screen likes to look, not how the bots are organised.
- **Whole layout, with a version.** `side.set` takes the whole layout and the `rev` it was based
  on; a stale `rev` is refused (`-32009`) and the app makes its change again on the fresh layout
  (twice at most). Why: every change is small and the layout is small, so one method beats ten
  (add section, move folder, …), and no change made elsewhere is silently lost. The app queues
  its own changes per host and shows each one at once.
- **Starting layout: one section a kind** (Projects, Bots, Automations, Groups), each the home of
  its kind. Rows without a place sit loose in their kind's home, so a new bot needs no write and
  lands where it always did. Until the first save an empty section is not drawn, so a fresh
  install looks as it did before sections.
- **Every kind has exactly one home.** Deleting a section hands its kinds, folders and rows to the
  section the owner picks (the one above by default). Nothing is deleted with a section, and the
  last one cannot go. A kind without a home after a save goes to the first section.
- **Folders this desktop kept before** go to the host the first time it is read with `rev` 0: each
  folder to the section of the kind most of its rows are (Projects when even or empty), rows and
  the Manual order kept. The folders of a host stay in local storage until that host is reached.
- **Groups are rows like the rest** and can be moved into any section or folder.
- **Manual mixes folders and rows** in one order (`order` holds row keys and `folder:<id>`); the
  other sorts put folders first and order them by what is in them, as before. Sections always
  keep the owner's order.
- **Keyboard:** Alt+↑/↓ and Move up / Move down in the menus, plus "Move to" with every section
  and folder. Dragging needs no keyboard twin beyond these.
- **The phone shows, the Mac arranges.** Editing on the phone was left out: drag on a phone list
  needs its own gestures, and the owner arranges on the Mac. Like every other method, `side.set`
  takes any paired device's token; the phone's app simply does not call it.
- **A folder that lands where its name is taken gets a number** ("Misc 2") when its section is
  deleted or it is moved, so those never fail. Folds are kept per host (`<host>:section:<id>`),
  since every host starts with the same section ids.
- **Reworked the same day into a rail (the owner's concept):** sections are no longer stacked
  accordions; a narrow rail of tiles picks the one section the list shows. Kept: the layout on the
  daemon, the starting layout, drag and "Move to" (now onto tiles too), the needs-you amber, search
  (now across every section, labelled by section). Added: an icon per section (`SideSection.icon`,
  a name from the apps' set of twenty; empty means one from its kinds; the daemon keeps only plain
  lowercase names), the `+` tile, Edit… (name and icon), hiding the rail (button, ⌘⇧S, kept per
  desktop) with the section name as the way to switch while it is hidden.
- **Older hosts drop icons.** A host on a Bosun before this change ignores `icon` (serde skips
  unknown fields), so an icon set there is lost and its tiles show the kind's icon. Update it.
- **Before the first save, new things land in their kind's home** (whose tile then shows), not the
  section on screen: a fresh owner looking at Bots who adds a project should see a Projects tile,
  not a project in Bots.
- **The main bot sits above the list in every section**, not on a tile: it manages all of them.
- **New things land where the owner is looking.** Made on this desktop, a project, bot, automation
  or group goes loose into the section on screen (one extra `side.set`); made elsewhere it lands in
  its kind's home as before. Why: with one section shown, a bot made from Work's `+` that appeared
  in Bots would look lost.
- **The picked section is per desktop** (`bosun.sideActive`, `bosun.sideHost`), like the sort:
  two Macs can look at different sections of the same layout.
- **No cyan accent bar** on the section heading as in the concept: DESIGN keeps one accent colour
  (the bot glow); the heading carries the section's icon instead.
- **Phone: a strip of chips** over Home's list, one section at a time, the picked one in ink, an
  amber dot on a chip whose section needs the owner; remembered on the phone.
- **Tests** start every host with one "All" section (a real layout) unless a test asks for the
  starting one, so tests about one thing need not walk sections.
- **Demo**: the demo daemon seeds Work (projects, Client work folder), Personal (bots, groups,
  Studio folder) and Automations, so the demo shows sections without the app doing anything.

## Overview as accordion cards (2026-12-14)
- **From the owner's Claude Design board** ("Bosun sidebar", the "After — accordion" frame): fold
  cards with an icon, the summary under the title, grouped Setup and Running, one open at a time.
- **Kept apart from the design**: Profile stays its own card (name, colour, kind; the design folded a
  profile pick into Agent, but tests, menus and "Settings" links open Profile by name). Vault
  access sits under Running beside Approvals (both say what the bot may do). Tracking, a project's
  Workers, Pull requests and Run, and Danger are not in the design; they go in a Work group on top
  and a heading-less card at the foot.
- **Tracking is left out when empty**, the top row saying "Idle · Nothing tracked" (the design's
  choice). This undoes M18's "empty sections kept" for this card only; Routines and the rest keep
  their "None".
- **The open card's icon takes the bot's colour**: identity colour, the one hue the design used.
- **Folds are stored under a new key** (`bosun.panel-folds`): the old key held several open folds,
  which an accordion can't show. Everyone starts on the default once.
- **Worktrees** (Source control) uses the same card but stays out of the accordion.

## The bot's header replaces the Profile fold (2026-12-14)
- **The header sits above the folds, always open**: face, name, kind and state, then what runs the
  bot and three figures (speed, open items, today's spend). The Profile card is gone, and name and
  colour are edited in place from a pencil on the face (hover reveals it; the colour circles open
  under a hairline; a manager's colour is its project's, so that line points to Project).
- Why: the owner asked for the bot to be visible at the top of the panel rather than behind a fold,
  and the panel's top row was already the bot's identity for Overview.
- **Speed is output tokens a second**, measured by the app from a turn's first streamed words to its
  `done`, over the turn's output tokens (`lib/speed.ts`, kept by message id in memory). It is a dash
  until this app has watched a turn, and turns under 400 ms or with no text are not shown: the
  figure is what the app saw, not a promise about the model. Why not a daemon column: a turn's
  duration is not stored, and a wall-clock estimate per turn would include tool waits.
- **The panel's top row keeps a filter button** for Overview (⌘F opens the same field), so the row
  is not an empty strip above the header.
- Change: to make the speed survive restarts, store `started_at` and `ended_at` on `messages` and
  read it; to bring the fold back, restore `SectionProfile` and its `openSection('profile')` calls.

## Glass bot faces (2026-12-14)
- **Glass is the default face; Classic is kept.** Faces now match the app icon (near-black tile,
  sheen, lit rim). The old slate tile stays as Settings > Appearance > Bot faces > Classic, so going
  back is one click (or flip the default in `packages/ui/src/botface.ts`). The tag `faces-classic`
  marks `main` just before glass landed; `docs/screenshots/bot-faces-classic-vs-glass.png` shows both.
- **One setting for every face**, kept per device in `localStorage` (`bosun.faceLook`), not on the
  host: it is how this screen draws, like the theme.

## Unread replies (2026-12-14)
- **One read mark per chat, on the host**, not per device: opening a chat on the phone reads it
  on the Mac. The mark is a `seq` that only moves forward (two devices racing cannot un-read),
  except `chat.unread`, which puts it just before the last bot reply.
- **What counts**: finished bot messages (replies, worker notes, routine results in the bot's chat,
  cards). Not the owner's words, not system dividers, not a reply still streaming (so nothing flashes
  mid-stream), not archived ones. Sending in a chat reads it.
- **Chats from before start read**: the table is made with each chat's newest `seq`, so an upgrade
  does not light up every old reply. Made outside the numbered migrations, like `bots.source`, so
  parallel branches do not collide.
- **Read means seen**: open, window focused, scrolled to the bottom. The open row hides its mark
  while the owner looks, so a reply landing there does not blink. Under the desktop tests the window
  is never focused, so the page counts as looked at (`bosunShell.e2e`) and a test blurs it.
- **Cyan, a status colour**: amber stays "needs you". `--unread` is a new token (dark `#4cc9f0`,
  light `#0a84c6`). A dot plus a heavier name, never a count, to stay quiet.
- **Dock badge** = chats that need the owner or have unread replies, across hosts.

## Panel modes live in the panel; shells for the owner (2026-12-14)
- **The mode icons are the panel's, not the chat's.** The chat header keeps what acts on the chat
  (find, ⋯) and one toggle for the panel. Clicking the open mode's icon no longer hides the panel
  (the icon sits in the panel; the toggle and ⌘. do that). The toggle wears the dot of a hidden
  mode's news, so nothing is lost while the panel is shut.
- **Two rows under 560 px, one row above.** The icons and a mode's tools (address bar, tabs) can't
  share 300–420 px without crushing the tools, so a CSS container query on the head puts the tools
  on a row of their own when narrow. The second row is not drawn when a mode puts nothing there.
  A small extra like Overview's filter goes in `#panel-head-end`, beside expand.
- **A group has no icon row** (it has one mode).
- **The header is not a card.** It read as one more fold card of the same weight as Tracking.
  Flat on the panel, with the face larger and a hairline above its figures, it reads as the
  panel's title. Figures are only ones the app can stand behind: speed and context of the last
  reply it watched, and today's spend. Open items and the kind label went: Tracking and the state
  line already say them. Context is shown only when the model reports its window size.
- **The face is the edit button** (pencil on hover, a click opens name and colour in place). The
  owner asked for an edit icon on hovering the face; making the whole face the target is bigger
  and keeps the pencil from covering the corner of the face.
- **Shells are owner-only by transport**: they are RPC methods like `command.start`, reachable by
  this Mac's app and CLI and by paired devices (the owner's own); bots get no MCP tool for them
  (but see "Known risk: a bot on this Mac can reach the RPC" below: they could read the token). A paired device can already run commands and write files, so
  refusing it shells would protect nothing. The daemon's `BOSUN_TOKEN`/`BOSUN_URL` are removed from
  the shell's environment. At most 8 shells per host, because each is a process that is easy to
  forget; `exit` closes the tab (as in any terminal app) rather than leaving a dead one.
- **Shells are listed on `changed {shells}`** and kept in memory only: after a daemon restart
  they are gone with their processes, like run commands.
- Change: to let devices not open shells, refuse `shell.start` when `conn.device_id()` is set (as
  `host.listen` does).

## Model sources, cards from bot-to-bot turns, the owner's queue (2026-12-14)
- **No silent source pick.** When the main bot names a model that more than one place serves and no
  place, the tool call fails and tells it to ask the owner. Picking a "best" place (say, local
  first) is what put the owner's OpenRouter bot on Splash. A model in exactly one place goes there.
- **A card from a direct (bot-to-bot) turn lives in the asked bot's own chat**, as its own message,
  with `payload.turn` holding the turn's message so `close_turn_cards` still closes it. Direct chats
  have no view in the apps, and adding one would be a second place to look.
- **The asker stops waiting once the bot it asked waits on the owner.** `bot_message` returns at
  once and the late answer starts a new turn in the asker's chat (not from the owner). Before, the
  main bot held its turn (and so its chat) for up to ten minutes.
- **The daemon owns the queue of the owner's messages.** Each queued message gets a runner that, once
  the chat lock is free, runs the queue's front, so reordering (Send now) needs no lock games.
  Send now cancels the running turn rather than denying its card and letting it go on: the owner
  asked for this message next, not for the old turn to finish.

## Review fixes on `todo-batch` (2026-12-14)
- **A paid API key always asks.** `bot_create`/`bot_update` from the main bot post a card when the
  source settled on is an API key the bot is not on yet, checked after the model is placed, so a
  model only a key serves cannot switch spending on silently. An unknown source id counts as paid.
  The sign-in and servers on this Mac do not ask (they cost nothing extra).
- **Send now in a group supersedes the running message.** Each runner marks the message it runs
  with a flag; Send now sets it, and the runner starts none of that message's turns after the one
  it cancels. The responders that had not run are put back right behind the steered message
  (not dropped: they still owe the owner an answer), and such a message can no longer be taken
  back (its text already has answers). Send now cancels the token of the turn that ran when it was
  pressed, never "whatever runs in the chat now", so a turn of the steered message that started
  meanwhile is not stopped.
- **The queue survives a restart, but stale requests don't run by themselves.** The queue is in
  memory. At start, the owner's messages at the end of a chat with no answer below them were
  waiting; those under an hour old are queued again in order (read back from their blocks: words,
  skill, tags, files, a picture as the daemon's kept copy). Older ones get `status: error` and a
  "Send again" link (`chat.resend`): an hour-old "deploy it" should not fire because the Mac woke.
  Storing the queue in the database was the other option; the trailing messages already are the
  queue, so a second copy could only disagree with them.
- **A waiting message is shown once, in the tray.** The chat bubble marked "Queued" went: the tray
  is where it can be sent now, edited or removed, and the chat shows what was sent. A group
  message some bots already answered is in the chat, so `chat.queued` leaves it out.
- **Shells from paired devices are off by default** (Settings › Devices, "Allow shells from paired
  devices"). This revises "a paired device can already run commands, so refusing it shells would
  protect nothing": a run command is one the owner wrote in the project's settings, a shell is
  anything typed. Off, `shell.*` from a device and a device's terminal stream to a shell are
  refused; only this Mac can switch it (as `host.listen`). A shell's environment is an allowlist
  (PATH, HOME, USER, LOGNAME, SHELL, LANG, LC_*, TMPDIR, TZ, TERM, COLORTERM, SSH_AUTH_SOCK,
  `__CF_USER_TEXT_ENCODING`); every `BOSUN_*`, agent key and proxy variable of the daemon stays
  out, and the login shell's own startup files set the rest. A test daemon honours `BOSUN_SHELL`
  (a plain shell with the prompt `$ `); a real one always runs `$SHELL -l`.
- **Known risk: a bot on this Mac can reach the RPC.** Bots that run on the host (not in a
  computer) run as the owner's user, so they can read `~/.bosun/token`, and the host's token is
  accepted from this Mac. Such a bot could call any RPC method (`shell.start`, `command.start`,
  `card.answer`) if it tried. What stops it today is only that its prompt and tools never point
  there; the earlier note "bots hold no RPC token" was wrong. Not redesigned in this round. Ways
  out, later: keep the token in the Keychain (or a socket only the app's process can open) instead
  of a file, or give the app a token the daemon hands over through the Electron main process.
- **⌘` is a menu accelerator.** macOS uses ⌘` to cycle an app's windows, and a page's keydown may
  never see it; an item in the app menu (Terminal › New Shell, `CmdOrCtrl+\``) gets it first and
  sends `bosun:open-shell` to the renderer. The page's own handler stays as a fallback, matching
  `e.code === 'Backquote'` too; a 400 ms guard keeps one press to one shell when both fire.
- **Hero figures say only what is known.** Context is the prompt size of the last reply's last
  model call, which the daemon already read from the agent (`HarnessEvent::Context`); it is kept per
  message (`turn_context`) and served as `UsageTotal.context_tokens` by `usage.by {key: "message"}`.
  The old figure summed the turn's input and cache tokens over every call, so a turn with tools
  read as several times its real size. With no reported figure or no known window the cell is
  hidden. Speed stays measured in the app (from the first words to the end) because the agents
  report no per-call timing and tool time cannot be told apart from the stream; it shows "≈" and
  its tooltip says what it covers. The run line names the source only when it is not the agent's
  sign-in, like the run chip and the Agent fold (the agent's name already says the sign-in).
- **After a restart, a group message's missing answers are asked for** when the message is under
  an hour old: the bots it named that have no reply below it run, the one cut off mid-reply is
  not run again (its reply says "Interrupted", as in a bot chat). Older: left as it is; its
  answers so far stand and the owner can ask again.
- **"Allow shells from paired devices" gates interactive terminals only.** A device can still
  change a project's run commands and start them; that is the owner's own configuration, edited
  in settings, so it is left open and the setting's hint says so.

## 2026-12-14 Add a server: the local daemon runs `ssh`, this Mac's app and CLI only
- **Where:** the local daemon (`servers.rs`), as `server.targets/check/install/job/take_link/
  list/remove`. Rust, testable with a stand-in `ssh`, shared by the app and `bosun server`. It uses
  the system `ssh` and the owner's keys. Refused (`-32010`) to paired devices and to any socket
  not from loopback, like `host.listen`. Bots have no tool for it (the known risk that a bot on
  this Mac could read the host token applies, as for every RPC).
- **SSH:** argument arrays; `-T -x -a`, `BatchMode=yes`, `ConnectTimeout=10`, `ForwardAgent=no`,
  `ClearAllForwardings=yes`, `PermitLocalCommand=no`, `RemoteCommand=none`, then `--`, the target,
  one command. Targets match `[A-Za-z0-9._@:-]`, no leading `-`, one `@` at most. The command is a
  fixed script sent as `sh -c '<script>' bosun '<arg>'…`; values are only quoted positional
  arguments. Unknown host keys are not accepted silently: the owner runs `ssh <host>` once.
  Failures say what to run (`ssh-copy-id`, Remote Login, `usermod -aG docker`).
- **What goes over:** only the two binaries or the image. No token, vault or key of this Mac.
  Everything is written under the remote home (`~/.bosun-server`, the LaunchAgents or systemd user
  folder, the `bosund-data` volume); no sudo, and where sudo is needed the check stops and says so.
- **Listening:** the server's daemon stays on loopback and listens for devices on one address
  (`host.listen` with its Tailscale IP, else its private IP; Docker: `-p <ip>:<port>:7717`). Every
  interface only when the owner ticks "Listen on every network", with a warning.
  `network.rs` now also finds a Linux machine's private address (`ip -4 route get`).
- **The link is a secret:** `bosun pair` runs there; its output is never logged (log lines with
  `bosun://` or `code=` are replaced); the daemon keeps it in memory until the app takes it once
  (`server.take_link`), then the app pairs exactly like "Add copied host". The CLI prints it, like
  `bosun pair`.
- **Vault key on servers:** `BOSUN_VAULT_KEY=file` (0600 under the remote home): a headless login
  over SSH cannot unlock the Keychain.
- **After the security review:** `StrictHostKeyChecking=yes` and `ControlPath=none` are forced (a
  man in the middle cannot become "the server"; a shared connection with agent forwarding is never
  reused); remote text loses control characters before a log or the terminal; only `arm64` and
  `amd64` are installed; `umask 077` on the server; the plist and unit carry a `bosun:server`
  marker and a file without it is neither overwritten nor removed; the data volume is created with
  Bosun's label and only a labelled one is deleted; the link must name the address the check
  found. The main listener now also refuses `/mcp/`, `/proxy/`, `/worker-hook/`, `/mcp-ext/` and
  `/openrouter/` to non-loopback peers, which matters for the Docker image (bound to `0.0.0.0` in
  the container and published on one address).
- **Review fixes:** "this machine" for those paths is loopback or the daemon's own bound address
  (`network::local_peer`, shared with the worker hook), so agents keep working with
  `BOSUN_BIND=<Tailscale or LAN IP>`. An unknown host key is no longer a dead end: the daemon runs
  `ssh-keyscan`, the dialog shows the SHA256 fingerprint and the command that prints it on the
  server, and "Trust this key" appends that key to `~/.ssh/known_hosts` (0600) only if a fresh
  scan still shows the same fingerprint; strict checking stays on. The check reports a busy port
  (`lsof`/`ss`) and reads the launchd/systemd unit or container state, so a stopped install is
  installed again rather than "paired". The release build always runs (incremental) and images
  are tagged `bosund:<version>-<git short hash>-<arch>`, reused only from a clean tree, so a
  stale binary or image is never sent. Transfers get 120 s + 1 s per 200 KB. `server.cancel`
  drops the running install (its ssh child is killed); the dialog can hide while installing (it
  goes on and pairs) or cancel. `server.forget` drops the record of a machine that is gone
  without contacting it; Docker removal also deletes Bosun's image there. A link nobody took is
  dropped after 10 minutes. After a reboot a kept listen address that is not up yet (Tailscale
  starting late) is retried for about 2 minutes. Warnings say what a reboot does: a macOS
  LaunchAgent starts at login; a Docker container on a Tailscale address may fail before
  tailscaled is up (`docker start bosund`). No retry timer was added there: it would need a
  systemd user unit next to Docker, more moving parts than one command.
- **Remove:** stops the agent/service/container Bosun made (a `bosund` container without Bosun's
  label is never touched), removes its binaries and service file, keeps the data unless asked,
  then drops the host from the app without `device.leave` (the daemon is already stopped).

## Add a server: wizard and ways to run it (2026-12-14)
- **Merge by `ssh -G`**, not by parsing `~/.ssh/config`: it applies `Include`, `Match` and
  wildcards the way ssh will. Each alias and each peer is resolved concurrently; a peer matches
  an alias when the resolved hostname is its short name, MagicDNS name or a Tailscale IP. The
  alias wins as the target because it carries the user and key the owner set up. Tests pass the
  fixture config with `-F` (`config.ssh_config`, tests only), so `~/.ssh/config` is never read.
- **Refused key**: the daemon offers alternatives instead of a password prompt (Bosun never types
  one): aliases that resolve to the same host, another user, `ssh-copy-id`.
- **Methods are data from the check** (`methods`, `networks`), and `server.install` re-runs the
  check with the choice and refuses anything not `available`, so the UI cannot ask for a way the
  machine does not allow. Defaults: pair when ours runs; else launchd (macOS), Docker then systemd
  (Linux); Tailscale when it has an IP.
- **Lingering** without sudo: `loginctl show-user` says on; `pkcheck --action-id
  org.freedesktop.login1.set-self-linger` says whether the user may turn it on (most desktop
  distros allow it); otherwise the card shows `sudo loginctl enable-linger <user>` to run and the
  option cannot be ticked.
- **Run until restart** (`nohup`, `setsid` when present) is offered everywhere: it needs nothing
  installed and is the fallback when there is no systemd or Docker. It writes
  `~/.bosun-server/bosund.pid`; remove kills that pid only if it is a `bosund`.
- **Login-shell PATH**: agents are found with `$SHELL -lc` (bash for fish/csh/nu), and that PATH,
  with `~/.local/bin` first, is written into the launchd plist, systemd unit and nohup env, so a
  server's bots see the same CLIs as the owner's terminal there and `agent.install` (curl to
  `~/.local/bin`, `npm -g` on that PATH) works remotely. Not in Docker: the image runs as user
  `bosun` without a writable global npm prefix, so Codex and Pi installs fail there (Claude Code is
  in the image).
- **Switching method** stops and drops the old service file first (`remove` in stop mode), so two
  daemons never fight over the data directory or port.
- **Fake ssh** closes inherited fds and logs under a lock; the Tailscale stand-in is a checked-in
  fixture, because freshly written scripts started slowly under load on macOS and timed out.
- **Review fixes:** every start script writes `listen=<ip|all>` into `~/.bosun-server/install`,
  and "use the Bosun already running there" pairs on that address, not today's choice (an install
  from before keeps the choice). Remove also stops what `install` names and, on a full remove,
  every other way Bosun runs there that carries its marker or label, so a switch cut short leaves
  nothing running. The login-shell probe runs under `timeout 5` when there is one, and nvm's
  newest node `bin` is added. A remote user name goes into a command to copy only when it is a
  plain name (`^[a-z_][a-z0-9._-]*$`), else "your user"; an `ssh -G` host name is used only when
  it is a plain host name or IP. Linux "Run until restart" without lingering warns it may stop at
  logout. The remove script's `rm -rf` paths use `${B:?}`.
- **Sign-in on a Mac over SSH is not known** (real run on m1): Claude Code keeps its macOS
  sign-in in the login keychain, which an SSH session cannot read, so the probe said "not signed
  in" for a signed-in Claude. On macOS the check never reports signed out (only signed in, or
  unknown); the Connect step says "sign-in is checked once Bosun runs there", and when the Bosun
  there is already paired it shows that host's own `agent.list` (it runs in the login session).
  The Done step shows the paired host's agents.
## Faster checks (2026-12-14)
- Rust tests run with `cargo nextest` (every test binary at once): the test step went from 101 s to about 24 s.
  `bosun-proto` still runs under plain `cargo test`, because ts-rs writes the shared generated files and
  isn't safe across processes. Doctests run separately. Without nextest, `pnpm check` falls back to `cargo test`.
- The desktop e2e runs 6 workers (each test has its own app, daemon, temp home and port 0): 3.8 min to about
  45 s. `expect` waits 10 s, and there is 1 retry; a test that needed it is reported as flaky. nextest also retries once (`.config/nextest.toml`). `pnpm e2e` builds
  bosund and the CLI first, because nextest doesn't build binaries that no test needs.
- Running in parallel exposed real races, now fixed: kept pull requests are linked to workers when read (a
  worker started after the last `gh` call showed no link for 5 minutes), and Overview re-reads pull requests
  when a worker starts.

## 2026-12-14 Test fixtures that run executables: link, don't write new ones per test
- Choice: a test that needs a stand-in program links to a checked-in fixture (symlink or hardlink, or runs
  `sh file`) instead of writing a new script per test. State comes from the environment or from the link's
  own folder (`$0`), and the fixture finds its own files through `readlink`. The fake `ssh` turns a copied
  binary into a link to the fixture once `cmp` says the bytes match (the copy still happens and is checked).
- Why: macOS XProtect scans every new executable on its first run, and those scans queue across the whole
  machine (about 0.13 s each, one at a time). With every test binary running at once, the `servers` tests
  waited 11 to 19 s each and some timed out. A link to a file that already ran is not scanned again.
- Change: nothing to change on Linux; if a test must run a fresh executable, expect that cost on macOS.

## 2026-12-14 Isolation levels: OS sandbox first, microVM next
- Choice: a per-bot setting with three levels: Host (default), Sandboxed (Seatbelt on macOS,
  bubblewrap on Linux, plus a per-run egress proxy and a clean environment), Isolated VM
  (microsandbox, libkrun; not built yet). Where a bot runs (this Mac or a server) and how it is
  isolated are separate choices.
- Why: local users keep working on local code with no copying; people who want security get a
  real wall without a Docker account or root daemon. microsandbox over Docker Sandboxes (`sbx`)
  because sbx needs a Docker login and is closed.
- Rules in the fence: hidden folders beat broad writable areas (the temp parent would otherwise
  re-open Bosun's home); only the bot's own folders and read-only memory/skills re-open inside a
  hidden one. Seatbelt is last-match-wins and cannot nest, so the agents' own sandboxes are off
  inside it. A level the host can't run is refused, never run without the wall.

## 2026-12-15 Isolated VM: Debian trixie-slim with native agents, and a patched microsandbox
- Choice: VMs start from `debian:trixie-slim` with Claude Code and Codex installed from their own
  native releases, not `node:22-bookworm` with npm. microsandbox runs from a patched build that
  gives freed guest memory back to macOS.
- Why: both agents are native programs now (npm install is deprecated), so Node is dead weight.
  Alpine is smaller but Google Chrome needs glibc, and a real Chrome inside the VM is planned.
  Stock microsandbox keeps a VM at its peak memory for good; with one VM per bot that adds up.
- Change: drop the patch once microsandbox ships memory return (issue #1938, libkrun PR #931).
  Known gap in the patch: msb snapshot dirty-page tracking is not handled.

## 2026-12-15 One Bosun across servers: this Mac's daemon pairs with each server
- Choice: this Mac's daemon holds a device token of its own for each server the app is linked to,
  made from a fresh pairing link, and the main bot's tools take a `server` field. The server
  judges each request with its own rules and returns either a result or a card for the owner;
  the card is shown here and the yes is carried out there.
- Why: the app's token stays the app's (never handed to the daemon), each link can be revoked on
  the server, and the rules for what needs the owner live in one place (the host that owns the
  bot) instead of being copied. Daemon-to-daemon calls reuse the CLI's RPC client.
- Trade-off: this Mac's daemon can act on every linked server; a server stays as safe as the Mac
  that manages it. Linking is automatic once the owner adds a server to the app.

## 2026-12-15 VM bots share one Claude Code setup token
- Choice: every VM on a host uses one token from `claude setup-token` (valid a year), passed per
  turn as `CLAUDE_CODE_OAUTH_TOKEN`; not a sign-in per VM, and not a copy of the Mac's sign-in.
- Why: Claude Code rotates its refresh token on each refresh, so a sign-in copied into several
  places logs the others out about every 8 hours (anthropics/claude-code #91009, #88947, #56339).
  A setup token is never refreshed. The Mac's Keychain item also holds every MCP server's
  sign-in, so it must not be copied.
- Change: none planned; a year on, "Sign in again" makes a new one.

## 2026-12-15 Who does a project's work: Auto, Model or Workers
- Choice: a per-manager setting. Auto lets the manager make small changes in the owner's checkout
  and start workers for the rest; Model removes the worker tools; Workers blocks the manager's edit
  tools. The rules sit at the end of the project section of the prompt and say they win over the
  instructions, so an owner's own instructions don't need rewriting.
- Why: every worker costs a worktree, a setup and a fresh agent learning the code again; for a
  one-line fix that is minutes instead of seconds.
- The edit tools are blocked per turn, not in the bot's blocked list, because workers inherit that
  list and must keep editing.
- New worktrees clone the installed `node_modules` copy-on-write, only when the lock files are
  byte-equal, so a worker never starts on packages from another lock file.

## 2026-12-16 License: AGPL-3.0-only
- Choice: the whole repo is under the GNU AGPL v3.0, "only" (not "or later").
- Why: it is OSI-approved open source (needed for programs like Codex for OSS), and anyone who
  ships a changed Bosun or runs one as a service must share their changes, so nobody can take it
  closed. The owner holds all the copyright and can still offer other licenses.
- Follow-up: outside contributions need a contributor agreement before they are merged, or the
  owner can no longer relicense alone.

## 2026-12-18 The list of every machine is kept on this computer
- One list across machines is the app's view of the machines it connects to, so it is kept on the
  daemon of this computer (where the app runs), not on each machine, and each machine's own list
  stays as it is for its phones. Rows are keyed by the machine's id, which does not change.

## 2026-12-18 The narrow browser pane is a phone
- Under 640 px the pane says it is Chrome on Android (the same engine), as Edge's sidebar does,
  rather than zooming pages out. A page already open reloads only when it does not fit or is a
  phone page made wide, and never on this machine, so a form or a dev server's state is not lost
  just by moving the panel's edge.

## 2026-12-18 One panel width again; tabs over one bot page; what runs in a VM
- **One width for the right panel.** Per-mode widths came back once and the owner found the
  chat jumping on every mode change. The panel has one width the owner sets; content adapts.
- **Browser tabs are the app's, the host knows the front one.** Bots and the daemon keep one
  page per bot, so the tools, gates and tests stay as they are; tabs only change which page that
  is. Simpler than per-tab state in the daemon, at the cost of tabs not surviving a restart.
- **Markdown renders in the daemon**, not the app, so a bot's `browser_read` and the owner see the
  same page. Raw HTML inside is shown as text and a CSP forbids scripts.
- **A VM gets only the MCP servers that work there.** A broken server costs a bot its turn and
  makes it complain; a server that controls the owner's computer (Desktop Commander) has no
  meaning in a VM. Node is installed so npx servers do work.
- **Linux Sandboxed: own network plus a relay, not Landlock or seccomp.** bubblewrap's
  `--unshare-net` leaves only loopback, as Seatbelt's rule does on macOS. The ports a run needs
  (gate, daemon) cross by unix sockets with `bosund net-relay` inside, so the agent keeps the same
  `127.0.0.1` addresses as everywhere else and no per-harness change was needed. Landlock's
  network rules cover TCP bind/connect by port only, and need a newer kernel.
- **Codex's provider goes in `-c` arguments too.** Its config file sits in a host folder a VM
  does not have; the arguments already pass through the VM's address rewrite.
- **Settings › Models: Harnesses and Local engines.** "Agents" read as bots; the CLIs that run a
  bot are harnesses. Model servers on the machine are a different kind of thing from API keys.

## 2026-12-18 "Agent" in words, `bot` in code

The owner finds "bot" spammy. Words people (and models) read say "agent"; the program an agent runs
on is a "harness", so one word never means two things. Identifiers stay `bot`: renaming RPC methods,
tool names, tables and test ids would break stored data, paired servers on older versions and every
model's tool calls, for no one's benefit.

## 2026-12-18 The simulator belongs to the agent's panel

Devices were a window of their own, apart from the agent doing the work. Like Claude Desktop's
simulator beside the chat, each agent's panel now shows the device that agent uses, and follows it.
One device per agent (the last it used, or the owner's pick there) keeps the agent's default and
the owner's view the same. Swift's macro sandbox is turned off only inside Bosun's own sandbox
(through `XCODE_XCCONFIG_FILE`), because a sandbox cannot start inside another; the outer wall is
what keeps the agent in.


## 2026-12-18 Connectors are library MCP servers that sign in with OAuth
- Choice: a connector is a URL MCP server in the library with `oauth` set. Bosun follows the MCP
  authorization spec: the server's 401 leads to its sign-in server, Bosun registers itself there
  (dynamic client registration, a loopback redirect to `/oauth/callback` on the daemon) and signs in
  with PKCE. Tokens are sealed with the vault key in their own table (`oauth_tokens`), not as vault
  entries, so no agent or vault request can ask for them. `/mcp-ext` adds the access token, only for
  the site it was given for, renews it a minute early and once more on a 401.
- Why: no new concept for agents (they already get MCP servers through `/mcp-ext`), and one click
  for the services that allow self-registration: 16 checked on 2026-12-18 (Linear, Notion, Atlassian,
  Sentry, Vercel, Supabase, Stripe, Canva, monday, Intercom, Zapier, Webflow, Wix, Cloudflare,
  Granola; Hugging Face needs no sign-in). Figma answers 403 to new clients, so it is not listed.
  GitHub, Slack, Asana, HubSpot and Box have no self-registration: GitHub takes a personal token;
  the others need Bosun's own app with each (later), or a client ID the owner brings
  (`connector.connect` takes one).
- The catalogue is a fixed list in `connectors.rs`; search covers remote servers in the official
  MCP Registry. A browser on another machine than the daemon pastes the address it ends on.

## Host git is hardened, but owner actions keep their hooks (2026-12-19)
Agents can write in git's own files (a VM mounts the whole project; a sandboxed agent can repoint a
worktree's `.git` file). Every git the daemon runs gets `core.fsmonitor=false` and
`protocol.ext.allow=never`, which close the ways git starts a program by itself on a read. Hooks are
off (`core.hooksPath=/dev/null`) for git Bosun runs on its own (worker worktrees), but kept for what
the owner asks for in Source control (commit, push, switch), as their own `git` would run them. The
full fix (no writable `.git` config or hooks for isolated agents) is listed in STATUS as open.

## Isolated agents can't make host git run their programs (2026-12-19)
- Choice: Bosun's git ignores every program a repo's own config names (local and worktree
  scope), using the owner's global value or a safe default instead, rather than reading only
  repos an isolated bot touched. Hooks stay as before (on for the owner's actions).
- Why: any agent can write a repo's config (a VM directly, a sandboxed one through a repointed
  worktree); tracking which repos are "touched" would miss some. Cost: one `git config --list`
  per git call, and a repo-local filter other than Git LFS's standard one is not applied by
  Bosun's own git (the owner's terminal git is unchanged).
- Change: if a repo needs its own filter in Bosun's views, set it in the global config.

## A VM's `.git` is a mount of its own (2026-12-19)
- Choice: mount `.git` again on itself, then `hooks` and `config` read only; on Linux sandboxes,
  bind `.git` on itself; on macOS, a literal `deny file-write*` on `.git`.
- Why: read-only `hooks` and `config` alone don't hold: the agent can move `.git` away and make a
  new one. A mount point can't be moved; git's other files stay writable, so commits work.

## The network gate's token is the proxy password (2026-12-19)
- Choice: `HTTPS_PROXY=http://bosun:TOKEN@127.0.0.1:PORT`, checked as Basic `Proxy-Authorization`.
- Why: every client tried sends it from the URL with nothing else to set up. On macOS the token
  can be read from another process's environment; see STATUS (open).

## `~/.claude.json` is locked, not copied, in the sandbox (2026-12-19)
- Choice: deny writes to `~/.claude.json` and an account's `.claude.json`; its backups and temp
  files stay writable.
- Why: a copy can't be given on macOS (Seatbelt can't redirect a path, and moving Claude Code's
  config folder changes its keychain entry, so the sign-in would be lost). Claude Code starts with
  the file read-only (checked; no turn was run, to use no quota); folder trust is written by the
  daemon before the run.


## A sandboxed agent's folder is its own, signed in by setup token (2026-12-19)
- Choice: every sandboxed run uses `~/.bosun/bots/<id>/agent/<harness>`; the owner's agent folders
  are hidden. Claude Code signs in with a one-year setup token per sign-in (the machine's own is
  the one VMs use), handed over on fd 3. Supersedes "`~/.claude.json` is locked, not copied".
- Why: the owner's `~/.claude` holds what their own sessions load before every command (shell
  snapshots, settings, memory); locking parts of it left the rest open. Copying a sign-in fails
  (refresh tokens rotate); a setup token is never refreshed, so copies don't log each other out.
- Change: give an agent a Bosun-made account to keep its sign-in apart from the machine's.

## A sandboxed run's tokens are checked against the caller's sandbox (2026-12-19)
- Choice: on macOS, a request with a sandboxed run's token is taken only when the process at the
  other end of the TCP connection (found with `proc_pidfdinfo`) is in a sandbox that may read the
  run's mark file (`sandbox_check`). A connection found good is remembered for a minute.
- Why: Seatbelt can't hide another process's environment and arguments (`kern.procargs2`), and
  tokens have to be passed somehow. A mark in Bosun's hidden folder tells sandboxes apart without
  tracking process trees, so a process that left its parent still counts.
- Change: if the libproc struct offsets ever change, `callers::mac::tests` fails first.

## Daemon writes in agent-writable folders go through `safefs` (2026-12-19)
A sandboxed agent can write its bot folder and the project's `.bosun`. The daemon runs outside
the wall, so any write or read it does there could be redirected by a link the agent planted.
Rather than open every file relative to a directory handle (`openat`), Bosun removes links
between a trusted root (the project, or `~/.bosun`) and the file, replaces files by rename and
appends with `O_NOFOLLOW`. Before each sandboxed run the same folders are cleaned of links and
pinned, so they can't be swapped while it runs. A race with a still-running process of the agent
remains possible in theory; the run's folders are pinned, so it needs a process outside a run.

## Sandboxed bots get their own package caches (2026-12-19)
Shared caches are code the owner runs later (an edited crate in `~/.cargo/registry/src`, a
Gradle distribution, a pnpm store hardlinked into every project). Each sandboxed bot gets
`bots/<id>/cache` through the tools' own variables; builds download again once per bot. macOS's
`~/Library/Caches` stays writable (the compiler's module cache needs it) except the program
caches. DerivedData stays shared so iOS builds work.

## Nested repositories: refused on macOS, moved aside on Linux (2026-12-19)
A `.git` the agent makes below the project, with `core.fsmonitor` set, runs when the owner's
`git status` sees it as a gitlink. Seatbelt refuses writes to any `.git` below the project.
bubblewrap can't match by name, so on Linux a new one is renamed when the run ends. A sandboxed
agent can't clone a repo inside the project; outside it (temp) it can.

## Device roles: who added it, and a Full control switch (2026-12-20)
- A device added through another device's link is tied to it: revoke the adder and it goes too.
- New devices start with full control, also when another device added them. Only a device with
  full control can make a link, and this Mac's own daemon pairs itself with servers that way
  (`linkServer`), so starting limited would break server links. The owner turns it off per device,
  on the host only.
- Limited is an allowlist (`rpc::LIMITED`) checked before every method, plus terminals refused, so
  a new method is limited until it is added there.

## Plain ws:// pairing: warn, don't refuse (2026-12-20)
Devices connect over `ws://`. On loopback and Tailscale (WireGuard) that is private. On any other
address the pairing link still works but comes with a warning; refusing would break pairing on a
home network the owner trusts. TLS can come later without changing links.

## Antigravity through ACP, on the computer's own sign-in (2026-12-20)
`agy acp` gives what `agy -p` does not: permission requests Bosun can answer with cards, a
system prompt appended per session, model and thinking set per session, and session resume. Its
own tools stay on, as with Claude Code and Codex (Rakazo turns them off; Bosun's agents code).
agy's sign-in lives in the system keyring and `agy login` has no folder flag, so Bosun uses the
computer's own sign-in only: no Bosun-made Antigravity accounts, and no sandbox or VM until the
sign-in can be handed to a walled run.

## Packaging: static Linux builds, release binaries for servers (2026-12-20)
- Linux `bosund` and `bosun` are built for musl (static) with `cargo zigbuild`, so one file runs
  on any distro and inside the server's Docker image. A glibc build tied the AppImage to the
  build machine's glibc.
- A packaged app has no source tree, so "Add a server" can't build the daemon there. It downloads
  this version's `bosund-<version>-linux-<arch>.tar.gz` from the GitHub release and checks it
  against the release's `SHA256SUMS` before anything is copied. A dev build (a repo beside it)
  still builds from source. The address can only be changed in debug builds (tests).
- Release assets keep electron-builder's names, so `latest*.yml` matches them:
  `linux-x86_64.AppImage`, `linux-amd64.deb`, `linux-arm64.*`, `mac-arm64.*`.

## Updates: one code path, signed or not (2026-12-20)
electron-updater checks GitHub Releases. Whether the app installs the update itself is one flag:
yes for an AppImage and a Developer ID build, no for the ad-hoc signed Mac build (macOS refuses to
swap an app that isn't signed by an ID) and a `.deb`. Those show the version and a Download link.
The day the ID exists, nothing changes in the code.

## First run: in the app, and a trial inside the daemon (2026-12-20)
- The first run is a screen of the app, not a separate window or a wizard dialog: four steps, each
  skippable, each using the same parts as Settings (agent steps, model sources), so there is one
  way to install or sign in.
- It asks where the agent works and passes it at creation (`isolation` on `bot.create` and
  `project.add`), so a walled agent is walled from its first turn, not after a settings change.
- "Try the first run" is a daemon mode (`BOSUN_TRIAL`), not test switches: the debug-only
  stand-ins (`BOSUN_AGENT_INSTALLER`, `BOSUN_OPENROUTER_URL`) don't exist in a release build. In a
  trial the daemon itself refuses real installs and sign-ins and points every agent's files into
  the trial's home.

## Source control: conflicts are a state, not an error (2026-12-20)
- A pull, merge or rebase that stops on conflicts returns `state: conflicts`, and `git.status`
  says what is under way. The app draws that state; it never parses git's messages.
- Sides are git's (`ours`, `theirs`) on the wire and named by branch in the app, because in a
  rebase they are the other way round from what people expect.
- Pull asks "merge or rebase" only when the branch has diverged; otherwise both do the same.
- `--autostash` on all three, so a dirty folder is not a reason to refuse.
- Only commands that wait on a remote are killed when given up on (two minutes). A local write
  is left to finish, so no `index.lock` is left behind.



## microsandbox: pinned downloads, our own patched build (2026-12-20)
Set up used to run microsandbox's install script from the network. Now the version, the file
per machine and its SHA-256 are in `vm.rs`, and the daemon does the download, the check and the
unpacking itself (`fetch.rs`, shared with server installs). The patched `msb` is a second,
optional download from Bosun's own release: if it is missing or wrong the stock runtime is used,
because a VM that leaks memory is better than no VM. Updating microsandbox is a code change:
new version, new checksums, a rebuilt patch.

## Browser tabs: the app keeps the list, the daemon keeps the front page (2026-12-20)
Tabs are a thing of one window, so their list lives in the app (localStorage). What an agent's
pane shows is state the daemon owns (agents read and drive it), so that one page is in the
daemon's `kv` table and is checked again by the same rules before it is shown after a restart.
Background tabs come back asleep (title only) and load when clicked: no page loads the owner
did not ask for.

## Setup-token expiry: a date we keep, a card after a turn (2026-12-20)
Claude Code does not say when a setup token ends, so Bosun counts a year from when it stored
it. The warning is a sign-in card with `days_left`, posted after a turn that ran on the token
(not on a timer: an owner who is not using walled agents has nothing to renew). No turn waits
on it, it closes itself after three days, and renewing early is the ordinary
`claude setup-token` step. A token already past its end is left to the signed-out card.

## Linux vault key: the keyring when there is one, never a silent new key (2026-12-20)
On a Linux desktop the vault key goes to the Secret Service, like the Keychain on macOS. A
server has none, so the key file stays the fallback and what installs and tests ask for
(`BOSUN_VAULT_KEY=file`). The risk of a fallback is a second key: the keyring is locked one
morning, Bosun makes a file key, and the vault cannot be read. So a marker file records that
this home's key is in the keyring; from then on a keyring that does not answer is an error the
owner sees ("unlock it and try again"), not a reason to make a key. A home with a key file
keeps using it.

## Linux cookies: read what the browser wrote (2026-12-20)
Chromium on Linux seals a cookie with the keyring's "<Browser> Safe Storage" password (`v11`)
or, when it found no keyring at start, with the fixed password "peanuts" (`v10`). Bosun tries
by the value's prefix, so a profile with both kinds imports whole. The keyring is asked by the
item's label, as the browsers store it; a missing item is not an error until a `v11` value
needs it.

## Linux window: the desktop's title bar, no tray (2026-12-20)
The Mac window draws its own top (hidden title bar, traffic lights inset). On Linux that would
mean drawing window buttons that match no desktop, so the window keeps the desktop's title bar
and hides the menu bar (Alt shows it). A tray icon was in the plan and is left out: GNOME shows
none without an extension, the daemon does not need the app to keep working, and the launcher
opens the window again.

## The app's names: `Bosun` and `bosun`, not `desktop` (2026-12-20)
The workspace package is called `desktop`, and Electron and electron-builder took that for the
data folder (`~/Library/Application Support/desktop`, `~/.config/desktop`) and the Debian
package. `productName` and the deb's `packageName` fix both before anyone outside has them. An
old data folder's files are moved into the new one on first start (file by file, because the
crash handler has made the new folder by then). Only window state and saved hosts live there;
the daemon's data is in `~/.bosun` and does not move.

## Install count: our own page's server, four fields, off forgets (2026-12-20)
The plan named a Cloudflare Worker and a ride on the update check. The update check goes to
GitHub, so it cannot carry anything, and the launch page already has a small server with
SQLite behind Cloudflare: the count is one more route there, with tests, and no new thing to
deploy. The app's side lives in the Electron main process (it is about this install of the
app, not about a daemon; servers do not count). The id is random, kept in the app's data
folder, shown in Settings, and deleted when the switch goes off. The server refuses a body
with any other field, so the code cannot grow a fifth by accident.

## Problem reports: a draft the owner posts (2026-12-20)
No crash service: the report is text the app writes and the owner sends, as a GitHub issue
opened in their browser. Redaction is by shape (home folders, sign-in parts and query strings
of addresses, named secrets, key prefixes, anything 32 or more opaque characters, emails,
other machines' addresses) and errs toward removing. An issue address has a length limit, so a
long report loses its oldest log lines; Copy gives the whole text.

## Codex workers: Codex's own hooks, trusted by hash for one run (2026-12-20)
Codex gained hooks with Claude Code's events, so a Codex worker is followed the same way as a
Claude Code one instead of through a second mechanism. Three ways to make Codex run them were
looked at. `--dangerously-bypass-hook-trust` is one flag, but on the host it would also run
hooks of the repository that the owner never reviewed. Writing trust into `~/.codex/config.toml`
changes the owner's files. The one chosen: hooks and their trust both go in a single
`-c hooks={…,state={…}}` flag, with the keys and hashes read once from `codex app-server`
(`hooks/list`) run in a scratch `CODEX_HOME`. Codex merges that flag with the owner's own
hooks and trust, so theirs still run and still ask for review as before. Inside a wall the
bypass flag is used: the hashes would have to come from the Codex inside the wall, and a hook
there can do nothing the walled agent cannot do already. If Codex cannot list the hooks, the
worker falls back to its older `notify`, which only says a turn ended.

The folder question is answered the same way (`-c projects={"<worktree>"={trust_level="trusted"}}`
for the run), not by writing the owner's config: the project is already the owner's choice in
Bosun, and a worktree is thrown away.

## Codex skills: an extra skills root, not the prompt (2026-12-20)
`skills/extraRoots/set` lasts for one app-server process and Bosun starts one per turn, so the
agent's library skills reach Codex without touching `CODEX_HOME` and without the list in the
instructions. The folder is the one already laid out for Claude Code (`agent-skills/skills`,
copies with harmless front matter). The cost: Codex older than this call fails the turn with
a line that says to update, so the minimum Codex is now 0.153.0.

## Codex worker usage: the session log, found by folder (2026-12-20)
A worker runs in a terminal, so its tokens are not on a protocol Bosun reads. Codex's hooks
give the path of its session log, but that comes from the worker and is not followed: the log
is found under the Codex folder Bosun gave the worker, by the worktree in the log's first
line, in the day folders since the worker started. Codex says the log's format may change, so
lines that do not fit are skipped and a worker then simply shows no usage.


## The vault key: a new one only when nothing can be lost (2026-12-21)
The Keychain lets a program that may not read an item write over it, so "read failed, make a
key, store it" destroys the old key. Two rules now, and both must hold before a key is made:
the Keychain said the item does not exist (not any other error), and the vault has no entries.
The second rule also covers a Keychain that wrongly answers "not found". The other choice was a
marker file like Linux's (`vault.keyring`); the entries themselves are a marker that cannot be
missing or stale, and need no migration for homes that exist. A refused read is an error the
owner can act on (allow the prompt, restart), not something to recover from by itself.
