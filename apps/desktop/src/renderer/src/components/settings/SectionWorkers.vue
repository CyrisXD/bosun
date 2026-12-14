<script setup lang="ts">
// How a project manager's workers are started.
import type { Bot } from '@bosun/client'
import { ref, watch } from 'vue'
import { FIELD, LIST, useBotEdit } from '../../lib/botEdit'
import type { HostConn } from '../../store'
import ModelPicker from '../ModelPicker.vue'
import SettingsRow from '../SettingsRow.vue'
import Segmented from './Segmented.vue'

const props = defineProps<{ host: HostConn; bot: Bot }>()
const { error, set } = useBotEdit(props)
const model = ref('')
const max = ref(3)
watch(
  () => [props.bot.id, props.bot.settings.worker_model, props.bot.settings.max_workers] as const,
  () => {
    model.value = props.bot.settings.worker_model
    max.value = props.bot.settings.max_workers
  },
  { immediate: true },
)
// Auto: the manager does small changes itself and starts workers for larger work.
const MODES = [
  { value: '', label: 'Auto' },
  { value: 'self', label: 'Model' },
  { value: 'workers', label: 'Workers' },
].map((m) => ({ ...m, attrs: { 'data-work-mode': m.value || 'auto' } }))
const HINTS: Record<string, string> = {
  '': 'Small changes it makes itself; larger work goes to workers.',
  self: 'It does all the work itself and starts no workers.',
  workers: 'Every change goes to a worker; it only plans and reviews.',
}
</script>

<template>
  <div>
    <div :class="LIST">
      <SettingsRow label="Who does the work" :hint="HINTS[bot.settings.work_mode] ?? HINTS['']">
        <Segmented :model-value="bot.settings.work_mode" label="Who does the work" :options="MODES" @update:model-value="(v) => set({ work_mode: v })" />
      </SettingsRow>
      <template v-if="bot.settings.work_mode !== 'self'">
      <SettingsRow label="Worker agent" hint="The coding agent new workers run.">
        <select :class="FIELD" :value="bot.settings.worker_harness" aria-label="Worker agent" data-testid="worker-harness" @change="set({ worker_harness: ($event.target as HTMLSelectElement).value })">
          <option value="">Same as the manager ({{ bot.harness }})</option>
          <option v-for="h in host.harnesses.filter((h) => h !== 'pi')" :key="h" :value="h">{{ h }}</option>
        </select>
      </SettingsRow>
      <SettingsRow label="Worker model">
        <div class="flex w-full max-w-[280px]"><ModelPicker v-model="model" :host="host" :harness="bot.settings.worker_harness || bot.harness" label="Worker model" testid="worker-model" @change="(m) => set({ worker_model: m })" /></div>
      </SettingsRow>
      <SettingsRow label="Workers at once" hint="The manager waits when this many are running.">
        <input v-model.number="max" type="number" min="1" max="10" :class="FIELD" class="!w-20 text-right tabular-nums" aria-label="Workers at once" data-testid="max-workers" @change="set({ max_workers: Math.min(10, Math.max(1, Math.round(max) || 1)) })" />
      </SettingsRow>
      <SettingsRow label="Workers may open pull requests" hint="Off: workers commit on their branch and the manager reviews first.">
        <input type="checkbox" class="switch" :checked="bot.settings.workers_open_prs" aria-label="Workers may open pull requests" data-testid="workers-open-prs" @change="set({ workers_open_prs: ($event.target as HTMLInputElement).checked })" />
      </SettingsRow>
      </template>
    </div>
    <p v-if="error" class="mt-2 text-[13px] text-destructive">{{ error }}</p>
  </div>
</template>
