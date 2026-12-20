<script setup lang="ts">
// The first run, shown while this computer has no agents: what Bosun is, what runs the agents
// (checked, installed and signed in to from here), the first agent, and where it works. Four short
// steps; "Skip" leaves for the plain empty screen at any point. Nothing is made before the last
// step's button.
import type { IsolationSupport, ModelSource, ProjectCheck } from '@bosun/client'
import { BOT_COLORS, BotFace, UiButton } from '@bosun/ui'
import { ArrowLeft, Bot, Check, Cloud, Cpu, FolderGit2, Sparkles } from 'lucide-vue-next'
import { computed, onBeforeUnmount, ref, watch } from 'vue'
import { groupsOf } from '../lib/models'
import { MAIN_BOT, addProject, app, createBot, endFirstRun } from '../store'
import AgentStep from './AgentStep.vue'
import ModelSourcesSettings from './ModelSourcesSettings.vue'
import PickField from './PickField.vue'

const host = computed(() => app.hosts.find((h) => h.local && h.state === 'open') ?? null)
const step = ref<1 | 2 | 3 | 4>(1)
const STEPS = ['Welcome', 'What runs them', 'First agent', 'Where it works']

// ---- step 2: what runs the agents ----
type Route = 'claude' | 'openrouter' | 'local'
const route = ref<Route>('claude')
const ROUTES: { value: Route; title: string; line: string; icon: typeof Bot }[] = [
  { value: 'claude', title: 'Claude Code', line: 'Your Claude subscription (Pro or Max) or Anthropic account.', icon: Sparkles },
  { value: 'openrouter', title: 'OpenRouter', line: 'One sign-in, hundreds of models, pay as you go.', icon: Cloud },
  { value: 'local', title: 'Models on this computer', line: 'Ollama or LM Studio. Free and private; needs a strong machine.', icon: Cpu },
]
const sources = ref<ModelSource[]>([])
async function loadSources(): Promise<void> {
  sources.value = (await host.value?.client.call('source.list').catch(() => null)) ?? []
}
watch(() => [host.value?.key, host.value?.accounts] as const, loadSources, { immediate: true })
let off: (() => void) | undefined
watch(
  host,
  (h) => {
    off?.()
    off = h?.client.on('changed', (topic) => void (topic === 'local_models' && loadSources()))
  },
  { immediate: true },
)
onBeforeUnmount(() => off?.())

const agentOf = (h: string) => host.value?.agents.find((a) => a.harness === h) ?? null
const installed = (h: string): boolean => ['ready', 'signin'].includes(agentOf(h)?.state ?? '')
/** The program that runs the models of OpenRouter or a local server: Claude Code's when it is
 * here (no Claude account needed for that), else Pi. */
const runner = computed(() => (installed('claude') ? 'claude' : agentOf('pi')?.state === 'ready' ? 'pi' : ''))
const source = computed(() => (route.value === 'claude' ? null : (sources.value.find((s) => s.ready && s.kind === route.value) ?? null)))
const harness = computed(() => (route.value === 'claude' ? 'claude' : runner.value))
const routeReady = computed(() => (route.value === 'claude' ? agentOf('claude')?.state === 'ready' : !!runner.value && !!source.value))

// ---- step 3: the first agent ----
const what = ref<'main' | 'project'>('main')
const path = ref('')
const check = ref<ProjectCheck | null>(null)
let timer: ReturnType<typeof setTimeout> | undefined
watch(path, () => {
  clearTimeout(timer)
  check.value = null
  const typed = path.value.trim()
  if (!typed || !host.value) return
  timer = setTimeout(async () => {
    const c = await host.value?.client.call('project.check', { path: typed }).catch(() => null)
    if (c && path.value.trim() === typed) check.value = c
  }, 150)
})
async function browse(): Promise<void> {
  const picked = await window.bosunShell.pickFolder()
  if (picked) path.value = picked
}
const folderNote = computed(() => {
  const c = check.value
  if (!c) return ''
  if (!c.exists) return 'There is no folder there.'
  if (c.taken) return 'That folder is a project already.'
  return c.is_git ? `${c.name}: a git repo.` : `${c.name}: not a git repo yet. Bosun starts one there.`
})
const folderOk = computed(() => !!check.value?.exists && !check.value.taken)

