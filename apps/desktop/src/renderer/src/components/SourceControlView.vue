<script setup lang="ts">
// A project's Source control mode: changes, the history (a diff takes its place while one is
// open) and the commit box. Stacked at a normal width, side by side once the panel is dragged
// past 900 px. It can also look at one worker's worktree. The worktrees sit at its foot.
import { X } from 'lucide-vue-next'
import { computed, watch } from 'vue'
import { loadSource, src } from '../lib/source'
import { selectedHost, selectedProject } from '../store'
import ChangesPane from './source/ChangesPane.vue'
import CommitPanel from './source/CommitPanel.vue'
import DiffView from './source/DiffView.vue'
import HistoryView from './source/HistoryView.vue'
import WorktreesList from './source/WorktreesList.vue'

const worker = computed(() => selectedHost.value?.workers.find((w) => w.id === src.worker && w.project_id === selectedProject.value?.id) ?? null)
watch([() => selectedHost.value?.key, () => selectedProject.value?.id, () => src.worker], () => void loadSource(), { immediate: true })
</script>

<template>
  <Teleport v-if="selectedProject" defer to="#panel-head">
    <div class="no-drag flex min-w-0 flex-1 items-center gap-2 text-[13px]">
      <span v-if="worker" class="flex h-7 min-w-0 shrink items-center gap-1 rounded-lg bg-secondary pr-1 pl-2.5" data-testid="source-scope">
        <span class="truncate">Worker {{ worker.name }}</span>
        <button type="button" class="grid size-5 shrink-0 place-items-center rounded-md text-muted-foreground hover:bg-accent hover:text-foreground" aria-label="Back to the project folder" title="Back to the project folder" data-testid="source-scope-clear" @click="src.worker = ''"><X :size="12" /></button>
      </span>
    </div>
  </Teleport>
  <section v-if="selectedProject" class="flex min-h-0 min-w-0 flex-1 flex-col" data-testid="source-control" :data-scope="worker ? 'worker' : 'project'">
    <div class="flex min-h-0 flex-1 flex-col border-t border-border @[900px]:flex-row">
      <ChangesPane />
      <DiffView v-if="src.view" />
      <HistoryView v-show="!src.view" />
    </div>
    <div class="scroll max-h-[36%] shrink-0 border-t border-border pt-3 pb-2" data-testid="commit-pane">
      <CommitPanel />
    </div>
    <div class="scroll max-h-[40%] shrink-0 border-t border-border" data-testid="source-worktrees">
      <WorktreesList />
    </div>
  </section>
</template>
