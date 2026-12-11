<script setup lang="ts">
// Settings of a personal or automation bot, as a page in the main area.
import { UiButton } from '@bosun/ui'
import { ArrowLeft } from 'lucide-vue-next'
import { selectedBot, selectedHost, setView } from '../store'
import BotSettings from './BotSettings.vue'
</script>

<template>
  <section v-if="selectedBot && selectedHost" class="flex min-w-0 flex-1 flex-col" data-testid="bot-settings-page">
    <header class="drag flex h-11 shrink-0 items-center gap-2 px-3">
      <UiButton class="no-drag" variant="ghost" size="sm" data-testid="settings-back" @click="setView('chat')"><ArrowLeft :size="14" />Back</UiButton>
      <h1 class="truncate font-medium">{{ selectedBot.name }} settings</h1>
    </header>
    <div class="scroll min-h-0 flex-1">
      <div class="mx-auto w-full max-w-2xl px-6 pt-2 pb-10">
        <BotSettings :host="selectedHost" :bot="selectedBot" />
      </div>
    </div>
  </section>
</template>
