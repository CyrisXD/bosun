<script setup lang="ts">
// Which vault entries the bot may ask for. It still asks before every use.
import type { Bot } from '@bosun/client'
import { computed } from 'vue'
import { EMPTY, LIST, useBotEdit } from '../../lib/botEdit'
import { type HostConn, app } from '../../store'
import SettingsRow from '../SettingsRow.vue'
import Segmented from './Segmented.vue'
import SettingsGroup from './SettingsGroup.vue'

const props = defineProps<{ host: HostConn; bot: Bot }>()
const { error, set } = useBotEdit(props)
const allow = computed(() => props.bot.settings.vault_allow)
const KIND: Record<string, string> = { api_key: 'API key', login: 'Login', cookies: 'Cookies' }

function toggle(id: string, on: boolean): void {
  const have = allow.value ?? []
  void set({ vault_allow: on ? [...have, id] : have.filter((x) => x !== id) })
}
</script>

<template>
  <div>
    <SettingsGroup hint="The vault keeps keys, logins and cookies. A bot never sees a value: it asks, you approve, and Bosun uses it only on the site it belongs to.">
    <div :class="LIST">
      <SettingsRow label="This bot may ask for">
        <Segmented
          :model-value="allow === null ? 'any' : 'some'" label="Vault access"
          :options="[{ value: 'any', label: 'Any entry', attrs: { 'data-testid': 'vault-any' } }, { value: 'some', label: 'Only these', attrs: { 'data-testid': 'vault-some' } }]"
          @update:model-value="(v) => (v === 'any' ? set({ vault_allow: null }) : allow === null && set({ vault_allow: [] }))" />
      </SettingsRow>
      <template v-if="allow !== null">
        <label v-for="e in host.vault" :key="e.id" class="flex min-h-[52px] items-center gap-3 px-4 py-2" data-testid="vault-allow-row">
          <div class="min-w-0 flex-1">
            <div class="truncate">{{ e.name }}</div>
            <div class="truncate text-[13px] leading-[18px] text-muted-foreground">{{ KIND[e.kind] ?? e.kind }} · {{ e.origin }}</div>
          </div>
          <input type="checkbox" class="size-4 shrink-0 accent-[var(--foreground)]" :checked="allow.includes(e.id)" data-testid="vault-allow" :data-entry="e.name" @change="toggle(e.id, ($event.target as HTMLInputElement).checked)" />
        </label>
      </template>
    </div>
    <p v-if="!host.vault.length" :class="EMPTY" class="mt-2">
      <span>The vault is empty. <button type="button" class="underline decoration-input underline-offset-2 hover:text-foreground" @click="((app.settingsTab = 'vault'), (app.settingsOpen = true))">Add entries in Settings.</button></span>
    </p>
    </SettingsGroup>
    <p v-if="error" class="mt-2 text-[13px] text-destructive">{{ error }}</p>
  </div>
</template>
