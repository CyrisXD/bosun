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
