import { describe, expect, it } from 'vitest'
import { type SideState, type Sortable, addFolder, folderNameError, moveRow, normalizeSide, placeBefore, placeFolderBefore, removeFolder, sortFolders, sortRows } from './side'

const row = (key: string, over: Partial<Sortable> = {}): Sortable => ({ key, name: key, at: 0, needs: false, busy: false, ...over })
const fresh = (): SideState => normalizeSide(null)

describe('saved sidebar state', () => {
  it('is no folders and the Recent sort when nothing or something broken was saved', () => {
    for (const bad of [null, 'x', 42, [], { folders: 'no', place: 3, order: {}, sort: 'sideways' }]) {
      expect(normalizeSide(bad)).toEqual({ folders: [], place: {}, order: [], sort: 'recent' })
    }
  })

  it('drops malformed folders, placements into folders that are gone, and repeated keys', () => {
    const s = normalizeSide({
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

describe('folders', () => {
  it('refuses an empty name and a name the host already has, whatever its case', () => {
    const s = fresh()
    const work = addFolder(s, 'local', 'Work')
    expect(folderNameError(s, 'local', '  ')).not.toBe('')
    expect(folderNameError(s, 'local', 'work')).not.toBe('')
    expect(folderNameError(s, 'local', 'Play')).toBe('')
    // Its own name while renaming, and the same name on another host, are fine.
    expect(folderNameError(s, 'local', 'WORK', work.id)).toBe('')
    expect(folderNameError(s, 'h_other', 'Work')).toBe('')
  })

  it('puts a new folder first and keeps its rows, loose, when it is deleted', () => {
    const s = fresh()
    const a = addFolder(s, 'local', 'A')
    const b = addFolder(s, 'local', 'B')
    expect(s.folders.map((f) => f.name)).toEqual(['B', 'A'])
    moveRow(s, 'local/1', a.id)
    moveRow(s, 'local/2', b.id)
    removeFolder(s, a.id)
    expect(s.folders.map((f) => f.name)).toEqual(['B'])
    expect(s.place).toEqual({ 'local/2': b.id })
  })

  it('moves a row in, out, and ignores a folder that does not exist', () => {
    const s = fresh()
    const a = addFolder(s, 'local', 'A')
    moveRow(s, 'local/1', a.id)
    expect(s.place['local/1']).toBe(a.id)
    moveRow(s, 'local/1', 'nope')
    expect(s.place['local/1']).toBeUndefined()
    moveRow(s, 'local/1', a.id)
    moveRow(s, 'local/1', null)
    expect(s.place).toEqual({})
  })

  it('reorders folders by hand', () => {
    const s = fresh()
    const [c, b, a] = [addFolder(s, 'local', 'C'), addFolder(s, 'local', 'B'), addFolder(s, 'local', 'A')]
    placeFolderBefore(s, c.id, a.id)
    expect(s.folders.map((f) => f.name)).toEqual(['C', 'A', 'B'])
    placeFolderBefore(s, c.id, null)
    expect(s.folders.map((f) => f.name)).toEqual(['A', 'B', 'C'])
    placeFolderBefore(s, b.id, b.id)
    expect(s.folders.map((f) => f.name)).toEqual(['A', 'B', 'C'])
  })
})

describe('sorting rows', () => {
  const rows = [row('b', { name: 'Beta', at: 5 }), row('a', { name: 'alpha', at: 9, busy: true }), row('c', { name: 'Gamma 10', at: 1, needs: true }), row('d', { name: 'Gamma 2', at: 1 })]
  const keys = (list: Sortable[]): string => list.map((r) => r.key).join('')

  it('Recent: newest first, ties as they came', () => expect(keys(sortRows(rows, 'recent', []))).toBe('abcd'))
  it('Name: by name, numbers by value, case ignored', () => expect(keys(sortRows(rows, 'name', []))).toBe('abdc'))
  it('Activity: what needs the owner, then what is busy, then newest', () => expect(keys(sortRows(rows, 'activity', []))).toBe('cabd'))
  it('Manual: the saved order, rows never placed after it as they came', () => expect(keys(sortRows(rows, 'manual', ['d', 'gone', 'a']))).toBe('dabc'))

  it('a drag in Manual keeps rows that were never dragged where they are on screen', () => {
    const s = fresh()
    placeBefore(s, ['b', 'a', 'c', 'd'], 'd', 'a')
    expect(s.order).toEqual(['b', 'd', 'a', 'c'])
    placeBefore(s, ['b', 'd', 'a', 'c'], 'b', null)
    expect(s.order).toEqual(['d', 'a', 'c', 'b'])
  })
})

describe('sorting folders', () => {
  const f = (name: string, rows: Sortable[]) => ({ folder: { id: name, name, host: 'local' }, rows })
  const all = [f('Zed', [row('1', { at: 3 })]), f('empty', []), f('Mid', [row('2', { at: 9, needs: true })]), f('alpha', [row('3', { at: 5, busy: true })])]
  const names = (sort: Parameters<typeof sortFolders>[1]): string => sortFolders(all, sort).map((x) => x.folder.name).join(' ')

  it('Manual keeps the owner’s order', () => expect(names('manual')).toBe('Zed empty Mid alpha'))
  it('Name ignores case', () => expect(names('name')).toBe('alpha empty Mid Zed'))
  it('Recent: by the newest row inside, empty folders last', () => expect(names('recent')).toBe('Mid alpha Zed empty'))
  it('Activity: a folder holding something that needs the owner leads', () => expect(names('activity')).toBe('Mid alpha Zed empty'))
})
