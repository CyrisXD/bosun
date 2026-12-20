<script setup lang="ts">
// One quiet line above the list's buttons when the app has something to say about itself: a
// newer version is out or ready, the daemon still runs the version before an update, or the
// window stopped by itself and came back.
import { UiButton } from '@bosun/ui'
import { computed, ref } from 'vue'
import { app, restartAll } from '../store'

const asked = ref(false)
const notice = computed(() => {
  const u = app.update
  if (u?.status === 'ready' && u.self) return { kind: 'ready', text: `Version ${u.version} is ready.`, action: 'Restart to update' }
  if (u?.status === 'available' && u.url) return { kind: 'available', text: `Version ${u.version} is out.`, action: 'Download' }
  if (app.staleDaemon) return { kind: 'stale', text: asked.value ? 'Replies that are running will stop.' : 'Bosun was updated.', action: asked.value ? 'Restart now' : 'Restart to finish' }
  if (app.crashed) return { kind: 'crashed', text: 'Bosun stopped and came back.', action: 'Report this' }
  return null
})

function act(): void {
  const n = notice.value
  if (n?.kind === 'ready') void window.bosunShell.installUpdate()
  else if (n?.kind === 'available') void window.bosunShell.openExternal(app.update!.url!)
  else if (n?.kind === 'crashed') {
    app.report = app.crashed
    app.crashed = ''
  } else if (n?.kind === 'stale') {
    if (asked.value) void restartAll(true)
    else asked.value = true
  }
}
</script>

<template>
  <div v-if="notice" class="mx-3 mb-1 flex items-center gap-2 rounded-lg border border-border bg-secondary py-1.5 pr-1.5 pl-3 text-[13px]" role="status" data-testid="update-notice" :data-kind="notice.kind">
    <span class="min-w-0 flex-1 truncate" :title="notice.text">{{ notice.text }}</span>
    <UiButton size="sm" :disabled="app.restarting" data-testid="update-act" @click="act">{{ notice.action }}</UiButton>
  </div>
</template>
