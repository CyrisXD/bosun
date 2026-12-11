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

## Layout (phase 2)
Three columns. Only the middle one is always there.

**Sidebar** (left). Search and a `+` menu on top. Then, in this order: Projects, Bots, Automations,
Groups. A section with nothing in it is not drawn. With more than one host, each host gets its own
block under its name and an online dot. A project row shows its manager's face; its running
workers sit under it as small rows and can be folded. An amber count means something there needs
the owner. The foot has three icons: Settings, Computers, Usage.

**Middle.** A bot or a group opens its chat. A project opens with four tabs in the header:
- **Chat**: the manager's chat.
- **Overview**: workers (task, branch, +/−, cost, with Terminal, Review, Message, Stop), pull
  requests with their checks, run commands, items, activity.
- **Source control**: on the left the branch, the commit box, Staged and Changes; on the right
  History (the graph) or one diff, unified or split. It reads and writes the project's own
  checkout; workers' worktrees are picked from the branch menu.
- **Settings**: a list on the left (Project, then Project manager, then Danger), one page on the
  right. A bot that is not a manager has the same page without the Project entries.

The header's right side holds what the open view can do (terminals, search, settings) and, last,
the panel toggle.

**Right panel** (⌘. or the toggle; 260 to 420 px wide; the width and folded sections are kept).
It follows the middle: a bot's face, state, usage, items and routines; for a project also the
branch line, workers, pull requests and run commands; on Overview the worktrees and activity; on
Source control the picked commit; for a group its members, shared memory and items. Settings has
no panel.

**Over the top.** Usage, Computers, app Settings (theme, hosts and devices, accounts, vault), the
command palette (⌘K) and the new project, bot and group dialogs are sheets over the window.
Terminals are a drawer under the chat. None of them is open until asked for.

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
