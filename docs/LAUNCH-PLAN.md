# Bosun: launch-ready plan (v1 beta)

Written 2026-12-19 from the owner's answers. We work through it one phase at a time; each phase
ends with its checks passing, a commit, and its line ticked here and in `docs/STATUS.md`.

## What v1 is (decided)

- **One release, labelled BETA** across the whole app (title bar, About, README, release notes).
- **Platforms:** macOS and Linux are the main targets. Windows only if there is time.
- **Agents:** Claude Code, OpenRouter and local models (Ollama and others) are first-class.
  Codex: open decision (see "Parked"); until then it is shown as "preview".
- **Distribution:** GitHub Releases on the public repo. The repo goes public on launch day.
- **License:** AGPL-3.0, free. Sponsor links only, no paid tier.
- **Privacy:** anonymous usage count and opt-in crash reports (phase 8). Nothing else leaves the machine.

Already settled, not to be redone:
- One Bosun across servers: built (`dad45b6`, DECISIONS 2026-12-15). This Mac's main agent
  manages agents on linked servers; a linked server's own main agent is hidden. Phase 7 re-checks it.
- VM sign-in: one `claude setup-token` per host, valid a year, shared by its VMs (DECISIONS
  2026-12-15). Left to do: warn before the year runs out (phase 5).

## Phase 1: close every security gap

**Done 2026-12-20.** Three rounds; see "Launch phase 1" in `docs/STATUS.md`.

Security comes first: nothing ships with a known gap.

1. **Agent folders for sandboxed agents.** Each sandboxed agent gets its own agent folder
   (`CLAUDE_CONFIG_DIR`, `CODEX_HOME`, Pi's folder), as Bosun-made accounts already do. The
   owner's `~/.claude`, `~/.codex` and `~/.pi` become read-only to the sandbox, or not visible
   at all. Sign-in: reuse the one-year setup token, as VMs do, so there is no new sign-in per agent.
2. **Tokens readable between sandboxed runs on macOS.** Stop passing the gate and turn tokens in
   the environment. Hand them over in a file only that run can read, or give each run its own
   reserved port, so the gate knows its caller without a secret in the environment.
3. **Project setup script** runs in the same sandbox as the project's agent (or asks first when
   the agent runs on the host).
4. **Secrets split across stream chunks.** Hold back the tail of each streamed chunk that could
   be the start of a known secret, and release it once the next chunk proves it isn't.
5. **A full security review before launch.** Run `/security-review` over the whole app, plus a
   fresh read-through of daemon RPC auth, the MCP endpoints, the vault, pairing, connectors and
   the Electron main process. Fix everything it finds.

Check: a test for each gap that fails before the fix; `pnpm check`; full e2e; Linux bwrap tests.

## Phase 2: packaging, releases and updates

**Built 2026-12-20**; see "Launch phase 2" in `docs/STATUS.md`. Left: run the release workflow
on GitHub, a clean-machine install, and the N to N+1 update with two real releases.

1. **Build with electron-builder.** It bundles `bosund` and `bosun` into `Resources/`, the
   faces and the icon.
   - macOS: `.dmg` and `.zip` for arm64 (x64 if cheap).
   - Linux: `.AppImage` and `.deb` for x64 and arm64.
2. **Release workflow on GitHub Actions.** It builds macOS and Linux on their own runners,
   attaches the files and their checksums to a draft release, and writes the notes from the
   commits. Until the repo is public it runs on the private repo.
3. **Auto-update**, with electron-updater against GitHub Releases.
   - Linux (AppImage): updates itself.
   - macOS: a self-update needs a Developer ID signature. Until the ID is bought, the app checks
     for a new version and shows "Version X is out" with a Download button. The moment the
     signature exists, it switches to a full self-update. The code is the same for both.
   - Updates restart the daemon cleanly: the app stops `bosund`, swaps it, and starts the new
     one. A daemon on a server that is older than the app says so and offers to update it.
4. **Unsigned macOS builds for now.** They are ad-hoc signed, and the README says how to open
   them the first time. When the Apple Developer ID comes:
   - sign with the hardened runtime and the entitlements the daemon needs (Keychain, Seatbelt,
     VMs);
   - notarize and staple;
   - add a Homebrew cask (Homebrew wants casks that pass Gatekeeper).
