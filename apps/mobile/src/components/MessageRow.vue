<script setup lang="ts">
// One message. The owner's is a bubble on the right; a bot's is its face, plain text and blocks.
import type { Bot, Message } from '@bosun/client'
import { BlockView, BotFace, MarkdownText, type MentionBlock, MentionText, ToolSteps, cardsLast, faceForStatus } from '@bosun/ui'
import { CircleAlert } from 'lucide-vue-next'
import { computed, ref } from 'vue'
import { type Host, answerCard, app, imageUrl, push } from '../store'

const props = defineProps<{ message: Message; bot: Bot | null; host: Host; showName?: boolean }>()
defineEmits<{ 'show-earlier': [] }>()

const streaming = computed(() => props.message.status === 'streaming')
const face = computed(() => {
  if (props.message.status === 'error') return 'error'
  return streaming.value ? faceForStatus(props.bot?.status === 'idle' ? 'thinking' : (props.bot?.status ?? 'thinking')) : 'idle'
})
// Cards go after the words that explain them, whatever order the agent made them in.
const blocks = computed(() =>
  cardsLast(props.message.blocks).map(({ block: b, index }) => ({ index, block: b.type === 'image' ? { ...b, url: imageUrl(props.host, b.url) } : b })),
)
/** A tag's chip wears the bot's or project's colour. */
const tagColour = (m: MentionBlock): string | undefined => (m.kind === 'project' ? props.host.projects : props.host.bots).find((x) => x.id === m.id)?.colour
const resending = ref(false)
async function sendAgain(): Promise<void> {
  resending.value = true
  try {
    await props.host.client.call('chat.resend', { message_id: props.message.id })
  } catch {
    // Sent already (from another device): the chat's re-read shows it.
  } finally {
    resending.value = false
  }
}
const openUrl = (url: string): void => void window.open(url, '_blank')
function openWorker(id: string, what: 'terminal' | 'diff'): void {
  const worker = props.host.workers.find((w) => w.id === id)
  if (!worker) return
  if (what === 'terminal') push({ name: 'terminal', host: props.host.key, workerId: id })
  else push({ name: 'diff', host: props.host.key, projectId: worker.project_id, workerId: id })
}
</script>

<template>
  <div v-if="message.role === 'user'" :data-mid="message.id" data-role="user" class="flex justify-end py-1.5">
    <div class="flex max-w-[84%] flex-col items-end gap-1.5">
      <template v-for="(b, i) in message.blocks" :key="i">
        <div v-if="b.type === 'text'" class="selectable rounded-bubble bg-chat-user px-3.5 py-2 whitespace-pre-wrap text-chat-user-foreground" style="overflow-wrap: anywhere"><MentionText :text="b.text" :blocks="message.blocks" :colour-of="tagColour" /></div>
        <div v-else-if="b.type === 'skill_use' && !message.blocks.some((x) => x.type === 'text')" class="rounded-bubble bg-chat-user px-3.5 py-2 text-chat-user-foreground"><MentionText text="" :blocks="message.blocks" /></div>
        <BlockView v-else :block="b.type === 'image' ? { ...b, url: imageUrl(host, b.url) } : b" />
      </template>
      <!-- Waited in the queue when the host stopped, and was too old to run by itself. -->
      <span v-if="message.status === 'error'" data-testid="not-sent" class="flex items-center gap-1.5 text-xs text-muted-foreground">
        <CircleAlert :size="12" :stroke-width="1.75" class="text-destructive" aria-hidden="true" />Not sent
        <button type="button" class="min-h-8 px-1 font-medium text-foreground disabled:opacity-50" :disabled="resending" data-testid="send-again" @click="sendAgain">Send again</button>
      </span>
    </div>
  </div>
  <div v-else-if="message.role === 'system'" :data-mid="message.id" class="flex flex-col items-center gap-1 py-2">
    <BlockView v-for="(b, i) in message.blocks" :key="i" :block="b" @show-earlier="$emit('show-earlier')" @library-undo="host.client.call('library.undo', { message_id: message.id }).catch(() => undefined)">
      <template #text="{ text }"><span class="max-w-full text-center text-[13px] text-muted-foreground [overflow-wrap:anywhere]">{{ text }}</span></template>
    </BlockView>
  </div>
  <div v-else :data-mid="message.id" data-role="bot" :data-status="message.status" class="flex gap-2.5 py-2.5">
    <BotFace :state="face" :color="bot?.colour" :size="28" :still="!streaming" class="mt-0.5 shrink-0" />
    <div class="flex min-w-0 flex-1 flex-col items-start gap-2">
      <div v-if="showName" class="text-[13px] leading-[18px] font-medium" :style="{ color: bot?.colour }">{{ bot?.name }}</div>
      <template v-for="{ block: b, index: i } in blocks" :key="i">
        <BlockView
          :block="b" :accent="bot?.colour" @answer="(card, answer) => answerCard(host, card, answer)" @open-url="openUrl" @open-worker="(w) => openWorker(w, 'terminal')"
          @review-worker="(w) => openWorker(w, 'diff')">
          <template #text="{ text }"><MarkdownText :text="text" :streaming="streaming" :dark="app.theme === 'dark'" class="w-full" /></template>
          <template #tools="{ steps, durationMs }"><ToolSteps :steps="steps" :duration-ms="durationMs" :live="streaming" /></template>
        </BlockView>
      </template>
    </div>
  </div>
</template>