// OpenRouter and local servers have no model of their own: one is picked here.
const model = ref('')
const models = computed(() => (source.value && harness.value ? (groupsOf(host.value, harness.value)?.find((g) => g.source === source.value?.id)?.models ?? []) : []))
const modelOptions = computed(() => models.value.map((m) => ({ value: m.id, note: m.name && m.name !== m.id ? m.name : m.note })))
watch(
  models,
  (list) => {
    if (!list.some((m) => m.id === model.value)) model.value = (list.find((m) => m.default) ?? list[0])?.id ?? ''
  },
  { immediate: true },
)
const agentReady = computed(() => (what.value === 'main' || folderOk.value) && (route.value === 'claude' || !!model.value.trim()))

// ---- step 4: where it works ----
type Level = '' | 'sandboxed' | 'vm'
const level = ref<Level>('')
const LEVELS: { value: Level; title: string; line: string }[] = [
  { value: '', title: 'On this computer', line: 'Works like any app you run: it can use everything you can. Best for your own projects.' },
  { value: 'sandboxed', title: 'In a sandbox', line: 'Works in its own folders. Your other files, passwords and keys are out of reach.' },
  { value: 'vm', title: 'In its own computer', line: 'A small separate computer just for this agent. The safest choice.' },
]
const support = ref<IsolationSupport | null>(null)
watch(host, async (h) => (support.value = (await h?.client.call('host.isolation').catch(() => null)) ?? null), { immediate: true })
const why = (l: Level): string | null => (l === 'sandboxed' ? (support.value?.sandboxed ?? null) : l === 'vm' ? (support.value?.vm ?? null) : null)

// ---- the end ----
const busy = ref(false)
const error = ref('')
async function finish(): Promise<void> {
  const h = host.value
  if (!h || busy.value) return
  busy.value = true
  error.value = ''
  const run = {
    harness: harness.value || undefined,
    ...(source.value && { model: model.value.trim() }),
    ...(level.value && { isolation: level.value }),
  }
  try {
    if (what.value === 'main') await createBot(h.key, { ...MAIN_BOT, kind: 'main', hello: true, ...run, ...(source.value && { source: source.value.id }) })
    else {
      const c = check.value!
      const used = new Set(h.bots.map((b) => b.colour))
      await addProject(h.key, {
        path: c.path, name: c.name, colour: BOT_COLORS.find((x) => !used.has(x.hex))?.hex ?? BOT_COLORS[0].hex, icon: 'folder-git-2',
        approval_mode: 'ask', init_git: !c.is_git, ...run, ...(source.value && { account: source.value.id }),
      })
    }
    endFirstRun()
  } catch (e) {
    error.value = (e as Error).message
  }
  busy.value = false
}

const canGo = computed(() => (step.value === 2 ? routeReady.value : step.value === 3 ? agentReady.value : true))
function go(): void {
  if (step.value === 4) void finish()
  else if (canGo.value) step.value = (step.value + 1) as 2 | 3 | 4
}

const CARD = 'flex w-full items-start gap-3 rounded-xl border px-4 py-3 text-left transition-colors'
const cardOf = (on: boolean, disabled = false): string => `${CARD} ${on ? 'border-ring bg-accent' : 'border-border'} ${disabled ? 'opacity-60' : on ? '' : 'hover:bg-accent/50'}`
const DOT = 'mt-0.5 grid size-4 shrink-0 place-items-center rounded-full border'
const dotOf = (on: boolean): string => `${DOT} ${on ? 'border-primary bg-primary text-primary-foreground' : 'border-input'}`
const FIELD = 'selectable h-8 min-w-0 flex-1 rounded-lg border border-input bg-transparent px-2.5 outline-none placeholder:text-faint-foreground focus:border-ring'
</script>

