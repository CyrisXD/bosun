// The bot list's arrangement, shared by the desktop and the phone: sections (the top level, in
// the owner's order), folders in them, rows in those. The layout lives on the daemon
// (`side.get` / `side.set`); the sort and what is folded stay with each app.
import type { SideFolder, SideLayout, SideSection } from '@bosun/client'

export type SideKind = 'project' | 'bot' | 'automation' | 'group'
export type SideSort = 'manual' | 'activity' | 'recent' | 'name'

export const SORTS: { id: SideSort; label: string }[] = [
  { id: 'recent', label: 'Recent' },
  { id: 'activity', label: 'Activity' },
  { id: 'name', label: 'Name' },
  { id: 'manual', label: 'Manual' },
]

export const NAME_MAX = 60

/** The list before the owner changed anything (the daemon's own starting layout). */
export function startingLayout(): SideLayout {
  const s = (id: string, name: string, kind: SideKind, icon: string): SideSection => ({ id, name, kinds: [kind], icon })
  return {
    rev: 0,
    sections: [
      s('s_projects', 'Projects', 'project', 'folder'),
      s('s_bots', 'Agents', 'bot', 'bot'),
      s('s_automations', 'Automations', 'automation', 'clock'),
      s('s_groups', 'Groups', 'group', 'users'),
    ],
    folders: [],
    places: [],
    order: [],
  }
}

/** A name cut to the limit by characters, never through the middle of one. */
export function clip(name: string): string {
  return Array.from(name.trim()).slice(0, NAME_MAX).join('')
}

/** `name`, or `name 2`, `name 3`… when `section` already has a folder by that name. */
export function freeFolderName(l: SideLayout, section: string, name: string, except?: string): string {
  const taken = (n: string): boolean => l.folders.some((f) => f.section === section && f.id !== except && f.name.toLowerCase() === n.toLowerCase())
  let out = clip(name)
  for (let i = 2; taken(out); i++) out = `${Array.from(clip(name)).slice(0, NAME_MAX - 1 - String(i).length).join('')} ${i}`
  return out
}

export function cloneLayout(l: SideLayout): SideLayout {
  return JSON.parse(JSON.stringify(l)) as SideLayout
}

export function newId(prefix: 's' | 'f'): string {
  return `${prefix}_${Date.now().toString(36)}${Math.random().toString(36).slice(2, 7)}`
}

// ---- where things are ----

const KIND_ICON: Record<SideKind, string> = { project: 'folder', bot: 'bot', automation: 'clock', group: 'users' }
/** The name of a section's tile picture: its own, else the one for the first kind that lands in it. */
export function iconOf(s: SideSection): string {
  return s.icon || KIND_ICON[s.kinds[0] as SideKind] || 'layers'
}

/** The section rows of this kind land in until moved. */
export function homeOf(l: SideLayout, kind: SideKind): string {
  return (l.sections.find((s) => s.kinds.includes(kind)) ?? l.sections[0])?.id ?? ''
}

/** Where a row sits: its saved place when that still holds, else loose in its kind's home. */
export function placeOf(l: SideLayout, key: string, kind: SideKind): { section: string; folder: string | null } {
  const p = l.places.find((x) => x.key === key)
  if (p) {
    const folder = p.folder ? l.folders.find((f) => f.id === p.folder) : undefined
    if (folder) return { section: folder.section, folder: folder.id }
    if (l.sections.some((s) => s.id === p.section)) return { section: p.section, folder: null }
  }
  return { section: homeOf(l, kind), folder: null }
}

// ---- sorting ----

export interface Sortable {
  key: string
  name: string
  /** When it last said something. */
  at: number
  needs: boolean
  busy: boolean
  /** Has replies the owner has not read. */
  unread?: boolean
}
export interface SideEntry extends Sortable {
  kind: SideKind
}

const byName = (a: string, b: string): number => a.localeCompare(b, undefined, { sensitivity: 'base', numeric: true })
const rank = (order: string[], key: string): number => {
  const i = order.indexOf(key)
  return i < 0 ? Infinity : i
}

