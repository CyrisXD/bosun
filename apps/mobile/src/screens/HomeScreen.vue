<script setup lang="ts">
// Home: the main bot, what needs the owner, then the owner's sections as a strip of chips (as the
// rail on the Mac): the one picked shows its folders, projects, bots, automations and groups.
import type { Bot, Group, Project } from '@bosun/client'
import { BotFace, faceForStatus } from '@bosun/ui'
import { shortTime } from '@bosun/ui/lib/time'
import { type SideEntry, sideTree, startingLayout } from '@bosun/ui/lib/side'
import { sectionIcon } from '@bosun/ui/lib/sectionIcons'
import { Folder, LoaderCircle, UsersRound } from 'lucide-vue-next'
import { computed, ref } from 'vue'
import ListRow from '../components/ListRow.vue'
import { type Host, type Need, RUNNING, app, needs, openChat, push, refreshAll, setHomeSection } from '../store'

interface BotRow {
  host: Host
  bot: Bot
}
const rows = computed<BotRow[]>(() => app.hosts.flatMap((host) => host.bots.map((bot) => ({ host, bot }))))
const mains = computed(() => rows.value.filter((r) => r.bot.kind === 'main'))
const groups = computed(() => app.hosts.flatMap((host) => host.groups.map((group) => ({ host, group }))))

