<script setup lang="ts">
// The right panel's frame: its width (each mode keeps its own), the edge you drag to resize it,
// and its top row at the chat header's height. A mode puts its own tools in that row (the
// browser's address, the terminal picker, the face on the Overview) by teleporting them into
// `#panel-head`; the row always ends with the expand button.
import { Maximize2, Minimize2 } from 'lucide-vue-next'
import { computed, ref, watch } from 'vue'
import { slot } from '../../lib/pane'
import { PANEL_MIN, app, mode, panelMax, panelWidth, selKey, setPanelWidth, toggleExpanded } from '../../store'

defineProps<{ label: string }>()

function startResize(e: PointerEvent): void {
  const from = e.clientX
  const width = panelWidth.value
  const handle = e.currentTarget as HTMLElement
  handle.setPointerCapture(e.pointerId)
  // A page in the browser pane would swallow the pointer as it passes over.
  slot.dragging = true
  const move = (m: PointerEvent): void => setPanelWidth(width + from - m.clientX)
  const stop = (): void => {
    slot.dragging = false
    handle.removeEventListener('pointermove', move)
    handle.removeEventListener('pointerup', stop)
    handle.removeEventListener('pointercancel', stop)
  }
  handle.addEventListener('pointermove', move)
  handle.addEventListener('pointerup', stop)
  handle.addEventListener('pointercancel', stop)
}
function nudge(e: KeyboardEvent): void {
  if (e.key === 'ArrowLeft') setPanelWidth(panelWidth.value + 16)
  else if (e.key === 'ArrowRight') setPanelWidth(panelWidth.value - 16)
}

// "Opened by Harbor": shown for a few seconds after a bot brought this mode on screen.
const opened = computed(() => (app.openedBy && app.openedBy.chat === selKey.value && app.openedBy.mode === mode.value ? app.openedBy : null))
const fresh = ref(false)
let timer = 0
watch(
  () => opened.value?.at,
  (at) => {
    window.clearTimeout(timer)
    fresh.value = !!at
    if (at) timer = window.setTimeout(() => (fresh.value = false), 6000)
  },
  { immediate: true },
)
</script>

<template>
  <aside class="relative flex shrink-0 flex-col border-l border-border bg-sidebar" :style="{ width: `${panelWidth}px` }" data-testid="panel" :data-mode="mode" :data-expanded="app.panelExpanded" :aria-label="label">
    <div
      class="no-drag absolute inset-y-0 -left-[3px] z-10 w-[6px] cursor-col-resize hover:bg-border focus-visible:bg-ring" role="separator" aria-orientation="vertical" aria-label="Resize panel"
      :aria-valuenow="panelWidth" :aria-valuemin="PANEL_MIN" :aria-valuemax="panelMax" tabindex="0" data-testid="panel-resize" @pointerdown.prevent="startResize" @keydown="nudge" />
    <div class="drag flex h-11 shrink-0 items-center gap-1 pr-2 pl-3" data-testid="panel-head">
      <div id="panel-head" class="flex h-full min-w-0 flex-1 items-center" />
      <Transition enter-from-class="opacity-0" leave-to-class="opacity-0" enter-active-class="transition-opacity duration-200" leave-active-class="transition-opacity duration-500">
        <span v-if="opened && fresh" class="shrink-0 truncate px-1 text-xs text-muted-foreground" data-testid="opened-by">Opened by {{ opened.name }}</span>
      </Transition>
      <button
        type="button" class="no-drag grid size-7 shrink-0 place-items-center rounded-md text-muted-foreground hover:bg-accent hover:text-foreground focus-visible:bg-accent focus-visible:outline-none"
        :aria-label="app.panelExpanded ? 'Give the chat its room back' : 'Give the panel the whole window'" :title="app.panelExpanded ? 'Back to the chat (⌘⇧.)' : 'Whole window (⌘⇧.)'"
        :aria-pressed="app.panelExpanded" data-testid="panel-expand" @click="toggleExpanded">
        <Minimize2 v-if="app.panelExpanded" :size="14" :stroke-width="1.75" />
        <Maximize2 v-else :size="14" :stroke-width="1.75" />
      </button>
    </div>
    <div class="@container/panel flex min-h-0 flex-1 flex-col overflow-hidden" data-testid="panel-body">
      <slot />
    </div>
  </aside>
</template>
