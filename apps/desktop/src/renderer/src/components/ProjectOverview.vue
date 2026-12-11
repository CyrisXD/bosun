<script setup lang="ts">
// A project's Overview tab, its control page: the manager's workers, the repo's open pull
// requests, run commands to start and stop, tracked items, what happened lately, and worktrees.
import type { ItemStatus, PullRequest, Worker } from '@bosun/client'
import { UiButton } from '@bosun/ui'
import { ExternalLink, RefreshCw } from 'lucide-vue-next'
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { commandLog, ctl, loadCommands, loadCommits, loadPulls, startCommand, stopCommand } from '../lib/control'
import { reviewWorker } from '../lib/source'
import { shortTime } from '@bosun/ui/lib/time'
import { costLine, costShort, live } from '../lib/usage'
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

// ---- activity: commits, workers and routine runs, newest first ----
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
const H2 = 'flex h-8 items-center gap-2 text-[13px] text-muted-foreground'
const LIST = 'divide-y divide-border rounded-xl border border-border'
</script>

<template>
  <section v-if="project && bot" class="min-w-0" data-testid="project-overview">
    <div>
      <div class="w-full px-5 pt-1 pb-6">
        <!-- Workers -->
        <h2 :class="H2">Workers</h2>
        <p v-if="!workers.length" class="text-muted-foreground" data-testid="overview-no-workers">No workers yet. Ask {{ bot.name }} in chat to start one.</p>
        <div v-else :class="LIST">
          <div v-for="w in workers" :key="w.id" class="px-4 py-2.5" data-testid="overview-worker" :data-status="w.status" :data-name="w.name">
            <div class="flex items-center gap-2">
              <i class="size-1.5 shrink-0 rounded-full" :class="DOT[w.status] ?? 'bg-faint-foreground'" />
              <span class="truncate font-medium">{{ w.name }}</span>
              <span class="shrink-0 text-[13px] text-muted-foreground capitalize">{{ w.status }}</span>
              <span class="min-w-0 flex-1 truncate font-mono text-xs text-faint-foreground">{{ w.branch }}</span>
              <span v-if="treeOf(w.id) && (treeOf(w.id)!.insertions || treeOf(w.id)!.deletions)" class="shrink-0 text-xs tabular-nums" data-testid="overview-worker-diff">
                <span class="text-success">+{{ treeOf(w.id)!.insertions }}</span> <span class="text-destructive">−{{ treeOf(w.id)!.deletions }}</span>
              </span>
              <span v-if="live.workers[w.id]" class="shrink-0 text-xs text-muted-foreground tabular-nums" :title="costLine(live.workers[w.id]!)" data-testid="overview-worker-cost">{{ costShort(live.workers[w.id]) }}</span>
              <span class="w-9 shrink-0 text-right text-xs text-faint-foreground" title="Started">{{ shortTime(w.created_at) }}</span>
            </div>
            <p v-if="w.task || w.status_line" class="selectable mt-0.5 line-clamp-2 pl-3.5 text-[13px] leading-[18px] text-muted-foreground" data-testid="overview-worker-task">{{ w.task || w.status_line }}</p>
            <div class="mt-1.5 flex flex-wrap items-center gap-1 pl-2">
              <UiButton size="xs" variant="ghost" data-testid="overview-terminal" @click="terminal(w.id)">Terminal</UiButton>
              <UiButton v-if="treeOf(w.id)" size="xs" variant="ghost" data-testid="overview-review" @click="reviewWorker(w.id)">Review changes</UiButton>
              <template v-if="RUNNING.includes(w.status)">
                <UiButton size="xs" variant="ghost" data-testid="overview-message" @click="messaging = messaging === w.id ? '' : w.id">Message</UiButton>
                <UiButton size="xs" variant="ghost" data-testid="overview-stop" @click="stopWorker(w)">Stop</UiButton>
              </template>
              <UiButton v-else-if="treeOf(w.id)" size="xs" :variant="removing === w.id ? 'destructive' : 'ghost'" data-testid="overview-remove" @click="removeWorker(w)" @blur="removing = ''">
                {{ removing === w.id ? 'Remove its worktree and branch?' : 'Remove worktree' }}
              </UiButton>
            </div>
            <form v-if="messaging === w.id" class="mt-1.5 flex items-center gap-1.5 pl-3.5" @submit.prevent="sendMessage(w)">
              <input v-model="messageText" class="selectable h-7 min-w-0 flex-1 rounded-lg border border-input bg-transparent px-2 text-[13px] outline-none placeholder:text-faint-foreground focus:border-ring" :placeholder="`Tell ${w.name} something`" :aria-label="`Message to ${w.name}`" data-testid="overview-message-text" autofocus />
              <UiButton size="sm" variant="primary" type="submit" data-testid="overview-message-send" :disabled="!messageText.trim()">Send</UiButton>
            </form>
          </div>
        </div>
        <p v-if="workerError" class="selectable pt-2 text-[13px] text-destructive" data-testid="overview-error">{{ workerError }}</p>

        <!-- Pull requests -->
        <h2 :class="H2" class="mt-7">
          Pull requests
          <span v-if="ctl.pulls?.pulls.length" class="tabular-nums">{{ ctl.pulls.pulls.length }}</span>
          <span class="ml-auto text-xs text-faint-foreground">{{ ctl.pulls ? `Checked ${shortTime(ctl.pulls.fetched_at) === 'now' ? 'just now' : `${shortTime(ctl.pulls.fetched_at)} ago`}` : '' }}</span>
          <button type="button" class="grid size-7 place-items-center rounded-lg hover:bg-accent hover:text-foreground" title="Check again" aria-label="Check pull requests again" data-testid="pulls-refresh" :disabled="ctl.pullsLoading" @click="loadPulls(true)">
            <RefreshCw :size="13" :class="ctl.pullsLoading && 'animate-spin'" />
          </button>
        </h2>
        <p v-if="!ctl.pulls" class="text-muted-foreground">Asking GitHub…</p>
        <p v-else-if="ctl.pulls.error" class="selectable text-muted-foreground" data-testid="pulls-error">Could not read pull requests: {{ ctl.pulls.error }}</p>
        <p v-else-if="!ctl.pulls.pulls.length" class="text-muted-foreground" data-testid="pulls-empty">No open pull requests.</p>
        <div v-else :class="LIST" data-testid="pulls">
          <div v-for="p in ctl.pulls.pulls" :key="p.number" data-testid="pull" :data-number="p.number" :data-checks="p.checks_state">
            <button type="button" class="flex w-full items-center gap-2 px-4 py-2.5 text-left hover:bg-secondary" :aria-expanded="openPull === p.number" data-testid="pull-row" @click="openPull = openPull === p.number ? 0 : p.number">
              <span class="min-w-0 flex-1">
                <span class="flex items-center gap-2">
                  <span class="shrink-0 text-muted-foreground tabular-nums">#{{ p.number }}</span>
                  <span class="truncate">{{ p.title }}</span>
                  <span v-if="p.draft" class="shrink-0 rounded-[5px] border border-border px-1.5 text-[11px] leading-[16px] text-muted-foreground">Draft</span>
                </span>
                <span class="block truncate text-[13px] leading-[18px] text-muted-foreground">
                  <span class="font-mono text-xs">{{ p.branch }}</span> · {{ p.author }}<template v-if="workerOf(p)"> · worker {{ workerOf(p)!.name }}</template> · {{ shortTime(p.updated_at) }}
                </span>
              </span>
              <span v-if="p.mergeable === 'conflicts'" class="shrink-0 text-[13px] text-destructive" data-testid="pull-conflicts">Conflicts</span>
              <span v-if="REVIEW[p.review]" class="shrink-0 text-[13px] text-muted-foreground" data-testid="pull-review">{{ REVIEW[p.review] }}</span>
              <span v-if="CHECKS[p.checks_state]" class="flex shrink-0 items-center gap-1.5 text-[13px] text-muted-foreground" data-testid="pull-checks">
                <i class="size-1.5 rounded-full" :class="CHECKS[p.checks_state]!.dot" />{{ CHECKS[p.checks_state]!.text }}
              </span>
            </button>
            <div v-if="openPull === p.number" class="px-4 pb-3" data-testid="pull-detail">
              <p v-if="!p.checks.length" class="text-[13px] text-muted-foreground">No checks ran on this pull request.</p>
              <div v-for="c in p.checks" :key="c.name" class="flex h-7 items-center gap-2 text-[13px]" data-testid="pull-check" :data-state="c.state">
                <i class="size-1.5 shrink-0 rounded-full" :class="CHECK_DOT[c.state]" />
                <span class="min-w-0 flex-1 truncate">{{ c.name }}</span>
                <span class="shrink-0 text-muted-foreground">{{ CHECK_WORD[c.state] }}</span>
                <button v-if="c.url" type="button" class="grid size-6 shrink-0 place-items-center rounded-md text-muted-foreground hover:bg-accent hover:text-foreground" :title="c.url" :aria-label="`Open ${c.name} in the browser`" @click="external(c.url)"><ExternalLink :size="12" /></button>
              </div>
              <div class="mt-2 flex items-center gap-2 text-[13px] text-muted-foreground">
                <UiButton size="sm" data-testid="pull-open" :title="p.url" @click="external(p.url)"><ExternalLink :size="13" />Open in browser</UiButton>
                <span>{{ p.mergeable === 'yes' ? 'Can be merged.' : p.mergeable === 'conflicts' ? 'Has conflicts with its base branch.' : '' }} Bosun only reads pull requests here.</span>
              </div>
            </div>
          </div>
        </div>

        <!-- Run commands -->
        <h2 :class="H2" class="mt-7">Run commands</h2>
        <p v-if="!project.run_commands.length" class="text-muted-foreground" data-testid="commands-empty">
          None set. <button type="button" class="text-foreground underline decoration-border underline-offset-2 hover:decoration-foreground" @click="settings">Add one in Settings</button>.
        </p>
        <div v-else :class="LIST" data-testid="commands">
          <div v-for="c in ctl.commands" :key="c.name" data-testid="command" :data-name="c.name" :data-status="c.status">
            <div class="flex items-center gap-2 px-4 py-2.5">
              <i class="size-1.5 shrink-0 rounded-full" :class="c.status === 'failed' ? 'bg-destructive' : (DOT[c.status] ?? 'bg-faint-foreground')" />
              <span class="min-w-0 flex-1">
                <span class="flex items-center gap-2">
                  <span class="truncate">{{ c.name }}</span>
                  <span class="shrink-0 text-[13px] text-muted-foreground" data-testid="command-status">{{ c.status === 'running' ? 'Running' : c.status === 'failed' ? `Failed (exit ${c.exit_code})` : c.started_at ? 'Stopped' : 'Not started' }}</span>
                  <button v-for="port in c.ports" :key="port" type="button" class="shrink-0 text-[13px] text-link hover:underline" data-testid="command-port" :title="`Open http://localhost:${port} in the browser`" @click="external(`http://localhost:${port}`)">localhost:{{ port }}</button>
                </span>
                <span v-if="c.command !== c.name" class="selectable block truncate font-mono text-xs leading-[18px] text-faint-foreground">{{ c.command }}</span>
              </span>
              <UiButton v-if="c.term_id" size="sm" variant="ghost" :aria-pressed="logOf === c.name" data-testid="command-log-toggle" @click="toggleLog(c.name)">{{ logOf === c.name ? 'Hide log' : 'Log' }}</UiButton>
              <UiButton v-if="c.status === 'running'" size="sm" data-testid="command-stop" @click="stopCommand(c.name)">Stop</UiButton>
              <UiButton v-else size="sm" data-testid="command-start" @click="start(c.name)">Start</UiButton>
            </div>
            <pre v-if="logOf === c.name" ref="logBox" class="selectable scroll mx-4 mb-3 max-h-56 min-h-10 rounded-lg bg-card px-3 py-2 font-mono text-xs leading-[18px] whitespace-pre-wrap" data-testid="command-log">{{ logText || 'No output yet.' }}</pre>
          </div>
        </div>
        <p v-if="ctl.error" class="selectable pt-2 text-[13px] text-destructive" data-testid="commands-error">{{ ctl.error }}</p>

        <!-- Items -->
        <h2 :class="H2" class="mt-7">Items</h2>
        <p v-if="!groups.length" class="text-muted-foreground">Nothing tracked.</p>
        <div v-for="g in groups" :key="g.status" class="pb-4" :data-group="g.status">
          <div class="flex h-7 items-center gap-1.5 text-[13px] text-muted-foreground">
            <i v-if="g.status === 'needs_you'" class="size-1.5 rounded-full bg-warning" />
            {{ g.label }} · {{ g.items.length }}
          </div>
          <div :class="LIST">
            <div v-for="i in g.items" :key="i.id" class="px-4 py-2.5" data-testid="overview-item">
              <div :class="g.status === 'done' && 'text-muted-foreground'">{{ i.title }}</div>
              <p v-if="i.body" class="selectable text-[13px] leading-[18px] whitespace-pre-wrap text-muted-foreground">{{ i.body }}</p>
            </div>
          </div>
        </div>

        <!-- Activity -->
        <h2 :class="H2" class="mt-3">Activity</h2>
        <p v-if="!activity.length" class="text-muted-foreground">Nothing yet.</p>
        <div v-else :class="LIST">
          <div v-for="a in activity" :key="a.key" class="flex min-h-9 items-baseline gap-3 px-4 py-1.5" data-testid="overview-activity">
            <span class="min-w-0 flex-1 truncate">{{ a.text }}</span>
            <span v-if="a.detail" class="shrink-0 font-mono text-xs text-faint-foreground">{{ a.detail }}</span>
            <span class="w-10 shrink-0 text-right text-xs text-faint-foreground">{{ shortTime(a.at) }}</span>
          </div>
        </div>

        <!-- Worktrees -->
        <h2 :class="H2" class="mt-7">
          Worktrees
          <UiButton v-if="stale" size="xs" :variant="pruning ? 'destructive' : 'ghost'" class="ml-auto" data-testid="worktrees-prune" @click="prune" @blur="pruning = false">
            {{ pruning ? `Forget ${stale} whose ${stale === 1 ? 'folder is' : 'folders are'} gone?` : 'Prune stale' }}
          </UiButton>
        </h2>
        <p v-if="!git" class="text-muted-foreground">Reading the repo…</p>
        <div v-else :class="LIST">
          <div v-for="t in git.worktrees" :key="t.path" class="flex min-h-11 items-center gap-3 px-4 py-1.5" data-testid="overview-worktree" :data-branch="t.branch" :data-stale="t.stale" :title="t.path">
            <span class="min-w-0 flex-1">
              <span class="block truncate">{{ t.main ? 'Project folder' : tail(t.path) }}</span>
              <span class="block truncate text-[13px] leading-[18px] text-muted-foreground">
                <span class="font-mono text-xs">{{ t.branch || 'no branch' }}</span>
                <template v-if="t.stale"> · its folder is gone</template>
                <template v-else> · <span class="font-mono text-xs">{{ t.head }}</span><template v-if="t.changed"> · {{ t.changed }} changed</template></template>
              </span>
            </span>
            <span v-if="t.insertions || t.deletions" class="shrink-0 text-xs tabular-nums" data-testid="worktree-diff"><span class="text-success">+{{ t.insertions }}</span> <span class="text-destructive">−{{ t.deletions }}</span></span>
            <span class="shrink-0 text-[13px] text-muted-foreground">{{ t.main ? '' : t.worker_id ? `Worker ${workers.find((w) => w.id === t.worker_id)?.name ?? ''}` : 'Not made by Bosun' }}</span>
            <span v-if="t.insertions || t.deletions" class="shrink-0 text-xs tabular-nums"><span class="text-success">+{{ t.insertions }}</span> <span class="text-destructive">−{{ t.deletions }}</span></span>
          </div>
        </div>
      </div>
    </div>
  </section>
</template>
