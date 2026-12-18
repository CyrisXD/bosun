<script setup lang="ts">
// Make or change a routine: what to do, what starts it, and how it may act.
import type { ApprovalMode, CronPreview, Routine, Trigger } from '@bosun/client'
import { UiButton } from '@bosun/ui'
import { ref, watch } from 'vue'
import { AREA, FIELD, LIST, WIDE } from '../../lib/botEdit'
import { fullTime } from '@bosun/ui/lib/time'
import type { HostConn } from '../../store'
import PickField from '../PickField.vue'
import SettingsRow from '../SettingsRow.vue'

const props = defineProps<{ host: HostConn; botId: string; routine: Routine | null }>()
const emit = defineEmits<{ done: [] }>()
const call = props.host.client.call.bind(props.host.client)

type Kind = 'cron' | 'at' | 'webhook' | 'github' | 'watch'
const KINDS: { value: Kind; label: string }[] = [
  { value: 'cron', label: 'On a schedule' },
  { value: 'at', label: 'Once, at a time' },
  { value: 'webhook', label: 'When a webhook is called' },
  { value: 'github', label: 'On a GitHub event' },
  { value: 'watch', label: 'When a file or command output changes' },
]
const PRESETS = [
  { label: 'Every hour', expr: '0 * * * *' },
  { label: 'Every day at 09:00', expr: '0 9 * * *' },
  { label: 'Weekdays at 09:00', expr: '0 9 * * 1-5' },
  { label: 'Every Monday at 09:00', expr: '0 9 * * 1' },
]
const EVENTS = [
  { value: 'pr_opened', label: 'Pull request opened' },
  { value: 'pr_merged', label: 'Pull request merged' },
  { value: 'ci_passed', label: 'Checks passed' },
  { value: 'ci_failed', label: 'Checks failed' },
  { value: 'issue_opened', label: 'Issue opened' },
]

const first = props.routine?.triggers[0]
/** Triggers the form does not show (a bot can give a routine several). They are kept. */
const rest = props.routine?.triggers.slice(1) ?? []
const name = ref(props.routine?.name ?? '')
const prompt = ref(props.routine?.prompt ?? '')
const kind = ref<Kind>(first?.type === 'deadline' ? 'at' : (first?.type ?? 'cron'))
const expr = ref(first?.type === 'cron' ? first.expr : '0 9 * * 1-5')
const at = ref(localInput(first?.type === 'at' || first?.type === 'deadline' ? first.at : Date.now() + 3_600_000))
const repo = ref(first?.type === 'github' ? first.repo : '')
const events = ref<string[]>(first?.type === 'github' ? [...first.events] : ['pr_opened'])
const watchKind = ref<'file' | 'command'>(first?.type === 'watch' && first.command ? 'command' : 'file')
const watchTarget = ref(first?.type === 'watch' ? (first.command ?? first.file ?? '') : '')
const every = ref(first?.type === 'watch' ? first.every_secs : 60)
/** GitHub repositories to pick from: the projects' own and the owner's (`gh repo list`). */
const repos = ref<string[]>([])
watch(kind, async (k) => {
  if (k === 'github' && !repos.value.length) repos.value = await call('suggest.github').catch(() => [])
}, { immediate: true })
async function chooseFile(): Promise<void> {
  const [picked] = await window.bosunShell.pickFiles()
  if (picked) watchTarget.value = picked.path
}
const filters = ref(props.routine?.filters.join(', ') ?? '')
const mode = ref<ApprovalMode | ''>(props.routine?.approval_mode ?? '')
const inChat = ref(props.routine?.in_chat ?? true)
const preview = ref<CronPreview | null>(null)
const error = ref('')
const saving = ref(false)

/** A time as `<input type="datetime-local">` wants it, in this computer's timezone. */
function localInput(ms: number): string {
  const d = new Date(ms - new Date(ms).getTimezoneOffset() * 60_000)
  return d.toISOString().slice(0, 16)
}

