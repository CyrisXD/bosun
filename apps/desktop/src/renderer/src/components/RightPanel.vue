<script setup lang="ts">
// The right panel: everything about what is open, beside its chat, as tabs. Info shows the bot
// and what it tracks (a project adds its repo, workers, pull requests and run commands); a
// project also has Overview and Source control; Settings is the bot's (and the project's).
import { BotFace, UiButton, faceForStatus } from '@bosun/ui'
import { ArrowDown, ArrowUp, FileDiff, GitBranch } from 'lucide-vue-next'
import { computed, onBeforeUnmount, onMounted, watch } from 'vue'
import { ctl, loadCommands, startCommand, stopCommand } from '../lib/control'
import { reviewWorker } from '../lib/source'
import { shortTime } from '@bosun/ui/lib/time'
import { budgetBars, budgetWarning, costLine, costShort, live, usd } from '../lib/usage'
import { workerMenu } from '../lib/menu'
import { type MainView, RUNNING, app, needsYou, openWorker, refreshGit, selectedBot, selectedGit, selectedHost, selectedProject, setView } from '../store'
import ComputerView from './ComputerView.vue'
import ProjectOverview from './ProjectOverview.vue'
import RoutineList from './RoutineList.vue'
import RowMenu from './RowMenu.vue'
import SettingsPage from './SettingsPage.vue'
import SourceControlView from './SourceControlView.vue'
import PanelItems from './panel/PanelItems.vue'
import PanelSection from './panel/PanelSection.vue'
import PanelShell from './panel/PanelShell.vue'

const bot = selectedBot
const host = selectedHost
const project = selectedProject
const git = selectedGit

const TABS: { view: MainView; label: string; title: string; project?: boolean }[] = [
  { view: 'chat', label: 'Info', title: 'What it is doing and what it tracks' },
  { view: 'overview', label: 'Overview', title: 'Workers, pull requests and worktrees', project: true },
  { view: 'source', label: 'Source', title: 'Source control', project: true },
  { view: 'settings', label: 'Settings', title: 'Settings' },
]
const tabs = computed(() => TABS.filter((t) => !t.project || project.value))
/** The tab that is open: a bot that is not a project has no Overview or Source control. */
const tab = computed<MainView>(() => (tabs.value.some((t) => t.view === app.view) ? app.view : 'chat'))
/** Which panel this is. Sections remember being folded per kind. */
const kind = computed(() => (tab.value === 'chat' ? (bot.value?.kind ?? 'personal') : tab.value))
const needs = computed(() => !!bot.value && !!host.value && needsYou(host.value, bot.value))

const workers = computed(() =>
  (host.value?.workers ?? [])
    .filter((w) => w.bot_id === bot.value?.id)
    .slice()
    .sort((a, b) => Number(RUNNING.includes(b.status)) - Number(RUNNING.includes(a.status)) || b.created_at - a.created_at),
)
const running = computed(() => workers.value.filter((w) => RUNNING.includes(w.status)))
const pulls = computed(() => workers.value.filter((w) => w.pr_url))
const routineCount = computed(() => (host.value?.routines ?? []).filter((r) => r.bot_id === bot.value?.id).length)
const openItems = computed(() => (host.value?.items ?? []).filter((i) => i.bot_id === bot.value?.id && i.status !== 'done'))
const treeOf = (workerId: string) => git.value?.worktrees.find((t) => t.worker_id === workerId)
const DOT: Record<string, string> = { working: 'bg-success', waiting: 'bg-warning', failed: 'bg-destructive' }