interface Entry extends SideEntry {
  bot: Bot | null
  group: Group | null
  project: Project | null
  live: number
}
/** A bot that waits on the owner: it asks, or has something on the Needs you list. */
const waiting = (host: Host, id?: string): boolean => !!id && needs.value.some((n) => n.host.key === host.key && n.bot?.id === id)
/** Each host's sections, in the order the owner keeps them on the Mac (the phone shows, the Mac arranges). */
const sections = computed(() =>
  app.hosts.flatMap((host) => {
    const entries: Entry[] = [
      ...host.projects.map((project) => {
        const bot = host.bots.find((b) => b.project_id === project.id) ?? null
        const live = host.workers.filter((w) => w.project_id === project.id && RUNNING.includes(w.status)).length
        return { key: `bot:${bot?.id ?? project.id}`, kind: 'project' as const, name: project.name, at: bot?.last_message_at ?? 0, needs: waiting(host, bot?.id), unread: (bot?.unread ?? 0) > 0, busy: false, bot, group: null, project, live }
      }),
      ...host.bots
        .filter((b) => b.kind !== 'main' && !b.project_id)
        .map((bot) => ({ key: `bot:${bot.id}`, kind: bot.kind === 'automation' ? ('automation' as const) : ('bot' as const), name: bot.name, at: bot.last_message_at ?? 0, needs: waiting(host, bot.id), unread: bot.unread > 0, busy: false, bot, group: null, project: null, live: 0 })),
      ...host.groups.map((group) => ({ key: `group:${group.id}`, kind: 'group' as const, name: group.name, at: group.last_message_at ?? 0, needs: false, unread: group.unread > 0, busy: false, bot: null, group, project: null, live: 0 })),
    ]
    // Manual: the owner's order where they set one, else the host's.
    // Until the owner arranges anything, an empty section gets no chip (as on the Mac).
    const layout = host.side ?? startingLayout()
    const tree = sideTree(layout, entries, 'manual')
    const shown = layout.rev > 0 ? tree : tree.filter((n) => n.count)
    return (shown.length ? shown : tree.slice(0, 1)).map((node) => ({ host, node, id: `${host.key}:${node.section.id}` }))
  }),
)
/** The section on screen: the one picked last, else the first. */
const current = computed(() => sections.value.find((s) => s.id === app.homeSection) ?? sections.value[0] ?? null)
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
        :tone="r.bot.status === 'waiting' ? 'warn' : 'plain'" :unread="r.bot.unread > 0" :side="side(r.host, r.bot.last_message_at)" data-testid="main-row" :data-bot="r.bot.name" :data-status="r.bot.status"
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

    <!-- The sections: a chip each, the picked one lit; it scrolls sideways when there are many. -->
    <nav v-if="sections.length > 1" style="scrollbar-width: none" class="sticky top-0 z-10 flex scroll-px-4 gap-2 overflow-x-auto bg-background px-4 pt-3 pb-2" aria-label="Sections" data-testid="home-sections">
      <button
        v-for="s in sections" :key="s.id" type="button" :aria-pressed="current?.id === s.id" data-testid="home-section-chip" :data-section="s.node.section.name"
        class="press flex h-11 shrink-0 items-center gap-1.5 rounded-full border px-3 text-[14px]"
        :class="current?.id === s.id ? 'border-transparent bg-foreground text-background' : 'border-border text-muted-foreground'" @click="setHomeSection(s.id)">
        <component :is="sectionIcon(s.node.section)" :size="15" :stroke-width="1.75" class="shrink-0" />
        <span class="max-w-[140px] truncate">{{ s.node.section.name }}</span>
        <span v-if="many" class="truncate opacity-60">· {{ s.host.info?.name }}</span>
        <i v-if="s.node.needs" class="size-2 shrink-0 rounded-full bg-warning" data-testid="home-section-needs" />
        <i v-else-if="s.node.unread && current?.id !== s.id" class="size-2 shrink-0 rounded-full bg-unread" data-testid="home-section-unread" />
        <span v-else-if="s.node.count" class="tabular-nums opacity-60">{{ s.node.count }}</span>
      </button>
    </nav>
    <section v-if="current" class="pt-2" data-testid="home-section" :data-section="current.node.section.name">
      <h2 class="sr-only">{{ current.node.section.name }}</h2>
      <p v-if="!current.node.count" class="px-4 py-6 text-center text-[14px] text-muted-foreground" data-testid="home-section-empty">Nothing in {{ current.node.section.name }} yet.</p>
      <template v-for="item in current.node.items" :key="item.key">
        <h3 v-if="item.type === 'folder'" v-show="item.rows.length" class="flex items-center gap-2 px-4 pt-2 pb-1 text-[13px] font-medium text-muted-foreground" data-testid="home-folder" :data-folder="item.folder.name">
          <Folder :size="14" :stroke-width="1.75" class="shrink-0" />
          <span class="truncate">{{ item.folder.name }}</span>
        </h3>
        <!-- A folder's rows sit in from its name, so the loose rows after them read as outside it. -->
        <div v-for="e in item.type === 'folder' ? item.rows : [item.row]" :key="e.key" :class="item.type === 'folder' && 'pl-6'">
          <ListRow
            v-if="e.project" :title="e.project.name"
            :line="e.bot?.status === 'waiting' ? 'Needs you' : e.live ? `${e.live} ${e.live === 1 ? 'worker' : 'workers'} running` : e.bot ? line(e.bot) : ''" :tone="e.bot?.status === 'waiting' ? 'warn' : 'plain'"
            :unread="(e.bot?.unread ?? 0) > 0" :side="side(current.host, e.bot?.last_message_at ?? null)" data-testid="project-row" :data-project="e.project.name" :data-live="e.live"
            @click="push({ name: 'project', host: current.host.key, projectId: e.project.id })">
            <template #lead><BotFace :state="faceForStatus(e.bot?.status ?? 'idle')" :color="e.bot?.colour ?? e.project.colour" :size="40" :still="e.bot?.status === 'idle'" /></template>
          </ListRow>
          <ListRow
            v-else-if="e.bot" :title="e.bot.name" :line="line(e.bot)" :tone="e.bot.status === 'waiting' ? 'warn' : 'plain'"
            :unread="e.bot.unread > 0" :side="side(current.host, e.bot.last_message_at)" data-testid="bot-row" :data-bot="e.bot.name" :data-status="e.bot.status" @click="openChat(current.host, { bot: e.bot })">
            <template #lead><BotFace :state="faceForStatus(e.bot.status)" :color="e.bot.colour" :size="40" :still="e.bot.status === 'idle'" /></template>
          </ListRow>
          <ListRow
            v-else-if="e.group" :title="e.group.name" :line="e.group.last_message?.replace(/\s+/g, ' ') ?? `${e.group.bot_ids.length} bots`"
            :unread="e.group.unread > 0" :side="side(current.host, e.group.last_message_at)" data-testid="group-row" :data-group="e.group.name" @click="openGroup(current.host, e.group)">
            <template #lead><span class="grid size-10 shrink-0 place-items-center rounded-full bg-secondary text-muted-foreground"><UsersRound :size="18" :stroke-width="1.75" /></span></template>
          </ListRow>
        </div>
      </template>
    </section>

    <p v-if="loading && !rows.length" class="px-4 pt-10 text-center text-muted-foreground">Connecting…</p>
    <p v-else-if="empty" class="px-4 pt-10 text-center text-[15px] leading-[21px] text-muted-foreground" data-testid="home-empty">No bots yet. Make one in Bosun on your computer and it shows up here.</p>
    <div class="h-6" />
  </div>
</template>
