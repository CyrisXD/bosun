<script setup lang="ts">
// A project's folds on the panel's Overview: the manager's workers (and how new ones start), the
// repo's open pull requests, and its run commands to start and stop.
import type { PullRequest, Worker } from '@bosun/client'
import { UiButton } from '@bosun/ui'
import { Bot, ExternalLink, GitPullRequest, Play, RefreshCw } from 'lucide-vue-next'
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { addCommand, commandLog, ctl, loadCommands, loadPulls, startCommand, stopCommand } from '../lib/control'
import { openInPane } from '../lib/pane'
import { reviewWorker } from '../lib/source'
import { shortTime } from '@bosun/ui/lib/time'
import { costLine, costShort, live } from '../lib/usage'
import PanelSection from './panel/PanelSection.vue'
import { RUNNING, openFold, openWorker, refreshGit, selectedBot, selectedGit, selectedHost, selectedProject } from '../store'
import SectionWorkers from './settings/SectionWorkers.vue'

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
const DOT: Record<string, string> = { working: 'bg-success', waiting: 'bg-warning', failed: 'bg-destructive', running: 'bg-success' }
const treeOf = (workerId: string) => git.value?.worktrees.find((t) => t.worker_id === workerId)

// ---- reading: when the project comes on screen, then on the daemon's signals and a slow clock ----
function read(): void {
  if (!host.value || !project.value) return
  void refreshGit(host.value, project.value.id)
  void loadCommands()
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
// A new or removed worker: read the kept pull requests again, which links each to its worker.
watch(() => workers.value.map((w) => w.id).join(), () => void loadPulls())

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

const settings = (): void => openFold('project')

// ---- what each folded row says ----
const plural = (n: number, one: string): string => `${n} ${one}${n === 1 ? '' : 's'}`
const workersSummary = computed(() => {
  const n = workers.value.filter((w) => RUNNING.includes(w.status)).length
  const waiting = workers.value.filter((w) => w.status === 'waiting').length
  return waiting ? `${waiting} waiting` : n ? `${n} running` : workers.value.length ? 'None running' : 'None yet'
})
/** The daemon's usual reasons, short; anything else is "Could not read" (the fold says why). */
function pullsTrouble(error: string): string {
  if (error.includes('no GitHub remote')) return 'Not on GitHub'
  if (error.includes('Not signed in')) return 'Not signed in'
  if (error.includes('not installed')) return 'gh not installed'
  return 'Could not read'
}
const pullsSummary = computed(() => (!ctl.pulls ? '' : ctl.pulls.error ? pullsTrouble(ctl.pulls.error) : ctl.pulls.pulls.length ? `${ctl.pulls.pulls.length} open` : 'None open'))
const runSummary = computed(() => {
  const on = ctl.commands.filter((c) => c.status === 'running')
  if (on.length) return on.map((c) => c.name).join(', ') + ' running'
  return project.value?.run_commands.length ? plural(project.value.run_commands.length, 'command') : 'None set'
})
/** A line that says a section has nothing in it. */
const EMPTY = 'px-2 text-[13px] leading-[18px] text-muted-foreground'
</script>

<template>
  <section v-if="project && bot" class="contents" data-testid="project-overview">
    <PanelSection id="workers" title="Workers" :icon="Bot" :summary="workersSummary" :warn="workers.some((w) => w.status === 'waiting')">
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
      <h4 class="px-2 pt-4 pb-2 text-[13px] text-muted-foreground">How new workers start</h4>
      <div data-testid="workers-defaults"><SectionWorkers :host="host!" :bot="bot" /></div>
    </PanelSection>

    <PanelSection id="pulls" title="Pull requests" :icon="GitPullRequest" :summary="pullsSummary">
      <template #actions>
        <span v-if="ctl.pulls" class="hidden text-xs whitespace-nowrap text-faint-foreground @[380px]:inline">Checked {{ shortTime(ctl.pulls.fetched_at) === 'now' ? 'just now' : `${shortTime(ctl.pulls.fetched_at)} ago` }}</span>
        <button type="button" class="grid size-7 shrink-0 place-items-center rounded-lg hover:bg-accent hover:text-foreground" title="Check again" aria-label="Check pull requests again" data-testid="pulls-refresh" :disabled="ctl.pullsLoading" @click="loadPulls(true)">
          <RefreshCw :size="13" :class="ctl.pullsLoading && 'animate-spin'" />
        </button>
      </template>
      <p v-if="!ctl.pulls" :class="EMPTY">Asking GitHub…</p>
      <p v-else-if="ctl.pulls.error" class="selectable" :class="EMPTY" data-testid="pulls-error">{{ pullsTrouble(ctl.pulls.error) === 'Could not read' ? `Could not read pull requests: ${ctl.pulls.error}` : ctl.pulls.error }}</p>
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

    <PanelSection id="commands" title="Run" :icon="Play" :summary="runSummary">
      <template #actions>
        <button type="button" class="no-drag h-7 rounded-md px-2 hover:bg-secondary hover:text-foreground" data-testid="commands-edit" @click="settings">Edit</button>
      </template>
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

  </section>
</template>
