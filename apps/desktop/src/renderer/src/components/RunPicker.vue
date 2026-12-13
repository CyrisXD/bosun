<script setup lang="ts">
// What runs the bot, in one menu that opens upward: agent, then the accounts that agent can run
// on, then the models that account runs, then the thinking levels that model takes. Each column
// shows only what the one before it allows. Agent and account are tried out here; picking a model
// or a thinking level saves them all at once.
import type { Bot } from '@bosun/client'
import { Bot as BotIcon, Check, ChevronDown, Search } from 'lucide-vue-next'
import { PopoverContent, PopoverPortal, PopoverRoot, PopoverTrigger } from 'reka-ui'
import { computed, nextTick, ref, useId, watch } from 'vue'
import { byEffort, choicesOf, effortLabel, filterModels, servedNote } from '../lib/models'
import type { HostConn } from '../store'

const props = defineProps<{ host: HostConn; bot: Bot; disabled?: boolean }>()
const emit = defineEmits<{
  save: [patch: { harness: string; account: string; model: string; effort: string }]
  closed: [e: Event]
}>()

const open = ref(false)
const AGENT: Record<string, string> = { claude: 'Claude Code', codex: 'Codex', pi: 'Pi' }
const agentName = (h: string): string => AGENT[h] ?? h

// ---- what is saved ----
const savedAccount = computed(() =>
  props.host.accounts.find((a) => a.harness === props.bot.harness && (a.id === props.bot.account || a.name === props.bot.account)),
)

// ---- what is being tried in the menu ----
const agent = ref('')
const account = ref('')
const typed = ref('')
watch(open, (now) => {
  if (!now) return
  agent.value = props.bot.harness
  account.value = savedAccount.value?.id ?? ''
  typed.value = ''
  void nextTick(() => (at.value = Math.max(0, rows.value.findIndex((r) => r.id === modelNow.value))))
})
/** The model the menu shows as picked: the bot's own while agent and account are the saved ones. */
const sameRun = computed(() => agent.value === props.bot.harness && account.value === (savedAccount.value?.id ?? ''))
const modelNow = computed(() => (sameRun.value ? (props.bot.model ?? '') : ''))

const agents = computed(() => [...new Set([...props.host.harnesses, props.bot.harness])])
function pickAgent(h: string): void {
  if (h === agent.value) return
  agent.value = h
  account.value = h === props.bot.harness ? (savedAccount.value?.id ?? '') : ''
  typed.value = ''
}

type Acct = { id: string; label: string; note: string; provider: string }
const KIND_NOTE: Record<string, string> = { ollama: 'This Mac', splash: 'This Mac', lmstudio: 'This Mac', openrouter: 'OpenRouter', anthropic: 'Anthropic', openai: 'OpenAI', compatible: 'API' }
const accounts = computed<Acct[]>(() => [
  { id: '', label: 'Own sign-in', note: `${agentName(agent.value)}’s own`, provider: '' },
  ...props.host.accounts
    .filter((a) => a.harness === agent.value)
    .map((a) => ({ id: a.id, label: a.name, note: a.kind === 'api' ? (KIND_NOTE[a.provider] ?? a.provider) : 'Sign-in', provider: a.kind === 'api' ? a.provider : '' })),
])
function pickAccount(id: string): void {
  if (id === account.value) return
  account.value = id
  typed.value = ''
}

// ---- models of that account ----
const found = computed(() => choicesOf(props.host, agent.value, account.value))
const accountModel = computed(() => props.host.accounts.find((a) => a.id === account.value)?.model ?? '')
type Row = { id: string; label: string; note: string; efforts: string[] | null }
/** Every level any model here takes: what "Default" and a typed name are offered. */
const anyLevels = computed(() => [...new Set((found.value ?? []).flatMap((m) => m.efforts))].sort(byEffort))
const rows = computed<Row[]>(() => {
  const text = typed.value.trim()
  const list = (found.value ?? []).map((m) => ({ id: m.id, label: m.name && m.name !== m.id ? m.name : m.id, note: m.name && m.name !== m.id ? m.id : m.note || servedNote(m), efforts: m.efforts }))
  const own = list.find((m) => m.id === accountModel.value)
  return [
    ...(text ? [] : [{ id: '', label: 'Default', note: accountModel.value ? accountModel.value : `${agentName(agent.value)}’s own`, efforts: own?.efforts ?? null }]),
    ...filterModels(list, text, 200),
    ...(text && !list.some((m) => m.id === text) ? [{ id: text, label: text, note: 'Use this name', efforts: null }] : []),
  ]
})
const at = ref(0)
watch(typed, () => (at.value = 0))
const listId = useId()
const list = ref<HTMLElement | null>(null)
function reveal(): void {
  list.value?.querySelector('[data-at="1"]')?.scrollIntoView({ block: 'nearest' })
}

