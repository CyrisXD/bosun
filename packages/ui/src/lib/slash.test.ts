import { expect, test } from 'vitest'
import type { BudgetState } from '@bosun/client'
import { commandIn, filterSlash, literalSlash, slashAt, slashOptions, spendLine } from './slash'

const skills = [
  { name: 'deploy', description: 'Ship the app to the store.' },
  { name: 'pdf-tools', description: 'Fill and split PDF files.' },
]
const all = slashOptions({ skills: [{ skills }], commands: ['clear', 'compact', 'remember', 'stop', 'usage'] })

test('/ offers the agent’s skills, then the commands this app runs, in a fixed order', () => {
  expect(all.map((o) => `${o.kind}:${o.name}`)).toEqual(['skill:deploy', 'skill:pdf-tools', 'command:clear', 'command:compact', 'command:remember', 'command:usage', 'command:stop'])
  expect(all.find((o) => o.name === 'remember')?.arg).toBe('fact')
})

test('a typed word matches the name first, then letters in order, then the description', () => {
  expect(filterSlash(all, '').length).toBe(7)
  expect(filterSlash(all, 'c').map((o) => o.name)).toEqual(['clear', 'compact'])
  expect(filterSlash(all, 'tools').map((o) => o.name)).toEqual(['pdf-tools'])
  expect(filterSlash(all, 'dpl').map((o) => o.name)).toEqual(['deploy'])
  expect(filterSlash(all, 'store').map((o) => o.name)).toEqual(['deploy'])
  expect(filterSlash(all, 'split').map((o) => o.name)).toEqual(['pdf-tools'])
  expect(filterSlash(all, 'zzz')).toEqual([])
})

test('skills come before commands, each best fit first', () => {
  // "pdf-tools" has an s in its name; "deploy" only in its description. Then the commands.
  expect(filterSlash(all, 's').map((o) => o.name).slice(0, 4)).toEqual(['pdf-tools', 'deploy', 'stop', 'usage'])
})

test('/usage says what was spent today and this month', () => {
  const s = { budget: { daily_usd: null, monthly_usd: null }, today_usd: 0.42, month_usd: 3.1, today_included_usd: 0, month_included_usd: 0, state: 'ok', period: '' } as unknown as BudgetState
  expect(spendLine('Ada', s)).toBe('Ada has spent $0.42 today and $3.10 this month.')
})

test('in a group each member’s skills carry the member', () => {
  const bot = { id: 'b1', name: 'Ada Lovelace', colour: '#f00', label: 'Ada' }
  const opts = slashOptions({ skills: [{ bot, skills: [skills[0]!] }], commands: [] })
  expect(opts[0]?.bot?.label).toBe('Ada')
})

test('/ opens only at the start of a line, and // is not a /word', () => {
  expect(slashAt('/')).toEqual({ start: 0, query: '' })
  expect(slashAt('/dep')).toEqual({ start: 0, query: 'dep' })
  expect(slashAt('first line\n/cl')).toEqual({ start: 11, query: 'cl' })
  expect(slashAt('a /cl')).toBeNull()
  expect(slashAt('//')).toBeNull()
  expect(slashAt('/deploy now')).toBeNull()
})

test('a whole command is read; unknown words and commands with extra words are plain text', () => {
  expect(commandIn('/stop')).toEqual({ name: 'stop', arg: '' })
  expect(commandIn('  /remember The owner likes tea. ')).toEqual({ name: 'remember', arg: 'The owner likes tea.' })
  expect(commandIn('/stop the press')).toBeNull()
  expect(commandIn('/nope')).toBeNull()
  expect(commandIn('please /stop')).toBeNull()
  expect(literalSlash('//etc/hosts is odd')).toBe('/etc/hosts is odd')
  expect(literalSlash('/etc')).toBe('/etc')
})
