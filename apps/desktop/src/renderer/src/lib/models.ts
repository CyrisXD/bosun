// What a bot can run, for the model menus: per agent, the models it runs grouped by where they
// run (its sign-in, a server on this computer, OpenRouter, an API key) and the thinking levels each
// takes, as the daemon finds them. The list is a help, never a limit: any name can still be typed.
import { reactive } from 'vue'
import type { ModelGroup, ServedModel } from '@bosun/client'
import type { HostConn } from '../store'

export interface ModelChoice {
  id: string
  note: string
  efforts: string[]
}

/** Per host and agent, its models grouped by where they run (its sign-in first). `undefined`:
 * not asked yet. `null`: the agent is not installed on that host. */
const groups = reactive<Record<string, ModelGroup[] | null | undefined>>({})
const askedAt = new Map<string, number>()
const keyOf = (host: HostConn, harness: string): string => `${host.key}|${harness}`

/** Ask a host what `harness` can run. Asked again after a minute (or when `force`), so a new
 * sign-in, key or server that started shows up. */
export function loadChoices(host: HostConn | null | undefined, harness: string, force = false): void {
  if (!host || !harness) return
  const key = keyOf(host, harness)
  if (!force && Date.now() - (askedAt.get(key) ?? 0) < 60_000) return
  askedAt.set(key, Date.now())
  void host.client
    .call('model.choices', { harness })
    .then((list) => (groups[key] = list))
    .catch(() => askedAt.delete(key))
}

/** Ask again for every agent already asked about on this host: a sign-in, key or server changed. */
export function refreshChoices(host: HostConn): void {
  for (const key of Object.keys(groups)) if (key.startsWith(`${host.key}|`)) loadChoices(host, key.slice(host.key.length + 1), true)
}

/** The groups found, loading them the first time. `null`: the agent is not installed. */
export function groupsOf(host: HostConn | null | undefined, harness: string): ModelGroup[] | null | undefined {
  if (!host || !harness) return []
  loadChoices(host, harness)
  return groups[keyOf(host, harness)]
}

/** The models of one source (`''`: the agent's sign-in). */
export function choicesOf(host: HostConn | null | undefined, harness: string, source = ''): ServedModel[] | null | undefined {
  const all = groupsOf(host, harness)
  if (!all) return all
  return all.find((g) => g.source === source)?.models ?? []
}

const LOCAL: Record<string, string> = { ollama: 'Ollama', splash: 'Splash', lmstudio: 'LM Studio' }

/** Where a bot's model runs, short, so it is never hidden: "OpenRouter", "Splash on this computer",
 * "Anthropic API key". `''` on the agent's own sign-in. */
export function sourceName(host: HostConn | null | undefined, harness: string, source: string | null | undefined): string {
  if (!source) return ''
  const g = (groupsOf(host, harness) ?? []).find((x) => x.source === source)
  if (g?.kind === 'local' || LOCAL[source]) return `${g?.label.replace(/^On this computer · /, '') ?? LOCAL[source] ?? source} on this computer`
  return g?.label ?? 'a model source'
}

/** "262K context · pictures" */
export function servedNote(m: ServedModel): string {
  const parts: string[] = []
  if (m.context) parts.push(`${m.context >= 1e6 ? `${+(m.context / 1e6).toFixed(1)}M` : `${Math.round(m.context / 1e3)}K`} context`)
  if (m.images) parts.push('pictures')
  return parts.join(' · ')
}

/** The models of the agent's sign-in to offer, each with a short note. */
export function modelsOf(host: HostConn | null | undefined, harness: string): ModelChoice[] {
  return (choicesOf(host, harness) ?? []).map((m) => ({ id: m.id, note: m.name && m.name !== m.id ? m.name : m.note || servedNote(m), efforts: m.efforts }))
}

/** Choices that match what was typed: every word must be in the id or the note. */
export function filterModels<T extends { id: string; note: string }>(all: T[], typed: string, limit = 80): T[] {
  const words = typed.toLowerCase().split(/\s+/).filter(Boolean)
  return all.filter((m) => words.every((w) => m.id.toLowerCase().includes(w) || m.note.toLowerCase().includes(w))).slice(0, limit)
}

/** Thinking levels, lightest first, as the agents spell them. */
export const EFFORT_ORDER = ['off', 'none', 'minimal', 'low', 'medium', 'high', 'xhigh', 'max']
const EFFORT_LABEL: Record<string, string> = { off: 'Off', none: 'None', minimal: 'Minimal', low: 'Low', medium: 'Medium', high: 'High', xhigh: 'Extra high', max: 'Max' }
export const effortLabel = (e: string): string => EFFORT_LABEL[e] ?? e.charAt(0).toUpperCase() + e.slice(1)
export const byEffort = (a: string, b: string): number => {
  const i = (e: string): number => (EFFORT_ORDER.includes(e) ? EFFORT_ORDER.indexOf(e) : 99)
  return i(a) - i(b)
}

/** The exact model and level a bot runs, as the daemon works it out at turn time: its own when
 * set and the model takes it, else the account's (the list's `default`). A level the model does
 * not take gives way to the model's own; a model that does not think gets none. A model the list
 * does not know keeps what was set. */
export function resolveRun(list: ServedModel[] | null | undefined, model: string, effort: string): { model: string; effort: string; known?: ServedModel } {
  const all = list ?? []
  const known = model ? all.find((m) => m.id === model) : (all.find((m) => m.default) ?? all[0])
  if (!known) return { model, effort }
  return { model: known.id, effort: !known.efforts.length ? '' : known.efforts.includes(effort) ? effort : known.default_effort, known }
}
