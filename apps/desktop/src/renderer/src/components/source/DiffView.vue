<script setup lang="ts">
// The diff on screen: a bar with what it is and how to show it, the list of files when there are
// several, and each file's changes.
import { ArrowLeft, UnfoldVertical } from 'lucide-vue-next'
import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { closeDiff, setSplit, setWhole, src } from '../../lib/source'
import { app } from '../../store'
import DiffFileView from './DiffFileView.vue'

const files = computed(() => src.diff?.files ?? [])
const added = computed(() => files.value.reduce((n, f) => n + f.insertions, 0))
const removed = computed(() => files.value.reduce((n, f) => n + f.deletions, 0))
const body = ref<HTMLElement | null>(null)
// Two columns of code need room. In a narrow panel the diff is unified, whatever was chosen, and
// the choice comes back when the panel is wide again.
const SPLIT_MIN = 560
const root = ref<HTMLElement | null>(null)
const wide = ref(true)
const sizes = new ResizeObserver(([e]) => e && (wide.value = e.contentRect.width >= SPLIT_MIN))
watch(root, (el, was) => {
  if (was) sizes.unobserve(was)
  if (el) {
    wide.value = el.clientWidth >= SPLIT_MIN
    sizes.observe(el)
  }
})
const split = computed(() => src.split && wide.value)
function jump(path: string): void {
  body.value?.querySelector(`[data-path="${CSS.escape(path)}"]`)?.scrollIntoView({ block: 'start' })
}
function onKey(e: KeyboardEvent): void {
  // Escape that closed a dialog or menu over the diff is theirs.
  if (e.defaultPrevented || document.querySelector('[role="dialog"], [role="menu"]')) return
  if (e.key === 'Escape' && !(e.target instanceof HTMLInputElement || e.target instanceof HTMLTextAreaElement)) closeDiff()
}
onMounted(() => window.addEventListener('keydown', onKey))
onBeforeUnmount(() => (window.removeEventListener('keydown', onKey), sizes.disconnect()))
const KIND: Record<string, string> = { worktree: 'Not staged', index: 'Staged', commit: 'Commit', range: 'Between' }
const SEG = 'h-7 rounded-lg px-2.5 text-[13px]'
const on = 'bg-secondary text-foreground'
const off = 'text-muted-foreground hover:text-foreground'
</script>

<template>
  <div v-if="src.view" ref="root" class="flex min-h-0 min-w-0 flex-1 flex-col" data-testid="diff-view" :data-mode="split ? 'split' : 'unified'" :data-wide="wide" :data-kind="src.view.kind">
    <div class="flex h-10 shrink-0 items-center gap-2 px-2">
      <button type="button" class="flex h-7 shrink-0 items-center gap-1 rounded-lg px-2 text-[13px] text-muted-foreground hover:bg-accent hover:text-foreground" title="Back to the history (Esc)" data-testid="diff-close" @click="closeDiff()">
        <ArrowLeft :size="14" />History
      </button>
      <span class="selectable min-w-0 flex-1 truncate font-mono text-xs" :title="`${KIND[src.view.kind]}: ${src.view.title}`" data-testid="diff-title">{{ src.view.title }}</span>
      <span v-if="src.diff" class="shrink-0 text-xs tabular-nums" data-testid="diff-totals"><span class="text-success">+{{ added }}</span> <span class="text-destructive">−{{ removed }}</span></span>
      <div class="flex shrink-0 items-center gap-0.5">
        <button type="button" class="grid size-7 place-items-center rounded-lg" :class="src.whole ? on : off" :aria-pressed="src.whole" aria-label="Whole file" title="Show the whole file, not only the lines around each change" data-testid="diff-whole" @click="setWhole(!src.whole)"><UnfoldVertical :size="15" :stroke-width="1.75" /></button>
        <template v-if="wide">
          <span class="mx-1 h-4 w-px bg-border" />
          <button type="button" :class="[SEG, !src.split ? on : off]" :aria-pressed="!src.split" data-testid="diff-unified" @click="setSplit(false)">Unified</button>
          <button type="button" :class="[SEG, src.split ? on : off]" :aria-pressed="src.split" data-testid="diff-split" @click="setSplit(true)">Split</button>
        </template>
      </div>
    </div>
    <div class="flex min-h-0 flex-1 border-t border-border" :class="!wide && 'flex-col'">
      <!-- The files of the diff: a column beside it, or a short list above it in a narrow panel. -->
      <nav v-if="files.length > 1" class="scroll shrink-0 border-border py-1.5" :class="wide ? 'w-56 border-r' : 'max-h-[30%] border-b'" aria-label="Files in this diff" data-testid="diff-files">
        <button v-for="f in files" :key="f.path" type="button" class="mx-1.5 flex h-7 w-[calc(100%-12px)] items-center gap-2 rounded-lg px-2 text-left hover:bg-secondary" :title="f.path" data-testid="diff-file-link" :data-path="f.path" @click="jump(f.path)">
          <span class="min-w-0 flex-1 truncate text-[13px]" dir="rtl"><bdi>{{ f.path }}</bdi></span>
          <span class="shrink-0 text-xs tabular-nums"><span class="text-success">+{{ f.insertions }}</span> <span class="text-destructive">−{{ f.deletions }}</span></span>
        </button>
      </nav>
      <div ref="body" class="scroll min-w-0 flex-1" data-testid="diff-body">
        <p v-if="!src.diff" class="px-4 pt-6 text-center text-muted-foreground">Reading the diff…</p>
        <p v-else-if="!files.length" class="px-4 pt-6 text-center text-muted-foreground" data-testid="diff-empty">No changes.</p>
        <DiffFileView v-for="f in files" :key="f.path" :file="f" :split="split" :theme="app.theme" />
        <p v-if="src.diff?.truncated" class="px-4 py-3 text-[13px] text-muted-foreground" data-testid="diff-truncated">This diff is very large. Only its first 20,000 lines are shown.</p>
      </div>
    </div>
  </div>
</template>