/** Rows in the chosen sort. The order they come in decides when nothing else does. */
export function sortRows<T extends Sortable>(rows: T[], sort: SideSort, order: string[]): T[] {
  const index = new Map(rows.map((r, i) => [r.key, i]))
  const fallback = (a: T, b: T): number => index.get(a.key)! - index.get(b.key)!
  const recent = (a: T, b: T): number => b.at - a.at || fallback(a, b)
  const by: Record<SideSort, (a: T, b: T) => number> = {
    recent,
    name: (a, b) => byName(a.name, b.name) || fallback(a, b),
    activity: (a, b) => Number(b.needs) - Number(a.needs) || Number(b.busy) - Number(a.busy) || recent(a, b),
    // Rows the owner never placed come after the placed ones, as they were.
    manual: (a, b) => rank(order, a.key) - rank(order, b.key) || fallback(a, b),
  }
  return rows.slice().sort(by[sort])
}

interface FolderGroup<T> {
  folder: SideFolder
  rows: T[]
}
/** Folders in the chosen sort (not Manual): ranked by what is in them, empty ones last. */
function sortFolders<T extends Sortable>(folders: FolderGroup<T>[], sort: SideSort): FolderGroup<T>[] {
  const index = new Map(folders.map((f, i) => [f.folder.id, i]))
  const fallback = (a: FolderGroup<T>, b: FolderGroup<T>): number => index.get(a.folder.id)! - index.get(b.folder.id)!
  const empty = (a: FolderGroup<T>, b: FolderGroup<T>): number => Number(!a.rows.length) - Number(!b.rows.length)
  const latest = (f: FolderGroup<T>): number => Math.max(0, ...f.rows.map((r) => r.at))
  const any = (f: FolderGroup<T>, what: 'needs' | 'busy'): number => Number(f.rows.some((r) => r[what]))
  return folders.slice().sort((a, b) => {
    if (sort === 'name') return byName(a.folder.name, b.folder.name) || fallback(a, b)
    if (sort === 'activity') return empty(a, b) || any(b, 'needs') - any(a, 'needs') || any(b, 'busy') - any(a, 'busy') || latest(b) - latest(a) || fallback(a, b)
    return empty(a, b) || latest(b) - latest(a) || fallback(a, b)
  })
}

// ---- the tree as drawn ----

export type SideItem<T> = { type: 'row'; key: string; row: T } | { type: 'folder'; key: string; folder: SideFolder; rows: T[]; needs: number; unread: number }
export interface SideNode<T> {
  section: SideSection
  items: SideItem<T>[]
  /** Rows in it, folders' rows too. */
  count: number
  /** How many of those need the owner. */
  needs: number
  /** How many of those have unread replies. */
  unread: number
}

/** Sections in the owner's order, each with its folders and loose rows. Manual mixes folders and
 * rows as the owner placed them; the other sorts put folders first. */
export function sideTree<T extends SideEntry>(l: SideLayout, entries: T[], sort: SideSort): SideNode<T>[] {
  const where = new Map(entries.map((e) => [e.key, placeOf(l, e.key, e.kind)]))
  return l.sections.map((section) => {
    const mine = entries.filter((e) => where.get(e.key)!.section === section.id)
    const groups = l.folders
      .filter((f) => f.section === section.id)
      .map((folder) => ({ folder, rows: sortRows(mine.filter((e) => where.get(e.key)!.folder === folder.id), sort, l.order) }))
    const loose = sortRows(mine.filter((e) => !where.get(e.key)!.folder), sort, l.order)
    const folderItems = (sort === 'manual' ? groups : sortFolders(groups, sort)).map(
      (g): SideItem<T> => ({ type: 'folder', key: `folder:${g.folder.id}`, folder: g.folder, rows: g.rows, needs: g.rows.filter((r) => r.needs).length, unread: g.rows.filter((r) => r.unread).length }),
    )
    const rowItems = loose.map((row): SideItem<T> => ({ type: 'row', key: row.key, row }))
    let items = [...folderItems, ...rowItems]
    if (sort === 'manual') {
      const index = new Map(items.map((it, i) => [it.key, i]))
      items = items.sort((a, b) => rank(l.order, a.key) - rank(l.order, b.key) || index.get(a.key)! - index.get(b.key)!)
    }
    return { section, items, count: mine.length, needs: mine.filter((e) => e.needs).length, unread: mine.filter((e) => e.unread).length }
  })
}

// ---- names ----

const same = (a: string, b: string): boolean => a.trim().localeCompare(b.trim(), undefined, { sensitivity: 'accent' }) === 0

/** Why a section name cannot be used, or '' when it can. */
export function sectionNameError(l: SideLayout, name: string, except?: string): string {
  if (!name.trim()) return 'Give the section a name.'
  if (l.sections.some((s) => s.id !== except && same(s.name, name))) return 'There is already a section with that name.'
  return ''
}

