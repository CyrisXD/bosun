<script setup lang="ts">
// The left column. On the far left, the sections rail: a tile for each of the owner's sections
// (made, renamed, reordered and deleted here, kept on the host) and a + for a new one; it can be
// hidden. Beside it the main bot pinned at the top, the search, and the section picked in the
// rail: its folders and rows (projects with their manager, bots, automations, groups). A search
// looks through every section. The sort, what is folded and the picked section belong to this desktop.
import { keys } from '../lib/keys'
import { avatarOf } from '../lib/avatars'
import type { Bot, Group, Project, SideLayout, SideSection, Worker } from '@bosun/client'
import { BotFace, faceForStatus } from '@bosun/ui'
import { sectionIcon } from '@bosun/ui/lib/sectionIcons'
import {
  ArrowUpDown, ChartNoAxesColumn, Check, ChevronDown, ChevronRight, Folder, FolderOpen, Heart, MessageSquare, PanelLeftClose, PanelLeftOpen, Plus, Search, Settings,
} from 'lucide-vue-next'
import { DropdownMenuContent, DropdownMenuItem, DropdownMenuPortal, DropdownMenuRoot, DropdownMenuSeparator, DropdownMenuTrigger } from 'reka-ui'
import { computed, nextTick, ref, watch } from 'vue'
import { shortTime, untilTime } from '@bosun/ui/lib/time'
import { type MenuEntry, SEP, copyText, openSection, sortMenu, workerMenu } from '../lib/menu'
import {
  SORTS, type SideEntry, type SideItem, type SideKind, type SideNode, allKey, moveFolder, moveRow, moveSection, placeBefore, placeOf, sideTree, startingLayout,
} from '../lib/side'
import {
  ALL, type HostConn, RUNNING, MAIN_BOT, SIDEBAR_MAX, SIDEBAR_MIN, RAIL, activeSection, app, editSide, homeHost, hostIdOf, layoutFor, rowIn, needsLine, needsYou, openWorker, selectBot, selectGroup, setActiveSection, setSideSort,
  setSidebarWidth, setView, shownSections, sideHostKey, sideKind, toggleFolded, toggleRail, sidebarWidth, startMain,
  managedHere,
} from '../store'
import { markRead, markUnread, showsUnread } from '../lib/unread'
import RowMenu from './RowMenu.vue'
import SideDialog, { type SideAsk } from './SideDialog.vue'
import SupportDialog from './SupportDialog.vue'
import { FEEDBACK_URL } from '../lib/support'
import UpdateNotice from './UpdateNotice.vue'

interface Row extends SideEntry {
  host: HostConn
  bot: Bot | null
  group: Group | null
  project: Project | null
  /** Items that wait for the owner. */
  count: number
  workers: Worker[]
  next: number | null
}
type FolderItem = Extract<SideItem<Row>, { type: 'folder' }>
/** A section's tile in the rail. */
interface Tile {
  section: SideSection
  node: SideNode<Row>
  /** How many of its rows are groups, for the delete dialog. */
  groups: number
}
/** One line of the list as drawn, top to bottom. */
type Line =
  | { t: 'label'; id: string; h: HostView; section: SideSection }
  | { t: 'folder'; id: string; h: HostView; fold: string; item: FolderItem; section: string; open: boolean; siblings: string[] }
  | { t: 'row'; id: string; h: HostView; row: Row; section: string; folder: string | null; siblings: string[] }
  | { t: 'empty'; id: string; h: HostView; section: string; folder: string | null }

const filter = ref('')
const query = computed(() => filter.value.trim().toLowerCase())
const isFolded = (id: string): boolean => app.folded.includes(id)

function rowsOf(host: HostConn, q: string): Row[] {
  const match = (name: string): boolean => !q || name.toLowerCase().includes(q)
  const bots: Row[] = host.bots.flatMap((bot) => {
    // The main bot has its own place at the top.
    if (bot.kind === 'main') return []
    const project = (bot.project_id && host.projects.find((p) => p.id === bot.project_id)) || null
    if (bot.project_id && !project) return []
    if (!(match(bot.name) || (project && match(project.name)))) return []
    const next = host.routines.filter((r) => r.bot_id === bot.id && r.active && r.next_run_at).map((r) => r.next_run_at!)
    return [{
      key: `bot:${bot.id}`, host, bot, group: null, project,
      kind: project ? 'project' : bot.kind === 'automation' ? 'automation' : 'bot',
      name: project?.name ?? bot.name,
      at: bot.last_message_at ?? bot.created_at,
      needs: needsYou(host, bot),
      unread: showsUnread(host, bot),
      busy: bot.status !== 'idle' && bot.status !== 'waiting',
      count: host.items.filter((i) => i.bot_id === bot.id && i.status === 'needs_you').length,
      workers: project ? host.workers.filter((w) => w.bot_id === bot.id && RUNNING.includes(w.status)) : [],
      next: bot.kind === 'automation' && next.length ? Math.min(...next) : null,
    } satisfies Row]
  })
  // Projects come in the host's order, bots newest first, as before there were sorts.
  const projectOrder = new Map(host.projects.map((p, i) => [p.id, i]))
  bots.sort((a, b) => (a.project && b.project ? projectOrder.get(a.project.id)! - projectOrder.get(b.project.id)! : b.at - a.at))
  const groups: Row[] = host.groups.filter((g) => match(g.name)).map((group) => ({
    key: `group:${group.id}`, host, bot: null, group, project: null, kind: 'group', name: group.name,
    at: group.last_message_at ?? group.created_at, needs: false, unread: showsUnread(host, group), busy: false, count: 0, workers: [], next: null,
  }))
  return [...bots, ...groups]
}

const groupsIn = (node: SideNode<Row>): number =>
  node.items.reduce((n, it) => n + (it.type === 'row' ? Number(it.row.kind === 'group') : it.rows.filter((r) => r.kind === 'group').length), 0)

/** A list's rows: one host's, or (`ALL`) every machine's, each under its machine's name. */
function listRowsOf(key: string, q: string): Row[] {
  if (key !== ALL) {
    const host = app.hosts.find((h) => h.key === key)
    return host ? rowsOf(host, q) : []
  }
  return app.hosts.flatMap((host) => {
    const id = hostIdOf(host)
    return id ? rowsOf(host, q).map((r) => ({ ...r, key: allKey(id, r.key) })) : []
  })
}

/** The lists on screen: every host's own, or (all machines together) one of every machine's. */
const hosts = computed(() => {
  const lists = app.sideMode === ALL ? (homeHost() ? [{ key: ALL, host: homeHost()! }] : []) : app.hosts.map((host) => ({ key: host.key, host }))
  return lists.map(({ key, host }) => {
    const layout = layoutFor(key) ?? startingLayout()
    const rows = listRowsOf(key, '')
    const tree = sideTree(layout, rows, app.sideSort)
    const tiles: Tile[] = shownSections(key).map((section) => {
      const node = tree.find((n) => n.section.id === section.id)!
      return { section, node, groups: groupsIn(node) }
    })
    const active = activeSection(key)
    /** What the list shows, in order, for placing a dragged thing in Manual. */
    const node = tree.find((n) => n.section.id === active)!
    const keys = node.items.flatMap((it) => [it.key, ...(it.type === 'folder' ? it.rows.map((r) => r.key) : [])])
    const kinds = new Map(rows.map((r) => [r.key, r.kind]))
    /** The kind of a row of this list, for where it lands. */
    const kindOf = (rowKey: string): SideKind => kinds.get(rowKey) ?? (rowKey.startsWith('group:') ? 'group' : 'bot')
    const tag = key === ALL ? '' : (host.info?.tag ?? host.key)
    return { key, host, layout, tiles, active, node, keys, kindOf, tag }
  })
})
type HostView = (typeof hosts.value)[number]
/** The host whose section is on screen. */
const here = computed<HostView | undefined>(() => hosts.value.find((h) => h.key === sideHostKey()) ?? hosts.value[0])
const hereTile = computed(() => here.value?.tiles.find((t) => t.section.id === here.value!.active) ?? null)

