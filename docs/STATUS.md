# Bosun status

Updated 2026-12-11.

| Milestone | Status | Notes |
|---|---|---|
| M0 Repo and toolchain | done | `pnpm check` passes; `bosund --version` runs; dev opens a window |
| M1 Daemon core | done | SQLite + migrations, JSON-RPC over WebSocket, token auth, change signals, `bosun` CLI |
| M2 Agents and MCP | done | Claude Code + Codex harnesses, accounts with fallback, fake harness, Bosun MCP, approval cards. Gap: Codex approvals are not mapped to cards (needs `codex app-server`) |
| M3 Desktop app | done | Electron + Vue app: bot list, chat with streaming and rich blocks, cards, items panel, bot settings, create dialog, palette, find, light/dark. Cold start 0.4 to 1.0 s; typing in a 500-message chat: worst frame 10 ms. Gaps: start-at-login installer written but never run; terminal drawer is empty until M4 |
| M4 Project bots and workers | not started | |
| M5 Automations | not started | |
| M6 Bot groups | not started | |
| M7 Vault, approvals, cookies | not started | |
| M8 Micro VM computers | not started | |
| M9 Many hosts | not started | |

## Run it
```
pnpm install
pnpm dev        # desktop app
pnpm check      # all gates
pnpm e2e        # Playwright for Electron (temp home, fake agent)
BOSUN_SHOTS=1 pnpm e2e   # same, and rewrite docs/screenshots
```
`pnpm dev` starts `target/debug/bosund` if no daemon is running (build it first: `cargo build`).
The daemon keeps its data in `~/.bosun` (`BOSUN_HOME` to change).

## Verified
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
