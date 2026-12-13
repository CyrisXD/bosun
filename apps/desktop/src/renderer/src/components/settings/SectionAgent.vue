<script setup lang="ts">
// The coding agent behind the bot: which one, its model and effort, and whose account pays.
import type { Bot } from '@bosun/client'
import { computed } from 'vue'
import { LIST, useBotEdit } from '../../lib/botEdit'
import type { HostConn } from '../../store'
import RunPicker from '../RunPicker.vue'
import SettingsRow from '../SettingsRow.vue'

const props = defineProps<{ host: HostConn; bot: Bot }>()
const { error, update, set } = useBotEdit(props)

function saveRun(p: { harness: string; account: string; model: string; effort: string }): void {
  const same = p.harness === props.bot.harness && p.account === (props.bot.account ?? '') && p.model === (props.bot.model ?? '') && p.effort === props.bot.settings.effort
  if (!same) void update({ harness: p.harness, account: p.account, model: p.model, settings: { ...props.bot.settings, effort: p.effort } })
}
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
      <SettingsRow label="Runs on" hint="The agent, the account it runs on, the model and how hard it thinks." stacked>
        <div class="@container -ml-2 w-full"><RunPicker :host="host" :bot="bot" side="bottom" testid="bot-run" @save="saveRun" /></div>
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
