<script setup lang="ts">
// The history: one row per commit with its place in the graph, its labels, author and date.
// Only the rows on screen are in the page; older commits load as you scroll.
import type { GitCommit } from '@bosun/client'
import { useVirtualizer } from '@tanstack/vue-virtual'
import { Search } from 'lucide-vue-next'
import { computed, ref, watch } from 'vue'
import { laneColour, loadLog, mergeBranch, pick, rebaseOnto, resetLog, src } from '../../lib/source'
import { fullTime, shortTime } from '@bosun/ui/lib/time'
import { type MenuEntry, SEP, copyText } from '../../lib/menu'
import RowMenu from '../RowMenu.vue'
import RefPill from './RefPill.vue'

function commitMenu(c: GitCommit): MenuEntry[] {
  // Other branches that end here can be merged in or rebased onto (the project folder only).
  const here = src.status?.branch
  const joins = !src.worker && here && !src.status?.op && !c.refs.some((r) => r.kind === 'head') ? c.refs.filter((r) => r.kind === 'branch' || r.kind === 'remote') : []
  return [
    { label: 'Show what it changed', id: 'commit-open', run: () => pick(c.id, false) },
    { label: 'Compare with the selected commit', id: 'commit-compare', disabled: src.picked.length !== 1 || src.picked[0] === c.id, run: () => pick(c.id, true) },
    SEP,
    ...joins.flatMap((r) => [
      { label: `Merge ${r.name} into ${here}`, id: 'commit-merge', run: () => void mergeBranch(r.name) },
      { label: `Rebase ${here} onto ${r.name}`, id: 'commit-rebase', run: () => void rebaseOnto(r.name) },
    ]),
    ...(joins.length ? [SEP] : []),
    { label: 'Copy commit hash', id: 'commit-copy-hash', run: () => copyText(c.id) },
    { label: 'Copy message', id: 'commit-copy-subject', run: () => copyText(c.subject) },
  ]
}

const ROW = 28
const COL = 14
/** The first lane's dot sits PAD into the row; rows start 12 px in, so it lands on the panel's 20 px edge. */
const PAD = 8
const MAX_LANES = 14
const x = (lane: number): number => PAD + lane * COL
const mid = ROW / 2

const scroller = ref<HTMLElement | null>(null)
const virt = useVirtualizer(computed(() => ({ count: src.commits.length, getScrollElement: () => scroller.value, estimateSize: () => ROW, overscan: 12 })))
const rows = computed(() => virt.value.getVirtualItems())
// Near the end of what is loaded: fetch the next page. Checked again when a load ends, since a
// reload from the top can have thrown a page away while the list stood still at its end.
watch([rows, () => src.loading], ([now]) => {
  const last = now[now.length - 1]
  if (last && last.index >= src.commits.length - 40) void loadLog(true)
})

/** How wide the graph column is: as many lanes as the loaded history uses, up to a limit. */
const graphWidth = computed(() => {
  let top = 0
  for (const c of src.commits) {
    top = Math.max(top, c.lane)
    for (const l of c.pass) top = Math.max(top, l.lane)
    for (const l of c.outs) top = Math.max(top, l.lane)
  }
  return PAD * 2 + Math.min(top, MAX_LANES) * COL
})

interface Line {
  d: string
  colour: string
  kind: string
}
/** The lines of one row: from the top edge into the dot, straight through, and from the dot down. */
function lines(c: GitCommit): Line[] {
  const at = x(c.lane)
  const out: Line[] = []
  for (const l of c.pass) out.push({ kind: 'pass', colour: laneColour(l.colour), d: `M${x(l.lane)} 0V${ROW}` })
  for (const l of c.ins) {
    const from = x(l.lane)
    out.push({ kind: 'in', colour: laneColour(l.colour), d: from === at ? `M${at} 0V${mid}` : `M${from} 0Q${from} ${mid} ${at} ${mid}` })
  }
  for (const l of c.outs) {
    const to = x(l.lane)
    out.push({ kind: 'out', colour: laneColour(l.colour), d: to === at ? `M${at} ${mid}V${ROW}` : `M${at} ${mid}Q${to} ${mid} ${to} ${ROW}` })
  }
  return out
}

let typing = 0
function onSearch(e: Event): void {
  src.search = (e.target as HTMLInputElement).value
  window.clearTimeout(typing)
  typing = window.setTimeout(resetLog, 200)
}
function setAll(all: boolean): void {
  if (src.all === all) return
  src.all = all
  resetLog()
}
const count = computed(() => {
  const n = src.total ?? src.commits.length
  const words = src.search.trim() ? (n === 1 ? 'match' : 'matches') : n === 1 ? 'commit' : 'commits'
  return `${n.toLocaleString()} ${words}`
})
const SEG = 'h-7 rounded-lg px-2.5 text-[13px]'
</script>

