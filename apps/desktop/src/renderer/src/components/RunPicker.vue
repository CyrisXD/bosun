<script setup lang="ts">
// What runs the bot, in one menu that opens upward: agent, then the models that agent can run
// grouped by where they run (its sign-in, a server on this computer, OpenRouter, an API key), then the
// thinking levels that model takes. Tabs over the models narrow them to one kind of place before
// searching. Picking a model picks where it runs too, and the chip always says where. The agent is tried
// out here; picking a model or a thinking level saves them all at once.
import type { Bot, ServedModel } from '@bosun/client'
import { Bot as BotIcon, Check, ChevronDown, Search } from 'lucide-vue-next'
import { PopoverContent, PopoverPortal, PopoverRoot, PopoverTrigger } from 'reka-ui'
import { computed, nextTick, ref, useId, watch } from 'vue'
import { byEffort, choicesOf, effortLabel, filterModels, groupsOf, resolveRun, servedNote, sourceName } from '../lib/models'
import type { HostConn } from '../store'

const props = withDefaults(defineProps<{ host: HostConn; bot: Bot; disabled?: boolean; side?: 'top' | 'bottom'; testid?: string }>(), { side: 'top', testid: 'quick-run' })
const emit = defineEmits<{
  save: [patch: { harness: string; source: string; model: string; effort: string }]
  closed: [e: Event]
}>()

const open = ref(false)
defineExpose({ show: () => (open.value = true) })
const AGENT: Record<string, string> = { claude: 'Claude Code', codex: 'Codex', pi: 'Pi', antigravity: 'Antigravity', fake: 'Fake harness' }
const agentName = (h: string): string => AGENT[h] ?? h

// ---- what is saved ----
const savedSource = computed(() => props.bot.source ?? '')
/** The exact model and level the bot runs, never "the default". */
const savedList = computed(() => choicesOf(props.host, props.bot.harness, savedSource.value))
const savedRun = computed(() => resolveRun(savedList.value, props.bot.model ?? '', props.bot.settings.effort))
const savedGroup = computed(() => (groupsOf(props.host, props.bot.harness) ?? []).find((g) => g.source === savedSource.value))

// ---- what is being tried in the menu ----
const agent = ref('')
const typed = ref('')
const keyOf = (source: string, id: string): string => `${source}\u0000${id}`
watch(open, (now) => {
  if (!now) return
  agent.value = props.bot.harness
  typed.value = ''
  tab.value = 'all'
  void nextTick(() => (at.value = Math.max(0, models.value.findIndex((r) => r.key === modelNow.value))))
})
const agents = computed(() => [...new Set([...props.host.harnesses, props.bot.harness])])
function pickAgent(h: string): void {
  if (h === agent.value) return
  agent.value = h
  typed.value = ''
  tab.value = 'all'
  chosen.value = null
}

// ---- models of that agent, by where they run ----
const groups = computed(() => groupsOf(props.host, agent.value))
type Row = { key: string; source: string; id: string; label: string; note: string; efforts: string[] | null }
type Item = { head: string; source: string } | Row
const listOf = (source: string): ServedModel[] => groups.value?.find((g) => g.source === source)?.models ?? []
/** The model the menu shows as picked: the bot's own on its own agent, else what the agent's
 * sign-in runs. */
