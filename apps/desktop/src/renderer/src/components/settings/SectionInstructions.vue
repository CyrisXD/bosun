<script setup lang="ts">
// The bot's standing job, written in Markdown.
import type { Bot } from '@bosun/client'
import { ref, watch } from 'vue'
import { AREA, useBotEdit } from '../../lib/botEdit'
import { MarkdownText } from '@bosun/ui'
import { type HostConn, app } from '../../store'

const props = defineProps<{ host: HostConn; bot: Bot }>()
const { error, update } = useBotEdit(props)
const text = ref('')
const preview = ref(false)
watch(
  () => props.bot.id,
  () => {
    text.value = props.bot.instructions
    preview.value = false
  },
  { immediate: true },
)
</script>

<template>
  <div>
    <div class="flex items-center gap-3 pb-2">
      <p class="min-w-0 flex-1 text-[13px] leading-[18px] text-muted-foreground">The bot reads this at the start of every turn.</p>
      <div class="flex rounded-lg bg-secondary p-0.5" role="radiogroup" aria-label="View">
        <button type="button" role="radio" :aria-checked="!preview" class="h-7 rounded-md px-3 text-[13px]" :class="!preview ? 'bg-popover text-foreground' : 'text-muted-foreground'" data-testid="instructions-write" @click="preview = false">Write</button>
        <button type="button" role="radio" :aria-checked="preview" class="h-7 rounded-md px-3 text-[13px]" :class="preview ? 'bg-popover text-foreground' : 'text-muted-foreground'" data-testid="instructions-show" @click="preview = true">Preview</button>
      </div>
    </div>
    <div v-if="preview" class="selectable min-h-[320px] rounded-xl border border-border px-4 py-3" data-testid="instructions-preview">
      <MarkdownText v-if="text.trim()" :text="text" :dark="app.theme === 'dark'" />
      <p v-else class="text-muted-foreground">Nothing written yet.</p>
    </div>
    <textarea
      v-else v-model="text" rows="16" data-testid="bot-instructions" aria-label="Instructions" placeholder="What is this bot for? What should it always do, and never do?"
      :class="AREA" class="font-mono text-[13px] leading-5" @change="update({ instructions: text })" />
    <p v-if="error" class="mt-2 text-[13px] text-destructive">{{ error }}</p>
  </div>
</template>
