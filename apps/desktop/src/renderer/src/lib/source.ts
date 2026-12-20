// The Source control view's state: one repo folder at a time (a project's, or one worker's
// worktree), its changes, its history and the diff on screen. The daemon does all the git.
import type { GitCommit, GitCommitDetail, GitDiff, GitOutcome, GitRefs, GitScope, GitStatus } from '@bosun/client'
import { reactive } from 'vue'
import { type HostConn, mode, onChanged, selectedHost, selectedProject, setView } from '../store'

/** What the diff viewer shows. */
export interface DiffTarget {
  kind: 'worktree' | 'index' | 'commit' | 'range'
  path?: string
  commit?: string
  from?: string
  to?: string
  title: string
}

const PAGE = 200

export const src = reactive({
  /** `host:project:worker` of what is loaded. */
  key: '',
  /** A worker whose worktree is looked at instead of the project folder. */
  worker: '',
  status: null as GitStatus | null,
  refs: null as GitRefs | null,
  commits: [] as GitCommit[],
  more: false,
  total: null as number | null,
  /** Every branch, or only the one checked out. */
  all: true,
  search: '',
  loading: false,
  /** Selected commits: one fills the panel, two are compared. */
  picked: [] as string[],
  detail: null as GitCommitDetail | null,
  view: null as DiffTarget | null,
  diff: null as GitDiff | null,
  diffLoading: false,
  /** Show whole files instead of only the lines around each change. */
  whole: false,
  split: localStorage.getItem('bosun.diffSplit') === '1',
  error: '',
  /** How the last pull, merge or rebase ended, in a line. */
  note: '',
  busy: false,
})

function ctx(): { host: HostConn; scope: GitScope } | null {
  const host = selectedHost.value
  const project = selectedProject.value
  if (!host || !project) return null
  const worker = host.workers.find((w) => w.id === src.worker && w.project_id === project.id)
  if (!worker) src.worker = ''
  return { host, scope: worker ? { project_id: project.id, worker_id: worker.id } : { project_id: project.id } }
}

const words = (e: unknown): string => (e instanceof Error ? e.message : String(e))

/** Look at a worker's worktree in the Source control tab. */
export function reviewWorker(workerId: string): void {
  src.worker = workerId
  setView('source')
}

/** Read everything again. A different repo folder than last time starts clean. */
export async function loadSource(): Promise<void> {
  const c = ctx()
  if (!c) return
  const key = `${c.host.key}:${c.scope.project_id}:${c.scope.worker_id ?? ''}`
  if (key !== src.key) {
    Object.assign(src, { key, status: null, refs: null, commits: [], more: false, total: null, search: '', picked: [], detail: null, view: null, diff: null, error: '', note: '' })
  }
  await Promise.all([loadStatus(), loadLog(false), loadRefs()])
  if (src.view && (src.view.kind === 'worktree' || src.view.kind === 'index')) void loadDiff()
}

async function loadStatus(): Promise<void> {
  const c = ctx()
  if (!c) return
  const key = src.key
  const status = await c.host.client.call('git.status', c.scope).catch(() => null)
  if (key === src.key) src.status = status
}

async function loadRefs(): Promise<void> {
  const c = ctx()
  if (!c) return
  const key = src.key
  const refs = await c.host.client.call('git.refs', c.scope).catch(() => null)
  if (key === src.key) src.refs = refs
}

let logTurn = 0
/** Read the history: again from the top (keeping as many rows as are loaded), or the next page. */
export async function loadLog(next: boolean): Promise<void> {
  const c = ctx()
  if (!c || (next && (!src.more || src.loading))) return
  const turn = ++logTurn
  const search = src.search.trim()
  const params = next ? { skip: src.commits.length, limit: PAGE } : { skip: 0, limit: Math.max(PAGE, src.commits.length) }
  src.loading = true
  try {
    const log = await c.host.client.call('git.log', { ...c.scope, ...params, all: src.all, ...(search ? { search } : {}) })
    if (turn !== logTurn) return
    src.commits = next ? [...src.commits, ...log.commits] : log.commits
    src.more = log.more
    src.total = log.total
  } catch (e) {
    if (turn === logTurn) src.error = words(e)
  } finally {
    if (turn === logTurn) src.loading = false
  }
}

/** Change the filter or the search: the list starts over. */
export function resetLog(): void {
  src.commits = []
  void loadLog(false)
}

/** Select a commit. With ⌘ held, a second one: the two are compared. */
export async function pick(id: string, second: boolean): Promise<void> {
  const c = ctx()
  if (!c) return
  if (second && src.picked.length && !src.picked.includes(id)) src.picked = [src.picked[0]!, id]
  else if (second && src.picked.includes(id)) src.picked = src.picked.filter((p) => p !== id)
  else src.picked = [id]
  if (src.picked.length === 2) {
    // Older on the left, newer on the right. The list is newest first.
    const at = (x: string): number => src.commits.findIndex((k) => k.id === x)
    const [to, from] = [...src.picked].sort((a, b) => at(a) - at(b)) as [string, string]
    await showDiff({ kind: 'range', from, to, title: `${from.slice(0, 7)} to ${to.slice(0, 7)}` })
    return
  }
  if (src.view?.kind === 'range') closeDiff()
  const one = src.picked[0]
  if (!one) {
    src.detail = null
    return
  }
  const detail = await c.host.client.call('git.commit.show', { ...c.scope, id: one }).catch(() => null)
  if (src.picked[0] === one) src.detail = detail
}

