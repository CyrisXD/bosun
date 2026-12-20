<script setup lang="ts">
// The Files mode of a project: the folder as a tree (what git ignores left out) and an editor for
// the files opened from it, as small tabs in the panel's top row. Narrow, the tree sits above the
// editor; wide, beside it. ⌘P finds a file by name, ⌘S saves. A file the bot or a worker changes
// reloads by itself when its tab has no edits, and asks when it has.
import { keys } from '../../lib/keys'
import { UiButton } from '@bosun/ui'
import { FileText, Search, X } from 'lucide-vue-next'
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { closeFile, dirty, enterFiles, files, findFiles, keepMine, openFile, readDir, saveFile, takeOutside } from '../../lib/files'
import { selectedProject } from '../../store'
import CodeEditor from './CodeEditor.vue'
import FileTree from './FileTree.vue'

const active = computed(() => files.tabs.find((t) => t.path === files.active) ?? null)
const name = (path: string): string => path.split('/').pop() ?? path
/** Two open files with the same name show their folder too. */
const label = (path: string): string => (files.tabs.filter((t) => name(t.path) === name(path)).length > 1 ? path.split('/').slice(-2).join('/') : name(path))

/** Close a tab (its X or a middle click). Unsaved edits are asked about first. */
function closeTab(path: string): void {
  const tab = files.tabs.find((t) => t.path === path)
  if (tab && dirty(tab) && !window.confirm(`${name(path)} has changes that are not saved. Close it and lose them?`)) return
  closeFile(path)
}
function aux(e: MouseEvent, path: string): void {
  if (e.button !== 1) return
  e.preventDefault()
  closeTab(path)
}

watch(
  () => selectedProject.value?.id,
  () => {
    if (enterFiles() && !files.tree['']) void readDir('')
  },
  { immediate: true },
)

// ---- ⌘P: find a file by name ----
const finding = ref(false)
const query = ref('')
const found = ref<string[]>([])
const pick = ref(0)
const finder = ref<HTMLInputElement>()
let asked = 0
watch(query, async (q) => {
  const mine = ++asked
  const list = await findFiles(q)
  if (mine === asked) [found.value, pick.value] = [list, 0]
})
async function find(): Promise<void> {
  finding.value = true
  query.value = ''
  found.value = []
  await nextTick()
  finder.value?.focus()
}
function choose(path: string | undefined): void {
  if (!path) return
  finding.value = false
  void openFile(path)
}
function finderKey(e: KeyboardEvent): void {
  if (e.key === 'ArrowDown') pick.value = Math.min(found.value.length - 1, pick.value + 1)
  else if (e.key === 'ArrowUp') pick.value = Math.max(0, pick.value - 1)
  else if (e.key === 'Enter') choose(found.value[pick.value])
  else if (e.key === 'Escape') finding.value = false
  else return
  e.preventDefault()
  e.stopPropagation()
}
function key(e: KeyboardEvent): void {
  if (!(e.metaKey || e.ctrlKey) || e.shiftKey || e.altKey) return
  const k = e.key.toLowerCase()
  if (k === 'p') {
    e.preventDefault()
    void find()
  } else if (k === 's' && active.value) {
    e.preventDefault()
    void saveFile(active.value.path)
  }
}
onMounted(() => window.addEventListener('keydown', key))
onBeforeUnmount(() => window.removeEventListener('keydown', key))
</script>

