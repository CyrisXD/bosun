# Bosun

> **Currently under development.** Things change and break often. It is not ready to use yet.

[![Watch the Bosun teaser](docs/media/teaser.jpg)](https://cdn.sudolabs.nz/bosun/bosun-teaser.mp4)

Bosun is a bots-first app for running coding agents. You make bots, give them jobs and talk to them
in chat. They plan the work, start workers in their own git worktrees, and ask you when they need
you.

Coming to macOS first, then Windows, Linux, iOS and Android. Sign up for news at
[bosun.sudolabs.nz](https://bosun.sudolabs.nz).

## How it is built

- `crates/bosund`: a Rust daemon that owns all state and work.
- `crates/bosun-cli`: the `bosun` command line. It talks to the daemon like the app does.
- `apps/desktop`: the Electron + Vue desktop app.
- `apps/mobile`: the phone app (Capacitor).
- `packages/client`, `packages/ui`: the shared client and UI pieces.

The plan is in [docs/PLAN.md](docs/PLAN.md) and progress in [docs/STATUS.md](docs/STATUS.md).

## Running it from source

You need Node with pnpm, and Rust (stable).

```bash
pnpm install
pnpm dev
```

`pnpm check` runs the formatter, lints and tests.

## License

No license yet: all rights reserved.

A [Sudolabs](https://sudolabs.nz) project.
