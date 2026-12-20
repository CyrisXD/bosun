# Bosun protocol

Version 1. The daemon (`bosund`) is the server; the desktop app, the `bosun` CLI and tests are clients.

## Transport
- **Control:** JSON-RPC 2.0 over one WebSocket at `ws://<host>:<port>/rpc`. Default port 7717.
- **Terminals:** binary WebSocket frames per terminal at `/term/<terminal id>` (M4).
- **Bot tools:** MCP over HTTP at `/mcp`, used by agent harnesses, not by apps (M2). An answer
  ready within a second is plain JSON. A slower one (a tool that waits for the owner) goes back
  as an event stream (`text/event-stream`) when the caller accepts one: a keep-alive comment
  every `BOSUN_MCP_KEEPALIVE_MS` (default 15000; 0 turns the stream off), then one `message`
  event with the JSON-RPC answer. Without it an agent's HTTP client drops a silent call after
  five minutes.
- **Webhooks:** `POST /hooks/<routine id>` (M5).
- `GET /health` answers `ok`.

## Auth
The daemon writes a random bearer token to `$BOSUN_HOME/token` (mode 0600) and its port to
`$BOSUN_HOME/daemon.json`. A client authenticates in one of two ways:
- send `Authorization: Bearer <token>` on the WebSocket upgrade (CLI, native clients), or
- send `auth {token}` as its first request (browsers can't set headers on a WebSocket).

A wrong token, or any other call before auth, gets error `-32001` and the socket is closed.
Remote clients get the token through a pairing link (M9).

## Requests
```
→ {"jsonrpc":"2.0","id":1,"method":"bot.create","params":{"name":"Deck","colour":"#44e3ff","kind":"personal"}}
← {"jsonrpc":"2.0","id":1,"result":{"id":"bot_…","chat_id":"chat_…",…}}
```
Errors use `{code, message}`. Codes: `-32700` parse, `-32601` unknown method, `-32602` bad params,
`-32603` internal, `-32001` unauthorized, `-32004` not found, `-32010` refused (a rule said no).

The full method list is `METHODS` in `crates/bosund/src/rpc.rs`; `cargo test` writes it to
`packages/client/src/generated/methods.ts` and the TypeScript client must type every one.
Entity shapes are in `crates/bosun-proto`, exported to `packages/client/src/generated/proto.ts`.

## Push model
The daemon never sends data in a change notice. After a commit it sends a small signal and clients
re-read what they show:
```
← {"jsonrpc":"2.0","method":"changed","params":{"topic":"bots"}}
```
Topics: `bots`, `groups`, `projects`, `accounts`, `host`, `items`, `cards`, `chat:<chat id>`,
`memory:<bot id>`, `routines`, `runs`, `workers`, `vault`, `approvals`, `computers`, `devices`,
`usage`, `git:<project id>`, `library`. Topic `*` means "you missed signals, re-read everything". Reconnect is
the catch-up: after connecting, read once.

Live chat turns stream as events to clients that called `chat.subscribe {chat_id}`:
```
← {"jsonrpc":"2.0","method":"chat.event","params":{"chat_id":"chat_…","event":{"type":"text","message_id":"msg_…","text":"Hel"}}}
```
Event types: `turn_started {message}`, `text {message_id, text}` (append), `tool_step`,
`block {message_id, index, block}` (set the block at `index`), `done {message, usage}`,
`error {message_id, error}`. A client that joins mid-turn calls `chat.messages`, which returns the
live message as it stands.

## Messages and blocks
A message is a list of typed blocks (`Block` in the proto): `text`, `tools`, `pr`, `worker`, `diff`,
`table`, `chart`, `image`, `decision`, `approval`, `vault`, `item`, `bot_message`, `routine_event`,
`attachment`, `error`, `cleared`, `library_added` (`{item_id, kind, name, bot_id, bot_name,
undone}`: the main bot gave an item; Undo is `library.undo`). Cards (`decision`, `approval`, `vault`) carry a `card_id`; answer with
`card.answer {card_id, answer}`. Cards never block the chat. A card that waits for an answer
(`approval`, `vault`, `budget`) closes as `"gone"` ("No longer waiting") when the bot that
asked stops waiting (its call was dropped, its turn ended), and when the daemon starts: nothing
waits for it after that. `card.answer` on a closed card is error -32010. A card asked in a direct (bot-to-bot)
turn is posted in the asking bot's own chat as a message of its own; its payload's `turn` names the
turn it closes with.

## Core methods (M1 to M3)
The first milestones' methods, which later sections build on. Shapes are in the generated proto.

| Method | Params | Answer | Notes |
|---|---|---|---|
| `host.info` | none | `HostInfo` | `id`, `name`, `tag`, `version`, `protocol`. Signal: `host`. |
| `host.rename` | `{name, tag}` | `HostInfo` | The tag is the short label shown next to a bot when there are several hosts. |
| `account.list` | none | `Account[]` | Subscriptions and API accounts, never their secrets. Signal: `accounts`. |
| `account.remove` | `{id}` | `null` | Deletes the row; a bot that used it has no account until it is given another. |
| `harness.list` | none | `string[]` | The coding agents this host can run (`claude`, `codex`, `fake` in tests). |
| `bot.get` | `{id}` | `Bot` | One bot; `bot.list` is the usual read. |
| `chat.list` | none | `Chat[]` | Every chat: one per bot, one per group. |
| `chat.get` | `{chat_id}` | `Chat` | |
| `chat.unsubscribe` | `{chat_id}` | `null` | Stops `chat.event` for that chat on this socket. Closing the socket does the same. |
| `chat.cancel` | `{chat_id}` | `boolean` | Stops the running turn. `false` when nothing was running. |
| `chat.queued` | none | `{[chat_id]: message_id[]}` | The owner's messages waiting behind a running turn, in the order they run. Signal: `queue`. A group message some bots already answered (see `chat.steer`) is not listed. The queue lives in memory: at start, a trailing owner's message with no answer is queued again when under an hour old, else its `status` becomes `error` (not sent). |
| `chat.steer` | `{chat_id, message_id}` | `null` | Send a waiting message now: it goes to the front and the turn running when it was asked stops (a card it waits on closes as `gone`). In a group, the stopped message's bots that had not answered yet answer after this one. |
| `chat.unqueue` | `{chat_id, message_id}` | `{text}` | Take a waiting message back: deleted from the chat and the queue; its text comes back to edit. Refused once some bots answered it. |
| `chat.resend` | `{message_id}` | `null` | Send again an owner's message marked not sent (`status: error`) after a restart: it is queued and its `status` goes back to `done`. Refused when it is not (or no longer) marked, so two calls at once send it once. Signal: `chat:<id>`, `queue`. |
| `item.add` | `{bot_id, title, body?, status?}` | `Item` | Status is `needs_you`, `in_progress`, `waiting` or `done`. Signal: `items`. |
| `item.set` | `{id, status?, title?, body?}` | `Item` | Only the given fields change. |
| `item.comment` | `{id, text}` | `Item` | Appends `{at, text}` to the item's `comments`. |
| `item.delete` | `{id}` | `null` | |

## Terminals (M4)
`/term/<id>?token=<token>`. On attach the daemon sends one binary frame with a snapshot of the
screen, then frames of `8-byte big-endian sequence number + raw PTY bytes`. Client text frames are
JSON: `{"type":"input","data":"…"}` or `{"type":"resize","cols":120,"rows":32}`.

## Workers (M4)
RPC: `worker.list {bot_id?}`, `worker.read {id, lines?}`, `worker.send {id, text}`, `worker.stop {id}`,
`worker.remove {id}` (also removes the worktree), `worker.pr.refresh {id}`.
Signal: `changed {topic: "workers"}`.
MCP tools for bots: `worker_start {name, task, harness?, mode?, repo?}`, `worker_send`, `worker_read`,
`worker_stop {worker, remove?}`, `worker_list`.

### Terminal stream
`GET /term/<worker id>` (WebSocket). First client message: `{"token": "...", "resize": [cols, rows]}`
(or send `Authorization: Bearer`). Server frames are binary, `[kind u8][seq u64 BE][bytes]`:

| kind | meaning |
|---|---|
| 0 | snapshot: ANSI bytes that redraw scrollback, screen and cursor on a blank terminal |
| 1 | output: raw bytes from the program, `seq` rises by one per frame |
| 2 | exited: bytes are the exit code as text |

Client frames: binary = keys to the program; text = `{"resize": [cols, rows]}`.

### Agent hooks
`POST /worker-hook/<token>/<stop|notify|working|moved|permission>`, accepted from this machine
only (loopback, or the daemon's own address when `BOSUN_BIND` names one). The token is per
worker and is given to the agent in `BOSUN_WORKER_HOOK`.

- `stop`: the agent's turn ended. `working`: the owner typed. `moved`: a tool ran, so a wait is
  over (it never wakes a worker that finished). `notify`: the agent waits on a person; only `notification_type` empty, `permission_prompt`, `elicitation_dialog`
  and `elicitation_url_dialog` count (the idle notice does not).
- `permission` is Claude Code's `PermissionRequest` hook: the body is the hook's input
  (`tool_name`, `tool_input`) and the response body is what the hook prints, so it is the
  decision: `{"hookSpecificOutput": {"hookEventName": "PermissionRequest", "decision":
  {"behavior": "allow" | "deny", "message"?, "updatedInput"?}}}`, or `204` with no body to leave
  it to the agent's own dialog. The request stays open while the owner decides.

### What a worker needs from the owner
Nothing a worker needs is only in its terminal:
- **A permission request** goes through the manager's block and allow lists first, then the
  approval mode of the turn that started the worker (a routine's own mode, and "nobody is
  there" for a run without the owner; Auto judges against that turn's request, not the task the
  manager wrote). What is left is an `approval` card in the manager's chat, in a message of its
  own: `intent` "Worker <name> wants to run a command", `preview` the exact command (a long one
  is cut in the middle, never at the end) and up to 8 other fields of the tool's input. `tool` is
  empty: the card offers Allow and Deny only and makes no rule. A card for a run without the
  owner has `expires_at` and is a deny when it runs out. The terminal's dialog stays up beside
  the card; the first answer counts.
- **A question** (`AskUserQuestion`, one answer per question) is a `decision` card per question:
  `question` is "Worker <name> asks: …" with one more line per option that has a description.
  The answer goes back to the worker; the manager gets no turn for it. One that runs out on a
  run without the owner is a deny.
- **Any other wait** (`notify`) is a message "Worker <name> is waiting for you in its terminal."
  with a `worker` block, once per wait. It is not a card.
- While a card of a worker is open or a worker is `waiting`, its manager's status is `waiting`,
  also in the middle of the manager's own turn and when the owner writes to it meanwhile.
- A card whose asker no longer waits closes with `decision` / `answer` `"gone"`: the request
  was answered in the terminal, the worker's turn or the worker ended, or the daemon restarted.
  At most 8 cards per worker are open at once; past that its requests stay in its terminal.

## Routines (M5)
RPC: `routine.list {bot_id?}`, `routine.create {bot_id, name, prompt, triggers, filters?, timezone?,
in_chat?, remember_items?, active?}`, `routine.update {id, …fields}`, `routine.delete {id}`,
`routine.run {id, test?}`, `run.list {routine_id?, limit?}`. Signals: `changed {topic: "routines"}`,
`changed {topic: "runs"}`. MCP tools for bots: `routine_create`, `routine_list`.

Triggers: `{type:"cron", expr}`, `{type:"at", at}`, `{type:"deadline", at}`, `{type:"webhook", secret}`,
`{type:"github", repo, events}`, `{type:"watch", command?|file?, every_secs}`.

### Webhooks
`POST /hooks/<routine id>` with the raw body and `X-Bosun-Signature: sha256=<hex hmac-sha256(secret, body)>`
(or `X-Hub-Signature-256`). Answers: `202 {"status": "running"|"skipped"}`, `401` bad or missing
signature, `404` unknown or paused routine.

## Groups (M6)
RPC: `group.list`, `group.create {name, bot_ids}` (2 to 10 bots), `group.update {chat_id, name?, bot_ids?}`,
`group.delete {chat_id}`, `group.memory.get {chat_id}`, `group.memory.set {chat_id, text}`. A group's id
is its chat id: use `chat.send`, `chat.messages` and `chat.subscribe` with it.
Signals: `changed {topic: "groups"}`, `changed {topic: "group-memory:<chat id>"}`.
MCP tools for bots: `bot_message {to, message}` (blocks until the other bot answers),
`hand_off {to, task, item?}`, `group_memory_read {group?}`, `group_memory_write {text, group?}`.
Chat kinds: `bot`, `group`, `runs` (routine reports), `direct` (one bot asking another).

## Vault, approvals and cookies (M7)
RPC: `vault.list` (names, kinds, origins; never values), `vault.add {kind: "api_key"|"login", name,
origin, secret, username?, header?, prefix?, totp_seed?}`, `vault.delete {id}`, `cookies.browsers`,
`cookies.import {browser, profile, domains}`. Signal: `changed {topic: "vault"}`. There is no method
that returns a secret.
MCP tools for bots: `vault_list`, `vault_request {entry, reason?}` (a `vault` card; waits for the
answer), `http_request {url, vault, method?, headers?, body?}`.
Cards: `card.answer {card_id, answer}` with `allow`, `always`, `deny` or `never` for `approval` and
`vault` cards. Approval lists: `approval.rules {bot_id}`, `approval.rule.set {bot_id, tool, rule}`
(`allow`, `block` or empty to remove).

## Computers (M8)
RPC: `computer.list` (a `Sandbox` per automation bot: `status` running / stopped / missing / none,
`computer` (its shell), `mode` private / team, `controlled`), `computer.start {bot_id}`,
`computer.stop {bot_id}`, `computer.destroy {bot_id}`, `computer.set_mode {bot_id, mode}` (only
while the bot has no computer), `computer.screen {bot_id, control?}` → `{path, width, height,
control}`, `computer.release {bot_id}`, `shot.get {id}` (base64 PNG of a stored screenshot).
Screen: open a WebSocket (subprotocol `binary`) at `path` (`/screen/<key>`) on the daemon's port
within 30 seconds; the key works once and needs no token. The socket carries raw RFB (VNC). With
`control: true` it accepts input and is a lease: one at a time, refused while the bot is thinking
or working, ended by `computer.release`, by a newer lease or by closing the socket. While it is
held, the bot's screen and browser tools are refused.
Signal: `changed {topic: "computers"}`. Image blocks whose `url` is `bosun-shot:<id>` are stored screenshots.
MCP tools for automation bots: `computer_exec {command, timeout_secs?}`, `computer_observe`
(text plus a PNG of the screen), `computer_act {actions}` (click, move, scroll, type, key, wait),
`request_takeover {reason}`, `browser_open {url}`, `browser_read`, `browser_click {target}`,
`browser_type {selector, text}`, `browser_screenshot`, `browser_downloads`,
`browser_use_cookies {vault}`, `browser_fill_login {vault}`, `browser_fill_code {vault}` (2FA: the
login's code secret, or a `code` card where the owner types a texted or emailed code).
RPC `vault.set_totp {id, totp_seed}` adds, changes or (with `null`) removes a login's code secret. `computer_exec` runs in the bot's
shell, which shares nothing with its desktop.

## Many hosts (M9)
Each daemon is one host with its own token. A client connects to each host it knows and keeps them apart.
RPC: `host.pair_link {address?}` → `{link, loopback_only}`. The link is `bosun://pair/<host:port>#<token>`;
the RPC address is `ws://<host:port>/rpc`. Without `address` the link uses the address the daemon listens on.
`loopback_only` is true when the daemon listens on `127.0.0.1`, where no other machine can reach it
(start it with `BOSUN_BIND=0.0.0.0` or a Tailscale IP). CLI: `bosun pair [address]`, `bosun --link <link> <command>`.

## Projects (M10)
A project is a folder with a git repo on the host. It has exactly one bot, its project manager,
made with it and deleted with it.

`project.list`, `project.get {id}`, `project.check {path}` (is the folder there, a git repo, taken;
a name and default branch for it), `project.add {path, name?, colour?, icon?, harness?, model?,
account?, approval_mode?, init_git?, routines?, hello?}` → `{project, bot}`,
`project.update {id, name?, colour?, icon?, default_branch?, worktree_root?, setup_script?,
run_commands?, env_files?, fence?}`, `project.remove {id}`.

- `project.add` refuses a folder that is not a git repo unless `init_git` is true (then it runs
  `git init`). The manager is named after the project and starts a first turn in which it says
  hello (`hello: false` skips it). `routines: true` adds the manager's standard routines.
- `fence` (default on) keeps the manager's workers inside the project. `worktree_root`,
  `env_files` and `setup_script` apply to every new worktree in the project.
- `project.remove` deletes the project and its manager with its chat. It deletes no file: worktrees
  and branches stay, and the manager's memory is first written to `.bosun/pm-memory-<date>.md`.
- Bot kinds are `project`, `personal` and `automation`. `bot.create` refuses kind `project` and a
  `project_id`; `bot.update` refuses a change of project; `bot.delete` refuses a project manager.

## Bots: settings, skills, memory files (M11)
- `Bot.settings` (`BotSettings`): `effort` ("", low, medium, high),
  `worker_harness`, `worker_model`, `max_workers` (1..10, default 3), `workers_open_prs`,
  `vault_allow` (`null` or entry ids), `mcp_servers` and `skills_off`. `bot.update {id, settings}`
  replaces all of it and refuses bad values. `mcp_servers` and `skills_off` are old: skills and
  servers live in the Library (below); servers an old client still sends in `mcp_servers` are moved
  into the Library and the list is emptied.
- `bot.create` also takes `template` (researcher, assistant, watcher, daily-report),
  `approval_mode` and `hello` (start a first turn in which the bot greets the owner).
- `memory.files {bot_id}` → `MemoryFile[]` (main file first); `memory.read` and `memory.write`
  take an optional `name`; `memory.delete {bot_id, name}` (not the main file).
- `mcp.test {id?, name?, command?, url?, headers?, env?}` → `McpTest {ok, server, tools, error,
  tokens}`: starts the command (stdio) or calls the URL, shakes hands and lists tools; eight
  seconds at most. `tokens` is about what the tool list costs a turn. With `id` (a Library server)
  the result is stored on the item as its health and cost.
- `routine.preview {expr, timezone?}` → `CronPreview {valid, words, next}` (3 run times, ms).
- `Routine.approval_mode` (`null`: the bot's own); `routine.create` and `routine.update` take it,
  `routine.update {approval_mode: null}` clears it.
- Change signals: `memory:<bot>`, `skills:<bot>`.

## The Library (cleanup)
One place for skills, MCP servers and tools; each item is given to all bots (new ones too), some
or none.
- `LibraryItem {id, kind, name, description, source, project_id, project_name, assign, bot_ids,
  tokens, health, health_note, checked_at, mcp, path, updated_at}`. `kind`: `skill`, `mcp`,
  `tool`. `source`: `library`, or `project` for a skill from a repo's `.bosun/skills` (it stays in
  the repo; id `proj_…`). `assign`: `all`, `some` (`bot_ids`), `none`. `tokens`: a skill's
  name and description (what an agent loads until the skill is used), a server's tool list (from
  its last test). `health`: `ok`/`failing` (servers, from a test), `installed`/`needs_model`/
  `missing`/`unsupported` (tools), or empty. Tool ids are `tool:<name>` (`tool:images`).
  Bosun's own tool groups are tools too: id `builtin:<group>` (`browser`, `computer`, `workers`,
  `vault`, `messaging`, `run`, `devices`), `source: "builtin"`, `tokens` from their tool schemas; `assign` is worked
  out from the bots' `settings.builtin_off` (`all` while no bot has it off). `library.assign` and
  `library.toggle` set `builtin_off`; a new bot has them all; the main bot keeps `messaging` and
  `vault` (refused). They can't be deleted. `library.get` lists a built-in's tool names in `files`.
- `library.list {kind?}` → `LibraryItem[]`; `library.get {id}` → `LibraryDetail {item, text,
  files, ignored}` (a skill's or tool's SKILL.md and the files beside it).
- `library.skill.write {id?, name?, text, files?}` → `LibraryItem`: changes a skill, or makes one
  (name: lower-case letters, digits, `-`). `library.skill.import {source}` → `LibraryImport {added,
  skipped}`: `source` is a folder (one skill or a folder of them), a `.zip`, an `https://github.com/`
  link (repo, `tree/<ref>/<path>` or `blob/…/SKILL.md`), or `claude` for `~/.claude/skills`. A skill
  with the same text as one in the Library is skipped; a taken name gets `-2`. Links inside, paths
  out of the folder and oversized files are refused.
- `library.mcp.add {server, bot_ids?}`, `library.mcp.update {id, server}` → `LibraryItem`. A server
  set up the same way as one in the Library (name aside) is reused.
- `library.assign {id, mode, bot_ids?}`, `library.toggle {id, bot_id, on}` → `LibraryItem`.
  `toggle` off on an `all` item makes it `some` without that bot.
- `library.delete {id}`: a skill's folder (a project skill's file in the repo) or a server. Tools
  are removed in Settings, Tools (`localtool.remove`), not here.
