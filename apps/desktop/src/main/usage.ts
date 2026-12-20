// The count of installs in use. Once a day the app tells Bosun's own site "one install, this
// version, this system": a random id made here and tied to nothing, the app's version, the OS and
// the chip. Nothing else is sent, and nothing at all once the owner turns it off (the id is thrown
// away then). The site keeps no address. Settings › General shows exactly what goes out.
import { randomBytes } from 'node:crypto'
import { readFileSync, writeFileSync } from 'node:fs'
import { join } from 'node:path'

/** Everything a count request carries. */
export interface UsageSent {
  id: string
  version: string
  os: string
  arch: string
}

export interface UsageState {
  /** The owner's switch. */
  on: boolean
  /** This build sends (a development build and the tests never do). */
  active: boolean
  /** What goes out, as it is sent. `id` is empty while the switch is off. */
  sends: UsageSent
}

interface Kept {
  on: boolean
  id: string
  /** The UTC day of the last count that arrived. */
  day: string
}

const FILE = 'usage.json'
const day = (now: number): string => new Date(now).toISOString().slice(0, 10)

export function loadUsage(dir: string): Kept {
  let kept: Partial<Kept> = {}
  try {
    kept = JSON.parse(readFileSync(join(dir, FILE), 'utf8')) as Partial<Kept>
  } catch {
    // First start, or a file that cannot be read: start over.
  }
  const on = kept.on !== false
  const id = on && typeof kept.id === 'string' && /^[0-9a-f]{32}$/.test(kept.id) ? kept.id : ''
  return { on, id, day: typeof kept.day === 'string' ? kept.day : '' }
}

function save(dir: string, kept: Kept): void {
  try {
    writeFileSync(join(dir, FILE), JSON.stringify(kept))
  } catch {
    // A folder that cannot be written: the count is sent again next time, which the site folds into one.
  }
}

/** The install's id, made on first use. */
function withId(dir: string): Kept {
  const kept = loadUsage(dir)
  if (kept.on && !kept.id) {
    kept.id = randomBytes(16).toString('hex')
    save(dir, kept)
  }
  return kept
}

export function usageSends(dir: string, version: string): UsageSent {
  return { id: withId(dir).id, version, os: process.platform, arch: process.arch }
}

/** Switch the count on or off. Off forgets the id; on again makes a new one. */
export function setUsage(dir: string, on: boolean): void {
  save(dir, { on, id: '', day: '' })
  if (on) withId(dir)
}

/** Send today's count if it is due. True when one was sent and arrived. */
export async function sendUsage(dir: string, url: string, version: string, now = Date.now(), post: typeof fetch = fetch): Promise<boolean> {
  const kept = withId(dir)
  if (!kept.on || kept.day === day(now)) return false
  const body: UsageSent = { id: kept.id, version, os: process.platform, arch: process.arch }
  try {
    const r = await post(url, { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify(body), signal: AbortSignal.timeout(10_000) })
    if (!r.ok) return false
  } catch {
    return false // Offline: tried again at the next check.
  }
  // The switch may have been turned off while the request was out: keep that.
  const after = loadUsage(dir)
  if (after.on && after.id === kept.id) save(dir, { ...after, day: day(now) })
  return true
}

/** Count a while after start-up (time to find the switch on a first run), then look again a few times a day. */
export function watchUsage(dir: string, url: string, version: string, firstMs: number): void {
  const go = (): void => void sendUsage(dir, url, version)
  setTimeout(go, firstMs).unref()
  setInterval(go, 6 * 3600 * 1000).unref()
}
