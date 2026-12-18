import { describe, expect, it } from 'vitest'
import {
  type SideEntry, type SideKind, addFolder, addSection, folderNameError, homeOf, moveFolder, moveRow, moveSection, placeBefore, placeOf, removeFolder, removeSection,
  iconOf, renameSection, sectionNameError, sideTree, sortRows, startingLayout,
} from './side'

const row = (key: string, kind: SideKind = 'bot', over: Partial<SideEntry> = {}): SideEntry => ({ key, kind, name: key, at: 0, needs: false, busy: false, ...over })
const names = (l: ReturnType<typeof startingLayout>, entries: SideEntry[], sort: Parameters<typeof sideTree>[2] = 'manual'): string[][] =>
  sideTree(l, entries, sort).map((n) => [n.section.name, ...n.items.map((it) => (it.type === 'folder' ? `>${it.folder.name}(${it.rows.map((r) => r.key).join(',')})` : it.key))])

describe('where rows land', () => {
  it('starts with one section a kind, as the list always looked', () => {
    const l = startingLayout()
    const tree = names(l, [row('bot:p', 'project'), row('bot:b'), row('bot:a', 'automation'), row('group:g', 'group')])
    expect(tree).toEqual([['Projects', 'bot:p'], ['Agents', 'bot:b'], ['Automations', 'bot:a'], ['Groups', 'group:g']])
  })

  it('a new row lands loose in its kind’s home; a place to a folder or section that is gone falls back there', () => {
    const l = startingLayout()
    expect(placeOf(l, 'bot:x', 'automation')).toEqual({ section: 's_automations', folder: null })
    l.places.push({ key: 'bot:x', section: 'gone', folder: 'gone' })
    expect(placeOf(l, 'bot:x', 'bot')).toEqual({ section: 's_bots', folder: null })
  })
})

describe('sections', () => {
  it('names are needed and new, whatever their case', () => {
    const l = startingLayout()
    expect(sectionNameError(l, ' ')).not.toBe('')
    expect(sectionNameError(l, 'agents')).not.toBe('')
    expect(sectionNameError(l, 'Agents', 's_bots')).toBe('')
    expect(sectionNameError(l, 'Work')).toBe('')
  })

  it('are made after the one asked from, and move by drag', () => {
    const l = startingLayout()
    const work = addSection(l, ' Work ', 's_projects')
    expect(l.sections.map((s) => s.name)).toEqual(['Projects', 'Work', 'Agents', 'Automations', 'Groups'])
    expect(work.name).toBe('Work')
    moveSection(l, work.id, null)
    expect(l.sections.at(-1)!.id).toBe(work.id)
    moveSection(l, work.id, 's_projects')
    expect(l.sections[0]!.id).toBe(work.id)
  })

  it('deleting one moves everything in it, and its kinds, to another; nothing is lost', () => {
    const l = startingLayout()
    const work = addSection(l, 'Work')
    const f = addFolder(l, work.id, 'Clients')
    moveRow(l, 'bot:a', work.id, f.id)
    moveRow(l, 'bot:b', work.id, null)
    removeSection(l, 's_bots', work.id)
    removeSection(l, work.id, 's_projects')
    expect(l.sections.map((s) => s.name)).toEqual(['Projects', 'Automations', 'Groups'])
    expect(homeOf(l, 'bot')).toBe('s_projects')
    expect(names(l, [row('bot:a'), row('bot:b'), row('bot:c')])[0]).toEqual(['Projects', '>Clients(bot:a)', 'bot:b', 'bot:c'])
  })
})

describe('folders', () => {
  it('names are new within their section only', () => {
    const l = startingLayout()
    addFolder(l, 's_bots', 'Home')
    expect(folderNameError(l, 's_bots', 'home')).not.toBe('')
    expect(folderNameError(l, 's_projects', 'Home')).toBe('')
    expect(folderNameError(l, 's_bots', '')).not.toBe('')
  })

  it('take their rows along to another section, and leave them loose when deleted', () => {
    const l = startingLayout()
    const f = addFolder(l, 's_bots', 'Home')
    moveRow(l, 'bot:a', 's_projects', f.id)
    expect(placeOf(l, 'bot:a', 'bot')).toEqual({ section: 's_bots', folder: f.id })
    moveFolder(l, f.id, 's_groups')
    expect(placeOf(l, 'bot:a', 'bot')).toEqual({ section: 's_groups', folder: f.id })
    removeFolder(l, f.id)
    expect(placeOf(l, 'bot:a', 'bot')).toEqual({ section: 's_groups', folder: null })
    expect(l.order).not.toContain(`folder:${f.id}`)
  })
})

