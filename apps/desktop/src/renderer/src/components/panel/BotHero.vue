<script setup lang="ts">
// The top of a bot's Overview: who it is and how it is doing, always open. The live face with the
// name, its state as a dot and a line, and what runs it; under a hairline, the figures that say
// how its work goes: the last reply's speed (approximate), how full the model's context was (as
// the agent reported it), today's spend.
// The face is also the way to edit: on hover it shows a pencil, and a click turns the name into a
// field and the lines under it into the colour circles.
import type { Bot } from '@bosun/client'
import { BotFace, ColourSwatches, faceForStatus } from '@bosun/ui'
import { ImagePlus, Pencil, Trash2 } from 'lucide-vue-next'
import { computed, nextTick, ref, watch } from 'vue'
import { avatarOf } from '../../lib/avatars'
import { useColourDraft } from '../../lib/colourDraft'
import AvatarDialog from '../AvatarDialog.vue'
import { choicesOf, effortLabel, resolveRun, sourceName } from '../../lib/models'
import { speeds } from '../../lib/speed'
import { budgetBars, live, usd } from '../../lib/usage'
import { type HostConn, app, selectedChat } from '../../store'

const props = defineProps<{ bot: Bot; host: HostConn; line: string; needs: boolean }>()

const face = computed(() => (props.needs ? 'confused' : faceForStatus(props.bot.status)))
const dot = computed(() => {
  if (props.needs) return 'bg-warning'
  if (props.bot.limited) return 'bg-warning'
  switch (props.bot.status) {
    case 'working':
    case 'coding':
    case 'thinking':
      return 'bg-success'
    case 'error':
      return 'bg-destructive'
    default:
      return 'bg-faint-foreground'
  }
})

// ---- what runs it ----
const run = computed(() => resolveRun(choicesOf(props.host, props.bot.harness, props.bot.source ?? ''), props.bot.model ?? '', props.bot.settings.effort))
const runs = computed(() => {
  const agent = props.host.agents.find((a) => a.harness === props.bot.harness)?.name || props.bot.harness
  return [agent, run.value.known?.name || run.value.model || 'Default model', sourceName(props.host, props.bot.harness, props.bot.source), run.value.effort && effortLabel(run.value.effort)].filter(Boolean).join(' · ')
})

// ---- how its work goes ----
/** The bot's last finished reply in this chat. */
const lastReply = computed(() => {
  const list = selectedChat.value?.messages ?? []
  for (let i = list.length - 1; i >= 0; i--) {
    const m = list[i]!
    if (m.role === 'bot' && m.bot_id === props.bot.id && m.status === 'done') return m
  }
  return null
})
/** Output tokens a second, known only for replies this app watched stream. */
const speed = computed(() => (lastReply.value ? (speeds[lastReply.value.id] ?? null) : null))
/** How full the model's context was at the last reply's last model call: the figure the agent
 * reported, over the window the model says it has. Hidden when either is not known. */
const window_ = computed(() => run.value.known?.context ?? null)
const contextTokens = computed(() => (lastReply.value ? (live.messages[lastReply.value.id]?.context_tokens ?? null) : null))
const context = computed(() => {
  if (!window_.value || contextTokens.value === null) return null
  return Math.min(100, Math.round((contextTokens.value / window_.value) * 100))
})
const compact = (n: number): string => (n >= 1e6 ? `${+(n / 1e6).toFixed(1)}M` : `${Math.round(n / 1e3)}K`)
const today = computed(() => (live.bot ? budgetBars(live.bot.bot).find((b) => b.label === 'Today') : undefined))

