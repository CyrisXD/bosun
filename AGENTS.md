# Bosun: notes for agents

Bosun is a bots-first app: a Rust daemon (`bosund`) owns all state and work; an Electron + Vue app
talks to it. The plan is `docs/PLAN.md`. Status is `docs/STATUS.md`. Choices are in `docs/DECISIONS.md`.

## Layout
- `crates/bosun-proto`: wire types shared by daemon, CLI and (generated) TypeScript.
- `crates/bosund`: the daemon (library + thin `main.rs`).
- `crates/bosun-cli`: the `bosun` CLI. It calls the same RPC as the app.
- `packages/client`: typed RPC client. `packages/ui`: tokens, BotFace, chat blocks.
- `apps/desktop`: Electron shell + Vue app. The main process stays thin.

## Commands
- Set up: `pnpm install` (Rust: `rustup`, stable).
- Check everything: `pnpm check` (fmt, clippy `-D warnings`, tests, typecheck, unit tests). Rust tests run with
  `cargo nextest` when installed (`cargo install cargo-nextest --locked`), else `cargo test`.
- Run the app: `pnpm dev`. End-to-end tests: `pnpm e2e` (builds the app, runs Playwright for Electron,
  6 workers; `E2E_WORKERS=1` for one at a time).
- While building, run only the tests for what you changed: `cargo nextest run -p bosund -E 'binary(servers)'`
  (or `cargo test -p bosund --test servers`), `npx playwright test e2e/<spec>.spec.ts`. Run `pnpm check` and
  the full e2e once, at the end. Take screenshots only of screens you changed, once, at the end.
- Daemon alone: `cargo run -p bosund`. CLI: `cargo run -p bosun-cli -- <args>`.

## Rules
- The daemon owns orchestration, validation and storage. Clients express intent and render state.
- After a change the daemon sends a content-free `changed {topic}` signal; clients re-read. No polling.
- Tests never use real agent quota: use the fake harness. Real CLIs only in the named smoke tests.
- Tests never touch `~/.bosun`: set `BOSUN_HOME` to a temp dir.
- Never print, log or commit secrets. Tests use fake credentials.
- UI: Vue 3 + TypeScript + Tailwind with shadcn token names. No React. Start by asking what can be removed.
- Keep `docs/STATUS.md` current before every commit. Record non-obvious choices in `docs/DECISIONS.md`.
- Work happens in local commits. After a merge into `main`, push `main` to `origin` (the private
  repo github.com/CyrisXD/bosun) as a backup. Never force-push, and push no other branch unless
  the owner asks.