function itemLines(h: HostView, node: SideNode<Row>, searching: boolean): Line[] {
  const out: Line[] = []
  const sec = node.section.id
  const siblings = node.items.map((i) => i.key)
  for (const item of node.items) {
    if (item.type === 'row') {
      out.push({ t: 'row', id: item.key, h, row: item.row, section: sec, folder: null, siblings })
      continue
    }
    if (searching && !item.rows.length) continue
    const fold = `${h.key}:${item.key}`
    const open = searching || !isFolded(fold)
    out.push({ t: 'folder', id: item.key, h, fold, item, section: sec, open, siblings })
    if (!open) continue
    const inside = item.rows.map((r) => r.key)
    for (const row of item.rows) out.push({ t: 'row', id: row.key, h, row, section: sec, folder: item.folder.id, siblings: inside })
    if (!item.rows.length) out.push({ t: 'empty', id: `empty:${item.key}`, h, section: sec, folder: item.folder.id })
  }
  return out
}

/** The list: the picked section, or while searching what matches in every section of every host. */
const lines = computed<Line[]>(() => {
  const q = query.value
  if (!q) {
    const h = here.value
    if (!h) return []
    const out = itemLines(h, h.node, false)
    if (!h.node.items.length) out.push({ t: 'empty', id: `empty:${h.active}`, h, section: h.active, folder: null })
    return out
  }
  return hosts.value.flatMap((h) =>
    sideTree(h.layout, listRowsOf(h.key, q), app.sideSort)
      .filter((n) => n.count)
      .flatMap((node): Line[] => [{ t: 'label', id: `label:${h.key}:${node.section.id}`, h, section: node.section }, ...itemLines(h, node, true)]),
  )
})
const shown = computed(() => lines.value.filter((l) => l.t === 'row').length)
/** Several lists, each named by its machine. */
const many = computed(() => app.hosts.length > 1 && app.sideMode !== ALL)
/** Rows of several machines in one list: each row says its machine. */
const mixed = computed(() => app.hosts.length > 1 && app.sideMode === ALL)
const groupable = computed(() => app.hosts.some((h) => h.bots.filter((b) => b.kind !== 'main').length > 1))
const selected = (r: Row): boolean => app.sel?.host === r.host.key && (r.bot ? app.sel.botId === r.bot.id : app.sel.groupId === r.group?.id)
const sub = (r: Row): string => (r.bot ? (r.needs ? needsLine(r.host, r.bot) : r.bot.last_message || 'No messages yet') : r.group!.last_message || `${r.group!.bot_ids.length} agents`)
const unreadTitle = (n: number): string => (n === 1 ? '1 unread reply' : `${n} unread replies`)
const openRow = (r: Row): Promise<void> => (r.bot ? selectBot(r.host.key, r.bot.id) : selectGroup(r.host.key, r.group!.id))

// A chat opened from somewhere else (the palette, a search, a notice) brings its section on screen.
watch(
  () => [app.sel?.host, app.sel?.botId, app.sel?.groupId] as const,
  ([hostKey, botId, groupId]) => {
    const host = app.hosts.find((x) => x.key === hostKey)
    if (!host?.side) return
    const kind = botId ? sideKind(host, botId) : groupId ? 'group' : null
    const where = kind && rowIn(host.key, botId ? `bot:${botId}` : `group:${groupId}`)
    const l = where && layoutFor(where.list)
    if (!kind || !where || !l) return
    const at = placeOf(l, where.key, kind).section
    if ((sideHostKey() !== where.list || activeSection(where.list) !== at) && shownSections(where.list).some((s) => s.id === at)) setActiveSection(where.list, at)
  },
)

// ---- the main bot: one a host, pinned above everything. It is made the first time it is opened. ----
const mains = computed(() =>
  app.hosts
    .map((host) => ({ host, bot: host.bots.find((b) => b.kind === 'main') ?? null }))
    // A server this computer's main bot looks after has no main bot of its own here: one Bosun for all.
    .filter((m) => (m.bot || m.host.state === 'open') && !managedHere(m.host)),
)
const starting = ref<string[]>([])
const mainError = ref<Record<string, string>>({})
type Main = (typeof mains.value)[number]
async function openMain(m: Main): Promise<void> {
  if (m.bot) return selectBot(m.host.key, m.bot.id)
  const key = m.host.key
  if (starting.value.includes(key)) return
  starting.value.push(key)
  delete mainError.value[key]
  const wrong = await startMain(key)
  if (wrong) mainError.value[key] = wrong
  starting.value = starting.value.filter((k) => k !== key)
}
function mainLine(m: Main): string {
  if (!m.bot) return starting.value.includes(m.host.key) ? 'Starting…' : (mainError.value[m.host.key] ?? 'Manages everything for you')
  return needsYou(m.host, m.bot) ? needsLine(m.host, m.bot) : m.bot.last_message || 'Manages everything for you'
}
/** Items of the main bot that wait for the owner, as the rows below count theirs. */
const mainCount = (m: Main): number => (m.bot ? m.host.items.filter((i) => i.bot_id === m.bot!.id && i.status === 'needs_you').length : 0)
function mainMenu(m: Main): MenuEntry[] {
  const bot = m.bot
  if (!bot) return [{ label: 'Start the main agent', id: 'main-start', run: () => void openMain(m) }]
  const go = (then?: () => void): void => void selectBot(m.host.key, bot.id).then(then)
  return [
    { label: 'Open chat', id: 'open', run: () => go() },
    { label: 'Settings', id: 'open-settings', run: () => go(() => openSection('agent')) },
    readItem(m.host, bot),
    SEP,
    { label: 'Copy name', id: 'copy-name', run: () => copyText(bot.name) },
    SEP,
    { label: 'Delete agent…', id: 'remove', danger: true, run: () => go(() => openSection('danger')) },
  ]
}

// ---- sections and folders: made, renamed and deleted in a dialog ----
const ask = ref<SideAsk | null>(null)
function newSection(host?: string, after?: string, firstRow?: string): void {
  const h = host ?? here.value?.key
  if (h) ask.value = { mode: 'new-section', host: h, after, firstRow }
}
/** A new folder from the top menus goes in the section on screen. */
function newFolderHere(): void {
  const h = here.value
  if (h) ask.value = { mode: 'new-folder', host: h.key, section: h.active }
}
function pick(h: HostView, section: string): void {
  setActiveSection(h.key, section)
}

