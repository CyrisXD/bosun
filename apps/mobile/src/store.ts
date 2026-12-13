// The phone's state. Each daemon owns its truth; this is a cache of what the screens show,
// re-read when a daemon signals a change. Logic stays thin: connections, the protocol and the way
// a reply streams come from @bosun/client.
import {
  type Attachment, BosunClient, type Bot, type ChatEvent, type ChatState, type ConnState, type Group, type HostInfo, type Item, type MentionRef, type PendingCard, type Project,
  type Routine, RpcError, type SideLayout, UNAUTHORIZED, type Worker, chatEvents, isOldPairLink, mergeFresh, parsePairLink, upsertMessage,
} from '@bosun/client'
import { cardFailed, cardText, pictureUrl } from '@bosun/ui'
import { type Raw, computed, markRaw, reactive } from 'vue'
import { mark, measuring } from './measure'
import { type SavedHost, loadHosts, saveHosts } from './storage'

export interface Host {
  key: string
  url: string
  token: string
  client: Raw<BosunClient>
  state: ConnState
  info: HostInfo | null
  /** The first full read is in. */
  loaded: boolean
  bots: Bot[]
  groups: Group[]
  projects: Project[]
  items: Item[]
  routines: Routine[]
  workers: Worker[]
  cards: PendingCard[]
  /** How the owner arranged the bot list on the Mac (null until read). */
  side: SideLayout | null
}

export type Screen =
  | { name: 'chat'; host: string; chatId: string; botId: string; groupId: string }
  | { name: 'project'; host: string; projectId: string }
  | { name: 'diff'; host: string; projectId: string; workerId: string }
  | { name: 'terminal'; host: string; workerId: string }
  | { name: 'pair' }

export type Tab = 'home' | 'usage' | 'settings'

const PAGE = 60

export const app = reactive({
  ready: false,
  hosts: [] as Host[],
  tab: 'home' as Tab,
  /** Screens pushed over the tabs; the last one is on screen. */
  stack: [] as Screen[],
  chats: {} as Record<string, ChatState>,
  theme: (localStorage.getItem('bosun.theme') ?? 'dark') as 'dark' | 'light',
  /** Sections of Home folded on this phone. */
  folded: JSON.parse(localStorage.getItem('bosun.folded') ?? '[]') as string[],
  /** A card that just arrived somewhere else in the app. */
  banner: null as null | { host: string; card: PendingCard; text: string; who: string },
  /** The last save of the hosts failed (no Keychain access). */
  unsaved: false,
  /** Goes up when usage changes on a host. */
  usageTick: 0,
  /** Goes up when a project's repo or a worker changes. */
  gitTick: 0,
})

export const top = computed<Screen | null>(() => app.stack[app.stack.length - 1] ?? null)
export const hostOf = (key: string): Host | null => app.hosts.find((h) => h.key === key) ?? null

export function push(screen: Screen): void {
  app.stack.push(screen)
}
export function pop(): void {
  app.stack.pop()
}

/** Fold or unfold a section of Home (this phone only). */
export function toggleFolded(id: string): void {
  const i = app.folded.indexOf(id)
  if (i >= 0) app.folded.splice(i, 1)
  else app.folded.push(id)
  localStorage.setItem('bosun.folded', JSON.stringify(app.folded))
}

export function setTheme(theme: 'dark' | 'light'): void {
  app.theme = theme
  localStorage.setItem('bosun.theme', theme)
  document.documentElement.dataset.theme = theme
  document.querySelector('meta[name="theme-color"]')?.setAttribute('content', theme === 'dark' ? '#0b0c0e' : '#ffffff')
}

export function chatKey(host: string, chatId: string): string {
  return `${host}:${chatId}`
}

// ---- what needs the owner ----

export interface Need {
  key: string
  host: Host
  bot: Bot | null
  /** A card to answer, or an item marked "needs you". */
  card: PendingCard | null
  item: Item | null
  text: string
  at: number
}

export { cardText }

export const needs = computed<Need[]>(() => {
  const list: Need[] = []
  for (const host of app.hosts) {
    const bot = (id: string) => host.bots.find((b) => b.id === id) ?? null
    for (const card of host.cards) list.push({ key: `${host.key}:${card.card_id}`, host, bot: bot(card.bot_id), card, item: null, text: cardText(card), at: card.created_at })
    for (const item of host.items) {
      if (item.status === 'needs_you') list.push({ key: `${host.key}:${item.id}`, host, bot: bot(item.bot_id), card: null, item, text: item.title, at: item.updated_at })
    }
  }
  return list.sort((a, b) => b.at - a.at)
})

// ---- hosts ----

const live = chatEvents()
/** Cards the phone has already shown, so only a new one raises the banner. */
const seen = new Set<string>()
let bannerTimer = 0

