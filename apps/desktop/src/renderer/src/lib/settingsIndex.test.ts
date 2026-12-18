import { describe, expect, it } from 'vitest'
import { INDEX, PAGES, searchSettings, settingKey } from './settingsIndex'

describe('the Settings search index', () => {
  it('keys a row by its label', () => {
    expect(settingKey('Show tool steps in chat')).toBe('show-tool-steps-in-chat')
    expect(settingKey('  iOS Simulator ')).toBe('ios-simulator')
  })

  it('finds pages by name and settings by name or other words, pages first', () => {
    expect(searchSettings('').length).toBe(0)
    const tools = searchSettings('tool')
    expect(tools[0]).toMatchObject({ page: { id: 'tools' }, entry: null })
    expect(tools.some((r) => r.entry?.label === 'Show tool steps in chat')).toBe(true)
    expect(searchSettings('ollama').map((r) => r.entry?.label)).toEqual(['Local engines'])
    expect(searchSettings('dark theme').map((r) => r.entry?.label)).toEqual(['Theme'])
    expect(searchSettings('zebra')).toEqual([])
  })

  it('only names pages that exist', () => {
    for (const e of INDEX) expect(PAGES.map((p) => p.id)).toContain(e.page)
  })
})