5. **Linux start at login:** a `systemd --user` service, or XDG autostart, to match the macOS
   launchd one.

Check: a release built on CI installs and runs on a clean macOS user account and a clean Linux
VM. The update path runs from version N to N+1 on both.

## Phase 3: onboarding

**Done 2026-12-20**; see "Launch phase 3" in `docs/STATUS.md`.

1. **First run.** A short guided flow:
   1. What Bosun is: agents, projects, the main agent.
   2. Pick an agent: Claude Code, OpenRouter or local. Bosun checks it is installed and signed
      in, and installs it or signs in from the same screen.
   3. Make the main agent or a first project.
   4. Where it runs: this machine, sandbox, VM or a server. Default: this machine; the others
      have a one-line explainer.
2. **Before the first message,** the agent is checked. A missing or signed-out agent shows a
   clear fix-it card, never a raw error.
3. **Empty states** that explain: no projects yet, no agents yet, a machine with nothing on it.
4. **An easy way to test it** ("Try onboarding" in Settings > General, next to Demo mode).
   - It starts a throwaway daemon on a fresh temp home, as demo mode does, and runs the first
     run from scratch.
   - It can pretend an agent is missing or signed out, so each branch can be seen without
     uninstalling anything.
   - `pnpm dev:fresh` does the same from the command line.

Check: e2e walks every branch with the fake harness; screenshots of each step.

## Phase 4: finish the app's missing pieces

**Done 2026-12-20**; see "Launch phase 4" in `docs/STATUS.md`. The routine form and the fence
switch were already built.

1. **Source control:**
   - fetch, pull (merge or rebase), merge a branch, rebase onto a branch;
   - conflict view: list the files, open each in the diff, mark resolved, continue or abort;
   - ahead/behind kept fresh after a fetch.

   Tested only on temp repos.
2. **Routines form.** A simple sheet in an agent's panel: what to do (the prompt), when (a few
   presets: every day at, every weekday, every hour, once at, plus a custom cron), and on
   (schedule, webhook, GitHub event). Agents can still make routines in chat.
3. **Repo fence switch** in project Settings, with a one-line explanation.

## Phase 5: ship the VM experience we built

Built 2026-12-20 (see `docs/STATUS.md`). Left for the owner: publish the patched build
(`sh third_party/microsandbox/build.sh publish`, once the repo is public).

1. [x] **Ship our patched microsandbox** (the build that gives memory back to the machine) from
   our own GitHub release.
   - "Set up" installs it, with checksums.
   - Track upstream issue #1938 and switch back to stock once it ships there.
   - It is Apache-2.0; keep its licence and our patch in the repo.
2. [x] **Browser tabs kept across restarts** for VM and computer browsers.
3. [x] **Setup-token expiry.** Show a card 14 days before the year runs out, and "Sign in again"
   then redoes it in one step.
4. [x] Linux: VMs on KVM run end to end on a real Linux machine (Ubuntu 26.04 arm64 with KVM:
   Set up installed the runtime, and a VM was made, got its agents and ran Claude Code up to
   its sign-in card). Not run on x86_64.

## Phase 6: Linux desktop parity

Built 2026-12-20 and looked at on Ubuntu 26.04 (arm64, GNOME). Not looked at: Fedora, x86_64 on
a real desktop, KWallet.

- [x] Run the packaged app on a real Linux desktop (Ubuntu 26.04 arm64; x64 and Fedora only in
  containers).
- [x] Vault key: the desktop's keyring (GNOME Keyring or KWallet) when present, else the 0600
  key file.
- [x] Cookie import on Linux: both the keyring key and the fixed "peanuts" key.
- [x] Simulators: Android only on Linux. The iOS cards are hidden.
- [x] Look and feel: no traffic lights, the desktop's title bar, the menu behind Alt. No tray
  icon (see `docs/DECISIONS.md`).

## Phase 7: real-use test pass

A checklist run with real accounts (the owner signs in; I prepare each step and check the result):

