<script setup lang="ts">
// Asks before a chat is cleared. "Don't show again" is kept by the daemon (the phone follows it);
// Settings, General brings the question back.
import { UiButton } from '@bosun/ui'
import { computed, ref, watch } from 'vue'
import { app, clearChat, selectedBot, selectedGroup, setConfirmClear } from '../store'
import ModalShell from './ModalShell.vue'

const never = ref(false)
const whose = computed(() => (selectedGroup.value ? "each bot's" : `${selectedBot.value?.name ?? 'the bot'}'s`))
watch(
  () => app.clearOpen,
  (open) => {
    if (open) {
      never.value = false
    }
  },
)

async function clear(): Promise<void> {
  if (never.value) await setConfirmClear(false).catch(() => {})
  app.clearOpen = false
  try {
    await clearChat()
  } catch (e) {
    app.clearError = (e as Error).message
  }
}
</script>

<template>
  <ModalShell v-model:open="app.clearOpen" title="Clear chat" width="420px">
    <div class="p-5" data-testid="clear-dialog">
      <h2 class="text-[15px] font-medium">Clear chat?</h2>
      <p class="mt-1.5 text-[13px] leading-[18px] text-muted-foreground">
        Bosun will save what matters to {{ whose }} memory and start a fresh chat.
      </p>
      <label class="mt-4 flex items-center gap-2 text-[13px] text-muted-foreground">
        <input v-model="never" type="checkbox" data-testid="clear-never" />Don't show again
      </label>
      <div class="mt-5 flex justify-end gap-2">
        <UiButton size="sm" variant="ghost" data-testid="clear-cancel" @click="app.clearOpen = false">Cancel</UiButton>
        <UiButton size="sm" data-testid="clear-confirm" @click="clear">Clear</UiButton>
      </div>
    </div>
  </ModalShell>
</template>
