<script setup lang="ts">
// The project itself: its name, look, branch and how workers' worktrees are set up.
import type { ProjectSuggestions, RunCommand } from '@bosun/client'
import { ColourSwatches, UiButton } from '@bosun/ui'
import { Plus, X } from 'lucide-vue-next'
import { computed, ref, watch } from 'vue'
import { useColourDraft } from '../../lib/colourDraft'
import { PROJECT_ICONS } from '../../lib/icons'
import { selectedHost, selectedProject } from '../../store'
import { AREA as TEXT, FIELD, ICON, LIST } from '../../lib/botEdit'
import PickField from '../PickField.vue'
import SettingsRow from '../SettingsRow.vue'

const project = selectedProject
const host = selectedHost

const name = ref('')
const branch = ref('')
const root = ref('')
const setup = ref('')
const envFiles = ref('')
const commands = ref<RunCommand[]>([])
const error = ref('')

// ---- what the repo itself says: its branches, how it sets up, its env files and scripts ----
const branches = ref<string[]>([])
const found = ref<ProjectSuggestions | null>(null)
async function loadSuggestions(): Promise<void> {
  const p = project.value
  const to = host.value
  if (!p || !to) return
  branches.value = []
  found.value = null
  const refs = await to.client.call('git.refs', { project_id: p.id }).catch(() => null)
  branches.value = refs?.branches.filter((b) => !b.remote && !b.worker_id).map((b) => b.name) ?? []
  found.value = await to.client.call('suggest.project', { id: p.id }).catch(() => null)
}
const lines = (text: string) => text.split('\n').map((l) => l.trim()).filter(Boolean)
const setupIdeas = computed(() => (found.value?.setup ?? []).filter((s) => !lines(setup.value).includes(s)))
const fileIdeas = computed(() => (found.value?.env_files ?? []).filter((f) => !lines(envFiles.value).includes(f)))
const commandIdeas = computed(() => (found.value?.commands ?? []).filter((c) => !commands.value.some((o) => o.command.trim() === c.command)))
function addSetup(s: string): void {
  setup.value = [...lines(setup.value), s].join('\n')
  update({ setup_script: setup.value })
}
function addFile(f: string): void {
  envFiles.value = [...lines(envFiles.value), f].join('\n')
  update({ env_files: lines(envFiles.value) })
}
function addCommand(c: RunCommand): void {
  commands.value.push({ ...c })
  saveCommands()
}

watch(
  () => project.value?.id,
  () => {
    const p = project.value
    if (!p) return
    name.value = p.name
    branch.value = p.default_branch
    root.value = p.worktree_root
    setup.value = p.setup_script
    envFiles.value = p.env_files.join('\n')
    commands.value = p.run_commands.map((c) => ({ ...c }))
    error.value = ''
    void loadSuggestions()
  },
  { immediate: true },
)

function update(patch: Record<string, unknown>, id = project.value?.id, to = host.value): void {
  if (!id || !to) return
  error.value = ''
  to.client.call('project.update', { id, ...patch }).catch((e: Error) => (error.value = e.message))
}
const colour = useColourDraft(() => {
  const p = project.value
  const to = host.value
  return p && { id: p.id, colour: p.colour, save: (c: string) => update({ colour: c }, p.id, to) }
})
function saveCommands(): void {
  update({ run_commands: commands.value.filter((c) => c.command.trim()) })
}
function removeCommand(i: number): void {
  commands.value.splice(i, 1)
  saveCommands()
}

const AREA = `${TEXT} font-mono text-[13px]`
const IDEA = 'inline-flex h-7 items-center gap-1 rounded-lg bg-secondary px-2 font-mono text-[12px] text-foreground hover:bg-accent'
</script>

