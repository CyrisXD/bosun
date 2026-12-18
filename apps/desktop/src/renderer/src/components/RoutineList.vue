<script setup lang="ts">
// A bot's routines, in one place: what starts them, when they next run, their last runs, and
// run, pause, edit and delete. A new routine or an edit opens the form in a sheet over the chat.
import type { Routine, Trigger } from '@bosun/client'
import { UiButton } from '@bosun/ui'
import { Plus } from 'lucide-vue-next'
import { computed, ref, watch } from 'vue'
import { fullTime, shortTime, untilTime } from '@bosun/ui/lib/time'
import { costLine, costShort, live } from '../lib/usage'
import type { HostConn } from '../store'
import { openRoutine } from '../lib/sheet'

const props = defineProps<{ host: HostConn; botId: string }>()
const routines = computed(() => props.host.routines.filter((r) => r.bot_id === props.botId))
const open = ref('')
const confirmDelete = ref('')
watch(() => props.botId, () => (open.value = ''))
function remove(r: Routine): void {
  if (confirmDelete.value !== r.id) return void (confirmDelete.value = r.id)
  confirmDelete.value = ''
  void call('routine.delete', { id: r.id })
}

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
  <div data-testid="routines">
    <p v-if="!routines.length" class="px-2 text-[13px] text-muted-foreground">No routines yet. Work the agent starts by itself, on a schedule or when something happens.</p>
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
          <UiButton size="xs" variant="ghost" data-testid="routine-edit" @click="openRoutine(host, botId, r)">Edit</UiButton>
          <UiButton size="xs" :variant="confirmDelete === r.id ? 'destructive' : 'ghost'" data-testid="routine-delete" @click="remove(r)" @blur="confirmDelete = ''">{{ confirmDelete === r.id ? 'Delete this routine' : 'Delete' }}</UiButton>
        </div>
        <ul v-if="runsOf(r.id).length" class="mt-2 space-y-1" data-testid="runs">
          <li v-for="run in runsOf(r.id)" :key="run.id" class="flex items-baseline gap-2" :title="[run.summary, live.runs[run.id] && costLine(live.runs[run.id]!)].filter(Boolean).join('\n')" data-testid="run" :data-status="run.status">
            <i class="size-1.5 shrink-0 translate-y-[-1px] rounded-full" :class="{ done: 'bg-success', error: 'bg-destructive', running: 'bg-warning' }[run.status] ?? 'bg-faint-foreground'" />
            <span class="min-w-0 flex-1 truncate">{{ run.status === 'skipped' ? run.summary : run.summary || run.trigger }}</span>
            <span v-if="live.runs[run.id]" class="shrink-0 text-xs text-faint-foreground tabular-nums" data-testid="run-cost">{{ costShort(live.runs[run.id]) }}</span>
            <span class="shrink-0 text-xs text-faint-foreground">{{ shortTime(run.started_at) }}</span>
          </li>
        </ul>
      </div>
    </div>
    <UiButton size="sm" variant="ghost" class="mt-1 ml-0.5" data-testid="routine-new" @click="openRoutine(host, botId, null)"><Plus :size="14" />New routine</UiButton>
  </div>
</template>