describe('names that clash', () => {
  it('a folder moved or carried by a deleted section into a section with that name gets a number', () => {
    const l = startingLayout()
    const a = addFolder(l, 's_bots', 'Misc')
    const b = addFolder(l, 's_groups', 'misc')
    moveFolder(l, b.id, 's_bots')
    expect(l.folders.find((f) => f.id === b.id)!.name).toBe('misc 2')
    const c = addFolder(l, 's_projects', 'Misc')
    removeSection(l, 's_projects', 's_bots')
    expect(l.folders.map((f) => f.name)).toEqual([a.name, 'misc 2', 'Misc 3'])
    expect(c.section).toBe('s_bots')
  })

  it('names are cut by characters, never through one', () => {
    const l = startingLayout()
    const s = addSection(l, '🙂'.repeat(70))
    expect(Array.from(s.name)).toHaveLength(60)
    expect(s.name).toBe('🙂'.repeat(60))
  })
})

describe('sorts', () => {
  const entries = [row('bot:a', 'bot', { name: 'Zed', at: 1 }), row('bot:b', 'bot', { name: 'alpha', at: 3, busy: true }), row('bot:c', 'bot', { name: 'Mid', at: 2, needs: true })]

  it('Recent, Name and Activity order rows inside a section; sections keep the owner’s order', () => {
    const l = startingLayout()
    moveSection(l, 's_bots', 's_projects')
    expect(names(l, entries, 'recent')[0]).toEqual(['Agents', 'bot:b', 'bot:c', 'bot:a'])
    expect(names(l, entries, 'name')[0]).toEqual(['Agents', 'bot:b', 'bot:c', 'bot:a'])
    expect(names(l, entries, 'activity')[0]).toEqual(['Agents', 'bot:c', 'bot:b', 'bot:a'])
  })

  it('Manual mixes folders and rows where they were dropped; other sorts put folders first', () => {
    const l = startingLayout()
    const f = addFolder(l, 's_bots', 'Home')
    const shown = ['folder:' + f.id, 'bot:a', 'bot:b', 'bot:c']
    placeBefore(l, shown, `folder:${f.id}`, null)
    placeBefore(l, l.order, 'bot:c', 'bot:a')
    expect(names(l, entries)[1]).toEqual(['Agents', 'bot:c', 'bot:a', 'bot:b', `>Home()`])
    expect(names(l, entries, 'recent')[1]).toEqual(['Agents', '>Home()', 'bot:b', 'bot:c', 'bot:a'])
  })

  it('a row never placed comes after the placed ones', () => {
    expect(sortRows([row('x'), row('y'), row('z')], 'manual', ['z']).map((r) => r.key)).toEqual(['z', 'x', 'y'])
  })

  it('counts rows and those that need the owner, folders included', () => {
    const l = startingLayout()
    const f = addFolder(l, 's_bots', 'Home')
    moveRow(l, 'bot:c', 's_bots', f.id)
    const bots = sideTree(l, entries, 'recent')[1]!
    expect([bots.count, bots.needs]).toEqual([3, 1])
    expect(bots.items[0]).toMatchObject({ type: 'folder', needs: 1 })
  })
})

describe('section icons', () => {
  it('uses its own icon, else one from what lands in it', () => {
    const l = startingLayout()
    expect(l.sections.map(iconOf)).toEqual(['folder', 'bot', 'clock', 'users'])
    const s = addSection(l, 'Work', undefined, 's_w', 'briefcase')
    expect(iconOf(s)).toBe('briefcase')
    renameSection(l, 's_w', 'Office', 'house')
    expect(l.sections.find((x) => x.id === 's_w')).toMatchObject({ name: 'Office', icon: 'house' })
    expect(iconOf({ id: 'x', name: 'x', kinds: [], icon: '' })).toBe('layers')
    expect(iconOf({ id: 'x', name: 'x', kinds: ['automation'], icon: '' })).toBe('clock')
  })
})