/** Why a folder name cannot be used in `section`, or '' when it can. */
export function folderNameError(l: SideLayout, section: string, name: string, except?: string): string {
  if (!name.trim()) return 'Give the folder a name.'
  if (l.folders.some((f) => f.section === section && f.id !== except && same(f.name, name))) return 'There is already a folder with that name in this section.'
  return ''
}

// ---- changes (each changes `l` in place; the app saves it) ----

/** A new section, right after `after` (or last). */
export function addSection(l: SideLayout, name: string, after?: string, id = newId('s'), icon = 'layers'): SideSection {
  const section: SideSection = { id, name: clip(name), kinds: [], icon }
  const at = after ? l.sections.findIndex((s) => s.id === after) : -1
  l.sections.splice(at < 0 ? l.sections.length : at + 1, 0, section)
  return section
}

export function renameSection(l: SideLayout, id: string, name: string, icon?: string): void {
  const s = l.sections.find((x) => x.id === id)
  if (!s) return
  s.name = clip(name)
  if (icon !== undefined) s.icon = icon
}

/** Delete a section. Everything in it, folders included, moves to `into`, and so do the kinds
 * that landed in it. Nothing else is deleted. */
export function removeSection(l: SideLayout, id: string, into: string): void {
  const gone = l.sections.find((s) => s.id === id)
  const target = l.sections.find((s) => s.id === into)
  if (!gone || !target || gone === target) return
  for (const f of l.folders) {
    if (f.section !== id) continue
    f.name = freeFolderName(l, into, f.name, f.id)
    f.section = into
  }
  for (const p of l.places) if (p.section === id) p.section = into
  target.kinds.push(...gone.kinds.filter((k) => !target.kinds.includes(k)))
  l.sections = l.sections.filter((s) => s.id !== id)
}

/** Section `id` goes right before `before` (or last). */
export function moveSection(l: SideLayout, id: string, before: string | null): void {
  const moved = l.sections.find((s) => s.id === id)
  if (!moved || id === before) return
  const rest = l.sections.filter((s) => s.id !== id)
  const at = before ? rest.findIndex((s) => s.id === before) : -1
  rest.splice(at < 0 ? rest.length : at, 0, moved)
  l.sections = rest
}

/** A new folder in `section`; it leads the section in Manual. */
export function addFolder(l: SideLayout, section: string, name: string, id = newId('f')): SideFolder {
  const folder: SideFolder = { id, name: freeFolderName(l, section, name), section }
  l.folders.push(folder)
  l.order.unshift(`folder:${folder.id}`)
  return folder
}

export function renameFolder(l: SideLayout, id: string, name: string): void {
  const f = l.folders.find((x) => x.id === id)
  if (f) f.name = clip(name)
}

/** Delete a folder. What was in it stays in the section, loose. */
export function removeFolder(l: SideLayout, id: string): void {
  l.folders = l.folders.filter((f) => f.id !== id)
  for (const p of l.places) if (p.folder === id) p.folder = null
  l.order = l.order.filter((k) => k !== `folder:${id}`)
}

/** Move a folder, with what is in it, to another section. */
export function moveFolder(l: SideLayout, id: string, section: string): void {
  const f = l.folders.find((x) => x.id === id)
  if (!f || f.section === section || !l.sections.some((s) => s.id === section)) return
  f.name = freeFolderName(l, section, f.name, f.id)
  f.section = section
  for (const p of l.places) if (p.folder === id) p.section = section
}

/** Put a row in a section, in a folder of it or loose (`folder` null). */
export function moveRow(l: SideLayout, key: string, section: string, folder: string | null): void {
  const f = folder ? l.folders.find((x) => x.id === folder) : undefined
  const to = f ? f.section : section
  if (!l.sections.some((s) => s.id === to)) return
  l.places = l.places.filter((p) => p.key !== key)
  l.places.push({ key, section: to, folder: f?.id ?? null })
}

/** Manual order: `key` (a row or `folder:<id>`) goes right before `before` (or last). `shown` is
 * everything as it is on screen, so what was never dragged keeps its place. */
export function placeBefore(l: SideLayout, shown: string[], key: string, before: string | null): void {
  const known = new Set(l.order)
  const order = [...l.order, ...shown.filter((k) => !known.has(k))].filter((k) => k !== key)
  const at = before ? order.indexOf(before) : -1
  order.splice(at < 0 ? order.length : at, 0, key)
  l.order = order
}
