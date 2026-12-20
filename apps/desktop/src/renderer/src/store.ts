// App state. The daemon owns the truth; this is a cache of what the app shows, refreshed when the
// daemon signals a change. Several hosts can be connected at once.
import type { UpdateState } from '../../preload/index'
import { applyChatLook } from './lib/chatLook'
import { keepAvatars } from './lib/avatars'
import { soundIfFinished } from './lib/sounds'
import {
  type Account, type AgentStatus, type AppSettings, type SideLayout, type SideSection, type Attachment, type Bot, BosunClient, type Message, type ChatEvent, type ChatState, chatEvents, type ConnState, type Device, type Group, type HostInfo, type Peer, isOldPairLink,
  type Item, type Loose, type BotCreate, type MentionRef, type Methods, mergeFresh, parsePairLink, type PendingCard, type Project, type ProjectStatus, type Routine, RpcError, type Run, type Sandbox, SIDE_CONFLICT, UNAUTHORIZED, upsertMessage, type VaultEntry, type Worker,
} from '@bosun/client'
import { cardFailed, cardText, pictureUrl } from '@bosun/ui'
import { type Raw, computed, markRaw, reactive, watch, watchEffect } from 'vue'
import { refreshChoices } from './lib/models'
import { sawText, turnDone, turnFailed } from './lib/speed'
import { type LocalSide, type SideKind, type SideSort, allKey, cloneLayout, dropHost, fromLocal, mergeLayouts, moveRow, placeOf, readLocal, startingLayout } from './lib/side'

export type { ChatState }

export interface HostConn {
  /** Stable key in this app (not the daemon's id, which we only know once connected). */
  key: string
  url: string
  token: string
  local: boolean
  client: Raw<BosunClient>
  state: ConnState
  info: HostInfo | null
  bots: Bot[]
  groups: Group[]
  projects: Project[]
  items: Item[]
  routines: Routine[]
  runs: Run[]
  workers: Worker[]
  vault: VaultEntry[]
  computers: Sandbox[]
  accounts: Account[]
  /** The agents on this host: installed, signed in, their sign-ins. */
  agents: AgentStatus[]
  harnesses: string[]
  /** Cards that wait for an answer, oldest first. */
  cards: PendingCard[]
  /** The owner's messages waiting behind a running turn, per chat id, in the order they run. */
  queued: Record<string, string[]>
  /** Clients paired with this host. */
  devices: Device[]
  /** This computer only: the servers its main bot looks after (null until read). */
  peers: Peer[] | null
  /** Settings the daemon keeps for every app (null until read). */
  settings: AppSettings | null
  /** How the owner arranged the bot list (null until read). */
  side: SideLayout | null
}

const PAGE = 80

/** What the right panel shows: one mode at a time, picked by the icons in the chat header. */
export type PanelMode = 'overview' | 'browser' | 'files' | 'source' | 'terminal' | 'computer' | 'device'
/** Older name of the same thing. */
export type MainView = PanelMode
/** Every mode in the order its icon sits (and its ⌘ number counts). */
export const MODES: PanelMode[] = ['overview', 'browser', 'files', 'source', 'terminal', 'computer', 'device']

// Declared before the state below, which reads them as it is made.
const PANEL_DEFAULT = 420
// One width for every mode, so switching modes never moves the chat. Older keys: one width per
// tab, then per mode (the overview's is kept as the start).
localStorage.removeItem('bosun.panelWidths')
localStorage.removeItem('bosun.panelWidth')
const OLD_WIDTHS = localStorage.getItem('bosun.modeWidths')
localStorage.removeItem('bosun.modeWidths')
function firstWidth(): number {
  const kept = Number(localStorage.getItem('bosun.panelW'))
  if (kept > 0) return kept
  try {
    const old = (JSON.parse(OLD_WIDTHS ?? '{}') as Partial<Record<PanelMode, number>>).overview
    if (old && old > 0) return old
  } catch {
    // An unreadable old value: start from the default.
  }
  return PANEL_DEFAULT
}
/** Demo mode: the app shows the demo daemon's sample data instead of the owner's (see `setDemo`). */
const DEMO_ON = localStorage.getItem('bosun.demo') === '1'
/** A trial: the app shows a daemon on an empty home, to try the first run (see `setTrial`). The
 * value is how Claude Code's stand-in starts out there: "ready", "signin" or "missing". */
const TRIAL = window.bosunShell.fresh || localStorage.getItem('bosun.trial') || ''
const DEMO = DEMO_ON && !TRIAL
/** What the app keeps for itself is kept apart in a demo or a trial, so the owner's stays as it was. */
const APART = TRIAL ? '.trial' : DEMO ? '.demo' : ''
const SIDE_KEY = `bosun.side${APART}`
export const SIDEBAR_MIN = 220
export const SIDEBAR_MAX = 440

export const app = reactive({
  ready: false,
  demo: DEMO,
  /** In a trial: how Claude Code's stand-in started out ("ready", "signin" or "missing"). Else ''. */
  trial: TRIAL,
  /** The first-run steps were skipped or finished on this computer. A trial always starts with them. */
  firstRunDone: !TRIAL && (window.bosunShell.noFirstRun || localStorage.getItem('bosun.firstRun') === 'done'),
  /** A switch into or out of the demo or a trial is under way: the app is about to reload. */
  demoSwitching: false,
  /** Bosun is restarting (Settings › General): the app is about to start again. */
  restarting: false,
  /** What the app knows about a newer version of itself (null until asked). */
  update: null as UpdateState | null,
  /** This computer's daemon is older than the app: the app was updated while it ran. */
  staleDaemon: null as { daemon: string; app: string } | null,
  error: '',
  /** A problem report is being written: what went wrong, as the app saw it ('' when the owner just wants to report something). */
  report: null as string | null,
  /** The window stopped by itself and came back: what the main process saw. */
  crashed: '',
  hosts: [] as HostConn[],
  /** What is open: a bot's chat, or a group (then `botId` is empty). */
  sel: null as { host: string; botId: string; groupId?: string } | null,
  chats: {} as Record<string, ChatState>,
  /** The right panel's mode for the chat on screen. The chat itself is always in the middle. */
  view: 'overview' as PanelMode,
  panelOpen: localStorage.getItem('bosun.panel') !== '0',
  /** The mode last used in each chat, by `host:bot` or `host:group`. */
  modeByChat: readJson<Record<string, PanelMode>>('bosun.panelModes', {}),
  /** The width the owner gave the panel: one for every mode. */
  panelW: firstWidth(),
  /** The panel has the whole window for now; the chat is a thin strip beside it. */
  panelExpanded: false,
  /** Modes something opened in while the owner was busy elsewhere, by chat. */
  modeDots: {} as Record<string, PanelMode[]>,
  /** The mode a bot just brought on screen, and who, for the small "Opened by" mark. */
  openedBy: null as null | { chat: string; mode: PanelMode; name: string; at: number },
  /** The Overview fold that is open (one at a time), by kind of chat. A new key: the old one held several. */
  folds: readJson<Record<string, string[]>>('bosun.panel-folds', {}),
  /** A fold to bring into view (and open) on the Overview. */
  focusFold: '',
  /** A long edit open in a sheet over the chat: which part, for the bot on screen. */
  /** Width of the left column in px. */
  sidebarWidth: clampSidebar(Number(localStorage.getItem('bosun.sidebarWidth')) || 272),
  /** The window's width, to keep room for the chat between the two columns. */
  winWidth: window.innerWidth,
  /** The sort of the left column (this desktop only). */
  sideSort: readLocal(readJson<unknown>(SIDE_KEY, null)).sort as SideSort,
  /** A change to the list that did not save, shown under it for a moment. */
  sideNote: '',
  /** Whether the sections rail shows beside the list (this desktop only). */
  rail: localStorage.getItem('bosun.rail') !== '0',
  /** The section the list shows, by host (this desktop only). */
  sideActive: readJson<Record<string, string>>('bosun.sideActive', {}),
  /** With several hosts, the one whose section the list shows. */
  sideHost: localStorage.getItem('bosun.sideHost') ?? '',
  /** The bot list: each machine's own sections (`machine`), or every machine's bots in one set of
   * sections (`all`) that this computer keeps. This desktop only. */
  sideMode: (localStorage.getItem('bosun.sideMode') === 'all' ? 'all' : 'machine') as 'all' | 'machine',
  /** The list of every machine as this computer keeps it (null until read). */
  sideAll: null as SideLayout | null,
  /** The app's own settings page: closed, or the tab that is open. */
  settingsTab: 'general',
  /** Where each project's repo stands, by `host:project`. Read while a project is on screen. */
  git: {} as Record<string, ProjectStatus>,
  /** The terminal the Terminal mode shows: a worker's id or `cmd:<name>` for a run command. */
  terminal: '',
  theme: (localStorage.getItem('bosun.theme') ?? 'dark') as 'dark' | 'light',
  showTools: localStorage.getItem('bosun.tools') === '1',
  paletteOpen: false,
  /** ⌘F in the panel's Overview: the words its folds are filtered by, or null when closed. */
  panelFilter: null as string | null,
  createOpen: false,
  /** The host the next New bot dialog starts on ("Create a bot on <host>"); empty = the chat's host. */
  createHost: '',
  projectOpen: false,
  groupOpen: false,
  /** Projects whose workers are folded away in the sidebar. */
  folded: JSON.parse(localStorage.getItem('bosun.folded') ?? '[]') as string[],
  /** Goes up when a group's shared memory changes on a daemon. */
  groupMemoryTick: 0,
  /** Goes up when a bot's memory files change on a daemon. */
  memoryTick: 0,
  /** Goes up when the library (skills, MCP servers, tools, who has what) changes on a daemon. */
  libraryTick: 0,
  /** A library item to show when the Library page opens ("Open in Library"). */
  libraryItem: '',
  /** Stored screenshots by `host:id`, as data URLs, loaded when a chat shows them. */
  shots: {} as Record<string, string>,
  settingsOpen: false,
  /** The Usage page. */
  usageOpen: false,
  /** The Computers screen: closed (null), every running computer, or one of them large. */
  computers: null as null | { focus?: { host: string; botId: string } },
  findOpen: false,
  /** The "Clear chat?" dialog. */
  clearOpen: false,
})
keepAvatars(() => app.hosts)

