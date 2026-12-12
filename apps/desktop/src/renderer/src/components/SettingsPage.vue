<script setup lang="ts">
// The Settings tab of the right panel: sections in a list beside the page, or, when the panel is
// narrow, in a strip of tabs above it that scrolls sideways. For a project, the project comes first
// and then its manager's sections.
import {
  Bot, Brain, CalendarClock, FolderGit2, KeyRound, type LucideIcon, Monitor, ScrollText, ShieldCheck, TriangleAlert, UserRound, Users, Wallet, Wrench,
} from 'lucide-vue-next'
import { computed, nextTick, onMounted, ref, watch } from 'vue'
import { app, selectedBot, selectedHost, selectedProject } from '../store'
import ComputerView from './ComputerView.vue'
import SectionAgent from './settings/SectionAgent.vue'
import SectionApprovals from './settings/SectionApprovals.vue'
import SectionBudget from './settings/SectionBudget.vue'
import SectionDanger from './settings/SectionDanger.vue'
import SectionInstructions from './settings/SectionInstructions.vue'
import SectionMemory from './settings/SectionMemory.vue'
import SectionProfile from './settings/SectionProfile.vue'
import SectionProject from './settings/SectionProject.vue'
import SectionRoutines from './settings/SectionRoutines.vue'
import SectionSkills from './settings/SectionSkills.vue'
import SectionVault from './settings/SectionVault.vue'
import SectionWorkers from './settings/SectionWorkers.vue'

const bot = selectedBot
const host = selectedHost
const project = selectedProject

interface Section {
  id: string
  label: string
  icon: LucideIcon
  /** A heading above this entry in the list. */
  group?: string
  /** A gap above this entry, where a heading would only repeat one further up. */
  gap?: boolean
}
const sections = computed<Section[]>(() => {
  const pm = !!project.value
  const list: (Section | false)[] = [
    pm && { id: 'project', label: 'Project', icon: FolderGit2, group: 'Project' },
    // Its own name: the strip of a narrow panel has no heading above it.
    pm && { id: 'project-budget', label: 'Project usage and budget', icon: Wallet },
    { id: 'profile', label: 'Profile', icon: UserRound, group: pm ? 'Project manager' : undefined },
    pm && { id: 'workers', label: 'Workers', icon: Users },
    { id: 'agent', label: 'Agent', icon: Bot },
    { id: 'instructions', label: 'Instructions', icon: ScrollText },
    { id: 'memory', label: 'Memory', icon: Brain },
    { id: 'skills', label: 'Skills and tools', icon: Wrench },
    { id: 'routines', label: 'Routines', icon: CalendarClock },
    bot.value?.kind === 'automation' && { id: 'computer', label: 'Computer', icon: Monitor },
    { id: 'vault', label: 'Vault access', icon: KeyRound },
    { id: 'approvals', label: 'Approvals', icon: ShieldCheck },
    { id: 'budget', label: 'Usage and budget', icon: Wallet },
    { id: 'danger', label: 'Danger', icon: TriangleAlert, gap: pm },
  ]
  return list.filter((s): s is Section => !!s)
})
// The section last opened stays open across bots when the next bot has it too.
const open = computed(() => sections.value.find((s) => s.id === app.settingsSection) ?? sections.value[0]!)

// ---- the strip of a narrow panel ----
const strip = ref<HTMLElement | null>(null)
/** Which ends of the strip have more tabs past them, so they fade out there. */
const more = ref({ start: false, end: false })
function edges(): void {
  const el = strip.value
  if (!el) return
  more.value = { start: el.scrollLeft > 1, end: el.scrollLeft + el.clientWidth < el.scrollWidth - 1 }
}
/** A mouse wheel turns the strip sideways; a trackpad's sideways swipe already does. */
function wheel(e: WheelEvent): void {
  const el = strip.value
  if (!el || Math.abs(e.deltaX) > Math.abs(e.deltaY) || el.scrollWidth <= el.clientWidth) return
  e.preventDefault()
  el.scrollLeft += e.deltaY
}
/** Left and right arrows step through the sections, as they would through tabs. */
function step(e: KeyboardEvent): void {
  const by = e.key === 'ArrowRight' ? 1 : e.key === 'ArrowLeft' ? -1 : 0
  if (!by) return
  e.preventDefault()
  const list = sections.value
  const next = list[(list.findIndex((s) => s.id === open.value.id) + by + list.length) % list.length]!
  app.settingsSection = next.id
  void nextTick(() => strip.value?.querySelector<HTMLElement>(`[data-section="${next.id}"]`)?.focus())
}
/** Keep the open section's tab in view, with a little of its neighbours. */
function reveal(smooth: boolean): void {
  const el = strip.value
  const tab = el?.querySelector<HTMLElement>('[aria-current="page"]')
  if (!el || !tab) return
  const pad = 40
  const left = tab.offsetLeft - pad
  const right = tab.offsetLeft + tab.offsetWidth + pad - el.clientWidth
  const to = el.scrollLeft > left ? left : el.scrollLeft < right ? right : el.scrollLeft
  el.scrollTo({ left: to, behavior: smooth && !matchMedia('(prefers-reduced-motion: reduce)').matches ? 'smooth' : 'instant' })
  edges()
}
watch(() => open.value.id, () => nextTick(() => reveal(true)))
watch(sections, () => nextTick(() => reveal(false)))
onMounted(() => {
  reveal(false)
  if (strip.value) new ResizeObserver(edges).observe(strip.value)
})
const FADE = 24
const mask = computed(() => {
  const { start, end } = more.value
  if (!start && !end) return undefined
  const g = `linear-gradient(to right, ${start ? 'transparent' : '#000'}, #000 ${start ? FADE : 0}px, #000 calc(100% - ${end ? FADE : 0}px), ${end ? 'transparent' : '#000'})`
  return { maskImage: g, WebkitMaskImage: g }
})
</script>

