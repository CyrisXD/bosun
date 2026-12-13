<script setup lang="ts">
// The left column: the main bot pinned at the top, then per host the owner's folders, projects
// (each with its manager), bots, automations and groups. Folders, their order and the sort belong
// to this desktop only.
import type { Bot, Group, Project, Worker } from '@bosun/client'
import { BotFace, faceForStatus } from '@bosun/ui'
import { ArrowUpDown, ChartNoAxesColumn, Check, ChevronRight, Folder, FolderOpen, Monitor, Plus, Search, Settings, Smartphone } from 'lucide-vue-next'
import { DropdownMenuContent, DropdownMenuItem, DropdownMenuPortal, DropdownMenuRoot, DropdownMenuSeparator, DropdownMenuTrigger } from 'reka-ui'
import { computed, ref } from 'vue'
import { shortTime, untilTime } from '@bosun/ui/lib/time'
import { type MenuEntry, SEP, copyText, folderMenu, openSection, sortMenu, workerMenu } from '../lib/menu'
import { SORTS, type SideFolder, type Sortable, rowKey, sortFolders, sortRows } from '../lib/side'
import {
  type HostConn, RUNNING, MAIN_BOT, SIDEBAR_MAX, SIDEBAR_MIN, app, moveSideRow, needsLine, needsYou, openWorker, orderSideFolder, orderSideRow, selectBot, selectGroup, setSideSort, setSidebarWidth, setView,
  toggleFolded,
  sidebarWidth, startMain,
} from '../store'
import FolderDialog, { type FolderAsk } from './FolderDialog.vue'
import RowMenu from './RowMenu.vue'

interface Row extends Sortable {
  host: HostConn
  bot: Bot
  project: Project | null
  kind: 'project' | 'bot' | 'automation'
  folder: string | null
  /** Items that wait for the owner. */
  count: number
  workers: Worker[]
  next: number | null
}
interface Block {
  id: string
  label: string
  folder: SideFolder | null
  rows: Row[]
  open: boolean
  /** How many of its rows need the owner. */
  needs: number
}

const filter = ref('')
const hosts = computed(() => {
  const q = filter.value.trim().toLowerCase()
  const match = (name: string): boolean => !q || name.toLowerCase().includes(q)
  const { sort, order, place } = app.side
  return app.hosts.map((host) => {
    const rows: Row[] = host.bots.flatMap((bot) => {
      // The main bot has its own place at the top.
      if (bot.kind === 'main') return []
      const project = (bot.project_id && host.projects.find((p) => p.id === bot.project_id)) || null
      if (bot.project_id && !project) return []
      if (!(match(bot.name) || (project && match(project.name)))) return []
      const key = rowKey(host.key, bot.id)
      const next = host.routines.filter((r) => r.bot_id === bot.id && r.active && r.next_run_at).map((r) => r.next_run_at!)
      return [{
        key, host, bot, project,
        kind: project ? 'project' : bot.kind === 'automation' ? 'automation' : 'bot',
        name: project?.name ?? bot.name,
        at: bot.last_message_at ?? bot.created_at,
        needs: needsYou(host, bot),
        busy: bot.status !== 'idle' && bot.status !== 'waiting',
        folder: place[key] ?? null,
        count: host.items.filter((i) => i.bot_id === bot.id && i.status === 'needs_you').length,
        workers: project ? host.workers.filter((w) => w.bot_id === bot.id && RUNNING.includes(w.status)) : [],
        next: bot.kind === 'automation' && next.length ? Math.min(...next) : null,
      } satisfies Row]
    })
    // Projects come in the host's order, bots newest first, as before there were sorts.
    const projectOrder = new Map(host.projects.map((p, i) => [p.id, i]))
    rows.sort((a, b) => (a.project && b.project ? projectOrder.get(a.project.id)! - projectOrder.get(b.project.id)! : b.at - a.at))
    const sorted = (list: Row[]): Row[] => sortRows(list, sort, order)
    const folders = sortFolders(
      app.side.folders.filter((f) => f.host === host.key).map((folder) => ({ folder, rows: sorted(rows.filter((r) => r.folder === folder.id)) })),
      sort,
    )
    const loose = rows.filter((r) => !r.folder || !folders.some((f) => f.folder.id === r.folder))
    const blocks: Block[] = [
      ...folders
        .filter((f) => !q || f.rows.length)
        .map((f) => ({ id: `folder:${f.folder.id}`, label: f.folder.name, folder: f.folder, rows: f.rows, open: !!q || !app.folded.includes(`folder:${f.folder.id}`), needs: f.rows.filter((r) => r.needs).length })),
      ...(['project', 'bot', 'automation'] as const)
        .map((kind) => ({ id: `section:${kind}`, label: { project: 'Projects', bot: 'Bots', automation: 'Automations' }[kind], folder: null, rows: sorted(loose.filter((r) => r.kind === kind)), open: true, needs: 0 }))
        .filter((s) => s.rows.length),
    ]
    return { host, blocks, chats: host.groups.filter((c) => match(c.name)), keys: blocks.flatMap((b) => b.rows.map((r) => r.key)) }
  })
})
const shown = computed(() => hosts.value.reduce((n, h) => n + h.blocks.length + h.chats.length, 0))
const groupable = computed(() => app.hosts.some((h) => h.bots.filter((b) => b.kind !== 'main').length > 1))
const selected = (r: Row): boolean => app.sel?.host === r.host.key && app.sel.botId === r.bot.id
const sub = (r: Row): string => (r.needs ? needsLine(r.host, r.bot) : r.bot.last_message || 'No messages yet')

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

