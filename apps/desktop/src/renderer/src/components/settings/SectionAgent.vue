<script setup lang="ts">
// The coding agent behind the bot: which one, its model and effort, and whose account pays.
import type { Bot } from '@bosun/client'
import { computed, ref, watch } from 'vue'
import { FIELD, LIST, useBotEdit } from '../../lib/botEdit'
import type { HostConn } from '../../store'
import ModelPicker from '../ModelPicker.vue'
import SettingsRow from '../SettingsRow.vue'

const props = defineProps<{ host: HostConn; bot: Bot }>()
const { error, update, set } = useBotEdit(props)
// A model name belongs to its agent, so a new agent starts on its own default (the message box does the same).
const model = ref('')
watch(() => [props.bot.id, props.bot.model], () => (model.value = props.bot.model ?? ''), { immediate: true })

const EFFORTS = [
  { value: '', label: 'Default' },
  { value: 'low', label: 'Low' },
  { value: 'medium', label: 'Medium' },
  { value: 'high', label: 'High' },
]
const accounts = computed(() => props.host.accounts.filter((a) => a.harness === props.bot.harness))
const own = computed(() => accounts.value.find((a) => a.id === props.bot.account || a.name === props.bot.account))
const others = computed(() => accounts.value.filter((a) => a !== own.value))
const named = computed(() => props.bot.settings.fallback_accounts)

function toggleFallback(name: string, on: boolean): void {
  // Keep the accounts' own order.
  const next = others.value.map((a) => a.name).filter((n) => (n === name ? on : named.value.includes(n)))
  void set({ fallback_accounts: next })
}
</script>

<template>
  <div>
    <div :class="LIST">
      <SettingsRow label="Agent">
        <select :class="FIELD" :value="bot.harness" aria-label="Agent" data-testid="bot-harness" @change="update({ harness: ($event.target as HTMLSelectElement).value, model: '' })">
          <option v-for="h in host.harnesses" :key="h" :value="h">{{ h }}</option>
        </select>
      </SettingsRow>
      <SettingsRow label="Model">
        <div class="flex w-full max-w-[280px]"><ModelPicker v-model="model" :host="host" :harness="bot.harness" :provider="own?.provider" label="Model" testid="bot-model" @change="(m) => update({ model: m })" /></div>
      </SettingsRow>
      <SettingsRow label="Effort" hint="How hard the agent thinks before it answers.">
        <div class="flex rounded-lg bg-secondary p-0.5" role="radiogroup" aria-label="Effort">
          <button
            v-for="e in EFFORTS" :key="e.value" type="button" role="radio" :aria-checked="bot.settings.effort === e.value" :data-effort="e.value || 'default'"
            class="h-7 rounded-md px-3 text-[13px]" :class="bot.settings.effort === e.value ? 'bg-popover text-foreground' : 'text-muted-foreground'" @click="set({ effort: e.value })">
            {{ e.label }}
          </button>
        </div>
      </SettingsRow>
      <SettingsRow label="Account" :hint="accounts.length ? undefined : `No ${bot.harness} accounts added. The agent uses its own sign-in.`">
        <select v-if="accounts.length" :class="FIELD" :value="own?.id ?? ''" aria-label="Account" data-testid="bot-account" @change="update({ account: ($event.target as HTMLSelectElement).value })">
          <option value="">Default</option>
          <option v-for="a in accounts" :key="a.id" :value="a.id">{{ a.name }}</option>
        </select>
      </SettingsRow>
      <SettingsRow v-if="others.length" label="Fallback accounts" hint="Used in this order when the account hits a limit. None ticked: all of them." stacked>
        <label v-for="a in others" :key="a.id" class="flex h-7 items-center gap-2.5">
          <input type="checkbox" class="size-4 accent-[var(--foreground)]" :checked="named.includes(a.name)" data-testid="fallback-account" :data-account="a.name" @change="toggleFallback(a.name, ($event.target as HTMLInputElement).checked)" />
          {{ a.name }}
        </label>
      </SettingsRow>
    </div>
    <p v-if="error" class="mt-2 text-[13px] text-destructive">{{ error }}</p>
  </div>
</template>
