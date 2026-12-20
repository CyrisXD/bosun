<script setup lang="ts">
// Settings → Harnesses: one card per coding agent on the host. Each card says where the agent stands
// (installed, its version, who is signed in) and offers the one next step: Install, Update or Sign
// in. Under it the agent's sign-ins: the one In use runs every bot on that agent unless a bot is
// pinned to another. Model providers (OpenRouter, API keys) are listed below the cards; model
// servers on this Mac have their own page, Local engines.
import type { AgentSignIn, AgentStatus, SignIn } from '@bosun/client'
import { UiButton } from '@bosun/ui'
import { Copy, Download, ExternalLink, LoaderCircle, LogIn, Plus, RefreshCw, X } from 'lucide-vue-next'
import { computed, ref, watch } from 'vue'
import { ICON } from '../lib/botEdit'
import { app, selectedHost } from '../store'
import ModelSourcesSettings from './ModelSourcesSettings.vue'
import SettingsGroup from './settings/SettingsGroup.vue'

// `hostKey`: one host's agents (a server just added); else the host of the chat on screen.
// `compact`: the agents only, without model sources.
const props = defineProps<{ hostKey?: string; compact?: boolean }>()
const host = computed(() => (props.hostKey ? app.hosts.find((h) => h.key === props.hostKey) : null) ?? selectedHost.value ?? app.hosts[0] ?? null)
// Read when the page opens: a new install or sign-in done in a terminal shows up.
watch(
  () => host.value?.key,
  () => void host.value?.client.call('agent.list').then((l) => host.value && (host.value.agents = l)).catch(() => {}),
  { immediate: true },
)
const agents = computed(() => host.value?.agents ?? [])
const error = ref('')
const busy = ref('')
const removing = ref('')

const PLAN: Record<string, string> = { max: 'Max', pro: 'Pro', plus: 'Plus', team: 'Team', enterprise: 'Enterprise', free: 'Free' }
const planLabel = (plan: string): string => PLAN[plan] ?? plan.charAt(0).toUpperCase() + plan.slice(1)

/** One line on where the agent stands. */
function stateLine(a: AgentStatus): string {
  if (a.state === 'missing') return 'Not installed'
  const version = a.version ? `Installed ${a.version}` : 'Installed'
  if (a.state === 'old') return `${version} · needs ${a.min_version} or newer`
  const parts = [version]
  if (a.update && a.latest) parts.push(`update to ${a.latest}`)
  const used = a.signins.find((s) => s.in_use)
  if (a.state === 'signin') parts.push(a.can_sign_in ? 'not signed in' : 'nothing to run yet')
  else if (used?.email) parts.push(`signed in as ${used.email}${used.plan ? ` · ${planLabel(used.plan)}` : ''}`)
  return parts.join(' · ')
}
/** The one next step, if there is one. */
function next(a: AgentStatus): { label: string; run: () => void; primary: boolean } | null {
  if (a.job?.state === 'running') return null
  if (a.state === 'missing' && a.can_install) return { label: 'Install', run: () => job(a, 'install'), primary: true }
  if (a.state === 'old' && a.can_install) return { label: 'Update', run: () => job(a, 'update'), primary: true }
  if (a.state === 'signin' && a.can_sign_in) return { label: 'Sign in', run: () => signIn(a.harness, a.signins.find((s) => s.in_use)?.id ?? ''), primary: true }
  if (a.state === 'ready' && a.update && a.can_install) return { label: 'Update', run: () => job(a, 'update'), primary: false }
  return null
}

async function job(a: AgentStatus, action: 'install' | 'update'): Promise<void> {
  const h = host.value
  if (!h) return
  error.value = ''
  busy.value = a.harness
  try {
    await h.client.call(action === 'install' ? 'agent.install' : 'agent.update', { harness: a.harness })
  } catch (e) {
    error.value = (e as Error).message
  }
  busy.value = ''
}

async function use(harness: string, id: string): Promise<void> {
  error.value = ''
  await host.value?.client.call('agent.signin.use', { harness, id }).catch((e: Error) => (error.value = e.message))
}
async function remove(s: AgentSignIn): Promise<void> {
  if (removing.value !== s.id) {
    removing.value = s.id
    return
  }
  removing.value = ''
  await host.value?.client.call('agent.signin.remove', { id: s.id }).catch((e: Error) => (error.value = e.message))
}