<template>
  <div class="flex min-h-0 min-w-0 flex-1 flex-col" data-testid="history" :data-count="src.commits.length">
    <!-- In a narrow panel the search drops under the two buttons. -->
    <div class="flex min-h-10 shrink-0 flex-wrap items-center gap-x-2 gap-y-1.5 pr-3 pl-5 py-1.5">
      <div class="flex shrink-0 items-center gap-0.5" role="group" aria-label="Which commits">
        <button type="button" :class="[SEG, src.all ? 'bg-secondary text-foreground' : 'text-muted-foreground hover:text-foreground']" :aria-pressed="src.all" data-testid="history-all" @click="setAll(true)">All branches</button>
        <button type="button" :class="[SEG, !src.all ? 'bg-secondary text-foreground' : 'text-muted-foreground hover:text-foreground']" :aria-pressed="!src.all" data-testid="history-current" @click="setAll(false)">Current branch</button>
      </div>
      <label class="flex h-7 max-w-64 min-w-0 flex-1 basis-32 items-center gap-1.5 rounded-lg border border-border px-2 focus-within:border-ring">
        <Search :size="13" class="shrink-0 text-faint-foreground" />
        <input :value="src.search" class="selectable min-w-0 flex-1 bg-transparent text-[13px] outline-none placeholder:text-faint-foreground" placeholder="Search message or hash" aria-label="Search commits" data-testid="history-search" @input="onSearch" />
      </label>
      <span class="ml-auto shrink-0 text-xs text-faint-foreground tabular-nums" data-testid="history-count">{{ count }}</span>
    </div>
    <div ref="scroller" class="scroll min-h-0 flex-1" data-testid="history-rows">
      <p v-if="!src.commits.length && !src.loading" class="px-4 pt-6 text-center text-muted-foreground" data-testid="history-empty">{{ src.search.trim() ? 'No commit matches.' : 'No commits yet.' }}</p>
      <div class="relative w-full" :style="{ height: `${virt.getTotalSize()}px` }">
        <RowMenu v-for="v in rows" :key="src.commits[v.index]!.id" :items="commitMenu(src.commits[v.index]!)">
        <div
          role="button" tabindex="0"
          class="absolute inset-x-3 top-0 flex items-center gap-2 rounded-lg pr-2 hover:bg-secondary focus-visible:bg-secondary focus-visible:outline-none" :class="src.picked.includes(src.commits[v.index]!.id) && 'bg-accent'"
          :style="{ height: `${ROW}px`, transform: `translateY(${v.start}px)` }" data-testid="commit-row" :data-id="src.commits[v.index]!.id" :data-lane="src.commits[v.index]!.lane"
          :aria-selected="src.picked.includes(src.commits[v.index]!.id)"
          @click="pick(src.commits[v.index]!.id, $event.metaKey || $event.ctrlKey)" @keydown.enter="pick(src.commits[v.index]!.id, $event.metaKey || $event.ctrlKey)">
          <svg :width="graphWidth" :height="ROW" class="shrink-0 overflow-hidden" data-testid="graph" aria-hidden="true">
            <path v-for="(l, i) in lines(src.commits[v.index]!)" :key="i" :d="l.d" :stroke="l.colour" :data-line="l.kind" fill="none" stroke-width="1.5" stroke-linecap="round" />
            <circle
              :cx="x(src.commits[v.index]!.lane)" :cy="mid" r="3.5" stroke-width="1.5" :stroke="laneColour(src.commits[v.index]!.colour)"
              :fill="src.commits[v.index]!.parents.length > 1 ? 'var(--background)' : laneColour(src.commits[v.index]!.colour)" />
          </svg>
          <div class="flex min-w-0 flex-1 items-center gap-1.5">
            <RefPill v-for="r in src.commits[v.index]!.refs" :key="r.kind + r.name" :git-ref="r" />
            <span class="truncate" data-testid="commit-subject">{{ src.commits[v.index]!.subject }}</span>
          </div>
          <span class="hidden w-32 shrink-0 truncate text-[13px] text-muted-foreground @[520px]:block">{{ src.commits[v.index]!.author }}</span>
          <span class="w-12 shrink-0 text-right text-xs text-faint-foreground" :title="fullTime(src.commits[v.index]!.time)">{{ shortTime(src.commits[v.index]!.time) }}</span>
        </div>
        </RowMenu>
      </div>
    </div>
  </div>
</template>
