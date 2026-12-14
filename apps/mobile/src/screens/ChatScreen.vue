<script setup lang="ts">
// A chat with one bot or a group. Only the tail of a long chat is in the page; scrolling up
// reveals more, a page at a time.
import type { Attachment, MentionRef, Message } from '@bosun/client'
import { BotFace, faceForStatus, resetsAt } from '@bosun/ui'
import { Ellipsis, FolderGit2, UsersRound } from 'lucide-vue-next'
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import Composer from '../components/Composer.vue'
import MessageRow from '../components/MessageRow.vue'
import TopBar from '../components/TopBar.vue'
import { mark, painted } from '../measure'
import { type Screen, app, chatKey, clearChat, hostOf, loadOlder, push, send } from '../store'

const props = defineProps<{ screen: Extract<Screen, { name: 'chat' }> }>()
const WINDOW = 40
const STEP = 40
const extra = ref(0)
const scroller = ref<HTMLElement>()
const inner = ref<HTMLElement>()
let atBottom = true
let revealing = false

const host = computed(() => hostOf(props.screen.host))
const bot = computed(() => host.value?.bots.find((b) => b.id === props.screen.botId) ?? null)
const group = computed(() => host.value?.groups.find((g) => g.id === props.screen.groupId) ?? null)
const chat = computed(() => app.chats[chatKey(props.screen.host, props.screen.chatId)] ?? null)
const messages = computed<Message[]>(() => chat.value?.messages ?? [])
const start = computed(() => Math.max(0, messages.value.length - WINDOW - extra.value))
const rows = computed(() => messages.value.slice(start.value))
const busy = computed(() => messages.value[messages.value.length - 1]?.status === 'streaming')
const botsById = computed(() => new Map((host.value?.bots ?? []).map((b) => [b.id, b])))
const members = computed(() => (group.value?.bot_ids ?? []).flatMap((id) => botsById.value.get(id) ?? []))
const STATUS: Record<string, string> = { thinking: 'Thinking', working: 'Working', coding: 'Working', waiting: 'Needs you' }
const clearing = ref(false)
const menuOpen = ref(false)
const clearError = ref('')
/** What was cleared, when asked for ("Show earlier messages"), oldest first. */
const earlier = ref<Message[]>([])
const earlierMore = ref(false)
async function onClear(): Promise<void> {
  menuOpen.value = false
  if (!host.value) return
  clearError.value = ''
  clearing.value = true
  try {
    if (await clearChat(host.value, props.screen.chatId, (q) => window.confirm(q))) earlier.value = []
  } catch (e) {
    clearError.value = (e as Error).message
  } finally {
    clearing.value = false
  }
}
async function showEarlier(): Promise<void> {
  if (!host.value) return
  const older = await host.value.client.call('chat.archive', { chat_id: props.screen.chatId, before_seq: earlier.value[0]?.seq, limit: 60 })
  earlier.value = [...older, ...earlier.value]
  earlierMore.value = older.length === 60
}
const subtitle = computed(() => {
  if (host.value && host.value.state !== 'open') return 'Not connected'
  if (clearing.value) return 'Saving to memory…'
  if (group.value) return members.value.map((m) => m.name).join(', ')
  if (bot.value?.limited) return bot.value.limit_resets_at ? `Waiting for the limit · resets ${resetsAt(bot.value.limit_resets_at)}` : 'Waiting for the limit'
  return STATUS[bot.value?.status ?? ''] ?? ''
})

function toBottom(): void {
  const el = scroller.value
  if (el) el.scrollTop = el.scrollHeight
}
async function onScroll(): Promise<void> {
  const el = scroller.value
  if (!el) return
  atBottom = el.scrollHeight - el.scrollTop - el.clientHeight < 80
  checkRead()
  if (el.scrollTop > 240 || revealing || !host.value) return
  revealing = true
  const before = el.scrollHeight
  if (start.value > 0) extra.value += STEP
  else if (chat.value?.more) extra.value += await loadOlder(host.value, props.screen.chatId)
  await nextTick()
  // Keep the row being read in place.
  el.scrollTop += el.scrollHeight - before
  revealing = false
}

// ---- read: on top of the stack, the app in front, scrolled to the newest message ----
const onTop = computed(() => app.stack[app.stack.length - 1] === props.screen)
const looking = ref(document.visibilityState === 'visible')
const seen = (): void => void (looking.value = document.visibilityState === 'visible')
const unread = computed(() => (group.value ?? bot.value)?.unread ?? 0)
/** What was sent last: a "Mark as unread" from the Mac stays until the owner comes back here. */
let sent = ''
function checkRead(): void {
  if (!host.value || !unread.value || !onTop.value || !looking.value || !atBottom) return
  const done = messages.value.filter((m) => m.status !== 'streaming')
  const seq = done[done.length - 1]?.seq
  if (seq === undefined || sent === `${seq}`) return
  sent = `${seq}`
  void host.value.client.call('chat.read', { chat_id: props.screen.chatId, seq }).catch(() => undefined)
}
watch(onTop, (top) => void (top || (sent = '')))
watch([unread, onTop, looking, () => messages.value.length, () => messages.value.at(-1)?.status], checkRead, { flush: 'post', immediate: true })
onMounted(() => document.addEventListener('visibilitychange', seen))
onBeforeUnmount(() => document.removeEventListener('visibilitychange', seen))

