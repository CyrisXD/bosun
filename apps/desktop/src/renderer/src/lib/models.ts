// What a bot can run, for the model menus: per agent and account, the models it runs and the
// thinking levels each takes, as the daemon finds them (the agent's own list, OpenRouter's, a
// server on this Mac). The list is a help, never a limit: any name can still be typed.
import { reactive } from 'vue'
import type { ServedModel } from '@bosun/client'
import type { HostConn } from '../store'

export interface ModelChoice {
  id: string
  note: string
  efforts: string[]
}

/** `undefined`: not asked yet. `null`: the agent is not installed on that host. */
const choices = reactive<Record<string, ServedModel[] | null | undefined>>({})
const askedAt = new Map<string, number>()
const keyOf = (host: HostConn, harness: string, account: string, provider: string): string =>
  `${host.key}|${harness}|${account ? `a:${account}` : `p:${provider}`}`

/** Ask a host what `harness` runs on `account` (or on an account on `provider` not made yet, or
 * on the agent's own sign-in). Asked again after a minute, so a new sign-in or model shows up. */
export function loadChoices(host: HostConn | null | undefined, harness: string, account = '', provider = ''): void {
  if (!host || !harness) return
  const key = keyOf(host, harness, account, provider)
  if (Date.now() - (askedAt.get(key) ?? 0) < 60_000) return
  askedAt.set(key, Date.now())
  void host.client
    .call('model.choices', { harness, ...(account ? { account } : {}), ...(provider ? { provider } : {}) })
    .then((list) => (choices[key] = list))
    .catch(() => askedAt.delete(key))
}

/** What was found, loading it the first time. `null`: the agent is not installed. */
export function choicesOf(host: HostConn | null | undefined, harness: string, account = '', provider = ''): ServedModel[] | null | undefined {
  if (!host || !harness) return []
  loadChoices(host, harness, account, provider)
  return choices[keyOf(host, harness, account, provider)]
}

/** "262K context · pictures" */
export function servedNote(m: ServedModel): string {
  const parts: string[] = []
  if (m.context) parts.push(`${m.context >= 1e6 ? `${+(m.context / 1e6).toFixed(1)}M` : `${Math.round(m.context / 1e3)}K`} context`)
  if (m.images) parts.push('pictures')
  return parts.join(' · ')
}

/** The models to offer, each with a short note. */
export function modelsOf(host: HostConn | null | undefined, harness: string, provider: string, account = ''): ModelChoice[] {
  return (choicesOf(host, harness, account, provider) ?? []).map((m) => ({ id: m.id, note: m.name && m.name !== m.id ? m.name : m.note || servedNote(m), efforts: m.efforts }))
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
