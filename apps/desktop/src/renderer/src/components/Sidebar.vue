<script setup lang="ts">
import { BotFace, faceForStatus } from '@bosun/ui'
import { Monitor, Plus, Search, Settings } from 'lucide-vue-next'
import { computed, ref } from 'vue'
import { shortTime } from '../lib/time'
import { RUNNING, app, openWorker, selectBot, selectGroup } from '../store'

const filter = ref('')
const groups = computed(() => {
  const q = filter.value.trim().toLowerCase()
  return app.hosts.map((host) => ({
    host,
    bots: host.bots
      .filter((b) => !q || b.name.toLowerCase().includes(q))
      .slice()
      .sort((a, b) => (b.last_message_at ?? b.created_at) - (a.last_message_at ?? a.created_at)),
    chats: host.groups.filter((c) => !q || c.name.toLowerCase().includes(q)),
  }))
})
const total = computed(() => app.hosts.reduce((n, h) => n + h.bots.length, 0))
</script>

<template>
  <aside class="flex w-[272px] shrink-0 flex-col border-r border-border bg-sidebar">
    <div class="drag h-11 shrink-0" />
    <div class="flex items-center gap-1.5 px-3 pb-2">
      <label class="flex h-8 min-w-0 flex-1 items-center gap-2 rounded-lg bg-secondary px-2.5 text-muted-foreground focus-within:text-foreground">
        <Search :size="14" :stroke-width="1.75" />
        <input v-model="filter" placeholder="Search" aria-label="Search bots" class="selectable min-w-0 flex-1 bg-transparent outline-none placeholder:text-faint-foreground" />
      </label>
      <button type="button" data-testid="new-bot" class="grid size-8 shrink-0 place-items-center rounded-lg text-muted-foreground hover:bg-accent hover:text-foreground" aria-label="New bot" @click="app.createOpen = true">
        <Plus :size="16" :stroke-width="1.75" />
      </button>
    </div>
    <nav class="scroll min-h-0 flex-1 px-2 pb-2" aria-label="Bots">
      <section v-for="g in groups" :key="g.host.key" :data-host="g.host.info?.tag">
        <!-- The host label says where these bots live; the dot says whether we can reach it. -->
        <div v-if="g.bots.length || g.chats.length || app.hosts.length > 1" class="flex h-7 items-center gap-1.5 px-2 text-xs text-faint-foreground" data-testid="host-label">
          <span>{{ g.host.info?.tag ?? g.host.key }}</span>
          <i class="size-1.5 rounded-full" :class="g.host.state === 'open' ? 'bg-success' : 'bg-faint-foreground'" :title="g.host.state === 'open' ? 'Online' : 'Offline'" />
        </div>
        <template v-for="b in g.bots" :key="b.id">
        <button
          type="button" data-testid="bot-row" :data-bot="b.name"
          class="flex h-[52px] w-full items-center gap-2.5 rounded-xl px-2 text-left"
          :class="app.sel?.host === g.host.key && app.sel.botId === b.id ? 'bg-accent' : 'hover:bg-secondary'"
          @click="selectBot(g.host.key, b.id)"
        >
          <BotFace :state="faceForStatus(b.status)" :color="b.colour" :size="36" />
          <span class="min-w-0 flex-1">
            <span class="flex items-baseline gap-2">
              <span class="truncate font-medium">{{ b.name }}</span>
              <span class="ml-auto shrink-0 text-xs text-faint-foreground">{{ shortTime(b.last_message_at) }}</span>
            </span>
            <span class="block truncate text-[13px] leading-[18px] text-muted-foreground">
              {{ b.status === 'waiting' ? 'Needs you' : b.last_message || 'No messages yet' }}
            </span>
          </span>
        </button>
          <!-- Running workers sit under their bot. -->
          <button
            v-for="w in g.host.workers.filter((x) => x.bot_id === b.id && RUNNING.includes(x.status))" :key="w.id" type="button" data-testid="worker-row"
            class="flex h-7 w-full items-center gap-2 rounded-lg pr-2 pl-[54px] text-left text-[13px] text-muted-foreground hover:bg-secondary hover:text-foreground"
            @click="selectBot(g.host.key, b.id).then(() => openWorker(w.id))">
            <i class="size-1.5 shrink-0 rounded-full" :class="w.status === 'waiting' ? 'bg-warning' : 'bg-success'" />
            <span class="truncate">{{ w.name }}</span>
          </button>
        </template>
        <!-- Group chats: the faces of the first members, stacked. -->
        <button
          v-for="c in g.chats" :key="c.id" type="button" data-testid="group-row" :data-group="c.name"
          class="flex h-[52px] w-full items-center gap-2.5 rounded-xl px-2 text-left"
          :class="app.sel?.host === g.host.key && app.sel.groupId === c.id ? 'bg-accent' : 'hover:bg-secondary'"
          @click="selectGroup(g.host.key, c.id)"
        >
          <span class="relative size-9 shrink-0">
            <BotFace
              v-for="(b, n) in g.host.bots.filter((x) => c.bot_ids.includes(x.id)).slice(0, 2)" :key="b.id" state="idle" still :color="b.colour" :size="24"
              class="absolute" :class="n ? 'right-0 bottom-0' : 'top-0 left-0'" />
          </span>
          <span class="min-w-0 flex-1">
            <span class="flex items-baseline gap-2">
              <span class="truncate font-medium">{{ c.name }}</span>
              <span class="ml-auto shrink-0 text-xs text-faint-foreground">{{ shortTime(c.last_message_at) }}</span>
            </span>
            <span class="block truncate text-[13px] leading-[18px] text-muted-foreground">{{ c.last_message || `${c.bot_ids.length} bots` }}</span>
          </span>
        </button>
      </section>
      <p v-if="total && !groups.some((g) => g.bots.length || g.chats.length)" class="px-2 py-3 text-[13px] text-muted-foreground">No bots match.</p>
    </nav>
    <div class="flex h-11 shrink-0 items-center px-3">
      <button type="button" data-testid="open-settings" class="grid size-8 place-items-center rounded-lg text-muted-foreground hover:bg-accent hover:text-foreground" aria-label="Settings" @click="app.settingsOpen = true">
        <Settings :size="16" :stroke-width="1.75" />
      </button>
      <button type="button" data-testid="open-computers" class="grid size-8 place-items-center rounded-lg text-muted-foreground hover:bg-accent hover:text-foreground" aria-label="Computers" title="Computers" @click="app.computers = {}">
        <Monitor :size="16" :stroke-width="1.75" />
      </button>
    </div>
  </aside>
</template>
