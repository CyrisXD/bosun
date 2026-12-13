<script setup lang="ts">
// Home: the main bot, what needs the owner, then every project, bot, automation and group on every host.
import type { Bot, Group } from '@bosun/client'
import { BotFace, faceForStatus } from '@bosun/ui'
import { shortTime } from '@bosun/ui/lib/time'
import { LoaderCircle, UsersRound } from 'lucide-vue-next'
import { computed, ref } from 'vue'
import ListRow from '../components/ListRow.vue'
import { type Host, type Need, RUNNING, app, needs, openChat, push, refreshAll } from '../store'

interface BotRow {
  host: Host
  bot: Bot
}
const rows = computed<BotRow[]>(() => app.hosts.flatMap((host) => host.bots.map((bot) => ({ host, bot }))))
const projects = computed(() =>
  app.hosts.flatMap((host) =>
    host.projects.map((project) => {
      const bot = host.bots.find((b) => b.project_id === project.id) ?? null
      const live = host.workers.filter((w) => w.project_id === project.id && RUNNING.includes(w.status)).length
      return { host, project, bot, live }
    }),
  ),
)
const mains = computed(() => rows.value.filter((r) => r.bot.kind === 'main'))
const bots = computed(() => rows.value.filter((r) => r.bot.kind === 'personal' && !r.bot.project_id))
const automations = computed(() => rows.value.filter((r) => r.bot.kind === 'automation' && !r.bot.project_id))
const groups = computed(() => app.hosts.flatMap((host) => host.groups.map((group) => ({ host, group }))))
const many = computed(() => app.hosts.length > 1)
const loading = computed(() => app.hosts.some((h) => !h.loaded && h.state !== 'unauthorized'))
const offline = computed(() => app.hosts.filter((h) => h.state === 'unauthorized' || (h.loaded && h.state !== 'open')))
const empty = computed(() => !loading.value && !rows.value.length && !groups.value.length && app.hosts.every((h) => h.state === 'open'))

const STATUS: Record<string, string> = { thinking: 'Thinking', working: 'Working', coding: 'Working', waiting: 'Needs you', error: 'Stopped on an error' }
function line(bot: Bot): string {
  if (bot.limited) return 'Waiting for the limit'
  return STATUS[bot.status] ?? bot.last_message?.replace(/\s+/g, ' ') ?? 'No messages yet'
}
const hostTag = (host: Host): string => (many.value ? (host.info?.name ?? '') : '')
function side(host: Host, at: number | null): string {
  return [shortTime(at), hostTag(host)].filter(Boolean).join(' · ')
}

function openNeed(n: Need): void {
  if (n.card) {
    const group = n.host.groups.find((g) => g.id === n.card!.chat_id)
    void openChat(n.host, group ? { group } : { bot: n.bot ?? undefined })
  } else if (n.bot) void openChat(n.host, { bot: n.bot })
}
function openGroup(host: Host, group: Group): void {
  void openChat(host, { group })
}

// ---- pull to refresh ----
const scroller = ref<HTMLElement>()
const pull = ref(0)
const refreshing = ref(false)
let startY = 0
let pulling = false
function onStart(e: TouchEvent): void {
  pulling = (scroller.value?.scrollTop ?? 0) <= 0 && !refreshing.value
  startY = e.touches[0]?.clientY ?? 0
}
function onMove(e: TouchEvent): void {
  if (!pulling) return
  const dy = (e.touches[0]?.clientY ?? 0) - startY
  pull.value = dy > 0 ? Math.min(90, dy * 0.5) : 0
}
async function onEnd(): Promise<void> {
  if (!pulling) return
  pulling = false
  if (pull.value < 56) {
    pull.value = 0
    return
  }
  refreshing.value = true
  pull.value = 44
  await Promise.all([refreshAll(), new Promise((r) => setTimeout(r, 350))])
  refreshing.value = false
  pull.value = 0
}
</script>

