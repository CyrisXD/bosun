<script setup lang="ts">
// A project's Overview tab, its control page: the manager's workers, the repo's open pull
// requests, run commands to start and stop, tracked items, what happened lately, and worktrees.
import type { ItemStatus, PullRequest, Worker } from '@bosun/client'
import { UiButton } from '@bosun/ui'
import { ExternalLink, RefreshCw } from 'lucide-vue-next'
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { addCommand, commandLog, ctl, loadCommands, loadCommits, loadPulls, startCommand, stopCommand } from '../lib/control'
import { openInPane } from '../lib/pane'
import { reviewWorker } from '../lib/source'
import { shortTime } from '@bosun/ui/lib/time'
import { costLine, costShort, live } from '../lib/usage'
import PanelSection from './panel/PanelSection.vue'
import { RUNNING, app, openWorker, refreshGit, selectedBot, selectedGit, selectedHost, selectedProject, setView } from '../store'

const bot = selectedBot
const host = selectedHost
const project = selectedProject
const git = selectedGit
const workers = computed(() =>
  (host.value?.workers ?? [])
    .filter((w) => w.bot_id === bot.value?.id)
    .slice()
    .sort((a, b) => Number(RUNNING.includes(b.status)) - Number(RUNNING.includes(a.status)) || b.created_at - a.created_at),
)
const GROUPS: { status: ItemStatus; label: string }[] = [
  { status: 'needs_you', label: 'Needs you' },
  { status: 'in_progress', label: 'In progress' },
  { status: 'waiting', label: 'Waiting' },
  { status: 'done', label: 'Done' },
]
const items = computed(() => (host.value?.items ?? []).filter((i) => i.bot_id === bot.value?.id))
const groups = computed(() => GROUPS.map((g) => ({ ...g, items: items.value.filter((i) => i.status === g.status) })).filter((g) => g.items.length))
const DOT: Record<string, string> = { working: 'bg-success', waiting: 'bg-warning', failed: 'bg-destructive', running: 'bg-success' }
const treeOf = (workerId: string) => git.value?.worktrees.find((t) => t.worker_id === workerId)
const tail = (path: string): string => path.split('/').filter(Boolean).slice(-1)[0] ?? path

// ---- reading: when the project comes on screen, then on the daemon's signals and a slow clock ----
function read(): void {
  if (!host.value || !project.value) return
  void refreshGit(host.value, project.value.id)
  void loadCommands()
  void loadCommits()
  void loadPulls()
}
let pullTimer = 0
let commandTimer = 0
onMounted(() => {
  // Pull requests every five minutes while this page is open; a running command's ports and
  // log every two seconds.
  pullTimer = window.setInterval(() => !document.hidden && void loadPulls(true), 5 * 60 * 1000)
  commandTimer = window.setInterval(() => {
    if (document.hidden) return
    if (ctl.commands.some((c) => c.status === 'running')) void loadCommands()
    if (logOf.value) void readLog()
  }, 2000)
})
onBeforeUnmount(() => {
  window.clearInterval(pullTimer)
  window.clearInterval(commandTimer)
})
watch([() => host.value?.key, () => project.value?.id, () => project.value?.run_commands], read, { immediate: true })
// A worker starting, finishing or going away changes the worktrees.
watch(() => workers.value.map((w) => w.id + w.status).join(), () => host.value && project.value && void refreshGit(host.value, project.value.id))

// ---- workers ----
function terminal(id: string): void {
  openWorker(id)
}
/** The worker a message is being written to, and the text. */
const messaging = ref('')
const messageText = ref('')
/** The worker whose "remove" waits for a second click. */
const removing = ref('')
const workerError = ref('')
async function call(run: () => Promise<unknown>): Promise<void> {
  workerError.value = ''
  await run().catch((e: unknown) => (workerError.value = e instanceof Error ? e.message : String(e)))
}
async function sendMessage(w: Worker): Promise<void> {
  const text = messageText.value.trim()
  if (!text || !host.value) return
  await call(() => host.value!.client.call('worker.send', { id: w.id, text }))
  if (!workerError.value) {
    messaging.value = ''
    messageText.value = ''
  }
}
const stopWorker = (w: Worker): Promise<void> => call(() => host.value!.client.call('worker.stop', { id: w.id }))
async function removeWorker(w: Worker): Promise<void> {
  if (removing.value !== w.id) {
    removing.value = w.id
    return
  }
  removing.value = ''
  await call(() => host.value!.client.call('worker.remove', { id: w.id }))
  if (host.value && project.value) void refreshGit(host.value, project.value.id)
}

