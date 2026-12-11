// Turning a parsed diff into rows to draw: line pairs for the split view, the changed words
// inside a changed line, and which unchanged lines sit hidden between two hunks. Pure functions.
import type { GitDiffFile, GitDiffLine, GitHunk } from '@bosun/client'

/** A stretch of a line's text, as character offsets. */
export interface Range {
  from: number
  to: number
}

/** One side of a row in the split view. `line` is the index in the hunk's lines, or -1 for a blank side. */
export interface Cell {
  line: number
  no: number | null
  kind: string
}

export interface SplitRow {
  left: Cell
  right: Cell
}

const WORDS = /[\p{L}\p{N}_]+|\s+|[^\p{L}\p{N}_\s]/gu

/**
 * The part of `a` and of `b` that differs, found by cutting away the words both lines start and
 * end with. Nothing when the lines are equal or share too little for the marks to mean anything.
 */
export function wordDiff(a: string, b: string): [Range | null, Range | null] {
  if (a === b) return [null, null]
  const ta = a.match(WORDS) ?? []
  const tb = b.match(WORDS) ?? []
  let head = 0
  while (head < ta.length && head < tb.length && ta[head] === tb[head]) head++
  let tail = 0
  while (tail < ta.length - head && tail < tb.length - head && ta[ta.length - 1 - tail] === tb[tb.length - 1 - tail]) tail++
  const len = (t: string[], from: number, to: number): number => t.slice(from, to).reduce((n, w) => n + w.length, 0)
  const start = len(ta, 0, head)
  const endA = a.length - len(ta, ta.length - tail, ta.length)
  const endB = b.length - len(tb, tb.length - tail, tb.length)
  const shared = start + (a.length - endA)
  if (shared < Math.max(a.trim().length, b.trim().length) * 0.3) return [null, null]
  return [endA > start ? { from: start, to: endA } : null, endB > start ? { from: start, to: endB } : null]
}

/** Runs of removed lines followed by added lines: `[first removed, removed count, added count]`. */
function blocks(lines: GitDiffLine[]): [number, number, number][] {
  const out: [number, number, number][] = []
  let i = 0
  while (i < lines.length) {
    if (lines[i]!.kind === ' ') {
      i++
      continue
    }
    const start = i
    while (i < lines.length && lines[i]!.kind === '-') i++
    const dels = i - start
    while (i < lines.length && lines[i]!.kind === '+') i++
    out.push([start, dels, i - start - dels])
  }
  return out
}

/** For each line of a hunk, the words that changed in it (when it pairs with a line on the other side). */
export function marks(hunk: GitHunk): (Range | null)[] {
  const out: (Range | null)[] = hunk.lines.map(() => null)
  for (const [start, dels, adds] of blocks(hunk.lines)) {
    for (let k = 0; k < Math.min(dels, adds); k++) {
      const [a, b] = [start + k, start + dels + k]
      ;[out[a], out[b]] = wordDiff(hunk.lines[a]!.text, hunk.lines[b]!.text)
    }
  }
  return out
}

/** A hunk as rows of two sides: unchanged lines on both, removed left, added right. */
export function splitRows(hunk: GitHunk): SplitRow[] {
  const rows: SplitRow[] = []
  const blank: Cell = { line: -1, no: null, kind: '' }
  const cell = (i: number): Cell => {
    const l = hunk.lines[i]!
    return { line: i, no: l.kind === '-' ? l.old : l.new, kind: l.kind }
  }
  let i = 0
  for (const [start, dels, adds] of blocks(hunk.lines)) {
    for (; i < start; i++) rows.push({ left: { line: i, no: hunk.lines[i]!.old, kind: ' ' }, right: cell(i) })
    for (let k = 0; k < Math.max(dels, adds); k++) {
      rows.push({ left: k < dels ? cell(start + k) : blank, right: k < adds ? cell(start + dels + k) : blank })
    }
    i = start + dels + adds
  }
  for (; i < hunk.lines.length; i++) rows.push({ left: { line: i, no: hunk.lines[i]!.old, kind: ' ' }, right: cell(i) })
  return rows
}

/** How many unchanged lines are hidden just above hunk `i` of a file. */
export function hiddenAbove(file: GitDiffFile, i: number): number {
  const hunk = file.hunks[i]!
  if (i === 0) return Math.max(0, hunk.new_start - 1)
  const prev = file.hunks[i - 1]!
  const shown = prev.lines.filter((l) => l.kind !== '-').length
  return Math.max(0, hunk.new_start - (prev.new_start + shown))
}

export interface Token {
  content: string
  color?: string
}

export interface Piece {
  text: string
  color?: string
  changed: boolean
}

/** A line as coloured pieces, cut so the changed words can be marked. Without tokens it is one plain piece. */
export function pieces(text: string, tokens: Token[] | null | undefined, mark: Range | null): Piece[] {
  const base: Token[] = tokens?.length && tokens.map((t) => t.content).join('') === text ? tokens : [{ content: text }]
  if (!mark) return base.map((t) => ({ text: t.content, color: t.color, changed: false }))
  const out: Piece[] = []
  let at = 0
  for (const t of base) {
    const end = at + t.content.length
    for (const [from, to, changed] of [[at, Math.min(end, mark.from), false], [Math.max(at, mark.from), Math.min(end, mark.to), true], [Math.max(at, mark.to), end, false]] as const) {
      if (to > from) out.push({ text: text.slice(from, to), color: t.color, changed })
    }
    at = end
  }
  return out
}

const LANGS: Record<string, string> = {
  rs: 'rust', ts: 'typescript', mts: 'typescript', cts: 'typescript', tsx: 'tsx', js: 'javascript', mjs: 'javascript', cjs: 'javascript', jsx: 'jsx',
  vue: 'vue', svelte: 'svelte', json: 'json', jsonc: 'jsonc', toml: 'toml', yaml: 'yaml', yml: 'yaml', md: 'markdown', mdx: 'mdx', html: 'html', htm: 'html',
  css: 'css', scss: 'scss', less: 'less', py: 'python', rb: 'ruby', go: 'go', java: 'java', kt: 'kotlin', swift: 'swift', c: 'c', h: 'c', cpp: 'cpp', cc: 'cpp',
  hpp: 'cpp', cs: 'csharp', php: 'php', sh: 'shellscript', bash: 'shellscript', zsh: 'shellscript', fish: 'fish', sql: 'sql', xml: 'xml', svg: 'xml',
  lua: 'lua', dart: 'dart', ex: 'elixir', exs: 'elixir', erl: 'erlang', hs: 'haskell', zig: 'zig', nix: 'nix', tf: 'terraform', proto: 'proto',
  graphql: 'graphql', gql: 'graphql', ini: 'ini', diff: 'diff', patch: 'diff', r: 'r', scala: 'scala', clj: 'clojure', ml: 'ocaml', astro: 'astro',
}
const NAMES: Record<string, string> = { dockerfile: 'docker', makefile: 'make', 'cmakelists.txt': 'cmake', '.gitignore': 'ini', '.env': 'dotenv' }

/** The language to colour a file as, from its name. Empty: leave it plain. */
export function langOf(path: string): string {
  const name = path.split('/').pop()!.toLowerCase()
  return NAMES[name] ?? LANGS[name.includes('.') ? name.split('.').pop()! : ''] ?? ''
}
