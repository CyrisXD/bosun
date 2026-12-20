<script setup lang="ts">
// The chat while the panel has the whole window: a thin strip with the bot's face. A click on
// it gives the chat its room back.
import { keys } from '../../lib/keys'
import { avatarOf } from '../../lib/avatars'
import { BotFace, faceForStatus } from '@bosun/ui'
import { MessagesSquare } from 'lucide-vue-next'
import { app, selectedBot, selectedGroup } from '../../store'
</script>

<template>
  <button
    type="button" class="no-drag flex w-12 shrink-0 flex-col items-center gap-3 pt-2.5 text-muted-foreground hover:bg-secondary/60 hover:text-foreground focus-visible:bg-secondary/60 focus-visible:outline-none"
    :aria-label="`Back to the chat with ${selectedGroup?.name ?? selectedBot?.name ?? ''}`" :title="`Back to the chat (${keys('⌘⇧.')})`" data-testid="chat-strip" @click="app.panelExpanded = false">
    <BotFace v-if="selectedBot" :state="faceForStatus(selectedBot.status)" :color="selectedBot.colour" :image="avatarOf(selectedBot)" :size="28" />
    <MessagesSquare :size="16" :stroke-width="1.75" />
  </button>
</template>
