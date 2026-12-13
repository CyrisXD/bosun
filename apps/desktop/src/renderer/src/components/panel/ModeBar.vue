<script setup lang="ts">
// The right panel's modes, as icons at the right of the chat header. The open one is in ink;
// clicking it again hides the panel. A mode a bot opened something in while the owner was busy
// elsewhere carries a dot until it is looked at.
import { FolderTree, GitBranch, Globe, type LucideIcon, Monitor, PanelRight, SquareTerminal } from 'lucide-vue-next'
import { computed } from 'vue'
import { type PanelMode, app, mode, modes, pickMode, selKey } from '../../store'

const ICON: Record<PanelMode, { icon: LucideIcon; label: string }> = {
  overview: { icon: PanelRight, label: 'Overview' },
  browser: { icon: Globe, label: 'Browser' },
  files: { icon: FolderTree, label: 'Files' },
  source: { icon: GitBranch, label: 'Source control' },
  terminal: { icon: SquareTerminal, label: 'Terminal' },
  computer: { icon: Monitor, label: 'Computer' },
}
const dots = computed(() => app.modeDots[selKey.value] ?? [])
</script>

<template>
  <div class="flex items-center gap-0.5" role="toolbar" aria-label="Panel" data-testid="mode-bar">
    <button
      v-for="(m, i) in modes" :key="m" type="button" class="relative grid size-8 place-items-center rounded-lg hover:bg-accent hover:text-foreground focus-visible:bg-accent focus-visible:outline-none"
      :class="app.panelOpen && mode === m ? 'text-foreground' : 'text-muted-foreground'" :aria-label="ICON[m].label" :title="`${ICON[m].label} (⌘${i + 1})`"
      :aria-pressed="app.panelOpen && mode === m" :data-testid="`mode-${m}`" :data-dot="dots.includes(m) || undefined" @click="pickMode(m)">
      <component :is="ICON[m].icon" :size="16" :stroke-width="app.panelOpen && mode === m ? 2 : 1.75" />
      <i v-if="dots.includes(m)" class="absolute top-1.5 right-1.5 size-1.5 rounded-full bg-foreground ring-2 ring-background" data-testid="mode-dot" />
    </button>
  </div>
</template>
