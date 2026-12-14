# Sandboxing agents: research (2026-12-14)

Why: some users will not run Bosun unless agents are isolated. Others (the owner included) want
agents on their own machine, with their own harness and projects. So isolation is a choice per
bot or project, not a replacement for running locally.

Sources: the source code of each project below (shallow clones, read only, 2026-12-14), and
vendor docs where there is no source. Paths are relative to each repo.

## Where Bosun is today

- **Computers** (automation bots): Docker containers. The image runs as user `bot` (uid 1000),
  with `--cap-drop ALL`, `no-new-privileges`, memory, CPU and process limits, and no published
  port (`crates/bosund/src/sandbox.rs`). Not root. The kernel is shared on Linux. On a Mac,
  Docker Desktop and OrbStack add a VM under it.
- **Agent CLIs** (personal bots, project managers, workers in worktrees) run on the host as the
  user, with full access to their files, keys and network. Claude Code runs with
  `--permission-mode auto`. This is the gap.

## The claim about other apps ("containers run as root, so pointless")

| App | What the code does now |
|---|---|
| OpenMausBot (milind-soni/OpenMausBot) | Desktop container: root PID 1 drops to user `cua`; `--cap-drop ALL` plus 6 back, `--pids-limit`, private IPC/cgroupns, VNC on 127.0.0.1, `no-new-privileges` only on Linux Docker (`server/container-computer.ts`). Re-inspects old containers and refuses drift (`dockerSecurityIsHardened`). Agent CLIs go in bubblewrap with an egress gate and a credential broker (`server/bot-box/`), but **only on their cloud or server image**. On a laptop, agents run unboxed. |
| Paperclip (paperclipai/paperclip) | Locally: no sandbox. Claude Code is run with `--dangerously-skip-permissions` by default (`packages/adapters/claude-local/src/index.ts`). Its Kubernetes provider is well hardened (non-root, read-only root, drop ALL, optional gVisor/Kata, NetworkPolicy). |
| Daytona | Every non-GPU sandbox is `Privileged: true`, made safe by running on **Sysbox** (`apps/runner/pkg/docker/container_configs.go`). That is the developer's own approach. |
| OpenHands | Container user has `NOPASSWD:ALL` sudo; no cap-drop; Chromium `--no-sandbox`. |
| Dagger container-use | Commands run as the image's user (often root) with privileged nesting into the Dagger engine. |

So: the claim is out of date for OpenMausBot and half true for Paperclip. The common real gap is
the one Bosun has too: the agent CLI itself runs unboxed on a laptop.

## Three ways to isolate

### 1. OS sandbox around the agent process (no VM, code stays local)

- **macOS**: Seatbelt (`sandbox-exec`) with a generated `(deny default)` profile. Used by Codex
  (`codex-rs/sandboxing/src/seatbelt_base_policy.sbpl`) and Anthropic's `srt`
  (`src/sandbox/macos-sandbox-utils.ts`).
- **Linux**: bubblewrap (new user, pid, ipc and net namespaces) + seccomp + `no_new_privs`, with
  Landlock as an extra layer (Codex `codex-rs/linux-sandbox/src/bwrap.rs`, `seccomp.rs`).
- **Windows**: dedicated sandbox users, restricted tokens, ACLs, WFP firewall (Codex
  `windows-sandbox-rs`, `srt-win`).
- **Network**: the sandbox has no network; traffic goes to a host proxy with a domain allow list.
- **Secrets**: srt's credential masking gives the sandbox a placeholder; the proxy swaps in the
  real value only for allowed hosts (TLS interception with its own CA).
- Limits: shared kernel; hostname filtering can be fronted; not for GUI apps.
- Claude Code's own sandbox (built on srt) covers Bash only. Read, Edit, Write, WebFetch, hooks,
  MCP servers and its own git calls run outside it, and env vars are visible. Its docs say it is
  not a security boundary. Worth turning on as a layer, not alone.
- Licences: Codex (Apache-2.0, Rust: crates can be reused), srt (Apache-2.0, TypeScript CLI).

### 2. Hardened containers (Linux)

- **Default Docker as root**: same uid 0 as the host and the same kernel, held back by 14
  capabilities, seccomp and AppArmor. A Docker socket mount or `--privileged` is host root.
- **Sysbox** (Apache-2.0, maintained, 0.7.2 on 2026-11-22): each container gets its own user
  namespace and a 65536-uid range, ID-mapped mounts, and a FUSE server (sysbox-fs) faking parts
  of `/proc` and `/sys`. Root inside is nobody outside. Docker-in-Docker and Chromium's own
  sandbox work without `--privileged`. Use: `docker run --runtime=sysbox-runc`. Its daemons run
  as root; kernel shared; Linux 5.12+.
- **gVisor** (`runsc`, Apache-2.0): a user-space kernel answers the syscalls; much smaller host
  kernel surface; partial syscall coverage and slower I/O. Chromium works in practice (Cloud Run
  gen 1), untested here.

### 3. microVMs (own kernel per sandbox)