- `bot.library {bot_id}` → `BotLibrary {items: [{item, on}], tokens, kept: [{name, reason}]}`:
  every item and whether the bot has it; `tokens` is the total for what it has; `kept` is the
  bot's own MCP servers that could not move into the library (`reason` empty: it would pass now).
  They still work, and `bot.update` takes them back unchanged without checking them again.
- `library.take_mcp {bot_id}` → `BotLibrary`: tries the bot's kept servers again (Move to
  Library); the ones that still fail stay kept. Remove one with `bot.update` settings without it.
- `bot.skills {bot_id}` → `[BotSkill {name, description}]`: the skills a bot has (its tools'
  included), by the name its agent knows them by. What `/` offers in the message box.
- `library.undo {message_id}`: undoes a "Added X to Y" line (`library_added` block) the main bot
  posted, and marks it `undone`.
- Turns: a Claude Code bot's skills are a plugin folder of its own (`--plugin-dir`, skills named
  `bosun:<name>`; each a copy whose front matter keeps only harmless keys, `library.get`'s
  `ignored` lists the ones left out), Pi gets `--skill <dir>` each; both load them natively, so the system prompt has
  no skill index for them. Other agents (Codex) get a short index of names and paths to read.
  A bot's MCP servers are the Library's servers it has.