export const selectedHost = computed(() => app.hosts.find((h) => h.key === app.sel?.host) ?? null)
export const selectedBot = computed(() => selectedHost.value?.bots.find((b) => b.id === app.sel?.botId) ?? null)
export const selectedGroup = computed(() => selectedHost.value?.groups.find((g) => g.id === app.sel?.groupId) ?? null)
/** The project the selected bot manages, if it is a project manager. */
export const selectedProject = computed(() => {
  const id = selectedBot.value?.project_id
  return (id && selectedHost.value?.projects.find((p) => p.id === id)) || null
})
export const selectedGit = computed(() => {
  const p = selectedProject.value
  return (p && app.sel && app.git[`${app.sel.host}:${p.id}`]) || null
})
/** The chat on screen: the group's, or the bot's own. */
export const selectedChatId = computed(() => selectedGroup.value?.id ?? selectedBot.value?.chat_id ?? '')
export const selectedChat = computed(() => {
  const id = selectedChatId.value
  return id && app.sel ? (app.chats[chatKey(app.sel.host, id)] ?? null) : null
})
export const allBots = computed(() => app.hosts.flatMap((h) => h.bots.map((bot) => ({ host: h, bot }))))

export function chatKey(host: string, chatId: string): string {
  return `${host}:${chatId}`
}

export function setTheme(theme: 'dark' | 'light'): void {
  app.theme = theme
  localStorage.setItem('bosun.theme', theme)
  document.documentElement.dataset.theme = theme
}

export function setShowTools(on: boolean): void {
  app.showTools = on
  localStorage.setItem('bosun.tools', on ? '1' : '0')
}

function readJson<T>(key: string, otherwise: T): T {
  try {
    const raw = localStorage.getItem(key)
    return raw === null ? otherwise : (JSON.parse(raw) as T)
  } catch {
    return otherwise
  }
}

// ---- the left column: its width, folders and sort ----

function clampSidebar(px: number): number {
  return Math.min(SIDEBAR_MAX, Math.max(SIDEBAR_MIN, Math.round(px)))
}
export function setSidebarWidth(px: number): void {
  app.sidebarWidth = clampSidebar(px)
  localStorage.setItem('bosun.sidebarWidth', String(app.sidebarWidth))
}

function localSide(): LocalSide {
  return readLocal(readJson<unknown>(SIDE_KEY, null))
}
export function setSideSort(sort: SideSort): void {
  app.sideSort = sort
  localStorage.setItem(SIDE_KEY, JSON.stringify({ ...localSide(), sort }))
}

export function toggleRail(): void {
  app.rail = !app.rail
  localStorage.setItem('bosun.rail', app.rail ? '1' : '0')
}

/** The key of the list of every machine, where a host's key goes for one machine's list. */
export const ALL = 'all'

export function setSideMode(mode: 'all' | 'machine'): void {
  app.sideMode = mode
  localStorage.setItem('bosun.sideMode', mode)
}

/** The computer that keeps the list of every machine: this one, else the first host. */
export function homeHost(): HostConn | undefined {
  return app.hosts.find((h) => h.local) ?? app.hosts[0]
}

/** A host's name in the list of every machine's row keys (null until it has said who it is). */
export const hostIdOf = (host: HostConn): string | null => host.info?.id ?? null

/** Each machine's own list merged into one: what the list of every machine is until it is
 * first saved, and what that first change starts from. */
function mergedAll(): SideLayout {
  const parts = [homeHost(), ...app.hosts.filter((h) => h !== homeHost())].flatMap((h) => {
    const id = h && hostIdOf(h)
    return h && id ? [{ hostId: id, layout: h.side ?? startingLayout() }] : []
  })
  return mergeLayouts(parts)
}

/** The list of every machine: as kept, or (never arranged) each machine's own list merged. */
export function allLayout(): SideLayout {
  if (app.sideAll && app.sideAll.rev > 0) return app.sideAll
  return { ...mergedAll(), rev: app.sideAll?.rev ?? 0 }
}

/** The layout of a list: a host's own, or (`ALL`) every machine's. */
export function layoutFor(key: string): SideLayout | null {
  if (key === ALL) return allLayout()
  return app.hosts.find((h) => h.key === key)?.side ?? null
}

/** The rows of a list, by key and kind: a host's, or every machine's under their machine. */
function listRows(key: string): { key: string; kind: SideKind }[] {
  const of = (host: HostConn, map: (k: string) => string): { key: string; kind: SideKind }[] => [
    ...host.bots.flatMap((b) => {
      const kind = sideKind(host, b.id)
      return kind ? [{ key: map(`bot:${b.id}`), kind }] : []
    }),
    ...host.groups.map((g) => ({ key: map(`group:${g.id}`), kind: 'group' as SideKind })),
  ]
  if (key !== ALL) {
    const host = app.hosts.find((h) => h.key === key)
    return host ? of(host, (k) => k) : []
  }
  return app.hosts.flatMap((h) => {
    const id = hostIdOf(h)
    return id ? of(h, (k) => allKey(id, k)) : []
  })
}

/** Show one of a list's sections. */
export function setActiveSection(key: string, section: string): void {
  app.sideActive = { ...app.sideActive, [key]: section }
  app.sideHost = key
  localStorage.setItem('bosun.sideActive', JSON.stringify(app.sideActive))
  localStorage.setItem('bosun.sideHost', key)
}

/** A list's sections that get a tile. Until the owner arranges anything, an empty one is left
 * out (a host with no groups shows no Groups); after that every one shows. */
