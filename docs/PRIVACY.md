# Privacy

Bosun runs on your own computers. Your agents, chats, files, keys and sign-ins are kept by the
daemon in its own folder (`~/.bosun`) and go nowhere else. There is no Bosun account, and no
server of ours between the app and your machines.

This is everything that leaves a computer because of Bosun itself.

## What the app sends

### The install count (on by default, one switch turns it off)

Once a day the desktop app sends one small request to `https://bosun.sudolabs.nz/api/count`, so
we know roughly how many installs are in use and on what. It carries exactly four things:

| Field     | Example                            | What it is                                        |
| --------- | ---------------------------------- | ------------------------------------------------- |
| `id`      | `3f9a0c…` (32 hex characters)      | A random number made on your computer. It is not made from your name, account, hardware or network. |
| `version` | `0.1.0-beta.1`                     | The app's version.                                |
| `os`      | `darwin`, `linux`                  | The operating system.                             |
| `arch`    | `arm64`, `x64`                     | The chip.                                         |

The server keeps one row per id and day with those four values. It does not store your IP
address; the address is only used, in memory, to turn a flood of requests away. The server's
code is in this repository (`apps/landing/server.mjs`), and it refuses a request that carries
anything more.

**To turn it off:** Settings › General › Count this install. Off sends nothing and throws the id
away. The same row in Settings shows the exact values your app sends. The first count goes out
ten minutes after the app starts, so there is time to turn it off on a first run.

A development build and the daemon on a server send nothing.

### The update check

A packaged app asks GitHub (`github.com/CyrisXD/bosun` releases) whether a newer version is
out, a little after it starts and a few times a day. GitHub sees the request as it sees any
download. An AppImage, and a macOS build signed with a Developer ID, also fetch the new version
from there.

When Bosun installs its daemon on a server, or the VM runtime on a computer, it downloads them
from GitHub releases and checks them against checksums built into the app.

### Problem reports (only when you send one)

Nothing is reported by itself. "Report this" (after a crash, on an error screen, or in Settings
› General) drafts a text: the app version, the system, what happened and the last lines of the
daemon's log, with home folders, addresses, emails, keys and tokens taken out. You see and can
edit all of it. Only when you press "Open on GitHub" does it open, in your browser, as a new
issue that you then post yourself. Issues are public.

Crash dumps made by the app stay on your computer.

## What your agents send

An agent talks to the model you picked for it, with your own account or key: Anthropic for
Claude Code, OpenRouter, OpenAI for Codex, Google for Antigravity, or a model on your own
machine. What you write to an agent, and the files and command output it reads, go to that
provider under its terms. A local model sends nothing off the machine.

Tools you give an agent (web search, connectors, messaging bridges) talk to the services they
are for. Price lists for the usage view are fetched from public pages.

## Between your own machines

The app talks to each daemon over a WebSocket with a token. Servers are reached over SSH or the
address you give. The phone app pairs with your daemon directly. None of this goes through us.

## The website

`bosun.sudolabs.nz` keeps the email address you give it for the launch email, and nothing else
about visitors. It sets no cookies and loads no trackers. Cloudflare, which carries the site,
sees requests as any host does.

## Questions

Open an issue, or write to the address on [sudolabs.nz](https://sudolabs.nz).
