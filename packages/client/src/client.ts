import type { ChatEvent, HostInfo } from './generated/proto'
import type { Method, Params, Result } from './methods'

export type ConnState = 'connecting' | 'open' | 'closed' | 'unauthorized'

export class RpcError extends Error {
  constructor(
    public code: number,
    message: string,
  ) {
    super(message)
  }
}

export interface ClientEvents {
  /** Something under `topic` changed: re-read it. `*` means re-read everything. */
  changed: (topic: string) => void
  chat: (chatId: string, event: ChatEvent) => void
  state: (state: ConnState) => void
}

interface SocketLike {
  send(data: string): void
  close(): void
  onopen: ((ev: unknown) => void) | null
  onmessage: ((ev: { data: unknown }) => void) | null
  onclose: ((ev: unknown) => void) | null
  onerror: ((ev: unknown) => void) | null
}

export interface ClientOptions {
  url: string
  /** This device's token for the host. Empty while pairing: `pair` fills it in. */
  token: string
  /** A pairing link's one-time code and this device's name: the first connect pairs with them. */
  pair?: { code: string; name: string }
  /** Reconnect after a drop. Default true. */
  reconnect?: boolean
  /** For tests. Defaults to the global WebSocket. */
  socket?: (url: string) => SocketLike
}

export const UNAUTHORIZED = -32001
/** Quiet this long, the connection is asked whether it is still there; no answer in `ANSWER_MS`, it is closed. */
const BEAT_MS = 30_000
const ANSWER_MS = 10_000
/** A write based on an older version than the one stored (`side.set`). */
export const SIDE_CONFLICT = -32009

/** One connection to one daemon: typed calls, change signals and live chat events. */
export class BosunClient {
  state: ConnState = 'closed'
  host: HostInfo | null = null
  private ws: SocketLike | null = null
  private nextId = 1
  private pending = new Map<number, { resolve: (v: unknown) => void; reject: (e: Error) => void }>()
  private listeners: { [K in keyof ClientEvents]: Set<ClientEvents[K]> } = {
    changed: new Set(),
    chat: new Set(),
    state: new Set(),
  }
  private subs = new Set<string>()
  private retry = 0
  private timer: ReturnType<typeof setTimeout> | null = null
  private stopped = false
  private beat: ReturnType<typeof setInterval> | null = null
  private heard = 0

  constructor(private opts: ClientOptions) {}

  on<K extends keyof ClientEvents>(event: K, fn: ClientEvents[K]): () => void {
    this.listeners[event].add(fn)
    return () => this.listeners[event].delete(fn)
  }

  private emit<K extends keyof ClientEvents>(event: K, ...args: Parameters<ClientEvents[K]>): void {
    for (const fn of this.listeners[event]) (fn as (...a: unknown[]) => void)(...args)
  }

  private setState(state: ConnState): void {
    if (this.state === state) return
    this.state = state
    this.emit('state', state)
  }

  /** This device's token for the host (set by pairing). */
  get token(): string {
    return this.opts.token
  }