let asked = 0
watch(
  [expr, kind],
  async () => {
    if (kind.value !== 'cron') return
    const mine = ++asked
    const p = await call('routine.preview', { expr: expr.value.trim(), timezone: props.routine?.timezone }).catch(() => null)
    if (mine === asked) preview.value = p
  },
  { immediate: true },
)

function trigger(): Trigger {
  switch (kind.value) {
    case 'cron':
      return { type: 'cron', expr: expr.value.trim() }
    case 'at':
      return { type: 'at', at: new Date(at.value).getTime() }
    case 'webhook':
      return { type: 'webhook', secret: first?.type === 'webhook' ? first.secret : '' }
    case 'github':
      return { type: 'github', repo: repo.value.trim(), events: events.value }
    case 'watch':
      return {
        type: 'watch',
        command: watchKind.value === 'command' ? watchTarget.value.trim() : null,
        file: watchKind.value === 'file' ? watchTarget.value.trim() : null,
        every_secs: Math.max(5, Math.round(every.value) || 60),
      }
  }
}

async function save(): Promise<void> {
  error.value = ''
  if (kind.value === 'at' && Number.isNaN(new Date(at.value).getTime())) {
    error.value = 'Pick a date and time.'
    return
  }
  saving.value = true
  const body = {
    name: name.value.trim(),
    prompt: prompt.value.trim(),
    triggers: [trigger(), ...rest],
    filters: filters.value.split(',').map((f) => f.trim()).filter(Boolean),
    in_chat: inChat.value,
  }
  try {
    if (props.routine) await call('routine.update', { id: props.routine.id, ...body, approval_mode: mode.value || null })
    else await call('routine.create', { bot_id: props.botId, ...body, ...(mode.value ? { approval_mode: mode.value } : {}) })
    props.host.routines = await call('routine.list', {})
    emit('done')
  } catch (e) {
    error.value = (e as Error).message
  }
  saving.value = false
}
</script>

