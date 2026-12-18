<script setup lang="ts">
// The sign-in a turn runs on hit its usage limit. The turn waits and goes on by itself once the
// limit resets; the owner can try now or stop. Switching sign-ins is on the Agents page.
import { computed } from 'vue'
import { useCardSend } from '../lib/cardSend'
import { resetsAt } from '../lib/time'
import UiButton from '../UiButton.vue'

const props = defineProps<{ cardId: string; agent: string; signin: string; resetsAt: number | null; answer: string | null }>()
const emit = defineEmits<{ answer: [cardId: string, answer: string] }>()
const { sent, error, send } = useCardSend(() => props.cardId, () => props.answer !== null, (a) => emit('answer', props.cardId, a))
const when = computed(() => (props.resetsAt ? resetsAt(props.resetsAt) : ''))
const said = computed(
  () =>
    ({ now: 'Tried again', switched: 'Went on with another sign-in', resumed: 'The limit reset; carried on', stop: 'Stopped', gone: 'Closed' })[props.answer ?? ''] ??
    props.answer,
)
</script>

<template>
  <div data-block="limit" :data-card="cardId" tabindex="-1" :data-decided="answer !== null" :data-sent="sent ?? undefined" class="max-w-[min(28rem,100%)] rounded-xl border border-border bg-card px-4 py-3 outline-none">
    <div class="font-medium" data-testid="limit-card-title">{{ answer === null ? `Waiting for the limit${when ? ` · resets ${when}` : ''}` : 'Usage limit' }}</div>
    <p class="mt-1 text-[13px] leading-[18px] text-muted-foreground" data-testid="limit-card-text">
      {{ signin || agent }} hit its usage limit.
      <template v-if="answer === null">The turn goes on by itself {{ when ? 'when it resets' : 'once it can' }}. To use another sign-in now, switch it in Settings → Harnesses.</template>
    </p>
    <div v-if="answer === null" class="mt-3 flex gap-1.5">
      <UiButton size="sm" data-testid="limit-now" :disabled="sent !== null" @click="send('now')">{{ sent === 'now' ? 'Trying…' : 'Try now' }}</UiButton>
      <UiButton size="sm" variant="ghost" data-testid="limit-stop" :disabled="sent !== null" @click="send('stop')">{{ sent === 'stop' ? 'Stopping…' : 'Stop' }}</UiButton>
    </div>
    <p v-if="answer === null && error" class="pt-1.5 text-[13px] leading-[18px] text-destructive" role="alert" data-testid="card-error">{{ error }}</p>
    <div v-else-if="answer !== null" class="mt-1.5 text-[13px] text-muted-foreground" data-testid="limit-answer">{{ said }}</div>
  </div>
</template>
