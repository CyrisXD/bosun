import { describe, expect, it } from 'vitest'
import { type SideKind, dropHost, fromLocal, placeOf, readLocal } from './side'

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
    expect([where('Work'), where('Home'), where('Empty')]).toEqual(['Projects', 'Bots', 'Projects'])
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
