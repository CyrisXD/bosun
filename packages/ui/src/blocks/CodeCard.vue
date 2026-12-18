<script setup lang="ts">
// A site sent the owner a sign-in code by text or email. The owner types it here and Bosun fills
// it into the bot's browser. The code goes to the daemon only: the card never keeps or shows it.
import { ref } from 'vue'
import { useCardSend } from '../lib/cardSend'
import UiButton from '../UiButton.vue'

const props = defineProps<{ cardId: string; entry: string; origin: string; page?: string; answer: string | null }>()
const emit = defineEmits<{ answer: [cardId: string, answer: string] }>()
const code = ref('')
// What is pressed is "fill" or "decline"; only the emitted answer carries the code.
const { sent, error, send } = useCardSend(
  () => props.cardId,
  () => props.answer !== null,
  (a) => {
    emit('answer', props.cardId, a === 'fill' ? code.value.trim() : '')
    code.value = ''
  },
)
const said: Record<string, string> = { given: 'Code filled in', declined: 'Declined', expired: 'Expired, nothing filled in', gone: 'No longer waiting' }
const site = props.origin.replace(/^https:\/\//, '')
</script>

<template>
  <div data-block="code" :data-card="cardId" tabindex="-1" :data-answered="answer !== null" :data-sent="sent ?? undefined" class="max-w-[min(28rem,100%)] rounded-xl border border-border bg-card px-4 py-3 outline-none">
    <div class="font-medium">Sign-in code for {{ site }}</div>
    <div class="mt-0.5 text-[13px] leading-[18px] text-muted-foreground">For {{ entry }}. Bosun types it in; the agent never sees it.</div>
    <div v-if="page" class="mt-1 truncate font-mono text-xs text-muted-foreground" :title="page" data-testid="code-page">{{ page }}</div>
    <p v-if="answer === null" class="mt-2 text-[13px] leading-[18px] text-muted-foreground">Only give a code from a message about signing in. A code for a payment or a change to the account would approve that instead.</p>
    <form v-if="answer === null" class="mt-3 space-y-1.5" @submit.prevent="code.trim() && send('fill')">
      <input
        v-model="code" class="selectable h-8 w-full rounded-lg border border-input bg-transparent px-2.5 font-mono tracking-widest outline-none placeholder:font-sans placeholder:tracking-normal placeholder:text-faint-foreground focus:border-ring"
        placeholder="Code from the text or email" aria-label="Sign-in code" autocomplete="one-time-code" spellcheck="false" maxlength="20" :disabled="sent !== null" data-testid="code-input" />
      <div class="flex gap-1.5">
        <UiButton variant="primary" type="submit" class="flex-1" :disabled="sent !== null || !code.trim()">{{ sent === 'fill' ? 'Filling in…' : 'Fill in' }}</UiButton>
        <UiButton class="flex-1" :disabled="sent !== null" @click="send('decline')">{{ sent === 'decline' ? 'Declining…' : 'Decline' }}</UiButton>
      </div>
      <p v-if="error" class="pt-0.5 text-[13px] leading-[18px] text-destructive" role="alert" data-testid="card-error">{{ error }}</p>
    </form>
    <div v-else class="mt-1.5 text-[13px] text-muted-foreground">{{ said[answer] ?? answer }}</div>
  </div>
</template>
