// The browser pane: one page per project bot, shown in the right panel's Browser tab.
//
// The owner can open more tabs. The host knows one page per bot: the active tab's. A bot's tools
// act on the active tab, a page a bot opens loads there, and switching tabs tells the host where
// the pane is now. The other tabs are this app's own and live until they are closed. They are
// kept across a restart: each comes back with its title and loads again when it is brought to
// the front, through the host like any address the owner types.
//
// The host holds what each pane should show; this file follows it. A pane that is open has a
// live browser here even while its bot is not on screen, so the bot can still read its page or
// take a picture of it: a bot's tool asks the host, the host queues a request, and this app
// takes it, carries it out in the pane's browser and answers.
import type { Pane, PaneRequest } from '@bosun/client'
import { reactive, watch } from 'vue'
import { type HostConn, app, attention, onChanged, selectedBot, selectedHost, setView } from '../store'
import { APP_DEVICE, shown, toHost, toLoad } from './paneUrl'

export { shown, toHost, toLoad }

/** The pane's own cookie jar. The main process lets a pane use no other. */
export const PARTITION = 'persist:bosun-pane'
/** The pane's session for a host: this computer's own has the first, each other host one of its own. */
export function partitionFor(host: { local: boolean; key: string }): string {
  if (host.local) return PARTITION
  let h = 5381
  for (const ch of host.key) h = ((h * 33) ^ ch.charCodeAt(0)) >>> 0
  return `${PARTITION}-${h.toString(36)}`
}

export interface LivePane {
  key: string
  hostKey: string
  botId: string
  pane: Pane
  /** Where the browser is right now, as the host knows the address. */
  url: string
  title: string
  loading: boolean
  /** Why the page did not load, if it did not. */
  failed: string
  /** Errors the page wrote to its console since it loaded. */
  errors: string[]
  canBack: boolean
  canForward: boolean
  /** The revision the browser was last pointed at. */
  shownRev: number
  /** A new tab with nothing loaded yet. */
  blank?: boolean
  /** A tab from before a restart: the address it opens when it comes to the front. */
  asleep?: string
}

/** Open tabs of this app's panes, by tab key: `host:bot` for a pane's first tab, `host:bot#n` for more. */
export const panes = reactive<Record<string, LivePane>>({})
/** Each bot's tabs, in order, and the one in front, by `host:bot`. */
export const tabs = reactive<Record<string, { list: string[]; active: string }>>({})
let tabSeq = 0
/** Where on screen the pane in view goes: the Browser tab's body. Empty key: none is in view. */
/** `tabW`: the Browser tab's width, even with no page in it (a new page starts at it). */
export const slot = reactive({ key: '', x: 0, y: 0, w: 0, h: 0, dragging: false, tabW: 0 })

const botKey = (host: HostConn, botId: string): string => `${host.key}:${botId}`
/** The key of a bot's tab in front: the one the host and the bot's tools mean. */
export const paneKey = (host: HostConn, botId: string): string => tabs[botKey(host, botId)]?.active ?? botKey(host, botId)
/** A bot's tabs, in order. */
export const tabsOf = (host: HostConn, botId: string): LivePane[] => (tabs[botKey(host, botId)]?.list ?? []).flatMap((k) => (panes[k] ? [panes[k]] : []))

/** Origins on this computer the owner opened in a pane of another machine's host (`APP_DEVICE`). */
const ownerDevice = new Set<string>()
const deviceOrigin = (src: string): string => {
  try {
    const u = new URL(src)
    return u.hostname === APP_DEVICE ? u.origin : ''
  } catch {
    return ''
  }
}

// ---- tabs kept across restarts ----

