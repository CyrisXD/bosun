<script setup lang="ts">
import type { PrCheck } from '@bosun/client'
import { Check, CircleDashed, GitPullRequest, X } from 'lucide-vue-next'
import UiButton from '../UiButton.vue'

defineProps<{ title: string; url: string; branch: string; number: number; state: string; checks: PrCheck[] }>()
defineEmits<{ open: [url: string] }>()
</script>

<template>
  <div data-block="pr" class="max-w-[min(36rem,100%)] rounded-xl border border-border bg-card px-4 py-3">
    <div class="flex items-start gap-2.5">
      <GitPullRequest :size="16" :stroke-width="1.75" class="mt-0.5 shrink-0" :class="state === 'merged' ? 'text-muted-foreground' : state === 'closed' ? 'text-destructive' : 'text-success'" />
      <div class="min-w-0 flex-1">
        <div class="truncate font-medium">{{ title }}</div>
        <div class="mt-0.5 truncate text-[13px] leading-[18px] text-muted-foreground">
          #{{ number }} · <span class="font-mono text-xs">{{ branch }}</span> · {{ state }}
        </div>
      </div>
      <UiButton size="sm" :variant="state === 'open' ? 'primary' : 'secondary'" @click="$emit('open', url)">{{ state === 'open' ? 'Review' : 'Open' }}</UiButton>
    </div>
    <ul v-if="checks.length" class="mt-2.5 flex flex-wrap gap-x-4 gap-y-1 border-t border-border pt-2.5 text-[13px] leading-[18px] text-muted-foreground">
      <li v-for="c in checks" :key="c.name" class="inline-flex items-center gap-1">
        <Check v-if="c.status === 'pass'" :size="13" class="text-success" />
        <X v-else-if="c.status === 'fail'" :size="13" class="text-destructive" />
        <CircleDashed v-else :size="13" />
        {{ c.name }}
      </li>
    </ul>
  </div>
</template>
