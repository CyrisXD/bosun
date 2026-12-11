<script setup lang="ts">
// A project's Source control tab: changes, the history (a diff takes its place while one is
// open) and the commit that is selected. Side by side when the panel is wide, stacked when not.
// It can also look at one worker's worktree.
import { X } from 'lucide-vue-next'
import { computed, watch } from 'vue'
import { loadSource, src } from '../lib/source'
import { selectedHost, selectedProject } from '../store'
import ChangesPane from './source/ChangesPane.vue'
import CommitPanel from './source/CommitPanel.vue'
import DiffView from './source/DiffView.vue'
import HistoryView from './source/HistoryView.vue'

const worker = computed(() => selectedHost.value?.workers.find((w) => w.id === src.worker && w.project_id === selectedProject.value?.id) ?? null)
watch([() => selectedHost.value?.key, () => selectedProject.value?.id, () => src.worker], () => void loadSource(), { immediate: true })
</script>

<template>
  <section v-if="selectedProject" class="flex min-h-0 min-w-0 flex-1 flex-col" data-testid="source-control" :data-scope="worker ? 'worker' : 'project'">
    <div v-if="worker" class="flex h-9 shrink-0 items-center px-3">
      <span class="flex h-7 shrink-0 items-center gap-1 rounded-lg bg-secondary pr-1 pl-2.5 text-[13px]" data-testid="source-scope">
        Worker {{ worker.name }}
        <button type="button" class="grid size-5 place-items-center rounded-md text-muted-foreground hover:bg-accent hover:text-foreground" aria-label="Back to the project folder" title="Back to the project folder" data-testid="source-scope-clear" @click="src.worker = ''"><X :size="12" /></button>
      </span>
    </div>
    <div class="flex min-h-0 flex-1 flex-col border-t border-border @[640px]:flex-row">
      <ChangesPane />
      <DiffView v-if="src.view" />
      <HistoryView v-show="!src.view" />
    </div>
    <div class="scroll max-h-[36%] shrink-0 border-t border-border pt-3 pb-2" data-testid="commit-pane">
      <CommitPanel />
    </div>
  </section>
</template>
