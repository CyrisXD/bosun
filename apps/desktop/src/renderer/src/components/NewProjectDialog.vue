<script setup lang="ts">
// A new project: a folder with a git repo. Its project manager is made with it.
import type { ApprovalMode, ProjectCheck, RepoChoice } from '@bosun/client'
import { BOT_COLORS, BotFace, ColourSwatches, UiButton } from '@bosun/ui'
import { computed, ref, watch } from 'vue'
import { PROJECT_ICONS } from '../lib/icons'
import { addProject, app } from '../store'
import ModalShell from './ModalShell.vue'
import ModelPicker from './ModelPicker.vue'
import PickField from './PickField.vue'

const path = ref('')
const name = ref('')
const named = ref(false)
const colour = ref<string>(BOT_COLORS[0].hex)
const icon = ref('folder-git-2')
const harness = ref('')
const model = ref('')
const mode = ref<ApprovalMode>('ask')
const initGit = ref(false)
const hostKey = ref('local')
const check = ref<ProjectCheck | null>(null)
const error = ref('')
const busy = ref(false)
const input = ref<HTMLElement>()
/** Git repos on the host that are not projects yet, newest first. */
const repos = ref<RepoChoice[]>([])
const repoOptions = computed(() => repos.value.map((r) => ({ value: r.path, label: r.name, note: r.short })))
async function loadRepos(): Promise<void> {
  repos.value = []
  repos.value = (await host.value?.client.call('suggest.repos').catch(() => null)) ?? []
}

const host = computed(() => app.hosts.find((h) => h.key === hostKey.value))
const MODES: { value: ApprovalMode; label: string }[] = [
  { value: 'ask', label: 'Ask' },
  { value: 'auto', label: 'Auto' },
  { value: 'never', label: 'Never ask' },
]

watch(
  () => app.projectOpen,
  (open) => {
    if (!open) return
    path.value = ''
    name.value = ''
    named.value = false
    icon.value = 'folder-git-2'
    model.value = ''
    mode.value = 'ask'
    initGit.value = false
    check.value = null
    error.value = ''
    busy.value = false
    hostKey.value = app.sel?.host ?? app.hosts[0]?.key ?? 'local'
    harness.value = ''
    // Start on a colour nothing on this host uses yet.
    const used = new Set(app.hosts.flatMap((h) => h.bots.map((b) => b.colour)))
    colour.value = BOT_COLORS.find((c) => !used.has(c.hex))?.hex ?? BOT_COLORS[0].hex
    void loadRepos()
    setTimeout(() => input.value?.querySelector('input')?.focus(), 30)
  },
)
watch(hostKey, () => {
  harness.value = ''
  if (app.projectOpen) void loadRepos()
})

// Look at the folder as it is typed: is it there, is it a git repo, is it taken?
let timer: ReturnType<typeof setTimeout> | undefined
watch([path, hostKey], () => {
  clearTimeout(timer)
  check.value = null
  error.value = ''
  const typed = path.value.trim()
  if (!typed || !host.value) return
  timer = setTimeout(async () => {
    const c = await host.value?.client.call('project.check', { path: typed }).catch(() => null)
    if (!c || path.value.trim() !== typed) return
    check.value = c
    if (!named.value) name.value = c.name
  }, 150)
})

async function pick(): Promise<void> {
  const picked = await window.bosunShell.pickFolder()
  if (picked) path.value = picked
}

const problem = computed(() => {
  const c = check.value
  if (!c) return ''
  if (!c.exists) return 'There is no folder there.'
  if (c.taken) return 'That folder is a project already.'
  return ''
})
const ready = computed(() => !!check.value?.exists && !check.value.taken && (check.value.is_git || initGit.value) && !!name.value.trim() && !busy.value)

async function create(): Promise<void> {
  if (!ready.value || !check.value) return
  busy.value = true
  try {
    await addProject(hostKey.value, {
      path: check.value.path, name: name.value.trim(), colour: colour.value, icon: icon.value,
      harness: harness.value || undefined, model: model.value.trim() || undefined, approval_mode: mode.value, init_git: initGit.value,
    })
    app.projectOpen = false
  } catch (e) {
    error.value = (e as Error).message
  }
  busy.value = false
}

const FIELD = 'selectable h-8 min-w-0 flex-1 rounded-lg border border-input bg-transparent px-2.5 outline-none placeholder:text-faint-foreground focus:border-ring'
const LABEL = 'w-[92px] shrink-0 text-[13px] text-muted-foreground'
</script>