function noteCards(host: Host, cards: PendingCard[], first: boolean): void {
  for (const card of cards) {
    const key = `${host.key}:${card.card_id}`
    if (seen.has(key)) continue
    seen.add(key)
    const t = top.value
    const onScreen = t?.name === 'chat' && t.host === host.key && t.chatId === card.chat_id
    if (first || onScreen || document.visibilityState !== 'visible') continue
    app.banner = { host: host.key, card, text: cardText(card), who: host.bots.find((b) => b.id === card.bot_id)?.name ?? 'A bot' }
    window.clearTimeout(bannerTimer)
    bannerTimer = window.setTimeout(() => (app.banner = null), 6000)
  }
  host.cards = cards
}

async function refresh(host: Host, topic: string): Promise<void> {
  const c = host.client
  const all = topic === '*'
  try {
    if (all || topic === 'bots') host.bots = await c.call('bot.list')
    if (all || topic === 'groups') host.groups = await c.call('group.list')
    if (all || topic === 'projects') host.projects = await c.call('project.list')
    if (all || topic === 'items') host.items = await c.call('item.list', {})
    if (all || topic === 'routines') host.routines = await c.call('routine.list', {})
    if (all || topic === 'workers') host.workers = await c.call('worker.list', {})
    if (all || topic === 'cards') noteCards(host, await c.call('card.pending'), !host.loaded)
    if (all || topic === 'host') host.info = await c.call('host.info')
    if (all || topic === 'side') host.side = await c.call('side.get').catch(() => host.side)
    if (all || topic === 'usage') app.usageTick++
    if (all || topic === 'workers' || topic.startsWith('git:') || topic.startsWith('files:')) app.gitTick++
    if (topic.startsWith('chat:')) await reloadChat(host, topic.slice(5))
    if (all) {
      for (const key of Object.keys(app.chats)) if (key.startsWith(`${host.key}:`)) await reloadChat(host, key.slice(host.key.length + 1))
      if (!host.loaded) mark('host-loaded')
      host.loaded = true
    }
  } catch {
    // A dropped connection is handled by the client's reconnect; the re-read happens then.
  }
}

function addHost(def: SavedHost): Host {
  const client = markRaw(new BosunClient({ url: def.url, token: def.token }))
  const host = reactive<Host>({ ...def, client, state: 'connecting', info: null, loaded: false, bots: [], groups: [], projects: [], items: [], routines: [], workers: [], cards: [], side: null }) as Host
  app.hosts.push(host)
  client.on('state', (s) => {
    host.state = s
    mark(`host-${s}`)
  })
  client.on('changed', (topic) => void refresh(host, topic))
  client.on('chat', (chatId, event) => onChatEvent(host, chatId, event))
  void client
    .connect()
    .then((info) => (host.info = info))
    .catch(() => {})
  return host
}

function persist(): void {
  // A failed save must be seen: the host would be gone after a restart.
  saveHosts(app.hosts.map(({ key, url, token }) => ({ key, url, token }))).then(
    () => (app.unsaved = false),
    () => (app.unsaved = true),
  )
}

function deviceName(): string {
  const ua = navigator.userAgent
  return `Bosun on ${/iPad/.test(ua) ? 'iPad' : /iPhone/.test(ua) ? 'iPhone' : /Android/.test(ua) ? 'Android' : 'a phone'}`
}

/** Add a host from a pairing link. The link's one-time code is traded for this phone's own token. */
export async function pairHost(link: string): Promise<Host> {
  if (isOldPairLink(link)) throw new Error('This link is from an older Bosun. Make a new one on that host: Settings, Hosts.')
  const parsed = parsePairLink(link)
  if (!parsed) throw new Error('That is not a Bosun pairing link.')
  if (app.hosts.some((h) => h.url === parsed.url)) throw new Error('That host is already here.')
  const probe = new BosunClient({ url: parsed.url, token: '', pair: { code: parsed.code, name: deviceName() }, reconnect: false })
  let info: HostInfo
  try {
    info = await Promise.race([probe.connect(), new Promise<never>((_, reject) => setTimeout(() => reject(new Error('timeout')), 8000))])
  } catch (e) {
    probe.close()
    throw new Error(
      e instanceof RpcError && e.code === UNAUTHORIZED
        ? 'That host refused the link: it has expired or was already used. Make a new one there.'
        : 'Could not reach that host. Check that this phone is on the same Tailscale network.',
    )
  }
  const token = probe.token
  if (app.hosts.some((h) => h.info?.id === info.id)) {
    await probe.call('device.leave').catch(() => {})
    probe.close()
    throw new Error(`${info.name} is already here.`)
  }
  probe.close()
  const host = addHost({ key: `h_${info.id}`, url: parsed.url, token })
  persist()
  return host
}

/** Drop a host from this phone and hand its access back. */
export async function forgetHost(key: string): Promise<void> {
  const i = app.hosts.findIndex((h) => h.key === key)
  if (i < 0) return
  const host = app.hosts[i]!
  if (host.state === 'open') await Promise.race([host.client.call('device.leave').catch(() => {}), new Promise((r) => setTimeout(r, 1500))])
  host.client.close()
  app.hosts.splice(i, 1)
  app.stack = app.stack.filter((s) => s.name === 'pair' || s.host !== key)
  for (const k of Object.keys(app.chats)) if (k.startsWith(`${key}:`)) delete app.chats[k]
  persist()
}

