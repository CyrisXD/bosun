<script setup lang="ts">
// One project, to look at, in the desktop panel's modes as a segmented strip: Overview (workers,
// pull requests, items), Files (read only) and Terminal. Nothing here changes the repo.
import type { FileEntry, FileText, ProjectPulls, ProjectStatus, PullRequest } from '@bosun/client'
import { shortTime } from '@bosun/ui/lib/time'
import { ChevronLeft, ChevronRight, CircleCheck, CircleDashed, CircleX, File, Folder, GitBranch, MessageCircle, SquareTerminal } from 'lucide-vue-next'
import { computed, ref, watch } from 'vue'
import TopBar from '../components/TopBar.vue'
import { RUNNING, type Screen, app, hostOf, openChat, push } from '../store'

const props = defineProps<{ screen: Extract<Screen, { name: 'project' }> }>()
const host = computed(() => hostOf(props.screen.host))
const project = computed(() => host.value?.projects.find((p) => p.id === props.screen.projectId) ?? null)
const bot = computed(() => host.value?.bots.find((b) => b.project_id === props.screen.projectId) ?? null)
const workers = computed(() => (host.value?.workers ?? []).filter((w) => w.project_id === props.screen.projectId).sort((a, b) => b.created_at - a.created_at))
const items = computed(() => (host.value?.items ?? []).filter((i) => i.bot_id === bot.value?.id && i.status !== 'done'))
const status = ref<ProjectStatus | null>(null)
const pulls = ref<ProjectPulls | null>(null)
const openPull = ref(0)
const MODES = [
  { id: 'overview', label: 'Overview' },
  { id: 'files', label: 'Files' },
  { id: 'terminal', label: 'Terminal' },
] as const
const mode = ref<(typeof MODES)[number]['id']>('overview')

// ---- Files: one folder at a time, a file opens as text ----
const dir = ref('')
const entries = ref<FileEntry[] | null>(null)
const file = ref<FileText | null>(null)
const fileError = ref('')
async function readDir(): Promise<void> {
  const h = host.value
  if (!h || mode.value !== 'files') return
  const path = dir.value
  const list = await h.client.call('file.tree', { project_id: props.screen.projectId, path }).catch((e: Error) => ((fileError.value = e.message), null))
  if (path === dir.value) entries.value = list
}
async function openEntry(e: FileEntry): Promise<void> {
  fileError.value = ''
  if (e.dir) return void ((dir.value = e.path), (entries.value = null), void readDir())
  file.value = await host.value!.client.call('file.read', { project_id: props.screen.projectId, path: e.path }).catch((err: Error) => ((fileError.value = err.message), null))
}
function up(): void {
  if (file.value) return void (file.value = null)
  dir.value = dir.value.split('/').slice(0, -1).join('/')
  entries.value = null
  void readDir()
}
watch([mode, () => app.gitTick], () => {
  void readDir()
  const f = file.value
  if (f && mode.value === 'files') void host.value?.client.call('file.read', { project_id: props.screen.projectId, path: f.path }).then((t) => file.value?.path === t.path && (file.value = t), () => {})
})

async function load(): Promise<void> {
  const h = host.value
  if (!h) return
  const id = props.screen.projectId
  void h.client.call('project.status', { id }).then((s) => (status.value = s), () => {})
  void h.client.call('project.pulls', { id }).then((p) => (pulls.value = p), () => {})
}
watch(() => [props.screen.projectId, app.gitTick, host.value?.state], () => void load(), { immediate: true })

const treeOf = (workerId: string) => status.value?.worktrees.find((t) => t.worker_id === workerId) ?? null
const WORKER: Record<string, string> = { working: 'Working', waiting: 'Waiting for input', done: 'Done', failed: 'Failed', stopped: 'Stopped' }
const ITEM: Record<string, string> = { needs_you: 'Needs you', in_progress: 'In progress', waiting: 'Waiting' }
const CHECKS: Record<string, string> = { passing: 'Checks pass', failing: 'Checks fail', pending: 'Checks running', none: 'No checks' }
const REVIEW: Record<string, string> = { approved: 'approved', changes_requested: 'changes requested', review_required: 'review needed' }
function pullLine(p: PullRequest): string {
  return [p.draft ? 'Draft' : '', CHECKS[p.checks_state] ?? '', REVIEW[p.review] ?? ''].filter(Boolean).join(' · ')
}
</script>

