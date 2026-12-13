<script setup lang="ts">
// The Overview mode: one scrolling column of folds, all at the same level. First what the bot is
// doing and what it tracks, then its work (workers, pull requests, run commands, routines), its
// usage, and under a quiet "Settings" label everything about how it is set up. A fold that means
// nothing for this kind of chat is left out. Each folded row says what is set, so most of the time
// nobody has to open it. Long edits (instructions, memory) open in a sheet over the chat.
import type { BotLibrary } from '@bosun/client'
import { BotFace, MarkdownText, UiButton, faceForStatus } from '@bosun/ui'
import { ArrowDown, ArrowUp, GitBranch } from 'lucide-vue-next'
import { computed, ref, watch } from 'vue'
import { limitLine } from '../../lib/limit'
import { choicesOf, effortLabel, resolveRun } from '../../lib/models'
import { budgetBars, live, usd } from '../../lib/usage'
import { RUNNING, app, needsLine, needsOf, needsYou, selectedBot, selectedGit, selectedHost, selectedProject } from '../../store'
import ProjectOverview from '../ProjectOverview.vue'
import RoutineList from '../RoutineList.vue'
import SectionAgent from '../settings/SectionAgent.vue'
import SectionApprovals from '../settings/SectionApprovals.vue'
import SectionBudget from '../settings/SectionBudget.vue'
import SectionDanger from '../settings/SectionDanger.vue'
import SectionProfile from '../settings/SectionProfile.vue'
import SectionProject from '../settings/SectionProject.vue'
import SectionSkills from '../settings/SectionSkills.vue'
import SectionVault from '../settings/SectionVault.vue'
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

// ---- what each folded row says ----
const plural = (n: number, one: string, many = `${one}s`): string => `${n} ${n === 1 ? one : many}`
const overviewSummary = computed(() => {
  const n = openItems.value.length
  if (needList.value.length) return `Needs you${needList.value.length > 1 ? ` · ${needList.value.length}` : ''}`
  return n ? plural(n, 'open item') : 'Nothing tracked'
})
const routineSummary = computed(() => {
  const active = routines.value.filter((r) => r.active).length
  if (!routines.value.length) return 'None'
  return active === routines.value.length ? plural(active, 'routine') : `${active} of ${routines.value.length} on`
})
const month = computed(() => (live.bot ? budgetBars(live.bot.bot).find((b) => b.label === 'This month') : undefined))
const usageSummary = computed(() => {
  const m = month.value
  if (!m) return ''
  return m.limit ? `${usd(m.spent)} of ${usd(m.limit)} this month` : `${usd(m.spent)} this month`
})
const AGENT: Record<string, string> = { claude: 'Claude Code', codex: 'Codex', pi: 'Pi', fake: 'Fake agent' }
const agentSummary = computed(() => {
  const b = bot.value
  if (!b || !host.value) return ''
  const run = resolveRun(choicesOf(host.value, b.harness, b.source ?? ''), b.model ?? '', b.settings.effort)
  const name = host.value.agents.find((a) => a.harness === b.harness)?.name || AGENT[b.harness] || b.harness
  return [name, run.known?.name || run.model || 'Default model', run.effort && effortLabel(run.effort)].filter(Boolean).join(' · ')
})
const instructionLines = computed(() => (bot.value?.instructions ?? '').split('\n').filter((l) => l.trim()).length)
const APPROVAL: Record<string, string> = { ask: 'Ask', auto: 'Auto', never: 'Never ask' }
const vaultSummary = computed(() => {
  const n = bot.value?.settings.vault_allow?.length ?? 0
  return n ? plural(n, 'entry', 'entries') : 'None'
})

// Read once per bot (and when the library or memory changes): what the skills fold and the memory fold say.
const library = ref<BotLibrary | null>(null)
const memoryLines = ref<number | null>(null)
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
  memoryLines.value = mem === null ? null : mem.split('\n').filter((l) => l.trim()).length
}
watch([() => bot.value?.id, () => app.libraryTick, () => app.memoryTick], () => void readExtras(), { immediate: true })
const skillsSummary = computed(() => {
  const on = (library.value?.items ?? []).filter((i) => i.on)
  if (!library.value) return ''
  const count = (k: string): number => on.filter((i) => i.item.kind === k).length
  const parts = [count('skill') && plural(count('skill'), 'skill'), count('mcp') && `${count('mcp')} MCP`, count('tool') && plural(count('tool'), 'tool')].filter(Boolean)
  if (!parts.length) return 'None'
  const t = library.value.tokens
  return [...parts, t ? `~${t >= 1000 ? `${Math.round(t / 100) / 10}k` : t} tokens` : ''].filter(Boolean).join(' · ')
})
const memorySummary = computed(() => (memoryLines.value === null ? '' : memoryLines.value ? plural(memoryLines.value, 'line') : 'Empty'))
const tail = (path: string): string => path.split('/').filter(Boolean).slice(-1)[0] ?? path
</script>

