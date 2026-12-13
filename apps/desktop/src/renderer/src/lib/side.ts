// The sidebar's arrangement. Sections, folders and places live on each host's daemon (see
// `@bosun/ui/lib/side`); the sort is this desktop's own. Before sections, folders were kept in
// this desktop's storage: `fromLocal` carries them to a host the first time it is read.
import type { SideLayout } from '@bosun/client'
import { type SideKind, type SideSort, SORTS, addFolder, clip, cloneLayout, homeOf, moveRow, placeBefore, startingLayout } from '@bosun/ui/lib/side'

export * from '@bosun/ui/lib/side'

/** What this desktop keeps: the sort, and folders of hosts not yet carried over. */
export interface LocalSide {
  sort: SideSort
  folders: { id: string; name: string; host: string }[]
  /** Row key (`host/bot id`) to folder id. */
  place: Record<string, string>
  /** Row keys (`host/bot id`) in the owner's order. */
  order: string[]
}

/** What was saved, with anything malformed dropped. A bad value is no folders, never a crash. */
export function readLocal(raw: unknown): LocalSide {
  const r = (raw && typeof raw === 'object' ? raw : {}) as Record<string, unknown>
  const folders: LocalSide['folders'] = []
  for (const f of Array.isArray(r.folders) ? r.folders : []) {
    const x = f as Partial<LocalSide['folders'][number]> | null
    if (!x || typeof x.id !== 'string' || typeof x.name !== 'string' || typeof x.host !== 'string') continue
    const name = clip(x.name)
    if (name && !folders.some((y) => y.id === x.id)) folders.push({ id: x.id, name, host: x.host })
  }
  const place: Record<string, string> = {}
  if (r.place && typeof r.place === 'object') {
    for (const [key, id] of Object.entries(r.place as Record<string, unknown>)) if (typeof id === 'string' && folders.some((f) => f.id === id)) place[key] = id
  }
  const order = Array.isArray(r.order) ? [...new Set(r.order.filter((k): k is string => typeof k === 'string'))] : []
  const sort = SORTS.some((s) => s.id === r.sort) ? (r.sort as SideSort) : 'recent'
  return { sort, folders, place, order }
}

/** A host's layout with this desktop's old folders of that host added. Each folder goes to the
 * section of the kind most of its rows are (Projects when it is empty or even; a number is added
 * when that section has a folder by its name); rows keep their folder. The old Manual order is
 * kept when the host has none of its own. Null when this desktop kept nothing for the host.
 * `kindOf` is null for a bot that is gone. */
export function fromLocal(local: LocalSide, host: string, base: SideLayout | null, kindOf: (botId: string) => SideKind | null): SideLayout | null {
  const mine = local.folders.filter((f) => f.host === host)
  const prefix = `${host}/`
  if (!mine.length && !local.order.some((k) => k.startsWith(prefix))) return null
  const l = cloneLayout(base ?? startingLayout())
  const botOf = (key: string): string | null => (key.startsWith(prefix) ? key.slice(prefix.length) : null)
  const shown: string[] = []
  for (const old of mine) {
    const kinds = Object.entries(local.place)
      .filter(([, id]) => id === old.id)
      .map(([key]) => kindOf(botOf(key) ?? ''))
      .filter((k): k is SideKind => !!k)
    const counts = new Map<SideKind, number>()
    for (const k of kinds) counts.set(k, (counts.get(k) ?? 0) + 1)
    const top = [...counts].sort((a, b) => b[1] - a[1])[0]
    const tie = top && [...counts.values()].filter((n) => n === top[1]).length > 1
    const section = homeOf(l, top && !tie ? top[0] : 'project')
    // Carried before (or the owner made one by that name): rows join it, so a second run adds nothing.
    const folder = l.folders.find((f) => f.section === section && f.name.toLowerCase() === clip(old.name).toLowerCase()) ?? addFolder(l, section, old.name)
    for (const [key, id] of Object.entries(local.place)) {
      const bot = botOf(key)
      // A row the host has placed already stays where it is.
      if (id === old.id && bot && kindOf(bot) && !base?.places.some((p) => p.key === `bot:${bot}`)) moveRow(l, `bot:${bot}`, section, folder.id)
    }
    shown.push(`folder:${folder.id}`)
  }
  // The old Manual order: folders first, then rows. A host already in order keeps its own.
  if (base?.order.length) return l
  l.order = []
  for (const key of shown) placeBefore(l, [], key, null)
  for (const key of local.order) {
    const bot = botOf(key)
    if (bot && kindOf(bot)) placeBefore(l, [], `bot:${bot}`, null)
  }
  return l
}

/** This desktop's storage less one host's folders (once they are on the host). */
export function dropHost(local: LocalSide, host: string): LocalSide {
  const gone = new Set(local.folders.filter((f) => f.host === host).map((f) => f.id))
  return {
    sort: local.sort,
    folders: local.folders.filter((f) => !gone.has(f.id)),
    place: Object.fromEntries(Object.entries(local.place).filter(([, id]) => !gone.has(id))),
    order: local.order.filter((k) => !k.startsWith(`${host}/`)),
  }
}