/** Read everything again on every host (pull to refresh, and coming back to the app). */
export async function refreshAll(): Promise<void> {
  await Promise.all(
    app.hosts.map((h) => {
      if (h.state === 'open') return refresh(h, '*')
      if (h.state === 'closed') return h.client.connect().then(() => undefined, () => undefined)
      return undefined
    }),
  )
}

// ---- chats ----

async function reloadChat(host: Host, chatId: string): Promise<void> {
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

/**
 * Clear a chat: the bot saves what matters to memory and the chat starts fresh. Asks first
 * unless the owner said not to (the daemon keeps that, for the desktop too).
 * Returns false when the owner said no.
 */
export async function clearChat(host: Host, chatId: string, ask: (q: string) => boolean): Promise<boolean> {
  const settings = await host.client.call('settings.get').catch(() => null)
  if (settings?.confirm_clear_chat !== false && !ask('Clear chat? Bosun will save what matters to memory and start a fresh chat.')) return false
  const divider = await host.client.call('chat.clear', { chat_id: chatId })
  const chat = app.chats[chatKey(host.key, chatId)]
  if (chat) mergeFresh(chat, [divider], PAGE)
  return true
}

function onChatEvent(host: Host, chatId: string, e: ChatEvent): void {
  if (e.type === 'text') mark('text-in')
  const chat = app.chats[chatKey(host.key, chatId)]
  if (chat) live.apply(chat, e)
}

/** Open a bot's or a group's chat. */
export async function openChat(host: Host, target: { bot?: Bot; group?: Group }): Promise<void> {
  const chatId = target.group?.id ?? target.bot?.chat_id
  if (!chatId) return
  mark('chat-open')
  const key = chatKey(host.key, chatId)
  const chat = (app.chats[key] ??= { messages: [], loaded: false, more: false })
  push({ name: 'chat', host: host.key, chatId, botId: target.bot?.id ?? '', groupId: target.group?.id ?? '' })
  await host.client.call('chat.subscribe', { chat_id: chatId }).catch(() => {})
  if (!chat.loaded) await reloadChat(host, chatId).catch(() => {})
}

export async function loadOlder(host: Host, chatId: string, all = false): Promise<number> {
  const chat = app.chats[chatKey(host.key, chatId)]
  if (!chat?.more) return 0
  let added = 0
  do {
    const older = await host.client.call('chat.messages', { chat_id: chatId, before_seq: chat.messages[0]?.seq, limit: all ? 500 : PAGE })
    chat.messages.unshift(...older)
    chat.more = older.length === (all ? 500 : PAGE)
    added += older.length
  } while (all && chat.more)
  return added
}

export async function send(host: Host, chatId: string, text: string, attachments: Attachment[] = [], mentions: MentionRef[] = [], skill?: string): Promise<void> {
  const m = await host.client.call('chat.send', { chat_id: chatId, text, attachments, mentions, ...(skill ? { skill } : {}) })
  const chat = app.chats[chatKey(host.key, chatId)]
  if (chat) upsertMessage(chat, m)
}

export function answerCard(host: Host, cardId: string, answer: string): void {
  void host.client.call('card.answer', { card_id: cardId, answer }).catch((e: Error) => cardFailed(cardId, e.message))
}

/** A stored screenshot's picture, fetched from its host once. */
const shots = reactive<Record<string, string>>({})
const BLANK = 'data:image/gif;base64,R0lGODlhAQABAAAAACH5BAEKAAEALAAAAAABAAEAAAICTAEAOw=='
export function imageUrl(host: Host, url: string): string {
  if (!url.startsWith('bosun-shot:')) return url
  const id = url.slice('bosun-shot:'.length)
  const key = `${host.key}:${id}`
  if (shots[key] === undefined) {
    shots[key] = BLANK
    void host.client
      .call('shot.get', { id })
      .then((b64) => (shots[key] = pictureUrl(b64)))
      .catch(() => (shots[key] = ''))
  }
  return shots[key]!
}

export const RUNNING = ['working', 'waiting']

/** Start: connect to every host this phone knows. */
export async function boot(): Promise<void> {
  setTheme(app.theme)
  for (const saved of await loadHosts()) addHost(saved)
  app.ready = true
  mark('ready')
  if (measuring) void import('./trial').then((t) => t.run())
  // Coming back to the app: sockets may have died while it was in the background.
  document.addEventListener('visibilitychange', () => {
    if (document.visibilityState !== 'visible') return
    mark('resumed', { states: app.hosts.map((h) => h.state) })
    void refreshAll().then(() => mark('resume-fresh', { states: app.hosts.map((h) => h.state) }))
  })
}
