<script setup lang="ts">
// Renders one typed block of a chat message. Text blocks are left to the app (markdown) via the
// `text` slot; tool steps via the `tools` slot so the app can hide them.
import type { Block } from '@bosun/client'
import { ArrowLeftRight, CircleAlert, Clock, Library, Paperclip } from 'lucide-vue-next'
import { ref } from 'vue'
import ApprovalCard from './ApprovalCard.vue'
import BudgetCard from './BudgetCard.vue'
import ChartBlock from './ChartBlock.vue'
import ClearedDivider from './ClearedDivider.vue'
import CodeCard from './CodeCard.vue'
import DecisionCard from './DecisionCard.vue'
import DiffSummary from './DiffSummary.vue'
import ImageBlock from './ImageBlock.vue'
import LimitCard from './LimitCard.vue'
import PrCard from './PrCard.vue'
import SignInCard from './SignInCard.vue'
import TableBlock from './TableBlock.vue'
import WorkerCard from './WorkerCard.vue'

defineProps<{ block: Block; accent?: string }>()
defineEmits<{ 'show-earlier': []; 'library-undo': []; answer: [cardId: string, answer: string]; 'open-url': [url: string]; 'open-worker': [workerId: string]; 'review-worker': [workerId: string] }>()
const open = ref(false)
const STATUS: Record<string, string> = { needs_you: 'Needs you', in_progress: 'In progress', waiting: 'Waiting', done: 'Done' }
const AGENTS: Record<string, string> = { claude: 'Claude Code', codex: 'Codex', pi: 'Pi', antigravity: 'Antigravity', fake: 'Claude Code' }
</script>

