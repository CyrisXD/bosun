<script setup lang="ts">
// The bar above the chat: what is open, how it stands, the chat's actions (in the slot), then the
// right panel's modes. Everything else about a bot or project lives in the panel.
import { computed } from 'vue'
import { projectIcon } from '../lib/icons'
import { selectedBot, selectedGroup, selectedProject } from '../store'
import ModeBar from './panel/ModeBar.vue'

const title = computed(() => selectedGroup.value?.name ?? selectedProject.value?.name ?? selectedBot.value?.name ?? '')
</script>

<template>
  <header class="drag flex h-11 shrink-0 items-center gap-2 px-5">
    <component :is="projectIcon(selectedProject.icon)" v-if="selectedProject" :size="15" :stroke-width="1.75" class="shrink-0 text-muted-foreground" />
    <h1 class="truncate font-medium" data-testid="chat-title">{{ title }}</h1>
    <slot name="status" />
    <div class="no-drag ml-auto flex shrink-0 items-center gap-0.5">
      <slot />
      <span class="mx-1.5 h-4 w-px bg-border" aria-hidden="true" />
      <ModeBar />
    </div>
  </header>
</template>