// ---- signing in: the agent's own login, followed here until it is done ----
const signin = ref<SignIn | null>(null)
const copied = ref(false)
async function signIn(harness: string, id: string | null): Promise<void> {
  const h = host.value
  if (!h) return
  error.value = ''
  copied.value = false
  try {
    signin.value = id === null ? await h.client.call('agent.signin.add', { harness }) : await h.client.call('agent.signin.again', { harness, id })
  } catch (e) {
    error.value = (e as Error).message
  }
}
// The daemon says `accounts` changed whenever a sign-in moves on.
watch(
  () => host.value?.accounts,
  async () => {
    const s = signin.value
    if (!s || s.state !== 'waiting' || !host.value) return
    signin.value = await host.value.client.call('account.signin.get', { id: s.id }).catch(() => s)
  },
)
async function cancelSignin(): Promise<void> {
  const s = signin.value
  if (!s || !host.value) return
  if (s.state !== 'waiting') {
    signin.value = null
    return
  }
  signin.value = await host.value.client.call('account.signin.cancel', { id: s.id }).catch(() => null)
}
async function copyLink(): Promise<void> {
  if (!signin.value?.url) return
  await navigator.clipboard.writeText(signin.value.url).catch(() => undefined)
  copied.value = true
}
const openLink = (): void => void (signin.value?.url && window.bosunShell.openExternal(signin.value.url))
const signinName = (harness: string): string => agents.value.find((a) => a.harness === harness)?.name ?? harness

function signinNote(s: AgentSignIn): string {
  const parts: string[] = []
  if (s.email && !s.name.startsWith(s.email)) parts.push(s.email)
  if (!s.email) parts.push('not signed in')
  if (s.plan) parts.push(planLabel(s.plan))
  if (s.limit?.limited) parts.push(s.limit.resets_at ? `limit · resets ${new Date(s.limit.resets_at).toLocaleTimeString([], { hour: 'numeric', minute: '2-digit' })}` : 'at its limit')
  if (s.pinned.length) parts.push(`pinned: ${s.pinned.join(', ')}`)
  return parts.join(' · ')
}
const CARD = 'rounded-xl border border-border px-4 py-3'
</script>