// ---- folders ----
const ask = ref<FolderAsk | null>(null)
const firstHost = (): string => app.sel?.host ?? app.hosts[0]?.key ?? 'local'
const newFolder = (host: string, firstRow?: string): void => void (ask.value = { mode: 'new', host, firstRow })

// ---- right-click menus ----
async function open(r: Row, then?: () => void): Promise<void> {
  await selectBot(r.host.key, r.bot.id)
  then?.()
}
function rowMenu(r: Row): MenuEntry[] {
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
    folderMenu(r.host.key, r.key, (first) => newFolder(r.host.key, first)),
    SEP,
    { label: 'Copy name', id: 'copy-name', run: () => copyText(r.name) },
    ...(r.project ? [{ label: 'Copy folder path', id: 'copy-path', run: () => copyText(r.project!.path) }] : []),
    SEP,
    { label: r.project ? 'Remove project…' : 'Delete bot…', id: 'remove', danger: true, run: () => void open(r, () => openSection('danger')) },
  ]
}
function folderMenuOf(f: SideFolder, rows: number): MenuEntry[] {
  return [
    { label: 'Rename…', id: 'folder-rename', run: () => (ask.value = { mode: 'rename', host: f.host, folder: f }) },
    { label: 'New folder…', id: 'folder-new', run: () => newFolder(f.host) },
    SEP,
    { label: 'Delete folder…', id: 'folder-delete', danger: true, run: () => (ask.value = { mode: 'delete', host: f.host, folder: f, rows }) },
  ]
}
function groupMenu(host: HostConn, c: Group): MenuEntry[] {
  return [
    { label: 'Open chat', id: 'open', run: () => void selectGroup(host.key, c.id) },
    { label: 'Copy name', id: 'copy-name', run: () => copyText(c.name) },
  ]
}
const listMenu = computed<MenuEntry[]>(() => [
  { label: 'New project', id: 'new-project', run: () => (app.projectOpen = true) },
  { label: 'New bot', id: 'new-bot', run: () => (app.createOpen = true) },
  ...(groupable.value ? [{ label: 'New group', id: 'new-group', run: () => (app.groupOpen = true) }] : []),
  { label: 'New folder…', id: 'new-folder', run: () => newFolder(firstHost()) },
  SEP,
  sortMenu(setSideSort),
])

