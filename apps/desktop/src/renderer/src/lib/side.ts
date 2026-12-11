// The sidebar's own arrangement: folders the owner made, which row sits in which, and the sort.
// It only changes how this desktop lists projects and bots; nothing on a daemon changes.

export type SideSort = 'manual' | 'activity' | 'recent' | 'name'

export const SORTS: { id: SideSort; label: string }[] = [
  { id: 'recent', label: 'Recent' },
  { id: 'activity', label: 'Activity' },
  { id: 'name', label: 'Name' },
  { id: 'manual', label: 'Manual' },
]

export interface SideFolder {
  id: string
  name: string
  /** The host whose rows it holds. */
  host: string
}

export interface SideState {
  folders: SideFolder[]
  /** Row key (`host/bot id`) to folder id. */
  place: Record<string, string>
  /** Row keys in the owner's own order, for the Manual sort. */
  order: string[]
  sort: SideSort
}

export const NAME_MAX = 60

export function rowKey(host: string, botId: string): string {
  return `${host}/${botId}`
}

/** What was saved, with anything malformed dropped. A bad value is no folders, never a crash. */
export function normalizeSide(raw: unknown): SideState {
  const r = (raw && typeof raw === 'object' ? raw : {}) as Record<string, unknown>
  const folders: SideFolder[] = []
  for (const f of Array.isArray(r.folders) ? r.folders : []) {
    const x = f as Partial<SideFolder> | null
    if (!x || typeof x.id !== 'string' || typeof x.name !== 'string' || typeof x.host !== 'string') continue
    const name = x.name.trim().slice(0, NAME_MAX)
    if (name && !folders.some((y) => y.id === x.id)) folders.push({ id: x.id, name, host: x.host })
  }
  const place: Record<string, string> = {}
  if (r.place && typeof r.place === 'object') {
    for (const [key, id] of Object.entries(r.place as Record<string, unknown>)) {
      if (typeof id === 'string' && folders.some((f) => f.id === id)) place[key] = id
    }
  }
  const order = Array.isArray(r.order) ? [...new Set(r.order.filter((k): k is string => typeof k === 'string'))] : []
  const sort = SORTS.some((s) => s.id === r.sort) ? (r.sort as SideSort) : 'recent'
  return { folders, place, order, sort }
}

/** Why a folder name cannot be used, or '' when it can. */
export function folderNameError(state: SideState, host: string, name: string, except?: string): string {
  const n = name.trim()
  if (!n) return 'Give the folder a name.'
  const same = (a: string, b: string): boolean => a.localeCompare(b, undefined, { sensitivity: 'accent' }) === 0
  if (state.folders.some((f) => f.host === host && f.id !== except && same(f.name, n))) return 'There is already a folder with that name.'
  return ''
}

export function addFolder(state: SideState, host: string, name: string): SideFolder {
  const folder = { id: `f_${Date.now().toString(36)}${Math.random().toString(36).slice(2, 6)}`, name: name.trim().slice(0, NAME_MAX), host }
  // A new folder leads the list.
  state.folders.unshift(folder)
  return folder
}

/** Delete a folder. What was in it stays, loose. */
export function removeFolder(state: SideState, id: string): void {
  state.folders = state.folders.filter((f) => f.id !== id)
  for (const key of Object.keys(state.place)) if (state.place[key] === id) delete state.place[key]
}

/** Put a row in a folder, or take it out with `null`. */
export function moveRow(state: SideState, key: string, folderId: string | null): void {
  if (folderId && state.folders.some((f) => f.id === folderId)) state.place[key] = folderId
  else delete state.place[key]
}

/** Manual order: `key` goes right before `before` (or last). `shown` is the list as it is on screen, so rows never dragged keep their place. */
export function placeBefore(state: SideState, shown: string[], key: string, before: string | null): void {
  const known = new Set(state.order)
  const order = [...state.order, ...shown.filter((k) => !known.has(k))].filter((k) => k !== key)
  const at = before ? order.indexOf(before) : -1
  if (at < 0) order.push(key)
  else order.splice(at, 0, key)
  state.order = order
}

/** Folder `id` goes right before folder `before` (or last). */
export function placeFolderBefore(state: SideState, id: string, before: string | null): void {
  const moved = state.folders.find((f) => f.id === id)
  if (!moved || id === before) return
  const rest = state.folders.filter((f) => f.id !== id)
  const at = before ? rest.findIndex((f) => f.id === before) : -1
  if (at < 0) rest.push(moved)
  else rest.splice(at, 0, moved)
  state.folders = rest
}

export interface Sortable {
  key: string
  name: string
  /** When it last said something. */
  at: number
  needs: boolean
  busy: boolean
}

/** Rows in the chosen sort. `fallback` is the order they come in (the daemon's), used when nothing else decides. */
export function sortRows<T extends Sortable>(rows: T[], sort: SideSort, order: string[]): T[] {
  const index = new Map(rows.map((r, i) => [r.key, i]))
  const fallback = (a: T, b: T): number => index.get(a.key)! - index.get(b.key)!
  const recent = (a: T, b: T): number => b.at - a.at || fallback(a, b)
  const by: Record<SideSort, (a: T, b: T) => number> = {
    recent,
    name: (a, b) => a.name.localeCompare(b.name, undefined, { sensitivity: 'base', numeric: true }) || fallback(a, b),
    activity: (a, b) => Number(b.needs) - Number(a.needs) || Number(b.busy) - Number(a.busy) || recent(a, b),
    manual: (a, b) => {
      const [x, y] = [order.indexOf(a.key), order.indexOf(b.key)]
      // Rows the owner never placed come after the placed ones, as they were.
      return (x < 0 ? Infinity : x) - (y < 0 ? Infinity : y) || fallback(a, b)
    },
  }
  return rows.slice().sort(by[sort])
}

/** Folders in the chosen sort. Manual keeps the owner's order; the others rank a folder by what is in it, empty ones last. */
export function sortFolders<F extends { folder: SideFolder; rows: Sortable[] }>(folders: F[], sort: SideSort): F[] {
  if (sort === 'manual') return folders
  const index = new Map(folders.map((f, i) => [f.folder.id, i]))
  const fallback = (a: F, b: F): number => index.get(a.folder.id)! - index.get(b.folder.id)!
  const empty = (a: F, b: F): number => Number(!a.rows.length) - Number(!b.rows.length)
  const latest = (f: F): number => Math.max(0, ...f.rows.map((r) => r.at))
  const any = (f: F, what: 'needs' | 'busy'): number => Number(f.rows.some((r) => r[what]))
  return folders.slice().sort((a, b) => {
    if (sort === 'name') return a.folder.name.localeCompare(b.folder.name, undefined, { sensitivity: 'base', numeric: true }) || fallback(a, b)
    if (sort === 'activity') return empty(a, b) || any(b, 'needs') - any(a, 'needs') || any(b, 'busy') - any(a, 'busy') || latest(b) - latest(a) || fallback(a, b)
    return empty(a, b) || latest(b) - latest(a) || fallback(a, b)
  })
}
