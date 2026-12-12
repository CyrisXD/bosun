<script setup lang="ts">
// An approval request: one line of intent, a preview of exactly what will run, and the options.
// "Always" and "Never" grow the bot's allow and block lists.
import { useCardSend } from '../lib/cardSend'
import UiButton from '../UiButton.vue'

const props = defineProps<{ cardId: string; intent: string; preview: string; decision: string | null; always?: boolean }>()
const emit = defineEmits<{ answer: [cardId: string, answer: string] }>()
const { sent, error, send } = useCardSend(() => props.cardId, () => props.decision !== null, (a) => emit('answer', props.cardId, a))
const said: Record<string, string> = { allow: 'Allowed once', always: 'Always allowed', deny: 'Denied', never: 'Never allowed', expired: 'Expired, not done', gone: 'No longer waiting' }
</script>

<template>
  <div data-block="approval" :data-card="cardId" tabindex="-1" :data-decided="decision !== null" :data-sent="sent ?? undefined" class="max-w-[min(28rem,100%)] rounded-xl border border-border bg-card px-4 py-3 outline-none">
    <div class="font-medium">{{ intent }}</div>
    <pre v-if="preview" class="mt-2 max-h-40 overflow-auto rounded-md bg-background px-3 py-2 font-mono text-xs leading-5 whitespace-pre-wrap text-muted-foreground">{{ preview }}</pre>
    <div v-if="decision === null" class="mt-3 space-y-1.5">
      <UiButton variant="primary" block :disabled="sent !== null" @click="send('allow')">{{ sent === 'allow' ? 'Allowing…' : always ? 'Allow once' : 'Allow' }}</UiButton>
      <UiButton v-if="always" block :disabled="sent !== null" @click="send('always')">{{ sent === 'always' ? 'Allowing…' : 'Always allow' }}</UiButton>
      <div class="flex gap-1.5">
        <UiButton class="flex-1" :disabled="sent !== null" @click="send('deny')">{{ sent === 'deny' ? 'Denying…' : 'Deny' }}</UiButton>
        <UiButton v-if="always" class="flex-1" :disabled="sent !== null" @click="send('never')">{{ sent === 'never' ? 'Denying…' : 'Never allow' }}</UiButton>
      </div>
      <p v-if="error" class="pt-0.5 text-[13px] leading-[18px] text-destructive" role="alert" data-testid="card-error">{{ error }}</p>
    </div>
    <div v-else class="mt-1.5 text-[13px] text-muted-foreground">{{ decision === 'allow' && !always ? 'Allowed' : (said[decision] ?? decision) }}</div>
  </div>
</template>