export function shownSections(key: string): SideSection[] {
  const l = layoutFor(key) ?? startingLayout()
  if (l.rev > 0) return l.sections
  const used = new Set(listRows(key).map((r) => placeOf(l, r.key, r.kind).section))
  // Every machine's list, not saved yet: a section a machine's owner arranged shows even empty.
  if (key === ALL) {
    const named = (n: string) => n.trim().toLowerCase()
    const arranged = new Set(app.hosts.flatMap((h) => (h.side && h.side.rev > 0 ? h.side.sections.map((s) => named(s.name)) : [])))
    for (const s of l.sections) if (arranged.has(named(s.name))) used.add(s.id)
  }
  const shown = l.sections.filter((s) => used.has(s.id))
  return shown.length ? shown : l.sections.slice(0, 1)
}

/** The id of the section a list shows: the one picked last, else the first. */
export function activeSection(key: string): string {
  const shown = shownSections(key)
  return (shown.find((s) => s.id === app.sideActive[key]) ?? shown[0])!.id
}

/** The list on screen: every machine's, or the host whose section the list shows. */
export function sideHostKey(): string {
  if (app.sideMode === ALL) return ALL
  return app.hosts.find((h) => h.key === app.sideHost)?.key ?? app.hosts[0]?.key ?? ''
}

/** Where a host's row is in the list on screen: its key there, and that list's key. */
export function rowIn(hostKey: string, key: string): { list: string; key: string } | null {
  if (app.sideMode !== ALL) return { list: hostKey, key }
  const host = app.hosts.find((h) => h.key === hostKey)
  const id = host && hostIdOf(host)
  return id ? { list: ALL, key: allKey(id, key) } : null
}

/** Something just made on this desktop lands in the section on screen, so it shows where it was
 * made. Made elsewhere (a phone, the CLI, a bot), it lands in its kind's home. */
function landHere(hostKey: string, key: string, kind: SideKind): void {
  const at = rowIn(hostKey, key)
  const l = at && layoutFor(at.list)
  // Before the owner arranges anything, things land in their kind's home, which gets its tile.
  if (!at || !l || l.rev === 0 || sideHostKey() !== at.list) return
  const here = activeSection(at.list)
  if (placeOf(l, at.key, kind).section === here) return
  void editSide(at.list, (draft) => moveRow(draft, at.key, here, null))
}

/** What kind of row a bot makes in the list (null for the main bot or one that is gone). */
export function sideKind(host: HostConn, botId: string): SideKind | null {
  const bot = host.bots.find((b) => b.id === botId)
  if (!bot || bot.kind === 'main') return null
  return bot.project_id ? 'project' : bot.kind === 'automation' ? 'automation' : 'bot'
}

// Changes to a host's layout go one at a time: each is made on the last saved layout and sent
// with its version. The list shows the change at once; if someone else saved first, the change is
// made again on theirs.
const sideQueue = new Map<string, Promise<boolean>>()
const sidePending = new Map<string, number>()
const sideSaved = new Map<string, SideLayout>()
/** Hosts whose layout changed elsewhere while this app was saving: read again when done. */
const sideStale = new Set<string>()
let sideNoteTimer: ReturnType<typeof setTimeout> | undefined

function showSideNote(text: string): void {
  app.sideNote = text
  clearTimeout(sideNoteTimer)
  sideNoteTimer = setTimeout(() => (app.sideNote = ''), 6000)
}

/** Where a list is read and saved: a host's own (`side.get`), or every machine's, kept on this
 * computer (`side.get_all`; never arranged, it reads as each machine's list merged). */
interface SideTarget {
  client: Raw<BosunClient>
  get(): Promise<SideLayout>
  set(l: SideLayout): Promise<SideLayout>
  shown(): SideLayout | null
  show(l: SideLayout): void
}
function sideTarget(key: string): SideTarget | null {
  if (key === ALL) {
    const home = homeHost()
    if (!home) return null
    const c = home.client
    // Never saved: the machines' lists merged, never the copy on screen, which may already show
    // the change being saved (it would be made twice).
    const read = async (): Promise<SideLayout> => {
      const l = await c.call('side.get_all')
      return l.rev > 0 ? l : { ...mergedAll(), rev: l.rev }
    }
    return {
      client: c,
      get: read,
      set: (l) => c.call('side.set_all', l),
      shown: () => (home.side ? allLayout() : null),
      show: (l) => (app.sideAll = l),
    }
  }
  const host = app.hosts.find((h) => h.key === key)
  if (!host) return null
  return {
    client: host.client,
    get: () => host.client.call('side.get'),
    set: (l) => host.client.call('side.set', l),
    shown: () => host.side,
    show: (l) => (host.side = l),
  }
}

/** Make a change to a list's layout (a host's, or `ALL`); true once it is saved. */
export function editSide(hostKey: string, change: (l: SideLayout) => void): Promise<boolean> {
  const t = sideTarget(hostKey)
  if (!t) return Promise.resolve(false)
  const now = t.shown()
  if (!now) {
    const host = hostKey === ALL ? homeHost() : app.hosts.find((h) => h.key === hostKey)
    showSideNote(host?.state === 'open' ? 'This host keeps no sections yet. Update Bosun there.' : 'This host is not reachable, so the list cannot change now.')
    return Promise.resolve(false)
  }
  const shown = cloneLayout(now)
  change(shown)
  // Shown as saved already (an arranged list draws its empty sections too); the real version
  // comes back with the save.
  shown.rev += 1
  t.show(shown)
  sidePending.set(hostKey, (sidePending.get(hostKey) ?? 0) + 1)
  const run = async (): Promise<boolean> => {
    let saved = false
    try {
      for (let tries = 0; ; tries++) {
        const base = sideSaved.get(hostKey) ?? (await t.get())
        const draft = cloneLayout(base)
        change(draft)
        try {
          sideSaved.set(hostKey, await t.set(draft))
          saved = true
          break
        } catch (e) {
          if (e instanceof RpcError && e.code === SIDE_CONFLICT && tries < 2) {
            sideSaved.set(hostKey, await t.get())
            continue
          }
          throw e
        }
      }
    } catch (e) {
      sideSaved.delete(hostKey)
      showSideNote(`Not saved: ${e instanceof Error ? e.message : String(e)}`)
    } finally {
      const left = (sidePending.get(hostKey) ?? 1) - 1
      sidePending.set(hostKey, left)
      if (!left) {
        if (sideStale.delete(hostKey)) sideSaved.delete(hostKey)
        const fresh = sideSaved.get(hostKey) ?? (await t.get().catch(() => null))
        // A change started while that was read shows its own layout until it is saved.
        if (fresh && !sidePending.get(hostKey)) {
          sideSaved.set(hostKey, fresh)
          t.show(fresh)
        }
      }
    }
    return saved
  }
  const next = (sideQueue.get(hostKey) ?? Promise.resolve(true)).then(run)
  sideQueue.set(hostKey, next)
  return next
}

/** The list of every machine as this computer keeps it, unless this app is still saving it. */
async function readSideAll(host: HostConn): Promise<void> {
  if (host !== homeHost()) return
  const l = await host.client.call('side.get_all').catch(() => null)
  if (!l) return
  if (!sidePending.get(ALL)) {
    // Never arranged: the merged lists stand in for it, and are what a first change starts from.
    if (l.rev > 0) sideSaved.set(ALL, l)
    else sideSaved.delete(ALL)
    app.sideAll = l
  } else if (l.rev > (sideSaved.get(ALL)?.rev ?? -1)) sideStale.add(ALL)
}

/** A host's layout as the daemon has it, unless this app is still saving a change of its own. */
async function readSide(host: HostConn): Promise<void> {
  const l = await host.client.call('side.get').catch(() => null)
  if (!l) return
  if (!sidePending.get(host.key)) {
    sideSaved.set(host.key, l)
    host.side = l
  } else if (l.rev > (sideSaved.get(host.key)?.rev ?? -1)) sideStale.add(host.key)
  // Folders this desktop kept before sections go to the host once, added to what it has.
  const local = localSide()
  if (!sidePending.get(host.key) && fromLocal(local, host.key, l, (id) => sideKind(host, id))) {
    const saved = await editSide(host.key, (draft) => {
      const moved = fromLocal(local, host.key, draft, (id) => sideKind(host, id))
      if (moved) Object.assign(draft, moved, { rev: draft.rev })
    })
    if (saved) localStorage.setItem(SIDE_KEY, JSON.stringify(dropHost(localSide(), host.key)))
  }
}

