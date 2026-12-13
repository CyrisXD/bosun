<script setup lang="ts">
// One folder of the Files tree and, under each open folder, its own. Folders first; what git
// ignores is not listed.
import { ChevronRight } from 'lucide-vue-next'
import { computed } from 'vue'
import { files, openFile, toggleDir } from '../../lib/files'

const props = defineProps<{ dir: string; depth: number }>()
const entries = computed(() => files.tree[props.dir] ?? null)
const pad = (depth: number): string => `${8 + depth * 12}px`
</script>

<template>
  <ul role="group" class="min-w-0">
    <li v-if="entries === null" class="h-7 truncate text-[13px] leading-7 text-faint-foreground" :style="{ paddingLeft: pad(depth + 1) }">…</li>
    <li v-for="e in entries ?? []" :key="e.path" role="treeitem" :aria-expanded="e.dir ? files.expanded.includes(e.path) : undefined" :aria-selected="!e.dir && files.active === e.path">
      <button
        type="button" class="flex h-7 w-full min-w-0 items-center gap-1 rounded-md pr-2 text-left text-[13px] hover:bg-secondary focus-visible:bg-secondary focus-visible:outline-none"
        :class="!e.dir && files.active === e.path ? 'bg-accent text-foreground' : e.dir ? 'text-foreground' : 'text-muted-foreground hover:text-foreground'"
        :style="{ paddingLeft: pad(depth) }" :title="e.path" data-testid="tree-row" :data-path="e.path" :data-dir="e.dir" @click="e.dir ? toggleDir(e.path) : openFile(e.path)">
        <ChevronRight v-if="e.dir" :size="13" class="shrink-0 text-faint-foreground transition-[rotate] duration-150" :class="files.expanded.includes(e.path) && 'rotate-90'" />
        <span v-else class="w-[13px] shrink-0" />
        <span class="truncate">{{ e.name }}</span>
      </button>
      <FileTree v-if="e.dir && files.expanded.includes(e.path)" :dir="e.path" :depth="depth + 1" />
    </li>
  </ul>
</template>
