<script setup lang="ts">
// A project's Settings tab: the project itself, then its project manager.
import type { RunCommand } from '@bosun/client'
import { BOT_COLORS, UiButton } from '@bosun/ui'
import { Plus, X } from 'lucide-vue-next'
import { ref, watch } from 'vue'
import { PROJECT_ICONS } from '../lib/icons'
import { app, selectedBot, selectedHost, selectedProject } from '../store'
import BotSettings from './BotSettings.vue'
import SettingsRow from './SettingsRow.vue'
import ViewHeader from './ViewHeader.vue'

const project = selectedProject
const host = selectedHost

const name = ref('')
const branch = ref('')
const root = ref('')
const setup = ref('')
const envFiles = ref('')
const commands = ref<RunCommand[]>([])
const error = ref('')
const confirmDelete = ref(false)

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
    confirmDelete.value = false
  },
  { immediate: true },
)

function update(patch: Record<string, unknown>): void {
  if (!project.value || !host.value) return
  error.value = ''
  host.value.client.call('project.update', { id: project.value.id, ...patch }).catch((e: Error) => (error.value = e.message))
}
function saveCommands(): void {
  update({ run_commands: commands.value.filter((c) => c.command.trim()) })
}
function removeCommand(i: number): void {
  commands.value.splice(i, 1)
  saveCommands()
}

async function remove(): Promise<void> {
  if (!project.value || !host.value) return
  if (!confirmDelete.value) {
    confirmDelete.value = true
    return
  }
  try {
    await host.value.client.call('project.remove', { id: project.value.id })
    app.sel = null
  } catch (e) {
    error.value = (e as Error).message
  }
}

const FIELD = 'selectable h-8 w-full max-w-[280px] rounded-lg border border-input bg-transparent px-2.5 outline-none placeholder:text-faint-foreground focus:border-ring'
const AREA = 'selectable scroll w-full resize-y rounded-lg border border-input bg-transparent px-2.5 py-1.5 font-mono text-[13px] outline-none placeholder:text-faint-foreground focus:border-ring'
</script>

