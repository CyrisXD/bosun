<script setup lang="ts">
// The right panel: everything about what is open, beside its chat, as sections one under the
// other. One is open at a time and takes the height left. Overview shows the bot and what it
// tracks (a project adds its repo, workers, pull requests, run commands and worktrees); a project
// also has Browser and Source control; Settings is the bot's (and the project's).
import { limitLine } from '../lib/limit'
import { BotFace, faceForStatus } from '@bosun/ui'
import { ArrowDown, ArrowUp, ChevronRight, GitBranch } from 'lucide-vue-next'
import { computed, onBeforeUnmount, onMounted, watch } from 'vue'
import BrowserTab from './BrowserTab.vue'
import { budgetBars, budgetWarning, live, usd } from '../lib/usage'
import { type MainView, RUNNING, app, needsLine, needsYou, refreshGit, selectedBot, selectedGit, selectedHost, selectedProject, setView } from '../store'
import ComputerView from './ComputerView.vue'
import ProjectOverview from './ProjectOverview.vue'
import RoutineList from './RoutineList.vue'
import SettingsPage from './SettingsPage.vue'
import SourceControlView from './SourceControlView.vue'
import PanelItems from './panel/PanelItems.vue'
import PanelSection from './panel/PanelSection.vue'
import PanelShell from './panel/PanelShell.vue'

const bot = selectedBot
const host = selectedHost
const project = selectedProject
const git = selectedGit

const PANES: { view: MainView; label: string; project?: boolean; fill?: boolean }[] = [
  { view: 'overview', label: 'Overview' },
  { view: 'browser', label: 'Browser', project: true, fill: true },
  { view: 'source', label: 'Source control', project: true, fill: true },
  { view: 'settings', label: 'Settings', fill: true },
]
const panes = computed(() => PANES.filter((p) => !p.project || project.value))
/** The open section: a bot that is not a project has no Browser or Source control. */
const open = computed<MainView>(() => (panes.value.some((p) => p.view === app.view) ? app.view : 'overview'))
/** Its header folds a section back to the overview. */
const toggle = (view: MainView): void => setView(open.value === view ? 'overview' : view)
/** Which panel this is. Sections remember being folded per kind. */
const kind = computed(() => (open.value === 'overview' ? (project.value ? 'project' : (bot.value?.kind ?? 'personal')) : open.value))
const needs = computed(() => !!bot.value && !!host.value && needsYou(host.value, bot.value))

const workers = computed(() =>
  (host.value?.workers ?? [])
    .filter((w) => w.bot_id === bot.value?.id)
    .slice()
    .sort((a, b) => Number(RUNNING.includes(b.status)) - Number(RUNNING.includes(a.status)) || b.created_at - a.created_at),
)
const running = computed(() => workers.value.filter((w) => RUNNING.includes(w.status)))
const routineCount = computed(() => (host.value?.routines ?? []).filter((r) => r.bot_id === bot.value?.id).length)
const openItems = computed(() => (host.value?.items ?? []).filter((i) => i.bot_id === bot.value?.id && i.status !== 'done'))

const statusLine = computed(() => {
  const b = bot.value
  if (!b) return ''
  if (b.limited) return limitLine(b.limit_resets_at)
  const doing = openItems.value.find((i) => i.status === 'in_progress')
  switch (b.status) {
    case 'thinking':
      return 'Thinking'
    case 'working':
    case 'coding':
      return doing ? `Working on ${doing.title}` : 'Working'
    case 'waiting':
      return host.value ? needsLine(host.value, b) : 'Needs you'
    case 'error':
      return 'Hit an error'
    default: {
      if (needs.value) return host.value ? needsLine(host.value, b) : 'Needs you'
      const n = running.value.length
      return n ? `${n} ${n === 1 ? 'worker' : 'workers'} running` : 'Idle'
    }
  }
})

// ---- what the bot spent today and this month, against its budget (and its project's) ----
const spend = computed(() => {
  const u = live.bot
  if (!u || !bot.value) return []
  const rows = budgetBars(u.bot).map((b) => ({ ...b, key: `bot:${b.label}`, label: b.label }))
  const shared = u.project ? budgetBars(u.project).filter((b) => b.limit) : []
  return [...rows, ...shared.map((b) => ({ ...b, key: `project:${b.label}`, label: `Project, ${b.label.toLowerCase()}` }))]
})
const spendWarning = computed(() => budgetWarning(live.bot?.bot, bot.value?.name ?? '') || budgetWarning(live.bot?.project, 'The project'))

// ---- the repo's state: read when a project comes on screen, then every few seconds ----
function readGit(): void {
  if (host.value && project.value && !document.hidden) void refreshGit(host.value, project.value.id)
}
let timer = 0
onMounted(() => {
  timer = window.setInterval(readGit, 5000)
  window.addEventListener('focus', readGit)
})
onBeforeUnmount(() => {
  window.clearInterval(timer)
  window.removeEventListener('focus', readGit)
})
watch([() => project.value?.id, () => host.value?.workers, () => app.view], readGit, { immediate: true })
</script>

