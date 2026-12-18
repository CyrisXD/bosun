<script setup lang="ts">
// Every open browser pane's page lives here, above the app's columns, for as long as the pane is
// open. The one in view sits exactly over the Browser tab's body; the others are kept under the app
// at a desktop size, still drawn, so their bots can go on reading them and taking pictures.
// (A page cannot be moved between places in the app without loading again, hence one fixed home.)
import { computed } from 'vue'
import { panes, slot } from '../lib/pane'
import { app } from '../store'
import PaneWeb from './PaneWeb.vue'

// An empty new tab has no page yet: its browser is made when it is given one.
const list = computed(() => Object.values(panes).filter((e) => !e.blank).flatMap((entry) => {
  const host = app.hosts.find((h) => h.key === entry.hostKey)
  return host ? [{ entry, host }] : []
}))

function frame(key: string): Record<string, string> {
  if (slot.key === key && slot.w > 0 && slot.h > 0)
    return { left: `${slot.x}px`, top: `${slot.y}px`, width: `${slot.w}px`, height: `${slot.h}px`, pointerEvents: slot.dragging ? 'none' : 'auto' }
  // Not in view: inside the window so the page is still painted, but see-through and under everything.
  return { left: '0px', top: '0px', width: '1280px', height: '800px', pointerEvents: 'none', zIndex: '-1', opacity: '0' }
}
</script>

<template>
  <div
    v-for="p in list" :key="p.entry.key" class="fixed z-[5] overflow-hidden" :style="frame(p.entry.key)" data-testid="pane-web" :data-bot="p.entry.botId"
    :data-shown="slot.key === p.entry.key" :data-loading="p.entry.loading" :inert="slot.key !== p.entry.key">
    <PaneWeb :entry="p.entry" :host="p.host" />
  </div>
</template>
