<script setup lang="ts">
// Live worker terminals. Off screen by default; opens from the workers chip or a worker card.
import { UiButton } from '@bosun/ui'
import { X } from 'lucide-vue-next'
import { computed, ref, watch } from 'vue'
import { RUNNING, app, selectedBot, selectedHost } from '../store'
import TermView from './TermView.vue'

const workers = computed(() => (selectedHost.value?.workers ?? []).filter((w) => w.bot_id === selectedBot.value?.id))
const current = computed(() => workers.value.find((w) => w.id === app.drawerWorker) ?? workers.value.find((w) => RUNNING.includes(w.status)) ?? workers.value[workers.value.length - 1])

function stop(): void {
  if (current.value) void selectedHost.value?.client.call('worker.stop', { id: current.value.id })
}
/** The worker whose removal was asked for once: the worktree and what is in it go, so it takes a second click. */
const removing = ref('')
watch(() => current.value?.id, () => (removing.value = ''))
function remove(): void {
  const w = current.value
  if (!w) return
  if (removing.value !== w.id) return void (removing.value = w.id)
  removing.value = ''
  void selectedHost.value?.client.call('worker.remove', { id: w.id })
}
</script>

<template>
  <section class="flex h-[320px] shrink-0 flex-col border-t border-border bg-card" data-testid="terminal-drawer" aria-label="Terminals">
    <div class="flex h-9 shrink-0 items-center gap-1 px-3 text-[13px]">
      <div class="flex min-w-0 flex-1 items-center gap-1 overflow-x-auto" role="tablist">
        <button
          v-for="w in workers" :key="w.id" type="button" role="tab" :aria-selected="w.id === current?.id" data-testid="worker-tab"
          class="flex h-7 shrink-0 items-center gap-1.5 rounded-lg px-2.5" :class="w.id === current?.id ? 'bg-accent text-foreground' : 'text-muted-foreground hover:bg-secondary'"
          @click="app.drawerWorker = w.id">
          <i class="size-1.5 rounded-full" :class="{ working: 'bg-success', waiting: 'bg-warning', failed: 'bg-destructive' }[w.status] ?? 'bg-faint-foreground'" />
          {{ w.name }}
        </button>
        <span v-if="!workers.length" class="px-1 text-muted-foreground">Terminals</span>
      </div>
      <template v-if="current">
        <UiButton v-if="RUNNING.includes(current.status)" size="xs" variant="ghost" data-testid="worker-stop" @click="stop">Stop</UiButton>
        <UiButton v-else size="xs" :variant="removing === current.id ? 'destructive' : 'ghost'" data-testid="worker-remove" @click="remove" @blur="removing = ''">{{ removing === current.id ? 'Remove its worktree and branch?' : 'Remove worktree' }}</UiButton>
      </template>
      <button type="button" class="grid size-7 place-items-center rounded-lg text-muted-foreground hover:bg-accent" aria-label="Close terminals" @click="app.drawerOpen = false"><X :size="14" /></button>
    </div>
    <div v-if="current && selectedHost" class="min-h-0 flex-1 px-3 pb-2">
      <TermView :key="current.id" :host="selectedHost" :term-id="current.id" />
    </div>
    <p v-else class="px-4 pt-8 text-center text-[13px] text-muted-foreground">No workers yet.</p>
  </section>
</template>
