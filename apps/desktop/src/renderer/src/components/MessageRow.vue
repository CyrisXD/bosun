<script setup lang="ts">
import { avatarOf } from '../lib/avatars'
import type { Bot, Message, UsageTotal } from '@bosun/client'
import { BlockView, BotFace, MarkdownText, type MentionBlock, MentionText, ToolSteps, cardsLast, faceForStatus } from '@bosun/ui'
import { CircleAlert } from 'lucide-vue-next'
import { computed, onBeforeUnmount, ref, watch } from 'vue'
import { type MenuEntry, copyText } from '../lib/menu'
import { reviewWorker } from '../lib/source'
import { answerCard, app, imageUrl, resendMessage, selectedHost } from '../store'
import RowMenu from './RowMenu.vue'

const props = defineProps<{ message: Message; bot: Bot | null; showName?: boolean; find?: string; current?: boolean; usage?: UsageTotal }>()
defineEmits<{ 'open-worker': [workerId: string]; 'show-earlier': [] }>()

const streaming = computed(() => props.message.status === 'streaming')
const face = computed(() => {
  if (props.message.status === 'error') return 'error'
  return streaming.value ? faceForStatus(props.bot?.status === 'idle' ? 'thinking' : (props.bot?.status ?? 'thinking')) : 'idle'
})
// Cards go after the words that explain them, whatever order the agent made them in.
const visible = computed(() =>
  cardsLast(props.message.blocks)
    .filter(({ block: b }) => b.type !== 'tools' || app.showTools)
    .map(({ block: b, index }) => ({ index, block: b.type === 'image' ? { ...b, url: imageUrl(b.url) } : b })),
)
// While a reply is being made, a moving "Working" line with the time it has taken, and (with tool
// steps hidden) the step it is on: a turn can run tools for minutes with nothing else to show.
const now = ref(Date.now())
let tick: ReturnType<typeof setInterval> | undefined
watch(
  streaming,
  (on) => {
    clearInterval(tick)
    tick = on ? setInterval(() => (now.value = Date.now()), 1000) : undefined
    now.value = Date.now()
  },
  { immediate: true },
)
onBeforeUnmount(() => clearInterval(tick))
const elapsed = computed(() => {
  const s = Math.max(0, Math.floor((now.value - props.message.created_at) / 1000))
  return s < 60 ? `${s}s` : `${Math.floor(s / 60)}m ${String(s % 60).padStart(2, '0')}s`
})
const step = computed(() => {
  if (app.showTools) return null
  const tools = props.message.blocks.find((b) => b.type === 'tools')
  const last = tools?.type === 'tools' ? tools.steps.at(-1) : undefined
  return last ? { name: last.name.replace(/^mcp__bosun__/, ''), summary: last.summary } : null
})
/** A tag's chip wears the bot's or project's colour. */
const tagColour = (m: MentionBlock): string | undefined =>
  (m.kind === 'project' ? selectedHost.value?.projects : selectedHost.value?.bots)?.find((x) => x.id === m.id)?.colour
const openUrl = (url: string) => void window.bosunShell.openExternal(url)

// Right-click: copy what is selected, or the whole message.
const selection = ref('')
const text = computed(() => props.message.blocks.flatMap((b) => (b.type === 'text' ? [b.text] : b.type === 'decision' ? [b.question] : [])).join('\n\n'))
const menu = computed<MenuEntry[]>(() => [
  ...(selection.value ? [{ label: 'Copy', id: 'copy-selection', run: () => copyText(selection.value) }] : []),
  { label: 'Copy message', id: 'copy-message', run: () => copyText(text.value), disabled: !text.value },
])
const resending = ref(false)
async function sendAgain(): Promise<void> {
  resending.value = true
  try {
    await resendMessage(props.message.id)
  } finally {
    resending.value = false
  }
}
const readSelection = (): void => void (selection.value = window.getSelection()?.toString() ?? '')
</script>

