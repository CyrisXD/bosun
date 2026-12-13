<script setup lang="ts">
// The left column: the main bot pinned at the top, then per host the owner's sections, in each
// its folders and rows (projects with their manager, bots, automations, groups). Sections,
// folders and places are kept on the host; the sort and what is folded belong to this desktop.
import type { Bot, Group, Project, SideLayout, Worker } from '@bosun/client'
import { BotFace, faceForStatus } from '@bosun/ui'
import { ArrowUpDown, ChartNoAxesColumn, Check, ChevronRight, Folder, FolderOpen, Monitor, Plus, Search, Settings, Smartphone } from 'lucide-vue-next'
import { DropdownMenuContent, DropdownMenuItem, DropdownMenuPortal, DropdownMenuRoot, DropdownMenuSeparator, DropdownMenuTrigger } from 'reka-ui'
import { computed, ref } from 'vue'
import { shortTime, untilTime } from '@bosun/ui/lib/time'
import { type MenuEntry, SEP, copyText, openSection, sortMenu, workerMenu } from '../lib/menu'
import {
  SORTS, type SideEntry, type SideItem, type SideNode, moveFolder, moveRow, moveSection, placeBefore, placeOf, sideTree, startingLayout,
} from '../lib/side'
import {
  type HostConn, RUNNING, MAIN_BOT, SIDEBAR_MAX, SIDEBAR_MIN, app, editSide, needsLine, needsYou, openWorker, selectBot, selectGroup, setSideSort, setSidebarWidth, setView,
  toggleFolded,
  sidebarWidth, startMain,
} from '../store'
import RowMenu from './RowMenu.vue'
import SideDialog, { type SideAsk } from './SideDialog.vue'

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
/** One line of the list as drawn, top to bottom. */
type Line =
  | { t: 'section'; id: string; fold: string; node: SideNode<Row>; open: boolean; first: boolean; index: number; total: number; groups: number }
  | { t: 'folder'; id: string; fold: string; item: FolderItem; section: string; open: boolean; siblings: string[] }
  | { t: 'row'; id: string; row: Row; section: string; folder: string | null; siblings: string[] }
  | { t: 'empty'; id: string; section: string; folder: string | null }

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
    at: group.last_message_at ?? group.created_at, needs: false, busy: false, count: 0, workers: [], next: null,
  }))
  return [...bots, ...groups]
}

const layoutOf = (host: HostConn): SideLayout => host.side ?? startingLayout()

const hosts = computed(() => {
  const q = query.value
  return app.hosts.map((host) => {
    const layout = layoutOf(host)
    const tree = sideTree(layout, rowsOf(host, q), app.sideSort)
    // What each section holds whatever the search, for the delete dialog.
    const full = q ? sideTree(layout, rowsOf(host, ''), app.sideSort) : tree
    const lines: Line[] = []
    /** Everything in the order it is drawn, for placing a dragged thing in Manual. */
    const keys: string[] = []
    tree.forEach((node, index) => {
      // Until the owner arranges anything, an empty section is not drawn, as before sections.
      if (!node.count && (q || layout.rev === 0)) return
      // Folds are per host: every host starts with sections of the same ids.
      const fold = `${host.key}:section:${node.section.id}`
      const open = !!q || !isFolded(fold)
      const all = full[index]!
      const groups = all.items.reduce((n, it) => n + (it.type === 'row' ? Number(it.row.kind === 'group') : it.rows.filter((r) => r.kind === 'group').length), 0)
      lines.push({ t: 'section', id: `section:${node.section.id}`, fold, node, open, first: !lines.length, index, total: all.count, groups })
      const siblings = node.items.map((i) => i.key)
      keys.push(...siblings.flatMap((k) => [k, ...((node.items.find((i) => i.key === k) as FolderItem | undefined)?.rows?.map((r) => r.key) ?? [])]))
      if (!open) return
      for (const item of node.items) {
        if (item.type === 'row') {
          lines.push({ t: 'row', id: item.key, row: item.row, section: node.section.id, folder: null, siblings })
          continue
        }
        if (q && !item.rows.length) continue
        const ffold = `${host.key}:${item.key}`
        const fopen = !!q || !isFolded(ffold)
        lines.push({ t: 'folder', id: item.key, fold: ffold, item, section: node.section.id, open: fopen, siblings })
        if (!fopen) continue
        const inside = item.rows.map((r) => r.key)
        for (const row of item.rows) lines.push({ t: 'row', id: row.key, row, section: node.section.id, folder: item.folder.id, siblings: inside })
        if (!item.rows.length) lines.push({ t: 'empty', id: `empty:${item.key}`, section: node.section.id, folder: item.folder.id })
      }
      if (!node.items.length) lines.push({ t: 'empty', id: `empty:${node.section.id}`, section: node.section.id, folder: null })
    })
    return { host, layout, lines, keys }
  })
})
type HostView = (typeof hosts.value)[number]
const shown = computed(() => hosts.value.reduce((n, h) => n + h.lines.filter((l) => l.t === 'row').length, 0))
const groupable = computed(() => app.hosts.some((h) => h.bots.filter((b) => b.kind !== 'main').length > 1))
const selected = (r: Row): boolean => app.sel?.host === r.host.key && (r.bot ? app.sel.botId === r.bot.id : app.sel.groupId === r.group?.id)
const sub = (r: Row): string => (r.bot ? (r.needs ? needsLine(r.host, r.bot) : r.bot.last_message || 'No messages yet') : r.group!.last_message || `${r.group!.bot_ids.length} bots`)
const openRow = (r: Row): Promise<void> => (r.bot ? selectBot(r.host.key, r.bot.id) : selectGroup(r.host.key, r.group!.id))

