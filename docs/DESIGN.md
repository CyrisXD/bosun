# Bosun design

Dark, near-monochrome, chat-first. Three columns: bots, chat, bot panel. The chat is the product;
everything else stays out of its way.

## Calm rules
- Tool steps are hidden by default. Turning them on shows one folded line per reply ("4 tools · 12s").
- Bots send rare, short progress updates. This is a prompt rule (`crates/bosund/src/prompt.rs`).
- Cards never block the chat. A question or approval sits in the history; the bot's turn ends and
  the answer starts a new one.
- Nothing that needs the owner is only in a terminal. A worker's permission request or question
  is a card in its manager's chat, and the manager's face says "needs you" until it is answered.
- In a reply, cards come after the words: first what the bot says, then the thing to press.
- Colour is for two things only: a bot's identity (its glow) and status (green pass, amber needs
  you, cyan unread, red failed). Everything else is ink on alpha.
- Unread replies are a quiet cyan dot (`--unread`) with a heavier name and ink preview; never a
  count, and never on the chat you are looking at. Amber needs-you wins where both apply. A folded
  folder, another section's tile and the section menu get the dot too; the Dock badge counts chats
  that need you or are unread.
- Borders are ink on alpha. No shadows.
- Body text 14/20. Controls 32px high. Radius 12px; chat bubbles 18px; composer 22px.
- One primary (ink) button per surface at most.
- Terminals are off screen until asked for.

## Layout (2026-12-12, after first real use)
Three columns. The middle one is always the chat.

**Main bot.** One row pinned at the very top of the sidebar, above the search: the bot that
manages the rest (see DECISIONS). It is not in the list below, not in folders and not on offer as
a group member. Until it exists the row is dimmed, says what it is for and carries a "Start" tag;
the first click makes it and opens its chat. The first-run screen offers it as a third way in.
With several hosts there is one row per host, tagged with the host. On the phone it is the first
row of Home once it exists (it is made on the Mac).

**Sidebar** (left; drag its edge, 220 to 440 px for the list). On its far left the **sections
rail** (76 px): a tile a section, top to bottom in the owner's order, each its icon over its name
(11 px; a long name is cut), with a small count of what it holds, or an amber count of what needs
the owner. The section on screen has the accent fill. A dashed `+` tile at the end makes a section.
The rail hides and shows with the button at the foot or ⌘⇧S (remembered); hidden, the section's
name above the list picks another. Beside the rail: the main bot, the search and the sort, then the
section on screen: its icon and name (15 px, medium; a menu to pick another section) and a `+` menu
(New project, bot, group, folder, section), then its folders and rows. An empty section says so in
a dashed box that is also a drop place. A new host starts with Projects, Bots, Automations, Groups,
and until the owner arranges anything a section with nothing in it gets no tile; after that every
section has one. With more than one host, the rail lists each host's tiles under its tag and an
online dot. A project row shows its manager's face; its running workers sit under it as small rows
and can be folded. The foot has the rail button, Settings, Computers, Devices, Usage. No colour
accent bar: the app's only colour stays the bot glow and the amber of needs-you.
- **Sections and folders** are kept on the host, so every app and phone on it shows them. Make a
  section from the rail's `+`, the `+` menu, a tile's right-click or a row's "Move to"; it gets a
  name (needed, 60 characters at most, no two alike) and an icon from twenty (guessed from the
  name until one is picked: Work → briefcase, Home → house…). A tile's right-click: Edit… (name and
  icon), New folder…, New section…, Move up / Move down, Delete section…. Tiles move by drag (the
  lower half of a tile means after it) or Alt+↑/↓. No two folders in one section share a name. Rows
  of any kind (projects, bots, automations, groups) move with "Move to" (each section, its folders
  indented under it, then New folder…, New section…), by dragging onto a tile (into that section,
  loose), onto a folder or onto another row. A folder moves with "Move to section" or onto a tile,
  and takes its rows along. Once the owner has arranged the list, something made on this desktop lands in the section on
  screen; before that, or made elsewhere (phone, CLI, a bot) it lands loose in its kind's home. Opening a chat from elsewhere
  (palette, search, a notice) brings its section on screen. Deleting a folder leaves its rows loose
  in its section; deleting a section asks where its folders and rows go (the section above by
  default) and its kinds go there too, so nothing is ever deleted with it; the list then shows that
  section. The last section cannot be deleted.