// ---- thinking ----
const chosen = ref<string | null>(null)
watch(open, () => (chosen.value = null))
/** The model the thinking column is for: one just picked in this menu, or the one picked before. */
const modelForEffort = computed(() => chosen.value ?? modelNow.value)
const efforts = computed<string[]>(() => {
  const row = rows.value.find((r) => r.id === modelForEffort.value) ?? (found.value ?? []).find((m) => m.id === modelForEffort.value)
  const levels = row && 'efforts' in row ? row.efforts : null
  return levels ?? anyLevels.value
})
const effortNow = computed(() => (efforts.value.includes(props.bot.settings.effort) ? props.bot.settings.effort : ''))

function save(model: string, effort: string): void {
  emit('save', { harness: agent.value, account: account.value, model, effort })
}
function pickModel(id: string): void {
  chosen.value = id
  const row = rows.value.find((r) => r.id === id)
  const levels = row?.efforts ?? anyLevels.value
  // A level this model does not take goes back to the model's own.
  save(id, levels.includes(props.bot.settings.effort) ? props.bot.settings.effort : '')
}
function pickEffort(e: string): void {
  save(modelForEffort.value, e)
  open.value = false
}
function onKey(e: KeyboardEvent): void {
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

// ---- the chip ----
const chipModel = computed(() => {
  const id = props.bot.model || savedAccount.value?.model || ''
  const m = (choicesOf(props.host, props.bot.harness, savedAccount.value?.id ?? '') ?? []).find((x) => x.id === id)
  return m?.name || id || 'Default'
})
const chipEffort = computed(() => (props.bot.settings.effort ? effortLabel(props.bot.settings.effort) : ''))

const CHIP =
  'flex h-7 min-w-0 cursor-default items-center gap-1.5 rounded-lg px-2 text-[13px] text-muted-foreground outline-none hover:bg-accent hover:text-foreground focus-visible:ring-1 focus-visible:ring-ring disabled:pointer-events-none disabled:opacity-50 data-[state=open]:bg-accent data-[state=open]:text-foreground'
const COL = 'flex min-h-0 min-w-0 flex-col border-border not-first:border-l'
const HEAD = 'px-2.5 pt-2 pb-1 text-xs text-faint-foreground'
const ROW = 'flex min-h-8 w-full cursor-default items-center gap-2 rounded-lg px-2.5 py-1 text-left outline-none hover:bg-accent focus-visible:bg-accent'
</script>

<template>
  <PopoverRoot v-model:open="open">
    <PopoverTrigger
      :class="CHIP" :disabled="disabled" :aria-label="`Runs on ${agentName(bot.harness)}, ${savedAccount?.name ?? 'own sign-in'}, ${chipModel}${chipEffort ? `, thinking ${chipEffort.toLowerCase()}` : ''}`"
      title="Agent, account, model and thinking" data-testid="quick-run" :data-agent="bot.harness" :data-model="bot.model ?? ''" :data-thinking="bot.settings.effort || 'default'">
      <BotIcon :size="14" :stroke-width="1.75" class="shrink-0" />
      <span class="shrink-0 @max-[380px]:hidden">{{ agentName(bot.harness) }}</span>
      <span class="shrink-0 text-faint-foreground @max-[380px]:hidden">·</span>
      <span class="max-w-52 min-w-0 truncate">{{ chipModel }}</span>
      <template v-if="chipEffort">
        <span class="shrink-0 text-faint-foreground">·</span>
        <span class="shrink-0">{{ chipEffort }}</span>
      </template>
      <ChevronDown :size="12" class="shrink-0 text-faint-foreground @max-[380px]:hidden" />
    </PopoverTrigger>
    <PopoverPortal>
      <PopoverContent
        side="top" align="start" :side-offset="6" :collision-padding="12"
        class="no-drag z-50 grid h-[min(360px,calc(100vh-120px))] w-[min(780px,calc(100vw-24px))] grid-cols-[112px_minmax(150px,200px)_minmax(0,1fr)_128px] overflow-hidden rounded-xl border border-border bg-popover text-[13px] outline-none"
        data-testid="quick-run-menu" data-quick-menu @close-auto-focus="(e: Event) => emit('closed', e)">
        <section :class="COL" data-col="agent" aria-label="Agent">
          <div :class="HEAD">Agent</div>
          <div class="scroll min-h-0 flex-1 overflow-y-auto p-1">
            <button v-for="h in agents" :key="h" type="button" :class="[ROW, h === agent && 'bg-accent text-foreground']" :data-agent="h" :aria-pressed="h === agent" @click="pickAgent(h)">
              <span class="min-w-0 flex-1 truncate">{{ agentName(h) }}</span>
              <Check v-if="h === bot.harness" :size="14" class="shrink-0 text-muted-foreground" />
            </button>
          </div>
        </section>
        <section :class="COL" data-col="account" aria-label="Account">
          <div :class="HEAD">Account</div>
          <div class="scroll min-h-0 flex-1 overflow-y-auto p-1">
            <button v-for="a in accounts" :key="a.id" type="button" :class="[ROW, a.id === account && 'bg-accent text-foreground']" :data-account="a.id" :aria-pressed="a.id === account" @click="pickAccount(a.id)">
              <span class="min-w-0 flex-1">
                <span class="block truncate leading-5">{{ a.label }}</span>
                <span class="block truncate text-xs leading-4 text-faint-foreground">{{ a.note }}</span>
              </span>
              <Check v-if="agent === bot.harness && a.id === (savedAccount?.id ?? '')" :size="14" class="shrink-0 text-muted-foreground" />
            </button>
          </div>
        </section>
        <section :class="COL" data-col="model" aria-label="Model">
          <label class="m-1 mb-0 flex h-8 shrink-0 items-center gap-2 rounded-lg bg-secondary px-2.5 text-muted-foreground focus-within:text-foreground">
            <Search :size="14" :stroke-width="1.75" class="shrink-0" />
            <input
              v-model="typed" placeholder="Find a model, or type a name" aria-label="Model" role="combobox" aria-expanded="true" aria-autocomplete="list" :aria-controls="listId"
              :aria-activedescendant="rows[at] ? `${listId}-${at}` : undefined" autocomplete="off" spellcheck="false"
              class="selectable min-w-0 flex-1 bg-transparent outline-none placeholder:text-faint-foreground" data-testid="quick-model-input" @keydown="onKey" />
          </label>
          <div :id="listId" ref="list" class="scroll min-h-0 flex-1 overflow-y-auto p-1" role="listbox" aria-label="Models">
            <p v-if="found === null" class="px-2.5 py-2 text-muted-foreground" data-testid="quick-run-missing">{{ agentName(agent) }} is not installed on this computer.</p>
            <p v-else-if="found === undefined" class="px-2.5 py-2 text-faint-foreground">Finding models…</p>
            <button
              v-for="(r, i) in rows" :id="`${listId}-${i}`" :key="r.id" type="button" role="option" tabindex="-1" :aria-selected="i === at" :aria-current="r.id === modelNow || undefined" :data-at="i === at ? 1 : undefined" :data-model="r.id"
              :class="[ROW, i === at && 'bg-accent']" @mousemove="at = i" @click="pickModel(r.id)">
              <span class="min-w-0 flex-1 truncate">{{ r.label }}</span>
              <span v-if="r.note" class="max-w-[45%] shrink truncate text-xs text-faint-foreground">{{ r.note }}</span>
              <Check v-if="r.id === modelNow && chosen === null || chosen === r.id" :size="14" class="shrink-0 text-muted-foreground" />
            </button>
            <p v-if="found && !found.length && !typed" class="px-2.5 py-2 text-xs text-faint-foreground">No list of models here. Type a name.</p>
          </div>
        </section>
        <section :class="COL" data-col="effort" aria-label="Thinking">
          <div :class="HEAD">Thinking</div>
          <div class="scroll min-h-0 flex-1 overflow-y-auto p-1">
            <template v-if="efforts.length">
              <button type="button" :class="ROW" data-effort="default" @click="pickEffort('')">
                <span class="min-w-0 flex-1 truncate">Default</span>
                <Check v-if="!effortNow" :size="14" class="shrink-0 text-muted-foreground" />
              </button>
              <button v-for="e in efforts" :key="e" type="button" :class="ROW" :data-effort="e" @click="pickEffort(e)">
                <span class="min-w-0 flex-1 truncate">{{ effortLabel(e) }}</span>
                <Check v-if="e === effortNow" :size="14" class="shrink-0 text-muted-foreground" />
              </button>
            </template>
            <p v-else class="px-2.5 py-2 text-xs text-muted-foreground" data-testid="quick-run-no-thinking">This model does not think.</p>
          </div>
        </section>
      </PopoverContent>
    </PopoverPortal>
  </PopoverRoot>
</template>