// ---- editing the name and the colour in place ----
const editing = ref(false)
const name = ref('')
const nameEl = ref<HTMLInputElement>()
const editError = ref('')
watch(
  () => props.bot.id,
  () => {
    editing.value = false
    editError.value = ''
    name.value = props.bot.name
  },
  { immediate: true },
)
async function save(patch: { name?: string; colour?: string }): Promise<void> {
  const { bot, host } = props
  editError.value = ''
  try {
    const saved = await host.client.call('bot.update', { id: bot.id, ...patch })
    const i = host.bots.findIndex((x) => x.id === saved.id)
    if (i >= 0) host.bots[i] = saved
  } catch (e) {
    editError.value = (e as Error).message
  }
}
function startEdit(): void {
  name.value = props.bot.name
  editing.value = true
  void nextTick(() => nameEl.value?.select())
}
function saveName(): void {
  const next = name.value.trim()
  if (next && next !== props.bot.name) void save({ name: next })
  else name.value = props.bot.name
}
function done(): void {
  saveName()
  editing.value = false
}
function cancel(): void {
  name.value = props.bot.name
  editing.value = false
  editError.value = ''
}
// ---- its picture ----
const picked = ref<File | null>(null)
const fileEl = ref<HTMLInputElement | null>(null)
function pick(e: Event): void {
  const input = e.target as HTMLInputElement
  picked.value = input.files?.[0] ?? null
  input.value = ''
}
async function removePicture(): Promise<void> {
  try {
    await props.host.client.call('bot.set_avatar', { bot_id: props.bot.id, data_url: null })
  } catch (e) {
    editError.value = (e as Error).message
  }
}
const colour = useColourDraft(() => ({ id: props.bot.id, colour: props.bot.colour, save: (c: string) => void save({ colour: c }) }))
</script>