- **Sort** (this desktop only): Recent (the default), Activity (what needs the owner, then what is
  working), Name, Manual. It orders rows inside each folder and section. Manual mixes folders and
  rows where they were dropped; the other sorts put folders first. A **search** looks in every
  section of every host: matches come under a small label with their section's icon and name.
- **Keyboard**: the rail is a vertical tab list; ↑/↓, Home and End go from tile to tile and show
  each one's section; Alt+↑/↓ moves the focused tile. In Manual, Alt+↑/↓ moves a focused row or
  folder among its neighbours, and its right-click has Move up / Move down. A polite live region
  says what moved.
- **Needs you.** A bot needs the owner when it waits, one of its workers waits, or one of its
  items is marked "needs you". Its row then shows the confused face in amber, "Needs you" in
  amber as its line, and an amber count (items) or dot. A folded folder, and a tile, show amber for its
  rows. The chat header and the panel say "Needs you" too.
  Wherever it can, "Needs you" says what for: the row's line and the panel's line are the thing
  itself ("Wants to use Bash", the question asked, "gfx-tune is waiting in its terminal", an
  item's title), with "(+2 more)" when several wait. In the chat, while the card to answer is out
  of view, an amber bar sits above the message box: "Needs you · what", how many more, and a Show
  button that scrolls to the card, rings it once and puts the keyboard on the card (Tab reaches
  its buttons; Enter alone never allows anything). A card a bot raised in a group chat opens
  that chat first, and the group chat has the same bar. An item is not in the bar. The
  header's "Needs you" does the same. The bar is gone while the card is in view.
- **Cards answer at once.** A pressed card button says "Allowing…" and all the card's buttons stop
  taking presses until the answer lands. If it could not be given the card says why, in red,
  and takes presses again; after ten seconds with no word back it says "No word back yet. Try
  again." A card whose asker stopped waiting closes as "No longer waiting".

**Middle.** The chat of the selected bot, project manager or group, whatever the panel shows. The
header's right side holds search, the chat's menu (Open terminal here ⌘`, Clear chat) and the
panel toggle (⌘.). The toggle is in ink while the panel shows; hidden, it carries a dot when one of
the panel's modes has news.

**Message box.** The text on top; under it one row: attach, the bot's quick controls, send. The
controls are four quiet buttons, each an icon and what is set now: approvals (Ask, Auto, Never
ask; "Never ask" is amber), the agent, the model and thinking. One that is unset shows its own
name ("Model", "Thinking"). Each opens a small list above it; the model's list has a search field
and takes a typed name. A pick is saved to the bot at once, the same value its Settings hold, and
the keyboard goes back to the text. Approvals count from the bot's next action, even in a turn
that is running; agent, model and thinking from its next turn. Changing the agent, here or in
Settings, puts the model back to that agent's default. When the row has under 380 px, the agent and thinking keep
only their icons. A group's message box has no controls: its bots each have their own.

**Right panel: modes** (2026-12-14). The panel shows one mode at a time, picked from icons at the
start of the panel's own top row (28 px, the open one on the accent fill): Overview, Browser, Files
and Source control (projects), Terminal, Computer (automations). A chat only shows the icons that
mean something for it; a group has only Overview and so no icons. The chat header's toggle (⌘.)
hides the panel and brings it back on the mode it was left in. ⌘1 to ⌘6 are the icons in order. Each chat opens
on the mode it was left in. Each mode keeps its own width (drag the edge): 420 px to start, from
300 px up to what leaves the chat 380 px. The expand button at the panel's top right (⌘⇧.) gives
the panel the whole window but the sidebar; the chat becomes a 48 px strip with the bot's face,
and a click on it gives the chat its room back.

After the icons the top row holds the mode's own tools: the address and tools for Browser; open
file tabs for Files; the branch scope for Source control; shell tabs and the worker picker for
Terminal; Take control and Start/Stop for Computer. Under 560 px of panel those tools take a second
row under the icons. Overview's filter is a small button beside expand. Nothing else repeats a
heading. A middle click closes a tab in any tab strip (a Files tab with unsaved edits asks first).

When a bot opens a page and the panel is hidden or on Overview, the panel switches to Browser and
says "Opened by <bot>" in the top row for a few seconds. In any other mode it does not move; the
Browser icon gets a dot until the owner looks. A bot or worker changing files puts a dot on Files.

**Overview** (2026-12-14, from the "After — accordion" design) is one scrolling column that
opens on the bot's header, then fold cards in groups, each under a small uppercase heading in
faint ink (11 px, tracked):
- **Header** (always open, no heading, no card): the animated face (56 px) beside the name (17 px
  semibold), its state as a dot and a line (amber when it needs the owner; an idle automation says
  when it runs next) and what runs it (12 px muted: agent · model · effort). Under a hairline,
  figures split by hairlines, each a value (15 px medium, tabular, unit small and muted) over a
  12 px label: Speed of the last reply in tok/s, Context (how much of the model's window the last
  reply read, only when the model says its window), Today's spend (with "of $N" when a daily budget
  is set; amber from 80%). A figure with nothing behind it yet is a faint dash. Hovering the face
  darkens it under a pencil; a click (or a double click on the name) makes the name a field
  (Enter saves, Esc puts it back) and swaps the figures for the colour circles and an ink Done (a
  manager's colour is its project's, so it points to Project instead). A group's header is its
  members' faces in one tile (the rename), the name, and "N bots · open items".
- **Work**: Tracking (what needs the owner, a project's branch line, items), then for a project
  Workers, Pull requests and Run. A bot with nothing tracked has no Tracking card; the header's
  state line says "Idle · Nothing tracked" instead. A lone Tracking card has no heading.
- **Setup**: Agent, Instructions, Memory, Skills and tools, Project.
- **Running**: Approvals, Vault access, Routines, Usage and budget.
- **Danger** last, on its own, with no heading.

A card is a 14 px rounded box in card fill with a hairline, 8 px apart, 16 px from the panel's
edge; groups are 20 px apart. Its head (at least 62 px) is a 32 px icon tile, the title (14 px
semibold) with, while folded, one muted line under it on what is set (amber when it needs the
owner), and a chevron that turns over when open. The open card steps up to the popover surface
with a stronger hairline and its icon tile takes the bot's colour (ink for a group); its body sits
14 px in, rows with no boxes of their own. One card is open at a time: opening one folds the
other, and folding it leaves none open. Which one is remembered per kind of chat; a project opens
on Workers, a group on Members, a bot on Tracking, or on Agent while the remembered card is not
drawn (nothing tracked). "Delete bot…" opens Danger for that chat only. With an action in its head
(All usage, Edit, refresh) an open card in a narrow panel drops its icon to keep the title. A fold that means nothing for the chat is left out. Instructions, memory and a
routine's form open in the sheet over the chat. A group's Overview has Tracking, then Setup
(Members, Group memory), then Danger. ⌘F with focus in the Overview opens a filter field over the
cards (by title and summary; the headings step aside); Esc closes it. Skills and tools ends with
"Built into Bosun": Browser, Computer, Workers, Vault requests, Messaging, Run commands and
Simulators, a switch each (the main bot's Messaging and Vault switches are disabled).

**Browser** keeps its home in the panel: back, forward, reload, the address, open in my own
browser and close in the top row, the page under it edge to edge. Nothing open: one centred block
with the ways in ("Open dev · localhost:5173", "Start dev", "Add `npm run dev`"). Every bot has a
browser for the owner; only a project's opens project files and is driven by the bot's tools.

**Files** (projects): the tree above the editor while narrow, beside it from 640 px; open files are
tabs in the top row with a dot while unsaved. CodeMirror 6, loaded on first use, with the app's
colours; ⌘S saves, ⌘P finds a file by name, ⌘F is the editor's own search (never the chat's). A file changed on disk reloads by itself
when it has no edits; with edits, one line says who changed it and offers Reload or Keep mine.

**Source control**: Changes and History stacked, side by side from 900 px; a diff is unified under
560 px. Worktrees are a fold at its foot (Prune stale asks first).

**Terminal**: one terminal at a time. The owner's shells are tabs ("Shell", "Shell 2"; the open
one shows its X, the others on hover; + opens another in the bot's folder), then a hairline and the
picker of workers and run commands; a worker's Stop and Remove sit at the end. Empty, it says where
a shell opens and offers "Open a shell". ⌘` opens a shell from anywhere.

**Computer** (automations): the screen, Take control / Give back, Start or Stop and the state in
the top row; the computer's settings at the foot.

Folds share one card (`components/panel/PanelSection.vue`, groups in `PanelGroup.vue`), in the
Overview and at the foot of Source control (Worktrees): icon, title, summary, an action at the
right of an open card where there is one, then rows with no boxes of their own.

**Picture viewer** (`packages/ui/src/ImageViewer.vue`, one for the app). Every picture opens in it:
a bot's, the owner's own attachments and the message box's previews. A click anywhere closes it,
the picture too (a click on the picture waits 220 ms in case it is a double click), unless the
picture is zoomed in. ← → (a swipe on the phone) step through the chat's pictures, "2 of 5" at
the top left. Pinch, ⌘-scroll or + − zoom toward the pointer up to 8×; a double click flips
between fit and the picture's own pixels; a drag moves a zoomed picture; 0 or Esc fits it again.
Copy, Save to Downloads and Open in Preview (Share on the phone) sit at the top right. It fades
over 120 ms, the page behind does not scroll, and closing gives the keyboard back.

**Right-click menus.** Sidebar rows (open, a mode, move to, copy, remove), sections, folders, workers,
groups, the list itself (new, sort), chat messages (copy), changed files (open, stage, discard,
copy path) and commits (open, compare, copy). Text fields get the system's Cut, Copy, Paste.

**Settings pages** (the panel's sections and the app's Settings) are built from one set of parts
in `components/settings/` and the classes in `lib/botEdit.ts`:
- **Page title** (17 px), the only heading above the first group.
- **Group** (`SettingsGroup`): a title in medium ink and one muted line on what it is for; a longer
  explanation sits behind "Learn more" (`Disclosure`, its `more` slot), never as a paragraph
  before the controls. 32 px between groups.
- **Row** (`SettingsRow`): label, a short hint, the control on the right. Rows sit in one bordered
  list, at least 52 px high, text 16 px in. Under 420 px of container (a slim fold) a control that
  does not fit drops under its label; a switch stays beside it. Rows carry `data-setting` so the
  Settings search can find them.
- **Card list** for things with more than a row's worth (agents, tools): a 12 px bordered card each,
  never a card inside a card.
- **Disclosure / accordion** (`Disclosure`): a chevron line that opens in place.
- **Two columns where wide**: the Library's list with its item beside it once the page has 880 px.
- **Empty state** (`EmptyState`): a dashed box with one line on what goes here and the way to add it.
- **Delete asked in place** (`ConfirmDelete`): the button turns into the question with Cancel and
  Delete; nothing goes until the second press.
- **Sheet** (`SettingsSheet`, opened through `lib/sheet.ts`): long editing (instructions, memory
  files, a routine's form) opens over the chat at 880 px (640 for a form), with the bot's face and
  name in its header; Esc or the X closes it. The panel keeps switches, pickers and short fields.
- **Summaries** (`lib/summaries.ts`): one line per section for a folded row ("Claude Code · Opus
  5.5 · High", "38 lines", "4 skills · 2 MCP · ~6k tokens", "$12 of $50 this month", "Ask").
An on/off that saves at once is a switch (ink when on); a pick of some of many (vault entries)
stays a checkbox. Remove is an X, delete a bin, both 28 px. A choice of a few is the segmented
control. Add forms sit under their list, or in the Library's detail column.

**Library pages** (Skills, MCP servers, Tools). One muted line, then a toolbar: search, "Used by"
(a bot filter) and the one primary Add. Rows: the kind's icon with the health dot on its corner,
name, one line, the token cost (when the list has room) and Used by as a stack of faces with
"All bots", a bot's name, "3 bots" or "None". Once the page has 880 px (a window of about 1200 px)
the open item or the Add form stands beside the list, and the first item is open rather than an empty column; below that it covers
the list with Back. An item: name, line, health and cost; Used by (All bots / Some / None, Some
with a switch per bot grouped Projects, Bots, Automations); Setup (SKILL.md with preview; the MCP
server's fields with vault secrets and Test connection; a tool's install and models); Delete last,
asked in place. A tool's bots are only its Used by: the install card has no switches of its own.
Simulators sit under the Tools list. Empty: one line, Add, and for skills "Import from
~/.claude/skills".

**Fields.** No focus outline anywhere: a field in focus has a stronger border, a button reached
by keyboard a light tint. Every dropdown has the same chevron with room around it. A model is
picked from a list that is searched by typing; any name can still be typed.

**Over the top.** App Settings is a page over the whole window (⌘, opens it, Esc or Back closes
it). Its nav on the left has a search field ("Find a setting": pages and rows by name or other
words; Enter or a click opens the page, scrolls to the row and rings it once) and small group
headings: App (General, Appearance), Library (Skills, MCP servers, Tools), Models (Agents, with
model sources on the same page), Security (Vault), Machines (Hosts, Devices), then a "Usage and
budgets" link at the foot that opens the Usage sheet. The page column starts right at the nav:
720 px for forms, up to 1100 px for the Library. Below 900 px the nav folds into a "Settings"
menu button at the top left that opens it as a drawer (Esc closes the drawer first), and the page
takes the full width. Usage, Computers, the command palette (⌘K), the settings sheet and the new
project, bot and group dialogs are sheets over the window. Terminals are a mode of the panel.
None of them is open until asked for.

**Phone** (`apps/mobile`, see `docs/MOBILE.md`). One column: Home is the sidebar's sections (as arranged
on the Mac, a strip of chips that picks the one shown, amber dot where something needs the owner) with "Needs you" first, then a chat or a project pushed over it. Same tokens, faces and blocks as the
desktop. No sidebar, no panel, no editing. A project's screen has the panel's modes as a segmented
strip at the top: Overview, Files (read only) and Terminal.

## Tokens
`packages/ui/src/tokens.css`. Names follow shadcn (`--background`, `--foreground`, `--card`,
`--muted-foreground`, `--border`, `--ring`, …) so shadcn-vue components drop in. Dark is the
default; `[data-theme='light']` flips the same names.

## The bot face
`packages/ui/src/BotFace.vue`: a dark squircle with glowing eyes, drawn in SVG, twelve states. A Glass look (Settings > Appearance > Bot faces) draws the app icon's tile instead: near-black, a sheen over the top half, a lit rim.
All faces share one animation ticker; faces under 40px draw every other frame; reduced motion
freezes them. Glow colours come from `BOT_COLORS` and are never amber or green.

## Remove first (ported from Rakazo's UI checklist)
Run this on a screenshot of every new or changed screen, before adding anything.

1. **Inventory.** List every visible thing: each label, icon, border, button, number, colour.
2. **For each one, pick the first that fits:**
   - Remove it. Nobody would miss it, or it repeats something next to it.
   - Merge it with a neighbour that says the same thing.
   - Disclose it later: move it behind a click, a hover or the palette.
   - Shrink it: quieter colour, smaller, no border.
   Only what survives all four stays as it is.
3. **Order by use.** The thing used most is closest to hand and reads first. Rare actions go last
   or behind a disclosure.
4. **Count colours.** Ink, gray, at most one bot glow per face, and status hues only where there is
   a status. More than that: take one out.
5. **Check controls match.** Same height, radius and padding for the same kind of control. One
   primary button.
6. **Read it as a newcomer.** Can you say what the screen is for and what to do next in five
   seconds, without reading help text?
7. **Take the screenshot again** and repeat until a pass removes nothing.

Signs you are not done: two things say the same fact; a label explains an icon that already has a
tooltip; borders inside borders; more than one accent colour; a heading above a single item; help
text that restates the control.

Signs you went too far: a needed action takes more than two steps to find; status can only be seen
by hovering; an icon-only button has no accessible name; two different things now look the same.

## M3 review (2026-12-11)
Screenshots: `docs/screenshots/m3-empty.png`, `m3-card.png`, `m3-main.png`, `m3-light.png`.
- Removed after the first pass: a duplicate status word in the panel (the face already shows it),
  per-message timestamps (now a tooltip), a header for the settings disclosure.
- Empty state: one face, one line, one button.
- Card: question, up to four options, no chrome. Once answered it folds to the chosen option.
- Main screen: the only colour is the bot's cyan glow, the green check marks and the online dot.
- Kept on purpose: the "Review" primary button on a PR card (it is the one action that needs the owner).

## M18 review (2026-12-12)
The "Remove first" pass over the phase 2 screenshots (`m10-*` to `m17-*` in `docs/screenshots`).
- Removed: the header's "1 worker running" chip while the panel is open. The panel said the same
  under the face and listed the worker below it. With the panel closed the chip is back, because
  then nothing else in the middle says it.
- Removed: a second "Project" heading in a project's settings list, above the single entry
  "Danger". It is a gap now.
- Kept on purpose: panel sections that are empty ("None open.", "No routines."). The panel keeps
  its order so a section does not jump when its first row arrives; an empty one is a single quiet
  line and can be folded.
- Kept on purpose: the sidebar's worker rows next to the panel's Workers list. The sidebar is the
  only place that shows workers of projects that are not open.
- Kept on purpose: "Bosun only reads pull requests here." on the Overview. Nothing else says why
  there is no merge button.
- Kept on purpose: two buttons under the commit box (Commit, Commit and push). Only Commit is the
  primary one.
- Colour count holds: ink, gray, one glow per face, green/amber/red for status, and green/red for
  added and removed lines in diffs. The usage chart is ink and gray.
- Not reviewed by eye on a real phone: the phone screens were judged from Playwright at 390×844
  and simulator screenshots only.

## Clear chat (2026-12-13)
- The chat header has a "More" (…) menu; its one item for now is **Clear chat**. The palette has
  it too. The dialog says "Bosun will save what matters to <bot's or group's> memory and start a
  fresh chat." with "Don't show again", Cancel and Clear. While it runs the header status reads
  "Saving to memory…" and the message box waits.
- The **divider** is a thin rule with "Chat cleared · saved to memory"; under it the title and
  "Show earlier messages". Clicking the rule opens the summary and where it was saved. Earlier
  messages load above it, quieter, with "Show more". The sidebar row reads "Chat cleared · <title>".
- Settings > Memory gained Tidy up (nightly switch, Tidy now) and History (Restore).
- Pictures: `screenshots/clear-dialog.png`, `screenshots/clear-divider.png`.

## Settings shell review (2026-12-14)
"Remove first" over `screenshots/settings-shell-*` and `settings-sheet-*`.
- Removed: the "Usage and cost" row in General (the nav's Usage link says it); the Tools page's
  second set of bot switches (Used by is the one place); the tool card's own name and summary in
  the item's Setup (the item header says them); the empty "Pick one" column (the first item opens).
- Shortened: four-line hints on Agents, Vault access, Memory tidy-up and Budget to one line with
  "Learn more".
- Kept on purpose: group headings over single pages (Models, Security): the plan's groups, and they
  say where Agents and Vault belong as more pages arrive.
- Not seen in the app: the narrow nav, since the window stops at 980 px; it was checked in the test
  with a smaller minimum size.

## `/` in the message box (2026-12-14)
- `/` at the start of a line opens a list above the field, drawn like the `@` list (same popover,
  36 px rows, accent on the picked row, arrows, Enter or Tab, Esc), 360 px wide for the one-line
  descriptions. Two quiet heads, **Skills** and **Commands**; a skill has a wrench, a command its
  own icon, a group member's skill that member's face. `/remember` shows its argument ("fact")
  faint after the name.
- A picked skill is a chip at the start of the field (`/deploy`, secondary fill); Backspace at the
  start takes it away. In the sent bubble it is the same chip as an `@` tag, in the bubble's own
  ink.
- What a command did is one muted line above the field ("Remembered: …", "Ada has spent …"),
  gone on the next keystroke.
- Pictures: `screenshots/slash-picker-*.png`, `slash-chip-*.png`, `slash-sent-*.png`,
  `slash-remember-*.png` (light and dark).

## Run menu tabs and the waiting tray (2026-12-14)
- The run menu's model column starts with tabs: All · Sign-in · OpenRouter · This Mac · API keys,
  only the kinds that have models for the agent, and none when there is only one. 28 px, accent fill
  for the picked one, arrow keys move between them. They narrow the list before the search does.
- The run chip names the source after the model when it is not the sign-in ("Splash on this
  Mac"); the Agent fold's summary does the same.
- Messages waiting behind a turn sit in one bordered list just above the message field: clock,
  "Waiting · text", an outline "Send now", and icon buttons Edit and Remove. No colour: waiting is
  not "needs you".
- A waiting message is only in the tray: the chat shows it once its turn starts (2026-12-14,
  review). Before, it was also a bubble marked "Queued", so the same words were on screen twice
  with the buttons on one copy only.
- An owner's message that waited when the host stopped and is over an hour old by the next start
  is not run by itself: its bubble has a quiet "Not sent · Send again" line under it (red alert
  icon, ink link).

## Add a server (2026-12-14)
In place under the Hosts list, never a modal: one bordered box with a compact stepper (Machine,
Connect, How it runs, Review, Install; a thin bar and a label each, done steps get a check and go
back on click, choices are kept). Footer: the primary first, Back beside it, Cancel as a ghost at
the end; one primary per surface (Next hides while the connect step offers its own fix). "Add a
server" is the primary under the list; "Add copied host" stays beside it.
- **Machine**: a radio list, one row per machine (alias merged with its Tailscale peer: "m1 ·
  m1-pro · Tailscale · macOS · m1pro@"); offline rows dimmed with "Offline · last seen 2 h ago";
  a typed `user@host` field below.
- **Connect**: runs the check at once with a live line. Found: a label/value list (system, disk,
  Docker on Linux, reached on, Bosun, agent CLIs with version and signed-in dot; none: bots need
  one, install later from Settings › Agents). An unknown host key: fingerprint in mono, the command
  that prints it there, "Trust this key". A refused key: "Use SSH alias X" rows, "Connect as
  another user", and the `ssh-copy-id` command with Copy and Check again.
- **How it runs**: method cards (recommended first, tagged; unavailable ones dashed and dimmed with
  the reason and a Copy command), a linger checkbox inside the systemd card, then Network radios
  with the address in mono on the right, then Port. With Bosun already there: only "Use the Bosun
  already running there" and a quiet "Reinstall instead…".
- **Review**: numbered steps, "Where its files go" (paths in mono), "To remove it later",
  blockers red, warnings amber; Install (or Pair it).
- **Install**: one line a step with its state icon, the log wrapped in a muted mono box;
  "Cancel install" and "Hide" (hidden, a spinner line "Installing on <host>… Show" sits above the
  Add buttons). **Done**: that host's agent cards, "Make a bot on <host>" (opens New bot with the
  host picked) and Done.
- A server added this way gets "Stop and remove…" on its row, asked in place with an "Also
  delete" box; "Forget without contacting" joins it when the host is offline or stopping failed.
