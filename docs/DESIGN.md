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
  you, red failed). Everything else is ink on alpha.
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

**Sidebar** (left; drag its edge, 220 to 440 px). Search, a sort menu and a `+` menu on top. Then
the owner's folders, then Projects, Bots, Automations, Groups. A section with nothing in it is not
drawn. With more than one host, each host gets its own block under its name and an online dot. A
project row shows its manager's face; its running workers sit under it as small rows and can be
folded. The foot has three icons: Settings, Computers, Usage.
- **Folders** group projects and bots on this desktop only. Make one from the `+` menu or a
  right-click; move a row with "Move to folder" or by dragging it onto the folder; drag it to
  "No folder" (or a section label) to take it out. A name is needed, 60 characters at most, and
  no two folders of a host share one. Deleting a folder leaves what was in it in the list.
- **Sort**: Recent (the default), Activity (what needs the owner, then what is working), Name,
  Manual. In Manual, rows and folders go where they are dropped.
- **Needs you.** A bot needs the owner when it waits, one of its workers waits, or one of its
  items is marked "needs you". Its row then shows the confused face in amber, "Needs you" in
  amber as its line, and an amber count (items) or dot. A folded folder shows the dot for its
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
header's right side holds terminals, search and the panel toggle.

**Message box.** The text on top; under it one row: attach, the bot's quick controls, send. The
controls are four quiet buttons, each an icon and what is set now: approvals (Ask, Auto, Never
ask; "Never ask" is amber), the agent, the model and thinking. One that is unset shows its own
name ("Model", "Thinking"). Each opens a small list above it; the model's list has a search field
and takes a typed name. A pick is saved to the bot at once, the same value its Settings hold, and
the keyboard goes back to the text. Approvals count from the bot's next action, even in a turn
that is running; agent, model and thinking from its next turn. Changing the agent, here or in
Settings, puts the model back to that agent's default. When the row has under 380 px, the agent and thinking keep
only their icons. A group's message box has no controls: its bots each have their own.

**Right panel** (⌘. or the toggle; drag its edge). It has one width, whatever tab is open: 420 px
to start, from 300 px up to what leaves the chat 380 px. A tab never moves the panel's edge;
each tab lays itself out for the width it is given, as a side bar does in an editor.

**Browser tab** (project bots; also the globe in the chat header). A tool row: back, forward,
reload (a cross while loading), the address, open in my own browser, close. The address reads as
the owner typed it: `localhost:5173`, or a project file by its path. Under it the page, edge to
edge. When the bot opens a page and its chat is on screen, the panel switches to this tab.
Nothing open: one centred block that says so and offers the ways in as buttons, the most useful
one filled: "Open dev · localhost:5173" for a running command, "Start dev" for a stopped one
(the page opens when it is up), "Add `npm run dev`" when the project has none. A page that
did not load gets one line above it with why, "Start dev" if that is the likely cause, and
"Try again". Info's **Run** section has the same commands as rows: Start or Stop, and Open once
it prints a port.

Info, the Overview and a group's panel are built from the same section: a hairline across the panel, a title in medium ink
with its count, an action at the title's right where there is one (All usage, Check again,
Prune stale), then rows. Rows have no boxes of their own; text sits 20 px from the panel's edge
on every tab and a row's hover tint reaches to 12 px. The line and the space above a title are
what set one section apart from the next, so nothing inside a section draws a border. A title
folds its section. Source control's lists take the same titles and edge; Settings is a form, so
its rows stay in one bordered list. Tabs on top:
- **Info**: the bot's face, state, usage, items and routines; for a project also the branch line,
  workers, pull requests and run commands; for a group its members, shared memory and items.
- **Overview** (projects): workers (task, branch, +/−, cost, with Terminal, Review, Message,
  Stop), pull requests with their checks, run commands, items, activity, worktrees.
- **Source** (projects): the branch, the commit box, Staged and Changes; History (the graph) or
  one diff. Stacked until the panel is 900 px wide, side by side from there. A diff is unified
  while it has less than 560 px and can be split when it has more.
- **Settings**: one section at a time, each with an icon. In a panel under 540 px a strip of tabs
  sits on top under a hairline: icon and name, the open one in ink with a 2 px ink bar under it.
  It scrolls sideways (a mouse wheel turns it too), fades at an edge with more past it, keeps the
  open tab in view and steps with the arrow keys; a hairline splits Project, Project manager and
  Danger. From 540 px the same list stands beside the page with the group headings. A bot that is
  not a manager has the same without the Project entries. Rows stack in a narrow panel.
Picking another bot keeps the tab when that bot has it. Asking for a tab opens the panel.

**Picture viewer** (`packages/ui/src/ImageViewer.vue`, one for the app). Every picture opens in it:
a bot's, the owner's own attachments and the message box's previews. A click anywhere closes it,
the picture too (a click on the picture waits 220 ms in case it is a double click), unless the
picture is zoomed in. ← → (a swipe on the phone) step through the chat's pictures, "2 of 5" at
the top left. Pinch, ⌘-scroll or + − zoom toward the pointer up to 8×; a double click flips
between fit and the picture's own pixels; a drag moves a zoomed picture; 0 or Esc fits it again.
Copy, Save to Downloads and Open in Preview (Share on the phone) sit at the top right. It fades
over 120 ms, the page behind does not scroll, and closing gives the keyboard back.

**Right-click menus.** Sidebar rows (open, a tab, move to folder, copy, remove), folders, workers,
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
project, bot and group dialogs are sheets over the window. Terminals are a drawer under the chat.
None of them is open until asked for.

**Phone** (`apps/mobile`, see `docs/MOBILE.md`). One column: Home is the sidebar's sections with
"Needs you" first, then a chat or a project pushed over it. Same tokens, faces and blocks as the
desktop. No sidebar, no panel, no editing.

## Tokens
`packages/ui/src/tokens.css`. Names follow shadcn (`--background`, `--foreground`, `--card`,
`--muted-foreground`, `--border`, `--ring`, …) so shadcn-vue components drop in. Dark is the
default; `[data-theme='light']` flips the same names.

## The bot face
`packages/ui/src/BotFace.vue`: a dark squircle with glowing eyes, drawn in SVG, twelve states.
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
- Not seen in the app: the narrow nav, since the window stops at 920 px; it was checked in the test
  with a smaller minimum size.
