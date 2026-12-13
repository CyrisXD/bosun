<script setup lang="ts">
// Where a chat was cleared: a quiet rule with what the bot saved (opens the summary) and a way
// to the messages before it. Shared by the desktop and the phone.
import { ChevronRight } from 'lucide-vue-next'
import { ref } from 'vue'

defineProps<{ title: string; summary: string; count: number; path?: string }>()
defineEmits<{ 'show-earlier': [] }>()
const open = ref(false)
</script>

<template>
  <div data-block="cleared" class="w-full text-[13px] leading-[18px] text-muted-foreground">
    <div class="flex items-center gap-3">
      <i class="h-px flex-1 bg-border" />
      <button type="button" class="flex min-w-0 items-center gap-1 rounded-md hover:text-foreground" :aria-expanded="open" data-testid="cleared-toggle" @click="open = !open">
        <ChevronRight :size="14" :stroke-width="1.75" class="shrink-0 transition-transform duration-150" :class="open && 'rotate-90'" />
        <span class="shrink-0">{{ path ? "Chat cleared · saved to memory" : "Chat cleared" }}</span>
      </button>
      <i class="h-px flex-1 bg-border" />
    </div>
    <div class="mt-1 flex items-center justify-center gap-2">
      <span class="min-w-0 truncate text-foreground/80" data-testid="cleared-title">{{ title }}</span>
      <template v-if="count">
        <span class="text-faint-foreground" aria-hidden="true">·</span>
        <button type="button" class="shrink-0 rounded-md hover:text-foreground hover:underline" data-testid="show-earlier" @click="$emit('show-earlier')">Show earlier messages</button>
      </template>
    </div>
    <div v-if="open" class="selectable mx-auto mt-2 max-w-[72ch] rounded-xl border border-border px-4 py-3 text-left text-foreground" data-testid="cleared-summary">
      <p class="whitespace-pre-wrap [overflow-wrap:anywhere]">{{ summary }}</p>
      <p v-if="path" class="mt-2 truncate font-mono text-xs text-faint-foreground" :title="path">{{ path.split("/").slice(-2).join("/") }}</p>
    </div>
  </div>
</template>