interface SavedTabs {
  list: { address: string; title: string }[]
  active: number
}
const SAVED = 'bosun.paneTabs'
/** Each bot's tabs as last seen, by `host:bot`. Only bots with two or more are in it. */
const saved: Record<string, SavedTabs> = (() => {
  try {
    const v: unknown = JSON.parse(localStorage.getItem(SAVED) ?? '{}')
    return v && typeof v === 'object' ? (v as Record<string, SavedTabs>) : {}
  } catch {
    return {}
  }
})()
/** Sample data and trials keep nothing. */
const keeps = (): boolean => !app.demo && !app.trial
function remember(): void {
  if (!keeps()) return
  for (const [bk, t] of Object.entries(tabs)) {
    const host = app.hosts.find((h) => bk.startsWith(`${h.key}:`))
    const list = t.list.flatMap((k) => {
      const e = panes[k]
      const address = e?.asleep ?? (e && host && e.url ? shown(host, e.url) : '')
      return e && address ? [{ key: k, address, title: e.title }] : []
    })
    if (list.length > 1) saved[bk] = { list: list.map(({ address, title }) => ({ address, title })), active: Math.max(0, list.findIndex((x) => x.key === t.active)) }
    else delete saved[bk]
  }
  localStorage.setItem(SAVED, JSON.stringify(saved))
}
/** A bot's pane is seen for the first time since the app started: its other tabs come back, asleep. */
function wake(host: HostConn, pane: Pane): { list: string[]; active: string } {
  const bk = botKey(host, pane.bot_id)
  const was = keeps() ? saved[bk] : undefined
  const list = Array.isArray(was?.list) ? was.list.filter((x) => x && typeof x.address === 'string' && x.address) : []
  if (list.length < 2) return { list: [bk], active: bk }
  const front = Math.min(Math.max(0, Number(was?.active) || 0), list.length - 1)
  const keys = list.map((x, i) => {
    if (i === front) return bk
    const key = `${bk}#${++tabSeq}`
    panes[key] = {
      key,
      hostKey: host.key,
      botId: pane.bot_id,
      pane: { bot_id: pane.bot_id, open: true, url: '', src: 'about:blank', title: '', rev: pane.rev },
      url: '',
      title: String(x.title || x.address),
      loading: false,
      failed: '',
      errors: [],
      canBack: false,
      canForward: false,
      shownRev: pane.rev,
      blank: true,
      asleep: x.address,
    }
    return key
  })
  return { list: keys, active: bk }
}

function place(host: HostConn, pane: Pane): void {
  // Another machine's host may not point this computer's browser at this computer's own
  // servers: only at one the owner opened here first.
  const own = deviceOrigin(pane.src)
  if (!host.local && own && !ownerDevice.has(own)) pane = { ...pane, src: 'about:blank' }
  const bk = botKey(host, pane.bot_id)
  if (!pane.open) {
    for (const k of tabs[bk]?.list ?? [bk]) delete panes[k]
    delete tabs[bk]
    // A closed pane has no tabs to bring back.
    if (keeps() && saved[bk]) {
      delete saved[bk]
      localStorage.setItem(SAVED, JSON.stringify(saved))
    }
    return
  }
  const t = (tabs[bk] ??= wake(host, pane))
  const key = t.active
  const old = panes[key]
  if (old) {
    if (old.blank && pane.rev !== old.pane.rev) old.blank = false
    old.pane = pane
  } else
    panes[key] = {
      key,
      hostKey: host.key,
      botId: pane.bot_id,
      pane,
      url: toHost(host, toLoad(host, pane.src)),
      title: pane.title,
      loading: true,
      failed: '',
      errors: [],
      canBack: false,
      canForward: false,
      shownRev: pane.rev,
    }
}

/** Read a bot's pane from its host. `follow`: someone just changed it, so bring it on screen if its bot is. */
export async function syncPane(host: HostConn, botId: string, follow = false): Promise<void> {
  const before = panes[paneKey(host, botId)]?.pane.rev ?? -1
  const pane = await host.client.call('pane.get', { bot_id: botId }).catch(() => null)
  if (!pane) return
  place(host, pane)
  // The bot opened a page: the panel goes there unless the owner is busy in another mode.
  if (follow && pane.open && pane.rev !== before) {
    const bot = host.bots.find((b) => b.id === botId)
    attention('browser', `${host.key}:${botId}`, bot?.name ?? 'the agent')
  }
}

/** The owner opens a page: an address, or a file of the project. Gives back what went wrong, if anything. */
export async function openInPane(host: HostConn, botId: string, url: string): Promise<string> {
  try {
    const pane = await host.client.call('pane.open', { bot_id: botId, url })
    const own = deviceOrigin(pane.src)
    if (own) ownerDevice.add(own)
    place(host, pane)
    if (selectedHost.value === host && selectedBot.value?.id === botId) setView('browser')
    return ''
  } catch (e) {
    return e instanceof Error ? e.message : String(e)
  }
}

/** The host is told where the pane is now: the address of the tab in front. */
function reportTab(host: HostConn, e: LivePane): void {
  const own = deviceOrigin(e.url)
  if (own) ownerDevice.add(own)
  if (/^https?:/.test(e.url)) void host.client.call('pane.report', { bot_id: e.botId, url: e.url, title: e.title }).catch(() => {})
}

/** Bring a tab to the front. It keeps its page: only the host is told. */
export function switchTab(host: HostConn, botId: string, key: string): void {
  const t = tabs[botKey(host, botId)]
  const e = panes[key]
  if (!t || !e || t.active === key) return
  // The tab takes the pane's current revision without loading anything.
  const rev = panes[t.active]?.pane.rev ?? e.pane.rev
  e.shownRev = rev
  e.pane = { ...e.pane, rev }
  t.active = key
  // A tab from before a restart loads now, as if its address were typed.
  if (e.asleep) {
    const address = e.asleep
    e.asleep = undefined
    void openInPane(host, botId, address).then((wrong) => wrong && (e.failed = wrong))
    return
  }
  reportTab(host, e)
}