<template>
  <PanelShell v-if="bot && host" :kind="kind" :label="open === 'overview' && project ? 'Project overview panel' : 'Bot panel'" fill>
    <template #tabs>
      <div class="flex min-w-0 flex-1 items-center gap-2.5" data-testid="panel-head">
        <BotFace :state="needs ? 'confused' : faceForStatus(bot.status)" :color="bot.colour" :size="26" class="shrink-0" />
        <div class="min-w-0 flex-1 leading-[18px]">
          <div class="truncate text-[13px] font-medium">{{ bot.name }}<span v-if="app.hosts.length > 1" class="font-normal text-faint-foreground"> · {{ host.info?.name ?? host.key }}</span></div>
          <div class="truncate text-xs" :class="needs ? 'text-warning' : 'text-muted-foreground'" data-testid="panel-status">{{ statusLine }}</div>
        </div>
      </div>
    </template>

    <section
      v-for="p in panes" :key="p.view" class="flex flex-col border-t border-border" :class="open === p.view ? 'min-h-0 flex-1' : 'shrink-0'"
      data-testid="pane" :data-pane="p.view" :data-open="open === p.view">
      <h2 class="flex shrink-0">
        <button
          type="button" class="no-drag flex h-9 min-w-0 flex-1 items-center gap-1.5 px-4 text-left text-[13px] font-medium hover:bg-accent/50 focus-visible:bg-accent/50 focus-visible:outline-none"
          :class="open === p.view ? 'text-foreground' : 'text-muted-foreground hover:text-foreground'" :aria-expanded="open === p.view" :data-testid="`tab-${p.view}`" @click="toggle(p.view)">
          <ChevronRight :size="13" class="shrink-0 transition-[rotate] duration-150" :class="open === p.view && 'rotate-90'" />
          <span class="truncate">{{ p.label }}</span>
          <span v-if="p.view === 'source' && git?.changed" class="ml-auto shrink-0 font-normal text-muted-foreground tabular-nums" data-testid="pane-source-changed">{{ git.changed }} changed</span>
        </button>
      </h2>
      <div v-if="open === p.view" class="@container/panel flex min-h-0 flex-1 flex-col" :class="p.fill ? 'overflow-hidden' : 'scroll'" :data-testid="`pane-${p.view}`">
        <BrowserTab v-if="p.view === 'browser'" />
        <SourceControlView v-else-if="p.view === 'source'" />
        <SettingsPage v-else-if="p.view === 'settings'" />
        <template v-else>
          <div v-if="project" class="mx-3 mt-1 mb-3 flex min-h-9 items-center gap-2 rounded-lg bg-secondary px-3 text-[13px]" data-testid="panel-git" :data-branch="git?.branch">
            <GitBranch :size="14" :stroke-width="1.75" class="shrink-0 text-muted-foreground" />
            <span class="min-w-0 flex-1 truncate" :title="git?.upstream ? `Tracks ${git.upstream}` : 'No upstream branch'">{{ git ? git.branch || 'No branch' : '…' }}</span>
            <template v-if="git?.upstream">
              <span class="flex shrink-0 items-center tabular-nums" :class="!git.ahead && 'text-faint-foreground'" data-testid="git-ahead" :title="`${git.ahead} to push`"><ArrowUp :size="12" />{{ git.ahead }}</span>
              <span class="flex shrink-0 items-center tabular-nums" :class="!git.behind && 'text-faint-foreground'" data-testid="git-behind" :title="`${git.behind} to pull`"><ArrowDown :size="12" />{{ git.behind }}</span>
            </template>
            <span v-if="git" class="shrink-0 text-muted-foreground" data-testid="git-changed">{{ git.changed ? `${git.changed} changed` : 'Clean' }}</span>
          </div>

          <PanelSection id="usage" title="Usage">
            <template #actions>
              <button type="button" class="h-7 rounded-md px-2 hover:bg-secondary hover:text-foreground" data-testid="panel-open-usage" @click="app.usageOpen = true">All usage</button>
            </template>
            <div v-for="s in spend" :key="s.key" class="px-2 py-1" data-testid="panel-usage" :data-period="s.label" :data-state="s.state">
              <div class="flex items-baseline gap-2 text-[13px]">
                <span class="min-w-0 flex-1 truncate text-muted-foreground">{{ s.label }}</span>
                <span class="shrink-0 tabular-nums" :title="s.included ? `Plus ${usd(s.included)} covered by a subscription` : 'Money that is charged: reported and estimated costs'">
                  {{ usd(s.spent) }}<span v-if="s.limit" class="text-muted-foreground"> of {{ usd(s.limit) }}</span>
                </span>
              </div>
              <div v-if="s.limit" class="mt-1 h-1 overflow-hidden rounded-full bg-secondary" role="progressbar" :aria-valuenow="Math.round(s.share * 100)" aria-valuemin="0" aria-valuemax="100" :aria-label="`${s.label} budget`" data-testid="budget-bar">
                <div class="h-full rounded-full" :class="s.state === 'over' ? 'bg-destructive' : s.state === 'warn' ? 'bg-warning' : 'bg-foreground'" :style="{ width: `${Math.min(100, s.share * 100)}%` }" />
              </div>
              <div v-else-if="s.included" class="text-xs text-faint-foreground">{{ usd(s.included) }} covered by a subscription</div>
            </div>
            <p v-if="spendWarning" class="px-2 pt-1 text-[13px] leading-[18px]" :class="spendWarning.includes('over') ? 'text-destructive' : 'text-warning'" data-testid="panel-budget-warning">{{ spendWarning }}</p>
          </PanelSection>

          <PanelSection v-if="bot.kind === 'automation'" id="routines" title="Routines" :count="routineCount">
            <RoutineList :host="host" :bot-id="bot.id" />
          </PanelSection>
          <ComputerView v-if="bot.kind === 'automation'" :host="host" :bot-id="bot.id" />

          <!-- A project: its workers, pull requests, run commands, items, activity and worktrees. -->
          <ProjectOverview v-if="project" />
          <PanelSection v-else id="items" title="Items" :count="openItems.length">
            <PanelItems :host="host" :bots="[bot]" />
          </PanelSection>

          <PanelSection v-if="bot.kind !== 'automation'" id="routines" title="Routines" :count="routineCount">
            <RoutineList :host="host" :bot-id="bot.id" />
          </PanelSection>
        </template>
      </div>
    </section>
  </PanelShell>
</template>
