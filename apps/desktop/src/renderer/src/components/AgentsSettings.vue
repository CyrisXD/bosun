<script setup lang="ts">
// Settings → Harnesses: one card per coding agent on the host. Each card says where the agent stands
// (installed, its version, who is signed in) and offers the one next step: Install, Update or Sign
// in. Under it the agent's sign-ins: the one In use runs every bot on that agent unless a bot is
// pinned to another. Model providers (OpenRouter, API keys) are listed below the cards; model
// servers on this computer have their own page, Local engines.
import type { AgentSignIn } from '@bosun/client'
import { UiButton } from '@bosun/ui'
import { Copy, Download, ExternalLink, LoaderCircle, LogIn, Plus, RefreshCw, X } from 'lucide-vue-next'
import { computed, ref, watch } from 'vue'
import { planLabel, stateLine, useAgentSteps } from '../lib/agentSteps'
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
const { error, busy, signin, copied, signIn, cancelSignin, copyLink, openLink, next } = useAgentSteps(host)
const removing = ref('')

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

/** Harnesses that work but are not finished, and what is missing. */
const PREVIEW: Record<string, string> = {
  codex: 'Chats work. Workers that report back, some request cards and worker usage are not finished.',
  antigravity: 'Chats work on this computer. Not yet behind a wall (sandbox or VM).',
}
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
              <span class="flex items-center gap-2 font-medium">{{ a.name }}<span v-if="PREVIEW[a.harness]" class="rounded-md border border-border px-1.5 py-0.5 text-[11px] leading-4 text-muted-foreground" :title="PREVIEW[a.harness]" data-testid="agent-preview">Preview</span></span>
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
