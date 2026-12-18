<script setup lang="ts">
// Who has an item: All bots (new ones too), Some (a switch per bot) or None.
import { avatarOf } from '../../lib/avatars'
import type { Bot, LibraryItem } from '@bosun/client'
import { BotFace } from '@bosun/ui'
import { computed, ref, watch } from 'vue'
import { botGroups, has, locked } from '../../lib/library'
import Segmented from '../settings/Segmented.vue'

const props = defineProps<{ item: LibraryItem; bots: Bot[] }>()
const emit = defineEmits<{ assign: [mode: 'all' | 'some' | 'none', botIds: string[]]; toggle: [botId: string, on: boolean] }>()
/** Some, picked while every bot has it: a built-in tool has no stored mode, so "Some" with
 * every bot is still "all" to the daemon. Keep the switches open until one goes off. */
const someAll = ref(false)
watch(() => props.item.id, () => (someAll.value = false))
const mode = computed(() => (someAll.value && props.item.assign === 'all' ? 'some' : (props.item.assign as 'all' | 'some' | 'none')))
const groups = computed(() => botGroups(props.bots))
function pick(m: 'all' | 'some' | 'none'): void {
  someAll.value = m === 'some' && props.item.source === 'builtin'
  // Some starts from whoever has it now.
  emit('assign', m, m === 'some' ? props.bots.filter((b) => has(props.item, b.id)).map((b) => b.id) : [])
}
</script>

<template>
  <div data-testid="used-by-editor">
    <Segmented
      :model-value="mode" label="Used by"
      :options="[{ value: 'all', label: 'All agents', attrs: { 'data-assign': 'all' } }, { value: 'some', label: 'Some', attrs: { 'data-assign': 'some' } }, { value: 'none', label: 'None', attrs: { 'data-assign': 'none' } }]"
      @update:model-value="pick" />
    <p v-if="mode === 'all'" class="pt-2 text-[13px] leading-[18px] text-muted-foreground">Every agent has it, and every agent made from now on.</p>
    <p v-else-if="mode === 'none'" class="pt-2 text-[13px] leading-[18px] text-muted-foreground">No agent has it.</p>
    <div v-else class="pt-3">
      <div v-for="g in groups" :key="g.label" class="pb-3">
        <h4 class="pb-1 text-xs text-muted-foreground">{{ g.label }}</h4>
        <div class="divide-y divide-border rounded-xl border border-border">
          <label v-for="b in g.bots" :key="b.id" class="flex h-11 cursor-pointer items-center gap-2.5 px-3" data-testid="used-by-bot" :data-bot="b.name">
            <BotFace :color="b.colour" :image="avatarOf(b)" :size="20" still />
            <span class="min-w-0 flex-1 truncate">{{ b.name }}</span>
            <input type="checkbox" class="switch" :checked="has(item, b.id)" :disabled="locked(item, b)" :title="locked(item, b) ? `${b.name} always keeps it` : undefined" :aria-label="`${b.name} has it`" @change="emit('toggle', b.id, ($event.target as HTMLInputElement).checked)" />
          </label>
        </div>
      </div>
    </div>
  </div>
</template>
