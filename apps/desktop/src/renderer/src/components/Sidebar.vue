<script setup lang="ts">
// The left column: projects (each with its manager), bots, automations and groups, per host.
import type { Bot } from '@bosun/client'
import { BotFace, faceForStatus } from '@bosun/ui'
import { ChartNoAxesColumn, ChevronRight, Monitor, Plus, Search, Settings } from 'lucide-vue-next'
import { DropdownMenuContent, DropdownMenuItem, DropdownMenuPortal, DropdownMenuRoot, DropdownMenuTrigger } from 'reka-ui'
import { computed, ref } from 'vue'
import { shortTime, untilTime } from '@bosun/ui/lib/time'
import { RUNNING, app, openWorker, selectBot, selectGroup, toggleFolded } from '../store'

const filter = ref('')
const hosts = computed(() => {
  const q = filter.value.trim().toLowerCase()
  const match = (name: string): boolean => !q || name.toLowerCase().includes(q)
  const recent = (a: Bot, b: Bot): number => (b.last_message_at ?? b.created_at) - (a.last_message_at ?? a.created_at)
  return app.hosts.map((host) => {
    const projects = host.projects.flatMap((project) => {
      const pm = host.bots.find((b) => b.project_id === project.id)
      if (!pm || !(match(project.name) || match(pm.name))) return []
      return [{
        project,
        pm,
        needs: host.items.filter((i) => i.bot_id === pm.id && i.status === 'needs_you').length,
        workers: host.workers.filter((w) => w.bot_id === pm.id && RUNNING.includes(w.status)),
      }]
    })
    const loose = host.bots.filter((b) => !b.project_id && match(b.name)).sort(recent)
    const nextRun = (bot: Bot): number | null => {
      const times = host.routines.filter((r) => r.bot_id === bot.id && r.active && r.next_run_at).map((r) => r.next_run_at!)
      return times.length ? Math.min(...times) : null
    }
    return {
      host,
      projects,
      sections: [
        { label: 'Bots', bots: loose.filter((b) => b.kind !== 'automation').map((bot) => ({ bot, next: null as number | null })) },
        { label: 'Automations', bots: loose.filter((b) => b.kind === 'automation').map((bot) => ({ bot, next: nextRun(bot) })) },
      ].filter((s) => s.bots.length),
      chats: host.groups.filter((c) => match(c.name)),
    }
  })
})
const total = computed(() => app.hosts.reduce((n, h) => n + h.bots.length + h.groups.length, 0))
const shown = computed(() => hosts.value.reduce((n, h) => n + h.projects.length + h.sections.length + h.chats.length, 0))
const groupable = computed(() => app.hosts.some((h) => h.bots.length > 1))

const ROW = 'flex h-[52px] min-w-0 flex-1 items-center gap-2.5 rounded-xl px-2 text-left'
const LABEL = 'flex h-7 items-center px-2 text-xs text-faint-foreground'
const MENU_ITEM = 'flex h-8 cursor-default items-center rounded-lg px-2.5 outline-none data-[highlighted]:bg-accent'
</script>

