# Bosun

> **Beta.** Bosun works and is used daily, but it is young: expect rough edges, and please
> [report what breaks](https://github.com/CyrisXD/bosun/issues/new/choose).

[![Watch the Bosun teaser](docs/media/teaser.jpg)](https://cdn.sudolabs.nz/bosun/bosun-teaser.mp4)

Bosun is an app for running AI coding agents on your own computers. You make agents, give them
jobs and talk to them in chat. A project gets a project manager that plans the work and hands it
to workers, each in its own git worktree, and they ask you when they need you.

- **Your machines.** A small daemon does the work and keeps running while the window is closed.
  Add a server and its agents show in the same app. A phone app pairs with it.
- **Your agents.** Claude Code with your own sign-in, any model on OpenRouter, or a local model
  (Ollama, LM Studio and others). Codex and Antigravity work in preview.
- **Walls when you want them.** An agent runs on the computer as you do, in a sandbox that sees
  only its folder, or in its own small VM.
- **The rest.** Routines on a schedule, a vault for keys and sign-ins, source control with a
  diff view, a browser and a terminal beside the chat, usage and budgets.

![Bosun with a project open](docs/screenshots/dark-1-project.png)

## Install

Get the files from the [latest release](https://github.com/CyrisXD/bosun/releases).

### macOS (Apple silicon)

1. Download `Bosun-<version>-mac-arm64.dmg`, open it and drag Bosun to Applications.
2. Open Bosun. The beta is not signed with an Apple Developer ID yet, so macOS stops it the
   first time: press **Done**, open **System Settings › Privacy & Security**, scroll to
   "Bosun was blocked" and press **Open Anyway**.

   Or, in a terminal:

   ```bash
   xattr -dr com.apple.quarantine /Applications/Bosun.app
   ```

Until the build is signed, Bosun tells you when a new version is out and you download it the
same way.

### Linux (x64 and arm64)

- **AppImage** (updates itself): download `Bosun-<version>-linux-x86_64.AppImage` (or
  `-linux-arm64.AppImage`), make it executable and run it.

  ```bash
  chmod +x Bosun-*.AppImage && ./Bosun-*.AppImage
  ```

- **Debian and Ubuntu**: download `Bosun-<version>-linux-amd64.deb` (or `-linux-arm64.deb`).

  ```bash
  sudo apt install ./Bosun-*.deb
  ```

Sandboxed agents use `bubblewrap` (`sudo apt install bubblewrap`). Agents in a VM need KVM
(`/dev/kvm`).

### A server without a screen

In the app: **Settings › Hosts › Add a server**. Bosun installs its daemon there over SSH and
connects to it. Nothing else is needed on the server.

### Then

The first run asks what should run your agents (Claude Code, OpenRouter or a local model) and
makes the first one with you.

Windows, and the phone apps in the stores, come after this beta.

## Privacy

Your agents, chats, files and keys stay on your own computers. Bosun has no account and no
server of ours in between.

- **Install count.** Once a day the app tells bosun.sudolabs.nz that one install is in use: a
  random id, the app version, the OS and the chip. Nothing else, and no address is kept.
  **Settings › General › Count this install** turns it off.
- **Update check.** The app asks GitHub whether a newer release is out.
- **Problem reports.** Never sent by themselves. "Report this" drafts a GitHub issue that you
  read and edit before you post it.

The whole note is in [docs/PRIVACY.md](docs/PRIVACY.md).

## Build from source

You need Node with pnpm, and Rust (stable).

```bash
pnpm install
```

```bash
pnpm dev
```

`pnpm check` runs the formatter, lints and tests. `pnpm e2e` runs the app's end-to-end tests.

- `crates/bosund`: the Rust daemon that owns all state and work.
- `crates/bosun-cli`: the `bosun` command line. It talks to the daemon like the app does.
- `apps/desktop`: the Electron + Vue desktop app.
- `apps/mobile`: the phone app (Capacitor).
- `packages/client`, `packages/ui`: the shared client and UI pieces.

Progress is in [docs/STATUS.md](docs/STATUS.md) and the choices behind it in
[docs/DECISIONS.md](docs/DECISIONS.md).

## Contributing

Bug reports and ideas are welcome as [issues](https://github.com/CyrisXD/bosun/issues/new/choose).
For a change, open an issue first so we can agree on the shape. `AGENTS.md` has the rules the
code follows; `pnpm check` must pass.

Found a security problem? Please do not open a public issue: use
[a private report](https://github.com/CyrisXD/bosun/security/advisories/new).

## License

Bosun is free software under the [GNU Affero General Public License v3.0](LICENSE)
(AGPL-3.0-only). If you share a changed version, or run one as a service for others, you must
share its source under the same license.

A [Sudolabs](https://sudolabs.nz) project.