/** Does this bot wait for the owner: itself, one of its workers, or something it tracks. */
export function needsYou(host: HostConn, bot: Bot): boolean {
  return (
    bot.status === 'waiting' ||
    host.workers.some((w) => w.bot_id === bot.id && w.status === 'waiting') ||
    host.items.some((i) => i.bot_id === bot.id && i.status === 'needs_you')
  )
}

/** One thing a bot needs the owner for, and where it is. */
export interface Need {
  key: string
  kind: 'card' | 'worker' | 'item'
  /** What it is, in one line, without the bot's own name in front. */
  text: string
  cardId?: string
  messageId?: string
  /** The chat the card is in: the bot's own, or a group chat it answered in. */
  chatId?: string
  workerId?: string
}

/** Everything a bot needs the owner for, oldest first: cards to answer, then a worker that waits, then items. */
export function needsOf(host: HostConn, bot: Bot): Need[] {
  // "Atlas wants to use Bash" under Atlas's own name reads better as "Wants to use Bash".
  const own = (text: string): string => {
    const rest = text.startsWith(`${bot.name} `) ? text.slice(bot.name.length + 1) : text
    return rest.charAt(0).toUpperCase() + rest.slice(1)
  }
  const cards = host.cards
    .filter((c) => c.bot_id === bot.id)
    .sort((a, b) => a.created_at - b.created_at)
    .map((c): Need => ({ key: c.card_id, kind: 'card', text: own(cardText(c)), cardId: c.card_id, messageId: c.message_id, chatId: c.chat_id }))
  // A waiting worker's question is a card when it could be made one. With no card, it waits in its terminal.
  const workers = cards.length
    ? []
    : host.workers
        .filter((w) => w.bot_id === bot.id && w.status === 'waiting')
        .map((w): Need => ({ key: w.id, kind: 'worker', text: `${w.name} is waiting in its terminal`, workerId: w.id }))
  const items = host.items
    .filter((i) => i.bot_id === bot.id && i.status === 'needs_you')
    .map((i): Need => ({ key: i.id, kind: 'item', text: i.title }))
  return [...cards, ...workers, ...items]
}

/** The cards to answer in a group chat, oldest first, whichever of its bots asked. */
export function groupNeeds(host: HostConn, groupId: string): Need[] {
  return host.cards
    .filter((c) => c.chat_id === groupId)
    .sort((a, b) => a.created_at - b.created_at)
    .map((c): Need => ({ key: c.card_id, kind: 'card', text: cardText(c), cardId: c.card_id, messageId: c.message_id, chatId: c.chat_id }))
}

/** Open the chat with this id: a group's, or a bot's own. */
export async function selectChat(hostKey: string, chatId: string): Promise<void> {
  const host = app.hosts.find((h) => h.key === hostKey)
  if (!host) return
  if (host.groups.some((g) => g.id === chatId)) return selectGroup(hostKey, chatId)
  const bot = host.bots.find((b) => b.chat_id === chatId)
  if (bot) await selectBot(hostKey, bot.id)
}

/** The line under a bot that needs the owner: what for, and how many more. */
export function needsLine(host: HostConn, bot: Bot): string {
  const all = needsOf(host, bot)
  if (!all.length) return 'Needs you'
  return all.length > 1 ? `${all[0]!.text} (+${all.length - 1} more)` : all[0]!.text
}

export function toggleFolded(projectId: string): void {
  const i = app.folded.indexOf(projectId)
  if (i >= 0) app.folded.splice(i, 1)
  else app.folded.push(projectId)
  localStorage.setItem('bosun.folded', JSON.stringify(app.folded))
}

// ---- the right panel: its mode, its width ----

/** The key a chat's panel state is kept under. */
export const selKey = computed(() => (app.sel ? `${app.sel.host}:${app.sel.groupId ?? app.sel.botId}` : ''))

/** The modes that mean something for the chat on screen, in icon order. */
export const modes = computed<PanelMode[]>(() => {
  if (selectedGroup.value) return ['overview']
  const bot = selectedBot.value
  if (!bot) return []
  const project = !!selectedProject.value
  return MODES.filter((m) =>
    m === 'files' || m === 'source' ? project : m === 'computer' ? bot.kind === 'automation' : m === 'device' ? !bot.settings.builtin_off.includes('devices') : true,
  )
})

/** The mode on screen: the chosen one when this chat has it, else the Overview. */
export const mode = computed<PanelMode>(() => (modes.value.includes(app.view) ? app.view : 'overview'))

/** Show a mode (and the panel, if it was hidden). */
export function setView(view: PanelMode): void {
  app.view = view
  const key = selKey.value
  if (key) {
    app.modeByChat[key] = view
    localStorage.setItem('bosun.panelModes', JSON.stringify(app.modeByChat))
    const dots = app.modeDots[key]
    if (dots?.includes(view)) app.modeDots[key] = dots.filter((m) => m !== view)
  }
  if (app.openedBy && (app.openedBy.chat !== key || app.openedBy.mode !== view)) app.openedBy = null
  if (!app.panelOpen) togglePanel()
}

/** A mode's icon: shows that mode, or hides the panel when it is the one on screen. */
export function pickMode(view: PanelMode): void {
  if (app.panelOpen && mode.value === view) togglePanel()
  else setView(view)
}

/** Something a bot did (opened a page, changed a file) belongs in a mode. The panel moves there
 * only while the owner is not busy in another mode; otherwise the mode's icon gets a dot. */
export function attention(view: PanelMode, chat: string, by: string): void {
  if (chat === selKey.value && (!app.panelOpen || mode.value === 'overview' || mode.value === view)) {
    const moved = !app.panelOpen || mode.value !== view
    setView(view)
    if (moved) app.openedBy = { chat, mode: view, name: by, at: Date.now() }
    return
  }
  const dots = app.modeDots[chat] ?? []
  if (!dots.includes(view)) app.modeDots[chat] = [...dots, view]
}

/** Mark a mode of a chat as having something new, without moving the panel. */
export function markMode(view: PanelMode, chat: string): void {
  if (chat === selKey.value && app.panelOpen && mode.value === view) return
  const dots = app.modeDots[chat] ?? []
  if (!dots.includes(view)) app.modeDots[chat] = [...dots, view]
}

/** Open an Overview fold (a settings part or a list) and bring it into view. */
export function openFold(id: string): void {
  const kind = foldKind.value
  setFolds(kind, alone(id, app.folds[kind] ?? defaultFolds(kind)))
  app.focusFold = id
  setView('overview')
}

/** Which kind of chat the Overview's folds are remembered for. */
export const foldKind = computed(() => (selectedGroup.value ? 'group' : selectedProject.value ? 'project' : (selectedBot.value?.kind ?? 'personal')))
/** A project opens on its workers, a group on its members, a bot on what it tracks (with nothing
 * tracked its Agent opens instead: see PanelSection's `openByDefault`). */
export const defaultFolds = (kind: string): string[] => [kind === 'project' ? 'workers' : kind === 'group' ? 'members' : 'overview']
export function setFolds(kind: string, open: string[]): void {
  app.folds[kind] = open
  localStorage.setItem('bosun.panel-folds', JSON.stringify(app.folds))
}
/** "Delete bot…" opens Danger; the next chat of that kind should not open on it too. */
watch(
  () => selKey.value,
  () => {
    for (const [kind, open] of Object.entries(app.folds)) if (open.length === 1 && open[0] === 'danger') delete app.folds[kind]
    localStorage.setItem('bosun.panel-folds', JSON.stringify(app.folds))
  },
)
/** The folds on screen now (each PanelSection adds itself), so a bot's Agent can open when the
 * remembered one is not drawn here (Tracking with nothing tracked). */
