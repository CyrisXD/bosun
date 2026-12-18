// The Files mode's state for the project on screen: the folders read so far, which are open, and
// the files open as tabs with their text. The daemon signals `files:<project>` when anything in
// the folder changes (a bot, a worker, another editor, a save from here): open folders are read
// again, and an open file that changed on disk is reloaded when its tab has no edits, or marked
// "changed by …" with a choice when it has.
import type { FileEntry } from '@bosun/client'
import { reactive } from 'vue'
import { type HostConn, RUNNING, markMode, mode, onChanged, selectedBot, selectedHost, selectedProject } from '../store'

export interface OpenFile {
  path: string
  /** What is on disk, as last read or saved. */
  saved: string
  /** What the editor holds. */
  text: string
  hash: string
  binary: boolean
  tooLarge: boolean
  /** Saved by someone else while this tab had edits: who, and the text they saved. */
  outside: null | { by: string; text: string; hash: string }
  /** Someone else saved it and the tab took it: who, for a short mark on the tab. */
  changedBy: string
  saving: boolean
  error: string
}

export const files = reactive({
  /** `host:project` of what is loaded. */
  key: '',
  tree: {} as Record<string, FileEntry[]>,
  /** Folders open in the tree ('' is the root, always open). */
  expanded: [] as string[],
  tabs: [] as OpenFile[],
  active: '',
  error: '',
})

function ctx(): { host: HostConn; project: string; key: string } | null {
  const host = selectedHost.value
  const project = selectedProject.value
  return host && project ? { host, project: project.id, key: `${host.key}:${project.id}` } : null
}

/** Point the state at the project on screen. Another project starts with its own, empty. */
const kept = new Map<string, { tree: Record<string, FileEntry[]>; expanded: string[]; tabs: OpenFile[]; active: string }>()
export function enterFiles(): boolean {
  const c = ctx()
  if (!c) return false
  if (c.key !== files.key) {
    if (files.key) kept.set(files.key, { tree: files.tree, expanded: files.expanded, tabs: files.tabs, active: files.active })
    const back = kept.get(c.key)
    Object.assign(files, { key: c.key, tree: back?.tree ?? {}, expanded: back?.expanded ?? [], tabs: back?.tabs ?? [], active: back?.active ?? '', error: '' })
  }
  return true
}

export async function readDir(path: string): Promise<void> {
  const c = ctx()
  if (!c) return
  try {
    const list = await c.host.client.call('file.tree', { project_id: c.project, path })
    if (files.key === c.key) files.tree[path] = list
  } catch (e) {
    if (files.key === c.key) files.error = (e as Error).message
  }
}

export function toggleDir(path: string): void {
  const i = files.expanded.indexOf(path)
  if (i >= 0) files.expanded.splice(i, 1)
  else {
    files.expanded.push(path)
    void readDir(path)
  }
}

export async function openFile(path: string): Promise<void> {
  const c = ctx()
  if (!c) return
  files.active = path
  if (files.tabs.some((t) => t.path === path)) return
  const tab: OpenFile = { path, saved: '', text: '', hash: '', binary: false, tooLarge: false, outside: null, changedBy: '', saving: false, error: '' }
  files.tabs.push(tab)
  try {
    const f = await c.host.client.call('file.read', { project_id: c.project, path })
    // Another project may be open by now, with a tab of the same name: this answer is for this one's.
    const live = files.key === c.key ? files.tabs.find((t) => t.path === path) : tab
    if (live) Object.assign(live, { saved: f.text, text: f.text, hash: f.hash, binary: f.binary, tooLarge: f.too_large })
  } catch (e) {
    const live = files.key === c.key ? files.tabs.find((t) => t.path === path) : tab
    if (live) live.error = (e as Error).message
  }
}

export function closeFile(path: string): void {
  const i = files.tabs.findIndex((t) => t.path === path)
  if (i < 0) return
  files.tabs.splice(i, 1)
  if (files.active === path) files.active = files.tabs[Math.min(i, files.tabs.length - 1)]?.path ?? ''
}

export const dirty = (t: OpenFile): boolean => t.text !== t.saved

/** Save a tab. `force`: write over what someone else saved meanwhile (the owner chose to keep theirs). */
export async function saveFile(path: string, force = false): Promise<void> {
  const c = ctx()
  const tab = files.tabs.find((t) => t.path === path)
  if (!c || !tab || tab.binary || tab.tooLarge || tab.saving) return
  tab.saving = true
  tab.error = ''
  const text = tab.text
  try {
    const f = await c.host.client.call('file.write', { project_id: c.project, path, text, base_hash: force ? undefined : tab.hash })
    Object.assign(tab, { saved: text, hash: f.hash, outside: null, changedBy: '' })
  } catch (e) {
    tab.error = (e as Error).message
    // It changed on disk since it was opened: show what is there and let the owner pick.
    if (/changed on disk/.test(tab.error)) void recheck(tab, c)
  } finally {
    tab.saving = false
  }
}

/** Take what is on disk over the tab's edits. */
export function takeOutside(path: string): void {
  const tab = files.tabs.find((t) => t.path === path)
  if (!tab?.outside) return
  Object.assign(tab, { saved: tab.outside.text, text: tab.outside.text, hash: tab.outside.hash, changedBy: tab.outside.by, outside: null, error: '' })
}

/** Keep the tab's edits and save them over what is on disk. */
export function keepMine(path: string): Promise<void> {
  return saveFile(path, true)
}

/** Who most likely changed a file just now: a worker of this project that is working, else its
 * bot while it works, else nobody known. */
function whoChanged(host: HostConn): string {
  const bot = selectedBot.value
  if (!bot) return ''
  const worker = host.workers.find((w) => w.bot_id === bot.id && RUNNING.includes(w.status))
  if (worker) return worker.name
  return ['working', 'coding', 'thinking'].includes(bot.status) ? bot.name : ''
}

async function recheck(tab: OpenFile, c: NonNullable<ReturnType<typeof ctx>>): Promise<void> {
  const f = await c.host.client.call('file.read', { project_id: c.project, path: tab.path }).catch(() => null)
  if (!f || files.key !== c.key || f.hash === tab.hash) return
  const by = whoChanged(c.host)
  if (!dirty(tab)) Object.assign(tab, { saved: f.text, text: f.text, hash: f.hash, binary: f.binary, tooLarge: f.too_large, changedBy: by || 'someone else', outside: null })
  else tab.outside = { by: by || 'someone else', text: f.text, hash: f.hash }
}

let pending = 0
onChanged((hostKey, topic) => {
  if (!topic.startsWith('files:')) return
  const c = ctx()
  if (!c || hostKey !== c.host.key || topic.slice(6) !== c.project) return
  // A burst of saves is read once.
  window.clearTimeout(pending)
  pending = window.setTimeout(() => {
    if (files.key !== c.key) return
    for (const dir of ['', ...files.expanded]) if (files.tree[dir]) void readDir(dir)
    for (const tab of files.tabs) if (!tab.saving) void recheck(tab, c)
    // The bot changed files while the owner looks elsewhere: a dot on Files, nothing jumps.
    const by = whoChanged(c.host)
    if (by && mode.value !== 'files' && selectedBot.value) {
      markMode('files', `${c.host.key}:${selectedBot.value.id}`)
    }
  }, 120)
})

/** Find files by name, for ⌘P. */
export async function findFiles(query: string): Promise<string[]> {
  const c = ctx()
  if (!c || !query.trim()) return []
  return c.host.client.call('file.find', { project_id: c.project, query, limit: 30 }).catch(() => [])
}
