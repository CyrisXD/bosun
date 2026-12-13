<script setup lang="ts">
// The sign-in a turn runs on is signed out or expired. "Sign in again" runs the agent's own login
// in the browser; the turn carries on once it worked.
import { computed } from 'vue'
import { useCardSend } from '../lib/cardSend'
import UiButton from '../UiButton.vue'

const props = defineProps<{ cardId: string; agent: string; name: string; answer: string | null }>()
const emit = defineEmits<{ answer: [cardId: string, answer: string] }>()
const { sent, error, send } = useCardSend(() => props.cardId, () => props.answer !== null, (a) => emit('answer', props.cardId, a))
const said = computed(
  () =>
    ({ signin: 'Finish signing in in your browser…', signed_in: 'Signed in again; carried on', failed: 'Signing in did not work', stop: 'Stopped', expired: 'Expired, did not run', gone: 'Closed' })[
      props.answer ?? ''
    ] ?? props.answer,
)
</script>

<template>
  <div data-block="sign_in" :data-card="cardId" tabindex="-1" :data-decided="answer !== null" :data-answer="answer ?? undefined" :data-sent="sent ?? undefined" class="max-w-[min(28rem,100%)] rounded-xl border border-border bg-card px-4 py-3 outline-none">
    <div class="font-medium">Signed out</div>
    <p class="mt-1 text-[13px] leading-[18px] text-muted-foreground" data-testid="signin-card-text">
      {{ name || agent }} is signed out or its sign-in expired.
      <template v-if="answer === null">This is waiting for you.</template>
    </p>
    <div v-if="answer === null" class="mt-3 flex gap-1.5">
      <UiButton size="sm" variant="primary" data-testid="signin-again" :disabled="sent !== null" @click="send('signin')">{{ sent === 'signin' ? 'Opening…' : 'Sign in again' }}</UiButton>
      <UiButton size="sm" variant="ghost" data-testid="signin-stop" :disabled="sent !== null" @click="send('stop')">{{ sent === 'stop' ? 'Stopping…' : 'Stop' }}</UiButton>
    </div>
    <p v-if="answer === null && error" class="pt-1.5 text-[13px] leading-[18px] text-destructive" role="alert" data-testid="card-error">{{ error }}</p>
    <div v-else-if="answer !== null" class="mt-1.5 text-[13px] text-muted-foreground" data-testid="signin-answer">{{ said }}</div>
  </div>
</template>
