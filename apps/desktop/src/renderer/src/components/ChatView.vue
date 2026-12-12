<script setup lang="ts">
// The chat: header, a windowed message list, find bar and composer.
import type { Message } from '@bosun/client'
import { ChevronDown, ChevronUp, Search, Settings2, SquareTerminal, X } from 'lucide-vue-next'
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { RUNNING, app, loadOlder, needsYou, openWorker, selectedBot, selectedChat, selectedChatId, selectedGroup, selectedHost, selectedProject, setView } from '../store'
import Composer from './Composer.vue'
import { live } from '../lib/usage'
import MessageRow from './MessageRow.vue'
import TerminalDrawer from './TerminalDrawer.vue'
import ViewHeader from './ViewHeader.vue'

// Only the tail of a long chat is in the DOM. Scrolling up reveals more, a page at a time.
const WINDOW = 60
const STEP = 40
const extra = ref(0)
const scroller = ref<HTMLElement>()
const inner = ref<HTMLElement>()
const composer = ref<InstanceType<typeof Composer>>()
let atBottom = true
let revealing = false

const bot = selectedBot
const group = selectedGroup
const title = computed(() => group.value?.name ?? bot.value?.name ?? '')
const messages = computed<Message[]>(() => selectedChat.value?.messages ?? [])
const start = computed(() => Math.max(0, messages.value.length - WINDOW - extra.value))
const rows = computed(() => messages.value.slice(start.value))
const busy = computed(() => messages.value[messages.value.length - 1]?.status === 'streaming')
const running = computed(() => (selectedHost.value?.workers ?? []).filter((w) => w.bot_id === bot.value?.id && RUNNING.includes(w.status)))
const botsById = computed(() => new Map((selectedHost.value?.bots ?? []).map((b) => [b.id, b])))
/** A group's members, for @ autocomplete. */
const members = computed(() => (group.value?.bot_ids ?? []).flatMap((id) => botsById.value.get(id) ?? []))
const statusText = computed(() => {
  switch (bot.value?.status) {
    case 'thinking':
      return 'Thinking'
    case 'working':
    case 'coding':
      return 'Working'
    case 'waiting':
      return 'Needs you'
    default:
      // A worker of its waits, or something it tracks does.
      return bot.value && selectedHost.value && needsYou(selectedHost.value, bot.value) ? 'Needs you' : ''
  }
})

function toBottom(): void {
  const el = scroller.value
  if (el) el.scrollTop = el.scrollHeight
}

async function onScroll(): Promise<void> {
  const el = scroller.value
  if (!el) return
  atBottom = el.scrollHeight - el.scrollTop - el.clientHeight < 80
  if (el.scrollTop > 240 || revealing) return
  revealing = true
  const before = el.scrollHeight
  if (start.value > 0) extra.value += STEP
  else if (selectedChat.value?.more) extra.value += await loadOlder()
  await nextTick()
  // Keep the row the owner was reading in place.
  el.scrollTop += el.scrollHeight - before
  revealing = false
}

// Stay pinned to the bottom while content grows (streaming text, charts, diagrams).
let observer: ResizeObserver | null = null
onMounted(() => {
  observer = new ResizeObserver(() => atBottom && toBottom())
  if (inner.value) observer.observe(inner.value)
  toBottom()
  composer.value?.focus()
})
onBeforeUnmount(() => observer?.disconnect())
watch(
  () => selectedChatId.value,
  async () => {
    extra.value = 0
    atBottom = true
    query.value = ''
    await nextTick()
    toBottom()
    composer.value?.focus()
  },
)
watch(
  () => messages.value.length,
  async (n, old) => {
    // The owner's own message always brings the view back to the bottom.
    if (n > old && messages.value[n - 1]?.role === 'user') atBottom = true
    await nextTick()
    if (atBottom) toBottom()
  },
)

// ---- find in chat ----
const query = ref('')
const findInput = ref<HTMLInputElement>()
const current = ref(0)
const textOf = (m: Message) => m.blocks.map((b) => (b.type === 'text' ? b.text : b.type === 'decision' ? b.question : '')).join('\n')
const matches = computed(() => {
  const q = query.value.trim().toLowerCase()
  if (q.length < 2) return []
  return messages.value.flatMap((m, i) => (textOf(m).toLowerCase().includes(q) ? [i] : []))
})
const currentId = computed(() => messages.value[matches.value[current.value] ?? -1]?.id)

async function goTo(n: number): Promise<void> {
  const count = matches.value.length
  if (!count) return
  current.value = (n + count) % count
  const index = matches.value[current.value]!
  if (index < start.value) extra.value = messages.value.length - WINDOW - index + 5
  await nextTick()
  scroller.value?.querySelector(`[data-mid="${currentId.value}"]`)?.scrollIntoView({ block: 'center' })
}

