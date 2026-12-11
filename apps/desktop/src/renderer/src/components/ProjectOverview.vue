<script setup lang="ts">
// A project's Overview tab: the manager's workers and what it tracks, by status.
import type { ItemStatus } from '@bosun/client'
import { UiButton } from '@bosun/ui'
import { computed } from 'vue'
import { reviewWorker } from '../lib/source'
import { shortTime } from '../lib/time'
import { RUNNING, openWorker, selectedBot, selectedHost, selectedProject, setView } from '../store'
import ViewHeader from './ViewHeader.vue'

const bot = selectedBot
const host = selectedHost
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

const DOT: Record<string, string> = { working: 'bg-success', waiting: 'bg-warning', failed: 'bg-destructive' }

function open(id: string): void {
  setView('chat')
  openWorker(id)
}
</script>

<template>
  <section v-if="selectedProject && bot" class="flex min-w-0 flex-1 flex-col" data-testid="project-overview">
    <ViewHeader />
    <div class="scroll min-h-0 flex-1">
      <div class="mx-auto w-full max-w-3xl px-6 pt-2 pb-10">
        <h2 class="pb-2 text-[13px] text-muted-foreground">Workers</h2>
        <p v-if="!workers.length" class="text-muted-foreground" data-testid="overview-no-workers">No workers yet. Ask {{ bot.name }} in chat to start one.</p>
        <div v-else class="divide-y divide-border rounded-xl border border-border">
          <div v-for="w in workers" :key="w.id" class="flex h-[52px] items-center hover:bg-secondary">
            <button type="button" class="flex h-full min-w-0 flex-1 items-center gap-3 pl-4 text-left" data-testid="overview-worker" :data-status="w.status" @click="open(w.id)">
              <i class="size-1.5 shrink-0 rounded-full" :class="DOT[w.status] ?? 'bg-faint-foreground'" />
              <span class="min-w-0 flex-1">
                <span class="block truncate">{{ w.name }}</span>
                <span class="block truncate text-[13px] leading-[18px] text-muted-foreground">{{ w.branch }}<template v-if="w.status_line"> · {{ w.status_line }}</template></span>
              </span>
              <span class="shrink-0 text-[13px] text-muted-foreground capitalize">{{ w.status }}</span>
            </button>
            <UiButton size="sm" variant="ghost" class="mx-2" data-testid="overview-review" @click="reviewWorker(w.id)">Review changes</UiButton>
            <span class="w-10 shrink-0 pr-4 text-right text-xs text-faint-foreground">{{ shortTime(w.finished_at ?? w.created_at) }}</span>
          </div>
        </div>

        <h2 class="pt-8 pb-2 text-[13px] text-muted-foreground">Items</h2>
        <p v-if="!groups.length" class="text-muted-foreground">Nothing tracked.</p>
        <div v-for="g in groups" :key="g.status" class="pb-4" :data-group="g.status">
          <div class="flex h-7 items-center gap-1.5 text-[13px] text-muted-foreground">
            <i v-if="g.status === 'needs_you'" class="size-1.5 rounded-full bg-warning" />
            {{ g.label }} · {{ g.items.length }}
          </div>
          <div class="divide-y divide-border rounded-xl border border-border">
            <div v-for="i in g.items" :key="i.id" class="px-4 py-2.5" data-testid="overview-item">
              <div :class="g.status === 'done' && 'text-muted-foreground'">{{ i.title }}</div>
              <p v-if="i.body" class="selectable text-[13px] leading-[18px] whitespace-pre-wrap text-muted-foreground">{{ i.body }}</p>
            </div>
          </div>
        </div>
      </div>
    </div>
  </section>
</template>