export const drawnFolds = reactive(new Set<string>())
/** Stored when the owner folds the open card, so nothing opens by itself in its place. */
export const NO_FOLD = '-'
/** Folds outside the Overview's accordion (Source control's Worktrees) keep their own state. */
const LOOSE_FOLDS = ['worktrees']
/** The Overview is an accordion: opening a fold folds the one that was open. */
const alone = (id: string, open: string[]): string[] =>
  LOOSE_FOLDS.includes(id) ? [...new Set([...open.filter((f) => f !== NO_FOLD), id])] : [...open.filter((f) => LOOSE_FOLDS.includes(f)), id]
/** `isOpen` is what the fold shows now, which may be its own default rather than a stored choice. */
export function toggleFold(id: string, isOpen: boolean): void {
  const kind = foldKind.value
  const open = (app.folds[kind] ?? defaultFolds(kind)).filter((f) => f !== id && f !== NO_FOLD)
  setFolds(kind, isOpen ? (open.some((f) => !LOOSE_FOLDS.includes(f)) ? open : [...open, NO_FOLD]) : alone(id, open))
}

/** Narrow enough to stay out of the way, wide enough for a mode's tool row. */
export const PANEL_MIN = 300
/** The chat keeps at least this much between the two columns. */
const CHAT_MIN = 380
/** The chat's thin strip while the panel has the whole window. */
export const STRIP = 48
/** The sections rail beside the list, when it shows. */
export const RAIL = 76
const railWidth = (): number => (app.rail ? RAIL : 0)
/** The list as drawn: what the owner set, less whatever a small window cannot spare. */
export const sidebarWidth = computed(() =>
  Math.max(SIDEBAR_MIN, Math.min(app.sidebarWidth, app.winWidth - railWidth() - CHAT_MIN - (app.panelOpen && (selectedBot.value || selectedGroup.value) ? PANEL_MIN : 0))),
)
/** The whole left column: the rail and the list. */
const leftWidth = (): number => sidebarWidth.value + railWidth()
/** The widest the right panel can be in this window. */
export const panelMax = computed(() => Math.max(PANEL_MIN, app.winWidth - leftWidth() - CHAT_MIN))
/** The panel as drawn: the width the owner gave it, or everything but the chat's strip while expanded. */
export const panelWidth = computed(() => {
  if (app.panelExpanded) return Math.max(PANEL_MIN, app.winWidth - leftWidth() - STRIP)
  const want = app.panelW
  return Math.min(panelMax.value, Math.max(PANEL_MIN, Math.round(want)))
})

export function setPanelWidth(px: number): void {
  app.panelExpanded = false
  app.panelW = Math.min(panelMax.value, Math.max(PANEL_MIN, Math.round(px)))
  localStorage.setItem('bosun.panelW', String(app.panelW))
}
window.addEventListener('resize', () => (app.winWidth = window.innerWidth))

/** Give the panel the whole window, or give the chat its room back. */
export function toggleExpanded(): void {
  if (!app.panelOpen) togglePanel()
  app.panelExpanded = !app.panelExpanded
}

/** Read a project's git state again. Cheap, and only asked for while the project is on screen. */
export async function refreshGit(host: HostConn, projectId: string): Promise<void> {
  const status = await host.client.call('project.status', { id: projectId }).catch(() => null)
  if (status) app.git[`${host.key}:${projectId}`] = status
}

export function togglePanel(): void {
  app.panelOpen = !app.panelOpen
  if (!app.panelOpen) app.panelExpanded = false
  localStorage.setItem('bosun.panel', app.panelOpen ? '1' : '0')
}

/** Called with every change signal a daemon sends, for state kept outside this file. */
const topicListeners: ((hostKey: string, topic: string) => void)[] = []
export function onChanged(heard: (hostKey: string, topic: string) => void): () => void {
  topicListeners.push(heard)
  return () => {
    const i = topicListeners.indexOf(heard)
    if (i >= 0) topicListeners.splice(i, 1)
  }
}

// ---- hosts ----

/** Topics being read, per host: true once another signal for the topic came during its read. */
const reading = new WeakMap<HostConn, Map<string, boolean>>()

/** A change signal: read the topic again, one read of a topic at a time. Two reads at once could
 * answer out of order, and the older answer would stay on screen; a signal that comes during a
 * read asks for one more after it, so the last read always starts after the last signal. A read
 * of everything (`*`, after connecting) goes first. */
function heard(host: HostConn, topic: string): void {
  let topics = reading.get(host)
  if (!topics) reading.set(host, (topics = new Map()))
  if (topics.has(topic)) {
    topics.set(topic, true)
    return
  }
  topics.set(topic, false)
  const mine = topics
  void (async () => {
    do {
      mine.set(topic, false)
      if (topic !== '*') await everything.get(host)
      const run = refresh(host, topic).catch(() => {})
      if (topic === '*') everything.set(host, run)
      await run
    } while (mine.get(topic))
    mine.delete(topic)
  })()
}
/** The read of everything under way for a host, which the reads of single topics wait for. */
const everything = new WeakMap<HostConn, Promise<void>>()

async function refresh(host: HostConn, topic: string): Promise<void> {
  const c = host.client
  const all = topic === '*'
  // Each read stands alone: a host on an older Bosun that lacks one method, or one call that fails,
  // must not stop the rest. A dropped connection is handled by the client's reconnect, which re-reads.
  const read = async (fn: () => Promise<unknown>): Promise<void> => {
    try {
      await fn()
    } catch {
      /* the rest still runs */
    }
  }
  if (all || topic === 'bots')
    await read(async () => {
      const before = new Map(host.bots.map((b) => [b.id, b.status as string]))
      host.bots = await c.call('bot.list')
      soundIfFinished(before, host.bots)
    })
  if (all || topic === 'groups') await read(async () => (host.groups = await c.call('group.list')))
  if (all || topic === 'projects') await read(async () => (host.projects = await c.call('project.list')))
  if (all || topic === 'items') await read(async () => (host.items = await c.call('item.list', {})))
  if (all || topic === 'routines' || topic === 'runs') await read(async () => (host.routines = await c.call('routine.list', {})))
  if (all || topic === 'runs') await read(async () => (host.runs = await c.call('run.list', { limit: 100 })))
  if (all || topic === 'workers') await read(async () => (host.workers = await c.call('worker.list', {})))
  if (all || topic === 'cards') await read(async () => (host.cards = await c.call('card.pending')))
  if (all || topic === 'queue') await read(async () => (host.queued = await c.call('chat.queued')))
  if (all || topic === 'computers') await read(async () => (host.computers = await c.call('computer.list')))
  if (all || topic === 'vault') await read(async () => (host.vault = await c.call('vault.list')))
  if (all || topic === 'accounts') await read(async () => (host.accounts = await c.call('account.list')))
  if (all || topic === 'accounts' || topic === 'agents') await read(async () => (host.agents = await c.call('agent.list')))
  if (topic === 'accounts' || topic === 'agents' || topic === 'local_models') refreshChoices(host)
  if (all || topic === 'devices') await read(async () => (host.devices = await c.call('device.list')))
  if ((all || topic === 'peers') && host.local) await read(async () => (host.peers = await c.call('peer.list')))
  if (all || topic === 'host') await read(async () => (host.info = await c.call('host.info')))
  if (all || topic === 'settings') host.settings = await c.call('settings.get').catch(() => null)
  if (all || topic === 'side') await read(() => Promise.all([readSide(host), readSideAll(host)]))
  if (all) await read(async () => (host.harnesses = await c.call('harness.list')))
  if (topic.startsWith('group-memory:')) app.groupMemoryTick++
  if (topic.startsWith('memory:')) app.memoryTick++
  if (all || topic === 'library' || topic === 'projects') app.libraryTick++
  if (topic.startsWith('chat:')) await read(() => reloadChat(host, topic.slice(5)))
  for (const heard of topicListeners) {
    try {
      heard(host.key, topic)
    } catch {
      /* one listener's failure is its own */
    }
  }
  if (topic.startsWith('git:')) {
    const projectId = topic.slice(4)
    if (selectedHost.value === host && selectedProject.value?.id === projectId && (app.panelOpen || app.view === 'overview')) void refreshGit(host, projectId)
  }
  if (all) for (const key of Object.keys(app.chats)) if (key.startsWith(`${host.key}:`)) await read(() => reloadChat(host, key.slice(host.key.length + 1)))
  if (!app.sel) openStart()
}