const statusLine = computed(() => {
  const b = bot.value
  if (!b) return ''
  const doing = openItems.value.find((i) => i.status === 'in_progress')
  switch (b.status) {
    case 'thinking':
      return 'Thinking'
    case 'working':
    case 'coding':
      return doing ? `Working on ${doing.title}` : 'Working'
    case 'waiting':
      return 'Needs you'
    case 'error':
      return 'Hit an error'
    default: {
      if (needs.value) return 'Needs you'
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
// Run commands with how each stands. Until the daemon answers, the names from the settings.
const commands = computed(() =>
  ctl.commands.length || !project.value
    ? ctl.commands
    : project.value.run_commands.map((c) => ({ name: c.name || c.command, command: c.command, status: 'stopped', term_id: null, started_at: null, exit_code: null, ports: [] })),
)
watch([() => project.value?.id, () => project.value?.run_commands], () => project.value && void loadCommands(), { immediate: true })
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

// ---- Overview: what happened lately, newest first ----
const activity = computed(() => {
  const h = host.value
  const b = bot.value
  if (!h || !b) return []
  const rows: { at: number; text: string; key: string }[] = []
  for (const w of workers.value) {
    rows.push({ at: w.created_at, text: `Worker ${w.name} started`, key: `${w.id}s` })
    if (w.finished_at) rows.push({ at: w.finished_at, text: `Worker ${w.name} ${w.status === 'done' ? 'finished' : w.status}`, key: `${w.id}f` })
  }
  for (const i of h.items.filter((x) => x.bot_id === b.id)) {
    rows.push({ at: i.created_at, text: `Tracking ${i.title}`, key: `${i.id}c` })
    if (i.status === 'done') rows.push({ at: i.updated_at, text: `Done: ${i.title}`, key: `${i.id}d` })
  }
  const names = new Map(h.routines.filter((r) => r.bot_id === b.id).map((r) => [r.id, r.name]))
  for (const run of h.runs) {
    const name = names.get(run.routine_id)
    if (name) rows.push({ at: run.started_at, text: `Routine ${name} ${run.status === 'done' ? 'ran' : run.status}`, key: run.id })
  }
  return rows.sort((a, b) => b.at - a.at).slice(0, 14)
})
function prNumber(url: string): string {
  const n = /\/pull\/(\d+)/.exec(url)?.[1]
  return n ? `#${n}` : 'Pull request'
}
</script>

<template>
  <PanelShell v-if="bot && host" :kind="kind" :label="kind === 'overview' ? 'Project overview panel' : 'Bot panel'" :fill="tab === 'source' || tab === 'settings'">
    <template #tabs>
      <nav class="no-drag flex min-w-0 items-center gap-0.5" role="tablist" aria-label="Panel" data-testid="panel-tabs">
        <button
          v-for="t in tabs" :key="t.view" type="button" role="tab" :aria-selected="tab === t.view" :data-testid="`tab-${t.view}`" :title="t.title"
          class="h-7 shrink-0 rounded-lg px-2.5 text-[13px]" :class="tab === t.view ? 'bg-secondary text-foreground' : 'text-muted-foreground hover:text-foreground'" @click="setView(t.view)">
          {{ t.label }}
        </button>
      </nav>
    </template>

    <!-- A project's Overview tab -->
    <template v-if="tab === 'overview'">
      <ProjectOverview />
      <PanelSection id="activity" title="Recent activity">
        <p v-if="!activity.length" class="px-2 text-[13px] text-muted-foreground">Nothing yet.</p>
        <div v-for="a in activity" :key="a.key" class="flex min-h-7 items-baseline gap-2 px-2 text-[13px]" data-testid="panel-activity">
          <span class="min-w-0 flex-1 truncate">{{ a.text }}</span>
          <span class="shrink-0 text-xs text-faint-foreground">{{ shortTime(a.at) }}</span>
        </div>
      </PanelSection>
    </template>

    <SourceControlView v-else-if="tab === 'source'" />
    <SettingsPage v-else-if="tab === 'settings'" />

    <!-- A bot's chat -->
    <template v-else>
      <div class="flex flex-col items-center px-5 pb-4">
        <BotFace :state="needs ? 'confused' : faceForStatus(bot.status)" :color="bot.colour" :size="72" />
        <div class="mt-3 max-w-full truncate font-medium">{{ bot.name }}</div>
        <div class="max-w-full truncate text-[13px]" :class="needs ? 'text-warning' : 'text-muted-foreground'" data-testid="panel-status">{{ statusLine }}</div>
        <div v-if="app.hosts.length > 1" class="text-xs text-faint-foreground">{{ host.info?.name ?? host.key }}</div>
      </div>

      <div v-if="project" class="mx-3 mb-3 flex min-h-9 items-center gap-2 rounded-lg bg-secondary px-3 text-[13px]" data-testid="panel-git" :data-branch="git?.branch">
        <GitBranch :size="14" :stroke-width="1.75" class="shrink-0 text-muted-foreground" />
        <span class="min-w-0 flex-1 truncate" :title="git?.upstream ? `Tracks ${git.upstream}` : 'No upstream branch'">{{ git ? git.branch || 'No branch' : '…' }}</span>
        <template v-if="git?.upstream">
          <span class="flex shrink-0 items-center tabular-nums" :class="!git.ahead && 'text-faint-foreground'" data-testid="git-ahead" :title="`${git.ahead} to push`"><ArrowUp :size="12" />{{ git.ahead }}</span>
          <span class="flex shrink-0 items-center tabular-nums" :class="!git.behind && 'text-faint-foreground'" data-testid="git-behind" :title="`${git.behind} to pull`"><ArrowDown :size="12" />{{ git.behind }}</span>
        </template>
        <span v-if="git" class="shrink-0 text-muted-foreground" data-testid="git-changed">{{ git.changed ? `${git.changed} changed` : 'Clean' }}</span>
      </div>

      <PanelSection id="usage" title="Usage">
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
        <button type="button" class="mt-1 flex h-7 w-full items-center rounded-lg px-2 text-[13px] text-muted-foreground hover:bg-secondary hover:text-foreground" data-testid="panel-open-usage" @click="app.usageOpen = true">All usage</button>
      </PanelSection>

      <PanelSection v-if="bot.kind === 'automation'" id="routines" title="Routines" :count="routineCount">
        <RoutineList :host="host" :bot-id="bot.id" />
      </PanelSection>
      <ComputerView v-if="bot.kind === 'automation'" :host="host" :bot-id="bot.id" />

      <template v-if="project">
        <PanelSection id="workers" title="Workers" :count="running.length">
          <p v-if="!workers.length" class="px-2 text-[13px] text-muted-foreground">None. Ask {{ bot.name }} to start one.</p>
          <RowMenu v-for="w in workers.slice(0, 8)" :key="w.id" :items="workerMenu(host, w)">
          <div class="group flex items-center rounded-lg hover:bg-secondary">
            <button type="button" class="flex min-w-0 flex-1 items-center gap-2 px-2 py-1.5 text-left" data-testid="panel-worker" :data-status="w.status" @click="openWorker(w.id)">
              <i class="size-1.5 shrink-0 rounded-full" :class="DOT[w.status] ?? 'bg-faint-foreground'" />
              <span class="min-w-0 flex-1">
                <span class="block truncate">{{ w.name }}</span>
                <span class="block truncate text-[13px] leading-[18px] text-muted-foreground" :title="live.workers[w.id] && costLine(live.workers[w.id]!)">{{ w.branch }} · {{ w.status }}<template v-if="live.workers[w.id]"> · <span data-testid="worker-cost">{{ costShort(live.workers[w.id]) }}</span></template></span>
              </span>
              <span v-if="treeOf(w.id) && (treeOf(w.id)!.insertions || treeOf(w.id)!.deletions)" class="shrink-0 text-xs tabular-nums" data-testid="worker-diff">
                <span class="text-success">+{{ treeOf(w.id)!.insertions }}</span> <span class="text-destructive">−{{ treeOf(w.id)!.deletions }}</span>
              </span>
            </button>
            <button
              v-if="treeOf(w.id)" type="button" class="mr-1 hidden size-7 shrink-0 place-items-center rounded-lg text-muted-foreground group-focus-within:grid group-hover:grid hover:bg-accent hover:text-foreground"
              title="Review changes" aria-label="Review changes" data-testid="worker-review" @click="reviewWorker(w.id)">
              <FileDiff :size="14" :stroke-width="1.75" />
            </button>
          </div>
          </RowMenu>
        </PanelSection>
        <PanelSection id="pulls" title="Pull requests" :count="pulls.length">
          <p v-if="!pulls.length" class="px-2 text-[13px] text-muted-foreground">None open.</p>
          <div v-for="w in pulls" :key="w.id" class="flex min-h-8 items-center gap-2 px-2" data-testid="panel-pull" :title="w.pr_url ?? ''">
            <span class="min-w-0 flex-1 truncate">{{ w.name }}</span>
            <span class="shrink-0 text-[13px] text-muted-foreground">{{ prNumber(w.pr_url ?? '') }}</span>
          </div>
        </PanelSection>
      </template>

      <PanelSection id="items" title="Items" :count="openItems.length">
        <PanelItems :host="host" :bots="[bot]" />
      </PanelSection>

      <PanelSection v-if="project" id="commands" title="Run commands" :count="project.run_commands.length">
        <p v-if="!project.run_commands.length" class="px-2 text-[13px] text-muted-foreground">None set.</p>
        <div v-for="c in commands" :key="c.name" class="flex items-center gap-2 px-2 py-1" data-testid="panel-command" :data-status="c.status">
          <i class="size-1.5 shrink-0 rounded-full" :class="c.status === 'running' ? 'bg-success' : c.status === 'failed' ? 'bg-destructive' : 'bg-faint-foreground'" />
          <span class="min-w-0 flex-1">
            <span class="block truncate">{{ c.name }}</span>
            <span class="selectable block truncate font-mono text-xs text-muted-foreground">{{ c.command }}</span>
          </span>
          <UiButton v-if="c.status === 'running'" size="xs" variant="ghost" data-testid="panel-command-stop" @click="stopCommand(c.name)">Stop</UiButton>
          <UiButton v-else size="xs" variant="ghost" data-testid="panel-command-start" @click="startCommand(c.name)">Start</UiButton>
        </div>
      </PanelSection>

      <PanelSection v-if="bot.kind !== 'automation'" id="routines" title="Routines" :count="routineCount">
        <RoutineList :host="host" :bot-id="bot.id" />
      </PanelSection>

      <div class="mt-auto px-3 pb-3">
        <button type="button" class="flex h-8 w-full items-center rounded-lg px-2 text-[13px] text-muted-foreground hover:bg-secondary hover:text-foreground" data-testid="panel-settings" @click="setView('settings')">Settings</button>
      </div>
    </template>
  </PanelShell>
</template>