<template>
  <section v-if="bot && host" class="flex min-h-0 min-w-0 flex-1 flex-col" :data-testid="project ? 'project-settings' : 'bot-settings-page'">
    <div class="flex min-h-0 flex-1 flex-col @[540px]:flex-row">
      <div class="shrink-0 border-b border-border @[540px]:hidden">
      <nav
        ref="strip" class="flex overflow-x-auto px-3 [scrollbar-width:none] [&::-webkit-scrollbar]:hidden" :style="mask"
        aria-label="Settings sections" data-testid="settings-picker" @scroll.passive="edges" @wheel="wheel" @keydown="step">
        <template v-for="(s, i) in sections" :key="s.id">
          <span v-if="i && (s.group || s.gap)" class="mx-1 my-3 w-px shrink-0 bg-border" aria-hidden="true" />
          <button
            type="button" :aria-current="open.id === s.id ? 'page' : undefined" :tabindex="open.id === s.id ? 0 : -1" :data-section="s.id"
            class="group relative flex h-10 shrink-0 items-center gap-1.5 px-2 text-[13px] whitespace-nowrap transition-colors duration-150"
            :class="open.id === s.id ? 'text-foreground' : 'text-muted-foreground hover:text-foreground'"
            @click="app.settingsSection = s.id">
            <component :is="s.icon" :size="14" :stroke-width="1.75" class="shrink-0" />{{ s.label }}
            <i class="absolute inset-x-2 bottom-0 h-0.5 rounded-full bg-foreground transition-opacity duration-150" :class="open.id === s.id ? 'opacity-100' : 'opacity-0'" />
          </button>
        </template>
      </nav>
      </div>
      <nav class="scroll hidden shrink-0 px-3 pt-1 pb-6 @[540px]:block @[540px]:w-[196px]" aria-label="Settings sections" data-testid="settings-nav">
        <template v-for="s in sections" :key="s.id">
          <h2 v-if="s.group" class="px-2.5 pt-5 pb-1 text-xs text-muted-foreground first:pt-1">{{ s.group }}</h2>
          <div v-else-if="s.gap" class="h-4" />
          <button
            type="button" :aria-current="open.id === s.id ? 'page' : undefined" :data-section="s.id"
            class="flex h-8 w-full items-center gap-2.5 rounded-lg px-2.5 text-left" :class="open.id === s.id ? 'bg-accent text-foreground' : 'text-muted-foreground hover:bg-secondary hover:text-foreground'"
            @click="app.settingsSection = s.id">
            <component :is="s.icon" :size="15" :stroke-width="1.75" class="shrink-0" /><span class="truncate">{{ s.label }}</span>
          </button>
        </template>
      </nav>
      <div class="scroll min-h-0 min-w-0 flex-1">
        <div class="@container w-full max-w-2xl px-5 pt-4 pb-12 @[540px]/panel:pt-1" :data-testid="open.id === 'project' || open.id === 'project-budget' || open.id === 'danger' ? undefined : 'bot-settings'" :data-open="open.id">
          <h2 class="hidden pb-4 text-[17px] leading-6 font-medium @[540px]/panel:block" data-testid="settings-title">{{ open.label }}</h2>
          <SectionProject v-if="open.id === 'project'" />
          <SectionProfile v-else-if="open.id === 'profile'" :host="host" :bot="bot" />
          <SectionWorkers v-else-if="open.id === 'workers'" :host="host" :bot="bot" />
          <SectionAgent v-else-if="open.id === 'agent'" :host="host" :bot="bot" />
          <SectionInstructions v-else-if="open.id === 'instructions'" :host="host" :bot="bot" />
          <SectionMemory v-else-if="open.id === 'memory'" :host="host" :bot="bot" />
          <SectionSkills v-else-if="open.id === 'skills'" :host="host" :bot="bot" />
          <SectionRoutines v-else-if="open.id === 'routines'" :host="host" :bot="bot" />
          <div v-else-if="open.id === 'computer'" class="-mx-5">
            <ComputerView :host="host" :bot-id="bot.id" />
          </div>
          <SectionVault v-else-if="open.id === 'vault'" :host="host" :bot="bot" />
          <SectionApprovals v-else-if="open.id === 'approvals'" :host="host" :bot="bot" />
          <SectionBudget v-else-if="open.id === 'budget'" :host="host" scope="bot" :scope-id="bot.id" :name="bot.name" />
          <SectionBudget v-else-if="open.id === 'project-budget' && project" :host="host" scope="project" :scope-id="project.id" :name="`The project ${project.name}`" />
          <SectionDanger v-else :host="host" :bot="bot" :project="project" />
        </div>
      </div>
    </div>
  </section>
</template>