// ---- moving: drag, the "Move to" menu and Alt+↑/↓ all end here ----
/** Rows and folders keep the owner's order only in Manual, and not while a search hides some. */
const ordering = (): boolean => app.sideSort === 'manual' && !query.value
const announce = ref('')
function change(h: HostView, what: (l: SideLayout) => void, said?: string): void {
  void editSide(h.key, what)
  if (said) announce.value = said
}
const sectionName = (h: HostView, id: string): string => h.layout.sections.find((s) => s.id === id)?.name ?? ''
function moveRowTo(h: HostView, r: Row, section: string, folder: string | null): void {
  change(h, (l) => {
    moveRow(l, r.key, section, folder)
    if (ordering()) placeBefore(l, h.keys, r.key, null)
  }, section !== h.active ? `Moved ${r.name} to ${sectionName(h, section)}.` : undefined)
}
/** Alt+↑/↓ on a row or folder: in Manual it moves among its neighbours. */
function nudgeLine(e: KeyboardEvent, line: Line): void {
  if (!e.altKey || (e.key !== 'ArrowUp' && e.key !== 'ArrowDown')) return
  e.preventDefault()
  if (!ordering()) {
    announce.value = query.value ? 'Clear the search to move it.' : 'Rows and folders move with Alt+↑ and Alt+↓ in the Manual sort.'
    return
  }
  stepLine(line, e.key === 'ArrowUp' ? -1 : 1)
}
function canStep(line: Line, by: -1 | 1): boolean {
  if (line.t === 'empty' || line.t === 'label' || !ordering()) return false
  const at = line.siblings.indexOf(line.id)
  return at + by >= 0 && at + by < line.siblings.length
}
function stepLine(line: Line, by: -1 | 1): void {
  if (!canStep(line, by) || line.t === 'empty' || line.t === 'label') return
  const h = line.h
  const at = line.siblings.indexOf(line.id)
  const before = by < 0 ? line.siblings[at - 1]! : (line.siblings[at + 2] ?? afterLast(h, line.siblings))
  const name = line.t === 'row' ? line.row.name : line.item.folder.name
  change(h, (l) => placeBefore(l, h.keys, line.id, before), `Moved ${name} ${by < 0 ? 'up' : 'down'}.`)
}
/** What comes right after a run of siblings in the whole list, so "down" from the last one stays put. */
function afterLast(h: HostView, siblings: string[]): string | null {
  const last = h.keys.indexOf(siblings[siblings.length - 1]!)
  return h.keys.slice(last + 1).find((k) => !siblings.includes(k)) ?? null
}

// ---- the rail: tiles move with Alt+↑/↓, drag or the menu; arrows go from tile to tile ----
// Tiles step among the tiles shown: before the first save an empty section has none.
function canStepTile(h: HostView, t: Tile, by: -1 | 1): boolean {
  const at = h.tiles.indexOf(t)
  return at + by >= 0 && at + by < h.tiles.length
}
function stepTile(h: HostView, t: Tile, by: -1 | 1): void {
  if (!canStepTile(h, t, by)) return
  const all = h.tiles.map((x) => x.section)
  const at = h.tiles.indexOf(t)
  const before = by < 0 ? all[at - 1]!.id : (all[at + 2]?.id ?? null)
  change(h, (l) => moveSection(l, t.section.id, before), `Moved ${t.section.name} ${by < 0 ? 'up' : 'down'}.`)
}
/** A tile's name as read and hovered: the section, its host when there are several, its counts. */
function tileLabel(h: HostView, t: Tile): string {
  const where = many.value ? ` on ${h.tag}` : ''
  const count = t.node.count ? `, ${t.node.count}` : ''
  const needs = t.node.needs ? `, ${t.node.needs} ${t.node.needs === 1 ? 'needs' : 'need'} you` : ''
  const unread = t.node.unread ? `, ${t.node.unread} unread` : ''
  return `${t.section.name}${where}${count}${needs}${unread}`
}
const rail = ref<HTMLElement | null>(null)
async function focusTile(hostKey: string, section: string): Promise<void> {
  await nextTick()
  rail.value?.querySelector<HTMLElement>(`[data-tile-host="${CSS.escape(hostKey)}"][data-tile="${CSS.escape(section)}"]`)?.focus()
}
function tileKey(e: KeyboardEvent, h: HostView, t: Tile): void {
  if (e.key !== 'ArrowUp' && e.key !== 'ArrowDown' && e.key !== 'Home' && e.key !== 'End') return
  e.preventDefault()
  if (e.altKey) {
    if (e.key === 'ArrowUp' || e.key === 'ArrowDown') stepTile(h, t, e.key === 'ArrowUp' ? -1 : 1)
    return void focusTile(h.key, t.section.id)
  }
  // Tiles of every host, top to bottom: the arrows walk them and show each one's section.
  const all = hosts.value.flatMap((x) => x.tiles.map((tile) => ({ h: x, tile })))
  const at = all.findIndex((x) => x.h.key === h.key && x.tile.section.id === t.section.id)
  const to = e.key === 'Home' ? 0 : e.key === 'End' ? all.length - 1 : Math.min(all.length - 1, Math.max(0, at + (e.key === 'ArrowUp' ? -1 : 1)))
  const next = all[to]!
  pick(next.h, next.tile.section.id)
  void focusTile(next.h.key, next.tile.section.id)
}

// ---- drag ----
const drag = ref<{ kind: 'row' | 'folder' | 'section'; key: string; host: string; name: string } | null>(null)
type Mark = 'line' | 'below' | 'fill'
const over = ref<{ host: string; id: string; mark: Mark } | null>(null)
function startDrag(e: DragEvent, h: HostView, kind: 'row' | 'folder' | 'section', key: string, name: string): void {
  e.stopPropagation()
  drag.value = { kind, key, host: h.key, name }
  e.dataTransfer?.setData('text/plain', name)
  if (e.dataTransfer) e.dataTransfer.effectAllowed = 'move'
}
function endDrag(): void {
  drag.value = null
  over.value = null
}
interface Drop {
  mark: Mark
  run: (l: SideLayout) => void
  said?: string
}
/** What a drop on a tile would do: a row or folder goes into that section, a tile moves. */
function dropOnTile(h: HostView, t: Tile, below: boolean): Drop | null {
  const d = drag.value
  if (!d || d.host !== h.key) return null
  const sec = t.section.id
  if (d.kind === 'section') {
    if (d.key === sec) return null
    // The lower half of a tile means after it, so a tile can go last.
    const all = h.layout.sections
    const before = below ? (all[all.findIndex((s) => s.id === sec) + 1]?.id ?? null) : sec
    if (before === d.key) return null
    return { mark: below ? 'below' : 'line', run: (l) => moveSection(l, d.key, before) }
  }
  const said = `Moved ${d.name} to ${t.section.name}.`
  if (d.kind === 'folder') {
    if (h.layout.folders.find((f) => f.id === d.key)?.section === sec) return null
    return { mark: 'fill', said, run: (l) => moveFolder(l, d.key, sec) }
  }
  const kind = h.kindOf(d.key)
  const at = placeOf(h.layout, d.key, kind)
  if (at.section === sec && !at.folder) return null
  return { mark: 'fill', said, run: (l) => moveRow(l, d.key, sec, null) }
}
/** What a drop of the dragged thing on a line of the list would do; null when it does nothing. */
function dropOn(line: Line): Drop | null {
  const d = drag.value
  if (line.t === 'label' || !d || d.host !== line.h.key || d.kind === 'section') return null
  const h = line.h
  const manual = ordering()
  const l0 = h.layout
  if (line.t === 'empty') {
    if (d.kind === 'folder') return line.folder ? null : { mark: 'fill', run: (l) => moveFolder(l, d.key, line.section) }
    return { mark: 'fill', run: (l) => moveRow(l, d.key, line.section, line.folder) }
  }
  if (line.t === 'folder') {
    const f = line.item.folder
    if (d.kind === 'row') {
      return { mark: 'fill', run: (l) => {
        moveRow(l, d.key, f.section, f.id)
        if (manual) placeBefore(l, h.keys, d.key, null)
      } }
    }
    if (d.key === f.id) return null
    const from = l0.folders.find((x) => x.id === d.key)
    if (!manual && from?.section === f.section) return null
    return { mark: manual ? 'line' : 'fill', run: (l) => {
      moveFolder(l, d.key, f.section)
      if (manual) placeBefore(l, h.keys, `folder:${d.key}`, `folder:${f.id}`)
    } }
  }
  // On a row.
  if (d.kind === 'row') {
    if (d.key === line.id) return null
    const kind = h.kindOf(d.key)
    const at = placeOf(l0, d.key, kind)
    if (!manual && at.section === line.section && at.folder === line.folder) return null
    return { mark: manual ? 'line' : 'fill', run: (l) => {
      moveRow(l, d.key, line.section, line.folder)
      if (manual) placeBefore(l, h.keys, d.key, line.id)
    } }
  }
  // A folder on a loose row: into that row's section, and before it in Manual.
  if (line.folder) return null
  const from = l0.folders.find((x) => x.id === d.key)
  if (!manual && from?.section === line.section) return null
  return { mark: manual ? 'line' : 'fill', run: (l) => {
    moveFolder(l, d.key, line.section)
    if (manual) placeBefore(l, h.keys, `folder:${d.key}`, line.id)
  } }
}
/** Over the lower half of the element under the pointer. */
function lowerHalf(e: DragEvent): boolean {
  const box = (e.currentTarget as HTMLElement).getBoundingClientRect()
  return e.clientY > box.top + box.height / 2
}
function accept(e: DragEvent, host: string, id: string, act: Drop | null): void {
  if (!act) return
  e.preventDefault()
  e.stopPropagation()
  if (e.dataTransfer) e.dataTransfer.dropEffect = 'move'
  over.value = { host, id, mark: act.mark }
}
const hover = (e: DragEvent, line: Line): void => accept(e, line.h.key, line.id, dropOn(line))
const hoverTile = (e: DragEvent, h: HostView, t: Tile): void => accept(e, h.key, `tile:${t.section.id}`, dropOnTile(h, t, lowerHalf(e)))
function leave(host: string, id: string): void {
  if (over.value?.host === host && over.value.id === id) over.value = null
}
function drop(line: Line): void {
  const act = dropOn(line)
  if (act) change(line.h, act.run, act.said)
  endDrag()
}
function dropTile(e: DragEvent, h: HostView, t: Tile): void {
  const act = dropOnTile(h, t, lowerHalf(e))
  if (act) change(h, act.run, act.said)
  endDrag()
}
const marked = (host: string, id: string, mark: Mark): boolean => over.value?.host === host && over.value.id === id && over.value.mark === mark