<template>
  <Teleport defer to="#panel-head">
    <div class="no-drag flex h-full min-w-0 flex-1 items-center gap-1">
      <div class="flex h-full min-w-0 flex-1 items-center gap-0.5 overflow-x-auto [scrollbar-width:none] [&::-webkit-scrollbar]:hidden" role="tablist" aria-label="Open files" data-testid="file-tabs">
        <span v-if="!files.tabs.length" class="px-1 text-[13px] text-muted-foreground">Files</span>
        <div
          v-for="t in files.tabs" :key="t.path" role="tab" :aria-selected="t.path === files.active" :title="t.path"
          class="group flex h-7 max-w-[180px] shrink-0 items-center rounded-lg text-[13px]" :class="t.path === files.active ? 'bg-accent text-foreground' : 'text-muted-foreground hover:bg-secondary hover:text-foreground'"
          data-testid="file-tab" :data-path="t.path" :data-dirty="dirty(t)" :data-outside="!!t.outside"
          @mousedown="$event.button === 1 && $event.preventDefault()" @auxclick="aux($event, t.path)">
          <button type="button" class="flex h-full min-w-0 items-center gap-1.5 pl-2.5" @click="files.active = t.path">
            <span class="truncate">{{ label(t.path) }}</span>
            <span v-if="t.changedBy && !dirty(t)" class="shrink-0 text-[11px] text-faint-foreground" data-testid="tab-changed-by">· {{ t.changedBy }}</span>
          </button>
          <button type="button" class="relative grid size-6 shrink-0 place-items-center rounded-md" :aria-label="`Close ${t.path}`" data-testid="file-tab-close" @click="closeTab(t.path)">
            <i v-if="dirty(t)" class="size-1.5 rounded-full bg-foreground group-hover:hidden" data-testid="dirty-dot" />
            <X :size="12" :class="dirty(t) ? 'hidden group-hover:block' : 'opacity-0 group-hover:opacity-100'" />
          </button>
        </div>
      </div>
      <button type="button" class="grid size-7 shrink-0 place-items-center rounded-md text-muted-foreground hover:bg-accent hover:text-foreground" aria-label="Find a file" :title="`Find a file (${keys('⌘P')})`" data-testid="file-find" @click="find">
        <Search :size="14" :stroke-width="1.75" />
      </button>
    </div>
  </Teleport>

  <section class="relative flex min-h-0 flex-1 flex-col border-t border-border @[640px]/panel:flex-row" data-testid="files-mode">
    <nav class="scroll max-h-[38%] shrink-0 border-b border-border px-1.5 py-1.5 @[640px]/panel:max-h-none @[640px]/panel:w-60 @[640px]/panel:border-r @[640px]/panel:border-b-0" role="tree" aria-label="Project files" data-testid="file-tree">
      <p v-if="files.error" class="selectable px-2 py-1 text-[13px] text-destructive">{{ files.error }}</p>
      <FileTree dir="" :depth="0" />
    </nav>

    <div class="flex min-h-0 min-w-0 flex-1 flex-col" data-testid="file-pane">
      <template v-if="active">
        <div v-if="active.outside" class="flex shrink-0 flex-wrap items-center gap-x-3 gap-y-1 border-b border-border px-3 py-2 text-[13px]" data-testid="file-outside">
          <span class="min-w-0 flex-1"><span class="text-warning">Changed by {{ active.outside.by }}</span> <span class="text-muted-foreground">while you were editing.</span></span>
          <UiButton size="xs" data-testid="file-reload" @click="takeOutside(active.path)">Reload theirs</UiButton>
          <UiButton size="xs" variant="ghost" data-testid="file-keep" @click="keepMine(active.path)">Keep mine</UiButton>
        </div>
        <p v-if="active.error && !active.outside" class="selectable shrink-0 border-b border-border px-3 py-2 text-[13px] text-destructive" data-testid="file-error">{{ active.error }}</p>
        <div v-if="active.binary || active.tooLarge" class="grid flex-1 place-items-center px-6 text-center text-[13px] text-muted-foreground" data-testid="file-unreadable">
          {{ active.tooLarge ? 'This file is too large to edit here.' : 'This file is not text.' }}
        </div>
        <div class="relative min-h-0 flex-1" :class="(active.binary || active.tooLarge) && 'hidden'">
          <template v-for="t in files.tabs" :key="t.path">
            <CodeEditor v-if="!t.binary && !t.tooLarge && (t.saved || t.hash)" v-show="t.path === files.active" :path="t.path" :text="t.text" class="absolute inset-0" @change="(v) => (t.text = v)" @save="saveFile(t.path)" />
          </template>
        </div>
      </template>
      <div v-else class="grid flex-1 place-items-center px-6 text-center" data-testid="files-empty">
        <div class="flex max-w-[260px] flex-col items-center">
          <FileText :size="26" :stroke-width="1.25" class="text-faint-foreground" />
          <p class="mt-3 text-[13px] text-muted-foreground">Open a file from the tree, or press {{ keys('⌘P') }} to find one by name.</p>
        </div>
      </div>
    </div>

    <!-- ⌘P -->
    <div v-if="finding" class="absolute inset-x-3 top-2 z-10 overflow-hidden rounded-xl border border-border bg-popover" data-testid="file-finder">
      <input
        ref="finder" v-model="query" class="selectable h-9 w-full border-b border-border bg-transparent px-3 text-[13px] outline-none placeholder:text-faint-foreground" placeholder="Find a file by name"
        aria-label="Find a file by name" spellcheck="false" autocomplete="off" data-testid="file-finder-input" @keydown="finderKey" @blur="finding = false" />
      <ul class="scroll max-h-72 p-1" role="listbox">
        <li v-if="query.trim() && !found.length" class="px-2.5 py-2 text-[13px] text-muted-foreground">No file matches.</li>
        <li
          v-for="(f, i) in found" :key="f" role="option" :aria-selected="i === pick" class="flex h-8 cursor-default items-center gap-2 rounded-lg px-2.5 text-[13px]" :class="i === pick && 'bg-accent'"
          data-testid="file-finder-hit" @mousedown.prevent="choose(f)" @mousemove="pick = i">
          <span class="shrink-0">{{ name(f) }}</span>
          <span class="min-w-0 truncate text-xs text-faint-foreground">{{ f.split('/').slice(0, -1).join('/') }}</span>
        </li>
      </ul>
    </div>
  </section>
</template>