- Change signal: `library`.

## Project git state (M12)
- `project.status {id}` → `ProjectStatus {branch, upstream, ahead, behind, changed, worktrees}`.
  `worktrees[]`: `{path, branch, head, main, worker_id, changed, files, insertions, deletions}`;
  the last three are what the worktree adds to the project's default branch. Read-only.

## Source control (M13)
Every call takes `{project_id, worker_id?}`: the project's folder, or that worker's worktree.
- `git.log {skip?, limit? (200), all? (true), search?}` → `GitLog {commits, more, total}`. A
  `GitCommit` is `{id, short, parents, subject, author, email, time, refs, lane, colour, ins,
  pass, outs}`; `ins`, `pass` and `outs` are `{lane, colour}` lines: from the top edge into the
  commit's dot, straight through the row, and from the dot to the bottom edge. `refs[]`:
  `{name, kind: head|branch|remote|tag, worker_id, worktree}`. With `search` (words of the
  message, or a hash) the list is flat.
- `git.refs` → `{head, branches[{name, remote, head, upstream, ahead, behind, current,
  worker_id}], tags[{name, head}]}`.
- `git.status` → `{branch, upstream, ahead, behind, files[{path, orig_path, staged, unstaged,
  conflicted}], stashes, op?}`. `staged`/`unstaged` are git's letters; `?` is a new file.
