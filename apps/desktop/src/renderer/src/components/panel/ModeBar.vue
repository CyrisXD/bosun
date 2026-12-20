<script setup lang="ts">
// The right panel's modes, as icons at the start of the panel's own top row. The open one sits on
// the accent fill. A mode a bot opened something in while the owner was busy elsewhere carries a
// dot until it is looked at. Hiding the panel is the chat header's toggle (or ⌘.).
import { keys } from '../../lib/keys'
import { FolderTree, GitBranch, Globe, LayoutList, type LucideIcon, Monitor, Smartphone, SquareTerminal } from 'lucide-vue-next'
import { computed } from 'vue'
import { type PanelMode, app, mode, modes, selKey, setView } from '../../store'

const ICON: Record<PanelMode, { icon: LucideIcon; label: string }> = {
  overview: { icon: LayoutList, label: 'Overview' },
  browser: { icon: Globe, label: 'Browser' },
  files: { icon: FolderTree, label: 'Files' },
  source: { icon: GitBranch, label: 'Source control' },
  terminal: { icon: SquareTerminal, label: 'Terminal' },
  computer: { icon: Monitor, label: 'Agent Browser' },
  device: { icon: Smartphone, label: 'Simulator' },
}
const dots = computed(() => app.modeDots[selKey.value] ?? [])
</script>

<template>
  <div class="no-drag flex items-center gap-0.5" role="toolbar" aria-label="Panel modes" data-testid="mode-bar">
    <button
      v-for="(m, i) in modes" :key="m" type="button"
      class="relative grid size-7 place-items-center rounded-md transition-colors duration-150 hover:text-foreground focus-visible:bg-accent focus-visible:outline-none"
      :class="mode === m ? 'bg-accent text-foreground' : 'text-muted-foreground hover:bg-secondary'" :aria-label="ICON[m].label" :title="`${ICON[m].label} (${keys('⌘')}${i + 1})`"
      :aria-pressed="mode === m" :data-testid="`mode-${m}`" :data-dot="dots.includes(m) || undefined" @click="setView(m)">
      <component :is="ICON[m].icon" :size="15" :stroke-width="mode === m ? 2 : 1.75" />
      <i v-if="dots.includes(m)" class="absolute top-1 right-1 size-1.5 rounded-full bg-foreground ring-2 ring-sidebar" data-testid="mode-dot" />
    </button>
  </div>
</template>