<template>
  <slot v-if="block.type === 'text'" name="text" :text="block.text" />
  <slot v-else-if="block.type === 'tools'" name="tools" :steps="block.steps" :duration-ms="block.duration_ms" />
  <PrCard v-else-if="block.type === 'pr'" v-bind="block" @open="(u) => $emit('open-url', u)" />
  <WorkerCard
    v-else-if="block.type === 'worker'" :worker-id="block.worker_id" :name="block.name" :harness="block.harness" :branch="block.branch"
    :status="block.status" :status-line="block.status_line" @open="(w) => $emit('open-worker', w)" @review="(w) => $emit('review-worker', w)" />
  <DiffSummary v-else-if="block.type === 'diff'" :files="block.files" />
  <TableBlock v-else-if="block.type === 'table'" :title="block.title" :columns="block.columns" :rows="block.rows" />
  <ChartBlock v-else-if="block.type === 'chart'" :title="block.title" :kind="block.kind" :labels="block.labels" :series="block.series" :accent="accent" />
  <ImageBlock v-else-if="block.type === 'image'" :url="block.url" :alt="block.alt" />
  <DecisionCard
    v-else-if="block.type === 'decision'" :card-id="block.card_id" :question="block.question" :options="block.options" :answer="block.answer"
    @answer="(c, a) => $emit('answer', c, a)" />
  <ApprovalCard
    v-else-if="block.type === 'approval'" :card-id="block.card_id" :intent="block.intent" :preview="block.preview" :decision="block.decision"
    :always="block.tool !== ''" @answer="(c, a) => $emit('answer', c, a)" />
  <ApprovalCard
    v-else-if="block.type === 'vault'" :card-id="block.card_id" :intent="`Use ${block.entry} on ${block.origin}`" preview="" :decision="block.decision" always
    @answer="(c, a) => $emit('answer', c, a)" />
  <CodeCard
    v-else-if="block.type === 'code'" :card-id="block.card_id" :entry="block.entry" :origin="block.origin" :page="block.page" :answer="block.answer"
    @answer="(c, a) => $emit('answer', c, a)" />
  <BudgetCard
    v-else-if="block.type === 'budget'" :card-id="block.card_id" :scope="block.scope" :name="block.name" :period="block.period" :spent-usd="block.spent_usd"
    :limit-usd="block.limit_usd" :raise-to-usd="block.raise_to_usd" :decision="block.decision" @answer="(c, a) => $emit('answer', c, a)" />
  <LimitCard
    v-else-if="block.type === 'limit'" :card-id="block.card_id" :agent="AGENTS[block.harness] ?? block.harness" :signin="block.signin" :resets-at="block.resets_at"
    :answer="block.answer" @answer="(c, a) => $emit('answer', c, a)" />
  <SignInCard
    v-else-if="block.type === 'sign_in'" :card-id="block.card_id" :agent="AGENTS[block.harness] ?? block.harness" :name="block.name" :answer="block.answer"
    :url="block.url" :user-code="block.user_code" :paste="block.paste" :days-left="block.days_left"
    @answer="(c, a) => $emit('answer', c, a)" />
  <span v-else-if="block.type === 'item'" data-block="item" class="inline-flex h-7 max-w-full items-center gap-2 rounded-full border border-border px-3 text-[13px]">
    <i class="size-1.5 rounded-full" :class="block.status === 'needs_you' ? 'bg-warning' : block.status === 'done' ? 'bg-success' : 'bg-faint-foreground'" />
    <span class="truncate">{{ block.title }}</span><span class="shrink-0 text-muted-foreground">{{ STATUS[block.status] }}</span>
  </span>
  <!-- A note between bots. The summary can be a paragraph: it wraps inside the column, two lines until clicked. -->
  <div v-else-if="block.type === 'bot_message'" data-block="bot_message" class="flex max-w-full min-w-0 items-start gap-1.5 text-[13px] leading-[18px] text-muted-foreground">
    <ArrowLeftRight :size="13" :stroke-width="1.75" class="mt-[2.5px] shrink-0" />
    <button
      type="button" class="min-w-0 text-left [overflow-wrap:anywhere]" :class="!open && 'line-clamp-2'" :aria-expanded="open" :disabled="!block.text"
      data-testid="bot-message-text" @click="open = !open">
      {{ block.direction === 'sent' ? 'Messaged' : block.direction === 'handoff' ? 'Handed to' : 'Message from' }} {{ block.peer_name
      }}<span v-if="block.text" class="ml-1.5 text-faint-foreground">{{ block.text }}</span>
    </button>
  </div>
  <div v-else-if="block.type === 'routine_event'" data-block="routine_event" class="flex max-w-full min-w-0 items-start gap-1.5 text-[13px] leading-[18px] text-muted-foreground">
    <Clock :size="13" :stroke-width="1.75" class="mt-[2.5px] shrink-0" /><span class="min-w-0 [overflow-wrap:anywhere]">{{ block.name }} <span class="text-faint-foreground">{{ block.trigger }}</span></span>
  </div>
  <span v-else-if="block.type === 'attachment'" data-block="attachment" class="inline-flex h-7 max-w-full items-center gap-1.5 rounded-lg border border-border px-2.5 text-[13px]" :title="block.path">
    <Paperclip :size="13" :stroke-width="1.75" class="shrink-0" /><span class="truncate">{{ block.name }}</span>
  </span>
  <ClearedDivider
    v-else-if="block.type === 'cleared'" :title="block.title" :summary="block.summary" :count="block.count" :path="block.path"
    @show-earlier="$emit('show-earlier')" />
  <!-- Bosun gave a bot something from the library: one quiet line with Undo. -->
  <div v-else-if="block.type === 'library_added'" data-block="library_added" class="flex max-w-full min-w-0 items-center gap-1.5 text-[13px] leading-[18px] text-muted-foreground">
    <Library :size="13" :stroke-width="1.75" class="shrink-0" />
    <span class="min-w-0 truncate" :class="block.undone && 'line-through'">Added {{ block.name }}{{ block.kind === 'mcp' ? ' MCP' : '' }} to {{ block.bot_name }}</span>
    <template v-if="!block.undone">
      <span class="text-faint-foreground" aria-hidden="true">·</span>
      <button type="button" class="shrink-0 rounded-md hover:text-foreground hover:underline" data-testid="library-undo" @click="$emit('library-undo')">Undo</button>
    </template>
    <span v-else class="shrink-0 text-faint-foreground">Undone</span>
  </div>
  <div v-else-if="block.type === 'error'" data-block="error" class="flex max-w-full min-w-0 items-start gap-2 text-[13px] leading-[18px] text-destructive">
    <CircleAlert :size="14" :stroke-width="1.75" class="mt-0.5 shrink-0" /><span class="min-w-0 [overflow-wrap:anywhere]">{{ block.message }}</span>
  </div>
</template>
