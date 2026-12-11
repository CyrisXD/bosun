# Bosun status

Updated 2026-12-11.

| Milestone | Status | Notes |
|---|---|---|
| M0 Repo and toolchain | done | `pnpm check` passes; `bosund --version` runs; dev opens a window |
| M1 Daemon core | done | SQLite + migrations, JSON-RPC over WebSocket, token auth, change signals, `bosun` CLI |
| M2 Agents and MCP | done | Claude Code + Codex harnesses, accounts with fallback, fake harness, Bosun MCP, approval cards. Gap: Codex approvals are not mapped to cards (needs `codex app-server`) |
| M3 Desktop app | not started | |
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
pnpm e2e        # Playwright for Electron
```

## Verified
- M2: `crates/bosund/tests/m2_agents.rs` (streaming, rich block, card question + resume, approval
  card that blocks nothing else, memory/items over MCP, usage-limit fallback). Real smoke tests
  passed for both CLIs: `cargo test -p bosund --test smoke_real -- --ignored` ("pong" round trip).
- M1: `crates/bosund/tests/m1_core.rs` (signals reach a second client, restart keeps data, wrong token
  refused); `bosund` + `bosun status/bots/send/rpc` run by hand on a temp `BOSUN_HOME`.
- M0: `pnpm check` green; `target/debug/bosund --version` prints `bosund 0.1.0`; `pnpm --filter desktop dev`
  started an Electron process; Playwright screenshot `docs/screenshots/m0-window.png`.