- `git.diff {kind: worktree|index|commit|range, path?, commit?, from?, to?, context?}` →
  `{files[{path, old_path, status, binary, insertions, deletions, hunks[{header, old_start,
  new_start, lines[{kind, text, old, new}]}]}], truncated}`.
- `git.commit.show {id}` → `{commit, body, files}` (files without hunks).
- `git.stashes` → `[{index, message, time}]`.
- Writes: `git.stage {paths}`, `git.unstage {paths}`, `git.discard {paths}`, `git.commit
  {message}` → the new commit's id, `git.branch.create {name}`, `git.branch.switch {name}`,
  `git.stash.push {message?}`, `git.stash.pop {index?}`, `git.push` → the branch pushed. A
  refusal carries git's own words.
- With a remote and with other branches: `git.fetch` (every remote, pruned), `git.pull {mode?:
  merge|rebase}`, `git.merge {name}`, `git.rebase {name}` (a local branch or `origin/x`). The last
  three give `{state: done|nothing|conflicts, commits, conflicts}`; edits not committed are kept
  through them (`--autostash`). A stop on conflicts is not an error: `git.status` then carries
  `op {kind: merge|rebase|cherry-pick|revert, with, step?, steps?, conflicts}`, and nothing else
  starts until it ends. `git.resolve {paths, side?: ours|theirs}` settles files (as they are now,
  or one side whole; git's names, so in a rebase `theirs` is the commit being moved),
  `git.op.continue` goes on (same result as above) and `git.op.abort` puts the branch back. A
  fetch or pull is given up after two minutes.
- `changed {topic: "git:<project_id>"}` is sent after every write and when files in the
  project's folder change.

## Files (cleanup)
The right panel's Files mode. Every call takes `{project_id | bot_id, worker_id?}`: a project's
folder (by its id or its bot's), or that worker's worktree. A path is relative to that folder,
with `/` between parts. Each path is checked by its words (no `..`, nothing absolute or under
`~`, nothing in `.git`) and by where it really leads, links followed: it must still be inside
the folder. A link is never written through.
- `file.tree {path?}` → `FileEntry[] {name, path, dir}`: one folder's entries, folders first. In a
  git repo the list is what git tracks plus new files it does not ignore, so `.gitignore` holds;
  elsewhere `.git`, `node_modules` and `target` are skipped.
- `file.read {path}` → `FileText {path, text, binary, too_large, size, mtime, hash}`. A file over
  2 MB is `too_large` and a file with a NUL byte or bytes that are not UTF-8 is `binary`; both
  come with empty `text`.
- `file.write {path, text, base_hash?}` → `FileText`. The file's folder must exist. With
  `base_hash`, a file that changed on disk since that version is refused and left as it is.
- `file.find {query, limit? (50)}` → paths whose letters match `query` in order, best first (a
  match in the file's own name and at word starts ranks higher).
- `changed {topic: "files:<project_id>"}` is sent after `file.write` and when a file in the
  project's folder (outside `.git`) changes, from the same watcher as `git:<project_id>`.

## Pairing and devices (M15)
- `host.pair_link {address?}` → `{link, loopback_only, expires_at}`. The link is
  `bosun://pair/<host:port>?code=<code>`; the code works once, until `expires_at`.
- Before anything else a new client sends `pair {code, name}` → `{host, token, device}` and is
  authenticated. Later connections send `auth {token}` with that token. A wrong, used or late
  code, an unknown or revoked token, and the host's own token from another machine all answer
  `-32001` with a message for the person, and the socket is closed.
- `device.list` → `[{id, name, created_at, last_seen, online}]`. `device.revoke {id}` closes that
  device's connections. `device.leave` revokes the caller's own device.
  `changed {topic: "devices"}` on every change.
- The terminal socket takes the same tokens (`{"token": …}` first, or a bearer header).

## Servers over SSH (owner-only)
Only this Mac's own app and CLI may call these (a paired device or a non-loopback socket gets
`-32010`). `changed {topic: "servers"}` on job progress (at most every 250 ms) and list changes.
- `server.targets` → `{machines: ServerMachine[]}`. Each SSH alias is resolved with `ssh -G`
  (user, hostname, port) and merged with the Tailscale peer it reaches (short name, MagicDNS name
  or Tailscale IP, case-insensitive); the row's `target` is then the alias. `ServerMachine {target,
  alias, hostname, port, user, os, tailscale, ts_name, ts_ips, online, last_seen}`; online first,
  SSH-only next, offline last.
- `server.alternatives {target}` → `{user, hostname, aliases: ServerMachine[], copy_id}` after a
  refused key: SSH aliases that reach the same host, the user it tried, and the `ssh-copy-id`
  command.
- `server.check {target, port?, method?, network?, keep_running_without_login?}` → `ServerCheck`:
  `os`, `arch`, `docker` (`ok|denied|missing`), `disk_free_mb`, `address`, `listen_ip`, `running`
  (`""|ours|other`), `installed_method`, `agents [{harness, name, path, version, signed_in}]`
  (found with the login shell's PATH), `linger` (`on|allowed|sudo|""`), `methods [{id, label,
  detail, available, reason, recommended, options [{id, label, detail, state, command}]}]`
  (`launchd|systemd|docker|nohup|pair`), `networks [{id, label, detail, address, available,
  reason, recommended}]` (`tailscale|lan|all`), the chosen `method` and `network`, `problems`,
  `steps`, `files`, `blockers`, `warnings`. SSH failures answer `-32010` with what to run.
- `server.install {target, port?, method?, network?, keep_running_without_login?}` → `ServerJob
  {id, state, steps, log, error, server, link_ready}`, validated against a fresh check;
  `server.job {id}` reads it again. `server.take_link {id}` → `{link}` once. Installing another
  method stops the one there first. Pairing with one already running uses the address it listens
  on (`listen=` in `~/.bosun-server/install`).
- `server.cancel {id}` stops a running install (it ends `failed`, error "Cancelled…").
- `server.hostkey {target}` → `{host, port, key_type, fingerprint}` (SHA256, from `ssh-keyscan`)
  when the check failed on an unknown host key. `server.trust_key {target, fingerprint}` adds the
  key to `~/.ssh/known_hosts` only if a new scan shows the same fingerprint (else `-32010`).
- `server.list` → `Server[] {id, target, method (`launchd|systemd|docker|nohup|pair`), address, port, host_id, name, image}`.
  `server.remove {id, delete_data?}`. `server.forget {id}` drops the record without contacting
  the machine.
- `ServerCheck` also reports a busy port (a blocker) and, for an install of ours, whether its
  launchd/systemd unit or container runs (`running` is `ours` only then). A link nobody took is
  dropped after 10 minutes.

## Cards from the host itself (M15)
- Claude Code's folder trust is not a card any more. The daemon marks a project's repository as
  trusted in the Claude Code account's config when the project is added (`project.add`), when
  the daemon starts, and before a Claude Code turn or worker runs there. A client has nothing
  to do. (A `trust` card left over from an older version is an `approval` block with an empty
  `tool` and still takes `allow` or `deny`.)
- In a reply, clients draw cards (`decision`, `approval`, `vault`, `budget`, `worker`, `pr`)
  after its other blocks, whatever order they have in `blocks`: an agent often makes the card
  before it writes the words that explain it. `cardsLast` in `packages/ui` is the rule.
- Codex approval requests arrive as ordinary `approval` blocks with tool `shell` or `edit`.

## Project control (M14)
- `command.list {project_id}` → `[{name, command, status: running|stopped|failed, term_id,
  started_at, exit_code, ports[]}]`, one per run command in the project's settings.
  `command.start {project_id, name}` and `command.stop {project_id, name}` → that command's
  state. `command.log {project_id, name, lines?}` → its latest output as text.
  `changed {topic: "commands:<project_id>"}` is sent when a command starts or ends.
- `shell.start {bot_id, cols?, rows?}` → `{id, bot_id, cwd, term_id, started_at}`: the owner's
  login shell in a PTY in the bot's folder (its project's, or its own work folder), at most 8 per
  host (more is refused). Attach at `/term/<term_id>` like a worker's terminal. `shell.list
  {bot_id}` → the open shells, oldest first. `shell.close {id}` ends one. `shell.read {id,
  lines?}` → the end of its screen as text. A shell whose program exits is forgotten. Signal:
  `changed {topic: "shells"}` when one opens or ends. Not offered to bots.
- `project.pulls {id, refresh?}` → `{pulls[{number, title, branch, author, url, draft,
  checks[{name, state: pass|fail|pending|skipped, url}], checks_state: passing|failing|pending|
  none, review: approved|changes_requested|review_required|"", mergeable: yes|conflicts|unknown,
  updated_at, worker_id}], fetched_at, error}`. Cached for five minutes unless `refresh`. `error`
  is "This project has no GitHub remote.", "Not signed in to GitHub: run gh auth login on this
  host.", "The gh program is not installed on this host." or gh's own first line.
- `project.worktrees.prune {id}` → how many stale worktrees were forgotten. `project.status`
  lists stale worktrees with `stale: true`.
- A worker carries `task`, the text it was started with.

## Usage, cost and budgets (M16)
- `usage.summary {from?, to?}` → `{from, to, total, days[], bots[], projects[], models[],
  providers[]}`; each bucket is `{key, name, calls, input_tokens, output_tokens, cache_tokens,
  cost_usd, included_usd, unknown_calls}`. `cost_usd` is money that is charged (reported,
  estimated, reported by the bot); `included_usd` is what a subscription covered. Times are ms;
  without `from` the range is this month. Every day of the range has a bucket.
- `usage.list {from?, to?, limit?}` → rows, newest first: `{id, at, bot_id, project_id, chat_id,
  message_id, worker_id, run_id, harness, provider, account, model, input_tokens, output_tokens,
  cache_read_tokens, cache_write_tokens, cost_usd|null, source: reported|estimated|included|
  reported_by_bot|unknown, request_id, what, quantity|null, unit}`.
- `usage.by {key: message|worker|run, chat_id?}` → `[{id, input_tokens, output_tokens,
  cache_tokens, cost_usd|null, source, context_tokens|null}]` (`source` is `mixed` when rows
  differ; `context_tokens`, for messages only, is the prompt size of the turn's last model call).
- `usage.bot {id}` → `{bot: BudgetState, project: BudgetState|null}`.
  `usage.limits` → `[{harness, account, limited, used_percent|null, resets_at|null, note, seen_at}]`.
- `budget.get {scope: bot|project, scope_id}` and `budget.set {scope, scope_id, daily_usd?,
  monthly_usd?}` → `{budget{scope, scope_id, daily_usd|null, monthly_usd|null}, today_usd,
  month_usd, today_included_usd, month_included_usd, state: ok|warn|over, period: daily|monthly|""}`.
  An empty or zero limit means none.
- `account.add` also takes `{kind: "api", provider: anthropic|openai|openrouter|compatible,
  base_url?, vault_key, model?}`; `vault_key` is the id of an API key in the vault.
  `account.balance {id}` → `{account_id, label, usage_usd, limit_usd|null, remaining_usd|null,
  is_free_tier, checked_at, error|null}` (OpenRouter accounts; cached 10 minutes).
- `prices.info` and `prices.refresh` → `{date, models, refreshed_at|null}`.
- `model.list` → the ids of every model in the price table (`provider/model`), for a model
  picker. A model that is not in the list can still be used: the list is a help, not a limit.
- `changed {topic: "usage"}` is sent when a row or a budget changes.
- A card of kind `budget` is a block `{type: "budget", card_id, scope, name, period: "today"|
  "this month", spent_usd, limit_usd, raise_to_usd, decision, expires_at}`. Answer it with
  `card.answer {card_id, answer: once|raise|stop}`.
- MCP tool `usage_record {provider, what, quantity?, unit?, cost_usd?}`: a bot reports something
  it paid for outside its own model calls.
- The API proxy: `ANY /proxy/<account id>/<path>` with the turn's token as `x-api-key` or a
  bearer token. Only a live turn's token is accepted (401 otherwise); the daemon forwards to the
  account's base URL with the real key and records usage from the answer.

## What the phone app added (M17)
- `card.pending` → `[{card_id, kind, chat_id, bot_id, message_id, created_at, expires_at, block}]`:
  every card that waits for the owner, oldest first, each with the block its chat shows (so a
  client can list "Needs you" without reading every chat). `changed {topic: "cards"}` when a card
  is posted, answered or changed.
- `file.upload {name, data}` → `{name, path}`. `data` is the file as base64, at most 8 MB decoded.
  The daemon keeps it under `$BOSUN_HOME/uploads/<id>/<name>` (the name is reduced to its last
  path part) and the answer goes straight into `chat.send {attachments: [{name, path}]}`.
  Refused (`-32010`): not base64, empty, too large.
- `git.diff {project_id, worker_id?, kind: "base"}`: everything since the branch left the
  project's default branch (`merge-base <default> HEAD`), committed or not, with untracked files
  added as new files. It is what "what did this worker change" means on a small screen.
- `chat.seed {chat_id, count, rich?}` is a test helper (fake agent only): `rich` puts a table in
  every tenth message and an answered decision in every twentieth.

## The main bot (M19)

`BotKind` has a fourth value, `main`. `bot.create` with `kind: "main"` makes the host's main bot;
a second one is refused. It is a bot like the others for every other method (`bot.update`,
`bot.delete`, `chat.send`). `group.create` and `group.update` refuse it as a member.

Its changes to Bosun come as cards of kind `manage` in its own chat, drawn with the `approval`
block (`tool` is empty, so there is no "always"). `card.answer` takes `allow` or `deny` (`always` and `never` are read as those; nothing is
remembered); on `allow` the daemon makes the change the card describes and tells the bot in a new
turn. A card is answered once: a second answer is refused. Clients
need nothing new to show or answer them.

Library tools of the main bot: `library_list` (read), `library_skill_add`, `library_mcp_add`,
`library_give` and `library_delete`. Adding a skill, or giving an item to a bot that is not
working, happens without a card and leaves an "Added X to Y · Undo" line (`library_added`) in its
chat; giving an MCP server, adding a server and deleting always ask with a card.

`model_list {harness?, search?}` (read) lists where an agent's models run and the models of each.
`bot_create` and `bot_update` take `source` (`signin`, `openrouter`, `ollama`, `splash`, `lmstudio`
or a key source's id). A model that more than one place serves needs it: without it the call fails
and asks the bot to ask the owner. Replies end "It runs <model> from <place>."

## The browser pane (M20)

Every bot has one browser pane: a page the app shows beside its chat. Only a project bot's
pane opens the project's files and is driven by the bot's `browser_*` tools; for other bots it
is the owner's own browsing. The host holds what
it should show; an app with a real browser draws it.

- `Pane {bot_id, open, url, src, title, rev}`. `url` is the address as the owner reads it
  (`localhost:5173`, `dist/index.html`); `src` is what a browser loads: a web address, or a path
  on the host (`/files/<key>/<path>`) for a project file; on another machine's host a client
  swaps `localhost` for the host's address. `rev` goes up each time the pane is pointed
  somewhere, so a client knows to load again.
- `pane.get {bot_id}` → `Pane`. `pane.open {bot_id, url}` → `Pane` (the owner opens an address or
  a project file; a file that is hidden, missing or outside the project is refused).
  `pane.close {bot_id}` → `Pane`. `pane.report {bot_id, url, title?}` tells the host where the
  owner went inside the page (no new `rev`). `changed {topic: "pane:<bot_id>"}` follows each
  change.
- Project files: `GET /files/<key>/<path>` on the host's port. `<key>` is a random 64-hex name
  made per project per daemon run; it is the only credential (a page cannot send a header), so
  it is never logged and the answer says `Referrer-Policy: no-referrer`. Only files inside the
  project's folder after resolving links, no dot-files or dot-folders (except
  `.bosun/worktrees/…`), 64 MB at most, `nosniff`, `no-store`. A folder gives its `index.html`.
- What a bot's tool needs from the page goes through the app: the host queues a
  `PaneRequest {id, bot_id, kind: load|where|eval|shot, arg}` and sends
  `changed {topic: "pane-requests"}`; an app calls `pane.take` (→ the requests, each given to one
  taker), does it in its browser and answers `pane.done {id, ok, value}`. With no app open the
  tool fails after a few seconds and says so. `load`'s `arg` is the `rev` to wait for; `where`
  answers the page's address. `eval` and `shot` carry `arg` as JSON `{at, script?}`: `at` is the
  address the host just checked, and the app must do the work only if the page is still on that
  site (same origin), testing it in the page in the same step as the script; if not it answers
  `ok: false` with `moved:<address>`. An app on another machine than the host names its own
  `localhost` as `owner-device.invalid` in every address it gives the host, and gives the host's
  own address as `localhost`.
- The bot's tools (MCP, project bots only): `browser_open {url}`, `browser_read`,
  `browser_click {target}`, `browser_type {selector, text}`, `browser_screenshot` (posted in the
  chat as an image and given to the agent), `browser_close`; `run_list`, `run_start {name?}`,
  `run_stop {name?}`, `run_log {name?, lines?}`, `run_add {name?, command}`. Pages on the host's
  own machine and project files open freely. Another site asks the owner once per site per
  daemon run (an `approval` card with no "always"), also before the bot reads or clicks a page
  the owner went to. `run_start` asks like any tool (the owner can allow it always); `run_add`
  always asks with a card, whatever the bot's approval mode, and says "change" with the old
  command when the name is taken.
- `command.suggest {project_id}` → `[{name, command}]`, at most two run commands the project
  most likely wants (package.json scripts `dev`, `start`, `serve`, `preview` with the package
  manager its lock file names; `cargo run`; `manage.py runserver`), without the ones it has.
  `changed {topic: "commands:<project_id>"}` is now also sent when a running command prints the
  port it listens on.

## Clear chat and memory (cleanup)
- Block `cleared {title, summary, path, count}`: posted by the host as a system message when a
  chat is cleared; `count` is how many messages were archived, `path` the summary file.
- `chat.clear {chat_id}` → the divider `Message`. Refused while a turn runs or a clear is on.
  `chat.archive {chat_id, before_seq?, limit?}` → archived messages, newest page first (50, at
  most 500). `chat.compact {chat_id}` → how many bots compacted (Claude Code sessions only).

## Unread replies
- The host keeps, per chat, the last `seq` the owner has seen. It is one mark for all of the
  owner's apps and phones on that host. `Bot.unread` and `Group.unread` count the finished bot
  messages after it (not the owner's own, not system dividers, not one still streaming, not archived).
- `chat.read {chat_id, seq?}` → `null`: seen up to `seq` (the newest finished message when left
  out); `seq` is clamped to the newest finished message, so a reply still streaming is never marked;
  the mark never moves back. Sending a message also reads the chat up to its newest finished message. `chat.unread {chat_id}` → `null`:
  the last bot reply is unread again ("Mark as unread"). Either one, when it changes something,
  sends `changed {topic: "bots"}` (a bot's chat) or `changed {topic: "groups"}` (a group's).
- Clients mark a chat read when it is on screen, the window or app is in front, and the list is
  scrolled to its newest message. Chats from before this existed start read.
- `memory.history {bot_id? | chat_id?}` → `[MemoryVersion {id, at, source, text}]` (a group by its
  `chat_id`); `memory.restore {bot_id? | chat_id?, id}`; `memory.tidy {bot_id}` →
  `TidyResult {merged, retired, note}`. `BotSettings.nightly_tidy` (default on).
- `memory.add {bot_id? | chat_id?, fact}` → the result in words ("Added."): the owner's
  `/remember`. One dated line with `· from: owner`, history source `owner`; no turn runs. A
  near-copy of a line already there, or an empty fact, is refused.
- `side.get` → `SideLayout {rev, sections[{id, name, kinds, icon}], folders[{id, name, section}],
  places[{key, section, folder?}], order}`: how the owner arranged the bot list on this host.
  `key` is `bot:<id>` (a project by its manager) or `group:<id>`; a row with no place sits loose
  in the section whose `kinds` holds its kind (`project`, `bot`, `automation`, `group`; each kind
  has exactly one). `order` is the Manual order of row keys and `folder:<id>`. `icon` is a plain name from the apps'
  set (`folder`, `briefcase`, `house`…; empty: one from its kinds). Before the first
  save `rev` is 0 and the sections are Projects, Bots, Automations, Groups. Rows of deleted bots
  and groups are left out. `side.set {…the whole layout, rev}` saves it when `rev` is the stored
  one (else error `-32009`, read again and redo), checks names (needed, 60 characters, no two
  sections alike, no two folders alike in a section) and ids, drops places and order entries that
  point at nothing, gives every kind a home, and sends `changed {topic: "side"}`.
- `settings.get` → `AppSettings {confirm_clear_chat}`; `settings.set {…}` sends
  `changed {topic: "settings"}`.
- MCP tools: `memory_add {fact}`, `memory_replace {old, fact}`, `memory_forget {words}`,
  `chat_search {query, limit?}` (archives of the bot's chats, from when it joined), and
  `group_memory_add/replace/forget` in groups. `memory_write` keeps
  lines it would drop.

## Agents instead of accounts (cleanup)
- A bot's pick is `harness` + `model` + `source` + `settings.effort`. `Bot.source` is null (the
  agent's sign-in), a local server kind (`ollama`, `splash`, `lmstudio`) or the id of an API-key
  source (an `api` account row). `Bot.account` is now only an optional pin to one of the agent's
  sign-ins ("Use a specific sign-in"). `bot.create` and `bot.update` take `source`; an API-key
  account passed as `account` is stored as the source. `BotSettings.fallback_accounts` is gone.
- `Bot.limited` and `Bot.limit_resets_at` (ms): the bot is waiting out a usage limit.
- `agent.list` → `AgentStatus[]` {harness, name, state (`missing`|`old`|`signin`|`ready`),
  version, latest, update, min_version, can_install, can_sign_in, signins: `AgentSignIn[]`
  {id ("" = System default, the CLI's own sign-in), name, email, plan, in_use, pinned (bot
  names), limit}, job: `AgentJob|null` {action, state, log (last lines), error, started_at}, hint}.
  Signal: `agents` (also `accounts`).
- `agent.signin.add {harness}` → `SignIn` (the agent's own login in a new folder);
  `agent.signin.again {harness, id}` → `SignIn` (logs the same folder in again; nothing is
  signed out or deleted if it fails); `agent.signin.use {harness, id}` marks one in use for every
  bot on that agent that is not pinned (`id` "" = System default; a turn waiting on a limit for
  that agent goes on with it); `agent.signin.remove {id}` (bots pinned to it are unpinned).
- `agent.install {harness}` / `agent.update {harness}` → `AgentJob`. No `sudo`: Claude Code uses
  its own installer and `claude update`; Codex and Pi use `npm install -g <pkg>@latest` (Codex by
  `brew upgrade` when Homebrew installed it). Progress comes as `changed {topic: "agents"}`.
- `model.choices {harness}` → `ModelGroup[]` {source, kind (`signin`|`local`|`openrouter`|`key`),
  label, models: `ServedModel[]`}: the agent's sign-in first, then running servers on this Mac,
  then OpenRouter and API keys the agent can speak to. `null` when the agent is not installed.
- `source.list` → `ModelSource[]` {id, kind, name, provider, detail, ready, bots};
  `source.add_key {provider: anthropic|openai|compatible, vault_key, base_url?, name?}` →
  `Account` (machine-wide, `harness` ""); `source.remove {id}` (its bots go back to the
  sign-in); `source.openrouter.signin {paste?}` → `SignIn`.
- Blocks `limit {card_id, harness, signin, resets_at|null, answer}` and
  `sign_in {card_id, harness, signin_id, name, answer}`: a turn whose sign-in hit its usage limit
  waits (no automatic switch) and goes on by itself a few seconds after `resets_at` (or after
  15 minutes when unknown); `card.answer` `now`, `stop` (or `switched`, sent by
  `agent.signin.use`). A signed-out sign-in posts `sign_in`; `card.answer` `signin` runs the
  agent's login again and the turn goes on once it worked, `stop` ends it. Answers shown after:
  `resumed`, `signed_in`, `failed`, `expired`, `gone`.

## Writing a client
What a new client needs, in the order it needs it. The native iOS spike (`apps/ios-native`) was
written from this section and the ones above; what it found missing is now here.

**Connect.** Open `ws://<host>:<port>/rpc`. Text frames, one JSON object each. The first request
is `pair {code, name}` (first time; the code comes from a link `bosun://pair/<host:port>?code=…`)
or `auth {token}`. `pair` answers `{host, token, device}`: keep `token` somewhere safe (the
Keychain) and use it from then on. `auth` answers `{host}`. `host` is `{id, name, tag, version,
protocol}`. On `-32001` stop: do not retry, ask the owner to pair again. On a dropped socket,
reconnect with a growing wait and read everything again.

**Calls.** Requests carry a number `id`; the answer has the same `id` and either `result` or
`error {code, message}`. A message without `id` is a push: `changed {topic}` or
`chat.event {chat_id, event}`. Methods that take nothing accept `{}` or no `params`. Several
answer `null` or `{}`; do not decode those. Unknown fields must be ignored: new ones are added.

**Conventions.** Field names are snake_case. Times are Unix milliseconds. Ids are strings with a
prefix (`bot_`, `chat_`, `msg_`, `card_`). Tagged unions (`Block`, `ChatEvent`) carry their kind
in `type`, in snake_case. Colours are `#rrggbb`.

**Home.** Read once after connecting and again on the matching signal:

| Call | Signal | Fields a list needs |
|---|---|---|
| `bot.list` | `bots` | `id`, `name`, `colour`, `kind` (`project`, `personal`, `automation`), `project_id`, `chat_id`, `status` (`idle`, `thinking`, `working`, `coding`, `waiting`, `error`), `last_message`, `last_message_at`, `unread` |
| `project.list` | `projects` | `id`, `name`, `path`, `colour`. The project's manager is the bot whose `project_id` is its id |
| `group.list` | `groups` | `id` (also the chat id), `name`, `bot_ids`, `last_message`, `last_message_at`, `unread` |
| `item.list {}` | `items` | `id`, `bot_id`, `title`, `status` (`needs_you`, `in_progress`, `waiting`, `done`), `updated_at` |
| `card.pending` | `cards` | see above |
| `worker.list {}` | `workers` | `id`, `project_id`, `name`, `branch`, `status` (`working`, `waiting`, `done`, `failed`, `stopped`) |

"Needs you" is `card.pending` plus the items with status `needs_you`.

**A chat.** A bot's chat is `bot.chat_id`; a group's chat is the group's `id`.
1. `chat.subscribe {chat_id}` (answers `null`), then `chat.messages {chat_id, limit}`.
2. `chat.messages` answers the newest `limit` messages (default 100, at most 1000), oldest first.
   For older ones pass `before_seq` with the lowest `seq` you hold; fewer than `limit` back means
   there are no more.
3. A message is `{id, chat_id, seq, role, bot_id, blocks, status, created_at}`. `role` is `user`,
   `bot` or `system`; `status` is `streaming`, `done` or `error`. Order by `seq`.
4. `chat.send {chat_id, text, attachments?, mentions?}` answers the owner's own message.
   `mentions` is `[{kind: "bot"|"project", id, label}]`: the bots and projects tagged as `@label`
   in the text. Each is checked (unknown ones are refused) and kept as a `mention` block
   `{kind, id, name, label}` after the text block; draw `@label` in the text as a chip.
   `skill` (optional) is a skill the owner picked with `/`: it must be one every bot that answers
   has (`bot.skills`), or the message is refused. It is kept as a `skill_use {name}` block before
   the text (text may then be empty); draw it as a `/name` chip at the start of the bubble. The
   turn's prompt is `/bosun:<name> <text>` on Claude Code (its plugin skill, run natively) and
   "Use your skill `<name>` (<path to SKILL.md>) for this:" then the text on other agents. Bosun's
   own commands (`/clear`, `/remember`…) are run by the app with their own methods; any other
   `/word` is plain text. The bot's reply
   starts with the event `turn_started {message}` (an empty message with status `streaming`).
5. Apply events to the message they name:
   - `text {message_id, text}`: if the message's last block is a `text` block, append to it;
     otherwise add a new `text` block (drop newlines at its start). Text comes in many small
     pieces: collect them and draw once per frame.
   - `block {message_id, index, block}`: put the block at `index` (replace, or append when
     `index` is the length). Apply any collected text first.
   - `tool_step {message_id, step}`: the first block becomes (or is) a `tools` block; add the step.
   - `done {message, usage}`: replace the whole message with this one. `error {message_id, error}`.
6. On `changed {topic: "chat:<id>"}` read `chat.messages` again and merge by `id`, but keep your
   copy of a message while both copies are `streaming` (yours is ahead).

**Blocks a first client should draw.**
- `text {text}`: Markdown (CommonMark with tables and fenced code).
- `table {title?, columns, rows}`: `rows` is a list of lists of strings, one per column.
- `decision {card_id, question, options, answer?}`: buttons until `answer` is set. Answer with
  `card.answer {card_id, answer: <the option's text>}`; the chat goes on either way.
- `approval {card_id, tool, intent, …, decision?}`: answer `allow`, `always`, `deny` or `never`.
- `tools {steps, duration_ms}`: fold to one line ("3 tools").
- Any kind a client does not know: show a small placeholder, never fail the message.

