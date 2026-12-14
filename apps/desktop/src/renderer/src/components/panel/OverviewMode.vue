<script setup lang="ts">
// The Overview mode: one scrolling column of fold cards in groups. Work (what it tracks; a
// project's workers, pull requests and run commands) when there is any, Setup (how the bot is
// made), Running (what it may do, when and at what cost), then Danger on its own. One card is
// open at a time. A fold that means nothing for this kind of chat is left out. Each folded card
// says what is set, so most of the time nobody has to open it. Long edits (instructions, memory, routines) open in a sheet over the chat
// (lib/sheet.ts); the summaries are lib/summaries.ts.
import type { BotLibrary } from '@bosun/client'
import { BotFace, ColourSwatches, faceForStatus } from '@bosun/ui'
import { ArrowDown, ArrowUp, ChartColumn, Cpu, Database, FileText, GitBranch, KeyRound, ListChecks, FolderGit2, Pencil, Repeat, Search, ShieldCheck, TriangleAlert, Wrench, X } from 'lucide-vue-next'
import { computed, nextTick, onBeforeUnmount, ref, watch } from 'vue'
import { limitLine } from '../../lib/limit'
import { choicesOf, effortLabel, resolveRun, sourceName } from '../../lib/models'
import { approvalsSummary, instructionsSummary, memorySummary as memoryLine, profileSummary, projectSummary, routinesSummary, skillsSummary as skillsLine, vaultSummary as vaultLine } from '../../lib/summaries'
import { speeds } from '../../lib/speed'
import { useColourDraft } from '../../lib/colourDraft'
import { budgetBars, live, usd } from '../../lib/usage'
import { RUNNING, app, needsLine, needsOf, needsYou, selectedBot, selectedChat, selectedGit, selectedHost, selectedProject } from '../../store'
import ProjectOverview from '../ProjectOverview.vue'
import RoutineList from '../RoutineList.vue'
import SectionAgent from '../settings/SectionAgent.vue'
import SectionApprovals from '../settings/SectionApprovals.vue'
import SectionBudget from '../settings/SectionBudget.vue'
import SectionDanger from '../settings/SectionDanger.vue'
import SectionInstructions from '../settings/SectionInstructions.vue'
import SectionMemory from '../settings/SectionMemory.vue'
import SectionProject from '../settings/SectionProject.vue'
import SectionSkills from '../settings/SectionSkills.vue'
import SectionVault from '../settings/SectionVault.vue'
import PanelGroup from './PanelGroup.vue'
import PanelItems from './PanelItems.vue'
import PanelSection from './PanelSection.vue'

const bot = selectedBot
const host = selectedHost
const project = selectedProject
const git = selectedGit
const needs = computed(() => !!bot.value && !!host.value && needsYou(host.value, bot.value))
const needList = computed(() => (bot.value && host.value ? needsOf(host.value, bot.value) : []))

const workers = computed(() => (host.value?.workers ?? []).filter((w) => w.bot_id === bot.value?.id))
const running = computed(() => workers.value.filter((w) => RUNNING.includes(w.status)))
const routines = computed(() => (host.value?.routines ?? []).filter((r) => r.bot_id === bot.value?.id))
const openItems = computed(() => (host.value?.items ?? []).filter((i) => i.bot_id === bot.value?.id && i.status !== 'done'))

const statusLine = computed(() => {
  const b = bot.value
  if (!b) return ''
  if (b.limited) return limitLine(b.limit_resets_at)
  const doing = openItems.value.find((i) => i.status === 'in_progress')
  switch (b.status) {
    case 'thinking':
      return 'Thinking'
    case 'working':
    case 'coding':
      return doing ? `Working on ${doing.title}` : 'Working'
    case 'waiting':
      return host.value ? needsLine(host.value, b) : 'Needs you'
    case 'error':
      return 'Hit an error'
    default: {
      if (needs.value) return host.value ? needsLine(host.value, b) : 'Needs you'
      const n = running.value.length
      return n ? `${n} ${n === 1 ? 'worker' : 'workers'} running` : 'Idle'
    }
  }
})
/** The Tracking card is drawn when there is something in it; otherwise the top row says "Nothing tracked". */
const tracking = computed(() => !!project.value || openItems.value.length > 0 || needList.value.length > 0)
const headLine = computed(() => (tracking.value || needs.value || !statusLine.value ? statusLine.value : `${statusLine.value} · Nothing tracked`))

