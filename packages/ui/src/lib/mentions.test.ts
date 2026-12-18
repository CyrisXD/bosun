import type { Bot, Project } from '@bosun/client'
import { expect, test } from 'vitest'
import { filterMentions, mentionAt, mentionOptions, mentionSegments, mentionsIn } from './mentions'

const bot = (id: string, name: string, kind: Bot['kind'] = 'personal', project_id: string | null = null) =>
  ({ id, name, kind, colour: '#44e3ff', project_id }) as Bot
const project = (id: string, name: string) => ({ id, name, colour: '#3d8bff', icon: 'anchor' }) as Project

const bots = [bot('m', 'Bosun', 'main'), bot('r', 'Researcher'), bot('h', 'Harbor', 'project', 'p1'), bot('w', 'Watch Dog', 'automation'), bot('me', 'Helper')]
const projects = [project('p1', 'Harbor'), project('p2', 'Night Owl')]

test('@ offers other agents and projects, never the main agent, a manager or this chat’s own agent', () => {
  const all = mentionOptions({ bots, projects, self: bots[4] })
  expect(all.map((o) => [o.kind, o.label, o.detail])).toEqual([
    ['bot', 'Researcher', 'Agent'],
    ['bot', 'WatchDog', 'Automation'],
    ['project', 'Harbor', 'Project'],
    ['project', 'NightOwl', 'Project'],
  ])
  // A manager is not offered its own project.
  expect(mentionOptions({ bots, projects, self: bots[2] }).map((o) => o.label)).not.toContain('Harbor')
})

test('in a group the members come first, then everyone, then the rest', () => {
  const members = [bot('a', 'Sam North'), bot('b', 'Sam South'), bot('c', 'Juno')]
  const all = mentionOptions({ bots: [...members, ...bots], projects, members })
  expect(all.slice(0, 5).map((o) => o.label)).toEqual(['SamNorth', 'SamSouth', 'Juno', 'everyone', 'Researcher'])
})

test('typing filters by label or any word of the name', () => {
  const all = mentionOptions({ bots, projects })
  expect(filterMentions(all, 'res').map((o) => o.name)).toEqual(['Researcher'])
  expect(filterMentions(all, 'owl').map((o) => o.name)).toEqual(['Night Owl'])
  expect(filterMentions(all, '')).toHaveLength(all.length)
  expect(mentionAt('ask @Re')).toEqual({ start: 4, query: 'Re' })
  expect(mentionAt('mail me@re')).toBeNull()
})

test('a message holds the tags written in it, typed or picked', () => {
  const all = mentionOptions({ bots, projects })
  expect(mentionsIn('ask @Researcher about @NightOwl.', all)).toEqual([
    { kind: 'bot', id: 'r', label: 'Researcher' },
    { kind: 'project', id: 'p2', label: 'NightOwl' },
  ])
  expect(mentionsIn('@Researchers and me@Harbor', all)).toEqual([])
})

test('a sent message splits into text and chips', () => {
  const r = { type: 'mention', kind: 'bot', id: 'r', name: 'Researcher', label: 'Researcher' } as const
  const h = { type: 'mention', kind: 'project', id: 'p1', name: 'Harbor', label: 'Harbor' } as const
  expect(mentionSegments('ask @Researcher, then @Harbor', [r, h])).toEqual([
    { text: 'ask ' },
    { text: '@Researcher', mention: r },
    { text: ', then ' },
    { text: '@Harbor', mention: h },
  ])
  expect(mentionSegments('no tags', [])).toEqual([{ text: 'no tags' }])
})
