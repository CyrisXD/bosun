<script setup lang="ts">
// A name that points at a commit: the branch checked out, a branch, a remote branch or a tag.
import type { GitRef } from '@bosun/client'
import { FolderTree, SquareTerminal, Tag } from 'lucide-vue-next'

defineProps<{ gitRef: GitRef }>()
const LOOK: Record<string, string> = {
  head: 'bg-primary font-medium text-primary-foreground',
  branch: 'bg-secondary text-foreground',
  remote: 'bg-secondary text-muted-foreground',
  tag: 'border border-border text-muted-foreground',
}
</script>

<template>
  <span
    class="inline-flex h-[18px] max-w-44 shrink-0 items-center gap-1 rounded-[5px] px-1.5 text-[11px] leading-none" :class="LOOK[gitRef.kind]"
    data-testid="ref-pill" :data-kind="gitRef.kind" :data-name="gitRef.name" :data-worker="gitRef.worker_id ? '1' : undefined" :data-worktree="gitRef.worktree ? '1' : undefined"
    :title="gitRef.worker_id ? `${gitRef.name}: a worker's branch` : gitRef.worktree ? `${gitRef.name}: checked out in another worktree` : gitRef.name">
    <SquareTerminal v-if="gitRef.worker_id" :size="10" :stroke-width="2" class="shrink-0" aria-label="Worker branch" />
    <FolderTree v-else-if="gitRef.worktree" :size="10" :stroke-width="2" class="shrink-0" aria-label="In a worktree" />
    <Tag v-else-if="gitRef.kind === 'tag'" :size="10" :stroke-width="2" class="shrink-0" />
    <span class="truncate">{{ gitRef.name }}</span>
  </span>
</template>
