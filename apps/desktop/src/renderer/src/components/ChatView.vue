<script setup lang="ts">
// The chat: header, a windowed message list, find bar and composer.
import { keys } from '../lib/keys'
import { limitLine } from '../lib/limit'
import type { Message } from '@bosun/client'
import { ChevronDown, ChevronUp, Ellipsis, Eraser, PanelRight, Search, X } from 'lucide-vue-next'
import { DropdownMenuContent, DropdownMenuItem, DropdownMenuPortal, DropdownMenuRoot, DropdownMenuTrigger } from 'reka-ui'
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { UiButton } from '@bosun/ui'
import { RUNNING, app, canClear, clearError, selKey, togglePanel, chatKey, earlier, groupNeeds, isClearing, loadEarlier, requestClear, loadOlder, needsOf, needsYou, openWorker, selectChat, selectedBot, selectedChat, selectedChatId, selectedGroup, selectedHost, setView } from '../store'
import AgentStep from './AgentStep.vue'
import Composer from './Composer.vue'
import QueuedMessages from './QueuedMessages.vue'
import { live } from '../lib/usage'
import MessageRow from './MessageRow.vue'
import { useReadMark } from '../lib/unread'
import ViewHeader from './ViewHeader.vue'

// Only the tail of a long chat is in the DOM. Scrolling up reveals more, a page at a time.
const WINDOW = 60
const STEP = 40
const extra = ref(0)
const scroller = ref<HTMLElement>()
const inner = ref<HTMLElement>()
const composer = ref<InstanceType<typeof Composer>>()
let atBottom = true
let lastTop = 0
let revealing = false
const readMark = useReadMark(() => atBottom)

/** The panel is hidden and one of its modes has something new: a dot on the toggle says so. */
const panelNews = computed(() => !app.panelOpen && (app.modeDots[selKey.value]?.length ?? 0) > 0)
const MENU_ITEM = 'flex h-8 cursor-default items-center gap-2 rounded-lg px-2.5 outline-none data-[disabled]:text-faint-foreground data-[highlighted]:bg-accent'
/** What was cleared from this chat and asked for again ("Show earlier messages"), oldest first. */
const archived = computed(() => (app.sel ? earlier[chatKey(app.sel.host, selectedChatId.value)] : undefined))

const bot = selectedBot
const group = selectedGroup
/** The agent this chat runs on, when it cannot answer yet: not installed, too old, or signed out
 * with nothing else to run on. Said before the first message, with the one step that fixes it. */
const unready = computed(() => {
  const b = bot.value
  const a = b && selectedHost.value?.agents.find((x) => x.harness === b.harness)
  // The tests' stand-in agent answers whether or not it is "signed in".
  if (!b || !a || a.state === 'ready' || a.harness === 'fake') return null
  if (a.state === 'signin' && b.source) return null
  return a
})
const title = computed(() => group.value?.name ?? bot.value?.name ?? '')
/** The chat as sent: a message waiting behind a turn is only in the tray above the field, and
 * joins the chat when its turn starts (one place to see and act on it). */