<template>
  <form data-testid="routine-form" @submit.prevent="save">
    <div :class="LIST">
      <SettingsRow label="Name">
        <input v-model="name" :class="FIELD" placeholder="Morning report" aria-label="Routine name" data-testid="routine-name" />
      </SettingsRow>
      <SettingsRow label="What to do" hint="The agent gets this as its task each time the routine starts." stacked>
        <textarea v-model="prompt" rows="4" :class="AREA" placeholder="Check the build and tell me only if it is red." aria-label="What to do" data-testid="routine-prompt" />
      </SettingsRow>
      <SettingsRow label="Starts">
        <select v-model="kind" :class="FIELD" aria-label="What starts it" data-testid="routine-trigger">
          <option v-for="k in KINDS" :key="k.value" :value="k.value">{{ k.label }}</option>
        </select>
      </SettingsRow>

      <SettingsRow v-if="kind === 'cron'" label="Schedule" hint="Five fields: minute, hour, day of month, month, day of week." stacked>
        <input v-model="expr" :class="FIELD" class="!w-[170px] font-mono text-[13px]" aria-label="Cron expression" data-testid="routine-cron" spellcheck="false" />
        <div class="-ml-2 flex flex-wrap items-center gap-x-0.5">
          <button v-for="p in PRESETS" :key="p.expr" type="button" class="h-7 rounded-lg px-2 text-[13px]" :class="expr.trim() === p.expr ? 'bg-secondary text-foreground' : 'text-muted-foreground hover:text-foreground'" @click="expr = p.expr">{{ p.label }}</button>
        </div>
        <div v-if="preview" class="text-[13px] leading-[18px]" data-testid="cron-preview" :data-valid="preview.valid">
          <p :class="preview.valid ? 'text-foreground' : 'text-destructive'" data-testid="cron-words">{{ preview.words }}</p>
          <ul v-if="preview.next.length" class="pt-1 text-muted-foreground">
            <li v-for="(t, i) in preview.next" :key="t" data-testid="cron-next">{{ i === 0 ? 'Next' : 'Then' }}: {{ fullTime(t) }}</li>
          </ul>
        </div>
      </SettingsRow>
      <SettingsRow v-else-if="kind === 'at'" label="When">
        <input v-model="at" type="datetime-local" :class="FIELD" aria-label="Date and time" data-testid="routine-at" />
      </SettingsRow>
      <SettingsRow v-else-if="kind === 'webhook'" label="Webhook" stacked>
        <p v-if="routine && first?.type === 'webhook'" class="selectable font-mono text-[13px] leading-5 text-muted-foreground" data-testid="routine-webhook">
          POST {{ host.url.replace(/^ws/, 'http').replace(/\/ws$/, '') }}/hooks/{{ routine.id }}<br />Signing secret: {{ first.secret }}
        </p>
        <p v-else class="text-[13px] leading-[18px] text-muted-foreground">Its address and signing secret are made when you save.</p>
      </SettingsRow>
      <template v-else-if="kind === 'github'">
        <SettingsRow label="Repository">
          <PickField v-model="repo" :options="repos.map((r) => ({ value: r }))" label="Repository" testid="routine-repo" placeholder="Pick a repository, or type owner/name" empty="No GitHub repositories found. Type owner/name." />
        </SettingsRow>
        <SettingsRow label="Events" stacked>
          <label v-for="e in EVENTS" :key="e.value" class="flex h-7 items-center gap-2.5">
            <input v-model="events" type="checkbox" :value="e.value" class="size-4 accent-[var(--foreground)]" />{{ e.label }}
          </label>
        </SettingsRow>
      </template>
      <template v-else>
        <SettingsRow label="Watch" stacked>
          <div class="flex items-center gap-2">
            <select v-model="watchKind" class="h-8 shrink-0 rounded-lg border border-input bg-transparent px-2 outline-none" aria-label="What to watch">
              <option value="file">A file</option>
              <option value="command">A command's output</option>
            </select>
            <input v-model="watchTarget" :class="WIDE" class="min-w-0 flex-1 font-mono text-[13px]" :placeholder="watchKind === 'file' ? '/path/to/file' : 'git ls-remote origin main'" aria-label="File or command" data-testid="routine-watch" />
            <UiButton v-if="watchKind === 'file' && host.local" size="md" data-testid="routine-watch-pick" @click="chooseFile">Choose</UiButton>
          </div>
        </SettingsRow>
        <SettingsRow label="Check every" hint="Seconds between checks. Five at least.">
          <input v-model.number="every" type="number" min="5" :class="FIELD" class="!w-24 text-right tabular-nums" aria-label="Seconds between checks" />
        </SettingsRow>
      </template>

      <SettingsRow label="Only when it mentions" hint="Words, separated by commas. Empty: every time.">
        <input v-model="filters" :class="FIELD" placeholder="failed, urgent" aria-label="Filters" data-testid="routine-filters" />
      </SettingsRow>
      <SettingsRow label="Approvals for its runs" hint="Nobody is watching a routine, so unanswered cards expire.">
        <select v-model="mode" :class="FIELD" aria-label="Approvals for its runs" data-testid="routine-approval">
          <option value="">Same as the agent</option>
          <option value="ask">Ask</option>
          <option value="auto">Auto</option>
          <option value="never">Never ask</option>
        </select>
      </SettingsRow>
      <SettingsRow label="Post results in the chat" hint="Off: results only show in the routine's run list.">
        <input v-model="inChat" type="checkbox" class="size-4 accent-[var(--foreground)]" aria-label="Post results in the chat" />
      </SettingsRow>
    </div>
    <p v-if="rest.length" class="pt-2 text-[13px] text-muted-foreground">This routine has {{ rest.length }} more {{ rest.length === 1 ? 'trigger' : 'triggers' }} set by the agent. They are kept.</p>
    <p v-if="error" class="pt-2 text-[13px] text-destructive" data-testid="routine-error">{{ error }}</p>
    <div class="flex gap-2 pt-4">
      <UiButton variant="primary" type="submit" data-testid="routine-save" :disabled="saving || !name.trim() || !prompt.trim()">{{ routine ? 'Save' : 'Create routine' }}</UiButton>
      <UiButton variant="ghost" type="button" data-testid="routine-cancel" @click="emit('done')">Cancel</UiButton>
    </div>
  </form>
</template>
