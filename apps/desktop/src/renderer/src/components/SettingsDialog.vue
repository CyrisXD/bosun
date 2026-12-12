<script setup lang="ts">
// The app's own settings, as a page over the whole window: tabs on the left, the open one beside
// them. A bot's or a project's settings are not here; they are the Settings tab of the right panel.
import { UiButton } from '@bosun/ui'
import { ArrowLeft, KeyRound, Palette, Server, Settings2, WalletCards } from 'lucide-vue-next'
import { DialogContent, DialogPortal, DialogRoot, DialogTitle } from 'reka-ui'
import { type Component, computed, ref } from 'vue'
import { app, restartDemo, setDemo, setShowTools, setTheme } from '../store'
import AccountsSettings from './AccountsSettings.vue'
import HostsSettings from './HostsSettings.vue'
import VaultSettings from './VaultSettings.vue'

const TABS: { id: string; label: string; icon: Component }[] = [
  { id: 'general', label: 'General', icon: Settings2 },
  { id: 'appearance', label: 'Appearance', icon: Palette },
  { id: 'hosts', label: 'Hosts', icon: Server },
  { id: 'vault', label: 'Vault', icon: KeyRound },
  { id: 'accounts', label: 'Accounts', icon: WalletCards },
]
const open = computed(() => TABS.find((t) => t.id === app.settingsTab) ?? TABS[0]!)
const service = ref('')

async function install(): Promise<void> {
  const r = await window.bosunShell.installService()
  service.value = 'error' in r ? r.error : 'Installed. Bosun now starts when you log in.'
}
const ROWS = 'divide-y divide-border rounded-xl border border-border'
</script>

<template>
  <DialogRoot v-model:open="app.settingsOpen">
    <DialogPortal>
      <DialogContent :aria-describedby="undefined" class="no-drag fixed inset-0 z-40 flex bg-background outline-none" data-testid="settings" :data-tab="open.id">
        <DialogTitle class="sr-only">Settings</DialogTitle>
        <aside class="flex w-[232px] shrink-0 flex-col border-r border-border bg-sidebar">
          <div class="drag h-11 shrink-0" />
          <div class="px-3">
            <button type="button" class="flex h-8 items-center gap-2 rounded-lg px-2 text-[13px] text-muted-foreground hover:bg-accent hover:text-foreground" data-testid="settings-close" @click="app.settingsOpen = false">
              <ArrowLeft :size="14" :stroke-width="1.75" />Back
            </button>
            <h2 class="px-2 pt-3 pb-2 text-[17px] leading-6 font-medium">Settings</h2>
          </div>
          <nav class="scroll min-h-0 flex-1 px-3 pb-4" role="tablist" aria-label="Settings" aria-orientation="vertical" data-testid="app-settings-nav">
            <button
              v-for="t in TABS" :key="t.id" type="button" role="tab" :aria-selected="open.id === t.id" :data-settings-tab="t.id"
              class="flex h-8 w-full items-center gap-2.5 rounded-lg px-2 text-left" :class="open.id === t.id ? 'bg-accent text-foreground' : 'text-muted-foreground hover:bg-secondary hover:text-foreground'"
              @click="app.settingsTab = t.id">
              <component :is="t.icon" :size="15" :stroke-width="1.75" class="shrink-0" />{{ t.label }}
            </button>
          </nav>
        </aside>
        <main class="flex min-w-0 flex-1 flex-col">
          <div class="drag h-11 shrink-0" />
          <div class="scroll min-h-0 flex-1">
            <div class="mx-auto w-full max-w-2xl px-8 pb-16 [&>section]:mt-0" role="tabpanel" :aria-label="open.label">
              <template v-if="open.id === 'general'">
                <h3 class="mb-3 font-medium">General</h3>
                <div :class="ROWS">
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
                  <label class="flex min-h-[52px] items-center gap-3 px-4 py-2">
                    <div class="min-w-0">
                      <div>Demo mode</div>
                      <div class="text-[13px] leading-[18px] text-muted-foreground">Show sample projects, bots and chats instead of yours. Your own data is not touched.</div>
                    </div>
                    <input type="checkbox" class="ml-auto size-4 shrink-0 accent-[var(--foreground)]" :checked="app.demo" :disabled="app.demoSwitching" data-testid="demo-mode" @change="setDemo(($event.target as HTMLInputElement).checked)" />
                  </label>
                  <div v-if="app.demo" class="flex h-[52px] items-center px-4">
                    <span>Start the demo over</span>
                    <UiButton class="ml-auto" size="sm" :disabled="app.demoSwitching" data-testid="demo-restart" @click="restartDemo">Start over</UiButton>
                  </div>
                  <div class="flex h-[52px] items-center px-4">
                    <span>Usage and cost</span>
                    <UiButton class="ml-auto" size="sm" data-testid="settings-open-usage" @click="((app.settingsOpen = false), (app.usageOpen = true))">Open</UiButton>
                  </div>
                </div>
              </template>
              <template v-else-if="open.id === 'appearance'">
                <h3 class="mb-3 font-medium">Appearance</h3>
                <div :class="ROWS">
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
                </div>
              </template>
              <HostsSettings v-else-if="open.id === 'hosts'" />
              <VaultSettings v-else-if="open.id === 'vault'" />
              <AccountsSettings v-else />
            </div>
          </div>
        </main>
      </DialogContent>
    </DialogPortal>
  </DialogRoot>
</template>