<template>
  <section v-if="project && host && selectedBot" class="flex min-w-0 flex-1 flex-col" data-testid="project-settings">
    <ViewHeader />
    <div class="scroll min-h-0 flex-1">
      <div class="mx-auto w-full max-w-2xl px-6 pt-2 pb-10">
        <h2 class="pb-2 text-[13px] text-muted-foreground">Project</h2>
        <div class="divide-y divide-border rounded-xl border border-border">
          <SettingsRow label="Name">
            <input v-model="name" :class="FIELD" aria-label="Project name" data-testid="project-name" @change="name.trim() && update({ name })" />
          </SettingsRow>
          <SettingsRow label="Folder">
            <span class="selectable truncate text-[13px] text-muted-foreground" data-testid="project-path" :title="project.path">{{ project.path }}</span>
          </SettingsRow>
          <SettingsRow label="Colour">
            <div class="flex gap-1.5" role="radiogroup" aria-label="Colour">
              <button
                v-for="c in BOT_COLORS" :key="c.hex" type="button" role="radio" :aria-checked="project.colour === c.hex" :aria-label="c.name"
                class="grid size-7 place-items-center rounded-full border" :class="project.colour === c.hex ? 'border-foreground' : 'border-transparent'" @click="update({ colour: c.hex })">
                <i class="size-4 rounded-full" :style="{ background: c.hex }" />
              </button>
            </div>
          </SettingsRow>
          <SettingsRow label="Icon">
            <div class="flex flex-wrap justify-end gap-1" role="radiogroup" aria-label="Icon">
              <button
                v-for="(icon, key) in PROJECT_ICONS" :key="key" type="button" role="radio" :aria-checked="project.icon === key" :aria-label="String(key)" :data-icon="key"
                class="grid size-8 place-items-center rounded-lg" :class="project.icon === key ? 'bg-accent text-foreground' : 'text-muted-foreground hover:bg-secondary'" @click="update({ icon: key })">
                <component :is="icon" :size="16" :stroke-width="1.75" />
              </button>
            </div>
          </SettingsRow>
          <SettingsRow label="Default branch" hint="New work starts from here.">
            <input v-model="branch" :class="FIELD" aria-label="Default branch" data-testid="project-branch" @change="update({ default_branch: branch })" />
          </SettingsRow>
          <SettingsRow label="Worktree folder" hint="Where workers get their copy of the code.">
            <input v-model="root" :class="FIELD" placeholder=".bosun/worktrees in the project" aria-label="Worktree folder" data-testid="project-worktree-root" @change="update({ worktree_root: root })" />
          </SettingsRow>
          <SettingsRow label="Setup script" hint="Runs in every new worktree before its agent starts." stacked>
            <textarea v-model="setup" rows="3" :class="AREA" placeholder="pnpm install" aria-label="Setup script" data-testid="project-setup" @change="update({ setup_script: setup })" />
          </SettingsRow>
          <SettingsRow label="Files to copy" hint="Files git does not track that every worktree needs, one per line." stacked>
            <textarea v-model="envFiles" rows="2" :class="AREA" placeholder=".env" aria-label="Files to copy" data-testid="project-env-files" @change="update({ env_files: envFiles.split('\n') })" />
          </SettingsRow>
          <SettingsRow label="Run commands" hint="Things you start for this project, like a dev server." stacked>
            <div v-for="(c, i) in commands" :key="i" class="flex items-center gap-2" data-testid="run-command">
              <input v-model="c.name" placeholder="Name" aria-label="Command name" data-testid="run-command-name" class="selectable h-8 w-[150px] shrink-0 rounded-lg border border-input bg-transparent px-2.5 outline-none placeholder:text-faint-foreground focus:border-ring" @change="saveCommands" />
              <input v-model="c.command" placeholder="Command" aria-label="Command" data-testid="run-command-command" class="selectable h-8 min-w-0 flex-1 rounded-lg border border-input bg-transparent px-2.5 font-mono text-[13px] outline-none placeholder:text-faint-foreground focus:border-ring" @change="saveCommands" />
              <button type="button" class="grid size-7 shrink-0 place-items-center rounded-lg text-muted-foreground hover:bg-accent hover:text-foreground" aria-label="Remove command" @click="removeCommand(i)"><X :size="14" /></button>
            </div>
            <UiButton size="sm" variant="ghost" class="self-start" data-testid="run-command-add" @click="commands.push({ name: '', command: '' })"><Plus :size="14" />Add command</UiButton>
          </SettingsRow>
          <SettingsRow label="Keep workers inside this project" hint="Off: the manager may start workers in other repos too.">
            <input type="checkbox" class="size-4 accent-[var(--foreground)]" :checked="project.fence" aria-label="Keep workers inside this project" data-testid="project-fence" @change="update({ fence: ($event.target as HTMLInputElement).checked })" />
          </SettingsRow>
        </div>
        <p v-if="error" class="mt-2 text-[13px] text-destructive" data-testid="project-error">{{ error }}</p>

        <h2 class="pt-8 pb-2 text-[13px] text-muted-foreground">Project manager</h2>
        <BotSettings :host="host" :bot="selectedBot" />

        <h2 class="pt-8 pb-2 text-[13px] text-muted-foreground">Delete</h2>
        <div class="flex items-center gap-4 rounded-xl border border-border px-4 py-3">
          <p class="min-w-0 flex-1 text-[13px] leading-[18px] text-muted-foreground">
            Deletes the project here and its manager with its chat. The folder and everything in it stay. The manager's memory is saved in <span class="font-mono">.bosun/</span> first.
          </p>
          <UiButton variant="destructive" size="sm" data-testid="project-delete" @click="remove">{{ confirmDelete ? 'Delete project and manager' : 'Delete project' }}</UiButton>
        </div>
      </div>
    </div>
  </section>
</template>
