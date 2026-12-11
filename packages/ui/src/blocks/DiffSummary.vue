<script setup lang="ts">
import type { DiffFile } from '@bosun/client'
import { computed } from 'vue'

const props = defineProps<{ files: DiffFile[] }>()
const added = computed(() => props.files.reduce((n, f) => n + f.added, 0))
const removed = computed(() => props.files.reduce((n, f) => n + f.removed, 0))
</script>

<template>
  <div data-block="diff" class="max-w-[min(36rem,100%)] rounded-xl border border-border bg-card px-4 py-3 text-[13px] leading-[18px]">
    <div class="mb-1.5 text-muted-foreground">
      {{ files.length }} {{ files.length === 1 ? 'file' : 'files' }} · <span class="text-success">+{{ added }}</span> <span class="text-destructive">−{{ removed }}</span>
    </div>
    <ul class="space-y-0.5">
      <li v-for="f in files" :key="f.path" class="flex items-center gap-3">
        <span class="min-w-0 flex-1 truncate font-mono text-xs">{{ f.path }}</span>
        <span class="tabular-nums text-success">+{{ f.added }}</span>
        <span class="w-8 text-right tabular-nums text-destructive">−{{ f.removed }}</span>
      </li>
    </ul>
  </div>
</template>
