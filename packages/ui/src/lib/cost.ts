// How usage and cost are worded and added up. Pure functions: no app state.
import type { BudgetState, UsageBucket, UsageRow, UsageSummary, UsageTotal } from '@bosun/client'

/** Money: two places, or four when it is under a cent. */
export function usd(n: number | null | undefined): string {
  if (n === null || n === undefined) return 'not known'
  if (n > 0 && n < 0.01) return `$${n.toFixed(4)}`
  return `$${n.toLocaleString('en-US', { minimumFractionDigits: 2, maximumFractionDigits: 2 })}`
}

/** Token counts: 950, 15.2k, 1.2M. */
export function tokens(n: number): string {
  if (n < 1000) return String(n)
  if (n < 1_000_000) return `${(n / 1000).toFixed(n < 100_000 ? 1 : 0)}k`
  return `${(n / 1_000_000).toFixed(1)}M`
}

/** Where a cost comes from, in plain words. Every cost on screen says one of these. */
export const SOURCE: Record<string, string> = {
  reported: 'reported by the provider',
  estimated: 'estimated from list prices',
  included: 'included in a subscription',
  local: 'a model on this machine',
  reported_by_bot: 'reported by the agent',
  unknown: 'cost not known',
  mixed: 'from more than one source',
}

/** One line for a message, worker or run: "$0.03, included in a subscription · 842 in, 955 out, 18.3k cached". */
export function costLine(t: Pick<UsageTotal, 'cost_usd' | 'input_tokens' | 'output_tokens' | 'cache_tokens' | 'source'>): string {
  const cost = t.cost_usd === null ? SOURCE.unknown : `${usd(t.cost_usd)}, ${SOURCE[t.source] ?? t.source}`
  const parts = [`${tokens(t.input_tokens)} in`, `${tokens(t.output_tokens)} out`]
  if (t.cache_tokens) parts.push(`${tokens(t.cache_tokens)} cached`)
  return t.input_tokens + t.output_tokens + t.cache_tokens ? `${cost} · ${parts.join(', ')}` : cost
}

/** Short form for a tight row: "$0.03" or "12.4k tokens". */
export function costShort(t: UsageTotal | undefined): string {
  if (!t) return ''
  return t.cost_usd === null ? `${tokens(t.input_tokens + t.output_tokens + t.cache_tokens)} tokens` : usd(t.cost_usd)
}