<template>
  <ModalShell v-model:open="app.projectOpen" title="New project" width="480px" top="9%" max-height="86vh">
    <form class="scroll flex max-h-[86vh] flex-col gap-3 p-6" data-testid="new-project-dialog" @submit.prevent="create">
      <div class="flex items-center gap-3 pb-1">
        <BotFace :state="ready ? 'listening' : 'idle'" :color="colour" :size="48" data-testid="new-project-face" />
        <div class="min-w-0">
          <h2 class="text-[17px] leading-6 font-medium">New project</h2>
          <p class="text-[13px] leading-[18px] text-muted-foreground">A folder with a git repo. Its project manager and workers can read, edit and run files there.</p>
        </div>
      </div>
      <select v-if="app.hosts.length > 1" v-model="hostKey" aria-label="Host" data-testid="project-host" class="h-8 w-full rounded-lg border border-input bg-transparent px-2 outline-none">
        <option v-for="h in app.hosts" :key="h.key" :value="h.key">On {{ h.info?.name ?? h.key }}</option>
      </select>
      <div class="flex items-center gap-2">
        <span :class="LABEL">Folder</span>
        <div ref="input" class="flex min-w-0 flex-1">
          <PickField
            v-model="path" :options="repoOptions" label="Project folder" testid="new-project-path"
            :placeholder="repos.length ? 'Pick a git repo, or type a folder' : host?.local ? '~/code/my-app' : `Folder on ${host?.info?.name ?? 'the host'}`"
            empty="No git repos found in the usual code folders." />
        </div>
        <UiButton v-if="host?.local" size="md" data-testid="new-project-pick" @click="pick">Choose</UiButton>
      </div>
      <p v-if="problem" class="pl-[100px] text-[13px] text-destructive" data-testid="new-project-problem">{{ problem }}</p>
      <label v-else-if="check && !check.is_git" class="flex items-center gap-2 pl-[100px] text-[13px] text-muted-foreground">
        <input v-model="initGit" type="checkbox" class="size-4 accent-[var(--foreground)]" data-testid="new-project-init-git" />
        Not a git repo yet. Start one here (git init).
      </label>
      <div class="flex items-center gap-2">
        <span :class="LABEL">Name</span>
        <input v-model="name" :class="FIELD" aria-label="Project name" data-testid="new-project-name" @input="named = true" />
      </div>
      <div class="flex items-center gap-2">
        <span :class="LABEL">Colour</span>
        <ColourSwatches v-model="colour" />
      </div>
      <div class="flex items-start gap-2">
        <span :class="LABEL" class="pt-1.5">Icon</span>
        <div class="flex flex-wrap gap-1" role="radiogroup" aria-label="Icon">
          <button
            v-for="(component, key) in PROJECT_ICONS" :key="key" type="button" role="radio" :aria-checked="icon === key" :aria-label="String(key)" :data-icon="key"
            class="grid size-8 place-items-center rounded-lg" :class="icon === key ? 'bg-accent text-foreground' : 'text-muted-foreground hover:bg-secondary'" @click="icon = String(key)">
            <component :is="component" :size="16" :stroke-width="1.75" />
          </button>
        </div>
      </div>
      <div class="flex items-center gap-2">
        <span :class="LABEL">Manager</span>
        <select v-model="harness" :class="FIELD" aria-label="Project manager's harness" data-testid="new-project-harness">
          <option value="">Default harness</option>
          <option v-for="h in host?.harnesses ?? []" :key="h" :value="h">{{ h }}</option>
        </select>
        <ModelPicker v-model="model" :host="host" :harness="harness || host?.harnesses[0] || ''" placeholder="Default model" label="Model" testid="new-project-model" />
      </div>
      <div class="flex items-center gap-2">
        <span :class="LABEL">Approvals</span>
        <div class="flex rounded-lg bg-secondary p-0.5" role="radiogroup" aria-label="Approvals">
          <button
            v-for="m in MODES" :key="m.value" type="button" role="radio" :aria-checked="mode === m.value" :data-mode="m.value"
            class="h-7 rounded-md px-3 text-[13px]" :class="mode === m.value ? 'bg-popover text-foreground' : 'text-muted-foreground'" @click="mode = m.value">
            {{ m.label }}
          </button>
        </div>
      </div>
      <p v-if="error" class="text-[13px] text-destructive" data-testid="new-project-error">{{ error }}</p>
      <UiButton class="mt-2" variant="primary" size="lg" block type="submit" data-testid="new-project-submit" :disabled="!ready">Create project</UiButton>
    </form>
  </ModalShell>
</template>
