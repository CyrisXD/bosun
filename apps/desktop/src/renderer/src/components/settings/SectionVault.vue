<script setup lang="ts">
// Which vault entries the bot may ask for. It still asks before every use.
import type { Bot } from '@bosun/client'
import { computed } from 'vue'
import { LIST, useBotEdit } from '../../lib/botEdit'
import { type HostConn, app } from '../../store'
import SettingsRow from '../SettingsRow.vue'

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
    <p class="pb-2 text-[13px] leading-[18px] text-muted-foreground">
      The vault keeps keys, logins and cookies. A bot never sees a value: it asks, you approve, and Bosun uses it only on the site it belongs to.
    </p>
    <div :class="LIST">
      <SettingsRow label="This bot may ask for">
        <div class="flex rounded-lg bg-secondary p-0.5" role="radiogroup" aria-label="Vault access">
          <button type="button" role="radio" :aria-checked="allow === null" data-testid="vault-any" class="h-7 rounded-md px-3 text-[13px]" :class="allow === null ? 'bg-popover text-foreground' : 'text-muted-foreground'" @click="set({ vault_allow: null })">Any entry</button>
          <button type="button" role="radio" :aria-checked="allow !== null" data-testid="vault-some" class="h-7 rounded-md px-3 text-[13px]" :class="allow !== null ? 'bg-popover text-foreground' : 'text-muted-foreground'" @click="allow === null && set({ vault_allow: [] })">Only these</button>
        </div>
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
    <p v-if="!host.vault.length" class="pt-2 text-[13px] text-muted-foreground">
      The vault is empty. <button type="button" class="underline underline-offset-2 hover:text-foreground" @click="((app.settingsTab = 'vault'), (app.settingsOpen = true))">Add entries in Settings.</button>
    </p>
    <p v-if="error" class="mt-2 text-[13px] text-destructive">{{ error }}</p>
  </div>
</template>
