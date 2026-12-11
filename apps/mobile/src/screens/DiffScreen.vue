<script setup lang="ts">
// Everything a worker changed since it left the default branch, as one unified diff. Read only.
import type { GitDiff } from '@bosun/client'
import { ChevronDown, ChevronRight } from 'lucide-vue-next'
import { computed, ref, watch } from 'vue'
import TopBar from '../components/TopBar.vue'
import { type Screen, app, hostOf } from '../store'

const props = defineProps<{ screen: Extract<Screen, { name: 'diff' }> }>()
const host = computed(() => hostOf(props.screen.host))
const worker = computed(() => host.value?.workers.find((w) => w.id === props.screen.workerId) ?? null)
const diff = ref<GitDiff | null>(null)
const error = ref('')
const closed = ref<string[]>([])

async function load(): Promise<void> {
  if (!host.value) return
  try {
    diff.value = await host.value.client.call('git.diff', { project_id: props.screen.projectId, worker_id: props.screen.workerId, kind: 'base' })
    error.value = ''
  } catch (e) {
    error.value = (e as Error).message
  }
}
watch(() => [props.screen.workerId, app.gitTick], () => void load(), { immediate: true })

const total = computed(() => (diff.value?.files ?? []).reduce((n, f) => ({ add: n.add + f.insertions, del: n.del + f.deletions }), { add: 0, del: 0 }))
function toggle(path: string): void {
  const i = closed.value.indexOf(path)
  if (i >= 0) closed.value.splice(i, 1)
  else closed.value.push(path)
}
const SIGN: Record<string, string> = { '+': '+', '-': '−' }
</script>

<template>
  <div class="flex h-full flex-col bg-background" data-testid="diff">
    <TopBar :title="worker?.name ?? 'Changes'" :subtitle="diff ? `${diff.files.length} ${diff.files.length === 1 ? 'file' : 'files'} · +${total.add} −${total.del}` : worker?.branch" />
    <div class="scroll min-h-0 flex-1 overflow-y-auto pb-8">
      <p v-if="error" class="px-4 pt-6 text-[15px] text-destructive" data-testid="diff-error">{{ error }}</p>
      <p v-else-if="!diff" class="px-4 pt-10 text-center text-muted-foreground">Reading the changes…</p>
      <p v-else-if="!diff.files.length" class="px-4 pt-10 text-center text-muted-foreground" data-testid="diff-empty">No changes yet.</p>
      <section v-for="f in diff?.files ?? []" :key="f.path" class="border-b border-border" data-testid="diff-file" :data-path="f.path">
        <button type="button" class="press sticky top-0 z-10 flex min-h-11 w-full items-center gap-2 bg-background px-3 text-left" @click="toggle(f.path)">
          <component :is="closed.includes(f.path) ? ChevronRight : ChevronDown" :size="16" :stroke-width="1.75" class="shrink-0 text-muted-foreground" />
          <span class="min-w-0 flex-1 truncate font-mono text-[13px]" style="direction: rtl; text-align: left">&lrm;{{ f.path }}</span>
          <span class="shrink-0 text-[13px] tabular-nums"><span class="text-success">+{{ f.insertions }}</span> <span class="text-destructive">−{{ f.deletions }}</span></span>
        </button>
        <div v-if="!closed.includes(f.path)" class="overflow-x-auto">
          <p v-if="f.binary" class="px-4 py-2 text-[14px] text-muted-foreground">A binary file.</p>
          <div v-else class="w-max min-w-full font-mono text-[12px] leading-[18px]">
            <template v-for="(h, hi) in f.hunks" :key="hi">
              <div class="bg-secondary px-3 py-0.5 text-faint-foreground">{{ h.header }}</div>
              <div
                v-for="(l, li) in h.lines" :key="li" class="selectable flex whitespace-pre" data-testid="diff-line" :data-kind="l.kind"
                :class="l.kind === '+' ? 'bg-success/12' : l.kind === '-' ? 'bg-destructive/12' : ''">
                <span class="w-9 shrink-0 pr-1.5 text-right text-faint-foreground select-none">{{ l.new ?? l.old ?? '' }}</span>
                <span class="w-4 shrink-0 text-center select-none" :class="l.kind === '+' ? 'text-success' : l.kind === '-' ? 'text-destructive' : ''">{{ SIGN[l.kind] ?? '' }}</span>
                <span class="pr-3">{{ l.text }}</span>
              </div>
            </template>
          </div>
        </div>
      </section>
      <p v-if="diff?.truncated" class="px-4 pt-3 text-[13px] text-muted-foreground">The diff is long. Only the first part is shown.</p>
    </div>
  </div>
</template>
