<script setup lang="ts">
// The bar above the main area: what is open and, for a project, its tabs. Actions go in the slot.
import { computed } from 'vue'
import { projectIcon } from '../lib/icons'
import { type MainView, app, selectedBot, selectedGroup, selectedProject, setView } from '../store'

const TABS: { view: MainView; label: string }[] = [
  { view: 'chat', label: 'Chat' },
  { view: 'overview', label: 'Overview' },
  { view: 'source', label: 'Source control' },
  { view: 'settings', label: 'Settings' },
]
const title = computed(() => selectedGroup.value?.name ?? selectedProject.value?.name ?? selectedBot.value?.name ?? '')
</script>

<template>
  <header class="drag flex h-11 shrink-0 items-center gap-2 px-5">
    <component :is="projectIcon(selectedProject.icon)" v-if="selectedProject" :size="15" :stroke-width="1.75" class="shrink-0 text-muted-foreground" />
    <h1 class="truncate font-medium" data-testid="chat-title">{{ title }}</h1>
    <nav v-if="selectedProject" class="no-drag ml-2 flex shrink-0 items-center gap-0.5" role="tablist" aria-label="Project">
      <button
        v-for="t in TABS" :key="t.view" type="button" role="tab" :aria-selected="app.view === t.view" :data-testid="`tab-${t.view}`"
        class="h-7 rounded-lg px-2.5 text-[13px]" :class="app.view === t.view ? 'bg-secondary text-foreground' : 'text-muted-foreground hover:text-foreground'" @click="setView(t.view)">
        {{ t.label }}
      </button>
    </nav>
    <slot name="status" />
    <div class="no-drag ml-auto flex shrink-0 items-center gap-0.5">
      <slot />
    </div>
  </header>
</template>
