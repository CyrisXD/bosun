<script setup lang="ts">
// The right panel's frame: its width, the edge you drag to resize it, and which kind of view it
// belongs to (sections remember being folded per kind).
import { provide } from 'vue'
import { app, setPanelWidth } from '../../store'

const props = defineProps<{ kind: string; label: string }>()
provide('panelKind', () => props.kind)

function startResize(e: PointerEvent): void {
  const from = e.clientX
  const width = app.panelWidth
  const handle = e.currentTarget as HTMLElement
  handle.setPointerCapture(e.pointerId)
  const move = (m: PointerEvent): void => setPanelWidth(width + from - m.clientX)
  const stop = (): void => {
    handle.removeEventListener('pointermove', move)
    handle.removeEventListener('pointerup', stop)
    handle.removeEventListener('pointercancel', stop)
  }
  handle.addEventListener('pointermove', move)
  handle.addEventListener('pointerup', stop)
  handle.addEventListener('pointercancel', stop)
}
function nudge(e: KeyboardEvent): void {
  if (e.key === 'ArrowLeft') setPanelWidth(app.panelWidth + 16)
  else if (e.key === 'ArrowRight') setPanelWidth(app.panelWidth - 16)
}
</script>

<template>
  <aside class="relative flex shrink-0 flex-col border-l border-border bg-sidebar" :style="{ width: `${app.panelWidth}px` }" data-testid="panel" :data-kind="kind" :aria-label="label">
    <div
      class="no-drag absolute inset-y-0 -left-[3px] z-10 w-[6px] cursor-col-resize hover:bg-border focus-visible:bg-ring" role="separator" aria-orientation="vertical" aria-label="Resize panel"
      :aria-valuenow="app.panelWidth" aria-valuemin="260" aria-valuemax="420" tabindex="0" data-testid="panel-resize" @pointerdown.prevent="startResize" @keydown="nudge" />
    <div class="drag h-11 shrink-0" />
    <div class="scroll flex min-h-0 flex-1 flex-col">
      <slot />
    </div>
  </aside>
</template>
