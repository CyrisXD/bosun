<script setup lang="ts">
// Tool steps of a turn. Hidden unless the owner opted in; folds to "N tools · 12s".
import type { ToolStep } from '@bosun/client'
import { ChevronRight } from 'lucide-vue-next'
import { computed, ref } from 'vue'

const props = defineProps<{ steps: ToolStep[]; durationMs: number; live?: boolean }>()
const open = ref(false)
const label = computed(() => {
  const n = props.steps.length
  const secs = Math.max(1, Math.round(props.durationMs / 1000))
  return `${n} ${n === 1 ? 'tool' : 'tools'}${props.durationMs ? ` · ${secs}s` : ''}`
})
const shown = computed(() => (props.live && !open.value ? props.steps.slice(-6) : props.steps))
</script>

<template>
  <div data-block="tools" class="max-w-full min-w-0 text-[13px] leading-[18px] text-muted-foreground">
    <button type="button" class="inline-flex items-center gap-1 rounded-md hover:text-foreground" :aria-expanded="open" @click="open = !open">
      <ChevronRight :size="14" :stroke-width="1.75" class="transition-transform duration-150" :class="open && 'rotate-90'" />
      {{ label }}
    </button>
    <ol v-if="open || live" class="mt-1 ml-[7px] space-y-0.5 border-l border-border pl-3">
      <li v-for="(s, i) in shown" :key="i" class="truncate">
        <span class="text-foreground/80">{{ s.name.replace(/^mcp__bosun__/, '') }}</span>
        <span v-if="s.summary" class="ml-1.5 font-mono text-xs">{{ s.summary }}</span>
      </li>
    </ol>
  </div>
</template>