// ---- pull requests ----
const openPull = ref(0)
const CHECKS: Record<string, { text: string; dot: string }> = {
  passing: { text: 'Checks pass', dot: 'bg-success' },
  failing: { text: 'Checks fail', dot: 'bg-destructive' },
  pending: { text: 'Checks running', dot: 'bg-warning' },
}
const REVIEW: Record<string, string> = { approved: 'Approved', changes_requested: 'Changes requested', review_required: 'Review needed' }
const CHECK_DOT: Record<string, string> = { pass: 'bg-success', fail: 'bg-destructive', pending: 'bg-warning', skipped: 'bg-faint-foreground' }
const CHECK_WORD: Record<string, string> = { pass: 'Passed', fail: 'Failed', pending: 'Running', skipped: 'Skipped' }
const external = (url: string): void => void window.bosunShell.openExternal(url)
const workerOf = (p: PullRequest): Worker | undefined => workers.value.find((w) => w.id === p.worker_id)

// ---- run commands ----
/** The command whose log is open, and its text. */
const logOf = ref('')
const logText = ref('')
const logBox = ref<HTMLElement | null>(null)
async function readLog(): Promise<void> {
  const name = logOf.value
  if (!name) return
  const text = await commandLog(name)
  if (logOf.value !== name || text === logText.value) return
  logText.value = text
  await nextTick()
  if (logBox.value) logBox.value.scrollTop = logBox.value.scrollHeight
}
function toggleLog(name: string): void {
  logOf.value = logOf.value === name ? '' : name
  logText.value = ''
  void readLog()
}
async function start(name: string): Promise<void> {
  await startCommand(name)
  if (!logOf.value) toggleLog(name)
  else void readLog()
}
watch(() => ctl.commands.map((c) => c.status).join(), () => void readLog())

// ---- activity: commits, workers, items and routine runs, newest first ----
const activity = computed(() => {
  const h = host.value
  const b = bot.value
  if (!h || !b) return []
  const rows: { at: number; text: string; detail?: string; key: string }[] = []
  for (const c of ctl.commits) rows.push({ at: c.time, text: c.subject, detail: `${c.short} · ${c.author}`, key: c.id })
  for (const w of workers.value) {
    rows.push({ at: w.created_at, text: `Worker ${w.name} started`, key: `${w.id}s` })
    if (w.finished_at) rows.push({ at: w.finished_at, text: `Worker ${w.name} ${w.status === 'done' ? 'finished' : w.status}`, key: `${w.id}f` })
  }
  for (const i of items.value) {
    rows.push({ at: i.created_at, text: `Tracking ${i.title}`, key: `${i.id}c` })
    if (i.status === 'done') rows.push({ at: i.updated_at, text: `Done: ${i.title}`, key: `${i.id}d` })
  }
  const names = new Map(h.routines.filter((r) => r.bot_id === b.id).map((r) => [r.id, r.name]))
  for (const run of h.runs) {
    const name = names.get(run.routine_id)
    if (name) rows.push({ at: run.started_at, text: `Routine ${name} ${run.status === 'done' ? 'ran' : run.status}`, key: run.id })
  }
  return rows.sort((a, b) => b.at - a.at).slice(0, 16)
})

