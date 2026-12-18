// One line per settings section, for a folded row: what it is set to, in muted ink, so most of the
// time nobody needs to open it. Pure functions: the caller passes what it already has.
import type { AgentStatus, ApprovalMode, Bot, BotLibrary, BotSettings, BudgetState, Project, Routine, ServedModel, VaultEntry } from '@bosun/client'
import { usd } from '@bosun/ui/lib/cost'
import { tokenCount } from './library'
import { effortLabel } from './models'

const plural = (n: number, one: string, many = `${one}s`): string => `${n} ${n === 1 ? one : many}`

/** "Claude Code · Opus 5.5 · High". `served` are the models the agent's source offers, to show a
 * model's name rather than its id. */
export function agentSummary(bot: Pick<Bot, 'harness' | 'model' | 'settings'>, agents: Pick<AgentStatus, 'harness' | 'name'>[] = [], served: Pick<ServedModel, 'id' | 'name'>[] = []): string {
  const agent = agents.find((a) => a.harness === bot.harness)?.name ?? bot.harness
  const model = bot.model ? (served.find((m) => m.id === bot.model)?.name ?? bot.model) : 'Default model'
  return [agent, model, bot.settings.effort ? effortLabel(bot.settings.effort) : ''].filter(Boolean).join(' · ')
}

/** "38 lines" of the main memory, or "Empty". */
export function memorySummary(text: string): string {
  const n = text.split('\n').filter((l) => l.trim()).length
  return n ? plural(n, 'line') : 'Empty'
}

/** The first line of the instructions, or "Not written". */
export function instructionsSummary(text: string, max = 48): string {
  const first = text.split('\n').map((l) => l.replace(/^#+\s*|^[-*]\s+/, '').trim()).find(Boolean)
  if (!first) return 'Not written'
  return first.length > max ? `${first.slice(0, max - 1).trimEnd()}…` : first
}

/** "4 skills · 2 MCP · ~6k tokens", counting what the bot has on. */
export function skillsSummary(lib: Pick<BotLibrary, 'items' | 'tokens'> | null | undefined): string {
  if (!lib) return ''
  const on = lib.items.filter((i) => i.on)
  if (!on.length) return 'None'
  const count = (k: string): number => on.filter((i) => i.item.kind === k).length
  const parts = [count('skill') && plural(count('skill'), 'skill'), count('mcp') && `${count('mcp')} MCP`, count('tool') && plural(count('tool'), 'tool')].filter(Boolean)
  return [...parts, `~${tokenCount(lib.tokens)} tokens`].join(' · ')
}

/** "$12 of $50 this month", "$3.10 today" when only a daily limit is set, or "$12 this month". */
export function budgetSummary(s: Pick<BudgetState, 'today_usd' | 'month_usd' | 'budget'> | null | undefined): string {
  if (!s) return ''
  const whole = (n: number): string => (Number.isInteger(n) ? `$${n}` : usd(n))
  if (s.budget.monthly_usd) return `${whole(s.month_usd)} of ${whole(s.budget.monthly_usd)} this month`
  if (s.budget.daily_usd) return `${whole(s.today_usd)} of ${whole(s.budget.daily_usd)} today`
  return `${whole(s.month_usd)} this month`
}

const MODE: Record<ApprovalMode, string> = { ask: 'Ask', auto: 'Auto', never: 'Never ask' }
/** "Ask", or "Ask · 3 rules". */
export function approvalsSummary(mode: ApprovalMode, rules = 0): string {
  return [MODE[mode] ?? mode, rules && plural(rules, 'rule')].filter(Boolean).join(' · ')
}

/** "Any entry", "2 entries" or "None". */
export function vaultSummary(allow: string[] | null, vault: Pick<VaultEntry, 'id'>[] = []): string {
  if (allow === null) return 'Any entry'
  const n = allow.filter((id) => !vault.length || vault.some((e) => e.id === id)).length
  return n ? plural(n, 'entry', 'entries') : 'None'
}

/** "2 routines · 1 paused", or "None". */
export function routinesSummary(routines: Pick<Routine, 'active'>[]): string {
  if (!routines.length) return 'None'
  const paused = routines.filter((r) => !r.active).length
  return [plural(routines.length, 'routine'), paused && `${paused} paused`].filter(Boolean).join(' · ')
}

/** "Same as manager · 3 at once", or "Codex · gpt-5 · 3 at once". */
export function workersSummary(bot: Pick<Bot, 'settings'>, agents: Pick<AgentStatus, 'harness' | 'name'>[] = []): string {
  const s = bot.settings
  const agent = s.worker_harness ? (agents.find((a) => a.harness === s.worker_harness)?.name ?? s.worker_harness) : 'Same harness'
  return [agent, s.worker_model, `${s.max_workers} at once`].filter(Boolean).join(' · ')
}

const KIND: Record<string, string> = { project: 'Project manager', personal: 'Personal', automation: 'Automation', main: 'Main agent' }
/** "Personal", "Automation"… */
export function profileSummary(bot: Pick<Bot, 'kind'>): string {
  return KIND[bot.kind] ?? bot.kind
}

/** "main · 2 run commands". */
export function projectSummary(p: Pick<Project, 'default_branch' | 'run_commands'>): string {
  return [p.default_branch, p.run_commands.length && plural(p.run_commands.length, 'run command')].filter(Boolean).join(' · ')
}

/** "On this computer", "Sandbox · 2 sites" or "Own computer". */
export function isolationSummary(s: Pick<BotSettings, 'isolation' | 'allow_sites'>): string {
  if (s.isolation === 'vm') return 'Own computer'
  if (s.isolation !== 'sandboxed') return 'On this computer'
  return ['Sandbox', s.allow_sites.length ? plural(s.allow_sites.length, 'site') : 'any website'].join(' · ')
}
