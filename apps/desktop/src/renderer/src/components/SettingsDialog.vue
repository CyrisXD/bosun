<script setup lang="ts">
import { UiButton } from '@bosun/ui'
import { ref } from 'vue'
import { app, setShowTools, setTheme } from '../store'
import AccountsSettings from './AccountsSettings.vue'
import HostsSettings from './HostsSettings.vue'
import ModalShell from './ModalShell.vue'
import VaultSettings from './VaultSettings.vue'

const service = ref('')

async function install(): Promise<void> {
  const r = await window.bosunShell.installService()
  service.value = 'error' in r ? r.error : 'Installed. Bosun now starts when you log in.'
}
</script>

<template>
  <ModalShell v-model:open="app.settingsOpen" title="Settings" width="520px" top="8%" max-height="86vh">
    <div class="scroll max-h-[86vh] overflow-y-auto p-6" data-testid="settings">
      <h2 class="mb-4 text-[17px] leading-6 font-medium">Settings</h2>
      <div class="divide-y divide-border rounded-xl border border-border">
        <div class="flex h-[52px] items-center px-4">
          <span>Theme</span>
          <div class="ml-auto flex rounded-lg bg-secondary p-0.5" role="radiogroup" aria-label="Theme">
            <button
              v-for="t in ['dark', 'light'] as const" :key="t" type="button" role="radio" :aria-checked="app.theme === t" :data-theme-choice="t"
              class="h-7 rounded-md px-3 text-[13px] capitalize" :class="app.theme === t ? 'bg-popover text-foreground' : 'text-muted-foreground'" @click="setTheme(t)">
              {{ t }}
            </button>
          </div>
        </div>
        <label class="flex h-[52px] items-center px-4">
          <span>Show tool steps in chat</span>
          <input type="checkbox" class="ml-auto size-4 accent-[var(--foreground)]" :checked="app.showTools" data-testid="show-tools" @change="setShowTools(($event.target as HTMLInputElement).checked)" />
        </label>
        <div class="flex min-h-[52px] items-center gap-3 px-4 py-2">
          <div class="min-w-0">
            <div>Start Bosun at login</div>
            <div v-if="service" class="text-[13px] leading-[18px] text-muted-foreground">{{ service }}</div>
          </div>
          <UiButton class="ml-auto" size="sm" @click="install">Install</UiButton>
        </div>
        <div class="flex h-[52px] items-center px-4">
          <span>Usage and cost</span>
          <UiButton class="ml-auto" size="sm" data-testid="settings-open-usage" @click="((app.settingsOpen = false), (app.usageOpen = true))">Open</UiButton>
        </div>
        <slot name="rows" />
      </div>
      <HostsSettings />
      <VaultSettings />
      <AccountsSettings />
      <slot />
    </div>
  </ModalShell>
</template>