// ---- right-click menus ----
async function open(r: Row, then?: () => void): Promise<void> {
  await openRow(r)
  then?.()
}
function moveMenu(line: Extract<Line, { t: 'row' }>): MenuEntry {
  const r = line.row
  const h = line.h
  return {
    label: 'Move to',
    id: 'move-to',
    children: [
      ...h.layout.sections.flatMap((s): MenuEntry[] => [
        { label: s.name, id: `move-section-${s.name}`, checked: line.section === s.id && !line.folder, run: () => moveRowTo(h, r, s.id, null) },
        ...h.layout.folders
          .filter((f) => f.section === s.id)
          .map((f): MenuEntry => ({ label: f.name, id: `move-folder-${f.name}`, inset: true, checked: line.folder === f.id, run: () => moveRowTo(h, r, s.id, f.id) })),
      ]),
      SEP,
      { label: 'New folder…', id: 'move-new-folder', run: () => (ask.value = { mode: 'new-folder', host: h.key, section: line.section, firstRow: r.key }) },
      { label: 'New section…', id: 'move-new-section', run: () => newSection(h.key, line.section, r.key) },
    ],
  }
}
/** Move up / Move down, where the order is the owner's. */
function stepMenu(line: Line): MenuEntry[] {
  if (!ordering()) return []
  return [
    { label: 'Move up', id: 'move-up', disabled: !canStep(line, -1), run: () => stepLine(line, -1) },
    { label: 'Move down', id: 'move-down', disabled: !canStep(line, 1), run: () => stepLine(line, 1) },
  ]
}
function rowMenu(line: Extract<Line, { t: 'row' }>): MenuEntry[] {
  const r = line.row
  const steps = stepMenu(line)
  const read = readItem(r.host, r.bot ?? r.group!)
  if (r.group) {
    return [
      { label: 'Open chat', id: 'open', run: () => void open(r) },
      read,
      SEP,
      moveMenu(line),
      ...steps,
      SEP,
      { label: 'Copy name', id: 'copy-name', run: () => copyText(r.name) },
    ]
  }
  return [
    { label: 'Open chat', id: 'open', run: () => void open(r) },
    ...(r.project
      ? [
          { label: 'Overview', id: 'open-overview', run: () => void open(r, () => setView('overview')) },
          { label: 'Source control', id: 'open-source', run: () => void open(r, () => setView('source')) },
        ]
      : []),
    { label: 'Settings', id: 'open-settings', run: () => void open(r, () => openSection(r.project ? 'project' : 'agent')) },
    read,
    SEP,
    moveMenu(line),
    ...steps,
    SEP,
    { label: 'Copy name', id: 'copy-name', run: () => copyText(r.name) },
    ...(r.project ? [{ label: 'Copy folder path', id: 'copy-path', run: () => copyText(r.project!.path) }] : []),
    SEP,
    { label: r.project ? 'Remove project…' : 'Delete agent…', id: 'remove', danger: true, run: () => void open(r, () => openSection('danger')) },
  ]
}
/** "Mark as read" while a chat has replies the owner has not seen, else "Mark as unread". */
function readItem(host: HostConn, x: Bot | Group): MenuEntry {
  const chatId = 'chat_id' in x ? x.chat_id : x.id
  return x.unread
    ? { label: 'Mark as read', id: 'mark-read', run: () => void markRead(host, chatId) }
    : { label: 'Mark as unread', id: 'mark-unread', run: () => void markUnread(host, chatId) }
}
function folderMenu(line: Extract<Line, { t: 'folder' }>): MenuEntry[] {
  const f = line.item.folder
  const h = line.h
  const host = h.key
  return [
    { label: 'Rename…', id: 'folder-rename', run: () => (ask.value = { mode: 'rename-folder', host, folder: f }) },
    {
      label: 'Move to section',
      id: 'folder-move',
      children: h.layout.sections.map((s) => ({
        label: s.name, id: `folder-to-${s.name}`, checked: s.id === f.section,
        run: () => change(h, (l) => moveFolder(l, f.id, s.id), s.id !== f.section ? `Moved ${f.name} to ${s.name}.` : undefined),
      })),
    },
    ...stepMenu(line),
    SEP,
    { label: 'New folder…', id: 'folder-new', run: () => (ask.value = { mode: 'new-folder', host, section: f.section }) },
    SEP,
    { label: 'Delete folder…', id: 'folder-delete', danger: true, run: () => (ask.value = { mode: 'delete-folder', host, folder: f, rows: line.item.rows.length }) },
  ]
}
function sectionMenu(h: HostView, t: Tile): MenuEntry[] {
  const s = t.section
  const host = h.key
  const folders = h.layout.folders.filter((f) => f.section === s.id).length
  return [
    { label: 'Edit…', id: 'section-edit', run: () => (ask.value = { mode: 'rename-section', host, section: s }) },
    { label: 'New folder…', id: 'section-new-folder', run: () => (ask.value = { mode: 'new-folder', host, section: s.id }) },
    { label: 'New section…', id: 'section-new', run: () => newSection(host, s.id) },
    SEP,
    { label: 'Move up', id: 'move-up', disabled: !canStepTile(h, t, -1), run: () => stepTile(h, t, -1) },
    { label: 'Move down', id: 'move-down', disabled: !canStepTile(h, t, 1), run: () => stepTile(h, t, 1) },
    SEP,
    {
      label: 'Delete section…', id: 'section-delete', danger: true, disabled: h.layout.sections.length < 2,
      run: () => (ask.value = { mode: 'delete-section', host, section: s, folders, rows: t.node.count, groups: t.groups }),
    },
  ]
}
const listMenu = computed<MenuEntry[]>(() => [
  { label: 'New project', id: 'new-project', run: () => (app.projectOpen = true) },
  { label: 'New agent', id: 'new-bot', run: () => (app.createOpen = true) },
  ...(groupable.value ? [{ label: 'New group', id: 'new-group', run: () => (app.groupOpen = true) }] : []),
  SEP,
  { label: 'New folder…', id: 'new-folder', run: () => newFolderHere() },
  { label: 'New section…', id: 'new-section', run: () => newSection() },
  SEP,
  sortMenu(setSideSort),
])

