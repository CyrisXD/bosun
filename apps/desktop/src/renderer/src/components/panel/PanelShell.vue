<script setup lang="ts">
// The right panel's frame: its width, the edge you drag to resize it, and which kind of view it
// belongs to (sections remember being folded per kind).
import { provide } from 'vue'
import { slot } from '../../lib/pane'
import { PANEL_MIN, panelMax, panelWidth, setPanelWidth } from '../../store'

/** `fill`: what is inside scrolls by itself (a diff, a settings page), so the frame does not. */
const props = defineProps<{ kind: string; label: string; fill?: boolean }>()
provide('panelKind', () => props.kind)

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
</script>

<template>
  <aside class="relative flex shrink-0 flex-col border-l border-border bg-sidebar" :style="{ width: `${panelWidth}px` }" data-testid="panel" :data-kind="kind" :aria-label="label">
    <div
      class="no-drag absolute inset-y-0 -left-[3px] z-10 w-[6px] cursor-col-resize hover:bg-border focus-visible:bg-ring" role="separator" aria-orientation="vertical" aria-label="Resize panel"
      :aria-valuenow="panelWidth" :aria-valuemin="PANEL_MIN" :aria-valuemax="panelMax" tabindex="0" data-testid="panel-resize" @pointerdown.prevent="startResize" @keydown="nudge" />
    <div class="drag flex h-11 shrink-0 items-center px-3">
      <slot name="tabs" />
    </div>
    <div class="@container/panel flex min-h-0 flex-1 flex-col" :class="fill ? 'overflow-hidden' : 'scroll'" data-testid="panel-body">
      <slot />
    </div>
  </aside>
</template>
