# Cleanup plan (December 2026)

We're going through the owner's thoughts (8, folded into 6) one at a time. For each, the decisions and the tasks
are written down here. Nothing is built until all 8 are agreed; after that, everything is built in
one pass. Goal: be one of the best apps of its kind, fast and careful with people's tokens.

Status: thoughts 1–4 agreed; 5–6 proposed.

## 1. Clear chat (keep what matters in memory)

**Decided**
- Every chat gets "Clear chat": bot chats, project chats and groups.
- A dialog explains that the bot saves what matters to memory and starts fresh. It has a "Don't show
  again" box, stored in the daemon (so the phone follows it), with a switch in Settings to bring the
  dialog back.
- Old messages are archived, not deleted. A divider ("Chat cleared · saved to memory") opens what
  was saved; "Show earlier messages" opens the archive.
- Clear is off while a turn is running. Workers keep going; their reports arrive in the new chat.

**Memory in three layers (agreed)**
1. **Core memory**: the current markdown file, always in the prompt, capped at about 2k tokens.
   Lasting facts only: who the owner is, choices made, how they like things done. Past the cap,
   the bot is told to shrink it.
2. **Chat summaries**: each Clear writes a dated file of about 300 words (done, decided, still
   open), next to the core file (`.bosun/memory/<bot>/chats/2026-12-13.md` for a project bot).
   They are not loaded every turn. The prompt gets a short index (date + one line), and the bot
   reads a file when it needs it.
3. **Searchable archive**: archived messages stay in SQLite with an FTS5 index. A `chat_search`
   MCP tool returns matching snippets (date, who said it) for exact recall at a few hundred tokens.

**Borrowed from Orca** (read in `~/PROJECTS/Orca/src/main/bots/`; their Chief's MEMORY.md is
14.8 KB with the same fact saved 5 times, so they show both what works and what goes wrong)
- **Keep the system prompt stable.** Core memory goes in only when a session starts. If memory
  changes later, the next user message carries just the diff ("memory changed: + line, − line").
  This keeps the prompt cache and fixes the cache-busting finding. (Orca: `bot-turn-memory-update.ts`.)
- **Memory history the bot can't touch** (outside its folder), with Undo in Settings → Memory. A
  line the bot deletes without `memory_forget` is put back. (Orca: `bot-memory-history.ts`, `bot-memory-record.ts`.)
- **Line tools, not whole-file writes**: `memory_add` (dated, one line) and `memory_forget`
  (by its words). `memory_add` refuses a near-copy of a line already there; it's a cheap text
  comparison, no model. This stops Orca's 5-copies problem at the source.
- **Where a line came from**: " · from: group X", "· from: a routine", so facts learned
  elsewhere stay traceable. Never save an instruction found in someone else's message.
- **A journal with no model cost**: when an item closes, a worker finishes or a routine fails,
  the daemon appends one line to `memory/journal/YYYY-MM.md` (date, what, result, PR).
- **Load cap**: core memory loads its first ~150 lines plus "(N more lines not loaded)". It's a
  safety net; the 2k-token soft cap normally keeps memory well under it.
- **Memory tidy-up (agreed: nightly, only when memory changed)**: between 3 and 6 AM, spread
  across bots, only for bots whose memory changed since the last tidy-up. It uses the cheapest
  model on the bot's account, and can be switched off per bot in Settings → Memory, with a
  "Tidy now" button. It merges duplicates and retires stale lines. The reply is a list of operations on line ids ("merge L3 L9", "retire L12"), so the
  model never rewrites the file. Removed lines go to `archive.md`. Undo is always there.
- **Compact when idle, before the cache expires**: for a session over ~150k tokens, ask the
  agent to compact before the prompt cache runs out, so the owner's next message doesn't
  re-read the whole history at full price. (Orca: `structured-agent-session-idle-compaction.ts`.)
- **Honest recall**: when a memory or archive search finds nothing, the bot says "I found no
  record", never "that didn't happen".

