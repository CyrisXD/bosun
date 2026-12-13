// What right-click menus hold, and the menus several places share.
import type { Worker } from '@bosun/client'
import { reviewWorker } from './source'
import { type HostConn, app, openFold, openWorker, selectBot, setView } from '../store'
import { type SideSort, SORTS } from './side'

export interface MenuEntry {
  label?: string
  /** For tests and for telling entries apart. */
  id?: string
  run?: () => void
  children?: MenuEntry[]
  separator?: boolean
  danger?: boolean
  disabled?: boolean
  checked?: boolean
  /** Drawn indented under the entry above it (a folder under its section). */
  inset?: boolean
}

export const SEP: MenuEntry = { separator: true }

export function copyText(text: string): void {
  void navigator.clipboard.writeText(text).catch(() => {})
}

/** What can be done with a worker, wherever it is listed. */
export function workerMenu(host: HostConn, w: Worker): MenuEntry[] {
  const live = w.status === 'working' || w.status === 'waiting'
  return [
    { label: 'Open terminal', id: 'worker-terminal', run: () => openWorker(w.id), disabled: !w.term_id },
    { label: 'Review changes', id: 'worker-review', run: () => reviewWorker(w.id) },
    SEP,
    { label: 'Copy branch name', id: 'worker-copy-branch', run: () => copyText(w.branch) },
    ...(w.pr_url ? [{ label: 'Open pull request', id: 'worker-open-pr', run: () => void window.bosunShell.openExternal(w.pr_url!) }] : []),
    SEP,
    live
      ? { label: 'Stop worker', id: 'worker-stop', danger: true, run: () => void host.client.call('worker.stop', { id: w.id }).catch(() => {}) }
      : // Removing throws away the worktree, so it is done on the Overview, which asks first.
        { label: 'Remove on Overview…', id: 'worker-manage', run: () => void selectBot(host.key, w.bot_id).then(() => app.sel?.botId === w.bot_id && setView('overview')) },
  ]
}

export function sortMenu(pick: (s: SideSort) => void): MenuEntry {
  return { label: 'Sort by', id: 'sort-by', children: SORTS.map((s) => ({ label: s.label, id: `sort-${s.id}`, checked: app.sideSort === s.id, run: () => pick(s.id) })) }
}

/** Open a settings part of the selected bot: its fold on the panel's Overview. */
export function openSection(section: string): void {
  openFold(section)
}
