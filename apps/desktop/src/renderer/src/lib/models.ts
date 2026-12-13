// Model names to offer when one is picked for a bot. The list is a help, never a limit: any name
// can still be typed. It comes from the host's price table (`provider/model` ids) plus the short
// names an agent takes for "the latest of this kind".
import { reactive } from 'vue'
import type { LocalServer, ServedModel } from '@bosun/client'
import type { HostConn } from '../store'

export interface ModelChoice {
  id: string
  note: string
}

const known = reactive<Record<string, string[]>>({})

/** Ask a host for its model ids. An older daemon has no list; then only the short names show. */
const asking = new Set<string>()
export function loadModels(host: HostConn | null | undefined): void {
  // A list that came back empty or not at all (the host was away) is asked for again next time.
  loadLocalServers(host)
  if (!host || known[host.key]?.length || asking.has(host.key)) return
  const key = host.key
  asking.add(key)
  known[key] ??= []
  void host.client
    .call('model.list')
    .then((ids) => (known[key] = ids))
    .catch(() => {})
    .finally(() => asking.delete(key))
}

/** What the model servers on a host serve (Ollama, Splash, LM Studio), asked again after a minute. */
const local = reactive<Record<string, LocalServer[]>>({})
const localAt = new Map<string, number>()
export function loadLocalServers(host: HostConn | null | undefined): void {
  if (!host) return
  if (Date.now() - (localAt.get(host.key) ?? 0) < 60_000) return
  const key = host.key
  localAt.set(key, Date.now())
  void host.client
    .call('localmodel.servers')
    .then((list) => (local[key] = list))
    .catch(() => localAt.delete(key))
}

/** Models an agent says it can run (Pi lists what its sign-ins and keys allow), per host. Asked
 * again after a minute, so a new sign-in shows up the next time a picker opens. */
const agentModels = reactive<Record<string, ServedModel[]>>({})
const askedAt = new Map<string, number>()
export function loadAgentModels(host: HostConn | null | undefined, harness: string): void {
  if (!host || harness !== 'pi') return
  const key = `${host.key}:${harness}`
  if (Date.now() - (askedAt.get(key) ?? 0) < 60_000) return
  askedAt.set(key, Date.now())
  void host.client
    .call('harness.models', { harness })
    .then((list) => (agentModels[key] = list ?? []))
    .catch(() => askedAt.delete(key))
}

/** "262K context · pictures" */
export function servedNote(m: ServedModel): string {
  const parts: string[] = []
  if (m.context) parts.push(`${m.context >= 1e6 ? `${+(m.context / 1e6).toFixed(1)}M` : `${Math.round(m.context / 1e3)}K`} context`)
  if (m.images) parts.push('pictures')
  return parts.join(' · ')
}

const LOCAL_KINDS = ['ollama', 'splash', 'lmstudio']

const CLAUDE_ALIASES: ModelChoice[] = [
  { id: 'fable', note: 'Latest Fable' },
  { id: 'opus', note: 'Latest Opus' },
  { id: 'sonnet', note: 'Latest Sonnet' },
  { id: 'haiku', note: 'Latest Haiku' },
]

/**
 * What to offer for an agent and the account that pays. OpenRouter takes the ids as they are;
 * a provider's own API (and the agent's own sign-in) takes them without the provider in front,
 * and Anthropic writes versions with dashes.
 */
export function modelChoices(ids: string[], harness: string, provider: string, agent: ServedModel[] = [], served: ServedModel[] = []): ModelChoice[] {
  // A server on this Mac runs only what it serves; a compatible server's list is not known.
  if (LOCAL_KINDS.includes(provider)) return served.map((m) => ({ id: m.id, note: servedNote(m) }))
  if (provider === 'compatible') return []
  // What Pi itself says it can run is the truest list there is.
  if (harness === 'pi' && !provider && agent.length) return agent.map((m) => ({ id: m.id, note: servedNote(m) }))
  if (provider === 'openrouter') return ids.map((id) => ({ id, note: '' }))
  const from = (prefix: string, dashes: boolean): ModelChoice[] =>
    ids.filter((id) => id.startsWith(prefix)).map((id) => ({ id: dashes ? id.slice(prefix.length).replaceAll('.', '-') : id.slice(prefix.length), note: '' }))
  // Pi on its own sign-in takes `provider/id` (Anthropic's with dashes) or a short name it matches.
  if (harness === 'pi' && !provider) {
    const anthropic = ids.filter((id) => id.startsWith('anthropic/')).map((id) => ({ id: id.replaceAll('.', '-'), note: '' }))
    return [...CLAUDE_ALIASES, ...anthropic, ...ids.filter((id) => id.startsWith('openai/')).map((id) => ({ id, note: '' }))]
  }
  if (harness === 'claude' || provider === 'anthropic') return [...CLAUDE_ALIASES, ...from('anthropic/', true)]
  if (harness === 'codex' || provider === 'openai') return from('openai/', false)
  return ids.map((id) => ({ id, note: '' }))
}

export function modelsOf(host: HostConn | null | undefined, harness: string, provider: string): ModelChoice[] {
  const served = (host && local[host.key]?.find((s) => s.kind === provider)?.models) || []
  return modelChoices((host && known[host.key]) || [], harness, provider, (host && agentModels[`${host.key}:${harness}`]) || [], served)
}

/** Choices that match what was typed: every word must be in the id or the note. */
export function filterModels(all: ModelChoice[], typed: string, limit = 80): ModelChoice[] {
  const words = typed.toLowerCase().split(/\s+/).filter(Boolean)
  return all.filter((m) => words.every((w) => m.id.toLowerCase().includes(w) || m.note.toLowerCase().includes(w))).slice(0, limit)
}