<template>
  <div ref="scroller" class="scroll h-full overflow-y-auto" data-testid="home" :data-loading="loading" :data-refreshing="refreshing" @touchstart.passive="onStart" @touchmove.passive="onMove" @touchend="onEnd" @touchcancel="onEnd">
    <div class="grid place-items-center overflow-hidden text-muted-foreground" :style="{ height: `${pull}px`, transition: pulling ? 'none' : 'height 160ms ease-out' }" aria-hidden="true">
      <LoaderCircle :size="20" :stroke-width="1.75" :class="refreshing && 'animate-spin'" :style="{ opacity: Math.min(1, pull / 56) }" />
    </div>
    <header class="safe-top px-4">
      <h1 class="pt-3 pb-1 text-[28px] leading-[34px] font-medium">Bosun</h1>
      <p v-for="h in offline" :key="h.key" class="pb-1 text-[14px] text-warning" data-testid="home-offline">
        {{ h.info?.name ?? h.url.replace(/^wss?:\/\/|\/rpc$/g, '') }} {{ h.state === 'unauthorized' ? 'no longer accepts this phone. Remove it in Settings and pair again.' : 'is not reachable. Trying again.' }}
      </p>
    </header>

    <!-- The main bot: the one that manages the rest. It is made on the Mac. -->
    <section v-if="mains.length" class="pt-2" data-testid="home-main">
      <ListRow
        v-for="r in mains" :key="`${r.host.key}:${r.bot.id}`" :title="r.bot.name" :line="r.bot.status === 'idle' && !r.bot.last_message ? 'Manages your projects, bots and groups' : line(r.bot)"
        :tone="r.bot.status === 'waiting' ? 'warn' : 'plain'" :side="side(r.host, r.bot.last_message_at)" data-testid="main-row" :data-bot="r.bot.name" :data-status="r.bot.status"
        @click="openChat(r.host, { bot: r.bot })">
        <template #lead><BotFace :state="faceForStatus(r.bot.status)" :color="r.bot.colour" :size="40" :still="r.bot.status === 'idle'" /></template>
      </ListRow>
    </section>

    <section v-if="needs.length" class="pt-2" data-testid="home-needs">
      <h2 class="px-4 pb-1 text-[13px] font-medium text-warning">Needs you</h2>
      <ListRow
        v-for="n in needs" :key="n.key" :title="n.bot?.name ?? 'A bot'" :line="n.text" tone="plain" :side="side(n.host, n.at)" data-testid="need"
        :data-kind="n.card ? 'card' : 'item'" @click="openNeed(n)">
        <template #lead><BotFace state="confused" :color="n.bot?.colour" :size="40" still /></template>
      </ListRow>
    </section>

    <section v-if="projects.length" class="pt-4" data-testid="home-projects">
      <h2 class="px-4 pb-1 text-[13px] text-muted-foreground">Projects</h2>
      <ListRow
        v-for="p in projects" :key="`${p.host.key}:${p.project.id}`" :title="p.project.name"
        :line="p.bot?.status === 'waiting' ? 'Needs you' : p.live ? `${p.live} ${p.live === 1 ? 'worker' : 'workers'} running` : p.bot ? line(p.bot) : ''" :tone="p.bot?.status === 'waiting' ? 'warn' : 'plain'"
        :side="side(p.host, p.bot?.last_message_at ?? null)" data-testid="project-row" :data-project="p.project.name" :data-live="p.live"
        @click="push({ name: 'project', host: p.host.key, projectId: p.project.id })">
        <template #lead><BotFace :state="faceForStatus(p.bot?.status ?? 'idle')" :color="p.bot?.colour ?? p.project.colour" :size="40" :still="p.bot?.status === 'idle'" /></template>
      </ListRow>
    </section>

    <section v-for="s in [{ id: 'bots', title: 'Bots', list: bots }, { id: 'automations', title: 'Automations', list: automations }]" v-show="s.list.length" :key="s.id" class="pt-4" :data-testid="`home-${s.id}`">
      <h2 class="px-4 pb-1 text-[13px] text-muted-foreground">{{ s.title }}</h2>
      <ListRow
        v-for="r in s.list" :key="`${r.host.key}:${r.bot.id}`" :title="r.bot.name" :line="line(r.bot)" :tone="r.bot.status === 'waiting' ? 'warn' : 'plain'"
        :side="side(r.host, r.bot.last_message_at)" data-testid="bot-row" :data-bot="r.bot.name" :data-status="r.bot.status" @click="openChat(r.host, { bot: r.bot })">
        <template #lead><BotFace :state="faceForStatus(r.bot.status)" :color="r.bot.colour" :size="40" :still="r.bot.status === 'idle'" /></template>
      </ListRow>
    </section>

    <section v-if="groups.length" class="pt-4" data-testid="home-groups">
      <h2 class="px-4 pb-1 text-[13px] text-muted-foreground">Groups</h2>
      <ListRow
        v-for="g in groups" :key="`${g.host.key}:${g.group.id}`" :title="g.group.name" :line="g.group.last_message?.replace(/\s+/g, ' ') ?? `${g.group.bot_ids.length} bots`"
        :side="side(g.host, g.group.last_message_at)" data-testid="group-row" :data-group="g.group.name" @click="openGroup(g.host, g.group)">
        <template #lead><span class="grid size-10 shrink-0 place-items-center rounded-full bg-secondary text-muted-foreground"><UsersRound :size="18" :stroke-width="1.75" /></span></template>
      </ListRow>
    </section>

    <p v-if="loading && !rows.length" class="px-4 pt-10 text-center text-muted-foreground">Connecting…</p>
    <p v-else-if="empty" class="px-4 pt-10 text-center text-[15px] leading-[21px] text-muted-foreground" data-testid="home-empty">No bots yet. Make one in Bosun on your Mac and it shows up here.</p>
    <div class="h-6" />
  </div>
</template>
