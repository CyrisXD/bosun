import { mkdtempSync, readFileSync, rmSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { afterEach, describe, expect, it } from 'vitest'
import { loadUsage, sendUsage, setUsage, usageSends } from './usage'

const dirs: string[] = []
const fresh = (): string => {
  const d = mkdtempSync(join(tmpdir(), 'bosun-usage-'))
  dirs.push(d)
  return d
}
afterEach(() => {
  for (const d of dirs.splice(0)) rmSync(d, { recursive: true, force: true })
})

const DAY = 24 * 3600 * 1000
const T0 = Date.UTC(2027, 0, 5, 10)

describe('the usage count', () => {
  it('sends four things, once a day', async () => {
    const dir = fresh()
    const sent: { url: string; body: Record<string, unknown> }[] = []
    const post = (async (url: string, init: RequestInit) => {
      sent.push({ url, body: JSON.parse(String(init.body)) as Record<string, unknown> })
      return new Response(null, { status: 204 })
    }) as typeof fetch
    expect(await sendUsage(dir, 'https://count.test/api/count', '0.1.0-beta.1', T0, post)).toBe(true)
    expect(await sendUsage(dir, 'https://count.test/api/count', '0.1.0-beta.1', T0 + 3600_000, post)).toBe(false)
    expect(await sendUsage(dir, 'https://count.test/api/count', '0.1.0-beta.1', T0 + DAY, post)).toBe(true)
    expect(sent).toHaveLength(2)
    expect(Object.keys(sent[0]!.body).sort()).toEqual(['arch', 'id', 'os', 'version'])
    expect(sent[0]!.body).toEqual({ id: expect.stringMatching(/^[0-9a-f]{32}$/), version: '0.1.0-beta.1', os: process.platform, arch: process.arch })
    // The same install the next day.
    expect(sent[1]!.body.id).toBe(sent[0]!.body.id)
    expect(usageSends(dir, '0.1.0-beta.1').id).toBe(sent[0]!.body.id)
  })

  it('tries again after a failure', async () => {
    const dir = fresh()
    let calls = 0
    const down = (async () => {
      calls++
      throw new Error('offline')
    }) as unknown as typeof fetch
    const refused = (async () => (calls++, new Response(null, { status: 500 }))) as unknown as typeof fetch
    expect(await sendUsage(dir, 'https://count.test', '1.0.0', T0, down)).toBe(false)
    expect(await sendUsage(dir, 'https://count.test', '1.0.0', T0, refused)).toBe(false)
    expect(calls).toBe(2)
    expect(loadUsage(dir).day).toBe('')
  })

  it('sends nothing when off, forgets the id, and starts with a new one when on again', async () => {
    const dir = fresh()
    let calls = 0
    const post = (async () => (calls++, new Response(null, { status: 204 }))) as unknown as typeof fetch
    await sendUsage(dir, 'https://count.test', '1.0.0', T0, post)
    const first = loadUsage(dir).id
    setUsage(dir, false)
    expect(JSON.parse(readFileSync(join(dir, 'usage.json'), 'utf8'))).toEqual({ on: false, id: '', day: '' })
    expect(await sendUsage(dir, 'https://count.test', '1.0.0', T0 + DAY, post)).toBe(false)
    expect(calls).toBe(1)
    setUsage(dir, true)
    const second = loadUsage(dir).id
    expect(second).toMatch(/^[0-9a-f]{32}$/)
    expect(second).not.toBe(first)
  })
})
