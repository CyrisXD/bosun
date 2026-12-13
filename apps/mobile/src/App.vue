<script setup lang="ts">
// Three tabs at the thumb (Home, Usage, Settings) with screens pushed over them, and a banner
// for a card that arrives while the owner is somewhere else in the app.
import { ChartNoAxesColumn, House, Settings } from 'lucide-vue-next'
import { ImageViewer, setImageActions } from '@bosun/ui'
import { computed } from 'vue'
import ChatScreen from './screens/ChatScreen.vue'
import DiffScreen from './screens/DiffScreen.vue'
import HomeScreen from './screens/HomeScreen.vue'
import PairScreen from './screens/PairScreen.vue'
import ProjectScreen from './screens/ProjectScreen.vue'
import SettingsScreen from './screens/SettingsScreen.vue'
import TerminalScreen from './screens/TerminalScreen.vue'
import UsageScreen from './screens/UsageScreen.vue'
import { type Tab, app, hostOf, needs, openChat } from './store'

// The picture viewer's Share: the system sheet, with the picture as a file.
setImageActions({
  share: async (p) => {
    const blob = await (await fetch(p.url)).blob()
    const file = new File([blob], `${(p.alt || 'picture').slice(0, 60)}.${blob.type.split('/')[1] || 'png'}`, { type: blob.type })
    if (navigator.canShare?.({ files: [file] })) await navigator.share({ files: [file] }).catch(() => {})
  },
})

const TABS: { id: Tab; label: string; icon: typeof House }[] = [
  { id: 'home', label: 'Home', icon: House },
  { id: 'usage', label: 'Usage', icon: ChartNoAxesColumn },
  { id: 'settings', label: 'Settings', icon: Settings },
]
const waiting = computed(() => needs.value.length)

function openBanner(): void {
  const b = app.banner
  if (!b) return
  app.banner = null
  const host = hostOf(b.host)
  if (!host) return
  const group = host.groups.find((g) => g.id === b.card.chat_id)
  void openChat(host, group ? { group } : { bot: host.bots.find((x) => x.id === b.card.bot_id) })
}
</script>

<template>
  <div v-if="app.ready" class="relative h-full overflow-hidden" data-ready="1" :data-screen="app.stack[app.stack.length - 1]?.name ?? app.tab">
    <PairScreen v-if="!app.hosts.length" />
    <template v-else>
      <div class="flex h-full flex-col">
        <main class="min-h-0 flex-1">
          <HomeScreen v-show="app.tab === 'home'" />
          <UsageScreen v-if="app.tab === 'usage'" />
          <SettingsScreen v-if="app.tab === 'settings'" />
        </main>
        <nav class="safe-bottom shrink-0 border-t border-border bg-background" aria-label="Sections">
          <div class="flex h-[52px]">
            <button
              v-for="t in TABS" :key="t.id" type="button" class="relative flex flex-1 flex-col items-center justify-center gap-0.5 text-[11px]"
              :class="app.tab === t.id ? 'text-foreground' : 'text-faint-foreground'" :aria-current="app.tab === t.id ? 'page' : undefined" :data-testid="`tab-${t.id}`" @click="app.tab = t.id">
              <component :is="t.icon" :size="22" :stroke-width="app.tab === t.id ? 2 : 1.75" />
              {{ t.label }}
              <span
                v-if="t.id === 'home' && waiting" class="absolute top-1.5 left-1/2 ml-2 grid h-[18px] min-w-[18px] place-items-center rounded-full bg-warning px-1 text-[11px] font-medium text-black"
                data-testid="badge">{{ waiting }}</span>
            </button>
          </div>
        </nav>
      </div>
      <!-- Pushed screens cover the tabs. Each stays mounted under the one above it, so going back is instant. -->
      <div v-for="(s, i) in app.stack" v-show="i === app.stack.length - 1" :key="`${i}:${s.name}`" class="absolute inset-0 z-10 bg-background">
        <ChatScreen v-if="s.name === 'chat'" :screen="s" />
        <ProjectScreen v-else-if="s.name === 'project'" :screen="s" />
        <DiffScreen v-else-if="s.name === 'diff'" :screen="s" />
        <TerminalScreen v-else-if="s.name === 'terminal'" :screen="s" />
        <PairScreen v-else />
      </div>
    </template>
    <button
      v-if="app.banner" type="button" class="safe-top absolute inset-x-0 top-0 z-30 px-3 text-left" data-testid="banner" @click="openBanner">
      <span class="mt-2 flex items-center gap-3 rounded-2xl border border-border bg-popover px-4 py-3 shadow-lg">
        <i class="size-2 shrink-0 rounded-full bg-warning" />
        <span class="min-w-0 flex-1">
          <span class="block truncate font-medium">{{ app.banner.who }} needs you</span>
          <span class="block truncate text-[14px] text-muted-foreground">{{ app.banner.text }}</span>
        </span>
      </span>
    </button>
    <ImageViewer />
  </div>
</template>