| | Hosts | From Rust | Root / daemon | Files | Network | Boot | Licence |
|---|---|---|---|---|---|---|---|
| **microsandbox** (libkrun) | macOS (HVF), Linux (KVM), Windows (WHP, preview) | Rust SDK crate | Neither: one child process per VM, as the user | virtio-fs | User-space stack (smoltcp), allow list, LAN and metadata denied by default | <100 ms | Apache-2.0 (kernel GPL, linked dynamically) |
| smolvm / BoxLite (libkrun or own VMM) | mac, Linux, Windows | CLI / library | User | virtio-fs | Proxy, allow list | <200 ms | Apache-2.0 |
| Firecracker | Linux | Separate process, REST | Jailer starts as root, drops uid | Block only | TAP, build it yourself | ≤125 ms | Apache-2.0 |
| Cloud Hypervisor | Linux | Separate process, REST | User + seccomp + Landlock | virtiofsd | TAP | ~100–200 ms | Apache/BSD |
| Kata Containers | Linux | containerd shim | Root | virtio-fs | CNI | ~0.5–1 s | Apache-2.0 |
| Apple Containerization | macOS 26 | Swift only | User | virtio-fs | Own IP per VM | <1 s | Apache-2.0 |
| Docker Sandboxes (`sbx`) | mac, Linux, Windows 11 | CLI | User | virtio-fs or clone mode | Default-deny proxy | 1–3 s | Proprietary, **needs a Docker account login** |
| Hyperlight | all | Yes | User | — | — | µs | No Linux userland: not usable |

How microsandbox works (from `crates/`):
- libkrun maps a Linux kernel bundled inside a shared library (libkrunfw) straight into guest
  memory. Its config enables user namespaces and seccomp, so Chromium's own sandbox works inside.
- PID 1 is its own `agentd`, driven only from the host over virtio-console.
- An OCI image becomes a read-only EROFS disk plus a writable per-sandbox layer.
- Every guest packet ends in a host-side user-space TCP/IP stack: no host NAT; rules by CIDR,
  domain, port; DNS answers pinned against rebinding; ports published to 127.0.0.1.
- Secrets: the guest sees `$MSB_<VAR>`; the proxy swaps the real value in only for the allowed
  host, after checking DNS, certificate and Host header.
- Weak spot: on macOS, virtio-fs path confinement uses only `O_NOFOLLOW` (Linux uses
  `openat2(RESOLVE_BENEATH)`). Share folders read-only where possible. Pre-1.0, frequent breaks.

## Ideas worth copying

1. **Credential broker with placeholders** (sbx, microsandbox, srt, OpenMausBot `broker.ts`): real
   keys never enter the sandbox; the daemon adds them on the way out, only to the right host.
2. **Egress gate in the daemon**: a proxy that resolves names itself and refuses loopback, LAN and
   cloud metadata addresses; the sandbox has no other route out.
3. **Hardening that is checked, not just set**: re-inspect existing containers and refuse any that
   drifted (OpenMausBot).
4. **Clone mode for code**: mount the repo read-only, the agent works on a private clone, changes
   come back with `git fetch` (sbx). Hooks and `.git/config` on the host can't be touched.
5. **VM snapshots** for fast start and fork (E2B, microsandbox, Arrakis).
6. **Mac screen without a guest VNC server**: Virtualization.framework's private `_VZVNCServer`
   with a random password (Cua Lume `VNCService.swift`). Never a fixed password (Arrakis hard-codes
   one).

## Proposed shape for Bosun

One setting per bot or project, "Isolation":

| Level | What runs where | For |
|---|---|---|
| **Host** (default, today) | Agent CLI on the host, local harness and projects | People who trust their agents and want speed |
| **Sandboxed** | Same local CLI and folders, wrapped in an OS sandbox: writes only to the worktree and a temp folder, no `.git/hooks` or `.git/config` of the main repo, network only through Bosun's proxy with an allow list, real keys swapped in by the proxy, clean env. Claude Code's own sandbox on as an extra layer. | Most people who want safety but still local |
| **Isolated VM** | Agent in a microVM (microsandbox), project shared in or cloned read-only, keys swapped in by the proxy | People who want a real boundary |

Computers: move from Docker to microsandbox on all three OSes (no Docker needed, no login), keep
Docker as the fallback, and offer `--runtime=sysbox-runc` on Linux Docker hosts where Sysbox is
installed.

Order: (1) the proxy (egress gate + credential broker), since all three levels use it; (2)
"Sandboxed" with Codex's Seatbelt/bwrap code; (3) a microsandbox spike for computers; (4)
"Isolated VM" for agents.

## Later: running a bot elsewhere, and moving it

Come back to these once all three isolation levels work.

- **Where × how**: every bot type can run on this Mac or on any added server, at any level that
  machine supports. Each daemon reports what it can do and the app only offers that.
- **Blockers by machine**:
  - Linux server, native install: Sandboxed needs `bubblewrap` (Bosun can install it; Ubuntu
    24.04+ also needs an AppArmor profile for it). Isolated VM needs `/dev/kvm`: bare metal and
    some cloud VMs have it, many cheap VPSes don't (no nested virtualization).
  - Linux server, Docker install: Sandboxed is often blocked inside a container (user
    namespaces); Isolated VM needs `/dev/kvm` passed into the container.
  - Intel Macs: no Isolated VM (libkrun needs Apple silicon).
  - Windows: no daemon yet; libkrun's Windows backend is a preview.
- **Mac-only work can't use the VM**: Xcode builds, iOS simulators, Android emulators (the setup
  is Mac-only), local image generation, browser cookie import. The VM is Linux.
- **Signed-in CLIs** (`gh`, `aws`, `gcloud`): blocked on Sandboxed unless allowed; inside a VM
  they need their own sign-in or a key passed through the proxy.
- **Moving a bot between machines** does not exist yet: export its settings, instructions,
  memory, skills and chats from one daemon, import on the other, remove the original. Sign-ins
  and vault secrets stay behind on purpose.
