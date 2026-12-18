<script setup lang="ts">
// The owner's messages that wait behind a running turn, just above the message field. Each can
// be sent now (the turn in its way stops, and a card it waits on closes) or taken back to edit or
// drop. The daemon owns the queue; this only shows it and asks.
import type { Message } from '@bosun/client'
import { Clock, Pencil, X } from 'lucide-vue-next'
import { UiButton } from '@bosun/ui'
import { ref } from 'vue'
import { steerQueued, unqueue } from '../store'

// `edit` is a function, not an event: taking the last message back empties the queue, and this
// tray is gone before the answer arrives.
const props = defineProps<{ messages: Message[]; edit: (text: string) => void }>()
const error = ref('')
const busy = ref('')

const textOf = (m: Message): string =>
  m.blocks.map((b) => (b.type === 'text' ? b.text : b.type === 'attachment' ? b.name : '')).filter(Boolean).join(' ') || 'Message'

async function act(m: Message, what: 'now' | 'edit' | 'remove'): Promise<void> {
  error.value = ''
  busy.value = m.id
  try {
    if (what === 'now') await steerQueued(m.id)
    else {
      const text = await unqueue(m.id)
      if (what === 'edit') props.edit(text)
    }
  } catch (e) {
    error.value = e instanceof Error ? e.message : String(e)
  } finally {
    busy.value = ''
  }
}
const ICON = 'flex size-7 shrink-0 items-center justify-center rounded-lg text-muted-foreground outline-none hover:bg-accent hover:text-foreground focus-visible:ring-1 focus-visible:ring-ring disabled:opacity-50'
</script>

<template>
  <div class="mx-auto w-full max-w-[var(--chat-width,48rem)] px-6 pb-2" data-testid="queued-tray">
    <ul class="divide-y divide-border rounded-xl border border-border bg-card text-[13px]" aria-label="Waiting to send">
      <li v-for="m in messages" :key="m.id" class="flex min-h-10 items-center gap-2.5 py-1 pr-1.5 pl-3.5" data-testid="queued-row" :data-mid="m.id">
        <Clock :size="14" :stroke-width="1.75" class="shrink-0 text-muted-foreground" aria-hidden="true" />
        <span class="min-w-0 flex-1 truncate" :title="textOf(m)"><span class="text-muted-foreground">Waiting</span><span class="mx-1.5 text-faint-foreground">·</span>{{ textOf(m) }}</span>
        <UiButton size="sm" variant="outline" class="bg-background" :disabled="busy === m.id" data-testid="queued-now" title="Stop the current reply and send this next" @click="act(m, 'now')">Send now</UiButton>
        <button type="button" :class="ICON" :disabled="busy === m.id" aria-label="Edit" title="Take back to edit" data-testid="queued-edit" @click="act(m, 'edit')"><Pencil :size="14" :stroke-width="1.75" /></button>
        <button type="button" :class="ICON" :disabled="busy === m.id" aria-label="Remove" title="Remove" data-testid="queued-remove" @click="act(m, 'remove')"><X :size="14" :stroke-width="1.75" /></button>
      </li>
    </ul>
    <p v-if="error" class="truncate px-1 pt-1 text-xs text-destructive" role="alert">{{ error }}</p>
  </div>
</template>