export async function showDiff(target: DiffTarget): Promise<void> {
  src.view = target
  src.diff = null
  await loadDiff()
}

let diffTurn = 0
export async function loadDiff(): Promise<void> {
  const c = ctx()
  const v = src.view
  if (!c || !v) return
  const turn = ++diffTurn
  src.diffLoading = true
  try {
    const { title: _title, ...what } = v
    const diff = await c.host.client.call('git.diff', { ...c.scope, ...what, ...(src.whole ? { context: 100000 } : {}) })
    if (turn === diffTurn) src.diff = diff
  } catch (e) {
    if (turn === diffTurn) {
      src.diff = { files: [], truncated: false }
      src.error = words(e)
    }
  } finally {
    if (turn === diffTurn) src.diffLoading = false
  }
}

export function closeDiff(): void {
  src.view = null
  src.diff = null
  if (src.picked.length === 2) src.picked = src.picked.slice(0, 1)
}

export function setSplit(on: boolean): void {
  src.split = on
  localStorage.setItem('bosun.diffSplit', on ? '1' : '0')
}

export function setWhole(on: boolean): void {
  src.whole = on
  void loadDiff()
}

/** Run a write action, then read the repo again. Git's refusal is shown in its own words. */
async function act<T>(run: (host: HostConn, scope: GitScope) => Promise<T>): Promise<T | null> {
  const c = ctx()
  if (!c || src.busy) return null
  src.busy = true
  src.error = ''
  src.note = ''
  try {
    return await run(c.host, c.scope)
  } catch (e) {
    src.error = words(e)
    return null
  } finally {
    src.busy = false
    await loadSource()
  }
}

export const stage = (paths: string[]): Promise<unknown> => act((h, s) => h.client.call('git.stage', { ...s, paths }))
export const unstage = (paths: string[]): Promise<unknown> => act((h, s) => h.client.call('git.unstage', { ...s, paths }))
export const discard = (paths: string[]): Promise<unknown> => act((h, s) => h.client.call('git.discard', { ...s, paths }))
export const switchBranch = (name: string): Promise<unknown> => act((h, s) => h.client.call('git.branch.switch', { ...s, name }))
export const createBranch = (name: string): Promise<unknown> => act((h, s) => h.client.call('git.branch.create', { ...s, name }))
export const stash = (): Promise<unknown> => act((h, s) => h.client.call('git.stash.push', s))
export const popStash = (): Promise<unknown> => act((h, s) => h.client.call('git.stash.pop', s))
export const push = (): Promise<string | null> => act((h, s) => h.client.call('git.push', s))

export const fetchRemote = (): Promise<unknown> => act((h, s) => h.client.call('git.fetch', s))
export const resolve = (paths: string[], side?: 'ours' | 'theirs'): Promise<unknown> => act((h, s) => h.client.call('git.resolve', { ...s, paths, ...(side ? { side } : {}) }))
export const abortOp = (): Promise<unknown> => act((h, s) => h.client.call('git.op.abort', s))

const plural = (n: number, one: string): string => `${n} ${one}${n === 1 ? '' : 's'}`
/** Say how it ended. A stop on conflicts needs no line: the status shows it. */
function told(out: GitOutcome | null, done: (n: number) => string): void {
  if (out?.state === 'nothing') src.note = 'Already up to date.'
  else if (out?.state === 'done') src.note = done(out.commits)
}
export async function pull(mode: 'merge' | 'rebase'): Promise<void> {
  told(await act((h, s) => h.client.call('git.pull', { ...s, mode })), (n) => `Pulled ${plural(n, 'commit')}.`)
}
export async function mergeBranch(name: string): Promise<void> {
  told(await act((h, s) => h.client.call('git.merge', { ...s, name })), () => `Merged ${name}.`)
}
export async function rebaseOnto(name: string): Promise<void> {
  told(await act((h, s) => h.client.call('git.rebase', { ...s, name })), () => `Rebased onto ${name}.`)
}
export async function continueOp(): Promise<void> {
  const kind = src.status?.op?.kind ?? ''
  told(await act((h, s) => h.client.call('git.op.continue', s)), () => `The ${kind} is finished.`)
}

/** Commit what is staged, and push after it when asked. Gives whether the commit was made. */
export async function commit(message: string, andPush: boolean): Promise<boolean> {
  const id = await act((h, s) => h.client.call('git.commit', { ...s, message }))
  if (!id) return false
  if (src.view?.kind === 'index') closeDiff()
  if (andPush) await push()
  return true
}

/** The colour of a graph lane: the bots' eight colours in turn. */
export const LANE_COLOURS = ['#44e3ff', '#9a6bff', '#ff7ab6', '#3d8bff', '#2fd9c4', '#ff7a6e', '#c58cff', '#6f74ff']
export const laneColour = (n: number): string => LANE_COLOURS[n % LANE_COLOURS.length]!

// The daemon says a repo changed (a file was edited, a commit was made anywhere): read it again.
let wait = 0
onChanged((hostKey, topic) => {
  if (mode.value !== 'source' || !topic.startsWith('git:') || !src.key.startsWith(`${hostKey}:${topic.slice(4)}:`)) return
  window.clearTimeout(wait)
  wait = window.setTimeout(() => void loadSource(), 120)
})