<template>
  <div v-if="host">
    <SettingsGroup title="Harnesses" :hint="`On ${host.info?.name ?? host.key}. Agents on a harness run on its sign-in marked In use.`" data-testid="agents">
      <template #more>An agent can be pinned to another sign-in in its own Harness settings, for client work on a client's account. When a sign-in hits its usage limit, its agents wait on a card and go on by themselves after the reset.</template>
      <div class="flex flex-col gap-3">
        <div v-for="a in agents" :key="a.harness" :class="CARD" data-testid="agent-card" :data-harness="a.harness" :data-state="a.state">
          <div class="flex min-h-9 items-center gap-3">
            <span class="min-w-0 flex-1">
              <span class="block font-medium">{{ a.name }}</span>
              <span class="block truncate text-[13px] leading-[18px] text-muted-foreground" data-testid="agent-state">{{ stateLine(a) }}</span>
            </span>
            <UiButton
              v-if="next(a)" size="sm" :variant="next(a)!.primary ? 'primary' : 'secondary'" :disabled="busy === a.harness || signin?.state === 'waiting'"
              data-testid="agent-next" @click="next(a)!.run()">
              <Download v-if="next(a)!.label === 'Install'" :size="14" /><RefreshCw v-else-if="next(a)!.label === 'Update'" :size="14" /><LogIn v-else :size="14" />{{ next(a)!.label }}
            </UiButton>
          </div>
          <p v-if="a.hint && !a.job && (a.state === 'old' || (a.state === 'signin' && !a.can_sign_in))" class="pt-1 text-[13px] leading-[18px] text-muted-foreground" data-testid="agent-hint">{{ a.hint }}</p>
          <div v-if="a.job && a.job.state !== 'done'" class="mt-2 flex items-start gap-2 text-[13px] leading-[18px]" data-testid="agent-job" :data-state="a.job.state">
            <LoaderCircle v-if="a.job.state === 'running'" :size="14" class="mt-0.5 flex-none animate-spin text-muted-foreground motion-reduce:animate-none" />
            <span class="min-w-0 flex-1 truncate" :class="a.job.state === 'failed' ? 'text-destructive' : 'text-muted-foreground'">
              <template v-if="a.job.state === 'running'">{{ a.job.action === 'install' ? 'Installing' : 'Updating' }}… {{ a.job.log.split('\n').pop() }}</template>
              <template v-else>{{ a.job.action === 'install' ? 'Install' : 'Update' }} failed: {{ a.job.error }}</template>
            </span>
          </div>
          <div v-if="a.signins.length" class="mt-2 divide-y divide-border border-t border-border" data-testid="agent-signins">
            <div v-for="s in a.signins" :key="s.id" class="flex min-h-11 items-center gap-3 py-1.5" data-testid="agent-signin" :data-id="s.id" :data-in-use="s.in_use">
              <span class="min-w-0 flex-1">
                <span class="block truncate">{{ s.name }}</span>
                <span v-if="signinNote(s)" class="block truncate text-[13px] leading-[18px] text-muted-foreground">{{ signinNote(s) }}</span>
              </span>
              <span v-if="s.in_use" class="rounded-full border border-border px-2 py-0.5 text-[12px] leading-4 text-muted-foreground" data-testid="agent-signin-in-use">In use</span>
              <UiButton v-else-if="s.email" size="xs" variant="ghost" data-testid="agent-signin-use" @click="use(a.harness, s.id)">Use</UiButton>
              <UiButton v-if="!s.email && a.can_sign_in && !(s.in_use && next(a))" size="xs" variant="ghost" data-testid="agent-signin-again" :disabled="signin?.state === 'waiting'" @click="signIn(a.harness, s.id)">Sign in</UiButton>
              <template v-if="s.id">
                <UiButton v-if="removing === s.id" size="xs" variant="destructive" data-testid="agent-signin-remove-confirm" @click="remove(s)">Remove sign-in</UiButton>
                <button v-else type="button" :class="ICON" :aria-label="`Remove ${s.name}`" data-testid="agent-signin-remove" @click="remove(s)"><X :size="14" /></button>
              </template>
            </div>
          </div>
          <button
            v-if="a.can_sign_in && a.state !== 'missing' && a.harness !== 'antigravity'" type="button" class="mt-1 flex h-8 items-center gap-1.5 text-[13px] text-muted-foreground hover:text-foreground disabled:opacity-50"
            :disabled="signin?.state === 'waiting'" data-testid="agent-signin-add" @click="signIn(a.harness, null)">
            <Plus :size="14" />Add another sign-in
          </button>
        </div>
        <p v-if="!agents.length" class="text-[13px] text-muted-foreground">Looking for harnesses…</p>
      </div>
      <div v-if="signin" class="mt-3 flex min-h-[44px] items-center gap-2 rounded-lg border border-border px-3 py-2 text-[13px] leading-[18px]" data-testid="agent-signin-job" :data-state="signin.state">
        <template v-if="signin.state === 'waiting'">
          <LoaderCircle :size="14" class="flex-none animate-spin text-muted-foreground motion-reduce:animate-none" />
          <span class="min-w-0 flex-1">
            <span class="block">Finish signing in to {{ signinName(signin.harness) }} in your browser.</span>
            <span class="block text-muted-foreground">No browser opened? Open or copy the link.</span>
          </span>
          <template v-if="signin.url">
            <UiButton size="xs" variant="ghost" data-testid="agent-signin-open" @click="openLink"><ExternalLink :size="13" />Open</UiButton>
            <UiButton size="xs" variant="ghost" data-testid="agent-signin-copy" @click="copyLink"><Copy :size="13" />{{ copied ? 'Copied' : 'Copy link' }}</UiButton>
          </template>
          <UiButton size="xs" variant="ghost" data-testid="agent-signin-cancel" @click="cancelSignin">Cancel</UiButton>
        </template>
        <template v-else>
          <span class="min-w-0 flex-1" :class="signin.state === 'failed' ? 'text-destructive' : ''" data-testid="agent-signin-result">
            <template v-if="signin.state === 'done'">{{ signin.account ? `Added ${signin.account.name}. Mark it In use, or pin an agent to it in its Harness settings.` : 'Signed in.' }}</template>
            <template v-else-if="signin.state === 'failed'">Sign-in failed: {{ signin.error }}</template>
            <template v-else>Sign-in cancelled.</template>
          </span>
          <button type="button" :class="ICON" aria-label="Dismiss" data-testid="agent-signin-dismiss" @click="signin = null"><X :size="14" /></button>
        </template>
      </div>
      <p v-if="error" class="mt-2 text-[13px] text-destructive" data-testid="agent-error">{{ error }}</p>
    </SettingsGroup>
    <ModelSourcesSettings v-if="!compact" :host="host" part="remote" />
  </div>
</template>
