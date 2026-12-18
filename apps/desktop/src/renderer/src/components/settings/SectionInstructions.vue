<script setup lang="ts">
// The bot's standing job: the first lines as they read, and Edit, which opens the editor in a
// sheet over the chat (a panel fold is too narrow to write in).
import type { Bot } from '@bosun/client'
import { MarkdownText, UiButton } from '@bosun/ui'
import { PenLine } from 'lucide-vue-next'
import { openInstructions } from '../../lib/sheet'
import { type HostConn, app } from '../../store'
import EmptyState from './EmptyState.vue'

const props = defineProps<{ host: HostConn; bot: Bot }>()
const edit = (): void => openInstructions(props.host, props.bot.id)
</script>

<template>
  <div data-testid="instructions-section">
    <EmptyState v-if="!bot.instructions.trim()" text="Nothing written yet. Say what this agent is for and what it should always do.">
      <UiButton size="sm" data-testid="instructions-edit" @click="edit"><PenLine :size="13" />Write</UiButton>
    </EmptyState>
    <template v-else>
      <button
        type="button" class="selectable relative block max-h-[184px] w-full overflow-hidden rounded-xl border border-border px-4 py-3 text-left text-[13px] leading-5 hover:bg-secondary/40"
        aria-label="Edit instructions" data-testid="instructions-peek" @click="edit">
        <MarkdownText :text="bot.instructions" :dark="app.theme === 'dark'" />
        <i class="pointer-events-none absolute inset-x-0 bottom-0 h-10 bg-gradient-to-t from-background to-transparent" />
      </button>
      <div class="flex items-center gap-2 pt-2">
        <span class="min-w-0 flex-1 truncate text-xs text-muted-foreground">Read at the start of every turn.</span>
        <UiButton size="sm" variant="ghost" data-testid="instructions-edit" @click="edit"><PenLine :size="13" />Edit</UiButton>
      </div>
    </template>
  </div>
</template>
