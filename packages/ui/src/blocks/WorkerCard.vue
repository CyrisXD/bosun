<script setup lang="ts">
import { SquareTerminal } from 'lucide-vue-next'
import UiButton from '../UiButton.vue'

defineProps<{ workerId: string; name: string; harness: string; branch: string; status: string; statusLine: string }>()
defineEmits<{ open: [workerId: string]; review: [workerId: string] }>()
const dot: Record<string, string> = { working: 'bg-success', waiting: 'bg-warning', failed: 'bg-destructive' }
</script>

<template>
  <div data-block="worker" :data-status="status" class="flex max-w-xl items-center gap-3 rounded-xl border border-border bg-card px-4 py-3">
    <SquareTerminal :size="16" :stroke-width="1.75" class="shrink-0 text-muted-foreground" />
    <div class="min-w-0 flex-1">
      <div class="flex items-center gap-2">
        <span class="truncate font-medium">{{ name }}</span>
        <span class="inline-flex items-center gap-1.5 text-[13px] text-muted-foreground">
          <i class="size-1.5 rounded-full" :class="dot[status] ?? 'bg-faint-foreground'" />{{ status }}
        </span>
      </div>
      <div class="truncate text-[13px] leading-[18px] text-muted-foreground">
        {{ harness }} · <span class="font-mono text-xs">{{ branch }}</span><template v-if="statusLine"> · {{ statusLine }}</template>
      </div>
    </div>
    <UiButton size="sm" variant="ghost" data-action="review" @click="$emit('review', workerId)">Review changes</UiButton>
    <UiButton size="sm" variant="ghost" @click="$emit('open', workerId)">Terminal</UiButton>
  </div>
</template>