<template>
  <section class="group/hero px-1.5 pt-2" data-testid="panel-hero" :data-bot="bot.name" :data-editing="editing || undefined">
    <div class="flex items-center gap-4">
      <!-- The face: alive, and the way into editing. -->
      <button
        type="button" class="group/face relative shrink-0 rounded-[30%] outline-none focus-visible:ring-2 focus-visible:ring-ring disabled:cursor-default"
        :aria-label="editing ? undefined : `Edit ${bot.name}'s name, colour and picture`" :title="editing ? undefined : 'Edit name, colour and picture'" :disabled="editing"
        data-testid="hero-edit" @click="startEdit">
        <BotFace data-testid="profile-face" :state="face" :color="colour.draft.value || bot.colour" :image="avatarOf(bot)" :size="56" />
        <span
          v-if="!editing" aria-hidden="true"
          class="absolute inset-0 grid place-items-center rounded-[30%] bg-black/45 text-white opacity-0 transition-opacity duration-150 group-hover/face:opacity-100 group-focus-visible/face:opacity-100">
          <Pencil :size="15" :stroke-width="2" />
        </span>
      </button>

      <div class="min-w-0 flex-1">
        <input
          v-if="editing" ref="nameEl" v-model="name" aria-label="Agent name" data-testid="bot-settings-name" maxlength="60"
          class="selectable -ml-2 h-8 w-[calc(100%+8px)] rounded-lg border border-input bg-background px-2 text-[17px] leading-6 font-semibold outline-none focus:border-ring"
          @change="saveName" @keydown.enter.prevent="done" @keydown.esc.prevent="cancel" />
        <div v-else class="flex min-w-0 items-baseline gap-2">
          <h2 class="truncate text-[17px] leading-6 font-semibold tracking-[-0.01em]" data-testid="hero-name" @dblclick="startEdit">{{ bot.name }}</h2>
          <span v-if="app.hosts.length > 1" class="shrink-0 text-xs text-faint-foreground">{{ host.info?.tag || host.info?.name || host.key }}</span>
        </div>
        <template v-if="!editing">
          <div class="mt-1 flex min-w-0 items-center gap-2 text-[13px] leading-[18px]" :class="needs || bot.limited ? 'text-warning' : 'text-foreground'" data-testid="panel-status">
            <span class="size-1.5 shrink-0 rounded-full" :class="dot" aria-hidden="true" />
            <span class="min-w-0 truncate" :title="line">{{ line }}</span>
          </div>
          <div class="mt-1 truncate text-xs leading-4 text-muted-foreground" :title="runs" data-testid="hero-model">{{ runs }}</div>
        </template>
        <p v-else class="mt-1.5 text-xs leading-4 text-muted-foreground">Enter saves, Esc puts it back.</p>
      </div>
    </div>

    <!-- Editing: the colour, then Done. A manager wears its project's colour. -->
    <div v-if="editing" class="mt-4 border-t border-border pt-3.5" data-testid="hero-edit-panel">
      <div class="flex flex-wrap items-center justify-between gap-x-3 gap-y-2.5">
        <ColourSwatches v-if="!bot.project_id" :model-value="colour.draft.value || bot.colour" @update:model-value="colour.set" />
        <p v-else class="min-w-0 flex-1 text-xs leading-4 text-muted-foreground">A manager wears its project's colour. Change it under Project.</p>
        <button type="button" data-testid="hero-edit-done" class="ml-auto h-7 shrink-0 rounded-lg bg-foreground px-3 text-xs font-medium text-background hover:opacity-90" @click="done">Done</button>
      </div>
      <div class="mt-3 flex items-center gap-2 text-xs">
        <input ref="fileEl" type="file" accept="image/png,image/jpeg,image/webp,image/gif,image/avif,image/heic" class="hidden" data-testid="avatar-file" @change="pick" />
        <button type="button" data-testid="avatar-upload" class="inline-flex h-7 items-center gap-1.5 rounded-lg bg-secondary px-2.5 hover:bg-accent" @click="fileEl?.click()">
          <ImagePlus :size="14" />{{ bot.avatar ? 'Change picture' : 'Upload a picture' }}
        </button>
        <button v-if="bot.avatar" type="button" data-testid="avatar-remove" class="inline-flex h-7 items-center gap-1.5 rounded-lg px-2.5 text-muted-foreground hover:bg-accent hover:text-foreground" @click="removePicture">
          <Trash2 :size="14" />Use the face
        </button>
      </div>
      <p v-if="editError" class="mt-2 text-xs text-destructive" data-testid="hero-edit-error">{{ editError }}</p>
    </div>

    <!-- How its work goes. A figure with nothing behind it yet is a quiet dash. -->
    <dl v-else class="mt-4 grid auto-cols-fr grid-flow-col border-t border-border pt-3" data-testid="hero-stats">
      <div
        class="min-w-0 pr-3"
        :title="speed ? `About ${speed.rate} tokens a second: ${speed.tokens.toLocaleString()} output tokens over the time from the first words to the end, tool calls included` : 'Shown after a reply this app watched'">
        <dd class="truncate text-[15px] leading-5 font-medium tabular-nums" data-testid="hero-speed">
          <template v-if="speed"><span class="mr-px text-muted-foreground" aria-label="about">≈</span>{{ speed.rate }}<span class="ml-0.5 text-xs font-normal text-muted-foreground">tok/s</span></template>
          <span v-else class="text-faint-foreground">—</span>
        </dd>
        <dt class="mt-0.5 truncate text-xs leading-4 text-muted-foreground">Speed</dt>
      </div>
      <div v-if="window_ && context !== null" class="min-w-0 border-l border-border px-3" :title="`${contextTokens!.toLocaleString()} tokens of a ${compact(window_)} context window at the last reply's last model call`">
        <dd class="truncate text-[15px] leading-5 font-medium tabular-nums" :class="context >= 80 && 'text-warning'" data-testid="hero-context">
          {{ context }}<span class="text-xs font-normal text-muted-foreground">%</span>
        </dd>
        <dt class="mt-0.5 truncate text-xs leading-4 text-muted-foreground">Context of {{ compact(window_) }}</dt>
      </div>
      <div class="min-w-0 border-l border-border pl-3" :title="today?.limit ? `${usd(today.spent)} of a ${usd(today.limit)} daily budget` : 'Spent today'">
        <dd class="truncate text-[15px] leading-5 font-medium tabular-nums" :class="today && today.state !== 'ok' && 'text-warning'" data-testid="hero-today">
          <template v-if="today">{{ usd(today.spent) }}<span v-if="today.limit" class="ml-1 text-xs font-normal text-muted-foreground">of {{ usd(today.limit) }}</span></template>
          <span v-else class="text-faint-foreground">—</span>
        </dd>
        <dt class="mt-0.5 truncate text-xs leading-4 text-muted-foreground">Today</dt>
      </div>
    </dl>
    <AvatarDialog :bot="picked ? bot : null" :host="host" :file="picked" @close="picked = null" />
  </section>
</template>
