<script setup lang="ts">
// One library item in a list: its icon (with the health dot on it), name and one line on it, what
// it costs, and who has it.
import type { Bot, LibraryItem } from '@bosun/client'
import { BookOpen, FolderGit2, Globe, ImageIcon, KeyRound, MessagesSquare, Monitor, Play, Plug, Smartphone, SquareTerminal } from 'lucide-vue-next'
import { computed } from 'vue'
import { costText, healthOf } from '../../lib/library'
import { settingKey } from '../../lib/settingsIndex'
import UsedByFaces from './UsedByFaces.vue'

const props = defineProps<{ item: LibraryItem; bots: Bot[]; selected?: boolean }>()
defineEmits<{ open: [] }>()
const health = computed(() => healthOf(props.item))
const BUILTIN: Record<string, typeof Globe> = { 'builtin:browser': Globe, 'builtin:computer': Monitor, 'builtin:workers': SquareTerminal, 'builtin:vault': KeyRound, 'builtin:messaging': MessagesSquare, 'builtin:run': Play, 'builtin:devices': Smartphone }
const icon = computed(() => BUILTIN[props.item.id] ?? ({ skill: BookOpen, mcp: Plug, tool: ImageIcon })[props.item.kind as 'skill' | 'mcp' | 'tool'] ?? BookOpen)
</script>

<template>
  <button
    type="button" class="flex min-h-[60px] w-full items-center gap-3 px-3.5 py-2.5 text-left transition-colors duration-150 hover:bg-secondary/60" :class="selected && 'bg-accent/60'"
    :aria-current="selected ? 'true' : undefined" data-testid="library-row" :data-name="item.name" :data-setting="settingKey(item.name)" @click="$emit('open')">
    <span class="relative grid size-8 shrink-0 place-items-center rounded-lg bg-secondary text-muted-foreground">
      <component :is="icon" :size="15" :stroke-width="1.75" />
      <i
        v-if="health" class="absolute -right-0.5 -bottom-0.5 size-2 rounded-full ring-2 ring-background" :class="health.dot" :title="health.label" data-testid="health"
        :data-health="item.health || 'untested'" />
    </span>
    <div class="min-w-0 flex-1">
      <div class="flex items-center gap-2">
        <span class="truncate font-medium">{{ item.name }}</span>
        <span v-if="item.source === 'project'" class="flex shrink-0 items-center gap-1 text-xs text-muted-foreground"><FolderGit2 :size="12" :stroke-width="1.75" />{{ item.project_name }}</span>
      </div>
      <div class="truncate text-[13px] leading-[18px] text-muted-foreground">{{ item.description || ' ' }}</div>
    </div>
    <span class="hidden shrink-0 text-xs text-faint-foreground tabular-nums @[460px]/list:inline" data-testid="cost">{{ costText(item) }}</span>
    <UsedByFaces :item="item" :bots="bots" />
  </button>
</template>
