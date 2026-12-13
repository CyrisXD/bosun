<script setup lang="ts">
// The app's own settings, as a page over the whole window: tabs on the left, the open one beside
// them. A bot's or a project's settings are not here; they are the Settings tab of the right panel.
import { UiButton } from '@bosun/ui'
import { ArrowLeft, BookOpen, KeyRound, Palette, Plug, Server, Settings2, Wrench, WalletCards } from 'lucide-vue-next'
import { DialogContent, DialogPortal, DialogRoot, DialogTitle } from 'reka-ui'
import { type Component, computed, ref } from 'vue'
import { app, restartDemo, selectedHost, setConfirmClear, setDemo, setShowTools, setTheme } from '../store'
import { LIST } from '../lib/botEdit'
import AccountsSettings from './AccountsSettings.vue'
import HostsSettings from './HostsSettings.vue'
import LibraryPage from './library/LibraryPage.vue'
import SettingsRow from './SettingsRow.vue'
import Segmented from './settings/Segmented.vue'
import SettingsGroup from './settings/SettingsGroup.vue'
import VaultSettings from './VaultSettings.vue'

/** The daemon keeps it: the open chat's host, or this Mac's. */
const confirmClear = computed(() => (selectedHost.value ?? app.hosts.find((h) => h.local))?.settings?.confirm_clear_chat !== false)
const TABS: { id: string; label: string; icon: Component }[] = [
  { id: 'general', label: 'General', icon: Settings2 },
  { id: 'appearance', label: 'Appearance', icon: Palette },
  { id: 'hosts', label: 'Hosts', icon: Server },
  { id: 'vault', label: 'Vault', icon: KeyRound },
  { id: 'accounts', label: 'Accounts', icon: WalletCards },
  { id: 'skills', label: 'Skills', icon: BookOpen },
  { id: 'mcp', label: 'MCP servers', icon: Plug },
  { id: 'tools', label: 'Tools', icon: Wrench },
]
/** The Library pages, which are wider: a list with the open item beside it. */
const LIBRARY: Record<string, 'skill' | 'mcp' | 'tool'> = { skills: 'skill', mcp: 'mcp', tools: 'tool' }
const open = computed(() => TABS.find((t) => t.id === app.settingsTab) ?? TABS[0]!)
const service = ref('')

async function install(): Promise<void> {
  const r = await window.bosunShell.installService()
  service.value = 'error' in r ? r.error : 'Installed. Bosun now starts when you log in.'
}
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
            <div class="@container mx-auto w-full px-8 pt-2 pb-16" :class="LIBRARY[open.id] ? 'max-w-[1100px]' : 'max-w-2xl'" role="tabpanel" :aria-label="open.label">
              <h2 class="pb-5 text-[17px] leading-6 font-medium" data-testid="app-settings-title">{{ open.label }}</h2>
              <SettingsGroup v-if="open.id === 'general'">
                <div :class="LIST">
                  <SettingsRow label="Show tool steps in chat" hint="One folded line per reply, like 4 tools · 12s.">
                    <input type="checkbox" class="switch" :checked="app.showTools" aria-label="Show tool steps in chat" data-testid="show-tools" @change="setShowTools(($event.target as HTMLInputElement).checked)" />
                  </SettingsRow>
                  <SettingsRow label="Ask before clearing a chat" hint="Clear chat saves what matters to the bot's memory, then starts fresh.">
                    <input
                      type="checkbox" class="switch" :checked="confirmClear" aria-label="Ask before clearing a chat" data-testid="confirm-clear"
                      @change="setConfirmClear(($event.target as HTMLInputElement).checked)" />
                  </SettingsRow>
                  <SettingsRow label="Start Bosun at login" :hint="service || undefined">
                    <UiButton size="sm" @click="install">Install</UiButton>
                  </SettingsRow>
                  <SettingsRow label="Demo mode" hint="Show sample projects, bots and chats instead of yours. Your own data is not touched.">
                    <input type="checkbox" class="switch" :checked="app.demo" :disabled="app.demoSwitching" aria-label="Demo mode" data-testid="demo-mode" @change="setDemo(($event.target as HTMLInputElement).checked)" />
                  </SettingsRow>
                  <SettingsRow v-if="app.demo" label="Start the demo over">
                    <UiButton size="sm" :disabled="app.demoSwitching" data-testid="demo-restart" @click="restartDemo">Start over</UiButton>
                  </SettingsRow>
                  <SettingsRow label="Usage and cost" hint="What every bot and project has spent.">
                    <UiButton size="sm" data-testid="settings-open-usage" @click="((app.settingsOpen = false), (app.usageOpen = true))">Open</UiButton>
                  </SettingsRow>
                </div>
              </SettingsGroup>
              <SettingsGroup v-else-if="open.id === 'appearance'">
                <div :class="LIST">
                  <SettingsRow label="Theme">
                    <Segmented
                      :model-value="app.theme" label="Theme" :options="(['dark', 'light'] as const).map((t) => ({ value: t, label: t === 'dark' ? 'Dark' : 'Light', attrs: { 'data-theme-choice': t } }))"
                      @update:model-value="setTheme" />
                  </SettingsRow>
                </div>
              </SettingsGroup>
              <HostsSettings v-else-if="open.id === 'hosts'" />
              <VaultSettings v-else-if="open.id === 'vault'" />
              <LibraryPage v-else-if="LIBRARY[open.id]" :kind="LIBRARY[open.id]!" />
              <AccountsSettings v-else />
            </div>
          </div>
        </main>
      </DialogContent>
    </DialogPortal>
  </DialogRoot>
</template>
