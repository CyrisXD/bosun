<script setup lang="ts">
// A chat with one bot or a group. Only the tail of a long chat is in the page; scrolling up
// reveals more, a page at a time.
import type { Attachment, MentionRef, Message } from '@bosun/client'
import { BotFace, faceForStatus } from '@bosun/ui'
import { FolderGit2, UsersRound } from 'lucide-vue-next'
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import Composer from '../components/Composer.vue'
import MessageRow from '../components/MessageRow.vue'
import TopBar from '../components/TopBar.vue'
import { mark, painted } from '../measure'
import { type Screen, app, chatKey, hostOf, loadOlder, push, send } from '../store'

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
const subtitle = computed(() => {
  if (host.value && host.value.state !== 'open') return 'Not connected'
  if (group.value) return members.value.map((m) => m.name).join(', ')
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

async function onSend(text: string, files: Attachment[], mentions: MentionRef[]): Promise<void> {
  if (!host.value) return
  atBottom = true
  await send(host.value, props.screen.chatId, text, files, mentions).catch(() => {})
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
    </TopBar>
    <div ref="scroller" class="scroll min-h-0 flex-1 overflow-y-auto" data-testid="messages" data-pictures @scroll.passive="onScroll">
      <div ref="inner" class="px-3 pt-2 pb-3">
        <p v-if="chat?.loaded && !messages.length" class="px-4 pt-16 text-center text-[15px] text-muted-foreground">Say something to {{ group?.name ?? bot?.name }}.</p>
        <MessageRow v-for="m in rows" :key="m.id" :message="m" :bot="m.bot_id ? (botsById.get(m.bot_id) ?? null) : bot" :host="host!" :show-name="!!group" />
      </div>
    </div>
    <Composer v-if="host" :host="host" :busy="busy" :placeholder="`Message ${group?.name ?? bot?.name ?? ''}`" :mentions="group ? members : undefined" :self="group ? null : bot" @send="onSend" @stop="stop" />
  </div>
</template>
