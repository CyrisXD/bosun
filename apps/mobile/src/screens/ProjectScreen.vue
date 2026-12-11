<script setup lang="ts">
// One project, to look at: its workers, pull requests and items. Nothing here changes the repo.
import type { ProjectPulls, ProjectStatus, PullRequest } from '@bosun/client'
import { shortTime } from '@bosun/ui/lib/time'
import { ChevronRight, CircleCheck, CircleDashed, CircleX, GitBranch, MessageCircle, SquareTerminal } from 'lucide-vue-next'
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
    <div class="scroll min-h-0 flex-1 overflow-y-auto pb-8">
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