<template>
  <aside class="flex w-[272px] shrink-0 flex-col border-r border-border bg-sidebar">
    <div class="drag h-11 shrink-0" />
    <div class="flex items-center gap-1.5 px-3 pb-2">
      <label class="flex h-8 min-w-0 flex-1 items-center gap-2 rounded-lg bg-secondary px-2.5 text-muted-foreground focus-within:text-foreground">
        <Search :size="14" :stroke-width="1.75" />
        <input v-model="filter" placeholder="Search" aria-label="Search projects and bots" class="selectable min-w-0 flex-1 bg-transparent outline-none placeholder:text-faint-foreground" />
      </label>
      <DropdownMenuRoot>
        <DropdownMenuTrigger data-testid="new-menu" class="grid size-8 shrink-0 place-items-center rounded-lg text-muted-foreground outline-none hover:bg-accent hover:text-foreground data-[state=open]:bg-accent" aria-label="New">
          <Plus :size="16" :stroke-width="1.75" />
        </DropdownMenuTrigger>
        <DropdownMenuPortal>
          <DropdownMenuContent align="end" :side-offset="4" class="no-drag z-50 w-44 rounded-xl border border-border bg-popover p-1 outline-none">
            <DropdownMenuItem :class="MENU_ITEM" data-testid="new-project" @select="app.projectOpen = true">New project</DropdownMenuItem>
            <DropdownMenuItem :class="MENU_ITEM" data-testid="new-bot" @select="app.createOpen = true">New bot</DropdownMenuItem>
            <DropdownMenuItem v-if="groupable" :class="MENU_ITEM" data-testid="new-group" @select="app.groupOpen = true">New group</DropdownMenuItem>
          </DropdownMenuContent>
        </DropdownMenuPortal>
      </DropdownMenuRoot>
    </div>
    <nav class="scroll min-h-0 flex-1 px-2 pb-2" aria-label="Projects and bots">
      <section v-for="h in hosts" :key="h.host.key" :data-host="h.host.info?.tag">
        <!-- With several hosts, a label says where these live; the dot says whether we can reach it. -->
        <div v-if="app.hosts.length > 1" class="flex h-7 items-center gap-1.5 px-2 text-xs font-medium text-muted-foreground" data-testid="host-label">
          <span>{{ h.host.info?.tag ?? h.host.key }}</span>
          <i class="size-1.5 rounded-full" :class="h.host.state === 'open' ? 'bg-success' : 'bg-faint-foreground'" :title="h.host.state === 'open' ? 'Online' : 'Offline'" />
        </div>

        <template v-if="h.projects.length">
          <h2 :class="LABEL">Projects</h2>
          <template v-for="p in h.projects" :key="p.project.id">
            <div class="flex items-center rounded-xl" :class="app.sel?.host === h.host.key && app.sel.botId === p.pm.id ? 'bg-accent' : 'hover:bg-secondary'">
              <button type="button" data-testid="project-row" :data-project="p.project.name" :data-bot="p.pm.name" :class="ROW" @click="selectBot(h.host.key, p.pm.id)">
                <BotFace :state="faceForStatus(p.pm.status)" :color="p.pm.colour" :size="36" />
                <span class="min-w-0 flex-1">
                  <span class="flex items-baseline gap-2">
                    <span class="truncate font-medium">{{ p.project.name }}</span>
                    <span v-if="p.needs" class="ml-auto shrink-0 rounded-full bg-warning/15 px-1.5 text-xs text-warning tabular-nums" data-testid="needs-badge" :title="`${p.needs} need you`">{{ p.needs }}</span>
                    <span v-else class="ml-auto shrink-0 text-xs text-faint-foreground">{{ shortTime(p.pm.last_message_at) }}</span>
                  </span>
                  <span class="block truncate text-[13px] leading-[18px] text-muted-foreground">
                    {{ p.pm.status === 'waiting' ? 'Needs you' : p.pm.last_message || 'No messages yet' }}
                  </span>
                </span>
              </button>
              <button
                v-if="p.workers.length" type="button" class="mr-1 grid size-6 shrink-0 place-items-center rounded-md text-muted-foreground hover:bg-accent hover:text-foreground"
                :aria-expanded="!app.folded.includes(p.project.id)" :aria-label="`Workers of ${p.project.name}`" data-testid="project-fold" @click="toggleFolded(p.project.id)">
                <ChevronRight :size="14" class="transition-transform duration-150" :class="!app.folded.includes(p.project.id) && 'rotate-90'" />
              </button>
            </div>
            <!-- Live workers sit under their project. -->
            <template v-if="!app.folded.includes(p.project.id)">
              <button
                v-for="w in p.workers" :key="w.id" type="button" data-testid="worker-row" :title="w.branch"
                class="flex h-7 w-full items-center gap-2 rounded-lg pr-2 pl-[54px] text-left text-[13px] text-muted-foreground hover:bg-secondary hover:text-foreground"
                @click="selectBot(h.host.key, p.pm.id).then(() => openWorker(w.id))">
                <i class="size-1.5 shrink-0 rounded-full" :class="w.status === 'waiting' ? 'bg-warning' : 'bg-success'" />
                <span class="truncate">{{ w.name }}</span>
              </button>
            </template>
          </template>
        </template>

        <template v-for="s in h.sections" :key="s.label">
          <h2 :class="LABEL">{{ s.label }}</h2>
          <button
            v-for="{ bot: b, next } in s.bots" :key="b.id" type="button" data-testid="bot-row" :data-bot="b.name" class="w-full"
            :class="[ROW, app.sel?.host === h.host.key && app.sel.botId === b.id ? 'bg-accent' : 'hover:bg-secondary']" @click="selectBot(h.host.key, b.id)">
            <BotFace :state="faceForStatus(b.status)" :color="b.colour" :size="36" />
            <span class="min-w-0 flex-1">
              <span class="flex items-baseline gap-2">
                <span class="truncate font-medium">{{ b.name }}</span>
                <span v-if="next" class="ml-auto shrink-0 text-xs text-faint-foreground" data-testid="next-run" title="Next run">{{ untilTime(next) }}</span>
                <span v-else class="ml-auto shrink-0 text-xs text-faint-foreground">{{ shortTime(b.last_message_at) }}</span>
              </span>
              <span class="block truncate text-[13px] leading-[18px] text-muted-foreground">
                {{ b.status === 'waiting' ? 'Needs you' : b.last_message || 'No messages yet' }}
              </span>
            </span>
          </button>
        </template>

        <template v-if="h.chats.length">
          <h2 :class="LABEL">Groups</h2>
          <!-- Group chats: the faces of the first members, stacked. -->
          <button
            v-for="c in h.chats" :key="c.id" type="button" data-testid="group-row" :data-group="c.name" class="w-full"
            :class="[ROW, app.sel?.host === h.host.key && app.sel.groupId === c.id ? 'bg-accent' : 'hover:bg-secondary']" @click="selectGroup(h.host.key, c.id)">
            <span class="relative size-9 shrink-0">
              <BotFace
                v-for="(b, n) in h.host.bots.filter((x) => c.bot_ids.includes(x.id)).slice(0, 2)" :key="b.id" state="idle" still :color="b.colour" :size="24"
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
        </template>
      </section>
      <p v-if="total && !shown" class="px-2 py-3 text-[13px] text-muted-foreground">Nothing matches.</p>
    </nav>
    <div class="flex h-11 shrink-0 items-center px-3">
      <button type="button" data-testid="open-settings" class="grid size-8 place-items-center rounded-lg text-muted-foreground hover:bg-accent hover:text-foreground" aria-label="Settings" @click="app.settingsOpen = true">
        <Settings :size="16" :stroke-width="1.75" />
      </button>
      <button type="button" data-testid="open-computers" class="grid size-8 place-items-center rounded-lg text-muted-foreground hover:bg-accent hover:text-foreground" aria-label="Computers" title="Computers" @click="app.computers = {}">
        <Monitor :size="16" :stroke-width="1.75" />
      </button>
      <button type="button" data-testid="open-usage" class="grid size-8 place-items-center rounded-lg text-muted-foreground hover:bg-accent hover:text-foreground" aria-label="Usage" title="Usage" @click="app.usageOpen = true">
        <ChartNoAxesColumn :size="16" :stroke-width="1.75" />
      </button>
    </div>
  </aside>
</template>
