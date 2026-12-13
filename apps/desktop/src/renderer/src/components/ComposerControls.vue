<script setup lang="ts">
// The quick controls under the message field: how the bot asks, which agent and model run it, and
// how hard it thinks. Each is the same value its settings page holds. Approvals count from the
// bot's next action, even in a turn that is running; agent, model and thinking from its next turn.
import type { ApprovalMode, Bot } from '@bosun/client'
import { Bot as BotIcon, Box, Brain, Check, ChevronDown, Search, ShieldAlert, ShieldCheck } from 'lucide-vue-next'
import {
  DropdownMenuContent, DropdownMenuItem, DropdownMenuPortal, DropdownMenuRoot, DropdownMenuTrigger, PopoverContent, PopoverPortal, PopoverRoot, PopoverTrigger,
} from 'reka-ui'
import { computed, nextTick, ref, useId, watch } from 'vue'
import { useBotEdit } from '../lib/botEdit'
import { filterModels, loadAgentModels, loadModels, modelsOf } from '../lib/models'
import type { HostConn } from '../store'

const props = defineProps<{ host: HostConn; bot: Bot }>()
/** A menu closed: the message field takes the keyboard back. */
const emit = defineEmits<{ done: [] }>()
const { error, update, set } = useBotEdit(props)
// An error belongs to the bot it was about.
watch(() => props.bot.id, () => (error.value = ''))

const MODES: { value: ApprovalMode; label: string; hint: string }[] = [
  { value: 'ask', label: 'Ask', hint: 'A card for every action that changes something.' },
  { value: 'auto', label: 'Auto', hint: 'The agent’s own auto mode decides. What it still asks about comes to you.' },
  { value: 'never', label: 'Never ask', hint: 'Everything runs, except tools on the block list.' },
]
const EFFORTS = [
  { value: '', label: 'Default', hint: 'The agent’s own' },
  { value: 'low', label: 'Low', hint: '' },
  { value: 'medium', label: 'Medium', hint: '' },
  { value: 'high', label: 'High', hint: '' },
]
const mode = computed(() => MODES.find((m) => m.value === props.bot.approval_mode) ?? MODES[0]!)
const effort = computed(() => EFFORTS.find((e) => e.value === props.bot.settings.effort) ?? EFFORTS[0]!)
const offline = computed(() => props.host.state !== 'open')
/** The agents this computer has. The bot's own stays in the list even if the computer lost it. */
const agents = computed(() => [...new Set([...props.host.harnesses, props.bot.harness])])

function setAgent(harness: string): void {
  // A model name belongs to its agent, so a new agent starts on its own default.
  if (harness !== props.bot.harness) void update({ harness, model: '' })
}

