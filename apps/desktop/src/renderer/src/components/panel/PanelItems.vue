<script setup lang="ts">
// What bots track, by status. One bot's items, or a group's members' together.
import type { Bot, Item, ItemStatus } from '@bosun/client'
import { Check } from 'lucide-vue-next'
import { computed, ref, watch } from 'vue'
import type { HostConn } from '../../store'

const props = defineProps<{ host: HostConn; bots: Bot[] }>()
const GROUPS: { status: ItemStatus; label: string }[] = [
  { status: 'needs_you', label: 'Needs you' },
  { status: 'in_progress', label: 'In progress' },
  { status: 'waiting', label: 'Waiting' },
]
const ids = computed(() => new Set(props.bots.map((b) => b.id)))
const items = computed(() => props.host.items.filter((i) => ids.value.has(i.bot_id)))
const groups = computed(() => GROUPS.map((g) => ({ ...g, items: items.value.filter((i) => i.status === g.status) })).filter((g) => g.items.length))
const doneCount = computed(() => items.value.filter((i) => i.status === 'done').length)
const owner = (i: Item) => props.bots.find((b) => b.id === i.bot_id)
const open = ref('')
watch(ids, () => (open.value = ''))

function finish(item: Item): void {
  void props.host.client.call('item.set', { id: item.id, status: 'done' })
}
</script>

<template>
  <div data-testid="items">
    <p v-if="!groups.length" class="px-2 text-[13px] text-muted-foreground">Nothing tracked.</p>
    <div v-for="g in groups" :key="g.status" class="pb-2" :data-group="g.status">
      <div class="flex h-6 items-center gap-1.5 px-2 text-[13px] text-muted-foreground">
        <i v-if="g.status === 'needs_you'" class="size-1.5 rounded-full bg-warning" />
        {{ g.label }}
      </div>
      <div v-for="i in g.items" :key="i.id" class="group rounded-lg hover:bg-secondary" data-testid="item">
        <div class="flex min-h-8 items-center gap-1.5 px-2">
          <i v-if="bots.length > 1" class="size-2 shrink-0 rounded-full" :style="{ background: owner(i)?.colour }" :title="owner(i)?.name" />
          <button type="button" class="min-w-0 flex-1 truncate py-1.5 text-left" @click="open = open === i.id ? '' : i.id">{{ i.title }}</button>
          <button type="button" class="grid size-6 shrink-0 place-items-center rounded-md text-muted-foreground opacity-0 group-hover:opacity-100 hover:bg-accent hover:text-foreground focus-visible:opacity-100" aria-label="Mark done" @click="finish(i)">
            <Check :size="14" />
          </button>
        </div>
        <div v-if="open === i.id && (i.body || i.comments.length)" class="selectable px-2 pb-2 text-[13px] leading-[18px] text-muted-foreground">
          <p v-if="i.body" class="whitespace-pre-wrap">{{ i.body }}</p>
          <p v-for="(c, n) in i.comments" :key="n" class="mt-1 whitespace-pre-wrap">{{ c.text }}</p>
        </div>
      </div>
    </div>
    <p v-if="doneCount" class="px-2 text-xs text-faint-foreground" data-testid="items-done">{{ doneCount }} done</p>
  </div>
</template>
