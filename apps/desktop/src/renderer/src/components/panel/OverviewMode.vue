<script setup lang="ts">
// The Overview mode: one scrolling column of fold cards in groups. Work (what it tracks; a
// project's workers, pull requests and run commands) when there is any, Setup (how the bot is
// made), Running (what it may do, when and at what cost), then Danger on its own. One card is
// open at a time. A fold that means nothing for this kind of chat is left out. Each folded card
// says what is set, so most of the time nobody has to open it. Long edits (instructions, memory, routines) open in a sheet over the chat
// (lib/sheet.ts); the summaries are lib/summaries.ts.
import { keys } from '../../lib/keys'
import type { BotLibrary } from '@bosun/client'
import { untilTime } from '@bosun/ui/lib/time'
import { ArrowDown, Box, ArrowUp, ChartColumn, Cpu, Database, FileText, GitBranch, KeyRound, ListChecks, MessagesSquare, FolderGit2, Repeat, Search, ShieldCheck, TriangleAlert, Wrench, X } from 'lucide-vue-next'
import { computed, nextTick, onBeforeUnmount, ref, watch } from 'vue'
import { limitLine } from '../../lib/limit'
import { choicesOf, effortLabel, resolveRun, sourceName } from '../../lib/models'
import { approvalsSummary, instructionsSummary, isolationSummary, memorySummary as memoryLine, projectSummary, routinesSummary, skillsSummary as skillsLine, vaultSummary as vaultLine } from '../../lib/summaries'
import { budgetBars, live, usd } from '../../lib/usage'
import { RUNNING, app, needsLine, needsOf, needsYou, selectedBot, selectedGit, selectedHost, selectedProject } from '../../store'
import ProjectOverview from '../ProjectOverview.vue'
import RoutineList from '../RoutineList.vue'
import SectionAgent from '../settings/SectionAgent.vue'
import SectionApprovals from '../settings/SectionApprovals.vue'
import SectionBudget from '../settings/SectionBudget.vue'
import SectionDanger from '../settings/SectionDanger.vue'
import SectionIsolation from '../settings/SectionIsolation.vue'
import SectionInstructions from '../settings/SectionInstructions.vue'
import SectionMemory from '../settings/SectionMemory.vue'
import SectionMessaging from '../settings/SectionMessaging.vue'
import SectionProject from '../settings/SectionProject.vue'
import SectionSkills from '../settings/SectionSkills.vue'
import SectionVault from '../settings/SectionVault.vue'
import BotHero from './BotHero.vue'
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
      if (n) return `${n} ${n === 1 ? 'worker' : 'workers'} running`
      // An automation waits for its next run.
      const next = routines.value.filter((r) => r.active && r.next_run_at).map((r) => r.next_run_at!).sort((x, y) => x - y)[0]
      return next ? `Idle · next run ${untilTime(next)}` : 'Idle'
    }
  }
})
/** The Tracking card is drawn when there is something in it; otherwise the top row says "Nothing tracked". */
const tracking = computed(() => !!project.value || openItems.value.length > 0 || needList.value.length > 0)
const headLine = computed(() => (tracking.value || needs.value || !statusLine.value ? statusLine.value : `${statusLine.value} · Nothing tracked`))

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
/** The bot has "Messaging other bots": then who it may message is a fold of its own. */
const messages = computed(() => !!library.value?.items.some((i) => i.item.id === 'builtin:messaging' && i.on))
const messagingSummary = computed(() => {
  const b = bot.value
  const allow = b?.settings.message_allow
  if (!b || !host.value || allow == null) return 'Any agent'
  const names = host.value.bots.filter((x) => x.id !== b.id && allow.includes(x.id)).map((x) => x.name)
  return names.length ? names.join(', ') : 'No agents'
})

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
    <!-- The folds' filter, beside the expand button in the panel's top row. -->
    <Teleport defer to="#panel-head-end">
      <div class="flex items-center gap-1" data-testid="panel-head-tools">
        <button
          type="button" class="no-drag grid size-7 shrink-0 place-items-center rounded-md text-muted-foreground hover:bg-accent hover:text-foreground focus-visible:bg-accent focus-visible:outline-none"
          aria-label="Filter sections" :title="`Filter sections (${keys('⌘F')})`" data-testid="panel-filter-open" @click="app.panelFilter = app.panelFilter ?? ''">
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
      <!-- Who this is, how it stands and how its work goes: always open at the top. -->
      <BotHero :bot="bot" :host="host" :line="headLine" :needs="needs" />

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
        <PanelSection id="agent" title="Harness" :icon="Cpu" :summary="agentSummary" :open-by-default="!tracking">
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
        <PanelSection id="isolation" title="Where it runs" :icon="Box" :summary="isolationSummary(bot.settings)">
          <div class="px-2"><SectionIsolation :host="host" :bot="bot" /></div>
        </PanelSection>
        <PanelSection id="approvals" title="Approvals" :icon="ShieldCheck" :summary="approvalsSummary(bot.approval_mode)" :warn="bot.approval_mode === 'never'">
          <div class="px-2"><SectionApprovals :host="host" :bot="bot" /></div>
        </PanelSection>
        <PanelSection v-if="messages" id="messaging" title="Who it can message" :icon="MessagesSquare" :summary="messagingSummary">
          <div class="px-2"><SectionMessaging :host="host" :bot="bot" /></div>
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