const messages = computed<Message[]>(() => (selectedChat.value?.messages ?? []).filter((m) => !queued.value.has(m.id)))
const start = computed(() => Math.max(0, messages.value.length - WINDOW - extra.value))
const rows = computed(() => messages.value.slice(start.value))
const busy = computed(() => messages.value[messages.value.length - 1]?.status === 'streaming')
/** The owner's messages waiting behind a running turn, as the daemon queues them. */
const queuedIds = computed(() => selectedHost.value?.queued[selectedChatId.value ?? ''] ?? [])
const queued = computed(() => new Set(queuedIds.value))
const queuedMessages = computed(() => queuedIds.value.flatMap((id) => selectedChat.value?.messages.find((m) => m.id === id) ?? []))
const running = computed(() => (selectedHost.value?.workers ?? []).filter((w) => w.bot_id === bot.value?.id && RUNNING.includes(w.status)))
const botsById = computed(() => new Map((selectedHost.value?.bots ?? []).map((b) => [b.id, b])))
/** A group's members, for @ autocomplete. */
const members = computed(() => (group.value?.bot_ids ?? []).flatMap((id) => botsById.value.get(id) ?? []))
const statusText = computed(() => {
  if (bot.value?.limited) return limitLine(bot.value.limit_resets_at)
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

// ---- what needs the owner, and where it is ----
const needsList = computed(() => {
  const host = selectedHost.value
  if (!host) return []
  return group.value ? groupNeeds(host, group.value.id) : bot.value ? needsOf(host, bot.value) : []
})
const need = computed(() => needsList.value[0] ?? null)
/** What the bar points at: something to answer or a worker to see. An item is in the panel, where it stays as long as it likes. */
const barNeed = computed(() => needsList.value.find((n) => n.kind !== 'item') ?? null)
/** The card that needs an answer is in view, so nothing has to point at it. */
const needInView = ref(false)
function findCard(cardId: string): HTMLElement | null {
  return scroller.value?.querySelector<HTMLElement>(`[data-card="${cardId}"]`) ?? null
}
function checkNeed(): void {
  const el = barNeed.value?.cardId ? findCard(barNeed.value.cardId) : null
  const box = scroller.value?.getBoundingClientRect()
  if (!el || !box) return void (needInView.value = false)
  const r = el.getBoundingClientRect()
  // Its buttons are at its foot: enough of the card must show to reach them.
  needInView.value = r.bottom <= box.bottom + 4 && r.bottom - 48 >= box.top
}
async function showNeed(): Promise<void> {
  const n = barNeed.value ?? need.value
  if (!n) return
  if (n.kind === 'worker' && n.workerId) return openWorker(n.workerId)
  if (n.kind === 'item') return setView('overview')
  if (!n.cardId) return
  const at = (): number => messages.value.findIndex((m) => m.id === n.messageId)
  // A bot asked in a group chat: the card is there, not in the bot's own chat.
  if (n.chatId && n.chatId !== selectedChatId.value) {
    const host = selectedHost.value
    if (!host) return
    await selectChat(host.key, n.chatId)
  }
  if (selectedChatId.value !== n.chatId && n.chatId) return
  let index = at()
  if (index < 0) {
    await loadOlder(true)
    index = at()
  }
  if (index >= 0 && index < start.value) extra.value = messages.value.length - WINDOW - index + 5
  await nextTick()
  const el = findCard(n.cardId)
  if (!el) return
  atBottom = false
  el.scrollIntoView({ block: 'center' })
  const amber = getComputedStyle(el).getPropertyValue('--warning').trim() || '#e2a03f'
  el.animate([{ boxShadow: `0 0 0 2px ${amber}` }, { boxShadow: `0 0 0 2px ${amber}` }, { boxShadow: '0 0 0 2px transparent' }], { duration: 1600, easing: 'ease-out' })
  // The keyboard goes to the card, not to a button: Enter must never allow something by itself.
  el.focus({ preventScroll: true })
}

function toBottom(): void {
  const el = scroller.value
  if (el) el.scrollTop = el.scrollHeight
}

async function onScroll(): Promise<void> {
  const el = scroller.value
  if (!el) return
  // Pinned until the owner scrolls up: content that grows between a jump to the bottom and this
  // event must not unpin it.
  atBottom = el.scrollHeight - el.scrollTop - el.clientHeight < 80 || (atBottom && el.scrollTop >= lastTop)
  lastTop = el.scrollTop
  checkNeed()
  readMark.check()
  if (el.scrollTop > 240 || revealing) return
  revealing = true
  try {
    const before = el.scrollHeight
    if (start.value > 0) extra.value += STEP
    else if (selectedChat.value?.more) extra.value += await loadOlder()
    await nextTick()
    // Keep the row the owner was reading in place.
    el.scrollTop += el.scrollHeight - before
  } catch {
    // Not connected: the next scroll tries again.
  } finally {
    revealing = false
  }
}

// Stay pinned to the bottom while content grows (streaming text, charts, diagrams).
let observer: ResizeObserver | null = null
onMounted(() => {
  observer = new ResizeObserver(() => {
    if (atBottom) toBottom()
    checkNeed()
  })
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

watch([barNeed, () => messages.value.length, start], () => void nextTick(checkNeed), { immediate: true, flush: 'post' })
// The bar takes room from the list. At the bottom of the chat, the newest message stays whole.
watch(
  () => !!barNeed.value && !needInView.value,
  async () => {
    await nextTick()
    if (atBottom) toBottom()
  },
  { flush: 'post' },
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
    await loadOlder(true).catch(() => 0)
  },
)
// Jump to the last match when what is found changes, not on every streamed frame (that would undo the
// owner's stepping through matches while a reply comes in).
watch(
  () => `${query.value}|${matches.value.length}`,
  () => matches.value.length && void goTo(matches.value.length - 1),
)
</script>

<template>
  <section v-if="bot || group" class="flex min-w-0 flex-1 flex-col" data-testid="chat">
    <ViewHeader>
      <template #status>
        <span v-if="isClearing" class="working-shimmer truncate text-[13px] text-muted-foreground" data-testid="clearing">Saving to memory…</span>
        <span v-else-if="group" class="text-[13px] text-muted-foreground">{{ group.bot_ids.length }} agents</span>
        <button
          v-if="statusText === 'Needs you' && need" type="button" class="no-drag truncate rounded-md text-[13px] text-warning outline-none hover:underline focus-visible:ring-2 focus-visible:ring-ring"
          :title="need.text" data-testid="bot-status" @click="showNeed">Needs you</button>
        <span v-else-if="statusText" class="truncate text-[13px]" :class="statusText === 'Needs you' ? 'text-warning' : 'text-muted-foreground'" data-testid="bot-status">{{ statusText }}</span>
      </template>
        <button
          v-if="running.length && !app.panelOpen" type="button" class="mr-1 flex h-7 items-center gap-1.5 rounded-lg bg-secondary px-2.5 text-[13px] text-muted-foreground hover:bg-accent hover:text-foreground"
          data-testid="workers-chip" @click="openWorker(running[0]!.id)">
          <i class="size-1.5 rounded-full bg-success" />{{ running.length }} {{ running.length === 1 ? 'worker' : 'workers' }} running
        </button>
        <button type="button" class="grid size-8 place-items-center rounded-lg text-muted-foreground hover:bg-accent hover:text-foreground" aria-label="Find in chat" @click="app.findOpen = !app.findOpen">
          <Search :size="16" :stroke-width="1.75" />
        </button>
        <DropdownMenuRoot>
          <DropdownMenuTrigger class="grid size-8 place-items-center rounded-lg text-muted-foreground outline-none hover:bg-accent hover:text-foreground data-[state=open]:bg-accent" aria-label="More" title="More" data-testid="chat-menu">
            <Ellipsis :size="16" :stroke-width="1.75" />
          </DropdownMenuTrigger>
          <DropdownMenuPortal>
            <DropdownMenuContent align="end" :side-offset="4" class="no-drag z-50 w-52 rounded-xl border border-border bg-popover p-1 text-[13px] outline-none">
              <DropdownMenuItem :class="MENU_ITEM" :disabled="!canClear" data-menu="clear-chat" @select="requestClear">
                <Eraser :size="14" :stroke-width="1.75" class="shrink-0 text-muted-foreground" />
                <span class="flex-1">Clear chat</span>
              </DropdownMenuItem>
            </DropdownMenuContent>
          </DropdownMenuPortal>
        </DropdownMenuRoot>
        <button
          type="button" class="relative grid size-8 place-items-center rounded-lg hover:bg-accent hover:text-foreground focus-visible:bg-accent focus-visible:outline-none"
          :class="app.panelOpen ? 'text-foreground' : 'text-muted-foreground'" :aria-label="app.panelOpen ? 'Hide the panel' : 'Show the panel'"
          :title="`${app.panelOpen ? 'Hide' : 'Show'} the panel (${keys('⌘.')})`" :aria-pressed="app.panelOpen" data-testid="panel-toggle" :data-dot="panelNews || undefined" @click="togglePanel">
          <PanelRight :size="16" :stroke-width="1.75" />
          <i v-if="panelNews" class="absolute top-1.5 right-1.5 size-1.5 rounded-full bg-foreground ring-2 ring-background" data-testid="panel-toggle-dot" />
        </button>
    </ViewHeader>

    <div v-if="app.findOpen" class="mx-auto flex w-full max-w-[var(--chat-width,48rem)] items-center gap-1 px-6 pb-2" data-testid="find-bar">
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

    <div ref="scroller" class="scroll min-h-0 flex-1" data-testid="messages" data-pictures @scroll.passive="onScroll">
      <div ref="inner" class="chat-text mx-auto w-full max-w-[var(--chat-width,48rem)] px-6 pt-2 pb-4" data-testid="chat-column">
        <p v-if="selectedChat?.loaded && !messages.length" class="pt-[22vh] text-center text-muted-foreground" data-testid="chat-empty">
          {{ group ? 'Say @Name to pick who answers.' : bot?.kind === 'main' ? `Ask ${title} what is going on, or to set up a project, an agent, an automation or a group.` : `Tell ${title} its job.` }}
        </p>
        <template v-if="archived && start === 0 && !selectedChat?.more">
          <button v-if="archived.more" type="button" class="mx-auto block py-2 text-[13px] text-muted-foreground hover:text-foreground hover:underline" data-testid="archive-more" @click="loadEarlier">Show more</button>
          <div class="opacity-70" data-testid="archive">
            <MessageRow
              v-for="m in archived.messages" :key="m.id" :message="m" :bot="m.bot_id ? (botsById.get(m.bot_id) ?? bot) : bot" :show-name="!!group"
              @open-worker="openWorker" @show-earlier="loadEarlier" />
          </div>
        </template>
        <MessageRow
          v-for="m in rows" :key="m.id" :message="m" :bot="m.bot_id ? (botsById.get(m.bot_id) ?? bot) : bot" :show-name="!!group"
          :find="query.trim().length >= 2 ? query.trim() : undefined" :current="m.id === currentId" :usage="live.messages[m.id]"
          @open-worker="openWorker" @show-earlier="loadEarlier" />
        <p v-if="clearError" class="py-2 text-center text-[13px] text-destructive" data-testid="clear-error">{{ clearError }}</p>
      </div>
    </div>

    <!-- What needs the owner and a way to it, whenever it is not already in view. -->
    <div v-if="barNeed && !needInView" class="mx-auto w-full max-w-[var(--chat-width,48rem)] px-6 pb-2" data-testid="needs-bar" :data-kind="barNeed.kind">
      <div class="flex min-h-10 items-center gap-2.5 rounded-xl border border-warning/35 bg-warning/10 py-1 pr-1.5 pl-3.5 text-[13px]">
        <i class="size-2 shrink-0 rounded-full bg-warning" />
        <span class="min-w-0 flex-1 truncate" :title="barNeed.text"><span class="font-medium text-warning">Needs you</span><span class="mx-1.5 text-faint-foreground">·</span>{{ barNeed.text }}</span>
        <span v-if="needsList.length > 1" class="shrink-0 text-muted-foreground" data-testid="needs-more">+{{ needsList.length - 1 }} more</span>
        <UiButton size="sm" variant="outline" class="bg-background" data-testid="needs-show" @click="showNeed">{{ barNeed.kind === 'card' ? 'Show' : 'Open terminal' }}</UiButton>
      </div>
    </div>
    <div v-if="unready && selectedHost" class="mx-auto w-full max-w-[var(--chat-width,48rem)] px-6 pb-2" data-testid="agent-fix" :data-state="unready.state">
      <div class="rounded-xl border border-warning/35 bg-warning/10 px-3.5 py-2">
        <p class="text-[13px] font-medium">{{ unready.state === 'missing' ? `${unready.name} is not installed on ${selectedHost.info?.name ?? 'this computer'}` : unready.state === 'old' ? `${unready.name} is too old here` : `${unready.name} is not signed in` }}. {{ bot?.name }} cannot answer until it is.</p>
        <AgentStep :host="selectedHost" :harness="unready.harness" />
      </div>
    </div>
    <QueuedMessages v-if="queuedMessages.length" :messages="queuedMessages" :edit="(t: string) => composer?.setText(t)" />
    <Composer ref="composer" :busy="busy" :placeholder="group ? `Message ${title}: @Name picks who answers` : `Message ${title}`" :mentions="group ? members : undefined" />
  </section>
</template>