// ---- model: a searchable list, and any typed name still works ----
const modelOpen = ref(false)
const typed = ref('')
const at = ref(0)
const list = ref<HTMLElement | null>(null)
const listId = useId()
const rowId = (i: number): string => `${listId}-${i}`
watch(() => props.host.key, () => loadModels(props.host), { immediate: true })
const account = computed(() => props.host.accounts.find((a) => a.harness === props.bot.harness && (a.id === props.bot.account || a.name === props.bot.account)))
const known = computed(() => modelsOf(props.host, props.bot.harness, account.value?.provider ?? ''))
watch(() => [props.host.key, props.bot.harness], () => loadAgentModels(props.host, props.bot.harness), { immediate: true })
// The accounts this agent can run on (an API key, a model on this Mac, a sign-in): picking one
// sets the bot's account and its model goes back to the account's own.
type Row = { id: string; label: string; note: string; account?: string; model?: string }
const accountRows = computed<Row[]>(() => {
  const mine = props.host.accounts.filter((a) => a.harness === props.bot.harness)
  if (!mine.length) return []
  return [
    ...mine.map((a) => ({ id: `account:${a.id}`, label: a.name, note: 'Account', account: a.id })),
    ...(account.value ? [{ id: 'account:', label: 'Own sign-in', note: `${props.bot.harness}’s own`, account: '' }] : []),
  ]
})
// What is typed is also looked for on the agent's other accounts (and its own sign-in):
// picking one of those moves the bot to that account with that model.
const elsewhere = (text: string): Row[] => {
  if (!text) return []
  const others = [
    ...props.host.accounts.filter((a) => a.harness === props.bot.harness && a.id !== account.value?.id).map((a) => ({ id: a.id, name: a.name, provider: a.provider })),
    ...(account.value ? [{ id: '', name: `${props.bot.harness}’s own sign-in`, provider: '' }] : []),
  ]
  return others.flatMap((a) =>
    filterModels(modelsOf(props.host, props.bot.harness, a.provider), text, 20).map((m) => ({ id: `account:${a.id}:${m.id}`, label: m.id, note: `On ${a.name}`, account: a.id, model: m.id })),
  )
}
const rows = computed<Row[]>(() => {
  const text = typed.value.trim()
  const words = text.toLowerCase().split(/\s+/).filter(Boolean)
  const here = filterModels(known.value, text)
  const there = elsewhere(text).filter((r) => !here.some((m) => m.id === r.model))
  return [
    ...accountRows.value.filter((r) => words.every((w) => r.label.toLowerCase().includes(w))),
    ...(text ? [] : [{ id: '', label: 'Default', note: account.value?.model ? `${account.value.name}’s model` : 'The agent’s own' }]),
    ...here.map((m) => ({ ...m, label: m.id })),
    ...there,
    ...(text && !known.value.some((m) => m.id === text) && !there.some((r) => r.model === text) ? [{ id: text, label: text, note: 'Use this name' }] : []),
  ]
})
function isCurrent(r: Row): boolean {
  if (r.model !== undefined) return false
  if (r.account !== undefined) return r.account === (account.value?.id ?? '') && r.account !== ''
  return r.id === (props.bot.model ?? '')
}
watch(modelOpen, (open) => {
  if (!open) return
  typed.value = ''
  at.value = Math.max(0, rows.value.findIndex((r) => r.account === undefined && r.id === (props.bot.model ?? '')))
  void nextTick(reveal)
})
watch(typed, () => (at.value = 0))
function reveal(): void {
  list.value?.querySelector('[data-at="1"]')?.scrollIntoView({ block: 'nearest' })
}
function pickModel(id: string): void {
  modelOpen.value = false
  const row = rows.value.find((r) => r.id === id)
  if (row?.model !== undefined) {
    void update({ account: row.account, model: row.model })
    return
  }
  if (row?.account !== undefined) {
    if (row.account !== (account.value?.id ?? '')) void update({ account: row.account, model: '' })
    return
  }
  if (id !== (props.bot.model ?? '')) void update({ model: id })
}
function onModelKey(e: KeyboardEvent): void {
  if (e.isComposing) return
  const n = rows.value.length
  if ((e.key === 'ArrowDown' || e.key === 'ArrowUp') && n) {
    e.preventDefault()
    at.value = (at.value + (e.key === 'ArrowDown' ? 1 : n - 1)) % n
    void nextTick(reveal)
  } else if (e.key === 'Enter') {
    e.preventDefault()
    const r = rows.value[at.value]
    if (r) pickModel(r.id)
  }
}

const CHIP =
  'flex h-7 min-w-0 cursor-default items-center gap-1.5 rounded-lg px-2 text-[13px] text-muted-foreground outline-none hover:bg-accent hover:text-foreground focus-visible:ring-1 focus-visible:ring-ring disabled:pointer-events-none disabled:opacity-50 data-[state=open]:bg-accent data-[state=open]:text-foreground'
