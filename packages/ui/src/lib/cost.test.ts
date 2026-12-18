import type { BudgetState, UsageBucket, UsageRow, UsageSummary } from '@bosun/client'
import { describe, expect, it } from 'vitest'
import { budgetBars, budgetWarning, costLine, costShort, mergeSummaries, rangeBounds, tokens, usageCsv, usd } from './cost'

const bucket = (key: string, cost: number, included = 0): UsageBucket => ({
  key, name: key, calls: 1, input_tokens: 10, output_tokens: 5, cache_tokens: 0, cost_usd: cost, included_usd: included, unknown_calls: 0,
})
const summary = (days: UsageBucket[], bots: UsageBucket[]): UsageSummary => ({
  from: 1, to: 2, total: bucket('', days.reduce((n, d) => n + d.cost_usd, 0)), days, bots, projects: [], models: [], providers: [],
  accounts: [],
})

describe('cost wording', () => {
  it('writes money with two places, four under a cent', () => {
    expect(usd(0)).toBe('$0.00')
    expect(usd(0.0042)).toBe('$0.0042')
    expect(usd(1234.5)).toBe('$1,234.50')
    expect(usd(null)).toBe('not known')
  })
  it('shortens token counts', () => {
    expect([tokens(950), tokens(15200), tokens(250_000), tokens(1_200_000)]).toEqual(['950', '15.2k', '250k', '1.2M'])
  })
  it('says where a cost comes from', () => {
    const t = { id: 'm', input_tokens: 842, output_tokens: 955, cache_tokens: 18300, cost_usd: 0.031, source: 'included', context_tokens: null }
    expect(costLine(t)).toBe('$0.03, included in a subscription · 842 in, 955 out, 18.3k cached')
    expect(costLine({ ...t, cost_usd: null, source: 'unknown', cache_tokens: 0 })).toBe('cost not known · 842 in, 955 out')
    expect(costLine({ ...t, input_tokens: 0, output_tokens: 0, cache_tokens: 0, cost_usd: 0.9, source: 'reported_by_bot' })).toBe('$0.90, reported by the agent')
    expect(costShort(t)).toBe('$0.03')
    expect(costShort({ ...t, cost_usd: null })).toBe('20.1k tokens')
    expect(costShort(undefined)).toBe('')
  })
})

describe('usage CSV', () => {
  const row = (over: Partial<UsageRow>): UsageRow & { host: string } => ({
    id: 'u', at: Date.UTC(2026, 11, 12, 10), bot_id: 'bot_1', project_id: '', chat_id: '', message_id: '', worker_id: '', run_id: '', harness: 'claude',
    provider: 'anthropic', account: '', model: 'claude-test-1', input_tokens: 10, output_tokens: 5, cache_read_tokens: 0, cache_write_tokens: 0, cost_usd: 0.5,
    source: 'reported', request_id: '', what: '', quantity: null, unit: '', host: 'Studio', ...over,
  })
  it('has a header, names instead of ids, oldest first, and quotes what needs it', () => {
    const csv = usageCsv(
      [row({ at: Date.UTC(2026, 11, 12, 11), what: 'speech, "fast"', cost_usd: null, source: 'unknown' }), row({})],
      new Map([['bot_1', 'Ada']]),
    )
    const lines = csv.trimEnd().split('\n')
    expect(lines[0]).toBe('time,host,agent,project,harness,provider,account,model,input_tokens,output_tokens,cache_read_tokens,cache_write_tokens,cost_usd,cost_source,request_id,what,quantity,unit')
    expect(lines[1]).toBe('2026-12-12T10:00:00.000Z,Studio,Ada,,claude,anthropic,,claude-test-1,10,5,0,0,0.5,reported,,,,')
    expect(lines[2]).toBe('2026-12-12T11:00:00.000Z,Studio,Ada,,claude,anthropic,,claude-test-1,10,5,0,0,,unknown,,"speech, ""fast""",,')
    expect(lines).toHaveLength(3)
  })
})

describe('hosts added up', () => {
  it('merges days by date and keeps the bigger spender first', () => {
    const merged = mergeSummaries([
      summary([bucket('2026-12-11', 1), bucket('2026-12-12', 2)], [bucket('a', 3)]),
      summary([bucket('2026-12-12', 4, 1)], [bucket('b', 4, 1)]),
    ])!
    expect(merged.days.map((d) => [d.key, d.cost_usd, d.included_usd, d.calls])).toEqual([['2026-12-11', 1, 0, 1], ['2026-12-12', 6, 1, 2]])
    expect(merged.bots.map((b) => b.key)).toEqual(['b', 'a'])
    expect(merged.total.cost_usd).toBe(7)
    expect(mergeSummaries([])).toBeNull()
  })
})

describe('time ranges', () => {
  const now = new Date(2026, 11, 12, 15, 30).getTime()
  it('start at local midnight', () => {
    expect(rangeBounds('today', '', '', now).from).toBe(new Date(2026, 11, 12).getTime())
    expect(rangeBounds('7d', '', '', now).from).toBe(new Date(2026, 11, 6).getTime())
    expect(rangeBounds('month', '', '', now).from).toBe(new Date(2026, 11, 1).getTime())
    expect(rangeBounds('month', '', '', now).to).toBe(now + 1)
  })
  it('a custom range includes its last day', () => {
    const r = rangeBounds('custom', '2026-11-01', '2026-11-30', now)
    expect([r.from, r.to]).toEqual([new Date(2026, 10, 1).getTime(), new Date(2026, 11, 1).getTime()])
  })
})

describe('budgets', () => {
  const state = (today: number, daily: number | null, s: string, period = 'daily'): BudgetState => ({
    budget: { scope: 'bot', scope_id: 'b', daily_usd: daily, monthly_usd: null }, today_usd: today, month_usd: today, today_included_usd: 0.4, month_included_usd: 0.4, state: s, period,
  })
  it('bars say how each limit stands', () => {
    const [day, month] = budgetBars(state(0.85, 1, 'warn'))
    expect([day!.state, Math.round(day!.share * 100), month!.limit, month!.state]).toEqual(['warn', 85, null, 'ok'])
    expect(budgetBars(state(1.2, 1, 'over'))[0]!.state).toBe('over')
  })
  it('warn in plain words', () => {
    expect(budgetWarning(state(0.5, 1, 'ok', ''), 'Penny')).toBe('')
    expect(budgetWarning(state(0.85, 1, 'warn'), 'Penny')).toBe("Penny has spent 85% of today's budget.")
    expect(budgetWarning(state(1.2, 1, 'over'), 'Penny')).toBe("Penny is over today's budget. The next turn waits for you.")
  })
})
