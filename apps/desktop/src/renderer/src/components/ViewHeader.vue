<script setup lang="ts">
// The bar above the chat: what is open, how it stands, and the chat's actions (in the slot).
// Everything else about a bot or project lives in the right panel's tabs.
import { PanelRight } from 'lucide-vue-next'
import { computed } from 'vue'
import { projectIcon } from '../lib/icons'
import { app, selectedBot, selectedGroup, selectedProject, togglePanel } from '../store'

const title = computed(() => selectedGroup.value?.name ?? selectedProject.value?.name ?? selectedBot.value?.name ?? '')
</script>

<template>
  <header class="drag flex h-11 shrink-0 items-center gap-2 px-5">
    <component :is="projectIcon(selectedProject.icon)" v-if="selectedProject" :size="15" :stroke-width="1.75" class="shrink-0 text-muted-foreground" />
    <h1 class="truncate font-medium" data-testid="chat-title">{{ title }}</h1>
    <slot name="status" />
    <div class="no-drag ml-auto flex shrink-0 items-center gap-0.5">
      <slot />
      <button
        type="button" class="grid size-8 place-items-center rounded-lg text-muted-foreground hover:bg-accent hover:text-foreground"
        aria-label="Panel" title="Panel (⌘.)" :aria-pressed="app.panelOpen" data-testid="toggle-panel" @click="togglePanel">
        <PanelRight :size="16" :stroke-width="1.75" />
      </button>
    </div>
  </header>
</template>