<template>
  <template v-if="bot && host">
    <Teleport defer to="#panel-head">
      <div class="flex min-w-0 flex-1 items-center gap-2.5" data-testid="panel-face">
        <BotFace :state="needs ? 'confused' : faceForStatus(bot.status)" :color="bot.colour" :size="26" class="shrink-0" />
        <div class="min-w-0 flex-1 leading-[18px]">
          <div class="truncate text-[13px] font-medium">{{ bot.name }}<span v-if="app.hosts.length > 1" class="font-normal text-faint-foreground"> · {{ host.info?.name ?? host.key }}</span></div>
          <div class="truncate text-xs" :class="needs ? 'text-warning' : 'text-muted-foreground'" data-testid="panel-status">{{ statusLine }}</div>
        </div>
      </div>
    </Teleport>

    <div class="scroll min-h-0 flex-1 pb-10" data-testid="panel-overview" :data-kind="project ? 'project' : bot.kind">
      <PanelSection id="overview" title="Overview" :summary="overviewSummary" :warn="needList.length > 0">
        <!-- Cards and waiting workers; items that need the owner are in the list below already. -->
        <div v-if="needList.some((n) => n.kind !== 'item')" class="pb-2" data-testid="overview-needs">
          <div v-for="n in needList.filter((n) => n.kind !== 'item')" :key="n.key" class="flex min-h-8 items-center gap-2 px-2 text-[13px]">
            <i class="size-1.5 shrink-0 rounded-full bg-warning" />
            <span class="min-w-0 flex-1 truncate" :title="n.text">{{ n.text }}</span>
          </div>
        </div>
        <div v-if="project" class="mb-2 flex min-h-9 items-center gap-2 rounded-lg bg-secondary px-3 text-[13px]" data-testid="panel-git" :data-branch="git?.branch">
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

      <PanelSection id="routines" title="Routines" :summary="routineSummary">
        <RoutineList :host="host" :bot-id="bot.id" />
      </PanelSection>

      <PanelSection id="usage" title="Usage and budget" :summary="usageSummary" :warn="month?.state !== undefined && month.state !== 'ok'">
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

      <h2 class="px-5 pt-7 pb-1 text-xs text-muted-foreground" data-testid="settings-label">Settings</h2>
      <PanelSection id="profile" title="Profile">
        <div class="px-2"><SectionProfile :host="host" :bot="bot" /></div>
      </PanelSection>
      <PanelSection id="agent" title="Agent" :summary="agentSummary">
        <div class="px-2"><SectionAgent :host="host" :bot="bot" /></div>
      </PanelSection>
      <PanelSection id="instructions" title="Instructions" :summary="instructionLines ? plural(instructionLines, 'line') : 'None yet'">
        <div class="px-2" data-testid="instructions-fold">
          <div v-if="bot.instructions.trim()" class="selectable relative max-h-40 overflow-hidden text-[13px] leading-5 text-muted-foreground [mask-image:linear-gradient(to_bottom,#000_70%,transparent)]">
            <MarkdownText :text="bot.instructions" :dark="app.theme === 'dark'" />
          </div>
          <p v-else class="text-[13px] text-muted-foreground">Nothing written yet. The bot reads this at the start of every turn.</p>
          <UiButton size="sm" class="mt-2" data-testid="instructions-edit" @click="app.sheet = 'instructions'">{{ bot.instructions.trim() ? 'Edit instructions' : 'Write instructions' }}</UiButton>
        </div>
      </PanelSection>
      <PanelSection id="memory" title="Memory" :summary="memorySummary">
        <div class="px-2">
          <p class="text-[13px] leading-[18px] text-muted-foreground">What {{ bot.name }} keeps between chats. It reads its main file every turn.</p>
          <UiButton size="sm" class="mt-2" data-testid="memory-open" @click="app.sheet = 'memory'">Open memory</UiButton>
        </div>
      </PanelSection>
      <PanelSection id="skills" title="Skills and tools" :summary="skillsSummary">
        <div class="px-2"><SectionSkills :host="host" :bot="bot" /></div>
      </PanelSection>
      <PanelSection id="approvals" title="Approvals" :summary="APPROVAL[bot.approval_mode] ?? bot.approval_mode" :warn="bot.approval_mode === 'never'">
        <div class="px-2"><SectionApprovals :host="host" :bot="bot" /></div>
      </PanelSection>
      <PanelSection id="vault" title="Vault access" :summary="vaultSummary">
        <div class="px-2"><SectionVault :host="host" :bot="bot" /></div>
      </PanelSection>
      <PanelSection v-if="project" id="project" title="Project" :summary="tail(project.path)">
        <div class="px-2" data-testid="project-settings"><SectionProject /></div>
      </PanelSection>
      <PanelSection id="danger" title="Danger">
        <div class="px-2"><SectionDanger :host="host" :bot="bot" :project="project" /></div>
      </PanelSection>
    </div>
  </template>
</template>