<template>
  <div v-if="project && host">
    <div :class="LIST">
      <SettingsRow label="Name">
        <input v-model="name" :class="FIELD" aria-label="Project name" data-testid="project-name" @change="name.trim() && update({ name })" />
      </SettingsRow>
      <SettingsRow label="Folder">
        <span class="selectable truncate text-[13px] text-muted-foreground" data-testid="project-path" :title="project.path">{{ project.path }}</span>
      </SettingsRow>
      <SettingsRow label="Colour">
        <ColourSwatches :model-value="colour.draft.value" @update:model-value="colour.set" />
      </SettingsRow>
      <SettingsRow label="Icon">
        <div class="flex flex-wrap gap-1 @[500px]:justify-end" role="radiogroup" aria-label="Icon">
          <button
            v-for="(icon, key) in PROJECT_ICONS" :key="key" type="button" role="radio" :aria-checked="project.icon === key" :aria-label="String(key)" :data-icon="key"
            class="grid size-8 place-items-center rounded-lg" :class="project.icon === key ? 'bg-accent text-foreground' : 'text-muted-foreground hover:bg-secondary'" @click="update({ icon: key })">
            <component :is="icon" :size="16" :stroke-width="1.75" />
          </button>
        </div>
      </SettingsRow>
      <SettingsRow label="Default branch" hint="New work starts from here.">
        <div class="flex w-full max-w-[260px] @[500px]:ml-auto">
          <PickField v-model="branch" :options="branches.map((b) => ({ value: b }))" label="Default branch" testid="project-branch" @change="(b) => update({ default_branch: b })" />
        </div>
      </SettingsRow>
      <SettingsRow label="Worktree folder" hint="Where workers get their copy of the code.">
        <input v-model="root" :class="FIELD" placeholder=".bosun/worktrees in the project" aria-label="Worktree folder" data-testid="project-worktree-root" @change="update({ worktree_root: root })" />
      </SettingsRow>
      <SettingsRow label="Setup script" hint="Runs in every new worktree before its agent starts." stacked>
        <textarea v-model="setup" rows="3" :class="AREA" placeholder="pnpm install" aria-label="Setup script" data-testid="project-setup" @change="update({ setup_script: setup })" />
        <div v-if="setupIdeas.length" class="flex flex-wrap items-center gap-1.5" data-testid="project-setup-ideas">
          <span class="text-[13px] text-muted-foreground">From this repo:</span>
          <button v-for="s in setupIdeas" :key="s" type="button" :class="IDEA" data-testid="setup-idea" @click="addSetup(s)"><Plus :size="12" />{{ s }}</button>
        </div>
      </SettingsRow>
      <SettingsRow label="Files to copy" hint="Files git does not track that every worktree needs, one per line." stacked>
        <textarea v-model="envFiles" rows="2" :class="AREA" placeholder=".env" aria-label="Files to copy" data-testid="project-env-files" @change="update({ env_files: envFiles.split('\n') })" />
        <div v-if="fileIdeas.length" class="flex flex-wrap items-center gap-1.5" data-testid="project-file-ideas">
          <span class="text-[13px] text-muted-foreground">Found here:</span>
          <button v-for="f in fileIdeas" :key="f" type="button" :class="IDEA" data-testid="file-idea" @click="addFile(f)"><Plus :size="12" />{{ f }}</button>
        </div>
      </SettingsRow>
      <SettingsRow label="Run commands" hint="Things you start for this project, like a dev server." stacked>
        <div v-for="(c, i) in commands" :key="i" class="flex items-center gap-2" data-testid="run-command">
          <input v-model="c.name" placeholder="Name" aria-label="Command name" data-testid="run-command-name" :class="FIELD" class="!w-[120px] shrink-0" @change="saveCommands" />
          <input v-model="c.command" placeholder="Command" aria-label="Command" data-testid="run-command-command" class="selectable h-8 min-w-0 flex-1 rounded-lg border border-input bg-transparent px-2.5 font-mono text-[13px] outline-none placeholder:text-faint-foreground focus:border-ring" @change="saveCommands" />
          <button type="button" :class="ICON" aria-label="Remove command" @click="removeCommand(i)"><X :size="14" /></button>
        </div>
        <div v-if="commandIdeas.length" class="flex flex-wrap items-center gap-1.5" data-testid="project-command-ideas">
          <span class="text-[13px] text-muted-foreground">From this repo:</span>
          <button v-for="c in commandIdeas" :key="c.command" type="button" :class="IDEA" :title="c.command" data-testid="command-idea" @click="addCommand(c)"><Plus :size="12" />{{ c.name }}</button>
        </div>
        <UiButton size="sm" variant="ghost" class="self-start" data-testid="run-command-add" @click="commands.push({ name: '', command: '' })"><Plus :size="14" />Add your own</UiButton>
      </SettingsRow>
      <SettingsRow label="Keep workers inside this project" hint="Off: the manager may start workers in other repos too.">
        <input type="checkbox" class="switch" :checked="project.fence" aria-label="Keep workers inside this project" data-testid="project-fence" @change="update({ fence: ($event.target as HTMLInputElement).checked })" />
      </SettingsRow>
    </div>
    <p v-if="error" class="mt-2 text-[13px] text-destructive" data-testid="project-error">{{ error }}</p>
  </div>
</template>
