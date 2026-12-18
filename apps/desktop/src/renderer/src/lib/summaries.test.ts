import type { BotLibrary, BotSettings } from '@bosun/client'
import { describe, expect, it } from 'vitest'
import {
  agentSummary, approvalsSummary, budgetSummary, instructionsSummary, memorySummary, profileSummary, projectSummary, routinesSummary, skillsSummary, vaultSummary,
  workersSummary,
} from './summaries'

const settings = (over: Partial<BotSettings> = {}): BotSettings =>
  ({ effort: 'high', worker_harness: '', worker_model: '', max_workers: 3, workers_open_prs: false, vault_allow: null, mcp_servers: [], skills_off: [], nightly_tidy: false, ...over }) as BotSettings
const item = (kind: string, on = true) => ({ item: { kind } as BotLibrary['items'][number]['item'], on })

describe('folded section summaries', () => {
  it('names the agent, the model by its menu name and the thinking', () => {
    const agents = [{ harness: 'claude', name: 'Claude Code' }]
    expect(agentSummary({ harness: 'claude', model: 'claude-opus-5-5', settings: settings() }, agents, [{ id: 'claude-opus-5-5', name: 'Opus 5.5' }])).toBe('Claude Code · Opus 5.5 · High')
    expect(agentSummary({ harness: 'pi', model: null, settings: settings({ effort: '' }) })).toBe('pi · Default model')
  })

  it('counts memory lines and shortens instructions', () => {
    expect(memorySummary('- tea\n\n- Lisbon\n')).toBe('2 lines')
    expect(memorySummary('- one')).toBe('1 line')
    expect(memorySummary('  \n')).toBe('Empty')
    expect(instructionsSummary('# Job\n\nKeep short notes.')).toBe('Job')
    expect(instructionsSummary('')).toBe('Not written')
    expect(instructionsSummary('x'.repeat(60), 10)).toBe(`${'x'.repeat(9)}…`)
  })

  it('counts what an agent has from the Library and its token cost', () => {
    expect(skillsSummary({ items: [item('skill'), item('skill'), item('skill'), item('skill'), item('mcp'), item('mcp'), item('skill', false)], tokens: 6100 })).toBe('4 skills · 2 MCP · ~6.1k tokens')
    expect(skillsSummary({ items: [item('tool'), item('mcp', false)], tokens: 9 })).toBe('1 tool · ~9 tokens')
    expect(skillsSummary({ items: [], tokens: 0 })).toBe('None')
    expect(skillsSummary(null)).toBe('')
  })

  it('puts spend against the budget', () => {
    const b = (daily: number | null, monthly: number | null) => ({ today_usd: 3.1, month_usd: 12, budget: { daily_usd: daily, monthly_usd: monthly } }) as Parameters<typeof budgetSummary>[0]
    expect(budgetSummary(b(null, 50))).toBe('$12 of $50 this month')
    expect(budgetSummary(b(5, null))).toBe('$3.10 of $5 today')
    expect(budgetSummary(b(null, null))).toBe('$12 this month')
  })

  it('says approvals, vault access, routines, workers, profile and project in a few words', () => {
    expect(approvalsSummary('ask')).toBe('Ask')
    expect(approvalsSummary('never', 3)).toBe('Never ask · 3 rules')
    expect(vaultSummary(null)).toBe('Any entry')
    expect(vaultSummary(['a', 'gone'], [{ id: 'a' }, { id: 'b' }])).toBe('1 entry')
    expect(vaultSummary([])).toBe('None')
    expect(routinesSummary([{ active: true }, { active: false }])).toBe('2 routines · 1 paused')
    expect(routinesSummary([])).toBe('None')
    expect(workersSummary({ settings: settings({ worker_harness: 'codex', worker_model: 'gpt-5' }) }, [{ harness: 'codex', name: 'Codex' }])).toBe('Codex · gpt-5 · 3 at once')
    expect(workersSummary({ settings: settings() })).toBe('Same harness · 3 at once')
    expect(profileSummary({ kind: 'automation' })).toBe('Automation')
    expect(projectSummary({ default_branch: 'main', run_commands: [{ name: 'dev', command: 'pnpm dev' }] })).toBe('main · 1 run command')
  })
})