<template>
  <main class="drag flex flex-1 flex-col items-center overflow-y-auto" data-testid="first-run" :data-step="step">
    <div class="no-drag my-auto w-full max-w-[560px] px-6 py-10">
      <!-- 1: what Bosun is -->
      <section v-if="step === 1" class="flex flex-col items-center text-center" data-testid="first-run-welcome">
        <BotFace state="idle" :size="88" />
        <h1 class="mt-6 flex items-center gap-2 text-[22px] leading-7 font-semibold">Welcome to Bosun<span class="rounded-md border border-border px-1.5 py-0.5 text-[11px] leading-4 font-medium text-muted-foreground" data-testid="first-run-beta">Beta</span></h1>
        <p class="mt-1 text-muted-foreground">AI agents that work on your own computers, and one app to run them.</p>
        <ul class="mt-7 flex w-full flex-col gap-4 text-left">
          <li class="flex gap-3">
            <Bot :size="18" class="mt-0.5 shrink-0 text-muted-foreground" />
            <span><span class="font-medium">Agents.</span> <span class="text-muted-foreground">Each is a chat with an assistant that can do the work itself: read files, run commands, use the web. It asks before anything risky.</span></span>
          </li>
          <li class="flex gap-3">
            <FolderGit2 :size="18" class="mt-0.5 shrink-0 text-muted-foreground" />
            <span><span class="font-medium">Projects.</span> <span class="text-muted-foreground">A folder with your code. It gets a project manager that plans the work and hands it to workers, each on its own branch.</span></span>
          </li>
          <li class="flex gap-3">
            <Sparkles :size="18" class="mt-0.5 shrink-0 text-muted-foreground" />
            <span><span class="font-medium">{{ MAIN_BOT.name }}, the main agent.</span> <span class="text-muted-foreground">One agent that sets up and looks after the others. Tell it what you want and it makes the agents for it.</span></span>
          </li>
        </ul>
        <p class="mt-7 w-full text-left text-[12px] leading-[17px] text-muted-foreground" data-testid="first-run-privacy">
          Your agents, chats and files stay on your own computers. Once a day Bosun counts this install on its site: a random id, the version and the system, nothing else. Settings › General turns that off.
        </p>
      </section>

      <!-- 2: what runs the agents -->
      <section v-else-if="step === 2" data-testid="first-run-route">
        <h1 class="text-[19px] leading-6 font-semibold">What should run your agents?</h1>
        <p class="mt-1 text-muted-foreground">Pick one to start with. The others can be added later in Settings.</p>
        <div class="mt-5 flex flex-col gap-2" role="radiogroup" aria-label="What runs your agents">
          <div v-for="r in ROUTES" :key="r.value" :class="cardOf(route === r.value)" data-testid="first-run-route-card" :data-route="r.value" :data-picked="route === r.value">
            <button type="button" role="radio" :aria-checked="route === r.value" :aria-label="r.title" class="flex min-w-0 flex-1 items-start gap-3 text-left" @click="route = r.value">
              <span :class="dotOf(route === r.value)"><Check v-if="route === r.value" :size="11" :stroke-width="3" /></span>
              <span class="min-w-0 flex-1">
                <span class="flex items-center gap-1.5 font-medium"><component :is="r.icon" :size="15" class="text-muted-foreground" />{{ r.title }}</span>
                <span class="block text-[13px] leading-[18px] text-muted-foreground">{{ r.line }}</span>
              </span>
            </button>
          </div>
        </div>
        <div v-if="host" class="mt-4 rounded-xl border border-border px-4 py-3" data-testid="first-run-setup">
          <template v-if="route === 'claude'">
            <p class="font-medium">Claude Code on this computer</p>
            <AgentStep :host="host" harness="claude" />
          </template>
          <template v-else>
            <template v-if="!runner">
              <p class="font-medium">First, the program that runs the models</p>
              <p class="text-[13px] leading-[18px] text-muted-foreground">These models run through Claude Code's program. It needs no Claude account for this.</p>
              <AgentStep :host="host" harness="claude" />
            </template>
            <ModelSourcesSettings v-else :host="host" :part="route === 'local' ? 'local' : 'remote'" />
            <p v-if="runner && source" class="mt-2 flex items-center gap-1.5 text-[13px] text-success" data-testid="first-run-source-ready"><Check :size="14" />{{ source.name }} is ready.</p>
          </template>
        </div>
      </section>

      <!-- 3: the first agent -->
      <section v-else-if="step === 3" data-testid="first-run-agent">
        <h1 class="text-[19px] leading-6 font-semibold">Your first agent</h1>
        <p class="mt-1 text-muted-foreground">You can make as many as you like later.</p>
        <div class="mt-5 flex flex-col gap-2" role="radiogroup" aria-label="Your first agent">
          <button type="button" role="radio" :aria-checked="what === 'main'" :class="cardOf(what === 'main')" data-testid="first-run-main" @click="what = 'main'">
            <span :class="dotOf(what === 'main')"><Check v-if="what === 'main'" :size="11" :stroke-width="3" /></span>
            <span class="min-w-0 flex-1">
              <span class="block font-medium">{{ MAIN_BOT.name }}, the main agent</span>
              <span class="block text-[13px] leading-[18px] text-muted-foreground">Start here if you are not sure. Tell it what you want to get done and it sets up the rest.</span>
            </span>
          </button>
          <button type="button" role="radio" :aria-checked="what === 'project'" :class="cardOf(what === 'project')" data-testid="first-run-project" @click="what = 'project'">
            <span :class="dotOf(what === 'project')"><Check v-if="what === 'project'" :size="11" :stroke-width="3" /></span>
            <span class="min-w-0 flex-1">
              <span class="block font-medium">A project</span>
              <span class="block text-[13px] leading-[18px] text-muted-foreground">A folder with your code. Its project manager comes with it.</span>
            </span>
          </button>
        </div>
        <div v-if="what === 'project'" class="mt-3">
          <div class="flex items-center gap-2">
            <input v-model="path" :class="FIELD" placeholder="~/code/my-project" aria-label="The project's folder" data-testid="first-run-path" />
            <UiButton size="sm" data-testid="first-run-browse" @click="browse">Browse…</UiButton>
          </div>
          <p v-if="folderNote" class="mt-1 text-[13px] leading-[18px]" :class="folderOk ? 'text-muted-foreground' : 'text-warning'" data-testid="first-run-folder-note">{{ folderNote }}</p>
        </div>
        <div v-if="source" class="mt-3 flex items-center gap-3">
          <span class="w-[92px] shrink-0 text-[13px] text-muted-foreground">Model</span>
          <PickField v-model="model" :options="modelOptions" label="Model" placeholder="A model's name" testid="first-run-model" mono class="min-w-0 flex-1" />
        </div>
      </section>

      <!-- 4: where it works -->
      <section v-else data-testid="first-run-where">
        <h1 class="text-[19px] leading-6 font-semibold">Where should it work?</h1>
        <p class="mt-1 text-muted-foreground">This can be changed any time in the agent's settings.</p>
        <div class="mt-5 flex flex-col gap-2" role="radiogroup" aria-label="Where it works">
          <button
            v-for="l in LEVELS" :key="l.value" type="button" role="radio" :aria-checked="level === l.value" :aria-disabled="!!why(l.value)" :class="cardOf(level === l.value, !!why(l.value))"
            data-testid="first-run-level" :data-level="l.value || 'host'" @click="!why(l.value) && (level = l.value)">
            <span :class="dotOf(level === l.value)"><Check v-if="level === l.value" :size="11" :stroke-width="3" /></span>
            <span class="min-w-0 flex-1">
              <span class="block font-medium">{{ l.title }}</span>
              <span class="block text-[13px] leading-[18px] text-muted-foreground">{{ l.line }}</span>
              <span v-if="why(l.value)" class="mt-0.5 block text-[13px] leading-[18px] text-warning" data-testid="first-run-level-why">Not on this computer yet: {{ why(l.value) }}</span>
            </span>
          </button>
        </div>
        <p class="mt-3 text-[13px] leading-[18px] text-muted-foreground" data-testid="first-run-server">
          Agents can also live on a server: another machine that stays on, so they keep working when this one sleeps. Add one later in Settings, Machines.
        </p>
        <p v-if="error" class="mt-3 text-[13px] text-destructive" role="alert" data-testid="first-run-error">{{ error }}</p>
      </section>

      <footer class="mt-8 flex items-center gap-3">
        <UiButton v-if="step > 1" variant="ghost" data-testid="first-run-back" @click="step = (step - 1) as 1 | 2 | 3"><ArrowLeft :size="14" />Back</UiButton>
        <button v-else type="button" class="text-[13px] text-muted-foreground hover:text-foreground" data-testid="first-run-skip" @click="endFirstRun()">Skip setup</button>
        <ol class="mx-auto flex items-center gap-1.5" :aria-label="`Step ${step} of 4: ${STEPS[step - 1]}`">
          <li v-for="n in 4" :key="n" class="size-1.5 rounded-full" :class="n === step ? 'bg-foreground' : 'bg-border'" />
        </ol>
        <button v-if="step > 1" type="button" class="text-[13px] text-muted-foreground hover:text-foreground" data-testid="first-run-skip" @click="endFirstRun()">Skip</button>
        <UiButton variant="primary" size="lg" :disabled="!canGo || busy || !host" data-testid="first-run-next" @click="go">
          {{ step === 1 ? 'Set up' : step === 4 ? (what === 'main' ? `Start with ${MAIN_BOT.name}` : 'Add the project') : 'Continue' }}
        </UiButton>
      </footer>
    </div>
  </main>
</template>
