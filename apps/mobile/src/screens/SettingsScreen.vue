<script setup lang="ts">
// Settings: the hosts this phone knows, the theme and how bot faces look.
import { UiButton, faceLook, setFaceLook } from '@bosun/ui'
import { Plus } from 'lucide-vue-next'
import { ref } from 'vue'
import { type Host, app, forgetHost, push, setTheme } from '../store'

const removing = ref('')
const STATE: Record<string, string> = { open: 'Online', connecting: 'Connecting…', closed: 'Not reachable', unauthorized: 'Access was revoked there' }
const address = (h: Host): string => h.url.replace(/^ws:\/\//, '').replace(/\/rpc$/, '')
async function remove(h: Host): Promise<void> {
  if (removing.value !== h.key) {
    removing.value = h.key
    return
  }
  removing.value = ''
  await forgetHost(h.key)
}
</script>

<template>
  <div class="scroll h-full overflow-y-auto" data-testid="settings">
    <header class="safe-top px-4"><h1 class="pt-3 pb-1 text-[28px] leading-[34px] font-medium">Settings</h1></header>
    <section class="pt-3">
      <h2 class="px-4 pb-1 text-[13px] text-muted-foreground">Hosts</h2>
      <div v-for="h in app.hosts" :key="h.key" class="flex min-h-[60px] items-center gap-3 border-b border-border px-4 py-2" data-testid="host-row" :data-host="h.info?.name" :data-state="h.state">
        <i class="size-2 shrink-0 rounded-full" :class="h.state === 'open' ? 'bg-success' : h.state === 'connecting' ? 'bg-faint-foreground' : 'bg-warning'" />
        <span class="min-w-0 flex-1">
          <span class="block truncate font-medium">{{ h.info?.name ?? address(h) }}</span>
          <span class="selectable block truncate text-[14px] text-muted-foreground">{{ STATE[h.state] }} · {{ address(h) }}</span>
        </span>
        <UiButton :variant="removing === h.key ? 'destructive' : 'ghost'" class="!h-11 shrink-0 !text-[15px]" data-testid="host-remove" @click="remove(h)">{{ removing === h.key ? 'Remove host' : 'Remove' }}</UiButton>
      </div>
      <button type="button" class="press flex h-12 w-full items-center gap-3 px-4 text-left" data-testid="host-add" @click="push({ name: 'pair' })">
        <Plus :size="18" :stroke-width="1.75" class="text-muted-foreground" />Add a host
      </button>
      <p v-if="app.unsaved" class="px-4 pt-1 text-[14px] leading-[19px] text-destructive" data-testid="hosts-unsaved">This phone could not save its hosts in the Keychain. They will be gone when the app restarts.</p>
      <p class="px-4 pt-1 text-[13px] leading-[18px] text-faint-foreground">Removing a host hands this phone's access back. Bots and data on the host stay as they are.</p>
    </section>
    <section class="pt-6">
      <h2 class="px-4 pb-1 text-[13px] text-muted-foreground">Theme</h2>
      <div class="mx-4 flex gap-1 rounded-xl bg-secondary p-1" role="radiogroup" aria-label="Theme">
        <button
          v-for="t in ['dark', 'light'] as const" :key="t" type="button" role="radio" :aria-checked="app.theme === t" class="h-10 flex-1 rounded-lg text-[15px] capitalize"
          :class="app.theme === t ? 'bg-background font-medium shadow-sm' : 'text-muted-foreground'" :data-testid="`theme-${t}`" @click="setTheme(t)">
          {{ t }}
        </button>
      </div>
    </section>
    <section class="pt-6">
      <h2 class="px-4 pb-1 text-[13px] text-muted-foreground">Bot faces</h2>
      <div class="mx-4 flex gap-1 rounded-xl bg-secondary p-1" role="radiogroup" aria-label="Bot faces">
        <button
          v-for="l in ['classic', 'glass'] as const" :key="l" type="button" role="radio" :aria-checked="faceLook === l" class="h-10 flex-1 rounded-lg text-[15px] capitalize"
          :class="faceLook === l ? 'bg-background font-medium shadow-sm' : 'text-muted-foreground'" :data-testid="`face-${l}`" @click="setFaceLook(l)">
          {{ l }}
        </button>
      </div>
    </section>
    <p class="px-4 pt-8 pb-8 text-[13px] text-faint-foreground">Bosun for iPhone, trial build. Notifications only show while the app is open.</p>
  </div>
</template>