let observer: ResizeObserver | null = null
onMounted(() => {
  // Stay pinned to the bottom while content grows (streaming text, charts) and when the keyboard opens.
  observer = new ResizeObserver(() => atBottom && toBottom())
  if (inner.value) observer.observe(inner.value)
  if (scroller.value) observer.observe(scroller.value)
  toBottom()
})
onBeforeUnmount(() => observer?.disconnect())
watch(
  () => chat.value?.loaded,
  async (loaded) => {
    if (!loaded) return
    await nextTick()
    toBottom()
    await painted()
    mark('chat-shown', { messages: messages.value.length })
  },
  { immediate: true },
)
watch(
  () => messages.value.length,
  async () => {
    if (!atBottom) return
    await nextTick()
    toBottom()
  },
)

async function onSend(text: string, files: Attachment[], mentions: MentionRef[], skill?: string): Promise<void> {
  if (!host.value) return
  atBottom = true
  await send(host.value, props.screen.chatId, text, files, mentions, skill).catch(() => {})
  await nextTick()
  toBottom()
}
function stop(): void {
  void host.value?.client.call('chat.cancel', { chat_id: props.screen.chatId })
}
</script>

<template>
  <div class="flex h-full flex-col bg-background" data-testid="chat" :data-chat="group?.name ?? bot?.name">
    <TopBar :title="group?.name ?? bot?.name ?? ''" :subtitle="subtitle">
      <template #lead>
        <span v-if="group" class="mr-2 grid size-8 shrink-0 place-items-center rounded-full bg-secondary text-muted-foreground"><UsersRound :size="16" :stroke-width="1.75" /></span>
        <BotFace v-else :state="faceForStatus(bot?.status ?? 'idle')" :color="bot?.colour" :size="32" :still="bot?.status === 'idle'" class="mr-2 shrink-0" />
      </template>
      <button
        v-if="bot?.project_id" type="button" class="press grid size-11 shrink-0 place-items-center rounded-full text-muted-foreground" aria-label="Project" data-testid="chat-project"
        @click="push({ name: 'project', host: screen.host, projectId: bot.project_id })">
        <FolderGit2 :size="20" :stroke-width="1.75" />
      </button>
      <div class="relative">
        <button type="button" class="press grid size-11 shrink-0 place-items-center rounded-full text-muted-foreground" aria-label="More" data-testid="chat-menu" @click="menuOpen = !menuOpen">
          <Ellipsis :size="20" :stroke-width="1.75" />
        </button>
        <div v-if="menuOpen" class="absolute top-full right-0 z-20 w-44 rounded-xl border border-border bg-popover p-1 text-[15px]" role="menu">
          <button type="button" role="menuitem" class="press flex h-11 w-full items-center rounded-lg px-3 text-left disabled:text-faint-foreground" :disabled="busy || clearing || !messages.length" data-testid="clear-chat" @click="onClear">Clear chat</button>
        </div>
      </div>
    </TopBar>
    <div ref="scroller" class="scroll min-h-0 flex-1 overflow-y-auto" data-testid="messages" data-pictures @scroll.passive="onScroll">
      <div ref="inner" class="px-3 pt-2 pb-3">
        <p v-if="chat?.loaded && !messages.length" class="px-4 pt-16 text-center text-[15px] text-muted-foreground">Say something to {{ group?.name ?? bot?.name }}.</p>
        <template v-if="earlier.length && start === 0 && !chat?.more">
          <button v-if="earlierMore" type="button" class="press mx-auto block py-2 text-[13px] text-muted-foreground" @click="showEarlier">Show more</button>
          <div class="opacity-70" data-testid="archive">
            <MessageRow v-for="m in earlier" :key="m.id" :message="m" :bot="m.bot_id ? (botsById.get(m.bot_id) ?? null) : bot" :host="host!" :show-name="!!group" @show-earlier="showEarlier" />
          </div>
        </template>
        <MessageRow v-for="m in rows" :key="m.id" :message="m" :bot="m.bot_id ? (botsById.get(m.bot_id) ?? null) : bot" :host="host!" :show-name="!!group" @show-earlier="showEarlier" />
        <p v-if="clearError" class="py-2 text-center text-[13px] text-destructive">{{ clearError }}</p>
      </div>
    </div>
    <Composer v-if="host" :host="host" :busy="busy" :placeholder="`Message ${group?.name ?? bot?.name ?? ''}`" :mentions="group ? members : undefined" :self="group ? null : bot" :chat-id="screen.chatId" @send="onSend" @stop="stop" @clear="onClear" />
  </div>
</template>
