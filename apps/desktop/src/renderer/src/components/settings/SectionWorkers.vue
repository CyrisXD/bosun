<script setup lang="ts">
// How a project manager's workers are started.
import type { Bot } from '@bosun/client'
import { ref, watch } from 'vue'
import { FIELD, LIST, useBotEdit } from '../../lib/botEdit'
import type { HostConn } from '../../store'
import ModelPicker from '../ModelPicker.vue'
import SettingsRow from '../SettingsRow.vue'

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
</script>

<template>
  <div>
    <div :class="LIST">
      <SettingsRow label="Worker agent" hint="The coding agent new workers run.">
        <select :class="FIELD" :value="bot.settings.worker_harness" aria-label="Worker agent" data-testid="worker-harness" @change="set({ worker_harness: ($event.target as HTMLSelectElement).value })">
          <option value="">Same as the manager ({{ bot.harness }})</option>
          <option v-for="h in host.harnesses" :key="h" :value="h">{{ h }}</option>
        </select>
      </SettingsRow>
      <SettingsRow label="Worker model">
        <div class="flex w-full max-w-[280px]"><ModelPicker v-model="model" :host="host" :harness="bot.settings.worker_harness || bot.harness" label="Worker model" testid="worker-model" @change="(m) => set({ worker_model: m })" /></div>
      </SettingsRow>
      <SettingsRow label="Workers at once" hint="The manager waits when this many are running.">
        <input v-model.number="max" type="number" min="1" max="10" :class="FIELD" class="!w-20 text-right tabular-nums" aria-label="Workers at once" data-testid="max-workers" @change="set({ max_workers: Math.min(10, Math.max(1, Math.round(max) || 1)) })" />
      </SettingsRow>
      <SettingsRow label="Workers may open pull requests" hint="Off: workers commit on their branch and the manager reviews first.">
        <input type="checkbox" class="size-4 accent-[var(--foreground)]" :checked="bot.settings.workers_open_prs" aria-label="Workers may open pull requests" data-testid="workers-open-prs" @change="set({ workers_open_prs: ($event.target as HTMLInputElement).checked })" />
      </SettingsRow>
    </div>
    <p v-if="error" class="mt-2 text-[13px] text-destructive">{{ error }}</p>
  </div>
</template>
