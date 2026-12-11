<script setup lang="ts">
// A new bot in two steps: what kind it is, then who it is. Project managers come with a project.
import type { ApprovalMode, BotKind } from '@bosun/client'
import { BOT_COLORS, BotFace, UiButton } from '@bosun/ui'
import { ArrowLeft, Bot, CalendarClock } from 'lucide-vue-next'
import { computed, nextTick, ref, watch } from 'vue'
import { app, createBot } from '../store'
import ModalShell from './ModalShell.vue'
import ModelPicker from './ModelPicker.vue'

const KINDS = [
  { value: 'personal' as BotKind, label: 'Personal', icon: Bot, line: 'A bot of your own for questions, research and errands. You talk, it works.' },
  { value: 'automation' as BotKind, label: 'Automation', icon: CalendarClock, line: 'Works by itself on a schedule or when something happens, in its own computer.' },
]
const TEMPLATES: Record<string, { value: string; label: string; line: string }[]> = {
  personal: [
    { value: 'researcher', label: 'Researcher', line: 'Finds sources, reads them and tells you where each answer came from.' },
    { value: 'assistant', label: 'Assistant', line: 'Tracks what you ask for and reminds you of what is waiting on you.' },
    { value: '', label: 'Blank', line: 'No instructions yet. You tell it its job in chat.' },
  ],
  automation: [
    { value: 'watcher', label: 'Watcher', line: 'Checks something every hour and speaks up only when it changed. Its routine starts paused.' },
    { value: 'daily-report', label: 'Daily report', line: 'Writes a short report every weekday at 09:00. Its routine starts paused.' },
    { value: '', label: 'Blank', line: 'No instructions or routines yet. You set it up in chat.' },
  ],
}
const MODES: { value: ApprovalMode; label: string }[] = [
  { value: 'ask', label: 'Ask' },
  { value: 'auto', label: 'Auto' },
  { value: 'never', label: 'Never ask' },
]

const step = ref<1 | 2>(1)
const kind = ref<BotKind>('personal')
const name = ref('')
const colour = ref<string>(BOT_COLORS[0].hex)
const template = ref('')
const harness = ref('')
const model = ref('')
const account = ref('')
const mode = ref<ApprovalMode>('ask')
const hostKey = ref('local')
const error = ref('')
const busy = ref(false)
const input = ref<HTMLInputElement>()
const host = computed(() => app.hosts.find((h) => h.key === hostKey.value))
const templates = computed(() => TEMPLATES[kind.value] ?? [])
const accounts = computed(() => (harness.value ? (host.value?.accounts.filter((a) => a.harness === harness.value) ?? []) : []))

watch(
  () => app.createOpen,
  (open) => {
    if (!open) return
    step.value = 1
    name.value = ''
    model.value = ''
    account.value = ''
    // Empty means the host's default agent.
    harness.value = ''
    mode.value = 'ask'
    error.value = ''
    hostKey.value = app.sel?.host ?? app.hosts[0]?.key ?? 'local'
    // Start on a colour no bot on this host uses yet.
    const used = new Set(app.hosts.flatMap((h) => h.bots.map((b) => b.colour)))
    colour.value = BOT_COLORS.find((c) => !used.has(c.hex))?.hex ?? BOT_COLORS[0].hex
  },
)
watch(harness, () => (account.value = ''))

async function pick(k: BotKind): Promise<void> {
  kind.value = k
  template.value = TEMPLATES[k][0].value
  step.value = 2
  await nextTick()
  // The name gets the focus, unless the owner is already in another field.
  setTimeout(() => {
    const at = document.activeElement
    if (!(at instanceof HTMLInputElement || at instanceof HTMLSelectElement)) input.value?.focus()
  }, 30)
}

async function create(): Promise<void> {
  if (!name.value.trim() || busy.value) return
  busy.value = true
  try {
    await createBot(hostKey.value, {
      name: name.value,
      colour: colour.value,
      kind: kind.value,
      approval_mode: mode.value,
      hello: true,
      ...(template.value && { template: template.value }),
      ...(harness.value && { harness: harness.value }),
      ...(model.value.trim() && { model: model.value.trim() }),
      ...(account.value && { account: account.value }),
    })
    app.createOpen = false
  } catch (e) {
    error.value = (e as Error).message
  }
  busy.value = false
}

const FIELD = 'selectable h-8 w-full rounded-lg border border-input bg-transparent px-2.5 outline-none placeholder:text-faint-foreground focus:border-ring'
const SEG = 'h-7 flex-1 rounded-md px-2 text-[13px] whitespace-nowrap'
</script>

