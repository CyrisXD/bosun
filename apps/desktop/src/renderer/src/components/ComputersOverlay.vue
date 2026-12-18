<script setup lang="ts">
// Every running computer at once, live. Pick one to see it large and take control.
import { UiButton } from '@bosun/ui'
import { ArrowLeft } from 'lucide-vue-next'
import { computed, ref, watch } from 'vue'
import { app } from '../store'
import ModalShell from './ModalShell.vue'
import ScreenView from './ScreenView.vue'

const open = computed({ get: () => !!app.computers, set: (o) => (app.computers = o ? (app.computers ?? {}) : null) })
const running = computed(() =>
  app.hosts.flatMap((host) =>
    host.computers
      .filter((c) => c.status === 'running')
      .map((c) => ({ host, computer: c, bot: host.bots.find((b) => b.id === c.bot_id) }))
      .filter((r) => r.bot),
  ),
)
const focus = computed(() => {
  const f = app.computers?.focus
  return f ? (running.value.find((r) => r.host.key === f.host && r.computer.bot_id === f.botId) ?? null) : null
})
const controlling = ref(false)
const error = ref('')
// Only a different computer resets control. `focus` is a new object each time the computers are
// re-read, and taking control itself makes the daemon signal a change: watching the object
// dropped control the moment it was taken.
watch(() => (focus.value ? `${focus.value.host.key}:${focus.value.computer.bot_id}` : ''), () => {
  controlling.value = false
  error.value = ''
})

async function release(): Promise<void> {
  const f = focus.value
  controlling.value = false
  if (f) await f.host.client.call('computer.release', { bot_id: f.computer.bot_id }).catch(() => {})
}
async function back(): Promise<void> {
  if (controlling.value) await release()
  if (app.computers) app.computers = {}
}
watch(open, (o) => {
  if (!o && controlling.value) void release()
})
</script>

<template>
  <ModalShell v-model:open="open" title="Computers" width="min(1180px, 94vw)" top="5%" max-height="90vh">
    <div class="flex max-h-[90vh] flex-col p-5" data-testid="computers">
      <div class="mb-4 flex h-8 items-center gap-2">
        <button v-if="focus" type="button" class="grid size-8 place-items-center rounded-lg text-muted-foreground hover:bg-accent hover:text-foreground" aria-label="All computers" data-testid="computers-back" @click="back">
          <ArrowLeft :size="16" :stroke-width="1.75" />
        </button>
        <h2 class="text-[17px] leading-6 font-medium">{{ focus ? focus.bot!.name : 'Computers' }}</h2>
        <span v-if="focus" class="text-[13px] text-muted-foreground">{{ [focus.host.info?.tag ?? focus.host.key, focus.computer.mode === 'team' ? 'Team computer' : 'Private computer'].join(' · ') }}</span>
        <template v-if="focus">
          <span class="ml-auto text-[13px] text-muted-foreground">{{ controlling ? 'Your mouse and keyboard drive this screen. The agent waits.' : 'Live. You are only watching.' }}</span>
          <UiButton v-if="!controlling" size="sm" data-testid="computers-control" @click="((error = ''), (controlling = true))">Take control</UiButton>
          <UiButton v-else size="sm" variant="primary" data-testid="computers-release" @click="release">Release</UiButton>
        </template>
      </div>
      <p v-if="error" class="mb-2 text-[13px] text-destructive">{{ error }}</p>
      <div v-if="focus" class="mx-auto w-full max-w-[calc((90vh-130px)*1.6)]">
        <ScreenView :host="focus.host" :bot-id="focus.computer.bot_id" :control="controlling" @ended="controlling = false" @refused="(m) => ((error = m), (controlling = false))" />
      </div>
      <p v-else-if="!running.length" class="py-10 text-center text-muted-foreground" data-testid="computers-empty">No computer is running. One starts when an automation agent needs a browser or a shell.</p>
      <div v-else class="grid grid-cols-[repeat(auto-fill,minmax(320px,1fr))] gap-4 overflow-y-auto">
        <button
          v-for="r in running" :key="`${r.host.key}:${r.computer.bot_id}`" type="button" class="rounded-xl p-2 text-left hover:bg-secondary" data-testid="computers-tile" :data-bot="r.bot!.name"
          @click="app.computers = { focus: { host: r.host.key, botId: r.computer.bot_id } }">
          <ScreenView :host="r.host" :bot-id="r.computer.bot_id" />
          <span class="mt-2 flex items-center gap-2 px-1">
            <span class="truncate">{{ r.bot!.name }}</span>
            <span class="ml-auto shrink-0 text-[13px] text-muted-foreground">{{ [app.hosts.length > 1 ? (r.host.info?.tag ?? r.host.key) : '', r.computer.controlled ? 'You are in control' : ''].filter(Boolean).join(' · ') }}</span>
          </span>
        </button>
      </div>
    </div>
  </ModalShell>
</template>
