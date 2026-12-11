<script setup lang="ts">
// A small line or bar chart drawn in SVG. The first series takes the bot's colour; others are ink.
import type { ChartSeries } from '@bosun/client'
import { computed } from 'vue'

const props = defineProps<{ title: string | null; kind: string; labels: string[]; series: ChartSeries[]; accent?: string }>()
const W = 520
const H = 180
const PAD = { l: 36, r: 8, t: 8, b: 22 }

const view = computed(() => {
  const all = props.series.flatMap((s) => s.values)
  const max = Math.max(1, ...all)
  const min = Math.min(0, ...all)
  const n = Math.max(1, ...props.series.map((s) => s.values.length))
  const iw = W - PAD.l - PAD.r
  const ih = H - PAD.t - PAD.b
  const x = (i: number) => PAD.l + (n === 1 ? iw / 2 : (i / (n - 1)) * iw)
  const y = (v: number) => PAD.t + ih - ((v - min) / (max - min || 1)) * ih
  const ticks = [0, 0.5, 1].map((t) => {
    const v = min + (max - min) * t
    return { y: y(v), label: Math.abs(v) >= 100 ? Math.round(v).toString() : (Math.round(v * 10) / 10).toString() }
  })
  const band = iw / n
  const bar = (band * 0.7) / Math.max(1, props.series.length)
  return { n, x, y, ticks, band, bar, zero: y(Math.max(0, min)) }
})
const colour = (i: number) => (i === 0 ? (props.accent ?? 'var(--ring)') : 'var(--muted-foreground)')
</script>

<template>
  <figure data-block="chart" class="max-w-[min(36rem,100%)] rounded-xl border border-border bg-card px-4 py-3">
    <figcaption v-if="title" class="mb-2 font-medium">{{ title }}</figcaption>
    <svg :viewBox="`0 0 ${W} ${H}`" class="block w-full" role="img" :aria-label="title ?? 'Chart'">
      <g v-for="t in view.ticks" :key="t.y">
        <line :x1="PAD.l" :x2="W - PAD.r" :y1="t.y" :y2="t.y" stroke="var(--border)" />
        <text :x="PAD.l - 8" :y="t.y + 4" text-anchor="end" font-size="11" fill="var(--faint-foreground)">{{ t.label }}</text>
      </g>
      <template v-if="kind === 'bar'">
        <g v-for="(s, si) in series" :key="s.name">
          <rect
            v-for="(v, i) in s.values" :key="i" :x="PAD.l + i * view.band + view.band * 0.15 + si * view.bar" :y="Math.min(view.y(v), view.zero)"
            :width="Math.max(1, view.bar - 2)" :height="Math.abs(view.zero - view.y(v))" rx="2" :fill="colour(si)" />
        </g>
      </template>
      <template v-else>
        <g v-for="(s, si) in series" :key="s.name">
          <polyline :points="s.values.map((v, i) => `${view.x(i)},${view.y(v)}`).join(' ')" fill="none" :stroke="colour(si)" stroke-width="2" stroke-linejoin="round" stroke-linecap="round" />
          <circle v-for="(v, i) in s.values" :key="i" :cx="view.x(i)" :cy="view.y(v)" r="2.5" :fill="colour(si)" />
        </g>
      </template>
      <text
        v-for="(l, i) in labels" :key="i" :x="kind === 'bar' ? PAD.l + i * view.band + view.band / 2 : view.x(i)" :y="H - 6"
        text-anchor="middle" font-size="11" fill="var(--faint-foreground)">{{ l }}</text>
    </svg>
    <div v-if="series.length > 1" class="mt-1 flex gap-4 text-[13px] text-muted-foreground">
      <span v-for="(s, si) in series" :key="s.name" class="inline-flex items-center gap-1.5"><i class="size-2 rounded-full" :style="{ background: colour(si) }" />{{ s.name }}</span>
    </div>
  </figure>
</template>