// ---- the edge that resizes the column ----
function startResize(e: PointerEvent): void {
  const from = e.clientX
  const width = sidebarWidth.value
  const handle = e.currentTarget as HTMLElement
  handle.setPointerCapture(e.pointerId)
  const move = (m: PointerEvent): void => setSidebarWidth(width + m.clientX - from)
  const stop = (): void => {
    handle.removeEventListener('pointermove', move)
    handle.removeEventListener('pointerup', stop)
    handle.removeEventListener('pointercancel', stop)
  }
  handle.addEventListener('pointermove', move)
  handle.addEventListener('pointerup', stop)
  handle.addEventListener('pointercancel', stop)
}
function nudge(e: KeyboardEvent): void {
  if (e.key === 'ArrowLeft') setSidebarWidth(sidebarWidth.value - 16)
  else if (e.key === 'ArrowRight') setSidebarWidth(sidebarWidth.value + 16)
}

const ROW = 'flex h-[52px] min-w-0 flex-1 items-center gap-2.5 rounded-xl px-2 text-left'
const MENU_ITEM = 'flex h-8 cursor-default items-center gap-2 rounded-lg px-2.5 outline-none data-[highlighted]:bg-accent'
const MENU_BOX = 'no-drag z-50 w-44 rounded-xl border border-border bg-popover p-1 text-[13px] outline-none'
/** The Support Bosun dialog, opened from the heart at the bottom. */
const supportOpen = ref(false)
const bosunShell = window.bosunShell
const ICON_BUTTON = 'grid size-8 shrink-0 place-items-center rounded-lg text-muted-foreground outline-none hover:bg-accent hover:text-foreground data-[state=open]:bg-accent'
</script>

