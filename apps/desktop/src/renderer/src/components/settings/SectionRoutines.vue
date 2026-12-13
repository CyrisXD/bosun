<script setup lang="ts">
// A bot's routines: work it starts by itself, on a schedule or when something happens. New and
// Edit open the routine's form in a sheet over the chat.
import type { Bot, Routine, Trigger } from '@bosun/client'
import { UiButton } from '@bosun/ui'
import { Plus } from 'lucide-vue-next'
import { computed, ref, watch } from 'vue'
import { openRoutine } from '../../lib/sheet'
import { LIST } from '../../lib/botEdit'
import { fullTime, shortTime, untilTime } from '@bosun/ui/lib/time'
import type { HostConn } from '../../store'
import EmptyState from './EmptyState.vue'
import SettingsGroup from './SettingsGroup.vue'

const props = defineProps<{ host: HostConn; bot: Bot }>()
const call = props.host.client.call.bind(props.host.client)
const routines = computed(() => props.host.routines.filter((r) => r.bot_id === props.bot.id))
const confirmDelete = ref('')
watch(() => props.bot.id, () => (confirmDelete.value = ''))
const edit = (r: Routine | null): void => openRoutine(props.host, props.bot.id, r)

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
      return `Watches ${t.file ?? t.command ?? ''}`
  }
}
function when(r: Routine): string {
  if (!r.active) return 'Paused'
  return r.next_run_at ? `Next ${untilTime(r.next_run_at)}` : 'Waiting'
}
const lastRun = (r: Routine) => props.host.runs.find((run) => run.routine_id === r.id)
async function remove(r: Routine): Promise<void> {
  confirmDelete.value = ''
  await call('routine.delete', { id: r.id })
}
</script>

<template>
  <div>
    <SettingsGroup hint="Work the bot starts by itself, on a schedule or when something happens.">
      <div v-if="routines.length" :class="LIST" data-testid="settings-routines">
        <div v-for="r in routines" :key="r.id" class="px-4 py-3" data-testid="settings-routine" :data-name="r.name" :data-active="r.active">
          <div class="flex flex-wrap items-center gap-x-3">
            <div class="min-w-0 flex-1 basis-[160px]">
              <div class="truncate" :class="!r.active && 'text-muted-foreground'">{{ r.name }}</div>
              <div class="truncate text-[13px] leading-[18px] text-muted-foreground">
                <span class="font-mono text-xs">{{ r.triggers.map(triggerLabel).join(' · ') }}</span>
                <template v-if="lastRun(r)"> · last ran {{ shortTime(lastRun(r)?.started_at) }}</template>
              </div>
            </div>
            <span class="shrink-0 text-[13px] text-muted-foreground" data-testid="settings-routine-when">{{ when(r) }}</span>
          </div>
          <div v-if="confirmDelete === r.id" class="flex flex-wrap items-center gap-1.5 pt-2" data-testid="settings-routine-delete-ask">
            <span class="min-w-0 flex-1 text-[13px]">Delete {{ r.name }}?</span>
            <UiButton size="xs" variant="ghost" @click="confirmDelete = ''">Cancel</UiButton>
            <UiButton size="xs" variant="destructive" data-testid="settings-routine-delete-confirm" @click="remove(r)">Delete</UiButton>
          </div>
          <div v-else class="-ml-2 flex flex-wrap gap-1 pt-2">
            <UiButton size="xs" variant="ghost" class="text-foreground" data-testid="settings-routine-run" @click="call('routine.run', { id: r.id })">Run now</UiButton>
            <UiButton size="xs" variant="ghost" data-testid="settings-routine-edit" @click="edit(r)">Edit</UiButton>
            <UiButton size="xs" variant="ghost" data-testid="settings-routine-pause" @click="call('routine.update', { id: r.id, active: !r.active })">{{ r.active ? 'Pause' : 'Resume' }}</UiButton>
            <UiButton size="xs" variant="ghost" data-testid="settings-routine-delete" @click="confirmDelete = r.id">Delete</UiButton>
          </div>
        </div>
      </div>
      <EmptyState v-else text="No routines yet." />
      <UiButton class="mt-2" size="sm" data-testid="routine-new" @click="edit(null)"><Plus :size="14" />New routine</UiButton>
    </SettingsGroup>
  </div>
</template>