<template>
  <ModalShell v-model:open="app.createOpen" title="New bot" width="460px" top="9%" max-height="86vh">
    <div v-if="step === 1" class="p-6" data-testid="create-bot-kind">
      <h2 class="text-[17px] leading-6 font-medium">New bot</h2>
      <p class="pb-4 text-muted-foreground">What kind of bot do you want?</p>
      <div class="flex flex-col gap-2">
        <button
          v-for="k in KINDS" :key="k.value" type="button" :data-kind="k.value"
          class="flex items-start gap-3 rounded-xl border border-border px-4 py-3 text-left hover:border-input hover:bg-secondary" @click="pick(k.value)">
          <component :is="k.icon" :size="18" :stroke-width="1.75" class="mt-0.5 shrink-0 text-muted-foreground" />
          <span class="min-w-0">
            <span class="block font-medium">{{ k.label }}</span>
            <span class="block text-[13px] leading-[18px] text-muted-foreground">{{ k.line }}</span>
          </span>
        </button>
      </div>
      <button type="button" data-testid="open-new-project" class="mt-4 text-[13px] text-muted-foreground hover:text-foreground" @click="((app.createOpen = false), (app.projectOpen = true))">
        Want a bot for a codebase? Add a project
      </button>
    </div>

    <form v-else class="scroll flex max-h-[86vh] flex-col gap-4 p-6" data-testid="create-bot" :data-kind="kind" @submit.prevent="create">
      <div class="flex items-center gap-2">
        <button type="button" class="-ml-1.5 grid size-7 place-items-center rounded-lg text-muted-foreground hover:bg-accent hover:text-foreground" aria-label="Back" data-testid="create-bot-back" @click="step = 1"><ArrowLeft :size="15" /></button>
        <h2 class="font-medium">New {{ kind === 'automation' ? 'automation' : 'personal bot' }}</h2>
      </div>
      <div class="flex items-center gap-4">
        <BotFace :state="name.trim() ? 'listening' : 'idle'" :color="colour" :size="72" data-testid="create-bot-face" />
        <div class="flex min-w-0 flex-1 flex-col gap-2.5">
          <input ref="input" v-model="name" placeholder="Name" aria-label="Bot name" data-testid="bot-name" :class="FIELD" class="!h-9 text-[15px]" />
          <div class="flex gap-1.5" role="radiogroup" aria-label="Colour">
            <button
              v-for="c in BOT_COLORS" :key="c.hex" type="button" role="radio" :aria-checked="colour === c.hex" :aria-label="c.name" :data-colour="c.name"
              class="grid size-7 place-items-center rounded-full border" :class="colour === c.hex ? 'border-foreground' : 'border-transparent'" @click="colour = c.hex">
              <i class="size-4 rounded-full" :style="{ background: c.hex }" />
            </button>
          </div>
        </div>
      </div>

      <div>
        <div class="pb-1.5 text-[13px] text-muted-foreground">Starts as</div>
        <div class="flex rounded-lg bg-secondary p-0.5" role="radiogroup" aria-label="Template">
          <button
            v-for="t in templates" :key="t.value" type="button" role="radio" :aria-checked="template === t.value" :data-template="t.value || 'blank'"
            :class="[SEG, template === t.value ? 'bg-popover text-foreground' : 'text-muted-foreground']" @click="template = t.value">
            {{ t.label }}
          </button>
        </div>
        <p class="pt-1.5 text-[13px] leading-[18px] text-muted-foreground" data-testid="template-line">{{ templates.find((t) => t.value === template)?.line }}</p>
      </div>

      <div class="grid grid-cols-2 gap-x-3 gap-y-3">
        <label class="flex flex-col gap-1.5 text-[13px] text-muted-foreground">
          Agent
          <select v-model="harness" aria-label="Agent" data-testid="create-bot-harness" :class="FIELD" class="text-sm text-foreground">
            <option value="">Default agent</option>
            <option v-for="h in host?.harnesses ?? []" :key="h" :value="h">{{ h }}</option>
          </select>
        </label>
        <label class="flex flex-col gap-1.5 text-[13px] text-muted-foreground">
          Model
          <ModelPicker v-model="model" :host="host" :harness="harness || host?.harnesses[0] || ''" :provider="accounts.find((a) => a.id === account)?.provider" label="Model" testid="create-bot-model" class="text-sm text-foreground" />
        </label>
        <label v-if="accounts.length" class="col-span-2 flex flex-col gap-1.5 text-[13px] text-muted-foreground">
          Account
          <select v-model="account" aria-label="Account" data-testid="create-bot-account" :class="FIELD" class="text-sm text-foreground">
            <option value="">Default</option>
            <option v-for="a in accounts" :key="a.id" :value="a.id">{{ a.name }}</option>
          </select>
        </label>
        <label v-if="app.hosts.length > 1" class="col-span-2 flex flex-col gap-1.5 text-[13px] text-muted-foreground">
          Runs on
          <select v-model="hostKey" aria-label="Host" data-testid="bot-host" :class="FIELD" class="text-sm text-foreground">
            <option v-for="h in app.hosts" :key="h.key" :value="h.key">{{ h.info?.name ?? h.key }}</option>
          </select>
        </label>
      </div>

      <div>
        <div class="pb-1.5 text-[13px] text-muted-foreground">Before it acts</div>
        <div class="flex rounded-lg bg-secondary p-0.5" role="radiogroup" aria-label="Approvals">
          <button
            v-for="m in MODES" :key="m.value" type="button" role="radio" :aria-checked="mode === m.value" :data-mode="m.value"
            :class="[SEG, mode === m.value ? 'bg-popover text-foreground' : 'text-muted-foreground']" @click="mode = m.value">
            {{ m.label }}
          </button>
        </div>
      </div>

      <p v-if="error" class="text-[13px] text-destructive" data-testid="create-bot-error">{{ error }}</p>
      <UiButton variant="primary" size="lg" block type="submit" data-testid="create-bot-submit" :disabled="!name.trim() || busy">Create</UiButton>
    </form>
  </ModalShell>
</template>