function field(v: string | number | null | undefined): string {
  const s = v === null || v === undefined ? '' : String(v)
  return /[",\n\r]/.test(s) ? `"${s.replaceAll('"', '""')}"` : s
}

export const CSV_COLUMNS = [
  'time', 'host', 'agent', 'project', 'harness', 'provider', 'account', 'model', 'input_tokens', 'output_tokens',
  'cache_read_tokens', 'cache_write_tokens', 'cost_usd', 'cost_source', 'request_id', 'what', 'quantity', 'unit',
] as const

/** Usage rows as CSV, oldest first. `names` turns bot and project ids into names. */
export function usageCsv(rows: (UsageRow & { host: string })[], names: Map<string, string>): string {
  const lines = rows
    .slice()
    .sort((a, b) => a.at - b.at)
    .map((r) =>
      [
        new Date(r.at).toISOString(), r.host, names.get(r.bot_id) ?? r.bot_id, names.get(r.project_id) ?? r.project_id, r.harness, r.provider,
        r.account, r.model, r.input_tokens, r.output_tokens, r.cache_read_tokens, r.cache_write_tokens, r.cost_usd, r.source, r.request_id,
        r.what, r.quantity, r.unit,
      ]
        .map(field)
        .join(','),
    )
  return [CSV_COLUMNS.join(','), ...lines].join('\n') + '\n'
}

function addBucket(into: UsageBucket, b: UsageBucket): void {
  into.calls += b.calls
  into.input_tokens += b.input_tokens
  into.output_tokens += b.output_tokens
  into.cache_tokens += b.cache_tokens
  into.cost_usd += b.cost_usd
  into.included_usd += b.included_usd
  into.unknown_calls += b.unknown_calls
}

function mergeGroup(lists: UsageBucket[][], byDay = false): UsageBucket[] {
  const map = new Map<string, UsageBucket>()
  for (const b of lists.flat()) {
    const have = map.get(b.key)
    if (have) addBucket(have, b)
    else map.set(b.key, { ...b })
  }
  const all = [...map.values()]
  return byDay ? all.sort((a, b) => a.key.localeCompare(b.key)) : all.sort((a, b) => b.cost_usd + b.included_usd - (a.cost_usd + a.included_usd) || a.name.localeCompare(b.name))
}

/** Each daemon keeps its own usage; the app adds the hosts up. */
export function mergeSummaries(list: UsageSummary[]): UsageSummary | null {
  const first = list[0]
  if (!first) return null
  const total: UsageBucket = { ...first.total, calls: 0, input_tokens: 0, output_tokens: 0, cache_tokens: 0, cost_usd: 0, included_usd: 0, unknown_calls: 0 }
  for (const s of list) addBucket(total, s.total)
  return {
    from: Math.min(...list.map((s) => s.from)),
    to: Math.max(...list.map((s) => s.to)),
    total,
    days: mergeGroup(list.map((s) => s.days), true),
    bots: mergeGroup(list.map((s) => s.bots)),
    projects: mergeGroup(list.map((s) => s.projects)),
    models: mergeGroup(list.map((s) => s.models)),
    providers: mergeGroup(list.map((s) => s.providers)),
    accounts: mergeGroup(list.map((s) => s.accounts ?? [])),
  }
}

export type RangeKey = 'month' | 'today' | '7d' | '30d' | 'custom'
export const RANGES: { key: RangeKey; label: string }[] = [
  { key: 'month', label: 'This month' },
  { key: 'today', label: 'Today' },
  { key: '7d', label: 'Last 7 days' },
  { key: '30d', label: 'Last 30 days' },
  { key: 'custom', label: 'Custom range' },
]

/** A range in ms. Days start at local midnight; a custom range includes its last day. */
export function rangeBounds(key: RangeKey, from: string, to: string, now = Date.now()): { from: number; to: number } {
  const d = new Date(now)
  const midnight = (back: number) => new Date(d.getFullYear(), d.getMonth(), d.getDate() - back).getTime()
  const day = (text: string, plus: number): number | null => {
    const m = /^(\d{4})-(\d{2})-(\d{2})$/.exec(text)
    return m ? new Date(Number(m[1]), Number(m[2]) - 1, Number(m[3]) + plus).getTime() : null
  }
  switch (key) {
    case 'today':
      return { from: midnight(0), to: now + 1 }
    case '7d':
      return { from: midnight(6), to: now + 1 }
    case '30d':
      return { from: midnight(29), to: now + 1 }
    case 'custom':
      return { from: day(from, 0) ?? midnight(29), to: day(to, 1) ?? now + 1 }
    default:
      return { from: new Date(d.getFullYear(), d.getMonth(), 1).getTime(), to: now + 1 }
  }
}

/** A budget's two limits as bars: what is spent, of how much, and how it stands. */
export function budgetBars(s: BudgetState): { label: string; spent: number; included: number; limit: number | null; share: number; state: 'ok' | 'warn' | 'over' }[] {
  const bar = (label: string, spent: number, included: number, limit: number | null) => {
    const share = limit ? spent / limit : 0
    return { label, spent, included, limit, share, state: (share >= 1 ? 'over' : share >= 0.8 ? 'warn' : 'ok') as 'ok' | 'warn' | 'over' }
  }
  return [bar('Today', s.today_usd, s.today_included_usd, s.budget.daily_usd), bar('This month', s.month_usd, s.month_included_usd, s.budget.monthly_usd)]
}

/** What to say when a budget is close or spent. Empty when it is fine. */
export function budgetWarning(s: BudgetState | null | undefined, whose: string): string {
  if (!s || s.state === 'ok') return ''
  const when = s.period === 'daily' ? "today's" : "this month's"
  const [limit, spent] = s.period === 'daily' ? [s.budget.daily_usd, s.today_usd] : [s.budget.monthly_usd, s.month_usd]
  if (s.state === 'over') return `${whose} is over ${when} budget. The next turn waits for you.`
  return `${whose} has spent ${Math.round((spent / (limit || 1)) * 100)}% of ${when} budget.`
}