/** A new, empty tab in front. Nothing happens while the pane is closed: its empty page is the new tab. */
export function newTab(host: HostConn, botId: string): void {
  const t = tabs[botKey(host, botId)]
  if (!t) return
  const front = panes[t.active]
  const rev = front?.pane.rev ?? 0
  const key = `${botKey(host, botId)}#${++tabSeq}`
  panes[key] = {
    key,
    hostKey: host.key,
    botId,
    pane: { bot_id: botId, open: true, url: '', src: 'about:blank', title: '', rev },
    url: '',
    title: '',
    loading: false,
    failed: '',
    errors: [],
    canBack: false,
    canForward: false,
    shownRev: rev,
    blank: true,
  }
  t.list.push(key)
  t.active = key
}

/** Close one tab. The last one closes the pane. */
export async function closeTab(host: HostConn, botId: string, key: string): Promise<void> {
  const t = tabs[botKey(host, botId)]
  if (!t || t.list.length <= 1) return closePane(host, botId)
  const at = t.list.indexOf(key)
  if (at < 0) return
  if (t.active === key) switchTab(host, botId, t.list[at + 1] ?? t.list[at - 1]!)
  t.list.splice(at, 1)
  delete panes[key]
}

/** Whether this tab is the one its host knows. */
export const isFront = (e: LivePane): boolean => (tabs[`${e.hostKey}:${e.botId}`]?.active ?? e.key) === e.key

export async function closePane(host: HostConn, botId: string): Promise<void> {
  const pane = await host.client.call('pane.close', { bot_id: botId }).catch(() => null)
  if (pane) place(host, pane)
}

// ---- what bots ask of a pane ----

/** What a pane's browser can be told to do. */
export interface PaneHands {
  carryOut: (r: PaneRequest) => Promise<unknown>
  back: () => void
  forward: () => void
  /** Load the page again, or stop loading it. */
  reload: () => void
}
const hands = new Map<string, PaneHands>()
/** A pane's browser says it is there. */
export function servePane(key: string, its: PaneHands | null): void {
  if (its) hands.set(key, its)
  else hands.delete(key)
}
/** The toolbar's buttons. */
export function paneDo(key: string, what: 'back' | 'forward' | 'reload'): void {
  hands.get(key)?.[what]()
}

const sleep = (ms: number): Promise<void> => new Promise((r) => setTimeout(r, ms))

async function carryOut(host: HostConn, r: PaneRequest): Promise<void> {
  const key = paneKey(host, r.bot_id)
  let ok = true
  let value: unknown = null
  try {
    if (!panes[key]) await syncPane(host, r.bot_id)
    if (!panes[key]) throw new Error('The browser pane is closed.')
    // An empty tab in front: the page a bot just opened may be on its way.
    if (panes[key].blank) await syncPane(host, r.bot_id)
    if (panes[key]?.blank) {
      if (r.kind === 'where') value = 'about:blank'
      else throw new Error('The tab in front is empty. Open a page with browser_open first.')
      await host.client.call('pane.done', { id: r.id, ok, value }).catch(() => {})
      return
    }
    // Its browser is made on the next draw.
    for (let i = 0; i < 100 && !hands.has(key); i++) await sleep(50)
    const its = hands.get(key)
    if (!its) throw new Error('The browser pane did not start.')
    value = (await its.carryOut(r)) ?? null
  } catch (e) {
    ok = false
    value = e instanceof Error ? e.message : String(e)
  }
  await host.client.call('pane.done', { id: r.id, ok, value }).catch(() => {})
}

async function take(host: HostConn): Promise<void> {
  const list = await host.client.call('pane.take').catch(() => [])
  for (const r of list) void carryOut(host, r)
}

onChanged((hostKey, topic) => {
  const host = app.hosts.find((h) => h.key === hostKey)
  if (!host) return
  if (topic.startsWith('pane:')) void syncPane(host, topic.slice(5), true)
  else if (topic === 'pane-requests' || topic === '*') void take(host)
  // After a reconnect the host may have changed its mind about any pane.
  if (topic === '*') for (const p of Object.values(panes)) if (p.hostKey === hostKey && isFront(p)) void syncPane(host, p.botId)
})

// Tabs and where they are, written down a moment after they change.
let saving = 0
watch(
  () => Object.entries(tabs).map(([bk, t]) => [bk, t.active, ...t.list.map((k) => `${panes[k]?.asleep ?? panes[k]?.url ?? ''}\n${panes[k]?.title ?? ''}`)]),
  () => {
    window.clearTimeout(saving)
    saving = window.setTimeout(remember, 300)
  },
  { deep: true },
)