// ---- the main bot: one a host, pinned above everything. It is made the first time it is opened. ----
const mains = computed(() =>
  app.hosts.map((host) => ({ host, bot: host.bots.find((b) => b.kind === 'main') ?? null })).filter((m) => m.bot || m.host.state === 'open'),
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
  if (!bot) return [{ label: 'Start the main bot', id: 'main-start', run: () => void openMain(m) }]
  const go = (then?: () => void): void => void selectBot(m.host.key, bot.id).then(then)
  return [
    { label: 'Open chat', id: 'open', run: () => go() },
    { label: 'Settings', id: 'open-settings', run: () => go(() => openSection('profile')) },
    SEP,
    { label: 'Copy name', id: 'copy-name', run: () => copyText(bot.name) },
    SEP,
    { label: 'Delete bot…', id: 'remove', danger: true, run: () => go(() => openSection('danger')) },
  ]
}

// ---- sections and folders: made, renamed and deleted in a dialog ----
const ask = ref<SideAsk | null>(null)
/** The host a new section or folder goes to from the top menus: the one on screen. */
const hereHost = (): HostView | undefined => hosts.value.find((h) => h.host.key === app.sel?.host) ?? hosts.value[0]
function newSection(host?: string, after?: string, firstRow?: string): void {
  const h = host ?? hereHost()?.host.key
  if (h) ask.value = { mode: 'new-section', host: h, after, firstRow }
}
/** A new folder from the top menus goes in the section of what is on screen, else the first. */
function newFolderHere(): void {
  const h = hereHost()
  if (!h) return
  const sel = app.sel
  const key = sel?.botId ? `bot:${sel.botId}` : sel?.groupId ? `group:${sel.groupId}` : ''
  const line = h.lines.find((l): l is Extract<Line, { t: 'row' }> => l.t === 'row' && l.id === key)
  ask.value = { mode: 'new-folder', host: h.host.key, section: line?.section ?? h.layout.sections[0]!.id }
}

