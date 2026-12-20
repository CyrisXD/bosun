<script setup lang="ts">
// The right panel in Source control: the selected commit and the files it changed.
import { MOD } from '../../lib/keys'
import { computed } from 'vue'
import { showDiff, src } from '../../lib/source'
import { fullTime } from '@bosun/ui/lib/time'
import RefPill from './RefPill.vue'

const detail = computed(() => (src.picked.length === 1 && src.detail?.commit.id === src.picked[0] ? src.detail : null))
const comparing = computed(() => (src.picked.length === 2 && src.view?.kind === 'range' ? src.view : null))
const files = computed(() => (comparing.value ? (src.diff?.files ?? []) : (detail.value?.files ?? [])))
const LETTER: Record<string, string> = { M: 'text-warning', A: 'text-success', D: 'text-destructive' }
const name = (path: string): string => path.split('/').pop() ?? path
const dir = (path: string): string => path.split('/').slice(0, -1).join('/')
function open(path?: string): void {
  const c = detail.value?.commit
  if (c) void showDiff({ kind: 'commit', commit: c.id, path, title: path ? `${c.short} · ${path}` : `${c.short} · ${c.subject}` })
  else if (comparing.value && path) document.querySelector(`[data-testid="diff-file"][data-path="${CSS.escape(path)}"]`)?.scrollIntoView({ block: 'start' })
}
</script>

<template>
  <p v-if="!detail && !comparing" class="px-5 text-[13px] text-muted-foreground" data-testid="panel-source-empty">
    {{ src.picked.length === 1 ? 'Reading the commit…' : `Select a commit to see what it changed. Hold ${MOD} and click a second one to compare the two.` }}
  </p>
  <template v-else>
    <div v-if="detail" class="px-5 pb-4" data-testid="panel-commit" :data-id="detail.commit.id">
      <div class="selectable font-medium break-words" data-testid="panel-commit-subject">{{ detail.commit.subject }}</div>
      <p v-if="detail.body" class="selectable mt-1.5 text-[13px] leading-[18px] break-words whitespace-pre-wrap text-muted-foreground" data-testid="panel-commit-body">{{ detail.body }}</p>
      <div v-if="detail.commit.refs.length" class="mt-2.5 flex flex-wrap gap-1"><RefPill v-for="r in detail.commit.refs" :key="r.kind + r.name" :git-ref="r" /></div>
      <dl class="mt-3 grid grid-cols-[auto_1fr] gap-x-3 gap-y-1 text-[13px] leading-[18px]">
        <dt class="text-faint-foreground">Author</dt>
        <dd class="selectable min-w-0 truncate" :title="detail.commit.email">{{ detail.commit.author }}</dd>
        <dt class="text-faint-foreground">Date</dt>
        <dd>{{ fullTime(detail.commit.time) }}</dd>
        <dt class="text-faint-foreground">Commit</dt>
        <dd class="selectable min-w-0 truncate font-mono text-xs leading-[18px]" :title="detail.commit.id" data-testid="panel-commit-id">{{ detail.commit.id.slice(0, 12) }}</dd>
        <template v-if="detail.commit.parents.length">
          <dt class="text-faint-foreground">{{ detail.commit.parents.length > 1 ? 'Parents' : 'Parent' }}</dt>
          <dd class="selectable font-mono text-xs leading-[18px]">{{ detail.commit.parents.map((p) => p.slice(0, 7)).join(', ') }}</dd>
        </template>
      </dl>
    </div>
    <div v-else-if="comparing" class="px-5 pb-4" data-testid="panel-compare">
      <div class="font-medium">Comparing two commits</div>
      <p class="selectable mt-1 font-mono text-xs text-muted-foreground">{{ comparing.title }}</p>
    </div>
    <div class="px-3 pb-4" data-testid="commit-files">
      <h3 class="flex h-8 items-center gap-1.5 px-2 text-[13px] font-medium">Files<span class="text-muted-foreground tabular-nums">{{ files.length }}</span></h3>
      <p v-if="!files.length" class="px-2 text-[13px] text-muted-foreground">No files changed.</p>
      <button v-for="f in files" :key="f.path" type="button" class="flex h-7 w-full items-center gap-2 rounded-lg px-2 text-left hover:bg-secondary" :title="f.path" data-testid="commit-file" :data-path="f.path" @click="open(f.path)">
        <span class="w-3 shrink-0 text-center font-mono text-xs" :class="LETTER[f.status] ?? 'text-muted-foreground'">{{ f.status }}</span>
        <span class="shrink-0 truncate text-[13px]">{{ name(f.path) }}</span>
        <span class="min-w-0 flex-1 truncate text-xs text-faint-foreground">{{ dir(f.path) }}</span>
        <span v-if="!f.binary" class="shrink-0 text-xs tabular-nums"><span class="text-success">+{{ f.insertions }}</span> <span class="text-destructive">−{{ f.deletions }}</span></span>
      </button>
      <button v-if="detail && files.length" type="button" class="mt-1 flex h-7 w-full items-center rounded-lg px-2 text-[13px] text-muted-foreground hover:bg-secondary hover:text-foreground" data-testid="commit-open-all" @click="open()">Show all changes</button>
    </div>
  </template>
</template>
