<script setup lang="ts">
// A question with option buttons. It never blocks the chat: the owner can answer later.
import { Check } from 'lucide-vue-next'
import { useCardSend } from '../lib/cardSend'
import UiButton from '../UiButton.vue'

const props = defineProps<{ cardId: string; question: string; options: string[]; answer: string | null }>()
const emit = defineEmits<{ answer: [cardId: string, answer: string] }>()
const { sent, error, send } = useCardSend(() => props.cardId, () => props.answer !== null, (a) => emit('answer', props.cardId, a))
// Closed without an answer here: it ran out of time, whoever asked no longer waits, or the owner
// wrote a reply instead.
const closed: Record<string, string> = { expired: 'Expired', gone: 'No longer waiting', skipped: 'You replied instead' }
</script>

<template>
  <div data-block="decision" :data-card="cardId" tabindex="-1" :data-answered="answer !== null" :data-sent="sent ?? undefined" class="max-w-[min(36rem,100%)] rounded-xl border border-border bg-card px-4 py-3 outline-none">
    <div class="font-medium">{{ question.split('\n')[0] }}</div>
    <!-- A worker's question says what each option means on lines of its own. -->
    <div v-if="question.includes('\n')" class="mt-1 text-[13px] leading-[18px] whitespace-pre-line text-muted-foreground">{{ question.split('\n').slice(1).join('\n') }}</div>
    <div v-if="answer === null" class="mt-2.5 flex flex-wrap gap-2">
      <!-- A long option wraps inside the card instead of pushing out of it. -->
      <UiButton v-for="o in options" :key="o" variant="outline" class="h-auto! min-h-8 max-w-full shrink! py-1.5 text-left whitespace-normal!" :class="sent === o && 'bg-accent'" :disabled="sent !== null" @click="send(o)">{{ o }}</UiButton>
      <p v-if="sent !== null" class="w-full text-[13px] leading-[18px] text-muted-foreground">Sending…</p>
      <p v-if="error" class="w-full text-[13px] leading-[18px] text-destructive" role="alert" data-testid="card-error">{{ error }}</p>
    </div>
    <div v-else class="mt-1 inline-flex items-center gap-1.5 text-[13px] text-muted-foreground">
      <Check v-if="!Object.hasOwn(closed, answer)" :size="14" :stroke-width="1.75" />{{ Object.hasOwn(closed, answer) ? closed[answer] : answer }}
    </div>
  </div>
</template>