// ---- the header: who this is, how it stands and what it has done lately ----
const faceState = computed(() => (needs.value ? 'confused' : faceForStatus(bot.value?.status ?? 'idle')))
const statusDot = computed(() => {
  if (needs.value) return 'bg-warning'
  switch (bot.value?.status) {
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
const today = computed(() => (live.bot ? budgetBars(live.bot.bot).find((b) => b.label === 'Today') : undefined))
/** The last turn's speed, when this app watched it stream. */
const speed = computed(() => {
  const b = bot.value
  const messages = selectedChat.value?.messages ?? []
  if (!b) return null
  for (let i = messages.length - 1; i >= 0; i--) {
    const m = messages[i]!
    if (m.role === 'bot' && m.bot_id === b.id) return speeds[m.id] ?? null
  }
  return null
})

// Name and colour are edited in place under the face, not in a fold.
const editing = ref(false)
const name = ref('')
const nameEl = ref<HTMLInputElement>()
const editError = ref('')
watch(
  () => bot.value?.id,
  () => {
    editing.value = false
    editError.value = ''
    name.value = bot.value?.name ?? ''
  },
  { immediate: true },
)
async function save(patch: { name?: string; colour?: string }): Promise<void> {
  const b = bot.value
  const h = host.value
  if (!b || !h) return
  editError.value = ''
  try {
    const saved = await h.client.call('bot.update', { id: b.id, ...patch })
    const i = h.bots.findIndex((x) => x.id === saved.id)
    if (i >= 0) h.bots[i] = saved
  } catch (e) {
    editError.value = (e as Error).message
  }
}
function startEdit(): void {
  if (!bot.value) return
  name.value = bot.value.name
  editing.value = true
  void nextTick(() => nameEl.value?.select())
}
function saveName(): void {
  const next = name.value.trim()
  if (next && next !== bot.value?.name) void save({ name: next })
  else name.value = bot.value?.name ?? ''
}
function doneEdit(): void {
  editing.value = false
}
function cancelEdit(): void {
  name.value = bot.value?.name ?? ''
  editing.value = false
  editError.value = ''
}
const colour = useColourDraft(() => {
  const b = bot.value
  const h = host.value
  return b && h ? { id: b.id, colour: b.colour, save: (c: string) => void save({ colour: c }) } : null
})

// ---- what each folded row says ----
const plural = (n: number, one: string, many = `${one}s`): string => `${n} ${n === 1 ? one : many}`
const overviewSummary = computed(() => {
  const n = openItems.value.length
  if (needList.value.length) return `Needs you${needList.value.length > 1 ? ` · ${needList.value.length}` : ''}`
  return n ? plural(n, 'open item') : 'Nothing tracked'
})
const routineSummary = computed(() => routinesSummary(routines.value))
const month = computed(() => (live.bot ? budgetBars(live.bot.bot).find((b) => b.label === 'This month') : undefined))
const usageSummary = computed(() => {
  const m = month.value
  if (!m) return ''
  return m.limit ? `${usd(m.spent)} of ${usd(m.limit)} this month` : `${usd(m.spent)} this month`
})
// What actually runs, as the message box says it (the bot's default model resolved), not "Default model".
const agentSummary = computed(() => {
  const b = bot.value
  if (!b || !host.value) return ''
  const run = resolveRun(choicesOf(host.value, b.harness, b.source ?? ''), b.model ?? '', b.settings.effort)
  const name = host.value.agents.find((a) => a.harness === b.harness)?.name || b.harness
  // Where it runs is never hidden: "Pi · qwen3-4b · OpenRouter · Medium".
  return [name, run.known?.name || run.model || 'Default model', sourceName(host.value, b.harness, b.source), run.effort && effortLabel(run.effort)].filter(Boolean).join(' · ')
})
const vaultSummary = computed(() => (bot.value && host.value ? vaultLine(bot.value.settings.vault_allow ?? null, host.value.vault ?? []) : ''))
// Read once per bot (and when the library or memory changes): what the skills fold and the memory fold say.
const library = ref<BotLibrary | null>(null)
const memoryText = ref<string | null>(null)
async function readExtras(): Promise<void> {
  const h = host.value
  const b = bot.value
  if (!h || !b) return
  const [lib, mem] = await Promise.all([
    h.client.call('bot.library', { bot_id: b.id }).catch(() => null),
    h.client.call('memory.read', { bot_id: b.id }).catch(() => null),
  ])
  if (bot.value?.id !== b.id) return
  library.value = lib
  memoryText.value = mem
}
watch([() => bot.value?.id, () => app.libraryTick, () => app.memoryTick], () => void readExtras(), { immediate: true })
const skillsSummary = computed(() => skillsLine(library.value))

// ⌘F with focus in the panel: a field that filters the folds by their titles and summaries.
const filterEl = ref<HTMLInputElement>()
watch(
  () => app.panelFilter !== null,
  async (on) => {
    if (!on) return
    await nextTick()
    filterEl.value?.focus()
    filterEl.value?.select()
  },
  { immediate: true },
)
function closeFilter(): void {
  app.panelFilter = null
}
watch(() => bot.value?.id, closeFilter)
onBeforeUnmount(closeFilter)
const memorySummary = computed(() => (memoryText.value === null ? '' : memoryLine(memoryText.value)))
</script>

<template>
  <template v-if="bot && host">
    <!-- The panel's top row, above the header: the folds' filter. The mode's other tools sit here too. -->
    <Teleport defer to="#panel-head">
      <div class="flex min-w-0 flex-1 items-center gap-1" data-testid="panel-head-tools">
        <button
          type="button" class="no-drag grid size-7 shrink-0 place-items-center rounded-md text-muted-foreground hover:bg-accent hover:text-foreground focus-visible:bg-accent focus-visible:outline-none"
          aria-label="Filter sections" title="Filter sections (⌘F)" data-testid="panel-filter-open" @click="app.panelFilter = app.panelFilter ?? ''">
          <Search :size="14" :stroke-width="1.75" />
        </button>
      </div>
    </Teleport>
    <div v-if="app.panelFilter !== null" class="flex h-10 shrink-0 items-center gap-2 border-b border-border px-5" data-testid="panel-filter">
      <Search :size="14" :stroke-width="1.75" class="shrink-0 text-muted-foreground" />
      <input
        ref="filterEl" v-model="app.panelFilter" type="search" placeholder="Filter sections" aria-label="Filter sections"
        class="h-8 min-w-0 flex-1 bg-transparent text-[13px] outline-none placeholder:text-faint-foreground" data-testid="panel-filter-input"
        @keydown.esc.prevent="closeFilter" />
      <button type="button" class="grid size-6 place-items-center rounded-md text-muted-foreground hover:bg-secondary hover:text-foreground" aria-label="Close the filter" @click="closeFilter"><X :size="13" /></button>
    </div>
    <div
      class="scroll flex min-h-0 flex-1 flex-col gap-5 px-4 pt-3 pb-10" data-testid="panel-overview" :data-kind="project ? 'project' : bot.kind"
      :style="{ '--fold-tint': bot.colour }">
      <!-- Who this is, how it stands and what it has done lately: always open at the top. -->
      <section class="group/hero rounded-[14px] border border-border bg-card p-4" data-testid="panel-hero" :data-bot="bot.name">
        <div class="flex items-start gap-3.5">
          <div class="relative shrink-0">
            <BotFace data-testid="profile-face" :state="faceState" :color="colour.draft.value || bot.colour" :size="52" />
            <button
              v-if="!editing" type="button" data-testid="hero-edit" aria-label="Edit name and colour"
              class="absolute -right-1.5 -bottom-1.5 grid size-6 place-items-center rounded-full border border-border bg-popover text-muted-foreground opacity-0 shadow-sm transition-opacity duration-150 group-hover/hero:opacity-100 hover:bg-accent hover:text-foreground focus-visible:opacity-100"
              @click="startEdit">
              <Pencil :size="11" :stroke-width="2" />
            </button>
          </div>
          <div class="min-w-0 flex-1 pt-0.5">
            <input
              v-if="editing" ref="nameEl" v-model="name" aria-label="Bot name" data-testid="bot-settings-name"
              class="selectable -mx-1.5 h-7 w-[calc(100%+12px)] rounded-md border border-input bg-transparent px-1.5 text-[15px] font-semibold outline-none focus:border-ring"
              @change="saveName" @keydown.enter.prevent="($event.target as HTMLInputElement).blur()" @keydown.esc.prevent="cancelEdit" />
            <div v-else class="truncate text-[15px] leading-5 font-semibold">{{ bot.name }}</div>
            <div class="mt-0.5 flex min-w-0 items-center gap-1 text-xs leading-4 text-muted-foreground">
              <span class="truncate" data-testid="bot-kind">{{ profileSummary(bot) }}</span>
              <template v-if="app.hosts.length > 1">
                <span class="shrink-0" aria-hidden="true">·</span>
                <span class="truncate">{{ host.info?.name ?? host.key }}</span>
              </template>
            </div>
            <div v-if="!editing" class="mt-2 flex min-w-0 items-start gap-1.5 text-[13px] leading-[18px]" :class="needs ? 'text-warning' : 'text-foreground'" data-testid="panel-status">
              <span class="mt-[6px] size-1.5 shrink-0 rounded-full" :class="statusDot" aria-hidden="true" />
              <span class="min-w-0">{{ headLine }}</span>
            </div>
          </div>
        </div>
        <!-- Edit: the name above, the colour here. A manager wears its project's colour. -->
        <div v-if="editing" class="mt-3 border-t border-border/70 pt-3" data-testid="hero-edit-panel">
          <ColourSwatches v-if="!bot.project_id" :model-value="colour.draft.value || bot.colour" @update:model-value="colour.set" />
          <p v-else class="text-xs leading-4 text-muted-foreground">A manager wears its project's colour. Change it under Project.</p>
          <div class="mt-2.5 flex min-w-0 items-center justify-between gap-2">
            <p class="min-w-0 truncate text-xs text-destructive" data-testid="hero-edit-error">{{ editError }}</p>
            <button type="button" data-testid="hero-edit-done" class="h-7 shrink-0 rounded-lg border border-border px-2.5 text-xs font-medium hover:bg-accent" @click="doneEdit">Done</button>
          </div>
        </div>
        <!-- What runs it and how the last turn went. -->
        <div v-if="!editing" class="mt-3.5 border-t border-border/70 pt-3">
          <div class="flex min-w-0 items-center gap-1.5 text-xs text-muted-foreground" data-testid="hero-model">
            <Cpu :size="12" :stroke-width="1.75" class="shrink-0" />
            <span class="truncate">{{ agentSummary }}</span>
          </div>
          <dl class="mt-2.5 grid grid-cols-3 gap-2">
            <div class="min-w-0">
              <dt class="text-[11px] leading-4 font-semibold tracking-[0.08em] text-faint-foreground uppercase">Speed</dt>
              <dd class="truncate text-[13px] leading-[18px] font-medium tabular-nums" data-testid="hero-speed">{{ speed ? `${speed.rate} tok/s` : '—' }}</dd>
            </div>
            <div class="min-w-0">
              <dt class="text-[11px] leading-4 font-semibold tracking-[0.08em] text-faint-foreground uppercase">Items</dt>
              <dd class="truncate text-[13px] leading-[18px] font-medium tabular-nums" data-testid="hero-items">{{ openItems.length ? `${openItems.length} open` : 'None' }}</dd>
            </div>
            <div class="min-w-0">
              <dt class="text-[11px] leading-4 font-semibold tracking-[0.08em] text-faint-foreground uppercase">Today</dt>
              <dd class="truncate text-[13px] leading-[18px] font-medium tabular-nums" data-testid="hero-today">{{ today ? usd(today.spent) : '—' }}</dd>
            </div>
          </dl>
        </div>
      </section>

      <!-- A heading over a lone Tracking card would say nothing; a project's work has four. -->
      <PanelGroup v-if="tracking" id="work" :title="project ? 'Work' : undefined">
        <PanelSection id="overview" title="Tracking" :icon="ListChecks" :summary="overviewSummary" :warn="needList.length > 0">
          <!-- Cards and waiting workers; items that need the owner are in the list below already. -->
          <div v-if="needList.some((n) => n.kind !== 'item')" class="pb-2" data-testid="overview-needs">
            <div v-for="n in needList.filter((n) => n.kind !== 'item')" :key="n.key" class="flex min-h-8 items-center gap-2 px-2 text-[13px]">
              <i class="size-1.5 shrink-0 rounded-full bg-warning" />
              <span class="min-w-0 flex-1 truncate" :title="n.text">{{ n.text }}</span>
            </div>
          </div>
          <div v-if="project" class="mx-0.5 mb-2 flex min-h-9 items-center gap-2 rounded-lg bg-secondary px-2.5 text-[13px]" data-testid="panel-git" :data-branch="git?.branch">
            <GitBranch :size="14" :stroke-width="1.75" class="shrink-0 text-muted-foreground" />
            <span class="min-w-0 flex-1 truncate" :title="git?.upstream ? `Tracks ${git.upstream}` : 'No upstream branch'">{{ git ? git.branch || 'No branch' : '…' }}</span>
            <template v-if="git?.upstream">
              <span class="flex shrink-0 items-center tabular-nums" :class="!git.ahead && 'text-faint-foreground'" data-testid="git-ahead" :title="`${git.ahead} to push`"><ArrowUp :size="12" />{{ git.ahead }}</span>
              <span class="flex shrink-0 items-center tabular-nums" :class="!git.behind && 'text-faint-foreground'" data-testid="git-behind" :title="`${git.behind} to pull`"><ArrowDown :size="12" />{{ git.behind }}</span>
            </template>
            <span v-if="git" class="shrink-0 text-muted-foreground" data-testid="git-changed">{{ git.changed ? `${git.changed} changed` : 'Clean' }}</span>
          </div>
          <PanelItems :host="host" :bots="[bot]" />
        </PanelSection>
        <!-- A project: its workers (with their defaults), pull requests and run commands. -->
        <ProjectOverview v-if="project" />
      </PanelGroup>

      <PanelGroup id="setup" title="Setup">
        <PanelSection id="agent" title="Agent" :icon="Cpu" :summary="agentSummary" :open-by-default="!tracking">
          <div class="px-2"><SectionAgent :host="host" :bot="bot" /></div>
        </PanelSection>
        <PanelSection id="instructions" title="Instructions" :icon="FileText" :summary="instructionsSummary(bot.instructions)">
          <div class="px-2"><SectionInstructions :host="host" :bot="bot" /></div>
        </PanelSection>
        <PanelSection id="memory" title="Memory" :icon="Database" :summary="memorySummary">
          <div class="px-2"><SectionMemory :host="host" :bot="bot" /></div>
        </PanelSection>
        <PanelSection id="skills" title="Skills and tools" :icon="Wrench" :summary="skillsSummary">
          <div class="px-2"><SectionSkills :host="host" :bot="bot" /></div>
        </PanelSection>
        <PanelSection v-if="project" id="project" title="Project" :icon="FolderGit2" :summary="projectSummary(project)">
          <div class="px-2" data-testid="project-settings"><SectionProject /></div>
        </PanelSection>
      </PanelGroup>

      <PanelGroup id="running" title="Running">
        <PanelSection id="approvals" title="Approvals" :icon="ShieldCheck" :summary="approvalsSummary(bot.approval_mode)" :warn="bot.approval_mode === 'never'">
          <div class="px-2"><SectionApprovals :host="host" :bot="bot" /></div>
        </PanelSection>
        <PanelSection id="vault" title="Vault access" :icon="KeyRound" :summary="vaultSummary">
          <div class="px-2"><SectionVault :host="host" :bot="bot" /></div>
        </PanelSection>
        <PanelSection id="routines" title="Routines" :icon="Repeat" :summary="routineSummary">
          <RoutineList :host="host" :bot-id="bot.id" />
        </PanelSection>
        <PanelSection id="usage" title="Usage and budget" :icon="ChartColumn" :summary="usageSummary" :warn="month?.state !== undefined && month.state !== 'ok'">
          <template #actions>
            <button type="button" class="no-drag h-7 rounded-md px-2 hover:bg-secondary hover:text-foreground" data-testid="panel-open-usage" @click="app.usageOpen = true">All usage</button>
          </template>
          <div class="px-2" data-testid="panel-usage">
            <SectionBudget :host="host" scope="bot" :scope-id="bot.id" :name="bot.name" />
            <template v-if="project">
              <h4 class="pt-5 pb-2 text-[13px] text-muted-foreground">The whole project, workers included</h4>
              <SectionBudget :host="host" scope="project" :scope-id="project.id" :name="`The project ${project.name}`" />
            </template>
          </div>
        </PanelSection>
      </PanelGroup>

      <PanelGroup id="danger">
        <PanelSection id="danger" title="Danger" :icon="TriangleAlert">
          <div class="px-2"><SectionDanger :host="host" :bot="bot" :project="project" /></div>
        </PanelSection>
      </PanelGroup>
    </div>
  </template>
</template>
