import type { GitDiffFile, GitDiffLine, GitHunk } from '@bosun/client'
import { describe, expect, it } from 'vitest'
import { hiddenAbove, langOf, marks, pieces, splitRows, wordDiff } from './diff'

function hunk(text: string, oldStart = 1, newStart = 1): GitHunk {
  let [o, n] = [oldStart, newStart]
  const lines: GitDiffLine[] = text.split('\n').map((raw) => {
    const kind = raw[0]!
    return { kind, text: raw.slice(1), old: kind === '+' ? null : o++, new: kind === '-' ? null : n++ }
  })
  return { header: '', old_start: oldStart, new_start: newStart, lines }
}

describe('wordDiff', () => {
  it('marks only the words that changed', () => {
    const [a, b] = wordDiff('    let total = count + 1;', '    let total = count + offset;')
    expect('    let total = count + 1;'.slice(a!.from, a!.to)).toBe('1')
    expect('    let total = count + offset;'.slice(b!.from, b!.to)).toBe('offset')
  })
  it('marks nothing on one side when words were only added', () => {
    const [a, b] = wordDiff('call(one)', 'call(one, two)')
    expect(a).toBeNull()
    expect('call(one, two)'.slice(b!.from, b!.to)).toBe(', two')
  })
  it('gives up on lines that share too little', () => {
    expect(wordDiff('fn main() {', 'const answer = 42')).toEqual([null, null])
    expect(wordDiff('same', 'same')).toEqual([null, null])
  })
  it('counts unicode letters as words', () => {
    const [a, b] = wordDiff('say("olé señor")', 'say("olé señora")')
    expect('say("olé señor")'.slice(a!.from, a!.to)).toBe('señor')
    expect('say("olé señora")'.slice(b!.from, b!.to)).toBe('señora')
  })
})

describe('rows', () => {
  const h = hunk(' fn main() {\n-    old(1);\n-    gone();\n+    new(1);\n }\n+// end')
  it('pairs removed and added lines for word marks', () => {
    const m = marks(h)
    expect(m.map((r) => r && h.lines[m.indexOf(r)]!.text.slice(r.from, r.to))).toEqual([null, 'old', null, 'new', null, null])
  })
  it('lays a hunk out in two columns', () => {
    const rows = splitRows(h).map((r) => [r.left.no, r.left.kind, r.right.no, r.right.kind])
    expect(rows).toEqual([
      [1, ' ', 1, ' '],
      [2, '-', 2, '+'],
      [3, '-', null, ''],
      [4, ' ', 3, ' '],
      [null, '', 4, '+'],
    ])
  })
  it('counts the unchanged lines hidden between hunks', () => {
    const file = { hunks: [hunk(' a\n-b\n+c\n d', 10, 10), hunk(' x\n+y', 30, 30)] } as GitDiffFile
    expect(hiddenAbove(file, 0)).toBe(9)
    expect(hiddenAbove(file, 1)).toBe(17)
  })
})

describe('pieces', () => {
  it('cuts coloured tokens at the changed words', () => {
    const tokens = [{ content: 'let ', color: '#a' }, { content: 'total', color: '#b' }, { content: ' = 1', color: '#c' }]
    expect(pieces('let total = 1', tokens, { from: 6, to: 12 })).toEqual([
      { text: 'let ', color: '#a', changed: false },
      { text: 'to', color: '#b', changed: false },
      { text: 'tal', color: '#b', changed: true },
      { text: ' = ', color: '#c', changed: true },
      { text: '1', color: '#c', changed: false },
    ])
  })
  it('falls back to plain text when the tokens are for other text', () => {
    expect(pieces('abc', [{ content: 'zzz' }], null)).toEqual([{ text: 'abc', color: undefined, changed: false }])
  })
})

describe('langOf', () => {
  it('reads the language from the file name', () => {
    expect([langOf('src/main.rs'), langOf('a/b/App.vue'), langOf('Dockerfile'), langOf('notes'), langOf('x.unknownext')]).toEqual(['rust', 'vue', 'docker', '', ''])
  })
})