/** Where the app was when it last closed (kept apart in a demo). */
const LAST_KEY = `bosun.last${APART}`

let startWaited = false
const startAt = Date.now()
const startGaveUp = (): boolean => Date.now() - startAt >= 4000

/** Open what was on screen last time, or the first bot when that is gone. */
function openStart(): void {
  const last = readJson<{ host: string; botId: string; groupId?: string } | null>(LAST_KEY, null)
  const host = last && app.hosts.find((h) => h.key === last.host)
  if (last && host) {
    if (last.groupId ? host.groups.some((g) => g.id === last.groupId) : host.bots.some((b) => b.id === last.botId)) {
      void (last.groupId ? selectGroup(host.key, last.groupId) : selectBot(host.key, last.botId))
      return
    }
    // Its host has not sent its list yet: wait a little for it rather than open something else.
    if (host.bots.length === 0 && host.state !== 'unauthorized' && !startWaited) {
      startWaited = true
      setTimeout(() => {
        if (!app.sel) openStart()
      }, 4000)
      return
    }
    if (host.bots.length === 0 && startWaited && !startGaveUp()) return
  }
  const first = allBots.value[0]
  if (first) void selectBot(first.host.key, first.bot.id)
}

watch(
  () => app.sel,
  (sel) => {
    if (sel) localStorage.setItem(LAST_KEY, JSON.stringify(sel))
  },
)

/** Connect to a daemon and keep its data fresh. */
export function addHost(def: { key: string; url: string; token: string; local: boolean }): HostConn {
  const client = markRaw(new BosunClient({ url: def.url, token: def.token }))
  const host = reactive<HostConn>({
    ...def, client, state: 'connecting', info: null, bots: [], groups: [], projects: [], items: [], routines: [], runs: [], workers: [], vault: [], computers: [], accounts: [], agents: [], harnesses: [], cards: [], queued: {}, devices: [], peers: null, settings: null, side: null,
  }) as HostConn
  app.hosts.push(host)
  client.on('state', (s) => (host.state = s))
  client.on('changed', (topic) => heard(host, topic))
  client.on('chat', (chatId, event) => onChatEvent(host, chatId, event))
  void client
    .connect()
    .then((info) => (host.info = info))
    .catch(() => {})
  return host
}

export function removeHost(key: string): void {
  const i = app.hosts.findIndex((h) => h.key === key)
  if (i < 0) return
  app.hosts[i]!.client.close()
  app.hosts.splice(i, 1)
  if (app.sel?.host === key) app.sel = null
}

function saveHosts(): void {
  // A demo or a trial shows only its own host; saving here would drop the owner's list.
  if (app.demo || app.trial) return
  void window.bosunShell.saveHosts(app.hosts.filter((h) => !h.local).map(({ key, url, token }) => ({ key, url, token })))
}

/** Add a remote host from a pairing link. Checks the link works before keeping it. */
export async function pairHost(link: string): Promise<void> {
  if (isOldPairLink(link)) throw new Error('This link is from an older Bosun. Make a new one on that host: Settings, Devices, "Show pairing code".')
  const parsed = parsePairLink(link)
  if (!parsed) throw new Error('That is not a Bosun pairing link.')
  if (app.hosts.some((h) => h.url === parsed.url)) throw new Error('That host is already here.')
  // The link's code is traded for a token of this app's own. The code works once.
  const me = app.hosts.find((h) => h.local)?.info?.name
  const probe = new BosunClient({ url: parsed.url, token: '', pair: { code: parsed.code, name: me ? `Bosun on ${me}` : 'Bosun desktop app' }, reconnect: false })
  let info: HostInfo
  try {
    info = await Promise.race([
      probe.connect(),
      new Promise<never>((_, reject) => setTimeout(() => reject(new Error('timeout')), 8000)),
    ])
  } catch (e) {
    probe.close()
    throw new Error(e instanceof RpcError && e.code === UNAUTHORIZED ? 'That host refused the link: it has expired or was already used. Make a new one there.' : 'Could not reach that host.')
  }
  const token = probe.token
  if (app.hosts.some((h) => h.info?.id === info.id)) {
    // Give the fresh access back; this host is already paired.
    await probe.call('device.leave').catch(() => {})
    probe.close()
    throw new Error(`${info.name} is already here.`)
  }
  probe.close()
  addHost({ key: `h_${info.id}`, url: parsed.url, token, local: false })
  saveHosts()
}

// ---- one Bosun across servers: this computer's main bot looks after every server the app is connected to ----

/** Servers whose link failed this run, with why. Each is tried once a run. */
export const linkErrors = reactive<Record<string, string>>({})
const linking = new Set<string>()
let readingPeers = false

/** Is this server looked after by this computer's main bot? Then its own main bot is not shown. */
export function managedHere(host: HostConn): boolean {
  const local = app.hosts.find((h) => h.local)
  return !host.local && !!host.info && !!local?.peers?.some((p) => p.id === host.info!.id)
}

