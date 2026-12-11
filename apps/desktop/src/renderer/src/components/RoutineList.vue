<script setup lang="ts">
// A bot's routines: what starts them, when they next run, and their last runs.
import type { Routine, Trigger } from '@bosun/client'
import { UiButton } from '@bosun/ui'
import { computed, ref } from 'vue'
import { fullTime, shortTime, untilTime } from '../lib/time'
import type { HostConn } from '../store'

const props = defineProps<{ host: HostConn; botId: string }>()
const routines = computed(() => props.host.routines.filter((r) => r.bot_id === props.botId))
const open = ref('')

function triggerLabel(t: Trigger): string {
  switch (t.type) {
    case 'cron':
      return t.expr
    case 'at':
    case 'deadline':
      return fullTime(t.at)
    case 'webhook':
      return 'Webhook'
    case 'github':
      return `${t.repo || 'No repo'}: ${t.events.join(', ').replaceAll('_', ' ')}`
    case 'watch':
      return `Watch ${t.file ?? t.command ?? ''}`
  }
}
function when(r: Routine): string {
  if (!r.active) return 'Paused'
  return r.next_run_at ? untilTime(r.next_run_at) : r.triggers.map(triggerLabel).join(' · ')
}
const runsOf = (id: string) => props.host.runs.filter((run) => run.routine_id === id).slice(0, 5)
const call = props.host.client.call.bind(props.host.client)
</script>

<template>
  <section v-if="routines.length" class="px-3 pb-4" data-testid="routines">
    <h2 class="px-2 pb-1 text-xs text-faint-foreground">Routines</h2>
    <div v-for="r in routines" :key="r.id" class="rounded-lg" :class="open === r.id && 'bg-secondary'" data-testid="routine" :data-active="r.active">
      <button type="button" class="flex h-8 w-full items-center gap-2 rounded-lg px-2 text-left hover:bg-secondary" :aria-expanded="open === r.id" @click="open = open === r.id ? '' : r.id">
        <span class="min-w-0 flex-1 truncate" :class="!r.active && 'text-muted-foreground'">{{ r.name }}</span>
        <span class="shrink-0 text-xs text-faint-foreground" data-testid="routine-when">{{ when(r) }}</span>
      </button>
      <div v-if="open === r.id" class="px-2 pb-2 text-[13px] leading-[18px] text-muted-foreground">
        <p v-for="(t, i) in r.triggers" :key="i" class="selectable truncate">{{ triggerLabel(t) }}<template v-if="t.type === 'cron'"> · {{ r.timezone }}</template></p>
        <p v-if="r.filters.length" class="truncate">Only when it mentions {{ r.filters.join(', ') }}</p>
        <div class="mt-2 flex gap-1.5">
          <UiButton size="xs" data-testid="routine-run" @click="call('routine.run', { id: r.id })">Run now</UiButton>
          <UiButton size="xs" variant="ghost" data-testid="routine-pause" @click="call('routine.update', { id: r.id, active: !r.active })">{{ r.active ? 'Pause' : 'Resume' }}</UiButton>
          <UiButton size="xs" variant="ghost" @click="call('routine.delete', { id: r.id })">Delete</UiButton>
        </div>
        <ul v-if="runsOf(r.id).length" class="mt-2 space-y-1" data-testid="runs">
          <li v-for="run in runsOf(r.id)" :key="run.id" class="flex items-baseline gap-2" :title="run.summary" data-testid="run" :data-status="run.status">
            <i class="size-1.5 shrink-0 translate-y-[-1px] rounded-full" :class="{ done: 'bg-success', error: 'bg-destructive', running: 'bg-warning' }[run.status] ?? 'bg-faint-foreground'" />
            <span class="min-w-0 flex-1 truncate">{{ run.status === 'skipped' ? run.summary : run.summary || run.trigger }}</span>
            <span class="shrink-0 text-xs text-faint-foreground">{{ shortTime(run.started_at) }}</span>
          </li>
        </ul>
      </div>
    </div>
  </section>
</template>
