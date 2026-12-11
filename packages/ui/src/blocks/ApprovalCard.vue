<script setup lang="ts">
// An approval request: one line of intent, a preview of exactly what will run, and the options.
// "Always" and "Never" grow the bot's allow and block lists.
import UiButton from '../UiButton.vue'

defineProps<{ cardId: string; intent: string; preview: string; decision: string | null; always?: boolean }>()
defineEmits<{ answer: [cardId: string, answer: string] }>()
const said: Record<string, string> = { allow: 'Allowed once', always: 'Always allowed', deny: 'Denied', never: 'Never allowed', expired: 'Expired, not done', gone: 'No longer waiting' }
</script>

<template>
  <div data-block="approval" :data-decided="decision !== null" class="max-w-[min(28rem,100%)] rounded-xl border border-border bg-card px-4 py-3">
    <div class="font-medium">{{ intent }}</div>
    <pre v-if="preview" class="mt-2 max-h-40 overflow-auto rounded-md bg-background px-3 py-2 font-mono text-xs leading-5 whitespace-pre-wrap text-muted-foreground">{{ preview }}</pre>
    <div v-if="decision === null" class="mt-3 space-y-1.5">
      <UiButton variant="primary" block @click="$emit('answer', cardId, 'allow')">{{ always ? 'Allow once' : 'Allow' }}</UiButton>
      <UiButton v-if="always" block @click="$emit('answer', cardId, 'always')">Always allow</UiButton>
      <div class="flex gap-1.5">
        <UiButton class="flex-1" @click="$emit('answer', cardId, 'deny')">Deny</UiButton>
        <UiButton v-if="always" class="flex-1" @click="$emit('answer', cardId, 'never')">Never allow</UiButton>
      </div>
    </div>
    <div v-else class="mt-1.5 text-[13px] text-muted-foreground">{{ decision === 'allow' && !always ? 'Allowed' : (said[decision] ?? decision) }}</div>
  </div>
</template>