/** Give this computer's daemon access of its own to a server: a pairing link made there, handed over. */
async function linkServer(local: HostConn, server: HostConn): Promise<void> {
  const address = server.url.replace(/^wss?:\/\//, '').replace(/\/rpc$/, '')
  const made = await server.client.call('host.pair_link', { address })
  await local.client.call('peer.add', { link: made.link })
}

watchEffect(() => {
  if (app.demo || app.trial) return
  const local = app.hosts.find((h) => h.local)
  if (!local || local.state !== 'open') return
  if (!local.peers) {
    // Read on its own, so a failed first read of something else cannot leave it unknown.
    if (!readingPeers) {
      readingPeers = true
      void local.client.call('peer.list').then((p) => (local.peers = p), () => {}).finally(() => (readingPeers = false))
    }
    return
  }
  for (const h of app.hosts) {
    if (h.local || h.state !== 'open' || !h.info || linking.has(h.key)) continue
    if (local.peers.some((p) => p.id === h.info!.id)) continue
    linking.add(h.key)
    void linkServer(local, h).then(
      () => delete linkErrors[h.key],
      (e: Error) => (linkErrors[h.key] = e.message),
    )
  }
})

/** This computer's main bot stops looking after a server the app drops. */
function unlinkServer(host: HostConn): void {
  const local = app.hosts.find((h) => h.local)
  linking.delete(host.key)
  if (local && host.info && local.peers?.some((p) => p.id === host.info!.id)) {
    void local.client.call('peer.remove', { id: host.info.id }).catch(() => {})
  }
}

/** Drop a remote host from this app after Bosun stopped it on its machine: no access to hand back. */
export function dropServerHost(key: string): void {
  const host = app.hosts.find((h) => h.key === key)
  if (!host || host.local) return
  unlinkServer(host)
  removeHost(key)
  saveHosts()
  if (!app.sel) openStart()
}

/** Drop a remote host from this app. Nothing on that host changes. */
export async function forgetHost(key: string): Promise<void> {
  const host = app.hosts.find((h) => h.key === key)
  if (!host || host.local) return
  unlinkServer(host)
  // Hand this app's access back, so the host does not keep a device nobody uses.
  if (host.state === 'open') await Promise.race([host.client.call('device.leave').catch(() => {}), new Promise((r) => setTimeout(r, 1500))])
  removeHost(key)
  saveHosts()
  if (!app.sel) openStart()
}

// ---- chats ----

function chatState(host: HostConn, chatId: string): ChatState {
  const key = chatKey(host.key, chatId)
  return (app.chats[key] ??= { messages: [], loaded: false, more: false })
}

async function reloadChat(host: HostConn, chatId: string): Promise<void> {
  const chat = app.chats[chatKey(host.key, chatId)]
  if (!chat) return
  const fresh = await host.client.call('chat.messages', { chat_id: chatId, limit: PAGE })
  if (!chat.loaded) {
    chat.messages = fresh
    chat.more = fresh.length === PAGE
    chat.loaded = true
    return
  }
  mergeFresh(chat, fresh, PAGE)
}

/** Load older messages of the selected chat. Returns how many arrived. */
/** Older pages being read, by chat: a second call waits for the first rather than reading the same page. */
const loadingOlder = new Map<string, Promise<number>>()

export async function loadOlder(all = false): Promise<number> {
  const host = selectedHost.value
  const chatId = selectedChatId.value
  const chat = selectedChat.value
  if (!host || !chatId || !chat || !chat.more) return 0
  const key = chatKey(host.key, chatId)
  const running = loadingOlder.get(key)
  if (running) {
    await running.catch(() => 0)
    return all && chat.more ? loadOlder(true) : 0
  }
  const job = (async () => {
    let added = 0
    do {
      const first = chat.messages[0]
      const older = await host.client.call('chat.messages', { chat_id: chatId, before_seq: first?.seq, limit: all ? 500 : PAGE })
      const have = new Set(chat.messages.map((m) => m.id))
      const fresh = older.filter((m) => !have.has(m.id))
      chat.messages.unshift(...fresh)
      chat.more = older.length === (all ? 500 : PAGE)
      added += fresh.length
    } while (all && chat.more)
    return added
  })()
  loadingOlder.set(key, job)
  try {
    return await job
  } finally {
    loadingOlder.delete(key)
  }
}

const live = chatEvents()

function onChatEvent(host: HostConn, chatId: string, e: ChatEvent): void {
  // A turn's speed: from its first words to its last, over the output tokens it used.
  if (e.type === 'text') sawText(e.message_id)
  else if (e.type === 'done') turnDone(e.message.id, e.usage?.output_tokens ?? 0)
  else if (e.type === 'error') turnFailed(e.message_id)
  const chat = app.chats[chatKey(host.key, chatId)]
  if (chat) live.apply(chat, e)
}

export async function selectBot(hostKey: string, botId: string): Promise<void> {
  const host = app.hosts.find((h) => h.key === hostKey)
  const bot = host?.bots.find((b) => b.id === botId)
  if (!host || !bot) return
  // Each chat opens on the mode it was left in.
  if (app.sel?.botId !== botId) {
    app.view = app.modeByChat[`${hostKey}:${botId}`] ?? 'overview'
  }
  app.sel = { host: hostKey, botId }
  await openChat(host, bot.chat_id)
}

export async function selectGroup(hostKey: string, groupId: string): Promise<void> {
  const host = app.hosts.find((h) => h.key === hostKey)
  if (!host?.groups.some((g) => g.id === groupId)) return
  app.sel = { host: hostKey, botId: '', groupId }
  app.view = 'overview'
  await openChat(host, groupId)
}

async function openChat(host: HostConn, chatId: string): Promise<void> {
  app.findOpen = false
  const chat = chatState(host, chatId)
  await host.client.call('chat.subscribe', { chat_id: chatId }).catch(() => {})
  if (!chat.loaded) await reloadChat(host, chatId).catch(() => {})
}

export async function createGroup(hostKey: string, name: string, botIds: string[]): Promise<void> {
  const host = app.hosts.find((h) => h.key === hostKey)
  if (!host) return
  const group = await host.client.call('group.create', { name, bot_ids: botIds })
  host.groups = await host.client.call('group.list')
  landHere(hostKey, `group:${group.id}`, 'group')
  await selectGroup(hostKey, group.id)
}

export async function send(text: string, attachments: Attachment[] = [], mentions: MentionRef[] = [], skill?: string): Promise<void> {
  const host = selectedHost.value
  const chatId = selectedChatId.value
  if (!host || !chatId) return
  const m = await host.client.call('chat.send', { chat_id: chatId, text, attachments, mentions, ...(skill ? { skill } : {}) })
  upsertMessage(chatState(host, chatId), m)
}

/** Send a waiting message now: the turn in its way stops and it runs next. */
export async function steerQueued(messageId: string): Promise<void> {
  const host = selectedHost.value
  const chatId = selectedChatId.value
  if (host && chatId) await host.client.call('chat.steer', { chat_id: chatId, message_id: messageId })
}

/** Send again a message that was waiting when the host stopped and was too old to run then. */
export async function resendMessage(messageId: string): Promise<void> {
  const host = selectedHost.value
  if (host) await host.client.call('chat.resend', { message_id: messageId })
}

/** Take a waiting message back; gives its text to edit. */
export async function unqueue(messageId: string): Promise<string> {
  const host = selectedHost.value
  const chatId = selectedChatId.value
  if (!host || !chatId) return ''
  const { text } = await host.client.call('chat.unqueue', { chat_id: chatId, message_id: messageId })
  const st = chatState(host, chatId)
  st.messages = st.messages.filter((m) => m.id !== messageId)
  return text
}

const SHOT = 'bosun-shot:'
const BLANK = 'data:image/gif;base64,R0lGODlhAQABAAAAACH5BAEKAAEALAAAAAABAAEAAAICTAEAOw=='

/** The picture for an image block: stored screenshots are fetched from their host once. */
export function imageUrl(url: string): string {
  if (!url.startsWith(SHOT)) return url
  const host = selectedHost.value
  if (!host) return BLANK
  const id = url.slice(SHOT.length)
  const key = `${host.key}:${id}`
  if (app.shots[key] === undefined) {
    app.shots[key] = BLANK
    void host.client
      .call('shot.get', { id })
      .then((b64) => (app.shots[key] = pictureUrl(b64)))
      .catch(() => {
        // Shown as missing; asked again in a while (the host may only have been away).
        app.shots[key] = ''
        setTimeout(() => delete app.shots[key], 15_000)
      })
  }
  return app.shots[key]!
}

/** Show a worker's terminal (or a run command's, as `cmd:<name>`) in the Terminal mode. */
export function openWorker(workerId: string): void {
  app.terminal = workerId
  setView('terminal')
}

export const RUNNING = ['working', 'waiting']

export function stopTurn(): void {
  const host = selectedHost.value
  const chatId = selectedChatId.value
  if (host && chatId) void host.client.call('chat.cancel', { chat_id: chatId })
}

/** Show the open chat's memory (`/forget`): a bot's memory in the sheet, or a group's Overview, which holds its memory. */
export function openMemory(): void {
  const host = selectedHost.value
  const bot = selectedBot.value
  if (selectedGroup.value || !host || !bot) {
    setView('overview')
    return
  }
  // Loaded late: the sheet pulls in settings components that import this file.
  void import('./lib/sheet').then((m) => m.openMemory(host, bot.id))
}

// ---- clear chat ----
/** Chats being cleared, by `host:chat`: the bot is saving to memory. */
export const clearing = reactive<Record<string, boolean>>({})

/** The open chat is being cleared. */
export const isClearing = computed(() => !!app.sel && !!clearing[chatKey(app.sel.host, selectedChatId.value)])
/** Why a chat's last clear did not happen, by `host:chat`. */
export const clearErrors = reactive<Record<string, string>>({})
/** The open chat's. */
export const clearError = computed(() => (app.sel ? (clearErrors[chatKey(app.sel.host, selectedChatId.value)] ?? '') : ''))
/** The open chat can be cleared: it has messages and no turn runs in it. */
export const canClear = computed(() => {
  const msgs = selectedChat.value?.messages ?? []
  return msgs.length > 0 && !msgs.some((m) => m.status === 'streaming') && !isClearing.value
})

/** The owner asked to clear the open chat: ask first unless they said not to. */
export function requestClear(): void {
  if (selectedHost.value?.settings?.confirm_clear_chat === false) void clearChat()
  else app.clearOpen = true
}

/** Clear the open chat: the bot saves what matters to memory and the chat starts fresh. */
export async function clearChat(): Promise<void> {
  const host = selectedHost.value
  const chatId = selectedChatId.value
  if (!host || !chatId) return
  const key = chatKey(host.key, chatId)
  clearing[key] = true
  delete clearErrors[key]
  try {
    const divider = await host.client.call('chat.clear', { chat_id: chatId })
    const chat = app.chats[key]
    if (chat) mergeFresh(chat, [divider], PAGE)
    delete earlier[key]
  } catch (e) {
    clearErrors[key] = (e as Error).message
  } finally {
    delete clearing[key]
  }
}

/** Archived messages shown above a divider, by `host:chat`, oldest first. */
export const earlier = reactive<Record<string, { messages: Message[]; more: boolean }>>({})

/** Show (more of) what was cleared from the open chat. */
export async function loadEarlier(): Promise<void> {
  const host = selectedHost.value
  const chatId = selectedChatId.value
  if (!host || !chatId) return
  const key = chatKey(host.key, chatId)
  const have = earlier[key]
  const older = await host.client.call('chat.archive', { chat_id: chatId, before_seq: have?.messages[0]?.seq, limit: PAGE })
  earlier[key] = { messages: [...older, ...(have?.messages ?? [])], more: older.length === PAGE }
}

/** Ask before clearing a chat (kept by the daemon, so the phone follows it). */
export async function setConfirmClear(on: boolean): Promise<void> {
  const host = selectedHost.value ?? app.hosts.find((h) => h.local)
  if (!host) return
  host.settings = await host.client.call('settings.set', { confirm_clear_chat: on })
}

/** Let paired devices open shells on this computer (only this computer's own app may change it). */
export async function setDeviceShells(on: boolean): Promise<void> {
  const host = app.hosts.find((h) => h.local)
  if (!host) return
  host.settings = await host.client.call('settings.set', { device_shells: on })
}

export function answerCard(cardId: string, answer: string): void {
  const host = selectedHost.value
  if (!host) return cardFailed(cardId, 'This computer is not connected.')
  void host.client.call('card.answer', { card_id: cardId, answer }).catch((e: Error) => cardFailed(cardId, e.message))
}

export async function createBot(hostKey: string, params: Loose<BotCreate>): Promise<void> {
  const host = app.hosts.find((h) => h.key === hostKey)
  if (!host) return
  const bot = await host.client.call('bot.create', params)
  host.bots = await host.client.call('bot.list')
  if (bot.kind !== 'main') landHere(hostKey, `bot:${bot.id}`, bot.kind === 'automation' ? 'automation' : 'bot')
  await selectBot(hostKey, bot.id)
}

/** The main bot's name and colour when the app makes it. The owner can change both. */
export const MAIN_BOT = { name: 'Bosun', colour: '#44e3ff' }

/** Make a host's main bot (one a host) and open its chat. Returns what went wrong, if anything. */
export async function startMain(hostKey: string): Promise<string | null> {
  try {
    await createBot(hostKey, { ...MAIN_BOT, kind: 'main', hello: true })
    return null
  } catch (e) {
    const said = (e as Error).message
    // A host that has not been restarted since this was added does not know the kind.
    return /unknown variant/i.test(said) ? 'Restart Bosun on this computer to use it' : said
  }
}

/** Add a project. Its project manager comes with it and its chat opens. */
export async function addProject(hostKey: string, params: Methods['project.add'][0]): Promise<void> {
  const host = app.hosts.find((h) => h.key === hostKey)
  if (!host) return
  const added = await host.client.call('project.add', params)
  host.projects = await host.client.call('project.list')
  host.bots = await host.client.call('bot.list')
  landHere(hostKey, `bot:${added.bot.id}`, 'project')
  await selectBot(hostKey, added.bot.id)
}

/** Connect to the local daemon (the demo daemon in demo mode). Called once at start. */
export async function boot(): Promise<void> {
  setTheme(app.theme)
  applyChatLook()
  void window.bosunShell.crashed().then((c) => (app.crashed = c))
  const local = await window.bosunShell.local(app.trial ? 'trial' : app.demo ? 'demo' : 'own', app.trial)
  if ('error' in local) {
    app.error = local.error
    app.ready = true
    return
  }
  const host = addHost({ key: app.trial ? 'trial' : app.demo ? 'demo' : 'local', url: local.url, token: local.token, local: true })
  app.staleDaemon = local.stale ?? null
  void window.bosunShell.update().then((u) => (app.update = u))
  window.bosunShell.onUpdate((u) => (app.update = u))
  if (!app.demo && !app.trial) for (const saved of await window.bosunShell.hosts().catch(() => [])) addHost({ ...saved, local: false })
  const off = host.client.on('changed', () => {
    off()
    offState()
    clearTimeout(slow)
    // First read done (or under way): the app is usable.
    app.error = ''
    setTimeout(() => (app.ready = true), 0)
    if (app.staleDaemon) setTimeout(() => void swapStaleDaemon(host), 2000)
  })
  // Never a blank window: a daemon that refuses the app, or never answers, is said so.
  const offState = host.client.on('state', (state) => {
    if (state !== 'unauthorized') return
    app.error = "This computer's Bosun refused the app's key. Restart Bosun to make a new one."
    app.ready = true
  })
  const slow = setTimeout(() => {
    if (app.ready) return
    app.error = "This computer's Bosun is not answering."
    app.ready = true
  }, 20_000)
}

// ---- demo mode ----

/** Switch demo mode on or off. The app starts again against the other daemon; nothing is copied
 * between them. Off also stops the demo daemon, so the next demo starts with fresh data. */
export async function setDemo(on: boolean): Promise<void> {
  if (app.demoSwitching) return
  app.demoSwitching = true
  localStorage.setItem('bosun.demo', on ? '1' : '0')
  if (!on) await window.bosunShell.stopDemo()
  location.reload()
}

/** Try the first run: the app starts again on a daemon with an empty home, where Claude Code is a
 * stand-in that starts out `agent` ("ready", "signin" or "missing"). `''` leaves the trial. The
 * owner's data is not touched either way. */
export async function setTrial(agent: string): Promise<void> {
  if (app.demoSwitching) return
  app.demoSwitching = true
  await window.bosunShell.stopTrial()
  if (agent) localStorage.setItem('bosun.trial', agent)
  else localStorage.removeItem('bosun.trial')
  for (const key of ['bosun.side.trial', 'bosun.last.trial']) localStorage.removeItem(key)
  location.reload()
}

/** The first-run steps are over (finished or skipped): the plain empty screen shows from now on. */
export function endFirstRun(): void {
  app.firstRunDone = true
  if (!app.trial) localStorage.setItem('bosun.firstRun', 'done')
}

/** Restart Bosun: this computer's daemon stops and the app starts again with a fresh one. `quiet`:
 * only the daemon starts again and the window reloads. */
export async function restartAll(quiet = false): Promise<void> {
  if (app.restarting) return
  app.restarting = true
  await window.bosunShell.restartAll(quiet)
}

/** After an update the old daemon still runs. When nothing is working, the new one takes over
 * by itself, once per version; otherwise the owner picks the moment (the notice in the list). */
async function swapStaleDaemon(host: HostConn): Promise<void> {
  const stale = app.staleDaemon
  if (!stale || app.restarting) return
  const tried = 'bosun.daemonSwap'
  if (localStorage.getItem(tried) === stale.app) return
  const busy = host.bots.some((b) => RUNNING.includes(b.status)) || host.workers.some((w) => RUNNING.includes(w.status))
  if (busy) return
  localStorage.setItem(tried, stale.app)
  await restartAll(true)
}

/** Start the demo over with fresh sample data. */
export async function restartDemo(): Promise<void> {
  if (app.demoSwitching) return
  app.demoSwitching = true
  await window.bosunShell.stopDemo()
  location.reload()
}