const modelNow = computed(() =>
  agent.value === props.bot.harness ? keyOf(savedSource.value, savedRun.value.model) : keyOf('', resolveRun(listOf(''), '', '').model),
)
// ---- tabs: one a kind of place that has models for this agent ----
const TABS: { kind: string; label: string }[] = [
  { kind: 'signin', label: 'Sign-in' },
  { kind: 'openrouter', label: 'OpenRouter' },
  { kind: 'local', label: 'This computer' },
  { kind: 'key', label: 'API keys' },
]
const tab = ref('all')
/** Only kinds with models, and only when there is more than one to tell apart. */
const tabs = computed(() => {
  const have = TABS.filter((t) => (groups.value ?? []).some((g) => g.kind === t.kind && g.models.length))
  return have.length > 1 ? [{ kind: 'all', label: 'All' }, ...have] : []
})
watch(tabs, (now) => {
  if (!now.some((t) => t.kind === tab.value)) tab.value = 'all'
})
function pickTab(kind: string): void {
  tab.value = kind
  at.value = 0
}
function onTabKey(e: KeyboardEvent, i: number): void {
  if (e.key !== 'ArrowRight' && e.key !== 'ArrowLeft') return
  e.preventDefault()
  const bar = (e.currentTarget as HTMLElement).parentElement
  const n = tabs.value.length
  const next = tabs.value[(i + (e.key === 'ArrowRight' ? 1 : n - 1)) % n]!
  pickTab(next.kind)
  bar?.querySelector<HTMLElement>(`[data-tab="${next.kind}"]`)?.focus()
}

const items = computed<Item[]>(() => {
  const text = typed.value.trim()
  const out: Item[] = []
  for (const g of groups.value ?? []) {
    if (tab.value !== 'all' && g.kind !== tab.value) continue
    const list = g.models.map((m) => ({
      key: keyOf(g.source, m.id),
      source: g.source,
      id: m.id,
      label: m.name && m.name !== m.id ? m.name : m.id,
      note: m.name && m.name !== m.id ? m.id : m.note || servedNote(m),
      efforts: m.efforts,
    }))
    const shown = filterModels(list, text, 200)
    if (!shown.length) continue
    out.push({ head: g.label, source: g.source }, ...shown)
  }
  // A name no list has is still a name: it runs where the bot runs now.
  const here = agent.value === props.bot.harness ? savedSource.value : ''
  if (text && !(groups.value ?? []).some((g) => g.models.some((m) => m.id === text))) {
    out.push({ key: keyOf(here, text), source: here, id: text, label: text, note: 'Use this name', efforts: null })
  }
  return out
})
const models = computed(() => items.value.filter((i): i is Row => 'key' in i))
const at = ref(0)
watch(typed, () => (at.value = 0))
const listId = useId()
const list = ref<HTMLElement | null>(null)
function reveal(): void {
  list.value?.querySelector('[data-at="1"]')?.scrollIntoView({ block: 'nearest' })
}

// ---- thinking ----
const chosen = ref<Row | null>(null)
watch(open, () => (chosen.value = null))
/** The model the thinking column is for: one just picked in this menu, or the one picked before. */
const rowForEffort = computed(() => chosen.value ?? models.value.find((r) => r.key === modelNow.value) ?? null)
/** Every level any model here takes: what a typed name is offered. */
const anyLevels = computed(() => [...new Set((groups.value ?? []).flatMap((g) => g.models.flatMap((m) => m.efforts)))].sort(byEffort))
const efforts = computed<string[]>(() => rowForEffort.value?.efforts ?? anyLevels.value)
const effortNow = computed(() => {
  if (agent.value === props.bot.harness && chosen.value === null) return savedRun.value.effort
  const r = rowForEffort.value
  return r ? resolveRun(listOf(r.source), r.id, props.bot.settings.effort).effort : ''
})

function save(r: Row, effort: string): void {
  emit('save', { harness: agent.value, source: r.source, model: r.id, effort })
}
function pickModel(r: Row): void {
  chosen.value = r
  // A level this model does not take goes to the model's own.
  save(r, resolveRun(listOf(r.source), r.id, props.bot.settings.effort).effort)
}
function pickEffort(e: string): void {
  // A typed name is in no list: its level is saved for the model the bot runs now.
  const own = agent.value === props.bot.harness && savedRun.value.model
  const r = rowForEffort.value ?? (own ? { key: modelNow.value, source: savedSource.value, id: savedRun.value.model, label: '', note: '', efforts: null } : null)
  if (r) save(r, e)
  open.value = false
}
function onKey(e: KeyboardEvent): void {
  if (e.isComposing) return
  const n = models.value.length
  if ((e.key === 'ArrowDown' || e.key === 'ArrowUp') && n) {
    e.preventDefault()
    at.value = (at.value + (e.key === 'ArrowDown' ? 1 : n - 1)) % n
    void nextTick(reveal)
  } else if (e.key === 'Enter') {
    e.preventDefault()
    const r = models.value[at.value]
    if (r) pickModel(r)
  }
}
const isPicked = (r: Row): boolean => (chosen.value ? chosen.value.key === r.key : r.key === modelNow.value)