// ---- moving: drag, the "Move to" menu and Alt+↑/↓ all end here ----
/** Rows and folders keep the owner's order only in Manual, and not while a search hides some. */
const ordering = (): boolean => app.sideSort === 'manual' && !query.value
const announce = ref('')
function change(h: HostView, what: (l: SideLayout) => void, said?: string): void {
  void editSide(h.host.key, what)
  if (said) announce.value = said
}
function moveRowTo(h: HostView, key: string, section: string, folder: string | null): void {
  change(h, (l) => {
    moveRow(l, key, section, folder)
    if (ordering()) placeBefore(l, h.keys, key, null)
  })
}
/** Alt+↑/↓: a section moves among sections; in Manual a row or folder moves among its neighbours. */
function nudgeLine(e: KeyboardEvent, h: HostView, line: Line): void {
  if (!e.altKey || (e.key !== 'ArrowUp' && e.key !== 'ArrowDown')) return
  e.preventDefault()
  if (line.t !== 'section' && !ordering()) {
    announce.value = query.value ? 'Clear the search to move it.' : 'Rows and folders move with Alt+↑ and Alt+↓ in the Manual sort.'
    return
  }
  stepLine(h, line, e.key === 'ArrowUp' ? -1 : 1)
}
function canStep(h: HostView, line: Line, by: -1 | 1): boolean {
  if (line.t === 'section') {
    const at = h.layout.sections.findIndex((s) => s.id === line.node.section.id)
    return at + by >= 0 && at + by < h.layout.sections.length
  }
  if (line.t === 'empty' || !ordering()) return false
  const at = line.siblings.indexOf(line.id)
  return at + by >= 0 && at + by < line.siblings.length
}
function stepLine(h: HostView, line: Line, by: -1 | 1): void {
  if (!canStep(h, line, by)) return
  const where = by < 0 ? 'up' : 'down'
  if (line.t === 'section') {
    const all = h.layout.sections
    const at = all.findIndex((s) => s.id === line.node.section.id)
    const before = by < 0 ? all[at - 1]!.id : (all[at + 2]?.id ?? null)
    change(h, (l) => moveSection(l, line.node.section.id, before), `Moved ${line.node.section.name} ${where}.`)
  } else if (line.t !== 'empty') {
    const at = line.siblings.indexOf(line.id)
    const before = by < 0 ? line.siblings[at - 1]! : (line.siblings[at + 2] ?? afterLast(h, line.siblings))
    const name = line.t === 'row' ? line.row.name : line.item.folder.name
    change(h, (l) => placeBefore(l, h.keys, line.id, before), `Moved ${name} ${where}.`)
  }
}
/** What comes right after a run of siblings in the whole list, so "down" from the last one stays put. */
function afterLast(h: HostView, siblings: string[]): string | null {
  const last = h.keys.indexOf(siblings[siblings.length - 1]!)
  return h.keys.slice(last + 1).find((k) => !siblings.includes(k)) ?? null
}

