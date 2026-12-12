<script setup lang="ts">
// The Settings tab of the right panel: sections on the left (above, when the panel is narrow), the
// open one beside them. For a project, the project comes first and then its manager's sections.
import { computed } from 'vue'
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
  /** A heading above this entry in the list. */
  group?: string
  /** A gap above this entry, where a heading would only repeat one further up. */
  gap?: boolean
}
const sections = computed<Section[]>(() => {
  const pm = !!project.value
  const list: (Section | false)[] = [
    pm && { id: 'project', label: 'Project', group: 'Project' },
    // Its own name: the picker of a narrow panel shows only the label, with no heading above it.
    pm && { id: 'project-budget', label: 'Project usage and budget' },
    { id: 'profile', label: 'Profile', group: pm ? 'Project manager' : undefined },
    pm && { id: 'workers', label: 'Workers' },
    { id: 'agent', label: 'Agent' },
    { id: 'instructions', label: 'Instructions' },
    { id: 'memory', label: 'Memory' },
    { id: 'skills', label: 'Skills and tools' },
    { id: 'routines', label: 'Routines' },
    bot.value?.kind === 'automation' && { id: 'computer', label: 'Computer' },
    { id: 'vault', label: 'Vault access' },
    { id: 'approvals', label: 'Approvals' },
    { id: 'budget', label: 'Usage and budget' },
    { id: 'danger', label: 'Danger', gap: pm },
  ]
  return list.filter((s): s is Section => !!s)
})
/** The same list in groups, for the picker a narrow panel shows. */
const groups = computed(() => {
  const out: { label: string; sections: Section[] }[] = []
  for (const s of sections.value) {
    if (s.group !== undefined || s.gap || !out.length) out.push({ label: s.group ?? '', sections: [] })
    out[out.length - 1]!.sections.push(s)
  }
  return out
})
// The section last opened stays open across bots when the next bot has it too.
const open = computed(() => sections.value.find((s) => s.id === app.settingsSection) ?? sections.value[0])
</script>

<template>
  <section v-if="bot && host" class="flex min-h-0 min-w-0 flex-1 flex-col" :data-testid="project ? 'project-settings' : 'bot-settings-page'">
    <div class="flex min-h-0 flex-1 flex-col @[540px]:flex-row">
      <div class="shrink-0 px-5 pt-1 pb-3 @[540px]:hidden">
        <select
          class="h-9 w-full rounded-lg border border-input bg-transparent pl-3 font-medium outline-none" aria-label="Settings section" data-testid="settings-picker" :value="open.id"
          @change="app.settingsSection = ($event.target as HTMLSelectElement).value">
          <template v-for="g in groups" :key="g.sections[0]!.id">
            <optgroup v-if="g.label" :label="g.label">
              <option v-for="s in g.sections" :key="s.id" :value="s.id">{{ s.label }}</option>
            </optgroup>
            <option v-for="s in g.label ? [] : g.sections" :key="s.id" :value="s.id">{{ s.label }}</option>
          </template>
        </select>
      </div>
      <nav class="scroll hidden shrink-0 px-3 pt-1 pb-6 @[540px]:block @[540px]:w-[184px]" aria-label="Settings sections" data-testid="settings-nav">
        <template v-for="s in sections" :key="s.id">
          <h2 v-if="s.group" class="px-2.5 pt-4 pb-1 text-xs text-muted-foreground first:pt-1">{{ s.group }}</h2>
          <div v-else-if="s.gap" class="h-4" />
          <button
            type="button" :aria-current="open.id === s.id ? 'page' : undefined" :data-section="s.id"
            class="flex h-8 w-full items-center rounded-lg px-2.5 text-left" :class="open.id === s.id ? 'bg-secondary text-foreground' : 'text-muted-foreground hover:text-foreground'"
            @click="app.settingsSection = s.id">
            {{ s.label }}
          </button>
        </template>
      </nav>
      <div class="scroll min-h-0 min-w-0 flex-1">
        <div class="@container w-full max-w-2xl px-5 pt-1 pb-12" :data-testid="open.id === 'project' || open.id === 'project-budget' || open.id === 'danger' ? undefined : 'bot-settings'" :data-open="open.id">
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