// ---- the chip ----
const chipModel = computed(() => savedRun.value.known?.name || savedRun.value.model || '…')
const chipEffort = computed(() => (savedRun.value.effort ? effortLabel(savedRun.value.effort) : ''))
/** Where it runs, when not on the agent's sign-in: shown on the chip, never hidden. */
const chipSource = computed(() => sourceName(props.host, props.bot.harness, savedSource.value))
const chipSourceTitle = computed(() => savedGroup.value?.label ?? chipSource.value)

const CHIP =
  'flex h-7 min-w-0 cursor-default items-center gap-1.5 rounded-lg px-2 text-[13px] text-muted-foreground outline-none hover:bg-accent hover:text-foreground focus-visible:ring-1 focus-visible:ring-ring disabled:pointer-events-none disabled:opacity-50 data-[state=open]:bg-accent data-[state=open]:text-foreground'
const COL = 'flex min-h-0 min-w-0 flex-col border-border not-first:border-l'
const HEAD = 'px-2.5 pt-2 pb-1 text-xs text-faint-foreground'
const ROW = 'flex min-h-8 w-full cursor-default items-center gap-2 rounded-lg px-2.5 py-1 text-left outline-none hover:bg-accent focus-visible:bg-accent'
</script>

<template>
  <PopoverRoot v-model:open="open">
    <PopoverTrigger
      :class="CHIP" :disabled="disabled"
      :aria-label="`Runs on ${agentName(bot.harness)}, ${chipModel}${chipSource ? ` from ${chipSource}` : ''}${chipEffort ? `, thinking ${chipEffort.toLowerCase()}` : ''}`"
      :title="chipSource ? `Harness, model and thinking · ${chipSourceTitle}` : 'Harness, model and thinking'" :data-testid="testid" :data-agent="bot.harness" :data-model="savedRun.model" :data-thinking="savedRun.effort" :data-source="savedSource">
      <BotIcon :size="14" :stroke-width="1.75" class="shrink-0" />
      <span class="shrink-0 @max-[380px]:hidden">{{ agentName(bot.harness) }}</span>
      <span class="shrink-0 text-faint-foreground @max-[380px]:hidden">·</span>
      <span class="max-w-52 min-w-0 truncate">{{ chipModel }}</span>
      <template v-if="chipSource">
        <span class="shrink-0 text-faint-foreground">·</span>
        <span class="max-w-40 min-w-0 truncate" data-testid="run-source">{{ chipSource }}</span>
      </template>
      <template v-if="chipEffort">
        <span class="shrink-0 text-faint-foreground">·</span>
        <span class="shrink-0">{{ chipEffort }}</span>
      </template>
      <ChevronDown :size="12" class="shrink-0 text-faint-foreground @max-[380px]:hidden" />
    </PopoverTrigger>
    <PopoverPortal>
      <PopoverContent
        :side="side" align="start" :side-offset="6" :collision-padding="12"
        class="no-drag z-50 grid h-[min(380px,calc(100vh-120px))] w-[min(640px,calc(100vw-24px))] grid-cols-[112px_minmax(0,1fr)_128px] overflow-hidden rounded-xl border border-border bg-popover text-[13px] outline-none"
        :data-testid="`${testid}-menu`" data-quick-menu @close-auto-focus="(e: Event) => emit('closed', e)">
        <section :class="COL" data-col="agent" aria-label="Harness">
          <div :class="HEAD">Harness</div>
          <div class="scroll min-h-0 flex-1 overflow-y-auto p-1">
            <button v-for="h in agents" :key="h" type="button" :class="[ROW, h === agent && 'bg-accent text-foreground']" :data-agent="h" :aria-pressed="h === agent" @click="pickAgent(h)">
              <span class="min-w-0 flex-1 truncate">{{ agentName(h) }}</span>
              <Check v-if="h === bot.harness" :size="14" class="shrink-0 text-muted-foreground" />
            </button>
          </div>
        </section>
        <section :class="COL" data-col="model" aria-label="Model">
          <div v-if="tabs.length" class="scroll mx-1 mt-1 flex shrink-0 gap-0.5 overflow-x-auto" role="tablist" aria-label="Where models run" data-testid="quick-model-tabs">
            <button
              v-for="(t, i) in tabs" :key="t.kind" type="button" role="tab" :aria-selected="tab === t.kind" :tabindex="tab === t.kind ? 0 : -1" :data-tab="t.kind"
              :class="['h-7 shrink-0 cursor-default rounded-lg px-2.5 text-xs outline-none focus-visible:ring-1 focus-visible:ring-ring', tab === t.kind ? 'bg-accent text-foreground' : 'text-muted-foreground hover:bg-accent/60 hover:text-foreground']"
              @click="pickTab(t.kind)" @keydown="onTabKey($event, i)">
              {{ t.label }}
            </button>
          </div>
          <label class="m-1 mb-0 flex h-8 shrink-0 items-center gap-2 rounded-lg bg-secondary px-2.5 text-muted-foreground focus-within:text-foreground">
            <Search :size="14" :stroke-width="1.75" class="shrink-0" />
            <input
              v-model="typed" placeholder="Find a model, or type a name" aria-label="Model" role="combobox" aria-expanded="true" aria-autocomplete="list" :aria-controls="listId"
              :aria-activedescendant="models[at] ? `${listId}-${at}` : undefined" autocomplete="off" spellcheck="false"
              class="selectable min-w-0 flex-1 bg-transparent outline-none placeholder:text-faint-foreground" data-testid="quick-model-input" @keydown="onKey" />
          </label>
          <div :id="listId" ref="list" class="scroll min-h-0 flex-1 overflow-y-auto p-1" role="listbox" aria-label="Models">
            <p v-if="groups === null" class="px-2.5 py-2 text-muted-foreground" data-testid="quick-run-missing">{{ agentName(agent) }} is not installed on this computer. Install it in Settings → Harnesses.</p>
            <p v-else-if="groups === undefined" class="px-2.5 py-2 text-faint-foreground">Finding models…</p>
            <template v-for="item in items" :key="'head' in item ? `head-${item.source}` : item.key">
              <div v-if="'head' in item" role="presentation" class="truncate px-2.5 pt-2 pb-0.5 text-xs text-faint-foreground" data-testid="quick-model-group" :data-source="item.source">{{ item.head }}</div>
              <button
                v-else :id="`${listId}-${models.indexOf(item)}`" type="button" role="option" tabindex="-1" :aria-selected="models.indexOf(item) === at" :aria-current="item.key === modelNow || undefined"
                :data-at="models.indexOf(item) === at ? 1 : undefined" :data-model="item.id" :data-source="item.source"
                :class="[ROW, models.indexOf(item) === at && 'bg-accent']" @mousemove="at = models.indexOf(item)" @click="pickModel(item)">
                <span class="min-w-0 flex-1 truncate">{{ item.label }}</span>
                <span v-if="item.note" class="max-w-[45%] shrink truncate text-xs text-faint-foreground">{{ item.note }}</span>
                <Check v-if="isPicked(item)" :size="14" class="shrink-0 text-muted-foreground" />
              </button>
            </template>
            <p v-if="groups && !models.length && !typed" class="px-2.5 py-2 text-xs text-faint-foreground">No list of models here. Type a name.</p>
          </div>
        </section>
        <section :class="COL" data-col="effort" aria-label="Thinking">
          <div :class="HEAD">Thinking</div>
          <div class="scroll min-h-0 flex-1 overflow-y-auto p-1">
            <template v-if="efforts.length">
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