1. Vault key in the Keychain (and libsecret on Linux). *Linux done 2026-12-20: GNOME Keyring on
   Ubuntu 26.04 (`BOSUN_SMOKE_KEYRING=1`). macOS: open Settings › Vault on the packaged app and
   add an entry; macOS asks for the login password once.*
2. Cookie import from a real browser profile. *Linux done 2026-12-20: Chromium 159 (snap), both
   key kinds. macOS: Settings › Vault › Import cookies, pick a Chrome profile and a site.*
3. Start at login (launchd, systemd). *Settings › General › Start Bosun at login, then log out
   and in: `bosun rpc host.info` answers with the app closed.*
4. A full connector sign-in with a real account (Linear or Notion).
5. Usage and cost against a real provider (an OpenRouter key; compare with OpenRouter's own page).
6. Interactive Claude Code workers on a real project, from start to PR.
7. One Bosun across servers: link a real server and make, message and change an agent there
   from this Mac's main agent.
8. A sandboxed agent and a VM agent doing a real task each. *Up to the sign-in card done on
   macOS and on Ubuntu with KVM; the task itself needs the owner's Claude sign-in.*
9. A local model (Ollama) as an agent for a real chat. *Ollama is installed on the Mac with no
   model: `ollama pull qwen2.5:0.5b`, then the first run's "A model on this computer".*
10. Phone app: pair, chat, cards, coming back after sleep.

Every failure is fixed before launch, or written in the release notes as a known issue.

## Phase 8: usage count and crash reports

Built 2026-12-20 (see `docs/STATUS.md`). Left for the owner: deploy the launch page so the
count has somewhere to go.

1. [x] **Anonymous usage count.** Once a day, the app sends a random install id (not tied to
   the person or machine), the app version, the OS and arch, and nothing else, to the launch
   page's own server, which only counts.
   - Off with one switch in Settings > General, which says exactly what is sent.
   - The README and `docs/PRIVACY.md` say the same.
2. [x] **Crash reports, opt-in, through GitHub issues.**
   - After a crash or an error screen, "Report this" builds an issue body: version, OS, what
     happened, and the last lines of the daemon log, with secrets and paths redacted.
   - The person sees and edits the whole text before it opens as a new issue in the browser.
     Nothing is sent automatically.
   - Electron's crash dumps stay local; the report names where they are.

## Phase 9: launch

Prepared 2026-12-20. The steps that publish something are the owner's.

1. [x] The BETA label, and About with version, licence and links.
2. [x] README: what Bosun is, a screenshot, the teaser, install steps for macOS and Linux, the
   first-open steps for the unsigned Mac build, privacy, build from source, contributing.
3. [x] The launch page (bosun.sudolabs.nz) has a download button for after the launch
   (`LAUNCHED=1`).
4. [ ] **Owner:** make the repo public. [x] Issue templates (bug, idea) are in place.
5. [ ] **Owner:** publish the patched microsandbox (`sh third_party/microsandbox/build.sh publish`),
   tag `v0.1.0-beta.1`, let CI build, check the files on clean machines, publish the release,
   then set `LAUNCHED=1` and deploy the launch page.

## Parked (decide later)

- **Codex.** Finishing it needs a Codex subscription to test (workers that report back, ask
  and permission cards, worker usage, skills). Options:
  - keep it as "preview" in v1 with a note;
  - hide it until it is finished;
  - test it through an OpenAI API key with a small spend cap instead of a subscription.
- **Windows.** After the macOS and Linux releases. The daemon already builds for Unix only;
  Windows needs PTYs (ConPTY), a sandbox (AppContainer or none), and the WHP build of
  microsandbox.
- **Push notifications for the phone.** They need an Apple Developer account (APNs), the same
  as signing. Do it right after the ID, with the phone app's TestFlight.
- **Phone app release.** It works on the owner's phone. A public release needs the Developer
  ID (iOS) and a Play account (Android).

## Order

1 Security → 2 Packaging → 3 Onboarding → 4 App pieces → 5 VMs → 6 Linux → 7 Real-use pass →
8 Usage and crash reports → 9 Launch.

Phases 3, 4 and 5 don't depend on each other and can run side by side. Phase 7 needs 1 to 6.
Signing slots in whenever the Developer ID is bought.
