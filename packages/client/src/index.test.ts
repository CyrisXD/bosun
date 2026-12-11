import { expect, test } from 'vitest'
import { BosunClient, isOldPairLink, METHODS, methodsInStep, parsePairLink, PROTOCOL_VERSION, RpcError } from './index'

/** A socket that answers like the daemon would. */
function fakeSocket(token: string) {
  const sent: { id: number; method: string; params: unknown }[] = []
  const socket = {
    onopen: null as ((ev: unknown) => void) | null,
    onmessage: null as ((ev: { data: unknown }) => void) | null,
    onclose: null as ((ev: unknown) => void) | null,
    onerror: null as ((ev: unknown) => void) | null,
    push(v: unknown) {
      socket.onmessage?.({ data: JSON.stringify(v) })
    },
    send(data: string) {
      const req = JSON.parse(data)
      sent.push(req)
      queueMicrotask(() => {
        if (req.method === 'auth') {
          if (req.params.token === token) {
            socket.push({ jsonrpc: '2.0', id: req.id, result: { host: { id: 'h1', name: 'Test', tag: 'T', version: '0', protocol: 1 } } })
          } else {
            socket.push({ jsonrpc: '2.0', id: req.id, error: { code: -32001, message: 'wrong token' } })
            socket.onclose?.({})
          }
        } else if (req.method === 'bot.list') {
          socket.push({ jsonrpc: '2.0', id: req.id, result: [] })
        } else {
          socket.push({ jsonrpc: '2.0', id: req.id, result: null })
        }
      })
    },
    close() {
      socket.onclose?.({})
    },
  }
  queueMicrotask(() => socket.onopen?.({}))
  return { socket, sent }
}

test('protocol version and method list are set', () => {
  expect(PROTOCOL_VERSION).toBe(1)
  expect(METHODS).toContain('bot.create')
  expect(methodsInStep).toBe(true)
})

test('authenticates, calls a method and receives signals', async () => {
  const { socket, sent } = fakeSocket('secret')
  const client = new BosunClient({ url: 'ws://x/rpc', token: 'secret', reconnect: false, socket: () => socket })
  const topics: string[] = []
  client.on('changed', (t) => topics.push(t))
  const host = await client.connect()
  expect(host.name).toBe('Test')
  expect(client.state).toBe('open')
  expect(await client.call('bot.list')).toEqual([])
  socket.push({ jsonrpc: '2.0', method: 'changed', params: { topic: 'bots' } })
  expect(topics).toEqual(['*', 'bots'])
  expect(sent.map((s) => s.method)).toEqual(['auth', 'bot.list'])
})

test('a wrong token is reported as unauthorized and not retried', async () => {
  const { socket } = fakeSocket('secret')
  const client = new BosunClient({ url: 'ws://x/rpc', token: 'nope', socket: () => socket })
  await expect(client.connect()).rejects.toBeInstanceOf(RpcError)
  expect(client.state).toBe('unauthorized')
})

test('a pairing link gives an address and a token, and junk gives nothing', () => {
  const token = '0123456789abcdef0123456789abcdef'
  expect(parsePairLink(` bosun://pair/mini.tail1234.ts.net:7717?code=${token}\n`)).toEqual({ url: 'ws://mini.tail1234.ts.net:7717/rpc', code: token })
  // A link from before devices had their own tokens is known for what it is, and is not parsed.
  expect(isOldPairLink(`bosun://pair/mini.tail1234.ts.net:7717#${token}`)).toBe(true)
  expect(isOldPairLink(`bosun://pair/mini.tail1234.ts.net:7717?code=${token}`)).toBe(false)
  for (const bad of ['', 'https://example.com', 'bosun://pair/host:1', `bosun://pair/host:1#${token}`, `bosun://pair/?code=${token}`, `bosun://pair/a b:1?code=${token}`, `bosun://pair/host/x:1?code=${token}`]) {
    expect(parsePairLink(bad), bad).toBeNull()
  }
})