// ---- worktrees ----
const stale = computed(() => (git.value?.worktrees ?? []).filter((t) => t.stale).length)
const pruning = ref(false)
async function prune(): Promise<void> {
  if (!pruning.value) {
    pruning.value = true
    return
  }
  pruning.value = false
  if (host.value && project.value) {
    await call(() => host.value!.client.call('project.worktrees.prune', { id: project.value!.id }))
    void refreshGit(host.value, project.value.id)
  }
}
function settings(): void {
  app.settingsSection = 'project'
  setView('settings')
}
/** A line that says a section has nothing in it. */
const EMPTY = 'px-2 text-[13px] leading-[18px] text-muted-foreground'
</script>

<template>
  <section v-if="project && bot" class="min-w-0" data-testid="project-overview">
    <PanelSection id="workers" title="Workers" :count="workers.filter((w) => RUNNING.includes(w.status)).length">
      <p v-if="!workers.length" :class="EMPTY" data-testid="overview-no-workers">No workers yet. Ask {{ bot.name }} in chat to start one.</p>
      <div v-for="w in workers" :key="w.id" class="px-2 py-2" data-testid="overview-worker" :data-status="w.status" :data-name="w.name">
        <div class="flex items-center gap-2">
          <i class="size-1.5 shrink-0 rounded-full" :class="DOT[w.status] ?? 'bg-faint-foreground'" />
          <span class="truncate">{{ w.name }}</span>
          <span class="shrink-0 text-[13px] text-muted-foreground capitalize">{{ w.status }}</span>
          <span class="min-w-0 flex-1 truncate font-mono text-xs text-faint-foreground">{{ w.branch }}</span>
          <span v-if="treeOf(w.id) && (treeOf(w.id)!.insertions || treeOf(w.id)!.deletions)" class="shrink-0 text-xs tabular-nums" data-testid="overview-worker-diff">
            <span class="text-success">+{{ treeOf(w.id)!.insertions }}</span> <span class="text-destructive">−{{ treeOf(w.id)!.deletions }}</span>
          </span>
          <span v-if="live.workers[w.id]" class="shrink-0 text-xs text-muted-foreground tabular-nums" :title="costLine(live.workers[w.id]!)" data-testid="overview-worker-cost">{{ costShort(live.workers[w.id]) }}</span>
          <span class="w-9 shrink-0 text-right text-xs text-faint-foreground" title="Started">{{ shortTime(w.created_at) }}</span>
        </div>
        <p v-if="w.task || w.status_line" class="selectable mt-0.5 line-clamp-2 pl-3.5 text-[13px] leading-[18px] text-muted-foreground" data-testid="overview-worker-task">{{ w.task || w.status_line }}</p>
        <div class="mt-1.5 flex flex-wrap items-center gap-1 pl-3.5">
          <UiButton size="xs" data-testid="overview-terminal" @click="terminal(w.id)">Terminal</UiButton>
          <UiButton v-if="treeOf(w.id)" size="xs" data-testid="overview-review" @click="reviewWorker(w.id)">Review changes</UiButton>
          <template v-if="RUNNING.includes(w.status)">
            <UiButton size="xs" data-testid="overview-message" @click="messaging = messaging === w.id ? '' : w.id">Message</UiButton>
            <UiButton size="xs" data-testid="overview-stop" @click="stopWorker(w)">Stop</UiButton>
          </template>
          <UiButton v-else-if="treeOf(w.id)" size="xs" :variant="removing === w.id ? 'destructive' : 'secondary'" data-testid="overview-remove" @click="removeWorker(w)" @blur="removing = ''">
            {{ removing === w.id ? 'Remove its worktree and branch?' : 'Remove worktree' }}
          </UiButton>
        </div>
        <form v-if="messaging === w.id" class="mt-1.5 flex items-center gap-1.5 pl-3.5" @submit.prevent="sendMessage(w)">
          <input v-model="messageText" class="selectable h-7 min-w-0 flex-1 rounded-lg border border-input bg-transparent px-2 text-[13px] outline-none placeholder:text-faint-foreground focus:border-ring" :placeholder="`Tell ${w.name} something`" :aria-label="`Message to ${w.name}`" data-testid="overview-message-text" autofocus />
          <UiButton size="sm" variant="primary" type="submit" data-testid="overview-message-send" :disabled="!messageText.trim()">Send</UiButton>
        </form>
      </div>
      <p v-if="workerError" class="selectable px-2 pt-2 text-[13px] text-destructive" data-testid="overview-error">{{ workerError }}</p>
    </PanelSection>

    <PanelSection id="pulls" title="Pull requests" :count="ctl.pulls?.pulls.length">
      <template #actions>
        <span v-if="ctl.pulls" class="hidden text-xs whitespace-nowrap text-faint-foreground @[380px]:inline">Checked {{ shortTime(ctl.pulls.fetched_at) === 'now' ? 'just now' : `${shortTime(ctl.pulls.fetched_at)} ago` }}</span>
        <button type="button" class="grid size-7 shrink-0 place-items-center rounded-lg hover:bg-accent hover:text-foreground" title="Check again" aria-label="Check pull requests again" data-testid="pulls-refresh" :disabled="ctl.pullsLoading" @click="loadPulls(true)">
          <RefreshCw :size="13" :class="ctl.pullsLoading && 'animate-spin'" />
        </button>
      </template>
      <p v-if="!ctl.pulls" :class="EMPTY">Asking GitHub…</p>
      <p v-else-if="ctl.pulls.error" class="selectable" :class="EMPTY" data-testid="pulls-error">Could not read pull requests: {{ ctl.pulls.error }}</p>
      <p v-else-if="!ctl.pulls.pulls.length" :class="EMPTY" data-testid="pulls-empty">No open pull requests.</p>
      <div v-else data-testid="pulls">
        <div v-for="p in ctl.pulls.pulls" :key="p.number" data-testid="pull" :data-number="p.number" :data-checks="p.checks_state">
          <!-- Unless the panel is wide, the review and checks sit under the title, so the title keeps its room. -->
          <button type="button" class="flex w-full flex-wrap items-center gap-x-3 gap-y-0.5 rounded-lg px-2 py-2 text-left hover:bg-secondary" :aria-expanded="openPull === p.number" data-testid="pull-row" @click="openPull = openPull === p.number ? 0 : p.number">
            <span class="min-w-0 flex-1 basis-[240px]">
              <span class="flex items-center gap-2">
                <span class="shrink-0 text-muted-foreground tabular-nums">#{{ p.number }}</span>
                <span class="truncate">{{ p.title }}</span>
                <span v-if="p.draft" class="shrink-0 rounded-[5px] border border-border px-1.5 text-[11px] leading-[16px] text-muted-foreground">Draft</span>
              </span>
              <span class="block truncate text-[13px] leading-[18px] text-muted-foreground">
                <span class="font-mono text-xs">{{ p.branch }}</span> · {{ p.author }}<template v-if="workerOf(p)"> · worker {{ workerOf(p)!.name }}</template> · {{ shortTime(p.updated_at) }}
              </span>
            </span>
            <span v-if="p.mergeable === 'conflicts' || REVIEW[p.review] || CHECKS[p.checks_state]" class="flex min-w-0 flex-wrap items-center gap-x-2.5 text-[13px] leading-[18px] text-muted-foreground">
              <span v-if="p.mergeable === 'conflicts'" class="shrink-0 text-destructive" data-testid="pull-conflicts">Conflicts</span>
              <span v-if="REVIEW[p.review]" class="shrink-0" data-testid="pull-review">{{ REVIEW[p.review] }}</span>
              <span v-if="CHECKS[p.checks_state]" class="flex shrink-0 items-center gap-1.5" data-testid="pull-checks">
                <i class="size-1.5 rounded-full" :class="CHECKS[p.checks_state]!.dot" />{{ CHECKS[p.checks_state]!.text }}
              </span>
            </span>
          </button>
          <div v-if="openPull === p.number" class="px-2 pt-1 pb-3" data-testid="pull-detail">
            <p v-if="!p.checks.length" class="text-[13px] text-muted-foreground">No checks ran on this pull request.</p>
            <div v-for="c in p.checks" :key="c.name" class="flex h-7 items-center gap-2 text-[13px]" data-testid="pull-check" :data-state="c.state">
              <i class="size-1.5 shrink-0 rounded-full" :class="CHECK_DOT[c.state]" />
              <span class="min-w-0 flex-1 truncate">{{ c.name }}</span>
              <span class="shrink-0 text-muted-foreground">{{ CHECK_WORD[c.state] }}</span>
              <button v-if="c.url" type="button" class="grid size-6 shrink-0 place-items-center rounded-md text-muted-foreground hover:bg-accent hover:text-foreground" :title="c.url" :aria-label="`Open ${c.name} in the browser`" @click="external(c.url)"><ExternalLink :size="12" /></button>
            </div>
            <div class="mt-2 flex flex-wrap items-center gap-x-2 gap-y-1.5 text-[13px] leading-[18px] text-muted-foreground">
              <UiButton size="sm" data-testid="pull-open" :title="p.url" @click="external(p.url)"><ExternalLink :size="13" />Open in browser</UiButton>
              <span class="min-w-0">{{ p.mergeable === 'yes' ? 'Can be merged.' : p.mergeable === 'conflicts' ? 'Has conflicts with its base branch.' : '' }} Bosun only reads pull requests here.</span>
            </div>
          </div>
        </div>
      </div>
    </PanelSection>

    <PanelSection id="commands" title="Run commands" :count="project.run_commands.length">
      <template v-if="!project.run_commands.length">
        <p :class="EMPTY" data-testid="commands-empty">
          <template v-if="ctl.suggested.length">This project looks like it runs with:</template>
          <template v-else>None set. <button type="button" class="text-foreground underline decoration-border underline-offset-2 hover:decoration-foreground" @click="settings">Add one in Settings</button>.</template>
        </p>
        <div v-for="s in ctl.suggested" :key="s.command" class="flex items-center gap-2 px-2 py-1" data-testid="panel-command-suggested">
          <span class="selectable min-w-0 flex-1 truncate font-mono text-xs">{{ s.command }}</span>
          <UiButton size="xs" data-testid="panel-command-add" @click="addCommand(s)">Add</UiButton>
        </div>
      </template>
      <div v-else data-testid="commands">
        <div v-for="c in ctl.commands" :key="c.name" data-testid="command" :data-name="c.name" :data-status="c.status">
          <div class="flex items-center gap-2 px-2 py-2">
            <i class="size-1.5 shrink-0 rounded-full" :class="c.status === 'failed' ? 'bg-destructive' : (DOT[c.status] ?? 'bg-faint-foreground')" />
            <span class="min-w-0 flex-1">
              <span class="flex items-center gap-2">
                <span class="truncate">{{ c.name }}</span>
                <span class="shrink-0 text-[13px] text-muted-foreground" data-testid="command-status">{{ c.status === 'running' ? 'Running' : c.status === 'failed' ? `Failed (exit ${c.exit_code})` : c.started_at ? 'Stopped' : 'Not started' }}</span>
                <button v-for="port in c.ports" :key="port" type="button" class="shrink-0 text-[13px] text-link hover:underline" data-testid="command-port" :title="`Open localhost:${port} in the Browser section`" @click="host && bot && openInPane(host, bot.id, `localhost:${port}`)">localhost:{{ port }}</button>
              </span>
              <span v-if="c.command !== c.name" class="selectable block truncate font-mono text-xs leading-[18px] text-faint-foreground">{{ c.command }}</span>
            </span>
            <UiButton v-if="c.term_id" size="sm" variant="ghost" :aria-pressed="logOf === c.name" data-testid="command-log-toggle" @click="toggleLog(c.name)">{{ logOf === c.name ? 'Hide log' : 'Log' }}</UiButton>
            <UiButton v-if="c.status === 'running'" size="sm" data-testid="command-stop" @click="stopCommand(c.name)">Stop</UiButton>
            <UiButton v-else size="sm" data-testid="command-start" @click="start(c.name)">Start</UiButton>
          </div>
          <pre v-if="logOf === c.name" ref="logBox" class="selectable scroll mx-2 mb-2 max-h-56 min-h-10 rounded-lg bg-card px-3 py-2 font-mono text-xs leading-[18px] whitespace-pre-wrap" data-testid="command-log">{{ logText || 'No output yet.' }}</pre>
        </div>
      </div>
      <p v-if="ctl.error" class="selectable px-2 pt-2 text-[13px] text-destructive" data-testid="commands-error">{{ ctl.error }}</p>
    </PanelSection>

    <PanelSection id="items" title="Items" :count="items.filter((i) => i.status !== 'done').length">
      <p v-if="!groups.length" :class="EMPTY">Nothing tracked.</p>
      <div v-for="g in groups" :key="g.status" class="pb-2 last:pb-0" :data-group="g.status">
        <div class="flex h-7 items-center gap-1.5 px-2 text-[13px] text-muted-foreground">
          <i v-if="g.status === 'needs_you'" class="size-1.5 rounded-full bg-warning" />
          {{ g.label }} · {{ g.items.length }}
        </div>
        <div v-for="i in g.items" :key="i.id" class="px-2 py-1.5" data-testid="overview-item">
          <div :class="g.status === 'done' && 'text-muted-foreground'">{{ i.title }}</div>
          <p v-if="i.body" class="selectable text-[13px] leading-[18px] whitespace-pre-wrap text-muted-foreground">{{ i.body }}</p>
        </div>
      </div>
    </PanelSection>

    <PanelSection id="activity" title="Activity">
      <p v-if="!activity.length" :class="EMPTY">Nothing yet.</p>
      <div v-for="a in activity" :key="a.key" class="flex min-h-7 items-baseline gap-3 px-2 py-1 text-[13px] leading-[18px]" data-testid="overview-activity">
        <span class="min-w-0 flex-1 truncate">{{ a.text }}</span>
        <span v-if="a.detail" class="hidden shrink-0 font-mono text-xs text-faint-foreground @[380px]:inline">{{ a.detail }}</span>
        <span class="w-10 shrink-0 text-right text-xs text-faint-foreground">{{ shortTime(a.at) }}</span>
      </div>
    </PanelSection>

    <PanelSection id="worktrees" title="Worktrees" :count="git?.worktrees.length">
      <template v-if="stale" #actions>
        <UiButton size="xs" :variant="pruning ? 'destructive' : 'ghost'" data-testid="worktrees-prune" @click="prune" @blur="pruning = false">
          {{ pruning ? `Forget ${stale} whose ${stale === 1 ? 'folder is' : 'folders are'} gone?` : 'Prune stale' }}
        </UiButton>
      </template>
      <p v-if="!git" :class="EMPTY">Reading the repo…</p>
      <div v-for="t in git?.worktrees ?? []" :key="t.path" class="flex min-h-11 items-center gap-3 px-2 py-1.5" data-testid="overview-worktree" :data-branch="t.branch" :data-stale="t.stale" :title="t.path">
        <span class="min-w-0 flex-1">
          <span class="block truncate">{{ t.main ? 'Project folder' : tail(t.path) }}</span>
          <span class="block truncate text-[13px] leading-[18px] text-muted-foreground">
            <span class="font-mono text-xs">{{ t.branch || 'no branch' }}</span>
            <template v-if="t.stale"> · its folder is gone</template>
            <template v-else> · <span class="font-mono text-xs">{{ t.head }}</span><template v-if="t.changed"> · {{ t.changed }} changed</template></template>
          </span>
        </span>
        <span class="shrink-0 text-[13px] text-muted-foreground">{{ t.main ? '' : t.worker_id ? `Worker ${workers.find((w) => w.id === t.worker_id)?.name ?? ''}` : 'Not made by Bosun' }}</span>
        <span v-if="t.insertions || t.deletions" class="shrink-0 text-xs tabular-nums" data-testid="worktree-diff"><span class="text-success">+{{ t.insertions }}</span> <span class="text-destructive">−{{ t.deletions }}</span></span>
      </div>
    </PanelSection>
  </section>
</template>