<template>
  <!-- The owner: a bubble on the right. -->
  <RowMenu v-if="message.role === 'user'" :items="menu">
  <div :data-mid="message.id" data-role="user" class="flex justify-end py-1.5" @contextmenu.capture="readSelection">
    <div class="flex max-w-[78%] flex-col items-end gap-1.5">
      <template v-for="(b, i) in message.blocks" :key="i">
        <div
          v-if="b.type === 'text'"
          class="selectable rounded-bubble bg-chat-user px-3.5 py-2 whitespace-pre-wrap text-chat-user-foreground"
          :class="current && 'ring-2 ring-warning/60'"
          style="overflow-wrap: anywhere"
        ><MentionText :text="b.text" :blocks="message.blocks" :colour-of="tagColour" /></div>
        <!-- A skill asked for with no words: the chip alone in a bubble. With words, the text's bubble has it. -->
        <div v-else-if="b.type === 'skill_use' && !message.blocks.some((x) => x.type === 'text')" class="rounded-bubble bg-chat-user px-3.5 py-2 text-chat-user-foreground"><MentionText text="" :blocks="message.blocks" /></div>
        <BlockView v-else :block="b.type === 'image' ? { ...b, url: imageUrl(b.url) } : b" />
      </template>
      <!-- Waited in the queue when the host stopped, and is too old to run by itself. -->
      <span v-if="message.status === 'error'" data-testid="not-sent" class="flex items-center gap-1.5 text-xs text-muted-foreground">
        <CircleAlert :size="12" :stroke-width="1.75" class="text-destructive" aria-hidden="true" />Not sent
        <button type="button" class="rounded font-medium text-foreground underline-offset-2 outline-none hover:underline focus-visible:ring-1 focus-visible:ring-ring disabled:opacity-50" :disabled="resending" data-testid="send-again" @click="sendAgain">Send again</button>
      </span>
    </div>
  </div>
  </RowMenu>
  <!-- System notes: one quiet line. -->
  <div v-else-if="message.role === 'system'" :data-mid="message.id" class="flex flex-col items-center gap-1 py-2">
    <BlockView v-for="(b, i) in message.blocks" :key="i" :block="b" @show-earlier="$emit('show-earlier')" @library-undo="selectedHost?.client.call('library.undo', { message_id: message.id }).catch(() => undefined)">
      <template #text="{ text }"><span class="max-w-full text-center text-[13px] text-muted-foreground [overflow-wrap:anywhere]">{{ text }}</span></template>
    </BlockView>
  </div>
  <!-- A bot: face on the left, plain text and blocks. No bubble. -->
  <RowMenu v-else :items="menu">
  <div :data-mid="message.id" data-role="bot" :data-status="message.status" :data-cost="usage?.cost_usd ?? undefined" class="flex gap-3 py-2.5" @contextmenu.capture="readSelection">
    <BotFace :state="face" :color="bot?.colour" :image="avatarOf(bot)" :size="28" :still="!streaming" class="mt-0.5" />
    <div class="flex min-w-0 flex-1 flex-col items-start gap-2" :class="current && 'rounded-lg ring-2 ring-warning/60 ring-offset-4 ring-offset-background'">
      <div v-if="showName" class="text-[13px] leading-[18px] font-medium" :style="{ color: bot?.colour }">{{ bot?.name }}</div>
      <template v-for="{ block: b, index: i } in visible" :key="i">
        <BlockView :block="b" :accent="bot?.colour" @answer="answerCard" @open-url="openUrl" @open-worker="(w) => $emit('open-worker', w)" @review-worker="reviewWorker">
          <template #text="{ text }">
            <MarkdownText :text="text" :streaming="streaming" :find="find" :dark="app.theme === 'dark'" class="w-full max-w-[72ch]" />
          </template>
          <template #tools="{ steps, durationMs }">
            <ToolSteps :steps="steps" :duration-ms="durationMs" :live="streaming" />
          </template>
        </BlockView>
      </template>
      <div v-if="streaming" data-testid="working-line" class="flex max-w-full min-w-0 items-baseline gap-1.5 text-[13px] leading-[18px] text-muted-foreground" role="status">
        <span class="working-shimmer shrink-0 font-medium">Working</span>
        <span class="shrink-0 tabular-nums" data-testid="working-time">{{ elapsed }}</span>
        <template v-if="step">
          <span class="shrink-0" aria-hidden="true">·</span>
          <span class="shrink-0 text-foreground/80">{{ step.name }}</span>
          <span v-if="step.summary" class="truncate font-mono text-xs">{{ step.summary }}</span>
        </template>
      </div>
    </div>
  </div>
  </RowMenu>
</template>
