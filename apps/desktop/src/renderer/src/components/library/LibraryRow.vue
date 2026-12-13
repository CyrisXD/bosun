<script setup lang="ts">
// One library item in a list: name and one line on it, its health, what it costs, who has it.
import type { Bot, LibraryItem } from '@bosun/client'
import { FolderGit2 } from 'lucide-vue-next'
import { computed } from 'vue'
import { costText, healthOf } from '../../lib/library'
import UsedByFaces from './UsedByFaces.vue'

const props = defineProps<{ item: LibraryItem; bots: Bot[]; selected?: boolean }>()
defineEmits<{ open: [] }>()
const health = computed(() => healthOf(props.item))
</script>

<template>
  <button
    type="button" class="flex min-h-[60px] w-full items-center gap-3 px-4 py-2.5 text-left hover:bg-secondary/60" :class="selected && 'bg-accent/60'"
    :aria-current="selected ? 'true' : undefined" data-testid="library-row" :data-name="item.name" @click="$emit('open')">
    <div class="min-w-0 flex-1">
      <div class="flex items-center gap-2">
        <i v-if="health" class="size-1.5 shrink-0 rounded-full" :class="health.dot" :title="health.label" data-testid="health" :data-health="item.health || 'untested'" />
        <span class="truncate font-medium">{{ item.name }}</span>
        <span v-if="item.source === 'project'" class="flex shrink-0 items-center gap-1 text-xs text-muted-foreground"><FolderGit2 :size="12" :stroke-width="1.75" />{{ item.project_name }}</span>
      </div>
      <div class="truncate text-[13px] leading-[18px] text-muted-foreground">{{ item.description || ' ' }}</div>
    </div>
    <span class="hidden shrink-0 text-xs text-faint-foreground @[560px]:inline" data-testid="cost">{{ costText(item) }}</span>
    <UsedByFaces :item="item" :bots="bots" />
  </button>
</template>