watch(
  () => app.findOpen,
  async (open) => {
    if (!open) {
      query.value = ''
      return
    }
    await nextTick()
    findInput.value?.focus()
    // Search the whole chat, not just what is loaded.
    await loadOlder(true)
  },
)
watch(matches, (m) => m.length && void goTo(m.length - 1))
</script>

<template>
  <section v-if="bot || group" class="flex min-w-0 flex-1 flex-col" data-testid="chat">
    <ViewHeader>
      <template #status>
        <span v-if="group" class="text-[13px] text-muted-foreground">{{ group.bot_ids.length }} bots</span>
        <span v-if="statusText" class="truncate text-[13px]" :class="statusText === 'Needs you' ? 'text-warning' : 'text-muted-foreground'" data-testid="bot-status">{{ statusText }}</span>
      </template>
        <button
          v-if="running.length && !app.panelOpen" type="button" class="mr-1 flex h-7 items-center gap-1.5 rounded-lg bg-secondary px-2.5 text-[13px] text-muted-foreground hover:bg-accent hover:text-foreground"
          data-testid="workers-chip" @click="openWorker(running[0]!.id)">
          <i class="size-1.5 rounded-full bg-success" />{{ running.length }} {{ running.length === 1 ? 'worker' : 'workers' }} running
        </button>
        <button v-if="bot" type="button" class="grid size-8 place-items-center rounded-lg text-muted-foreground hover:bg-accent hover:text-foreground" aria-label="Terminals" :aria-pressed="app.drawerOpen" data-testid="toggle-drawer" @click="app.drawerOpen = !app.drawerOpen">
          <SquareTerminal :size="16" :stroke-width="1.75" />
        </button>
        <button type="button" class="grid size-8 place-items-center rounded-lg text-muted-foreground hover:bg-accent hover:text-foreground" aria-label="Find in chat" @click="app.findOpen = !app.findOpen">
          <Search :size="16" :stroke-width="1.75" />
        </button>
        <button v-if="bot && !selectedProject" type="button" class="grid size-8 place-items-center rounded-lg text-muted-foreground hover:bg-accent hover:text-foreground" aria-label="Bot settings" title="Settings" data-testid="open-bot-settings" @click="setView('settings')">
          <Settings2 :size="16" :stroke-width="1.75" />
        </button>
    </ViewHeader>

    <div v-if="app.findOpen" class="mx-auto flex w-full max-w-3xl items-center gap-1 px-6 pb-2" data-testid="find-bar">
      <label class="flex h-8 flex-1 items-center gap-2 rounded-lg bg-secondary px-2.5">
        <Search :size="14" :stroke-width="1.75" class="text-muted-foreground" />
        <input
          ref="findInput" v-model="query" placeholder="Find in chat" class="selectable min-w-0 flex-1 bg-transparent outline-none placeholder:text-faint-foreground"
          @keydown.enter.prevent="goTo(current + ($event.shiftKey ? -1 : 1))" @keydown.esc="app.findOpen = false" />
        <span v-if="query.trim().length >= 2" class="text-xs text-muted-foreground tabular-nums" data-testid="find-count">
          {{ matches.length ? `${current + 1} of ${matches.length}` : 'No results' }}
        </span>
      </label>
      <button type="button" class="grid size-8 place-items-center rounded-lg text-muted-foreground hover:bg-accent" aria-label="Previous match" @click="goTo(current - 1)"><ChevronUp :size="16" /></button>
      <button type="button" class="grid size-8 place-items-center rounded-lg text-muted-foreground hover:bg-accent" aria-label="Next match" @click="goTo(current + 1)"><ChevronDown :size="16" /></button>
      <button type="button" class="grid size-8 place-items-center rounded-lg text-muted-foreground hover:bg-accent" aria-label="Close find" @click="app.findOpen = false"><X :size="16" /></button>
    </div>

    <div ref="scroller" class="scroll min-h-0 flex-1" data-testid="messages" @scroll.passive="onScroll">
      <div ref="inner" class="mx-auto w-full max-w-3xl px-6 pt-2 pb-4">
        <p v-if="selectedChat?.loaded && !messages.length" class="pt-[22vh] text-center text-muted-foreground" data-testid="chat-empty">
          {{ group ? 'Say @Name to pick who answers.' : bot?.kind === 'main' ? `Ask ${title} what is going on, or to set up a project, a bot, an automation or a group.` : `Tell ${title} its job.` }}
        </p>
        <MessageRow
          v-for="m in rows" :key="m.id" :message="m" :bot="m.bot_id ? (botsById.get(m.bot_id) ?? bot) : bot" :show-name="!!group"
          :find="query.trim().length >= 2 ? query.trim() : undefined" :current="m.id === currentId" :usage="live.messages[m.id]"
          @open-worker="openWorker" />
      </div>
    </div>

    <TerminalDrawer v-if="app.drawerOpen && bot" />
    <Composer ref="composer" :busy="busy" :placeholder="group ? `Message ${title}: @Name picks who answers` : `Message ${title}`" :mentions="group ? members : undefined" />
  </section>
</template>
