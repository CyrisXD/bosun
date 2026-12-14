<script setup lang="ts">
// The bar above the chat: what is open, how it stands, then the chat's actions (in the slot): find,
// the chat's menu and the panel's toggle. The panel's modes are icons in the panel itself.
import { computed } from 'vue'
import { projectIcon } from '../lib/icons'
import { selectedBot, selectedGroup, selectedProject } from '../store'

const title = computed(() => selectedGroup.value?.name ?? selectedProject.value?.name ?? selectedBot.value?.name ?? '')
</script>

<template>
  <header class="drag flex h-11 shrink-0 items-center gap-2 px-5">
    <component :is="projectIcon(selectedProject.icon)" v-if="selectedProject" :size="15" :stroke-width="1.75" class="shrink-0 text-muted-foreground" />
    <h1 class="truncate font-medium" data-testid="chat-title">{{ title }}</h1>
    <slot name="status" />
    <div class="no-drag ml-auto flex shrink-0 items-center gap-0.5">
      <slot />
    </div>
  </header>
</template>