<template>
  <aside class="relative flex shrink-0 border-r border-border bg-sidebar" :style="{ width: `${sidebarWidth + (app.rail ? RAIL : 0)}px` }" data-testid="sidebar">
    <div
      class="no-drag absolute inset-y-0 -right-[3px] z-10 w-[6px] cursor-col-resize hover:bg-border focus-visible:bg-ring" role="separator" aria-orientation="vertical" aria-label="Resize sidebar"
      :aria-valuenow="sidebarWidth" :aria-valuemin="SIDEBAR_MIN" :aria-valuemax="SIDEBAR_MAX" tabindex="0" data-testid="sidebar-resize" @pointerdown.prevent="startResize" @keydown="nudge" />

    <!-- The sections rail: a tile a section, the one on screen lit; + makes another. -->
    <div v-if="app.rail" class="flex shrink-0 flex-col" :style="{ width: `${RAIL}px` }" data-testid="section-rail" @dragend="endDrag">
      <div class="drag lights h-11 shrink-0" />
      <!-- The divider starts below the title bar: the window buttons sit across it. -->
      <div ref="rail" class="scroll flex min-h-0 flex-1 flex-col items-center gap-1 border-r border-border px-2 pt-1 pb-2">
        <div role="tablist" aria-orientation="vertical" aria-label="Sections" class="flex w-full flex-col items-center gap-1">
        <template v-for="h in hosts" :key="h.key">
          <div v-if="many" class="mt-1 flex w-full items-center justify-center gap-1 text-[10px] text-faint-foreground" :title="h.host.state === 'open' ? 'Online' : 'Offline'" aria-hidden="true" data-testid="rail-host">
            <span class="truncate">{{ h.tag }}</span>
            <i class="size-1 shrink-0 rounded-full" :class="h.host.state === 'open' ? 'bg-success' : 'bg-faint-foreground'" />
          </div>
            <RowMenu v-for="t in h.tiles" :key="t.section.id" :items="sectionMenu(h, t)">
              <button
                type="button" role="tab" :aria-label="tileLabel(h, t)" :aria-selected="here?.key === h.key && h.active === t.section.id" :tabindex="here?.key === h.key && h.active === t.section.id ? 0 : -1"
                aria-controls="side-list" draggable="true" data-testid="section-tile" :data-section="t.section.name" :data-tile="t.section.id" :data-tile-host="h.key"
                :data-active="here?.key === h.key && h.active === t.section.id" :data-needs="t.node.needs > 0" :data-unread="t.node.unread > 0"
                :title="tileLabel(h, t)"
                class="relative flex h-[54px] w-full flex-col items-center justify-center gap-1 rounded-xl outline-none focus-visible:ring-2 focus-visible:ring-ring"
                :class="[
                  here?.key === h.key && h.active === t.section.id ? 'bg-accent text-foreground' : 'text-muted-foreground hover:bg-secondary hover:text-foreground',
                  marked(h.key, `tile:${t.section.id}`, 'fill') && 'bg-accent text-foreground ring-1 ring-input',
                  drag?.kind === 'section' && drag.key === t.section.id && 'opacity-50',
                ]"
                @click="pick(h, t.section.id)" @keydown="tileKey($event, h, t)" @contextmenu.stop
                @dragstart="startDrag($event, h, 'section', t.section.id, t.section.name)" @dragover="hoverTile($event, h, t)" @dragleave="leave(h.key, `tile:${t.section.id}`)"
                @drop.prevent.stop="dropTile($event, h, t)">
                <i v-if="marked(h.key, `tile:${t.section.id}`, 'line')" class="pointer-events-none absolute inset-x-2 -top-[3px] h-0.5 rounded-full bg-foreground" />
                <i v-if="marked(h.key, `tile:${t.section.id}`, 'below')" class="pointer-events-none absolute inset-x-2 -bottom-[3px] h-0.5 rounded-full bg-foreground" />
                <span class="relative">
                  <component :is="sectionIcon(t.section)" :size="18" :stroke-width="1.75" />
                  <!-- Something in another section has a reply the owner has not read. -->
                  <i
                    v-if="t.node.unread && !(here?.key === h.key && h.active === t.section.id)"
                    class="absolute -top-0.5 -left-1 size-2 rounded-full bg-unread ring-2 ring-sidebar" data-testid="tile-unread" />
                </span>
                <span class="max-w-full truncate px-0.5 text-[11px] leading-[13px]">{{ t.section.name }}</span>
                <!-- What needs the owner, in amber; else how many it holds. -->
                <span
                  v-if="t.node.needs" class="absolute top-1 right-1 h-4 min-w-4 rounded-full bg-warning/15 px-1 text-center text-[10px] leading-4 font-medium text-warning tabular-nums"
                  data-testid="tile-needs">{{ t.node.needs }}</span>
                <span
                  v-else-if="t.node.count" class="absolute top-1 right-1 h-4 min-w-4 rounded-full bg-secondary px-1 text-center text-[10px] leading-4 text-muted-foreground tabular-nums"
                  data-testid="tile-count">{{ t.node.count }}</span>
              </button>
            </RowMenu>
        </template>
        </div>
        <button
          type="button" class="mt-1 grid h-11 w-full shrink-0 place-items-center rounded-xl border border-dashed border-input text-muted-foreground outline-none hover:border-ring hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring"
          aria-label="New section" title="New section" data-testid="rail-new" @click="newSection()">
          <Plus :size="16" :stroke-width="1.75" />
        </button>
      </div>
    </div>

    <div class="flex min-w-0 flex-1 flex-col">
      <div class="drag lights h-11 shrink-0" />
      <!-- The main bot: always here, above the search and the list. -->
      <div v-if="mains.length" class="px-2 pb-2" data-testid="main-rows">
        <RowMenu v-for="m in mains" :key="m.host.key" :items="mainMenu(m)">
          <button
            type="button" data-testid="main-row" class="w-full" :data-host="m.host.info?.tag" :data-started="!!m.bot" :data-needs="!!m.bot && needsYou(m.host, m.bot)" :data-unread="!!m.bot && showsUnread(m.host, m.bot)"
            :class="[ROW, m.bot && app.sel?.host === m.host.key && app.sel.botId === m.bot.id ? 'bg-accent' : 'hover:bg-secondary']" @contextmenu.stop @click="openMain(m)">
            <BotFace
              :state="!m.bot ? 'idle' : needsYou(m.host, m.bot) ? 'confused' : faceForStatus(m.bot.status)" :still="!m.bot" :color="m.bot?.colour ?? MAIN_BOT.colour" :image="avatarOf(m.bot)" :size="36"
              :class="!m.bot && 'opacity-60'" />
            <span class="min-w-0 flex-1">
              <span class="flex items-center gap-2">
                <span class="truncate" :class="m.bot && showsUnread(m.host, m.bot) ? 'font-semibold' : 'font-medium'">{{ m.bot?.name ?? MAIN_BOT.name }}</span>
                <span v-if="app.hosts.length > 1" class="truncate text-xs text-faint-foreground">{{ m.host.info?.tag ?? m.host.key }}</span>
                <span v-if="m.bot && mainCount(m)" class="ml-auto shrink-0 rounded-full bg-warning/15 px-1.5 text-xs text-warning tabular-nums" data-testid="main-needs-badge" :title="`${mainCount(m)} need you`">{{ mainCount(m) }}</span>
                <i v-else-if="m.bot && needsYou(m.host, m.bot)" class="ml-auto size-2 shrink-0 rounded-full bg-warning" data-testid="main-needs-dot" title="Needs you" />
                <template v-else-if="m.bot">
                  <span class="ml-auto shrink-0 text-xs" :class="showsUnread(m.host, m.bot) ? 'text-foreground' : 'text-faint-foreground'">{{ shortTime(m.bot.last_message_at) }}</span>
                  <i v-if="showsUnread(m.host, m.bot)" class="size-2 shrink-0 rounded-full bg-unread" data-testid="unread-dot" :title="unreadTitle(m.bot.unread)" />
                </template>
                <span v-else class="ml-auto shrink-0 rounded-md border border-input px-1.5 text-xs leading-5 text-muted-foreground">Start</span>
              </span>
              <span
                class="block truncate text-[13px] leading-[18px]"
                :class="(m.bot && needsYou(m.host, m.bot)) || (!m.bot && mainError[m.host.key]) ? 'text-warning' : m.bot && showsUnread(m.host, m.bot) ? 'text-foreground' : 'text-muted-foreground'"
                data-testid="main-line">{{ mainLine(m) }}</span>
            </span>
          </button>
        </RowMenu>
      </div>
      <div class="flex items-center gap-1 px-3 pb-2">
        <label class="flex h-8 min-w-0 flex-1 items-center gap-2 rounded-lg bg-secondary px-2.5 text-muted-foreground focus-within:text-foreground">
          <Search :size="14" :stroke-width="1.75" class="shrink-0" />
          <input v-model="filter" placeholder="Search all sections" aria-label="Search projects and agents in every section" data-testid="side-search" class="selectable min-w-0 flex-1 border-0 bg-transparent outline-none placeholder:text-faint-foreground" />
        </label>
        <DropdownMenuRoot>
          <DropdownMenuTrigger data-testid="sort-menu" :class="ICON_BUTTON" aria-label="Sort" title="Sort">
            <ArrowUpDown :size="15" :stroke-width="1.75" />
          </DropdownMenuTrigger>
          <DropdownMenuPortal>
            <DropdownMenuContent align="end" :side-offset="4" :class="MENU_BOX">
              <div class="px-2.5 pt-1.5 pb-1 text-xs text-faint-foreground">Sort by</div>
              <DropdownMenuItem v-for="s in SORTS" :key="s.id" :class="MENU_ITEM" :data-sort="s.id" @select="setSideSort(s.id)">
                <span class="flex-1">{{ s.label }}</span>
                <Check v-if="app.sideSort === s.id" :size="14" class="text-muted-foreground" />
              </DropdownMenuItem>
            </DropdownMenuContent>
          </DropdownMenuPortal>
        </DropdownMenuRoot>
      </div>

      <!-- The section on screen: its name picks another (the way in while the rail is hidden); + makes things in it. -->
      <RowMenu v-if="here && hereTile && !query" :items="sectionMenu(here, hereTile)">
        <div class="flex h-9 shrink-0 items-center gap-1 px-3" data-testid="section-head" :data-section="hereTile.section.name" @contextmenu.stop>
          <h2 class="flex min-w-0 flex-1">
            <DropdownMenuRoot>
              <DropdownMenuTrigger
                class="-ml-1.5 flex h-8 min-w-0 items-center gap-2 rounded-lg px-1.5 outline-none hover:bg-secondary focus-visible:ring-2 focus-visible:ring-ring data-[state=open]:bg-accent"
                data-testid="section-switch" :aria-label="`Section: ${hereTile.section.name}. Pick another`">
                <component :is="sectionIcon(hereTile.section)" :size="16" :stroke-width="1.75" class="shrink-0 text-muted-foreground" />
                <span class="truncate text-[15px] font-medium">{{ hereTile.section.name }}</span>
                <span v-if="many" class="truncate text-xs text-faint-foreground">{{ here.tag }}</span>
                <ChevronDown :size="14" class="shrink-0 text-faint-foreground" />
              </DropdownMenuTrigger>
              <DropdownMenuPortal>
                <DropdownMenuContent align="start" :side-offset="4" :class="[MENU_BOX, 'w-56']">
                  <template v-for="h in hosts" :key="h.key">
                    <div v-if="many" class="px-2.5 pt-1.5 pb-1 text-xs text-faint-foreground">{{ h.tag }}</div>
                    <DropdownMenuItem v-for="t in h.tiles" :key="t.section.id" :class="MENU_ITEM" data-testid="switch-section" :data-section="t.section.name" @select="pick(h, t.section.id)">
                      <component :is="sectionIcon(t.section)" :size="15" :stroke-width="1.75" class="shrink-0 text-muted-foreground" />
                      <span class="flex-1 truncate">{{ t.section.name }}</span>
                      <i v-if="t.node.needs" class="size-2 shrink-0 rounded-full bg-warning" />
                      <i v-else-if="t.node.unread" class="size-2 shrink-0 rounded-full bg-unread" />
                      <span v-else class="text-xs text-faint-foreground tabular-nums">{{ t.node.count || '' }}</span>
                      <Check v-if="here.key === h.key && h.active === t.section.id" :size="14" class="text-muted-foreground" />
                    </DropdownMenuItem>
                  </template>
                  <DropdownMenuSeparator class="mx-1 my-1 h-px bg-border" />
                  <DropdownMenuItem :class="MENU_ITEM" @select="newSection()">New section…</DropdownMenuItem>
                  <DropdownMenuItem :class="MENU_ITEM" data-testid="switch-rail" @select="toggleRail()">{{ app.rail ? 'Hide' : 'Show' }} sections rail</DropdownMenuItem>
                </DropdownMenuContent>
              </DropdownMenuPortal>
            </DropdownMenuRoot>
          </h2>
          <DropdownMenuRoot>
            <DropdownMenuTrigger data-testid="new-menu" :class="ICON_BUTTON" :aria-label="`New in ${hereTile.section.name}`" :title="`New in ${hereTile.section.name}`">
              <Plus :size="16" :stroke-width="1.75" />
            </DropdownMenuTrigger>
            <DropdownMenuPortal>
              <DropdownMenuContent align="end" :side-offset="4" :class="MENU_BOX">
                <DropdownMenuItem :class="MENU_ITEM" data-testid="new-project" @select="app.projectOpen = true">New project</DropdownMenuItem>
                <DropdownMenuItem :class="MENU_ITEM" data-testid="new-bot" @select="app.createOpen = true">New agent</DropdownMenuItem>
                <DropdownMenuItem v-if="groupable" :class="MENU_ITEM" data-testid="new-group" @select="app.groupOpen = true">New group</DropdownMenuItem>
                <DropdownMenuSeparator class="mx-1 my-1 h-px bg-border" />
                <DropdownMenuItem :class="MENU_ITEM" data-testid="new-folder" @select="newFolderHere()">New folder…</DropdownMenuItem>
                <DropdownMenuItem :class="MENU_ITEM" data-testid="new-section" @select="newSection()">New section…</DropdownMenuItem>
              </DropdownMenuContent>
            </DropdownMenuPortal>
          </DropdownMenuRoot>
        </div>
      </RowMenu>

      <RowMenu :items="listMenu">
        <nav
          id="side-list" class="scroll min-h-0 flex-1 px-2 pb-2" :role="query || !app.rail ? undefined : 'tabpanel'" :aria-label="query ? 'Search results' : hereTile?.section.name" data-testid="sidebar-list"
          :data-section="query ? undefined : hereTile?.section.name" @dragend="endDrag">
          <template v-for="line in lines" :key="line.id">
            <!-- While searching: which section (and host) the matches below are in. -->
            <h3 v-if="line.t === 'label'" class="flex h-7 items-center gap-1.5 px-2 pt-2 text-xs font-medium text-muted-foreground first:pt-0" data-testid="search-section" :data-section="line.section.name">
              <component :is="sectionIcon(line.section)" :size="12" :stroke-width="1.75" class="shrink-0" />
              <span class="truncate">{{ line.section.name }}</span>
              <span v-if="many" class="truncate font-normal text-faint-foreground">· {{ line.h.tag }}</span>
            </h3>

            <!-- A folder: its name, how many it holds, and whether something in it needs the owner. -->
            <RowMenu v-else-if="line.t === 'folder'" :items="folderMenu(line)">
              <div
                class="relative mt-0.5 flex h-8 items-center rounded-lg text-muted-foreground" :class="[marked(line.h.key, line.id, 'fill') ? 'bg-accent text-foreground' : 'hover:bg-secondary hover:text-foreground', drag?.kind === 'folder' && drag.key === line.item.folder.id && 'opacity-50']"
                draggable="true" data-testid="folder-row" :data-folder="line.item.folder.name" :data-open="line.open" @contextmenu.stop
                @dragstart="startDrag($event, line.h, 'folder', line.item.folder.id, line.item.folder.name)" @dragover="hover($event, line)" @dragleave="leave(line.h.key, line.id)" @drop.prevent.stop="drop(line)">
                <i v-if="marked(line.h.key, line.id, 'line')" class="pointer-events-none absolute inset-x-2 -top-px h-0.5 rounded-full bg-foreground" />
                <button
                  type="button" class="flex h-full min-w-0 flex-1 items-center gap-2 rounded-lg px-2 text-left outline-none focus-visible:ring-2 focus-visible:ring-ring" :aria-expanded="line.open"
                  data-testid="folder-toggle" @click="toggleFolded(line.fold)" @keydown="nudgeLine($event, line)">
                  <ChevronRight :size="13" class="shrink-0 transition-transform duration-150" :class="line.open && 'rotate-90'" />
                  <component :is="line.open ? FolderOpen : Folder" :size="15" :stroke-width="1.75" class="shrink-0" />
                  <span class="truncate text-[13px] font-medium">{{ line.item.folder.name }}</span>
                  <span class="shrink-0 text-xs text-faint-foreground tabular-nums">{{ line.item.rows.length }}</span>
                  <i v-if="line.item.needs && !line.open" class="ml-auto size-2 shrink-0 rounded-full bg-warning" data-testid="folder-needs" :title="`${line.item.needs} ${line.item.needs === 1 ? 'needs' : 'need'} you`" />
                  <i v-else-if="line.item.unread && !line.open" class="ml-auto size-2 shrink-0 rounded-full bg-unread" data-testid="folder-unread" :title="`${line.item.unread} with unread replies`" />
                </button>
              </div>
            </RowMenu>

            <!-- Nothing here yet. While something is carried it is a place to drop. -->
            <div
              v-else-if="line.t === 'empty' && line.folder" class="ml-3 flex h-8 items-center rounded-lg border border-dashed pl-[34px] text-[13px]"
              :class="!drag ? 'border-transparent text-faint-foreground' : marked(line.h.key, line.id, 'fill') ? 'border-foreground text-foreground' : 'border-input text-muted-foreground'"
              data-testid="folder-empty" @dragover="hover($event, line)" @dragleave="leave(line.h.key, line.id)" @drop.prevent.stop="drop(line)">
              {{ drag ? 'Drop here' : 'Empty. Drag an agent or project here.' }}
            </div>
            <div
              v-else-if="line.t === 'empty'" class="mt-1 rounded-xl border border-dashed px-3 py-6 text-center text-[13px] leading-[18px]"
              :class="!drag ? 'border-input text-muted-foreground' : marked(line.h.key, line.id, 'fill') ? 'border-foreground text-foreground' : 'border-ring text-muted-foreground'"
              data-testid="section-empty" @dragover="hover($event, line)" @dragleave="leave(line.h.key, line.id)" @drop.prevent.stop="drop(line)">
              <template v-if="drag">Drop here</template>
              <template v-else>
                Nothing in {{ hereTile?.section.name }} yet.<br />
                <span class="text-faint-foreground">{{ app.rail ? 'Use + above, or drag an agent onto its tile.' : 'Use + above, or “Move to” on an agent.' }}</span>
              </template>
            </div>

            <template v-else>
              <RowMenu :items="rowMenu(line)">
                <div
                  class="relative flex items-center rounded-xl" :class="[selected(line.row) ? 'bg-accent' : 'hover:bg-secondary', line.folder && 'ml-3', drag?.kind === 'row' && drag.key === line.id && 'opacity-50']"
                  draggable="true" data-testid="side-row" :data-key="line.id" :data-needs="line.row.needs" :data-unread="!!line.row.unread" @contextmenu.stop
                  @dragstart="startDrag($event, line.h, 'row', line.id, line.row.name)" @dragover="hover($event, line)" @dragleave="leave(line.h.key, line.id)" @drop.prevent.stop="drop(line)">
                  <!-- Manual sort: the line says where the row will land. -->
                  <i v-if="marked(line.h.key, line.id, 'line')" class="pointer-events-none absolute inset-x-2 -top-px h-0.5 rounded-full bg-foreground" />
                  <button
                    v-if="line.row.group" type="button" data-testid="group-row" :data-group="line.row.name" :class="[ROW, marked(line.h.key, line.id, 'fill') && 'bg-accent']"
                    @click="openRow(line.row)" @keydown="nudgeLine($event, line)">
                    <!-- Group chats: the faces of the first members, stacked. -->
                    <span class="relative size-9 shrink-0">
                      <BotFace
                        v-for="(m, n) in line.row.host.bots.filter((x) => line.row.group!.bot_ids.includes(x.id)).slice(0, 2)" :key="m.id" state="idle" still :color="m.colour" :image="avatarOf(m)" :size="24"
                        class="absolute" :class="n ? 'right-0 bottom-0' : 'top-0 left-0'" />
                    </span>
                    <span class="min-w-0 flex-1">
                      <span class="flex items-baseline gap-2">
                        <span class="truncate" :class="line.row.unread ? 'font-semibold' : 'font-medium'">{{ line.row.name }}</span>
                        <span v-if="mixed" class="shrink-0 text-xs text-faint-foreground" data-testid="row-host">{{ line.row.host.info?.tag ?? line.row.host.key }}</span>
                        <span class="ml-auto shrink-0 text-xs" :class="line.row.unread ? 'text-foreground' : 'text-faint-foreground'">{{ shortTime(line.row.group.last_message_at) }}</span>
                        <i v-if="line.row.unread" class="size-2 shrink-0 self-center rounded-full bg-unread" data-testid="unread-dot" :title="unreadTitle(line.row.group.unread)" />
                      </span>
                      <span class="block truncate text-[13px] leading-[18px]" :class="line.row.unread ? 'text-foreground' : 'text-muted-foreground'">{{ sub(line.row) }}</span>
                    </span>
                  </button>
                  <button
                    v-else type="button" :data-testid="line.row.project ? 'project-row' : 'bot-row'" :data-project="line.row.project?.name" :data-bot="line.row.bot!.name"
                    :class="[ROW, marked(line.h.key, line.id, 'fill') && 'bg-accent']" @click="openRow(line.row)" @keydown="nudgeLine($event, line)">
                    <BotFace :state="line.row.needs ? 'confused' : faceForStatus(line.row.bot!.status)" :color="line.row.bot!.colour" :image="avatarOf(line.row.bot)" :size="36" />
                    <span class="min-w-0 flex-1">
                      <span class="flex items-center gap-2">
                        <span class="truncate" :class="line.row.unread ? 'font-semibold' : 'font-medium'">{{ line.row.name }}</span>
                        <span v-if="mixed" class="shrink-0 text-xs text-faint-foreground" data-testid="row-host">{{ line.row.host.info?.tag ?? line.row.host.key }}</span>
                        <span v-if="line.row.count" class="ml-auto shrink-0 rounded-full bg-warning/15 px-1.5 text-xs text-warning tabular-nums" data-testid="needs-badge" :title="`${line.row.count} need you`">{{ line.row.count }}</span>
                        <i v-else-if="line.row.needs" class="ml-auto size-2 shrink-0 rounded-full bg-warning" data-testid="needs-dot" title="Needs you" />
                        <span v-else-if="line.row.next" class="ml-auto shrink-0 text-xs text-faint-foreground" data-testid="next-run" title="Next run">{{ untilTime(line.row.next) }}</span>
                        <span v-else class="ml-auto shrink-0 text-xs" :class="line.row.unread ? 'text-foreground' : 'text-faint-foreground'">{{ shortTime(line.row.bot!.last_message_at) }}</span>
                        <i v-if="line.row.unread && !line.row.needs" class="size-2 shrink-0 rounded-full bg-unread" data-testid="unread-dot" :title="unreadTitle(line.row.bot!.unread)" />
                      </span>
                      <span class="block truncate text-[13px] leading-[18px]" :class="line.row.needs ? 'text-warning' : line.row.unread ? 'text-foreground' : 'text-muted-foreground'" data-testid="row-line">{{ sub(line.row) }}</span>
                    </span>
                  </button>
                  <button
                    v-if="line.row.workers.length" type="button" class="mr-1 grid size-6 shrink-0 place-items-center rounded-md text-muted-foreground hover:bg-accent hover:text-foreground"
                    :aria-expanded="!app.folded.includes(line.row.project!.id)" :aria-label="`Workers of ${line.row.name}`" data-testid="project-fold" @click="toggleFolded(line.row.project!.id)">
                    <ChevronRight :size="14" class="transition-transform duration-150" :class="!app.folded.includes(line.row.project!.id) && 'rotate-90'" />
                  </button>
                </div>
              </RowMenu>
              <!-- Live workers sit under their project. -->
              <template v-if="line.row.project && !app.folded.includes(line.row.project.id)">
                <RowMenu v-for="w in line.row.workers" :key="w.id" :items="workerMenu(line.row.host, w)">
                  <button
                    type="button" data-testid="worker-row" :title="w.branch" :data-status="w.status" :class="line.folder ? 'pl-[66px]' : 'pl-[54px]'"
                    class="flex h-7 w-full items-center gap-2 rounded-lg pr-2 text-left text-[13px] text-muted-foreground hover:bg-secondary hover:text-foreground"
                    @contextmenu.stop @click="openRow(line.row).then(() => openWorker(w.id))">
                    <i class="size-1.5 shrink-0 rounded-full" :class="w.status === 'waiting' ? 'bg-warning' : 'bg-success'" />
                    <span class="truncate">{{ w.name }}</span>
                    <span v-if="w.status === 'waiting'" class="ml-auto shrink-0 text-xs text-warning">Needs you</span>
                  </button>
                </RowMenu>
              </template>
            </template>
          </template>
          <p v-if="query && !shown" class="px-2 py-3 text-[13px] text-muted-foreground" data-testid="no-match">Nothing matches.</p>
          <p v-if="app.sideNote" class="px-2 py-2 text-[13px] text-destructive" role="alert" data-testid="side-note">{{ app.sideNote }}</p>
          <p class="sr-only" aria-live="polite">{{ announce }}</p>
        </nav>
      </RowMenu>
      <UpdateNotice />
      <div class="flex h-11 shrink-0 items-center px-3">
        <button
          type="button" data-testid="rail-toggle" :class="ICON_BUTTON" :aria-label="app.rail ? 'Hide sections' : 'Show sections'" :aria-pressed="app.rail"
          :title="`${app.rail ? 'Hide' : 'Show'} sections (${keys('⌘⇧S')})`" @click="toggleRail()">
          <component :is="app.rail ? PanelLeftClose : PanelLeftOpen" :size="16" :stroke-width="1.75" />
        </button>
        <button type="button" data-testid="open-settings" :class="ICON_BUTTON" aria-label="Settings" :title="`Settings (${keys('⌘,')})`" @click="app.settingsOpen = true">
          <Settings :size="16" :stroke-width="1.75" />
        </button>
        <button type="button" data-testid="open-usage" :class="ICON_BUTTON" aria-label="Usage" title="Usage" @click="app.usageOpen = true">
          <ChartNoAxesColumn :size="16" :stroke-width="1.75" />
        </button>
        <button type="button" data-testid="open-feedback" :class="ICON_BUTTON" aria-label="Send feedback" title="Send feedback" @click="void bosunShell.openExternal(FEEDBACK_URL)">
          <MessageSquare :size="16" :stroke-width="1.75" />
        </button>
        <button type="button" data-testid="open-support" :class="ICON_BUTTON" aria-label="Support Bosun" title="Support Bosun" @click="supportOpen = true">
          <Heart :size="16" :stroke-width="1.75" />
        </button>
        <button
          type="button" data-testid="beta-tag" title="Bosun is in beta: expect rough edges. Version and updates are in Settings."
          class="ml-auto rounded-md border border-border px-1.5 py-0.5 text-[11px] leading-4 font-medium text-muted-foreground hover:text-foreground"
          @click="((app.settingsTab = 'general'), (app.settingsOpen = true))">
          Beta
        </button>
      </div>
    </div>
    <SideDialog v-model:ask="ask" />
    <SupportDialog v-model:open="supportOpen" />
  </aside>
</template>
