import { expect, test, vi } from 'vitest'

vi.stubGlobal('window', { bosunShell: { platform: 'linux' } })
const { keys } = await import('./keys')

test('shortcuts read the way the system writes them', () => {
  expect(keys('⌘⇧S', true)).toBe('⌘⇧S')
  expect(keys('⌘⇧S', false)).toBe('Ctrl+Shift+S')
  expect(keys('⌘↩', false)).toBe('Ctrl+Enter')
  expect(keys('⌘,')).toBe('Ctrl+,')
})