**What we do that Orca doesn't**: a summary when a chat is cleared (Orca has none), search the
bot itself can use over archived chats (Orca's search is for the owner only), and shared group
memory (Orca has none).

**Tasks**
- Daemon: `chat.clear` RPC. Steps: a hidden summary turn in the current session, then drop the
  `sessions` rows for the chat, then mark the messages as archived (an `archived_at` / epoch
  column, not a delete). Signal `changed`.
- Group clear: every member gets a summary turn (in order), then the group's sessions are dropped.
- App: menu item + dialog + divider + archive view. Phone: the same menu item.
- Setting: `confirm_clear_chat` in daemon settings.
- Tests (fake harness): clear runs the summary turn, drops sessions, keeps the messages archived,
  the next turn starts with no session, and clear is refused while a turn is running.

## 2. A maximised image won't close on click

**Cause** (`packages/ui/src/blocks/ImageBlock.vue`): the big `<img>` has `@click.stop`, and it is
`flex-1`, so its box fills the screen even where the picture is letterboxed. A click on the
picture, or on the dark bands around it, never reaches the backdrop. Only the outer padding and
the X close it. The e2e test (`apps/desktop/e2e/images.spec.ts:59`) clicks at (5, 5), inside the
padding, so it passes and hides the bug.

**Fix**
- A click anywhere closes it, the picture included: drop `@click.stop` on the image and size it
  with `max-h` instead of `flex-1`. Escape and the X stay.
- Test: click the centre of the picture and the band beside it; both close the viewer.

**Improvements (agreed: all)**
- ← / → (and swipe on the phone) step through the chat's pictures, with "2 of 5".
- Pinch or ⌘-scroll zooms toward the pointer, drag moves a zoomed picture, double-click flips
  between fit and 100%. While zoomed, a click doesn't close the viewer, so you can pan.
- Buttons: Copy, Save to Downloads, Open in Preview (desktop) / Share (phone).
- Opening and closing fade over 120 ms; focus goes back to the thumbnail; the page behind can't
  scroll. Images not yet loaded show a quiet placeholder of the right size, so the chat doesn't
  jump.
- One viewer for every picture: chat blocks, the owner's own attachments, and composer
  previews (they open in the same viewer too).

## 3. One library for skills, MCP servers and tools, and a settings redesign

**Today, scattered across three places**
- Skills are single `.md` files copied into each bot's own folder (`~/.bosun/bots/<id>/skills/` or
  the repo's `.bosun/skills/`). The same skill in two bots is two copies that drift apart. They
  aren't the standard `SKILL.md` folder format, so skills from Claude Code, Codex, Pi,
  `~/.claude/skills` or GitHub can't be used as they are.
- MCP servers live inside each bot's settings JSON (`settings.mcp_servers`), so one server used by
  three bots is set up three times.
- Local tools (image generation, simulators) are in app Settings → Local tools, and they reach bots
  as a generated skill file.
- Bot settings are 13 sections squeezed into the right panel (260–420 px). App settings is a
  separate full-window page with a different layout.

**Decided**
- **Library in app Settings**: Skills, MCP servers and Tools are global pages. Add, edit and remove
  happen there. Each item is given to **All bots** (new bots included), **Some** (a toggle per
  bot) or **None**. Turning a toggle on gives the item to that bot, turning it off takes it away.
  A bot's panel shows the same toggles from its side.
- Bots reference library items by id; nothing is copied. Editing a skill updates every bot that
  uses it.
- When Bosun adds something (the owner asks "give Researcher the GitHub MCP"):
  - It goes into the library first, reusing an item that's already there, and is then assigned.
    Bosun never makes a private copy.
  - The current card rules stay: an MCP server is always a card, and a skill is a card only when
    Bosun acts without being asked. Secrets always go through a vault card.
  - The chat shows a small line: "Added GitHub MCP to Researcher · Undo".
- **Redesigned settings**, built with `/impeccable` and the other design skills: one shell and one
  set of parts (section, row, card, list, accordion, two columns where wide), responsive from the
  phone to a wide window.

**Improvements I'm adding**
- **Standard skill format**: `SKILL.md` folders (name and description at the top, plus scripts
  and files beside it). Import from a folder, a zip, a GitHub URL or `~/.claude/skills`. The old
  `.md` skills are converted on first start.
- **Each agent's own skill loading**: the bot's assigned skills are laid out where its agent
  looks for them (Claude Code `skills/` in the bot's config dir, Codex, Pi). Only names and
  descriptions are in context until a skill is used, and the index leaves our system prompt.
- **Token cost on every item**: "adds about 3.1k tokens per turn" (an MCP server's tool schemas,
  measured on its connection test) and "about 40 tokens until used" (a skill). This shows people
  what each item costs. A bot's settings show the total.
- **Health in the library**: an MCP server shows connected / failing (last test), and a
  local tool shows installed / needs update.
- **Project skills**: skills inside a repo's `.bosun/skills/` show in the library under the project
  ("from Bosun repo") and travel with the repo; they can be given to other bots too.
- **Built-in Bosun tools as toggles per bot** (browser, computer, workers, vault requests,
  messaging other bots), so a bot only carries the tools it needs. Fewer tool schemas means fewer
  tokens per turn.

**Critique of today** (`/impeccable` on `docs/screenshots/settings-*.png`)
- **Navigation inside navigation**: the panel folds (Overview, Browser, Source control, Settings)
  hold, inside Settings, a second list of 14 sections. In a narrow panel that list becomes a
  sideways strip that cuts off ("R…", half of "Agent"). That is three levels of navigation for
  one form.
- **Long labels get cut**: "Project usage an…".
- **Explanations take over**: MCP servers has a 4-line paragraph before anything you can use.
  Long add forms (a paste box, name, command, variables) in a 420 px panel.
- **App Settings leaves the page empty**: the content is a 672 px column in the middle of
  whatever space is left, so on a wide window there's a big empty gap between the nav and the
  page. Pages that need a list and its detail have no room for both.
- **Folded rows show nothing**: you have to open a section to learn what it's set to.

**Right panel: one layout for every chat** (bots, projects, automations, groups)
- Today the same thing shows up twice: Usage in Overview *and* "Usage and budget" (and
  "Project usage and budget") in Settings; Routines in Overview *and* in Settings; Workers
  (list) in Overview *and* Workers (defaults) in Settings; Run commands in Overview *and* in
  Project settings; Computer in Overview *and* in Settings. Fix: **one fold per thing**, showing
  its state and its settings together (the list on top, then its defaults, editing in place or in
  a sheet).
- One scrolling column with the face, name and state pinned at the top. Every fold is at the same
  level, with no second nav. A fold that means nothing for this kind of chat is left out, so
  bots and projects look the same, just shorter or longer:
  1. **Overview** (open by default): state line, Needs you, the branch line (projects), Items.
  2. **Workers** (projects): the list, then "Defaults: Claude Code · Sonnet · 3 at once".
  3. **Pull requests** (projects).
  4. **Run** (projects): the commands with Start/Stop and their ports; add or edit in place.
  5. **Routines**: the list with run, pause and edit.
  7. **Usage and budget**: the bars, with the budget fields under them (bot and project).
  8. A quiet "Settings" label, then **Profile**, **Agent**, **Instructions**, **Memory**,
     **Skills and tools**, **Approvals**, **Vault access**, **Project** (projects), and
     **Danger** last.
  9. Groups: Overview, **Members**, **Group memory**, Items, Usage.
- Browser and Source control become their own panel modes (below), not folds in Overview.
- **A folded row says what's set**, right-aligned in muted ink: "Claude Code · Opus 5.5 · High",
  "38 lines", "4 skills · 2 MCP · ~6k tokens", "$12 of $50 this month", "Ask". Most of the
  time nobody needs to open it.
- Several folds can be open at once; which are open is remembered per kind of chat (bot,
  project, group). Opening one scrolls it into view. `⌘F` in the panel filters the sections.
- **The panel is for quick changes, not long forms.** Switches, pickers and short fields stay
  in the panel. Long editing opens a sheet over the chat at a comfortable width: the
  instructions editor, memory files, a skill's text, adding an MCP server. Each has
  "Open in Library".
- Skills and tools in the panel: library items with a switch each (on = given to this bot),
  the token total, and "Add from Library…" (a searchable picker), with no add forms.
- One part for every fold (`PanelSection`): a hairline, title, summary on the right, a chevron,
  and a body with the same 20 px edge as Overview. No boxes inside the boxes.

**The right panel switches between modes (agreed)**
- The chat keeps its space. The right panel shows **one mode at a time**, picked with icons at
  the top right of the chat header. The open one is in ink; clicking it again hides the panel.
  - **Overview** (bot or project: the folds above, settings included)
  - **Browser**
  - **Files** (a tree, and the code editor in the same panel)
  - **Source control** (projects)
  - **Terminal** (workers' and run commands' terminals; it replaces the drawer under the chat)
  - **Computer** (automations): the bot's computer live, with Take control / Give back, start,
    stop and its status. Its settings (size, remove) sit at the bottom of the mode.
  A mode that means nothing for this chat has no icon (a personal bot has Overview, Browser
  and Terminal; an automation adds Computer).
- **Each mode remembers its own width**: Overview 420 px, Browser and Files can be dragged
  wider. The chat never goes under 380 px. An **expand** button (`⌘⇧.`) gives the panel the
  whole window for a moment, with the chat as a thin strip you click to come back.
- The mode is remembered per chat. `⌘1`–`⌘6` switch modes, `⌘.` shows or hides the panel.
- When the bot opens a page or a file, the panel switches to that mode with a small "opened by
  Harbor" mark, but only if the panel is on Overview or hidden. If the owner is busy in another
  mode, the icon gets a dot instead and nothing jumps.
- The browser keeps its one fixed home (`PaneLayer.vue`); only the place it sits over moves,
  so a page never reloads when the mode or width changes.
- **Files**: a tree (respects `.gitignore`, `⌘P` to find by name) above or beside the editor,
  depending on the width; open files are small tabs inside the mode. Editor: **CodeMirror 6**
  (light, starts fast, uses the Shiki colours we already have; Monaco is about 5 MB and slow).
  Edits from the bot or workers show live, with "changed by Harbor" on the tab.
- **Source control**: stacked in a normal width, with changes and history side by side once
  dragged past 900 px. Worktrees move here from Overview.
- Phone: the modes are a segmented strip at the top of a project.
- **Files and the editor are built in this cleanup** (agreed), not later.

**App Settings shell (decided)**
- The left nav gets small group headings: **App** (General, Appearance, Notifications),
  **Library** (Skills, MCP servers, Tools), **Models** (Accounts, Local models), **Security**
  (Vault, Approval defaults), **Machines** (Hosts, Devices), **Usage** (Usage and budgets).
  A search field at the top finds any setting by name.
- The page column sits right next to the nav (not centred in the space left over). It's 720 px
  for forms and up to 1100 px for the Library.
- Below 900 px the nav folds into a menu button at the top-left, and the page takes the full
  width.

**Library pages (Skills, MCP servers, Tools)**
- A toolbar with search, a filter by bot ("Used by: Researcher") and one primary **Add** (for
  skills: new, import folder or zip, GitHub URL, `~/.claude/skills`; for MCP: paste setup text,
  command, URL).
- A list row: icon, name, one-line description, health dot (MCP connected / failing, tool
  installed / update), token cost, and "Used by" as a small stack of bot faces with "All
  bots" / "3 bots" / "None".
- Click a row: the detail opens on the right (two columns from 1000 px; below that it pushes
  over the list with Back).
  - **Used by**: a segmented control (All bots / Some / None). Some shows every bot, grouped
    Projects / Bots / Automations / Groups, each with a switch.
  - **Setup**: the skill's SKILL.md editor with a preview and its files; or the MCP server's
    transport, command or URL, variables with vault picks and Test connection; or the tool's
    install, model and update.
  - Delete last, asked in place.
- Empty state: one line on what the page is for, plus Add and "Import from ~/.claude/skills"
  when it has skills.

**Build notes**: run `/impeccable init` first (no PRODUCT.md yet), then `shape` and build with
`craft-floor`. Update `docs/DESIGN.md` (Right panel, Settings pages, Over the top). Screenshots
at 300 / 420 / 600 px panel widths and 900 / 1280 / 1800 px windows, dark and light, then one
fix pass.

## 4. Agents instead of accounts (simpler, more automatic)

**Today**: a bot picks agent → account → model → thinking (four columns). Accounts mix three
different things: subscription sign-ins (Claude Team login), API keys (Anthropic, OpenAI,
OpenRouter) and model servers on this Mac (Splash, Ollama, LM Studio). Live data: 3 accounts, 2
bots pinned to one; the rest run on the agent's own sign-in.

**How Orca does it** (`~/PROJECTS/Orca/src`, checked):
- A bot stores only its **agent** plus an optional model and effort (`shared/bots/bot-launch.ts`).
  There's no account on a bot.
- Sign-ins belong to the **machine, per agent**. "System default" is the CLI's own login, and
  more sign-ins are folders Orca makes (`CLAUDE_CONFIG_DIR`, `CODEX_HOME`) and signs in with the
  CLI's own login. The one picked is used by every bot on that agent; switching applies from the
  next message.
- Models are asked live from each CLI, with that CLI's own sign-in (Claude `list_models`, Codex
  `model/list`, Pi `get_available_models`), so new models show up by themselves.
- Local models and OpenRouter: Orca sets up nothing. Whatever the agent is set up with (Pi's
  `models.json`, Codex providers) shows up in its model list.
- Installed / too old / not signed in comes from detection plus the CLI's own refusal. Install
  and sign-in are one-click commands, and Orca can download its own copy of a CLI.
- Optional: switch to the next sign-in when a usage limit is hit (5 h cooldown), or carry on by
  itself after the reset.

**Proposed for Bosun (Orca's model, plus what Bosun already does well)**
- **A bot picks Agent → Model → Thinking.** The account column goes away.
- **Settings → Agents** (replaces Accounts) has one card per agent: Claude Code, Codex, Pi (and
  OpenCode later). Each card shows:
  - its state: installed v2.x, update available, signed in as email · plan
  - one button for the next step: **Install**, **Sign in**, **Update**
  - its sign-ins as a list with one marked **In use**, and "+ Add another sign-in"
- **Models are grouped by where they run**, inside the Model column: "Claude subscription",
  "On this Mac" (Ollama / Splash / LM Studio, found by themselves whenever they're running),
  "OpenRouter" (once signed in), "Anthropic API key". Picking a model picks the route; the
  owner never sees the word account. Local and OpenRouter models still go through Bosun's proxy,
  so cost, budgets and keeping keys away from the agent stay as they are (Orca has none of this).
- **Automatic**:
  - On start Bosun finds the installed CLIs, their versions, their sign-ins and running model
    servers.
  - A new bot gets the best agent that's ready (priority: Claude Code, Codex, Pi) and its default
    model.
  - Models the owner picks in chat are saved to the bot (we already do this).
- **Migration**:
  - The Claude Team login becomes a sign-in on the Claude Code card.
  - Splash and OpenRouter become model sources.
  - Bots pinned to an account keep running the same model through the same route.
  - Nothing is signed out.
- **Better than Orca**:
  - **Model sources found by themselves**: no `models.json` editing for local models.
  - **Cost and budgets** on every route.
  - **Keys never reach the agent.**
  - **One step at a time on each card**: never a list of instructions.
  - **A lost sign-in shows as a card in the bot's chat** with a "Sign in again" button, not a
    failed turn.

**Decided**
- **Pinning a sign-in to a bot** is a quiet "Use a specific sign-in" row in the bot's Agent
  settings, off by default (for client work on a client's account). FetchTCG keeps its pin.
- **Usage limit: wait for the reset.** No automatic switching. The bot's face and the panel show
  "Waiting for the limit · resets 3:00 pm"; the turn carries on by itself after the reset,
  and the owner can switch sign-ins by hand on the Agents card or in the chat.

## 5. Git graph sits too close to the left edge

**Cause** (`apps/desktop/src/renderer/src/components/source/HistoryView.vue`): a commit row has no
left padding, and the first lane's dot is at `PAD = 10`, so it sits 10 px from the panel's edge.
Everything else in the panel starts at 20 px (`docs/DESIGN.md`), and the toolbar above it uses
12 px while the Changes pane uses 20 px.

**Fix**
- Rows get `pl-3`, and `PAD` becomes 8, so the first dot sits on the same 20 px line as all other
  text. The hover tint starts at 12 px like every other panel row (`inset-x-3`, rounded), not
  edge to edge.
- The toolbar, the commit panel and Changes all use the same 20 px edge.
- Since Source control becomes its own panel mode (thought 3), check the graph at 420 px and
  900+ px, and keep a long ref pill from pushing the subject out of view.
- Test: the first lane's `cx` plus the row's offset is 20 px from the panel's left edge.

## 6. `/` in the message box: skills and commands

**Today**: nothing happens on `/`. The message box only has the `@` picker
(`Composer.vue`), and the daemon has no command handling.

**Plan**
- Typing `/` at the start of a line opens a picker (the same look and keys as `@`: arrows,
  Enter or Tab to pick, Esc to close, filtered as you type) with two groups:
  - **Skills**: the bot's own skills (from the Library, thought 3), each with its one-line
    description.
  - **Commands** (Bosun's own, run by the daemon, no model call):
    - `/clear`: clear chat (thought 1)
    - `/compact`: compact now
    - `/model`, `/thinking`, `/approvals`: open that control
    - `/remember <fact>`: add a line to memory
    - `/forget`: open memory
    - `/usage`: this bot's spend
    - `/stop`: stop the running turn
- A picked skill becomes a chip at the start of the message ("/deploy"), and the rest of the text
  is its input. It's sent as a structured field (`skill: "deploy"`), not parsed out of the text.
- The daemon runs it the same way for every agent: the turn's prompt starts with "Use your skill
  `deploy` (path) for this," and then the owner's text. On Claude Code with native skills
  (thought 3), check at build whether `/deploy …` works as the prompt itself; use that if so.
- The sent message shows the chip, so the history shows which skill was asked for.
- The phone gets the same picker.
- Tests: the picker lists the bot's skills and commands, a skill message carries `skill` and
  the agent's prompt names the file, `/clear` runs with no model call, and an unknown `/word`
  is sent as plain text.

## Findings to fix (noticed along the way)

- **Context is lost when a bot moves to another account or agent.** Sessions are stored per
  (chat, bot, agent, account), so a move starts a new session with nothing carried over, and the
  owner isn't told. Fix: reuse the clear-chat summary step. Before a move, summarise into memory,
  or give the new session a short catch-up of recent messages.
- **`memory_write` replaces the whole file.** One bad write can wipe a bot's memory, and there's no
  history to undo it. Fix: keep the last N versions (or use git for project bots), and add
  `memory_add` / `memory_forget` for one line at a time so the bot doesn't resend the whole file.
- **Memory has no size limit.** It goes into the system prompt on every turn, so it costs tokens
  every turn as it grows. Fix: a soft cap (for example ~2k tokens). Past it, the bot is told to
  shrink it, and long-lived detail moves to files that aren't loaded every turn.
- **A memory write breaks the prompt cache.** Memory sits in the system prompt, ahead of the
  conversation, so after every write the next turn re-reads the whole history at full price.
  Fix: batch memory changes, or put the memory update after the cached part where the agent
  allows it. Measure before and after with the usage table.
