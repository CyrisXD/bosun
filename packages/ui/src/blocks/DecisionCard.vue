<script setup lang="ts">
// A question with option buttons. It never blocks the chat: the owner can answer later.
import { Check } from 'lucide-vue-next'
import UiButton from '../UiButton.vue'

defineProps<{ cardId: string; question: string; options: string[]; answer: string | null }>()
defineEmits<{ answer: [cardId: string, answer: string] }>()
// Closed without an answer here: it ran out of time, or whoever asked no longer waits.
const closed: Record<string, string> = { expired: 'Expired', gone: 'No longer waiting' }
</script>

<template>
  <div data-block="decision" :data-answered="answer !== null" class="max-w-[min(36rem,100%)] rounded-xl border border-border bg-card px-4 py-3">
    <div class="font-medium">{{ question.split('\n')[0] }}</div>
    <!-- A worker's question says what each option means on lines of its own. -->
    <div v-if="question.includes('\n')" class="mt-1 text-[13px] leading-[18px] whitespace-pre-line text-muted-foreground">{{ question.split('\n').slice(1).join('\n') }}</div>
    <div v-if="answer === null" class="mt-2.5 flex flex-wrap gap-2">
      <!-- A long option wraps inside the card instead of pushing out of it. -->
      <UiButton v-for="o in options" :key="o" variant="outline" class="h-auto! min-h-8 max-w-full shrink! py-1.5 text-left whitespace-normal!" @click="$emit('answer', cardId, o)">{{ o }}</UiButton>
    </div>
    <div v-else class="mt-1 inline-flex items-center gap-1.5 text-[13px] text-muted-foreground">
      <Check v-if="!Object.hasOwn(closed, answer)" :size="14" :stroke-width="1.75" />{{ Object.hasOwn(closed, answer) ? closed[answer] : answer }}
    </div>
  </div>
</template>