// In a narrow message box (under 380px for the controls) the agent and thinking chips keep only their icons.
const LABEL = 'truncate @max-[380px]:hidden'
const CARET = 'shrink-0 text-faint-foreground @max-[380px]:hidden'
const BOX = 'no-drag z-50 rounded-xl border border-border bg-popover p-1 text-[13px] outline-none'
const HEAD = 'px-2.5 pt-1.5 pb-1 text-xs text-faint-foreground'
const ITEM = 'flex min-h-8 cursor-default items-center gap-2 rounded-lg px-2.5 py-1 outline-none data-[highlighted]:bg-accent'
const root = ref<HTMLElement | null>(null)
function closed(e: Event): void {
  e.preventDefault()
  // A click on another field closed the list: that field keeps the keyboard.
  const now = document.activeElement
  if (now && now !== document.body && !root.value?.contains(now) && !now.closest('[data-quick-menu]')) return
  emit('done')
}
</script>

<template>
  <div ref="root" class="@container min-w-0 flex-1" data-testid="composer-controls">
    <div class="flex h-8 min-w-0 items-center gap-0.5">
      <DropdownMenuRoot>
        <DropdownMenuTrigger
          :class="[CHIP, 'shrink-0', mode.value === 'never' && 'text-warning hover:text-warning data-[state=open]:text-warning']" :disabled="offline" :aria-label="`Approvals: ${mode.label}`" title="Approvals"
          data-testid="quick-approval" :data-value="mode.value">
          <component :is="mode.value === 'never' ? ShieldAlert : ShieldCheck" :size="14" :stroke-width="1.75" class="shrink-0" />
          <span class="truncate">{{ mode.label }}</span>
          <ChevronDown :size="12" :class="CARET" />
        </DropdownMenuTrigger>
        <DropdownMenuPortal>
          <DropdownMenuContent side="top" align="start" :side-offset="6" :class="[BOX, 'w-72']" data-testid="quick-approval-menu" data-quick-menu @close-auto-focus="closed">
            <div :class="HEAD">Approvals</div>
            <DropdownMenuItem v-for="m in MODES" :key="m.value" :class="[ITEM, 'items-start']" :data-mode="m.value" @select="m.value !== bot.approval_mode && update({ approval_mode: m.value })">
              <span class="min-w-0 flex-1">
                <span class="block leading-5">{{ m.label }}</span>
                <span class="block text-xs leading-4 text-muted-foreground">{{ m.hint }}</span>
              </span>
              <Check v-if="m.value === bot.approval_mode" :size="14" class="mt-[3px] shrink-0 text-muted-foreground" />
            </DropdownMenuItem>
          </DropdownMenuContent>
        </DropdownMenuPortal>
      </DropdownMenuRoot>

      <DropdownMenuRoot>
        <DropdownMenuTrigger :class="[CHIP, 'shrink-0']" :disabled="offline" :aria-label="`Agent: ${bot.harness}`" title="Agent" data-testid="quick-agent" :data-value="bot.harness">
          <BotIcon :size="14" :stroke-width="1.75" class="shrink-0" />
          <span :class="LABEL">{{ bot.harness }}</span>
          <ChevronDown :size="12" :class="CARET" />
        </DropdownMenuTrigger>
        <DropdownMenuPortal>
          <DropdownMenuContent side="top" align="start" :side-offset="6" :class="[BOX, 'min-w-44']" data-testid="quick-agent-menu" data-quick-menu @close-auto-focus="closed">
            <div :class="HEAD">Agent</div>
            <DropdownMenuItem v-for="h in agents" :key="h" :class="ITEM" :data-agent="h" @select="setAgent(h)">
              <span class="min-w-0 flex-1 truncate">{{ h }}</span>
              <Check v-if="h === bot.harness" :size="14" class="shrink-0 text-muted-foreground" />
            </DropdownMenuItem>
          </DropdownMenuContent>
        </DropdownMenuPortal>
      </DropdownMenuRoot>

      <PopoverRoot v-model:open="modelOpen">
        <PopoverTrigger :class="CHIP" :disabled="offline" :aria-label="`Model: ${bot.model || 'default'}`" title="Model" data-testid="quick-model" :data-value="bot.model ?? ''">
          <Box :size="14" :stroke-width="1.75" class="shrink-0" />
          <span class="max-w-44 min-w-0 truncate">{{ bot.model || account?.model || 'Model' }}</span>
          <ChevronDown :size="12" :class="CARET" />
        </PopoverTrigger>
        <PopoverPortal>
          <PopoverContent side="top" align="start" :side-offset="6" :class="[BOX, 'w-72']" data-testid="quick-model-menu" data-quick-menu @close-auto-focus="closed">
            <label class="mb-1 flex h-8 items-center gap-2 rounded-lg bg-secondary px-2.5 text-muted-foreground focus-within:text-foreground">
              <Search :size="14" :stroke-width="1.75" class="shrink-0" />
              <input
                v-model="typed" placeholder="Find a model, or type a name" aria-label="Model" role="combobox" aria-expanded="true" aria-autocomplete="list" :aria-controls="listId" :aria-activedescendant="rows[at] ? rowId(at) : undefined" autocomplete="off" spellcheck="false"
                class="selectable min-w-0 flex-1 bg-transparent outline-none placeholder:text-faint-foreground" data-testid="quick-model-input" @keydown="onModelKey" />
            </label>
            <div :id="listId" ref="list" class="scroll max-h-64 overflow-y-auto" role="listbox" aria-label="Models">
              <button
                v-for="(r, i) in rows" :key="`${r.id}:${r.note}`" :id="rowId(i)" type="button" role="option" tabindex="-1" :aria-selected="i === at" :aria-current="isCurrent(r) || undefined" :data-at="i === at ? 1 : undefined" :data-model="r.id"
                class="flex min-h-8 w-full cursor-default items-center gap-2 rounded-lg px-2.5 py-1 text-left" :class="i === at && 'bg-accent'" @mousemove="at = i" @click="pickModel(r.id)">
                <span class="min-w-0 flex-1 truncate">{{ r.label }}</span>
                <span v-if="r.note" class="shrink-0 text-xs text-faint-foreground">{{ r.note }}</span>
                <Check v-if="isCurrent(r)" :size="14" class="shrink-0 text-muted-foreground" />
              </button>
            </div>
          </PopoverContent>
        </PopoverPortal>
      </PopoverRoot>

      <DropdownMenuRoot>
        <DropdownMenuTrigger :class="[CHIP, 'shrink-0']" :disabled="offline" :aria-label="`Thinking: ${effort.label.toLowerCase()}`" title="Thinking" data-testid="quick-effort" :data-value="effort.value || 'default'">
          <Brain :size="14" :stroke-width="1.75" class="shrink-0" />
          <span :class="LABEL">{{ effort.value ? effort.label : 'Thinking' }}</span>
          <ChevronDown :size="12" :class="CARET" />
        </DropdownMenuTrigger>
        <DropdownMenuPortal>
          <DropdownMenuContent side="top" align="start" :side-offset="6" :class="[BOX, 'min-w-44']" data-testid="quick-effort-menu" data-quick-menu @close-auto-focus="closed">
            <div :class="HEAD">Thinking</div>
            <DropdownMenuItem v-for="e in EFFORTS" :key="e.value" :class="ITEM" :data-effort="e.value || 'default'" @select="e.value !== bot.settings.effort && set({ effort: e.value })">
              <span class="min-w-0 flex-1 truncate">{{ e.label }}</span>
              <span v-if="e.hint" class="shrink-0 text-xs text-faint-foreground">{{ e.hint }}</span>
              <Check v-if="e.value === bot.settings.effort" :size="14" class="shrink-0 text-muted-foreground" />
            </DropdownMenuItem>
          </DropdownMenuContent>
        </DropdownMenuPortal>
      </DropdownMenuRoot>
    </div>
    <p v-if="error" class="truncate px-2 pb-0.5 text-xs text-destructive" role="alert" :title="error" data-testid="quick-error">{{ error }}</p>
  </div>
</template>