  /** Open the socket and authenticate. Resolves with the host once ready. */
  connect(): Promise<HostInfo> {
    this.stopped = false
    return new Promise((resolve, reject) => {
      this.setState('connecting')
      const make = this.opts.socket ?? ((url: string) => new WebSocket(url) as unknown as SocketLike)
      let ws: SocketLike
      try {
        ws = make(this.opts.url)
      } catch (e) {
        this.setState('closed')
        reject(e as Error)
        return
      }
      this.ws = ws
      let settled = false
      ws.onopen = () => {
        const pairing = this.opts.token ? undefined : this.opts.pair
        void (pairing ? this.raw('pair', pairing) : this.raw('auth', { token: this.opts.token }))
          .then((r) => {
            // Pairing answers with the token this device uses from now on.
            const token = (r as { token?: string }).token
            if (pairing && token) this.opts.token = token
            this.host = (r as { host: HostInfo }).host
            this.retry = 0
            this.setState('open')
            this.watch(ws)
            // After a reconnect: restore live subscriptions and have the app re-read.
            for (const chat of this.subs) void this.raw('chat.subscribe', { chat_id: chat }).catch(() => {})
            settled = true
            resolve(this.host)
            this.emit('changed', '*')
          })
          .catch((e: Error) => {
            settled = true
            if (e instanceof RpcError && e.code === UNAUTHORIZED) {
              this.stopped = true
              this.setState('unauthorized')
            }
            reject(e)
          })
      }
      ws.onmessage = (ev) => this.onMessage(String(ev.data))
      ws.onclose = () => {
        if (this.ws !== ws) return
        this.ws = null
        if (this.beat) clearInterval(this.beat)
        this.beat = null
        for (const p of this.pending.values()) p.reject(new RpcError(0, 'connection closed'))
        this.pending.clear()
        if (this.state !== 'unauthorized') this.setState('closed')
        if (!settled) reject(new RpcError(0, 'could not connect'))
        if (!this.stopped && this.opts.reconnect !== false) {
          const wait = Math.min(5000, 250 * 2 ** this.retry++)
          this.timer = setTimeout(() => void this.connect().catch(() => {}), wait)
        }
      }
      ws.onerror = () => {}
    })
  }

  /** A socket can sit half-open for minutes after sleep or a network change, and every call on it
   * waits. When nothing has been heard for a while, ask; no answer soon closes it, which rejects what
   * waits and reconnects. */
  private watch(ws: SocketLike): void {
    if (this.beat) clearInterval(this.beat)
    this.heard = Date.now()
    this.beat = setInterval(() => {
      if (this.ws !== ws || Date.now() - this.heard < BEAT_MS) return
      const asked = Date.now()
      void this.raw('host.info', null).catch(() => {})
      setTimeout(() => {
        if (this.ws === ws && this.heard < asked) {
          ws.onclose?.({})
          ws.close()
        }
      }, ANSWER_MS)
    }, BEAT_MS)
  }

  close(): void {
    this.stopped = true
    if (this.beat) clearInterval(this.beat)
    if (this.timer) clearTimeout(this.timer)
    this.ws?.close()
  }

  private onMessage(data: string): void {
    this.heard = Date.now()
    let msg: { id?: number; method?: string; params?: unknown; result?: unknown; error?: { code: number; message: string } }
    try {
      msg = JSON.parse(data)
    } catch {
      return
    }
    if (msg.method === 'changed') {
      this.emit('changed', (msg.params as { topic: string }).topic)
    } else if (msg.method === 'chat.event') {
      const p = msg.params as { chat_id: string; event: ChatEvent }
      this.emit('chat', p.chat_id, p.event)
    } else if (typeof msg.id === 'number') {
      const p = this.pending.get(msg.id)
      if (!p) return
      this.pending.delete(msg.id)
      if (msg.error) p.reject(new RpcError(msg.error.code, msg.error.message))
      else p.resolve(msg.result ?? null)
    }
  }

  private raw(method: string, params: unknown): Promise<unknown> {
    return new Promise((resolve, reject) => {
      if (!this.ws) {
        reject(new RpcError(0, 'not connected'))
        return
      }
      const id = this.nextId++
      this.pending.set(id, { resolve, reject })
      this.ws.send(JSON.stringify({ jsonrpc: '2.0', id, method, params: params ?? null }))
    })
  }

  /** Call a method. Typed by the `Methods` map. */
  call<M extends Method>(method: M, ...args: Params<M> extends void ? [] : [Params<M>]): Promise<Result<M>> {
    if (method === 'chat.subscribe') this.subs.add((args[0] as { chat_id: string }).chat_id)
    if (method === 'chat.unsubscribe') this.subs.delete((args[0] as { chat_id: string }).chat_id)
    return this.raw(method, args[0]) as Promise<Result<M>>
  }
}
