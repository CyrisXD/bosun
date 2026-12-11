<script setup lang="ts">
// A question with option buttons. It never blocks the chat: the owner can answer later.
import { Check } from 'lucide-vue-next'
import UiButton from '../UiButton.vue'

defineProps<{ cardId: string; question: string; options: string[]; answer: string | null }>()
defineEmits<{ answer: [cardId: string, answer: string] }>()
</script>

<template>
  <div data-block="decision" :data-answered="answer !== null" class="max-w-xl rounded-xl border border-border bg-card px-4 py-3">
    <div class="font-medium">{{ question }}</div>
    <div v-if="answer === null" class="mt-2.5 flex flex-wrap gap-2">
      <UiButton v-for="o in options" :key="o" variant="outline" @click="$emit('answer', cardId, o)">{{ o }}</UiButton>
    </div>
    <div v-else class="mt-1 inline-flex items-center gap-1.5 text-[13px] text-muted-foreground">
      <Check v-if="answer !== 'expired'" :size="14" :stroke-width="1.75" />{{ answer === 'expired' ? 'Expired' : answer }}
    </div>
  </div>
</template>