// ---- drag ----
const drag = ref<{ kind: 'row' | 'folder' | 'section'; key: string; host: string } | null>(null)
type Mark = 'line' | 'below' | 'fill'
const over = ref<{ host: string; id: string; mark: Mark } | null>(null)
function startDrag(e: DragEvent, h: HostView, line: Line, label: string): void {
  e.stopPropagation()
  const kind = line.t === 'row' ? 'row' : line.t === 'folder' ? 'folder' : 'section'
  const key = line.t === 'section' ? line.node.section.id : line.t === 'folder' ? line.item.folder.id : line.id
  drag.value = { kind, key, host: h.host.key }
  e.dataTransfer?.setData('text/plain', label)
  if (e.dataTransfer) e.dataTransfer.effectAllowed = 'move'
}
function endDrag(): void {
  drag.value = null
  over.value = null
}
/** What a drop of the dragged thing on `line` would do, and how the line shows it; null when it does nothing. */
function dropOn(h: HostView, line: Line, below = false): { mark: Mark; run: (l: SideLayout) => void } | null {
  const d = drag.value
  if (!d || d.host !== h.host.key) return null
  const manual = ordering()
  const l0 = h.layout
  if (line.t === 'section') {
    const sec = line.node.section.id
    if (d.kind === 'section') {
      if (d.key === sec) return null
      // The lower half of a header means after it, so a section can go last.
      const all = l0.sections
      const before = below ? (all[all.findIndex((s) => s.id === sec) + 1]?.id ?? null) : sec
      if (before === d.key) return null
      return { mark: below ? 'below' : 'line', run: (l) => moveSection(l, d.key, before) }
    }
    if (d.kind === 'folder') {
      return { mark: 'fill', run: (l) => {
        moveFolder(l, d.key, sec)
        if (manual) placeBefore(l, h.keys, `folder:${d.key}`, null)
      } }
    }
    return { mark: 'fill', run: (l) => {
      moveRow(l, d.key, sec, null)
      if (manual) placeBefore(l, h.keys, d.key, null)
    } }
  }
  if (d.kind === 'section') return null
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
    const kind = (d.key.startsWith('group:') ? 'group' : 'bot') as 'group' | 'bot'
    const here = placeOf(l0, d.key, kind)
    if (!manual && here.section === line.section && here.folder === line.folder && l0.places.some((p) => p.key === d.key)) return null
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
function hover(e: DragEvent, h: HostView, line: Line): void {
  const act = dropOn(h, line, lowerHalf(e))
  if (!act) return
  e.preventDefault()
  e.stopPropagation()
  if (e.dataTransfer) e.dataTransfer.dropEffect = 'move'
  over.value = { host: h.host.key, id: line.id, mark: act.mark }
}
function leave(h: HostView, line: Line): void {
  if (over.value?.host === h.host.key && over.value.id === line.id) over.value = null
}
function drop(e: DragEvent, h: HostView, line: Line): void {
  const act = dropOn(h, line, lowerHalf(e))
  if (act) change(h, act.run)
  endDrag()
}
const marked = (h: HostView, line: Line, mark: Mark): boolean => over.value?.host === h.host.key && over.value.id === line.id && over.value.mark === mark

// ---- right-click menus ----
async function open(r: Row, then?: () => void): Promise<void> {
  await openRow(r)
  then?.()
}
function moveMenu(h: HostView, line: Extract<Line, { t: 'row' }>): MenuEntry {
  const r = line.row
  return {
    label: 'Move to',
    id: 'move-to',
    children: [
      ...h.layout.sections.flatMap((s): MenuEntry[] => [
        { label: s.name, id: `move-section-${s.name}`, checked: line.section === s.id && !line.folder, run: () => moveRowTo(h, r.key, s.id, null) },
        ...h.layout.folders
          .filter((f) => f.section === s.id)
          .map((f): MenuEntry => ({ label: f.name, id: `move-folder-${f.name}`, inset: true, checked: line.folder === f.id, run: () => moveRowTo(h, r.key, s.id, f.id) })),
      ]),
      SEP,
      { label: 'New folder…', id: 'move-new-folder', run: () => (ask.value = { mode: 'new-folder', host: h.host.key, section: line.section, firstRow: r.key }) },
      { label: 'New section…', id: 'move-new-section', run: () => newSection(h.host.key, line.section, r.key) },
    ],
  }
}
/** Move up / Move down, where the order is the owner's. */
function stepMenu(h: HostView, line: Line): MenuEntry[] {
  if (line.t !== 'section' && !ordering()) return []
  return [
    { label: 'Move up', id: 'move-up', disabled: !canStep(h, line, -1), run: () => stepLine(h, line, -1) },
    { label: 'Move down', id: 'move-down', disabled: !canStep(h, line, 1), run: () => stepLine(h, line, 1) },
  ]
}
function rowMenu(h: HostView, line: Extract<Line, { t: 'row' }>): MenuEntry[] {
  const r = line.row
  const steps = stepMenu(h, line)
  if (r.group) {
    return [
      { label: 'Open chat', id: 'open', run: () => void open(r) },
      SEP,
      moveMenu(h, line),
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
    { label: 'Settings', id: 'open-settings', run: () => void open(r, () => openSection(r.project ? 'project' : 'profile')) },
    SEP,
    moveMenu(h, line),
    ...steps,
    SEP,
    { label: 'Copy name', id: 'copy-name', run: () => copyText(r.name) },
    ...(r.project ? [{ label: 'Copy folder path', id: 'copy-path', run: () => copyText(r.project!.path) }] : []),
    SEP,
    { label: r.project ? 'Remove project…' : 'Delete bot…', id: 'remove', danger: true, run: () => void open(r, () => openSection('danger')) },
  ]
}
function folderMenu(h: HostView, line: Extract<Line, { t: 'folder' }>): MenuEntry[] {
  const f = line.item.folder
  const host = h.host.key
  return [
    { label: 'Rename…', id: 'folder-rename', run: () => (ask.value = { mode: 'rename-folder', host, folder: f }) },
    {
      label: 'Move to section',
      id: 'folder-move',
      children: h.layout.sections.map((s) => ({ label: s.name, id: `folder-to-${s.name}`, checked: s.id === f.section, run: () => change(h, (l) => moveFolder(l, f.id, s.id)) })),
    },
    ...stepMenu(h, line),
    SEP,
    { label: 'New folder…', id: 'folder-new', run: () => (ask.value = { mode: 'new-folder', host, section: f.section }) },
    SEP,
    { label: 'Delete folder…', id: 'folder-delete', danger: true, run: () => (ask.value = { mode: 'delete-folder', host, folder: f, rows: line.item.rows.length }) },
  ]
}
function sectionMenu(h: HostView, line: Extract<Line, { t: 'section' }>): MenuEntry[] {
  const s = line.node.section
  const host = h.host.key
  const folders = h.layout.folders.filter((f) => f.section === s.id).length
  return [
    { label: 'Rename…', id: 'section-rename', run: () => (ask.value = { mode: 'rename-section', host, section: s }) },
    { label: 'New folder…', id: 'section-new-folder', run: () => (ask.value = { mode: 'new-folder', host, section: s.id }) },
    { label: 'New section…', id: 'section-new', run: () => newSection(host, s.id) },
    SEP,
    ...stepMenu(h, line),
    SEP,
    {
      label: 'Delete section…', id: 'section-delete', danger: true, disabled: h.layout.sections.length < 2,
      run: () => (ask.value = { mode: 'delete-section', host, section: s, folders, rows: line.total, groups: line.groups }),
    },
  ]
}
const listMenu = computed<MenuEntry[]>(() => [
  { label: 'New project', id: 'new-project', run: () => (app.projectOpen = true) },
  { label: 'New bot', id: 'new-bot', run: () => (app.createOpen = true) },
  ...(groupable.value ? [{ label: 'New group', id: 'new-group', run: () => (app.groupOpen = true) }] : []),
  { label: 'New section…', id: 'new-section', run: () => newSection() },
  { label: 'New folder…', id: 'new-folder', run: () => newFolderHere() },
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
const ICON_BUTTON = 'grid size-8 shrink-0 place-items-center rounded-lg text-muted-foreground outline-none hover:bg-accent hover:text-foreground data-[state=open]:bg-accent'
</script>

<template>
  <aside class="relative flex shrink-0 flex-col border-r border-border bg-sidebar" :style="{ width: `${sidebarWidth}px` }" data-testid="sidebar">
    <div
      class="no-drag absolute inset-y-0 -right-[3px] z-10 w-[6px] cursor-col-resize hover:bg-border focus-visible:bg-ring" role="separator" aria-orientation="vertical" aria-label="Resize sidebar"
      :aria-valuenow="sidebarWidth" :aria-valuemin="SIDEBAR_MIN" :aria-valuemax="SIDEBAR_MAX" tabindex="0" data-testid="sidebar-resize" @pointerdown.prevent="startResize" @keydown="nudge" />
    <div class="drag h-11 shrink-0" />
    <!-- The main bot: always here, above the search and the list. -->
    <div v-if="mains.length" class="px-2 pb-2" data-testid="main-rows">
      <RowMenu v-for="m in mains" :key="m.host.key" :items="mainMenu(m)">
        <button
          type="button" data-testid="main-row" class="w-full" :data-host="m.host.info?.tag" :data-started="!!m.bot" :data-needs="!!m.bot && needsYou(m.host, m.bot)"
          :class="[ROW, m.bot && app.sel?.host === m.host.key && app.sel.botId === m.bot.id ? 'bg-accent' : 'hover:bg-secondary']" @contextmenu.stop @click="openMain(m)">
          <BotFace
            :state="!m.bot ? 'idle' : needsYou(m.host, m.bot) ? 'confused' : faceForStatus(m.bot.status)" :still="!m.bot" :color="m.bot?.colour ?? MAIN_BOT.colour" :size="36"
            :class="!m.bot && 'opacity-60'" />
          <span class="min-w-0 flex-1">
            <span class="flex items-center gap-2">
              <span class="truncate font-medium">{{ m.bot?.name ?? MAIN_BOT.name }}</span>
              <span v-if="app.hosts.length > 1" class="truncate text-xs text-faint-foreground">{{ m.host.info?.tag ?? m.host.key }}</span>
              <span v-if="m.bot && mainCount(m)" class="ml-auto shrink-0 rounded-full bg-warning/15 px-1.5 text-xs text-warning tabular-nums" data-testid="main-needs-badge" :title="`${mainCount(m)} need you`">{{ mainCount(m) }}</span>
              <i v-else-if="m.bot && needsYou(m.host, m.bot)" class="ml-auto size-2 shrink-0 rounded-full bg-warning" data-testid="main-needs-dot" title="Needs you" />
              <span v-else-if="m.bot" class="ml-auto shrink-0 text-xs text-faint-foreground">{{ shortTime(m.bot.last_message_at) }}</span>
              <span v-else class="ml-auto shrink-0 rounded-md border border-input px-1.5 text-xs leading-5 text-muted-foreground">Start</span>
            </span>
            <span
              class="block truncate text-[13px] leading-[18px]" :class="(m.bot && needsYou(m.host, m.bot)) || (!m.bot && mainError[m.host.key]) ? 'text-warning' : 'text-muted-foreground'"
              data-testid="main-line">{{ mainLine(m) }}</span>
          </span>
        </button>
      </RowMenu>
    </div>
    <div class="flex items-center gap-1 px-3 pb-2">
      <label class="flex h-8 min-w-0 flex-1 items-center gap-2 rounded-lg bg-secondary px-2.5 text-muted-foreground focus-within:text-foreground">
        <Search :size="14" :stroke-width="1.75" class="shrink-0" />
        <input v-model="filter" placeholder="Search" aria-label="Search projects and bots" class="selectable min-w-0 flex-1 border-0 bg-transparent outline-none placeholder:text-faint-foreground" />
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
      <DropdownMenuRoot>
        <DropdownMenuTrigger data-testid="new-menu" :class="ICON_BUTTON" aria-label="New">
          <Plus :size="16" :stroke-width="1.75" />
        </DropdownMenuTrigger>
        <DropdownMenuPortal>
          <DropdownMenuContent align="end" :side-offset="4" :class="MENU_BOX">
            <DropdownMenuItem :class="MENU_ITEM" data-testid="new-project" @select="app.projectOpen = true">New project</DropdownMenuItem>
            <DropdownMenuItem :class="MENU_ITEM" data-testid="new-bot" @select="app.createOpen = true">New bot</DropdownMenuItem>
            <DropdownMenuItem v-if="groupable" :class="MENU_ITEM" data-testid="new-group" @select="app.groupOpen = true">New group</DropdownMenuItem>
            <DropdownMenuSeparator class="mx-1 my-1 h-px bg-border" />
            <DropdownMenuItem :class="MENU_ITEM" data-testid="new-section" @select="newSection()">New section…</DropdownMenuItem>
            <DropdownMenuItem :class="MENU_ITEM" data-testid="new-folder" @select="newFolderHere()">New folder…</DropdownMenuItem>
          </DropdownMenuContent>
        </DropdownMenuPortal>
      </DropdownMenuRoot>
    </div>
    <RowMenu :items="listMenu">
      <nav class="scroll min-h-0 flex-1 px-2 pb-2" aria-label="Projects and bots" data-testid="sidebar-list" @dragend="endDrag">
        <section v-for="h in hosts" :key="h.host.key" :data-host="h.host.info?.tag">
          <!-- With several hosts, a label says where these live; the dot says whether we can reach it. -->
          <div v-if="app.hosts.length > 1" class="flex h-7 items-center gap-1.5 px-2 text-xs font-medium text-muted-foreground" data-testid="host-label">
            <span>{{ h.host.info?.tag ?? h.host.key }}</span>
            <i class="size-1.5 rounded-full" :class="h.host.state === 'open' ? 'bg-success' : 'bg-faint-foreground'" :title="h.host.state === 'open' ? 'Online' : 'Offline'" />
          </div>

          <template v-for="line in h.lines" :key="line.id">
            <!-- A section: the owner's top level. Its name folds it; folded, it says how many and whether one needs the owner. -->
            <RowMenu v-if="line.t === 'section'" :items="sectionMenu(h, line)">
              <div
                class="relative flex h-7 items-center rounded-lg" :class="[!line.first && 'mt-3', marked(h, line, 'fill') && 'bg-accent', drag?.kind === 'section' && drag.key === line.node.section.id && 'opacity-50']"
                draggable="true" data-testid="section-row" :data-section="line.node.section.name" :data-open="line.open" @contextmenu.stop
                @dragstart="startDrag($event, h, line, line.node.section.name)" @dragover="hover($event, h, line)" @dragleave="leave(h, line)" @drop.prevent.stop="drop($event, h, line)">
                <i v-if="marked(h, line, 'line')" class="pointer-events-none absolute inset-x-2 -top-1.5 h-0.5 rounded-full bg-foreground" />
                <i v-if="marked(h, line, 'below')" class="pointer-events-none absolute inset-x-2 -bottom-1.5 h-0.5 rounded-full bg-foreground" />
                <h2 class="flex h-full min-w-0 flex-1">
                <button
                  type="button" class="group flex h-full min-w-0 flex-1 items-center gap-1 rounded-lg px-2 text-left text-xs font-medium text-muted-foreground outline-none hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring"
                  :aria-expanded="line.open" data-testid="section-toggle" :title="query ? undefined : 'Alt+↑ or Alt+↓ moves it'" @click="toggleFolded(line.fold)" @keydown="nudgeLine($event, h, line)">
                  <span class="truncate">{{ line.node.section.name }}</span>
                  <ChevronRight :size="12" class="shrink-0 text-faint-foreground transition-transform duration-150 group-hover:text-muted-foreground" :class="line.open && 'rotate-90'" />
                  <span v-if="!line.open && line.node.count" class="shrink-0 font-normal text-faint-foreground tabular-nums">{{ line.node.count }}</span>
                  <i v-if="!line.open && line.node.needs" class="ml-auto size-2 shrink-0 rounded-full bg-warning" data-testid="section-needs" :title="`${line.node.needs} ${line.node.needs === 1 ? 'needs' : 'need'} you`" />
                </button>
                </h2>
              </div>
            </RowMenu>

            <!-- A folder: its name, how many it holds, and whether something in it needs the owner. -->
            <RowMenu v-else-if="line.t === 'folder'" :items="folderMenu(h, line)">
              <div
                class="relative mt-0.5 flex h-8 items-center rounded-lg text-muted-foreground" :class="[marked(h, line, 'fill') ? 'bg-accent text-foreground' : 'hover:bg-secondary hover:text-foreground', drag?.kind === 'folder' && drag.key === line.item.folder.id && 'opacity-50']"
                draggable="true" data-testid="folder-row" :data-folder="line.item.folder.name" :data-open="line.open" @contextmenu.stop
                @dragstart="startDrag($event, h, line, line.item.folder.name)" @dragover="hover($event, h, line)" @dragleave="leave(h, line)" @drop.prevent.stop="drop($event, h, line)">
                <i v-if="marked(h, line, 'line')" class="pointer-events-none absolute inset-x-2 -top-px h-0.5 rounded-full bg-foreground" />
                <button
                  type="button" class="flex h-full min-w-0 flex-1 items-center gap-2 rounded-lg px-2 text-left outline-none focus-visible:ring-2 focus-visible:ring-ring" :aria-expanded="line.open"
                  data-testid="folder-toggle" @click="toggleFolded(line.fold)" @keydown="nudgeLine($event, h, line)">
                  <ChevronRight :size="13" class="shrink-0 transition-transform duration-150" :class="line.open && 'rotate-90'" />
                  <component :is="line.open ? FolderOpen : Folder" :size="15" :stroke-width="1.75" class="shrink-0" />
                  <span class="truncate text-[13px] font-medium">{{ line.item.folder.name }}</span>
                  <span class="shrink-0 text-xs text-faint-foreground tabular-nums">{{ line.item.rows.length }}</span>
                  <i v-if="line.item.needs && !line.open" class="ml-auto size-2 shrink-0 rounded-full bg-warning" data-testid="folder-needs" :title="`${line.item.needs} ${line.item.needs === 1 ? 'needs' : 'need'} you`" />
                </button>
              </div>
            </RowMenu>

            <!-- Nothing here yet. While something is carried it is a place to drop. -->
            <div
              v-else-if="line.t === 'empty'" class="flex h-8 items-center rounded-lg border border-dashed text-[13px]"
              :class="[line.folder ? 'ml-3 pl-[34px]' : 'pl-2', !drag ? 'border-transparent text-faint-foreground' : marked(h, line, 'fill') ? 'border-foreground text-foreground' : 'border-input text-muted-foreground']"
              :data-testid="line.folder ? 'folder-empty' : 'section-empty'" @dragover="hover($event, h, line)" @dragleave="leave(h, line)" @drop.prevent.stop="drop($event, h, line)">
              {{ drag ? 'Drop here' : line.folder ? 'Empty. Drag a bot or project here.' : 'Empty' }}
            </div>

            <template v-else>
              <RowMenu :items="rowMenu(h, line)">
                <div
                  class="relative flex items-center rounded-xl" :class="[selected(line.row) ? 'bg-accent' : 'hover:bg-secondary', line.folder && 'ml-3', drag?.key === line.id && 'opacity-50']"
                  draggable="true" data-testid="side-row" :data-key="line.id" :data-needs="line.row.needs" @contextmenu.stop
                  @dragstart="startDrag($event, h, line, line.row.name)" @dragover="hover($event, h, line)" @dragleave="leave(h, line)" @drop.prevent.stop="drop($event, h, line)">
                  <!-- Manual sort: the line says where the row will land. -->
                  <i v-if="marked(h, line, 'line')" class="pointer-events-none absolute inset-x-2 -top-px h-0.5 rounded-full bg-foreground" />
                  <button
                    v-if="line.row.group" type="button" data-testid="group-row" :data-group="line.row.name" :class="[ROW, marked(h, line, 'fill') && 'bg-accent']"
                    @click="openRow(line.row)" @keydown="nudgeLine($event, h, line)">
                    <!-- Group chats: the faces of the first members, stacked. -->
                    <span class="relative size-9 shrink-0">
                      <BotFace
                        v-for="(m, n) in h.host.bots.filter((x) => line.row.group!.bot_ids.includes(x.id)).slice(0, 2)" :key="m.id" state="idle" still :color="m.colour" :size="24"
                        class="absolute" :class="n ? 'right-0 bottom-0' : 'top-0 left-0'" />
                    </span>
                    <span class="min-w-0 flex-1">
                      <span class="flex items-baseline gap-2">
                        <span class="truncate font-medium">{{ line.row.name }}</span>
                        <span class="ml-auto shrink-0 text-xs text-faint-foreground">{{ shortTime(line.row.group.last_message_at) }}</span>
                      </span>
                      <span class="block truncate text-[13px] leading-[18px] text-muted-foreground">{{ sub(line.row) }}</span>
                    </span>
                  </button>
                  <button
                    v-else type="button" :data-testid="line.row.project ? 'project-row' : 'bot-row'" :data-project="line.row.project?.name" :data-bot="line.row.bot!.name"
                    :class="[ROW, marked(h, line, 'fill') && 'bg-accent']" @click="openRow(line.row)" @keydown="nudgeLine($event, h, line)">
                    <BotFace :state="line.row.needs ? 'confused' : faceForStatus(line.row.bot!.status)" :color="line.row.bot!.colour" :size="36" />
                    <span class="min-w-0 flex-1">
                      <span class="flex items-center gap-2">
                        <span class="truncate font-medium">{{ line.row.name }}</span>
                        <span v-if="line.row.count" class="ml-auto shrink-0 rounded-full bg-warning/15 px-1.5 text-xs text-warning tabular-nums" data-testid="needs-badge" :title="`${line.row.count} need you`">{{ line.row.count }}</span>
                        <i v-else-if="line.row.needs" class="ml-auto size-2 shrink-0 rounded-full bg-warning" data-testid="needs-dot" title="Needs you" />
                        <span v-else-if="line.row.next" class="ml-auto shrink-0 text-xs text-faint-foreground" data-testid="next-run" title="Next run">{{ untilTime(line.row.next) }}</span>
                        <span v-else class="ml-auto shrink-0 text-xs text-faint-foreground">{{ shortTime(line.row.bot!.last_message_at) }}</span>
                      </span>
                      <span class="block truncate text-[13px] leading-[18px]" :class="line.row.needs ? 'text-warning' : 'text-muted-foreground'" data-testid="row-line">{{ sub(line.row) }}</span>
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
                <RowMenu v-for="w in line.row.workers" :key="w.id" :items="workerMenu(h.host, w)">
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
        </section>
        <p v-if="query && !shown" class="px-2 py-3 text-[13px] text-muted-foreground" data-testid="no-match">Nothing matches.</p>
        <p v-if="app.sideNote" class="px-2 py-2 text-[13px] text-destructive" role="alert" data-testid="side-note">{{ app.sideNote }}</p>
        <p class="sr-only" aria-live="polite">{{ announce }}</p>
      </nav>
    </RowMenu>
    <div class="flex h-11 shrink-0 items-center px-3">
      <button type="button" data-testid="open-settings" :class="ICON_BUTTON" aria-label="Settings" title="Settings (⌘,)" @click="app.settingsOpen = true">
        <Settings :size="16" :stroke-width="1.75" />
      </button>
      <button type="button" data-testid="open-computers" :class="ICON_BUTTON" aria-label="Computers" title="Computers" @click="app.computers = {}">
        <Monitor :size="16" :stroke-width="1.75" />
      </button>
      <button type="button" data-testid="open-devices" :class="ICON_BUTTON" aria-label="Devices" title="Devices (iOS and Android)" @click="app.devicesOpen = true">
        <Smartphone :size="16" :stroke-width="1.75" />
      </button>
      <button type="button" data-testid="open-usage" :class="ICON_BUTTON" aria-label="Usage" title="Usage" @click="app.usageOpen = true">
        <ChartNoAxesColumn :size="16" :stroke-width="1.75" />
      </button>
    </div>
    <SideDialog v-model:ask="ask" />
  </aside>
</template>
