<script setup lang="ts">
import { SquareTerminal } from 'lucide-vue-next'
import UiButton from '../UiButton.vue'

defineProps<{ workerId: string; name: string; harness: string; branch: string; status: string; statusLine: string }>()
defineEmits<{ open: [workerId: string]; review: [workerId: string] }>()
const dot: Record<string, string> = { working: 'bg-success', waiting: 'bg-warning', failed: 'bg-destructive' }
</script>

<template>
  <div data-block="worker" :data-status="status" class="flex max-w-[min(36rem,100%)] flex-wrap items-center gap-x-3 gap-y-1.5 rounded-xl border border-border bg-card px-4 py-3">
    <SquareTerminal :size="16" :stroke-width="1.75" class="shrink-0 text-muted-foreground" />
    <!-- Wide enough for a name: when the column is narrower than that plus the buttons, the buttons go under it. -->
    <div class="min-w-0 flex-[1_1_9rem]">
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
    <div class="-mx-1.5 flex shrink-0 gap-1">
      <UiButton size="sm" variant="ghost" data-action="review" @click="$emit('review', workerId)">Review changes</UiButton>
      <UiButton size="sm" variant="ghost" @click="$emit('open', workerId)">Terminal</UiButton>
    </div>
  </div>
</template>
