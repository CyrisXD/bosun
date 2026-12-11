<script setup lang="ts">
// The bot panel: its face, what it tracks and its routines. Settings live on their own page.
import type { Item, ItemStatus } from '@bosun/client'
import { BotFace, faceForStatus } from '@bosun/ui'
import { Check } from 'lucide-vue-next'
import { computed, ref, watch } from 'vue'
import { selectedBot, selectedHost, setView } from '../store'
import ComputerView from './ComputerView.vue'
import RoutineList from './RoutineList.vue'

const bot = selectedBot
const host = selectedHost

const GROUPS: { status: ItemStatus; label: string }[] = [
  { status: 'needs_you', label: 'Needs you' },
  { status: 'in_progress', label: 'In progress' },
  { status: 'waiting', label: 'Waiting' },
]
const items = computed(() => (host.value?.items ?? []).filter((i) => i.bot_id === bot.value?.id))
const groups = computed(() =>
  GROUPS.map((g) => ({ ...g, items: items.value.filter((i) => i.status === g.status) })).filter((g) => g.items.length),
)
const doneCount = computed(() => items.value.filter((i) => i.status === 'done').length)
const openItem = ref('')

function finish(item: Item): void {
  void host.value?.client.call('item.set', { id: item.id, status: 'done' })
}

watch(
  () => bot.value?.id,
  () => (openItem.value = ''),
)
</script>

<template>
  <aside v-if="bot && host" class="scroll flex w-[300px] shrink-0 flex-col border-l border-border bg-sidebar" data-testid="panel" aria-label="Bot panel">
    <div class="drag h-11 shrink-0" />
    <div class="flex flex-col items-center px-5 pb-5">
      <BotFace :state="faceForStatus(bot.status)" :color="bot.colour" :size="72" />
      <div class="mt-3 font-medium">{{ bot.name }}</div>
      <div class="text-[13px] text-muted-foreground">{{ host.info?.name ?? host.key }}</div>
    </div>

    <section class="px-3 pb-4" data-testid="items">
      <h2 class="px-2 pb-1 text-xs text-faint-foreground">Items</h2>
      <p v-if="!groups.length" class="px-2 text-[13px] text-muted-foreground">Nothing tracked.</p>
      <div v-for="g in groups" :key="g.status" class="pb-2" :data-group="g.status">
        <div class="flex h-6 items-center gap-1.5 px-2 text-[13px] text-muted-foreground">
          <i v-if="g.status === 'needs_you'" class="size-1.5 rounded-full bg-warning" />
          {{ g.label }}
        </div>
        <div v-for="i in g.items" :key="i.id" class="group rounded-lg hover:bg-secondary" data-testid="item">
          <div class="flex min-h-8 items-center gap-1 px-2">
            <button type="button" class="min-w-0 flex-1 truncate py-1.5 text-left" @click="openItem = openItem === i.id ? '' : i.id">{{ i.title }}</button>
            <button type="button" class="grid size-6 shrink-0 place-items-center rounded-md text-muted-foreground opacity-0 group-hover:opacity-100 hover:bg-accent hover:text-foreground focus-visible:opacity-100" aria-label="Mark done" @click="finish(i)">
              <Check :size="14" />
            </button>
          </div>
          <div v-if="openItem === i.id && (i.body || i.comments.length)" class="selectable px-2 pb-2 text-[13px] leading-[18px] text-muted-foreground">
            <p v-if="i.body" class="whitespace-pre-wrap">{{ i.body }}</p>
            <p v-for="(c, n) in i.comments" :key="n" class="mt-1 whitespace-pre-wrap">{{ c.text }}</p>
          </div>
        </div>
      </div>
      <p v-if="doneCount" class="px-2 text-xs text-faint-foreground" data-testid="items-done">{{ doneCount }} done</p>
    </section>

    <RoutineList :host="host" :bot-id="bot.id" :class="bot.kind === 'automation' && 'order-first'" />

    <ComputerView v-if="bot.kind === 'automation'" :host="host" :bot-id="bot.id" />

    <slot />

    <div class="mt-auto px-3 pb-3">
      <button type="button" class="flex h-8 w-full items-center rounded-lg px-2 text-[13px] text-muted-foreground hover:bg-secondary hover:text-foreground" data-testid="panel-settings" @click="setView('settings')">Settings</button>
    </div>
  </aside>
</template>
