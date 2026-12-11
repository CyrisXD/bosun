<script setup lang="ts">
// One file of a diff: its hunks as lines (one column or two), with syntax colours and the changed
// words marked. Lines between hunks stay hidden; a note says how many.
import type { GitDiffFile } from '@bosun/client'
import { ChevronRight } from 'lucide-vue-next'
import { computed, ref, shallowRef, watch } from 'vue'
import { type Token, hiddenAbove, langOf, marks, pieces, splitRows } from '@bosun/ui/lib/diff'
import { tokenize } from '../../lib/highlight'

const props = defineProps<{ file: GitDiffFile; split: boolean; theme: 'dark' | 'light' }>()

const lineCount = computed(() => props.file.hunks.reduce((n, h) => n + h.lines.length, 0))
/** A very long diff starts folded, so the page stays quick. */
const folded = ref(lineCount.value > 1500)
watch(() => props.file.path, () => (folded.value = lineCount.value > 1500))

const hunks = computed(() => props.file.hunks.map((h, i) => ({ hunk: h, hidden: hiddenAbove(props.file, i), marks: marks(h), rows: props.split ? splitRows(h) : [] })))

/** Syntax tokens per hunk, per line. Filled in after the first paint. */
const tokens = shallowRef<(Token[] | null)[][]>([])
let turn = 0
watch(
  [() => props.file, () => props.theme, folded],
  async () => {
    const mine = ++turn
    tokens.value = []
    const lang = langOf(props.file.path)
    if (!lang || folded.value || props.file.binary || lineCount.value > 4000) return
    const out: (Token[] | null)[][] = []
    for (const h of props.file.hunks) {
      // Each side is coloured as its own text, so a removed line does not confuse the lines after it.
      const olds = h.lines.filter((l) => l.kind !== '+')
      const news = h.lines.filter((l) => l.kind !== '-')
      const [a, b] = await Promise.all([
        tokenize(olds.map((l) => l.text).join('\n'), lang, props.theme),
        tokenize(news.map((l) => l.text).join('\n'), lang, props.theme),
      ])
      if (mine !== turn) return
      let [o, n] = [0, 0]
      out.push(h.lines.map((l) => (l.kind === '-' ? (a?.[o++] ?? null) : ((l.kind === ' ' && o++, b?.[n++]) ?? null))))
    }
    tokens.value = out
  },
  { immediate: true },
)

const BG: Record<string, string> = { '+': 'bg-success/10', '-': 'bg-destructive/10' }
const MARK: Record<string, string> = { '+': 'rounded-[3px] bg-success/30', '-': 'rounded-[3px] bg-destructive/30' }
const STATUS: Record<string, string> = { A: 'New', D: 'Deleted', R: 'Renamed', M: '' }
const NO = 'w-11 shrink-0 pr-2 text-right text-faint-foreground select-none'
const SIGN = 'w-4 shrink-0 text-center text-faint-foreground select-none'
const CODE = 'selectable min-w-0 flex-1 break-all whitespace-pre-wrap'
</script>

<template>
  <section class="border-b border-border" data-testid="diff-file" :data-path="file.path" :data-status="file.status">
    <button type="button" class="sticky top-0 z-[1] flex h-8 w-full items-center gap-2 bg-background px-3 text-left text-[13px]" :aria-expanded="!folded" data-testid="diff-file-head" @click="folded = !folded">
      <ChevronRight :size="13" class="shrink-0 text-faint-foreground transition-transform" :class="!folded && 'rotate-90'" />
      <span class="selectable min-w-0 truncate font-mono text-xs"><template v-if="file.old_path">{{ file.old_path }} → </template>{{ file.path }}</span>
      <span v-if="STATUS[file.status]" class="shrink-0 text-xs text-muted-foreground">{{ STATUS[file.status] }}</span>
      <span class="ml-auto shrink-0 text-xs tabular-nums"><span class="text-success">+{{ file.insertions }}</span> <span class="text-destructive">−{{ file.deletions }}</span></span>
    </button>
    <div v-if="!folded" class="pb-2 font-mono text-xs leading-5">
      <p v-if="file.binary" class="px-4 py-2 font-sans text-[13px] text-muted-foreground" data-testid="diff-binary">A binary file. Its contents are not shown.</p>
      <p v-else-if="!file.hunks.length" class="px-4 py-2 font-sans text-[13px] text-muted-foreground">{{ file.status === 'R' ? 'Renamed without changes.' : 'No lines changed.' }}</p>
      <template v-for="(h, hi) in hunks" :key="hi">
        <div v-if="h.hidden || h.hunk.header" class="flex h-6 items-center gap-3 bg-secondary px-4 font-sans text-xs text-faint-foreground select-none" data-testid="diff-gap" :data-hidden="h.hidden">
          <span v-if="h.hidden">{{ h.hidden.toLocaleString() }} unchanged {{ h.hidden === 1 ? 'line' : 'lines' }}</span>
          <span v-if="h.hunk.header" class="truncate font-mono">{{ h.hunk.header }}</span>
        </div>
        <template v-if="!split">
          <div v-for="(l, li) in h.hunk.lines" :key="li" class="flex" :class="BG[l.kind]" data-testid="diff-line" :data-kind="l.kind">
            <span :class="NO">{{ l.old ?? '' }}</span>
            <span :class="NO">{{ l.new ?? '' }}</span>
            <span :class="SIGN">{{ l.kind === ' ' ? '' : l.kind === '-' ? '−' : '+' }}</span>
            <span :class="CODE"><span v-for="(p, pi) in pieces(l.text, tokens[hi]?.[li], h.marks[li] ?? null)" :key="pi" :style="p.color ? { color: p.color } : undefined" :class="p.changed && MARK[l.kind]" :data-changed="p.changed ? '1' : undefined">{{ p.text }}</span></span>
          </div>
        </template>
        <template v-else>
          <div v-for="(r, ri) in h.rows" :key="ri" class="grid grid-cols-2" data-testid="diff-row">
            <div v-for="(c, side) in [r.left, r.right]" :key="side" class="flex min-w-0" :class="[c.line < 0 ? 'bg-secondary' : BG[c.kind], side === 1 && 'border-l border-border']" :data-side="side ? 'new' : 'old'" :data-kind="c.kind">
              <span :class="NO">{{ c.no ?? '' }}</span>
              <span :class="SIGN">{{ c.kind === '-' ? '−' : c.kind === '+' ? '+' : '' }}</span>
              <span v-if="c.line >= 0" :class="CODE"><span v-for="(p, pi) in pieces(h.hunk.lines[c.line]!.text, tokens[hi]?.[c.line], h.marks[c.line] ?? null)" :key="pi" :style="p.color ? { color: p.color } : undefined" :class="p.changed && MARK[c.kind]" :data-changed="p.changed ? '1' : undefined">{{ p.text }}</span></span>
            </div>
          </div>
        </template>
      </template>
    </div>
  </section>
</template>
