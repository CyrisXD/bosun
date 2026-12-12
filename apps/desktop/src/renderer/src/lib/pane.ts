// The browser pane: one page per project bot, shown in the right panel's Browser tab.
//
// The host holds what each pane should show; this file follows it. A pane that is open has a
// live browser here even while its bot is not on screen, so the bot can still read its page or
// take a picture of it: a bot's tool asks the host, the host queues a request, and this app
// takes it, carries it out in the pane's browser and answers.
import type { Pane, PaneRequest } from '@bosun/client'
import { reactive } from 'vue'
import { type HostConn, app, onChanged, selectedBot, selectedHost, setView } from '../store'

/** The pane's own cookie jar. The main process lets a pane use no other. */
export const PARTITION = 'persist:bosun-pane'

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
}

/** Open panes of this app, by `host:bot`. */
export const panes = reactive<Record<string, LivePane>>({})
/** Where on screen the pane in view goes: the Browser tab's body. Empty key: none is in view. */
export const slot = reactive({ key: '', x: 0, y: 0, w: 0, h: 0, dragging: false })

export const paneKey = (host: HostConn, botId: string): string => `${host.key}:${botId}`

const httpBase = (host: HostConn): string => host.url.replace(/^ws/, 'http').replace(/\/rpc$/, '')
const isLoop = (name: string): boolean => name === 'localhost' || name === '127.0.0.1' || name === '[::1]' || name.endsWith('.localhost')

/** How this computer's own `localhost` is named to a host on another machine, which must not take it for its own. */
const APP_DEVICE = 'owner-device.invalid'

/** What the browser loads for a pane's `src`. On another machine's host, its `localhost` is that machine. */
export function toLoad(host: HostConn, src: string): string {
  if (src.startsWith('/')) return httpBase(host) + src
  if (host.local) return src
  try {
    const u = new URL(src)
    if (u.hostname === APP_DEVICE) {
      u.hostname = 'localhost'
      return u.toString()
    }
    if (isLoop(u.hostname)) {
      u.hostname = new URL(httpBase(host)).hostname
      return u.toString()
    }
  } catch {
    // Not an address: the browser will say so.
  }
  return src
}

/** The browser's address as the host knows it: the reverse of `toLoad`. */
export function toHost(host: HostConn, actual: string): string {
  if (host.local) return actual
  try {
    const u = new URL(actual)
    const base = new URL(httpBase(host))
    // A page on this computer is not one of the host's: the host is told so, and asks nothing of it.
    if (isLoop(u.hostname) && !isLoop(base.hostname)) {
      u.hostname = APP_DEVICE
      return u.toString()
    }
    if (u.hostname === base.hostname) {
      u.hostname = 'localhost'
      return u.toString()
    }
  } catch {
    // As it is.
  }
  return actual
}

/** An address as the owner reads it: a project file by its path, anything else as it is. */
export function shown(host: HostConn, url: string): string {
  if (url.includes(APP_DEVICE)) return `${url.replace(APP_DEVICE, 'localhost')} (this computer)`
  const files = `${httpBase(host)}/files/`
  url = filesAsLoaded(host, url)
  if (url.startsWith(files)) {
    const rest = url.slice(files.length)
    const path = rest.slice(rest.indexOf('/') + 1)
    try {
      return decodeURIComponent(path)
    } catch {
      return path
    }
  }
  return url.replace(/^http:\/\/(localhost|127\.0\.0\.1)(?=[:/])/, '$1').replace(/^localhost(:\d+)\/$/, 'localhost$1')
}

/** A project file's address as the host names it (`localhost`), put back to how it is loaded. */
function filesAsLoaded(host: HostConn, url: string): string {
  try {
    const u = new URL(url)
    const base = new URL(httpBase(host))
    if (!host.local && isLoop(u.hostname) && u.port === base.port && u.pathname.startsWith('/files/')) return toLoad(host, url)
  } catch {
    // As it is.
  }
  return url
}

function place(host: HostConn, pane: Pane): void {
  const key = paneKey(host, pane.bot_id)
  const old = panes[key]
  if (!pane.open) {
    delete panes[key]
    return
  }
  if (old) old.pane = pane
  else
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
  // Not out from under an owner who is in the middle of Settings or Source control.
  const busy = app.panelOpen && (app.view === 'settings' || app.view === 'source')
  if (follow && !busy && pane.open && pane.rev !== before && selectedHost.value === host && selectedBot.value?.id === botId) setView('browser')
}

/** The owner opens a page: an address, or a file of the project. Gives back what went wrong, if anything. */
export async function openInPane(host: HostConn, botId: string, url: string): Promise<string> {
  try {
    place(host, await host.client.call('pane.open', { bot_id: botId, url }))
    if (selectedHost.value === host && selectedBot.value?.id === botId) setView('browser')
    return ''
  } catch (e) {
    return e instanceof Error ? e.message : String(e)
  }
}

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
  if (topic === '*') for (const p of Object.values(panes)) if (p.hostKey === hostKey) void syncPane(host, p.botId)
})