<template>
  <div class="flex h-full flex-col bg-background" data-testid="project" :data-project="project?.name">
    <TopBar :title="project?.name ?? 'Project'" :subtitle="status ? `${status.branch}${status.changed ? ` · ${status.changed} changed` : ''}` : ''">
      <button v-if="bot && host" type="button" class="press grid size-11 shrink-0 place-items-center rounded-full text-muted-foreground" aria-label="Chat" data-testid="project-chat" @click="openChat(host, { bot })">
        <MessageCircle :size="20" :stroke-width="1.75" />
      </button>
    </TopBar>
    <div class="flex gap-1 border-b border-border px-4 pb-2" role="tablist" aria-label="Project" data-testid="project-modes">
      <button
        v-for="m in MODES" :key="m.id" type="button" role="tab" class="press h-9 flex-1 rounded-lg text-[14px]" :class="mode === m.id ? 'bg-secondary font-medium text-foreground' : 'text-muted-foreground'"
        :aria-selected="mode === m.id" :data-mode="m.id" @click="mode = m.id">
        {{ m.label }}
      </button>
    </div>

    <div v-if="mode === 'files'" class="scroll min-h-0 flex-1 overflow-y-auto pb-8" data-testid="project-files" :data-dir="dir">
      <button v-if="dir || file" type="button" class="press flex h-11 w-full items-center gap-1.5 px-3 text-[15px] text-muted-foreground" data-testid="files-up" @click="up">
        <ChevronLeft :size="18" :stroke-width="1.75" /><span class="min-w-0 truncate">{{ file ? file.path : dir }}</span>
      </button>
      <p v-if="fileError" class="px-4 py-2 text-[15px] text-destructive">{{ fileError }}</p>
      <template v-if="file">
        <p v-if="file.binary || file.too_large" class="px-4 py-2 text-[15px] text-muted-foreground">{{ file.binary ? 'A binary file.' : 'Too large to show here.' }}</p>
        <pre v-else class="selectable px-4 py-2 font-mono text-[12px] leading-[18px] whitespace-pre-wrap break-words" data-testid="file-text">{{ file.text }}</pre>
      </template>
      <template v-else>
        <p v-if="entries && !entries.length" class="px-4 py-2 text-[15px] text-muted-foreground">An empty folder.</p>
        <button v-for="e in entries ?? []" :key="e.path" type="button" class="press flex min-h-11 w-full items-center gap-3 border-b border-border px-4 text-left" data-testid="file-entry" :data-path="e.path" @click="openEntry(e)">
          <component :is="e.dir ? Folder : File" :size="18" :stroke-width="1.75" class="shrink-0 text-muted-foreground" />
          <span class="min-w-0 flex-1 truncate text-[15px]">{{ e.name }}</span>
          <ChevronRight v-if="e.dir" :size="16" :stroke-width="1.75" class="shrink-0 text-faint-foreground" />
        </button>
      </template>
    </div>

    <div v-else-if="mode === 'terminal'" class="scroll min-h-0 flex-1 overflow-y-auto pb-8" data-testid="project-terminals">
      <p v-if="!workers.length" class="px-4 py-3 text-[15px] text-muted-foreground">No terminals. A worker's terminal shows here while it works.</p>
      <button v-for="w in workers" :key="w.id" type="button" class="press flex min-h-[60px] w-full items-center gap-3 border-b border-border px-4 text-left" data-testid="terminal-row" @click="push({ name: 'terminal', host: screen.host, workerId: w.id })">
        <SquareTerminal :size="18" :stroke-width="1.75" class="shrink-0 text-muted-foreground" />
        <span class="min-w-0 flex-1"><span class="block truncate font-medium">{{ w.name }}</span><span class="block truncate text-[14px] text-muted-foreground">{{ WORKER[w.status] ?? w.status }} · {{ w.branch }}</span></span>
        <ChevronRight :size="16" :stroke-width="1.75" class="shrink-0 text-faint-foreground" />
      </button>
    </div>

    <div v-else class="scroll min-h-0 flex-1 overflow-y-auto pb-8">
      <section class="pt-4" data-testid="project-workers">
        <h2 class="px-4 pb-1 text-[13px] text-muted-foreground">Workers</h2>
        <p v-if="!workers.length" class="px-4 py-2 text-[15px] text-muted-foreground">No workers. Ask the project manager to start one.</p>
        <div v-for="w in workers" :key="w.id" class="border-b border-border px-4 py-3" data-testid="worker" :data-worker="w.name" :data-status="w.status">
          <div class="flex items-center gap-2">
            <i class="size-2 shrink-0 rounded-full" :class="RUNNING.includes(w.status) ? 'bg-link' : w.status === 'failed' ? 'bg-destructive' : w.status === 'done' ? 'bg-success' : 'bg-faint-foreground'" />
            <span class="min-w-0 flex-1 truncate font-medium">{{ w.name }}</span>
            <span class="shrink-0 text-[13px] text-muted-foreground" data-testid="worker-state">{{ WORKER[w.status] ?? w.status }}</span>
          </div>
          <div class="mt-1 flex items-center gap-1.5 text-[14px] text-muted-foreground">
            <GitBranch :size="14" :stroke-width="1.75" class="shrink-0" /><span class="selectable min-w-0 truncate">{{ w.branch }}</span>
            <span v-if="treeOf(w.id)" class="ml-auto shrink-0 tabular-nums" data-testid="worker-stat">
              <span class="text-success">+{{ treeOf(w.id)!.insertions }}</span> <span class="text-destructive">−{{ treeOf(w.id)!.deletions }}</span>
              <template v-if="treeOf(w.id)!.changed"> · {{ treeOf(w.id)!.changed }} not committed</template>
            </span>
          </div>
          <p v-if="w.status_line || w.summary" class="mt-1 line-clamp-2 text-[14px] leading-[19px] text-muted-foreground">{{ w.summary || w.status_line }}</p>
          <div class="mt-2 flex gap-2">
            <button type="button" class="press flex h-11 flex-1 items-center justify-center gap-1.5 rounded-xl bg-secondary text-[15px]" data-testid="worker-diff" @click="push({ name: 'diff', host: screen.host, projectId: screen.projectId, workerId: w.id })">
              Changes<ChevronRight :size="16" :stroke-width="1.75" class="text-muted-foreground" />
            </button>
            <button type="button" class="press flex h-11 flex-1 items-center justify-center gap-1.5 rounded-xl bg-secondary text-[15px]" data-testid="worker-terminal" @click="push({ name: 'terminal', host: screen.host, workerId: w.id })">
              <SquareTerminal :size="16" :stroke-width="1.75" class="text-muted-foreground" />Terminal
            </button>
          </div>
        </div>
      </section>

      <section class="pt-5" data-testid="project-pulls">
        <h2 class="px-4 pb-1 text-[13px] text-muted-foreground">Pull requests</h2>
        <p v-if="pulls?.error" class="px-4 py-2 text-[15px] text-muted-foreground first-letter:uppercase">{{ pulls.error }}.</p>
        <p v-else-if="pulls && !pulls.pulls.length" class="px-4 py-2 text-[15px] text-muted-foreground">No open pull requests.</p>
        <div v-for="p in pulls?.pulls ?? []" :key="p.number" class="border-b border-border" data-testid="pull" :data-number="p.number">
          <button type="button" class="press flex min-h-[60px] w-full items-center gap-3 px-4 py-2 text-left" @click="openPull = openPull === p.number ? 0 : p.number">
            <component
              :is="p.checks_state === 'passing' ? CircleCheck : p.checks_state === 'failing' ? CircleX : CircleDashed" :size="20" :stroke-width="1.75" class="shrink-0"
              :class="p.checks_state === 'passing' ? 'text-success' : p.checks_state === 'failing' ? 'text-destructive' : 'text-muted-foreground'" />
            <span class="min-w-0 flex-1">
              <span class="block truncate font-medium">#{{ p.number }} {{ p.title }}</span>
              <span class="block truncate text-[14px] text-muted-foreground">{{ pullLine(p) }}</span>
            </span>
          </button>
          <div v-if="openPull === p.number" class="px-4 pb-3" data-testid="pull-checks">
            <div v-for="c in p.checks" :key="c.name" class="flex min-h-9 items-center gap-2 text-[14px]">
              <i class="size-1.5 shrink-0 rounded-full" :class="c.state === 'pass' ? 'bg-success' : c.state === 'fail' ? 'bg-destructive' : 'bg-faint-foreground'" />
              <span class="min-w-0 flex-1 truncate">{{ c.name }}</span><span class="text-muted-foreground">{{ c.state }}</span>
            </div>
            <p class="selectable pt-1 text-[13px] break-all text-muted-foreground">{{ p.branch }} · {{ p.url }}</p>
          </div>
        </div>
      </section>

      <section class="pt-5" data-testid="project-items">
        <h2 class="px-4 pb-1 text-[13px] text-muted-foreground">Items</h2>
        <p v-if="!items.length" class="px-4 py-2 text-[15px] text-muted-foreground">Nothing tracked.</p>
        <div v-for="i in items" :key="i.id" class="flex min-h-11 items-center gap-2.5 px-4 py-1.5" data-testid="project-item">
          <i class="size-2 shrink-0 rounded-full" :class="i.status === 'needs_you' ? 'bg-warning' : 'bg-faint-foreground'" />
          <span class="min-w-0 flex-1 truncate">{{ i.title }}</span>
          <span class="shrink-0 text-[13px] text-muted-foreground">{{ ITEM[i.status] ?? i.status }} · {{ shortTime(i.updated_at) }}</span>
        </div>
      </section>
    </div>
  </div>
</template>
