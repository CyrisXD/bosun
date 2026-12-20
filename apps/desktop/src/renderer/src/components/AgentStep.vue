<script setup lang="ts">
// One agent's way to ready, in a few lines: where it stands, its one next step (Install, Update
// or Sign in) and that step as it runs. The first run and the chat's "not ready" card use it;
// Settings › Harnesses shows the same steps on its cards.
import { UiButton } from '@bosun/ui'
import { Check, Copy, Download, ExternalLink, LoaderCircle, LogIn, RefreshCw } from 'lucide-vue-next'
import { computed, onMounted } from 'vue'
import { stateLine, useAgentSteps } from '../lib/agentSteps'
import type { HostConn } from '../store'

const props = defineProps<{ host: HostConn; harness: string }>()
const host = computed(() => props.host)
const agent = computed(() => props.host.agents.find((a) => a.harness === props.harness) ?? null)
const { error, busy, signin, copied, cancelSignin, copyLink, openLink, next } = useAgentSteps(host)
const step = computed(() => (agent.value ? next(agent.value) : null))
// Looked at again when shown: an install or a sign-in done in a terminal shows up.
onMounted(() => void props.host.client.call('agent.list').then((l) => (props.host.agents = l)).catch(() => {}))
</script>

<template>
  <div v-if="agent" data-testid="agent-step" :data-harness="harness" :data-state="agent.state">
    <div class="flex min-h-9 items-center gap-3">
      <Check v-if="agent.state === 'ready'" :size="15" class="shrink-0 text-success" />
      <span class="min-w-0 flex-1 truncate text-[13px] leading-[18px] text-muted-foreground" data-testid="agent-step-state">{{ stateLine(agent) }}</span>
      <UiButton v-if="step?.primary" size="sm" variant="primary" :disabled="busy === harness || signin?.state === 'waiting'" data-testid="agent-step-next" @click="step.run()">
        <Download v-if="step.label === 'Install'" :size="14" /><RefreshCw v-else-if="step.label === 'Update'" :size="14" /><LogIn v-else :size="14" />{{ step.label }}
      </UiButton>
    </div>
    <p v-if="agent.hint && !agent.job && !step" class="text-[13px] leading-[18px] text-muted-foreground" data-testid="agent-step-hint">{{ agent.hint }}</p>
    <div v-if="agent.job && agent.job.state !== 'done'" class="mt-1 flex items-start gap-2 text-[13px] leading-[18px]" data-testid="agent-step-job" :data-state="agent.job.state">
      <LoaderCircle v-if="agent.job.state === 'running'" :size="14" class="mt-0.5 flex-none animate-spin text-muted-foreground motion-reduce:animate-none" />
      <span class="min-w-0 flex-1 truncate" :class="agent.job.state === 'failed' ? 'text-destructive' : 'text-muted-foreground'">
        <template v-if="agent.job.state === 'running'">{{ agent.job.action === 'install' ? 'Installing' : 'Updating' }}… {{ agent.job.log.split('\n').pop() }}</template>
        <template v-else>{{ agent.job.action === 'install' ? 'Install' : 'Update' }} failed: {{ agent.job.error }}</template>
      </span>
    </div>
    <div v-if="signin && signin.state !== 'done'" class="mt-1 flex min-h-9 flex-wrap items-center gap-2 text-[13px] leading-[18px]" data-testid="agent-step-signin" :data-state="signin.state">
      <template v-if="signin.state === 'waiting'">
        <LoaderCircle :size="14" class="flex-none animate-spin text-muted-foreground motion-reduce:animate-none" />
        <span class="min-w-0 flex-1">Finish signing in to {{ agent.name }} in your browser.</span>
        <template v-if="signin.url">
          <UiButton size="xs" variant="ghost" @click="openLink"><ExternalLink :size="13" />Open</UiButton>
          <UiButton size="xs" variant="ghost" @click="copyLink"><Copy :size="13" />{{ copied ? 'Copied' : 'Copy link' }}</UiButton>
        </template>
        <UiButton size="xs" variant="ghost" data-testid="agent-step-signin-cancel" @click="cancelSignin">Cancel</UiButton>
      </template>
      <span v-else class="min-w-0 flex-1" :class="signin.state === 'failed' ? 'text-destructive' : 'text-muted-foreground'">{{ signin.state === 'failed' ? `Sign-in failed: ${signin.error}` : 'Sign-in cancelled.' }}</span>
    </div>
    <p v-if="error" class="mt-1 text-[13px] text-destructive" data-testid="agent-step-error">{{ error }}</p>
  </div>
  <p v-else class="text-[13px] text-muted-foreground">Looking for it…</p>
</template>