// ---- drag: a row into or out of a folder in any sort; rows and folders into place in Manual ----
const drag = ref<{ kind: 'row' | 'folder'; id: string; host: string } | null>(null)
const over = ref('')
function startDrag(e: DragEvent, kind: 'row' | 'folder', id: string, host: string, label: string): void {
  drag.value = { kind, id, host }
  e.dataTransfer?.setData('text/plain', label)
  if (e.dataTransfer) e.dataTransfer.effectAllowed = 'move'
}
function endDrag(): void {
  drag.value = null
  over.value = ''
}
/** Can what is being dragged go on this target. */
function takes(target: string, host: string, self?: string): boolean {
  const d = drag.value
  if (!d || d.host !== host || d.id === self) return false
  if (d.kind === 'folder') return app.side.sort === 'manual' && (target.startsWith('folder:') || target.startsWith('loose:'))
  return true
}
function hover(e: DragEvent, target: string, host: string, self?: string): void {
  if (!takes(target, host, self)) return
  e.preventDefault()
  if (e.dataTransfer) e.dataTransfer.dropEffect = 'move'
  over.value = target
}
function dropOnRow(r: Row, keys: string[]): void {
  const d = drag.value
  if (d?.kind === 'row' && takes(`row:${r.key}`, r.host.key, r.key)) {
    moveSideRow(d.id, r.folder)
    if (ordering()) orderSideRow(keys, d.id, r.key)
  }
  endDrag()
}
function dropOnFolder(f: SideFolder, keys: string[]): void {
  const d = drag.value
  if (d && takes(`folder:${f.id}`, f.host, f.id)) {
    if (d.kind === 'folder') orderSideFolder(d.id, f.id)
    else {
      moveSideRow(d.id, f.id)
      // In Manual it lands at the folder's end.
      if (ordering()) orderSideRow(keys, d.id, null)
    }
  }
  endDrag()
}
/** On a section's label or the "no folder" place: out of its folder. In Manual, also to the end: a row after the rows, a folder after the folders. */
function dropLoose(host: string, keys: string[]): void {
  const d = drag.value
  if (d?.host === host) {
    if (d.kind === 'folder') {
      if (app.side.sort === 'manual') orderSideFolder(d.id, null)
    } else {
      moveSideRow(d.id, null)
      if (ordering()) orderSideRow(keys, d.id, null)
    }
  }
  endDrag()
}
/** Rows are put in place only in Manual, and not while a search hides some of them. */
const ordering = (): boolean => app.side.sort === 'manual' && !filter.value.trim()
/** While a row that sits in a folder is dragged, there is a place to drop it for no folder. */
const draggingOut = (host: string): boolean => drag.value?.kind === 'row' && drag.value.host === host && !!app.side.place[drag.value.id]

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
const LABEL = 'flex h-7 items-center px-2 text-xs text-faint-foreground'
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
              <Check v-if="app.side.sort === s.id" :size="14" class="text-muted-foreground" />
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
            <DropdownMenuItem :class="MENU_ITEM" data-testid="new-folder" @select="newFolder(firstHost())">New folder…</DropdownMenuItem>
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

          <template v-for="b in h.blocks" :key="b.id">
            <!-- A folder: its name, how many it holds, and whether something in it needs the owner. -->
            <RowMenu v-if="b.folder" :items="folderMenuOf(b.folder, b.rows.length)">
              <div
                class="mt-0.5 flex h-8 items-center rounded-lg text-muted-foreground" :class="over === b.id ? 'bg-accent text-foreground' : 'hover:bg-secondary hover:text-foreground'"
                draggable="true" data-testid="folder-row" :data-folder="b.label" :data-open="b.open" @contextmenu.stop
                @dragstart="startDrag($event, 'folder', b.folder.id, h.host.key, b.label)" @dragover="hover($event, b.id, h.host.key, b.folder.id)" @dragleave="over === b.id && (over = '')" @drop.prevent="dropOnFolder(b.folder, h.keys)">
                <button type="button" class="flex h-full min-w-0 flex-1 items-center gap-2 rounded-lg px-2 text-left" :aria-expanded="b.open" data-testid="folder-toggle" @click="toggleFolded(b.id)">
                  <ChevronRight :size="13" class="shrink-0 transition-transform duration-150" :class="b.open && 'rotate-90'" />
                  <component :is="b.open ? FolderOpen : Folder" :size="15" :stroke-width="1.75" class="shrink-0" />
                  <span class="truncate text-[13px] font-medium">{{ b.label }}</span>
                  <span class="shrink-0 text-xs text-faint-foreground tabular-nums">{{ b.rows.length }}</span>
                  <i v-if="b.needs && !b.open" class="ml-auto size-2 shrink-0 rounded-full bg-warning" data-testid="folder-needs" :title="`${b.needs} ${b.needs === 1 ? 'needs' : 'need'} you`" />
                </button>
              </div>
            </RowMenu>
            <h2 v-else :class="[LABEL, over === `loose:${h.host.key}:${b.id}` && 'rounded-lg bg-accent text-foreground']" @dragover="hover($event, `loose:${h.host.key}:${b.id}`, h.host.key)" @dragleave="over = ''" @drop.prevent="dropLoose(h.host.key, h.keys)">{{ b.label }}</h2>

            <template v-if="b.open">
              <p v-if="b.folder && !b.rows.length" class="py-1 pl-[34px] text-[13px] text-faint-foreground" data-testid="folder-empty">Empty. Drag a bot or project here.</p>
              <template v-for="r in b.rows" :key="r.key">
                <RowMenu :items="rowMenu(r)">
                  <div
                    class="relative flex items-center rounded-xl" :class="[selected(r) ? 'bg-accent' : 'hover:bg-secondary', b.folder && 'ml-3', drag?.id === r.key && 'opacity-50']"
                    draggable="true" data-testid="side-row" :data-key="r.key" :data-needs="r.needs" @contextmenu.stop
                    @dragstart="startDrag($event, 'row', r.key, h.host.key, r.name)" @dragover="hover($event, `row:${r.key}`, h.host.key, r.key)" @dragleave="over === `row:${r.key}` && (over = '')" @drop.prevent="dropOnRow(r, h.keys)">
                    <!-- Manual sort: the line says where the row will land. -->
                    <i v-if="over === `row:${r.key}` && app.side.sort === 'manual'" class="pointer-events-none absolute inset-x-2 -top-px h-0.5 rounded-full bg-foreground" />
                    <button
                      type="button" :data-testid="r.project ? 'project-row' : 'bot-row'" :data-project="r.project?.name" :data-bot="r.bot.name" :class="[ROW, over === `row:${r.key}` && app.side.sort !== 'manual' && 'bg-accent']"
                      @click="selectBot(h.host.key, r.bot.id)">
                      <BotFace :state="r.needs ? 'confused' : faceForStatus(r.bot.status)" :color="r.bot.colour" :size="36" />
                      <span class="min-w-0 flex-1">
                        <span class="flex items-center gap-2">
                          <span class="truncate font-medium">{{ r.name }}</span>
                          <span v-if="r.count" class="ml-auto shrink-0 rounded-full bg-warning/15 px-1.5 text-xs text-warning tabular-nums" data-testid="needs-badge" :title="`${r.count} need you`">{{ r.count }}</span>
                          <i v-else-if="r.needs" class="ml-auto size-2 shrink-0 rounded-full bg-warning" data-testid="needs-dot" title="Needs you" />
                          <span v-else-if="r.next" class="ml-auto shrink-0 text-xs text-faint-foreground" data-testid="next-run" title="Next run">{{ untilTime(r.next) }}</span>
                          <span v-else class="ml-auto shrink-0 text-xs text-faint-foreground">{{ shortTime(r.bot.last_message_at) }}</span>
                        </span>
                        <span class="block truncate text-[13px] leading-[18px]" :class="r.needs ? 'text-warning' : 'text-muted-foreground'" data-testid="row-line">{{ sub(r) }}</span>
                      </span>
                    </button>
                    <button
                      v-if="r.workers.length" type="button" class="mr-1 grid size-6 shrink-0 place-items-center rounded-md text-muted-foreground hover:bg-accent hover:text-foreground"
                      :aria-expanded="!app.folded.includes(r.project!.id)" :aria-label="`Workers of ${r.name}`" data-testid="project-fold" @click="toggleFolded(r.project!.id)">
                      <ChevronRight :size="14" class="transition-transform duration-150" :class="!app.folded.includes(r.project!.id) && 'rotate-90'" />
                    </button>
                  </div>
                </RowMenu>
                <!-- Live workers sit under their project. -->
                <template v-if="r.project && !app.folded.includes(r.project.id)">
                  <RowMenu v-for="w in r.workers" :key="w.id" :items="workerMenu(h.host, w)">
                    <button
                      type="button" data-testid="worker-row" :title="w.branch" :data-status="w.status" :class="b.folder ? 'pl-[66px]' : 'pl-[54px]'"
                      class="flex h-7 w-full items-center gap-2 rounded-lg pr-2 text-left text-[13px] text-muted-foreground hover:bg-secondary hover:text-foreground"
                      @contextmenu.stop @click="selectBot(h.host.key, r.bot.id).then(() => openWorker(w.id))">
                      <i class="size-1.5 shrink-0 rounded-full" :class="w.status === 'waiting' ? 'bg-warning' : 'bg-success'" />
                      <span class="truncate">{{ w.name }}</span>
                      <span v-if="w.status === 'waiting'" class="ml-auto shrink-0 text-xs text-warning">Needs you</span>
                    </button>
                  </RowMenu>
                </template>
              </template>
            </template>
          </template>

          <div
            v-if="draggingOut(h.host.key)" class="mt-1 grid h-9 place-items-center rounded-lg border border-dashed text-[13px]" :class="over === `out:${h.host.key}` ? 'border-foreground text-foreground' : 'border-input text-muted-foreground'"
            data-testid="drop-loose" @dragover="hover($event, `out:${h.host.key}`, h.host.key)" @dragleave="over = ''" @drop.prevent="dropLoose(h.host.key, h.keys)">
            Drop here for no folder
          </div>

          <template v-if="h.chats.length">
            <h2 :class="LABEL">Groups</h2>
            <!-- Group chats: the faces of the first members, stacked. -->
            <RowMenu v-for="c in h.chats" :key="c.id" :items="groupMenu(h.host, c)">
              <button
                type="button" data-testid="group-row" :data-group="c.name" class="w-full" @contextmenu.stop
                :class="[ROW, app.sel?.host === h.host.key && app.sel.groupId === c.id ? 'bg-accent' : 'hover:bg-secondary']" @click="selectGroup(h.host.key, c.id)">
                <span class="relative size-9 shrink-0">
                  <BotFace
                    v-for="(m, n) in h.host.bots.filter((x) => c.bot_ids.includes(x.id)).slice(0, 2)" :key="m.id" state="idle" still :color="m.colour" :size="24"
                    class="absolute" :class="n ? 'right-0 bottom-0' : 'top-0 left-0'" />
                </span>
                <span class="min-w-0 flex-1">
                  <span class="flex items-baseline gap-2">
                    <span class="truncate font-medium">{{ c.name }}</span>
                    <span class="ml-auto shrink-0 text-xs text-faint-foreground">{{ shortTime(c.last_message_at) }}</span>
                  </span>
                  <span class="block truncate text-[13px] leading-[18px] text-muted-foreground">{{ c.last_message || `${c.bot_ids.length} bots` }}</span>
                </span>
              </button>
            </RowMenu>
          </template>
        </section>
        <p v-if="filter.trim() && !shown" class="px-2 py-3 text-[13px] text-muted-foreground" data-testid="no-match">Nothing matches.</p>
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
    <FolderDialog v-model:ask="ask" />
  </aside>
</template>
