<script setup lang="ts">
// The project's worktrees, at the foot of Source control: the project folder, each worker's, and
// any made by hand. Stale ones (their folder is gone) can be forgotten after asking.
import { UiButton } from '@bosun/ui'
import { GitFork } from 'lucide-vue-next'
import { computed, ref } from 'vue'
import { refreshGit, selectedBot, selectedGit, selectedHost, selectedProject } from '../../store'
import PanelSection from '../panel/PanelSection.vue'

const git = selectedGit
const host = selectedHost
const project = selectedProject
const workers = computed(() => (host.value?.workers ?? []).filter((w) => w.bot_id === selectedBot.value?.id))
const tail = (path: string): string => path.split('/').filter(Boolean).slice(-1)[0] ?? path
const stale = computed(() => (git.value?.worktrees ?? []).filter((t) => t.stale).length)
const pruning = ref(false)
const error = ref('')
async function prune(): Promise<void> {
  if (!pruning.value) {
    pruning.value = true
    return
  }
  pruning.value = false
  if (!host.value || !project.value) return
  error.value = ''
  await host.value.client.call('project.worktrees.prune', { id: project.value.id }).catch((e: Error) => (error.value = e.message))
  void refreshGit(host.value, project.value.id)
}
const summary = computed(() => {
  const n = git.value?.worktrees.length ?? 0
  return stale.value ? `${n} · ${stale.value} stale` : String(n)
})
</script>

<template>
  <PanelSection id="worktrees" title="Worktrees" :icon="GitFork" :summary="summary">
    <template v-if="stale" #actions>
      <UiButton size="xs" :variant="pruning ? 'destructive' : 'ghost'" data-testid="worktrees-prune" @click="prune" @blur="pruning = false">
        {{ pruning ? `Forget ${stale} whose ${stale === 1 ? 'folder is' : 'folders are'} gone?` : 'Prune stale' }}
      </UiButton>
    </template>
    <p v-if="!git" class="px-2 text-[13px] text-muted-foreground">Reading the repo…</p>
    <div v-for="t in git?.worktrees ?? []" :key="t.path" class="flex min-h-11 items-center gap-3 px-2 py-1.5" data-testid="overview-worktree" :data-branch="t.branch" :data-stale="t.stale" :title="t.path">
      <span class="min-w-0 flex-1">
        <span class="block truncate">{{ t.main ? 'Project folder' : tail(t.path) }}</span>
        <span class="block truncate text-[13px] leading-[18px] text-muted-foreground">
          <span class="font-mono text-xs">{{ t.branch || 'no branch' }}</span>
          <template v-if="t.stale"> · its folder is gone</template>
          <template v-else> · <span class="font-mono text-xs">{{ t.head }}</span><template v-if="t.changed"> · {{ t.changed }} changed</template></template>
        </span>
      </span>
      <span class="shrink-0 text-[13px] text-muted-foreground">{{ t.main ? '' : t.worker_id ? `Worker ${workers.find((w) => w.id === t.worker_id)?.name ?? ''}` : 'Not made by Bosun' }}</span>
      <span v-if="t.insertions || t.deletions" class="shrink-0 text-xs tabular-nums" data-testid="worktree-diff"><span class="text-success">+{{ t.insertions }}</span> <span class="text-destructive">−{{ t.deletions }}</span></span>
    </div>
    <p v-if="error" class="selectable px-2 pt-1 text-[13px] text-destructive">{{ error }}</p>
  </PanelSection>
</template>
