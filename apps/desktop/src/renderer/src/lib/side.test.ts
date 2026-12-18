import { describe, expect, it } from 'vitest'
import { type SideKind, addFolder, dropHost, fromLocal, mergeLayouts, moveRow, placeOf, readLocal, startingLayout } from './side'

describe('what this desktop kept before sections', () => {
  it('is no folders and the Recent sort when nothing or something broken was saved', () => {
    for (const bad of [null, 'x', 42, [], { folders: 'no', place: 3, order: {}, sort: 'sideways' }]) {
      expect(readLocal(bad)).toEqual({ folders: [], place: {}, order: [], sort: 'recent' })
    }
  })

  it('drops malformed folders, placements into folders that are gone, and repeated keys', () => {
    const s = readLocal({
      folders: [{ id: 'a', name: ' Work ', host: 'local' }, { id: 'a', name: 'Again', host: 'local' }, { id: 'b', name: '   ', host: 'local' }, { name: 'no id' }, null],
      place: { 'local/1': 'a', 'local/2': 'gone', 'local/3': 7 },
      order: ['local/1', 'local/1', 5, 'local/2'],
      sort: 'manual',
    })
    expect(s.folders).toEqual([{ id: 'a', name: 'Work', host: 'local' }])
    expect(s.place).toEqual({ 'local/1': 'a' })
    expect(s.order).toEqual(['local/1', 'local/2'])
    expect(s.sort).toBe('manual')
  })
})

describe('carrying old folders to a host', () => {
  const kinds: Record<string, SideKind> = { p1: 'project', p2: 'project', b1: 'bot', b2: 'bot', a1: 'automation' }
  const kindOf = (id: string): SideKind | null => kinds[id] ?? null
  const local = readLocal({
    folders: [{ id: 'w', name: 'Work', host: 'local' }, { id: 'h', name: 'Home', host: 'local' }, { id: 'e', name: 'Empty', host: 'local' }, { id: 'r', name: 'Remote', host: 'h_m5' }],
    place: { 'local/p1': 'w', 'local/p2': 'w', 'local/b1': 'w', 'local/b2': 'h', 'local/gone': 'h', 'h_m5/x': 'r' },
    order: ['local/b1', 'local/p2', 'local/gone'],
    sort: 'name',
  })

  it('puts each folder in the section of most of its rows, keeps rows in it and the Manual order', () => {
    const l = fromLocal(local, 'local', null, kindOf)!
    const where = (id: string): string => l.sections.find((s) => s.id === l.folders.find((f) => f.name === id)!.section)!.name
    expect(l.folders.map((f) => f.name).sort()).toEqual(['Empty', 'Home', 'Work'])
    expect([where('Work'), where('Home'), where('Empty')]).toEqual(['Projects', 'Agents', 'Projects'])
    const work = l.folders.find((f) => f.name === 'Work')!.id
    expect(placeOf(l, 'bot:b1', 'bot')).toEqual({ section: 's_projects', folder: work })
    expect(l.places.some((p) => p.key === 'bot:gone')).toBe(false)
    expect(l.order.slice(3)).toEqual(['bot:b1', 'bot:p2'])
  })

  it('adds to a host that is arranged already: a folder of the same name is joined, its own order stays', () => {
    const base = fromLocal(readLocal({ folders: [{ id: 'x', name: 'Work', host: 'local' }], place: {}, order: [], sort: 'recent' }), 'local', null, kindOf)!
    base.rev = 3
    base.order = ['bot:b2']
    const l = fromLocal(local, 'local', base, kindOf)!
    expect(l.folders.filter((f) => f.section === 's_projects').map((f) => f.name).sort()).toEqual(['Empty', 'Work'])
    expect(l.order.filter((k) => k.startsWith('bot:'))).toEqual(['bot:b2'])
    expect(l.rev).toBe(3)
  })

  it('a second run adds nothing, and a row the host placed stays put', () => {
    const once = fromLocal(local, 'local', null, kindOf)!
    once.rev = 1
    once.places = once.places.map((p) => (p.key === 'bot:b2' ? { key: 'bot:b2', section: 's_groups', folder: null } : p))
    const twice = fromLocal(local, 'local', once, kindOf)!
    expect(twice.folders.map((f) => f.name).sort()).toEqual(['Empty', 'Home', 'Work'])
    expect(twice.places.find((p) => p.key === 'bot:b2')).toEqual({ key: 'bot:b2', section: 's_groups', folder: null })
  })

  it('does nothing for a host with no old folders, and forgets a host once carried', () => {
    expect(fromLocal(local, 'h_other', null, kindOf)).toBeNull()
    const left = dropHost(local, 'local')
    expect(left.folders.map((f) => f.name)).toEqual(['Remote'])
    expect(left.place).toEqual({ 'h_m5/x': 'r' })
    expect(left.order).toEqual([])
    expect(left.sort).toBe('name')
  })
})

describe('the list of every machine', () => {
  it('merges sections and folders by name, keeps each row where its machine put it', () => {
    const studio = startingLayout()
    const work = addFolder(studio, 's_automations', 'Nightly jobs')
    moveRow(studio, 'bot:b1', 's_automations', work.id)
    const mini = startingLayout()
    mini.sections[2]!.name = 'automations'
    const f = addFolder(mini, 's_automations', 'nightly jobs')
    moveRow(mini, 'bot:b2', 's_automations', f.id)
    moveRow(mini, 'group:g1', 's_bots', null)
    const all = mergeLayouts([{ hostId: 'h_studio', layout: studio }, { hostId: 'h_mini', layout: mini }])
    expect(all.sections.map((s) => s.name)).toEqual(['Projects', 'Agents', 'Automations', 'Groups'])
    expect(all.folders).toHaveLength(1)
    expect(placeOf(all, 'bot:h_studio/b1', 'automation')).toEqual({ section: 's_automations', folder: work.id })
    expect(placeOf(all, 'bot:h_mini/b2', 'automation')).toEqual({ section: 's_automations', folder: work.id })
    expect(placeOf(all, 'group:h_mini/g1', 'group')).toEqual({ section: 's_bots', folder: null })
    expect(all.sections.flatMap((s) => s.kinds)).toEqual(['project', 'bot', 'automation', 'group'])
  })

  it('gives a section whose id another machine uses for another name the same id every time', () => {
    const a = startingLayout()
    const b = startingLayout()
    b.sections[1] = { ...b.sections[1]!, name: 'Testers' }
    const parts = [{ hostId: 'h_studio', layout: a }, { hostId: 'h_mini', layout: b }]
    const once = mergeLayouts(parts)
    expect(mergeLayouts(parts)).toEqual(once)
    const testers = once.sections.find((s) => s.name === 'Testers')!
    expect(testers.id).toBe(`${b.sections[1]!.id}-h_mini`)
  })
})
