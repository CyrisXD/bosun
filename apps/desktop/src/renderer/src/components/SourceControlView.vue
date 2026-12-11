<script setup lang="ts">
// A project's Source control tab: changes on the left, the history in the middle. A diff takes
// the middle while it is open. It can also look at one worker's worktree.
import { X } from 'lucide-vue-next'
import { computed, watch } from 'vue'
import { loadSource, src } from '../lib/source'
import { selectedHost, selectedProject } from '../store'
import ViewHeader from './ViewHeader.vue'
import ChangesPane from './source/ChangesPane.vue'
import DiffView from './source/DiffView.vue'
import HistoryView from './source/HistoryView.vue'

const worker = computed(() => selectedHost.value?.workers.find((w) => w.id === src.worker && w.project_id === selectedProject.value?.id) ?? null)
watch([() => selectedHost.value?.key, () => selectedProject.value?.id, () => src.worker], () => void loadSource(), { immediate: true })
</script>

<template>
  <section v-if="selectedProject" class="flex min-w-0 flex-1 flex-col" data-testid="source-control" :data-scope="worker ? 'worker' : 'project'">
    <ViewHeader>
      <template #status>
        <span v-if="worker" class="no-drag ml-1 flex h-7 shrink-0 items-center gap-1 rounded-lg bg-secondary pr-1 pl-2.5 text-[13px]" data-testid="source-scope">
          Worker {{ worker.name }}
          <button type="button" class="grid size-5 place-items-center rounded-md text-muted-foreground hover:bg-accent hover:text-foreground" aria-label="Back to the project folder" title="Back to the project folder" data-testid="source-scope-clear" @click="src.worker = ''"><X :size="12" /></button>
        </span>
      </template>
    </ViewHeader>
    <div class="flex min-h-0 flex-1 border-t border-border">
      <ChangesPane />
      <DiffView v-if="src.view" />
      <HistoryView v-show="!src.view" />
    </div>
  </section>
</template>
