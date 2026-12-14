<script setup lang="ts">
// Settings › Hosts › Add a server. One flow in place under the hosts list: pick a machine (SSH
// config, Tailscale, or typed), see what Bosun found there and what it will do, watch it install,
// then the new host's agents and "Create a bot on it". The work is in this Mac's daemon
// (lib/addServer.ts); the pairing link never reaches the screen.
import { UiButton } from '@bosun/ui'
import { Check, ChevronDown, CircleDashed, Copy, KeyRound, LoaderCircle, Minus, Server as ServerIcon, X } from 'lucide-vue-next'
import { computed, ref } from 'vue'
import { cancelInstall, checkTarget, closeFlow, flow, install, trustKey, validTarget } from '../lib/addServer'
import { EMPTY, FIELD, LIST, ROW } from '../lib/botEdit'
import { app } from '../store'
import AgentsSettings from './AgentsSettings.vue'

const typed = ref('')
const advanced = ref(false)
const host = computed(() => app.hosts.find((h) => h.key === flow.hostKey) ?? null)
const hostName = computed(() => host.value?.info?.name ?? flow.job?.server?.name ?? flow.target)
const shown = (t: string) => t.replace(/^[^@]*@/, '')

/** Each pickable machine once: SSH config first, then Tailscale peers not already listed. */
const choices = computed(() => {
  const t = flow.targets
  if (!t) return []
  const ssh = t.ssh_hosts.map((h) => ({ target: h, name: h, line: 'SSH config', online: null as boolean | null }))
  const seen = new Set(t.ssh_hosts.map((h) => h.toLowerCase()))
  const ts = t.tailscale
    .filter((p) => !seen.has(p.host.toLowerCase()) && !seen.has(p.host.split('.')[0]!.toLowerCase()))
    .map((p) => ({ target: p.host, name: p.name, line: `Tailscale · ${p.os === 'macOS' ? 'macOS' : 'Linux'}`, online: p.online }))
  return [...ssh, ...ts]
})
function pick(t: string): void {
  flow.target = t
  typed.value = ''
}
function useTyped(): void {
  if (typed.value.trim()) flow.target = typed.value.trim()
}
const ready = computed(() => validTarget(flow.target))

const c = computed(() => flow.check)
const system = computed(() => {
  const x = c.value
  if (!x) return ''
  const os = x.os === 'Darwin' ? `macOS ${x.os_version}`.trim() : x.os
  return [os, x.arch === 'arm64' ? 'Arm' : x.arch === 'amd64' ? 'Intel/AMD' : x.arch].join(' · ')
})
const DOCKER: Record<string, string> = { ok: 'Usable', denied: 'Installed, needs sudo for this user', missing: 'Not installed' }
const disk = computed(() => {
  const mb = c.value?.disk_free_mb ?? 0
  return mb >= 1024 ? `${(mb / 1024).toFixed(mb >= 10240 ? 0 : 1)} GB free` : `${mb} MB free`
})
const reach = computed(() => {
  const x = c.value
  if (!x) return ''
  const how = x.listen_ip === 'all' ? 'every network' : x.tailscale ? 'Tailscale' : 'local network'
  return `${x.address}:${x.port} · ${how}`
})
const RUNNING: Record<string, string> = { ours: 'Bosun, installed from here', other: 'A Bosun daemon installed by hand' }

/** "Run `cmd` there" → text and code parts, so a command can be shown and copied. */
function parts(text: string): { code: boolean; text: string }[] {
  return text.split('`').map((t, i) => ({ code: i % 2 === 1, text: t })).filter((p) => p.text)
}
const copied = ref('')
async function copy(cmd: string): Promise<void> {
  await navigator.clipboard.writeText(cmd)
  copied.value = cmd
  setTimeout(() => copied.value === cmd && (copied.value = ''), 1500)
}

const job = computed(() => flow.job)
const failed = computed(() => job.value?.state === 'failed')
const log = computed(() => (job.value?.log ?? []).slice(-8))
const running = computed(() => job.value?.state === 'running')
const cancelling = ref(false)
async function cancel(): Promise<void> {
  cancelling.value = true
  await cancelInstall()
  cancelling.value = false
}
const trusting = ref(false)
async function trust(): Promise<void> {
  trusting.value = true
  await trustKey()
  trusting.value = false
}

function createBot(): void {
  if (!host.value) return
  app.createHost = host.value.key
  app.settingsOpen = false
  app.createOpen = true
  closeFlow()
}
</script>

<template>
  <section class="mt-4 rounded-xl border border-border p-4" data-testid="add-server" :data-stage="flow.stage">
    <header class="flex items-center gap-2 pb-3">
      <ServerIcon :size="15" class="text-muted-foreground" />
      <h3 class="min-w-0 flex-1 truncate font-medium">
        {{ flow.stage === 'done' ? `${hostName} is added` : flow.stage === 'pick' ? 'Add a server' : `Add ${shown(flow.target)}` }}
      </h3>
      <button type="button" class="grid size-7 place-items-center rounded-lg text-muted-foreground hover:bg-accent hover:text-foreground" :aria-label="running ? 'Hide; the install goes on' : 'Close'" data-testid="server-close" @click="closeFlow">
        <X :size="14" />
      </button>
    </header>

    <!-- 1. Pick a machine -->
    <template v-if="flow.stage === 'pick' || flow.stage === 'checking'">
      <p class="pb-3 text-[13px] leading-[18px] text-muted-foreground">
        A Mac or Linux machine this Mac can reach over SSH with its key. Bosun installs there, then adds it here. Nothing asks for a password.
      </p>
      <div v-if="!flow.targets" :class="EMPTY">Reading your SSH config…</div>
      <div v-else-if="choices.length" class="scroll max-h-[264px] overflow-y-auto" :class="LIST" role="radiogroup" aria-label="Machine" data-testid="server-choices">
        <button
          v-for="m in choices" :key="m.target" type="button" role="radio" :aria-checked="flow.target === m.target"
          class="w-full text-left" :class="[ROW, flow.target === m.target ? 'bg-accent' : 'hover:bg-accent/50']"
          data-testid="server-choice" :data-target="m.target" @click="pick(m.target)">
          <span class="grid size-4 shrink-0 place-items-center rounded-full border" :class="flow.target === m.target ? 'border-primary bg-primary text-primary-foreground' : 'border-input'">
            <Check v-if="flow.target === m.target" :size="11" :stroke-width="3" />
          </span>
          <span class="min-w-0 flex-1">
            <span class="block truncate">{{ m.name }}</span>
            <span class="block truncate text-[13px] text-muted-foreground">{{ m.name === m.target ? m.line : `${m.target} · ${m.line}` }}</span>
          </span>
          <span v-if="m.online !== null" class="flex shrink-0 items-center gap-1.5 text-[13px] text-muted-foreground">
            <i class="size-1.5 rounded-full" :class="m.online ? 'bg-success' : 'bg-faint-foreground'" />{{ m.online ? 'Online' : 'Offline' }}
          </span>
        </button>
      </div>
      <p v-else :class="EMPTY">No hosts in ~/.ssh/config and no Tailscale machines. Type one below.</p>
      <div class="mt-3 flex items-center gap-2">
        <input
          v-model="typed" :class="FIELD" class="max-w-none flex-1" placeholder="Or type user@host" spellcheck="false" autocapitalize="off" aria-label="SSH host"
          data-testid="server-typed" @input="useTyped" @keydown.enter="ready && checkTarget()" />
      </div>
      <button type="button" class="mt-3 flex items-center gap-1 text-[13px] text-muted-foreground hover:text-foreground" :aria-expanded="advanced" @click="advanced = !advanced">
        <ChevronDown :size="13" class="transition-transform" :class="advanced ? '' : '-rotate-90'" />Port and network
      </button>
      <div v-if="advanced" class="mt-2 flex flex-col gap-2 pl-[18px] text-[13px]">
        <label class="flex items-center gap-2">
          <span class="w-12 text-muted-foreground">Port</span>
          <input v-model.number="flow.port" type="number" min="1024" max="65535" :class="FIELD" class="w-24" data-testid="server-port" />
        </label>
        <label class="flex items-start gap-2">
          <input v-model="flow.bindAll" type="checkbox" class="mt-0.5" data-testid="server-bind-all" />
          <span>
            Listen on every network
            <span class="block text-faint-foreground">Only for a machine with no Tailscale or private address. On a public network anyone can reach the port; they still need a pairing code.</span>
          </span>
        </label>
      </div>
      <div v-if="flow.unknownKey" class="mt-3 rounded-lg border border-border px-3 py-2.5 text-[13px] leading-[18px]" data-testid="server-hostkey">
        <p class="flex items-center gap-2"><KeyRound :size="13" class="shrink-0 text-muted-foreground" />This Mac has not connected to {{ shown(flow.target) }} before.</p>
        <p class="mt-1.5 text-muted-foreground">Its {{ flow.unknownKey.key_type.replace(/^ssh-|-sha2-nistp256$/g, '').toUpperCase() }} key fingerprint:</p>
        <code class="selectable mt-1 block break-all font-mono text-xs" data-testid="server-fingerprint">{{ flow.unknownKey.fingerprint }}</code>
        <p class="mt-1.5 text-faint-foreground">On that machine, <code class="selectable font-mono text-xs">ssh-keygen -lf /etc/ssh/ssh_host_{{ flow.unknownKey.key_type === 'ssh-ed25519' ? 'ed25519' : flow.unknownKey.key_type === 'ssh-rsa' ? 'rsa' : 'ecdsa' }}_key.pub</code> shows the same text if it is the right machine.</p>
        <div class="mt-2.5 flex items-center gap-2">
          <UiButton size="sm" variant="primary" :disabled="trusting" data-testid="server-trust" @click="trust">
            <LoaderCircle v-if="trusting" :size="13" class="animate-spin motion-reduce:animate-none" />Trust this key
          </UiButton>
          <UiButton size="sm" variant="ghost" @click="flow.unknownKey = null">Not now</UiButton>
        </div>
      </div>
      <p v-else-if="flow.error" class="mt-3 text-[13px] leading-[18px] text-destructive" data-testid="server-error">
        <template v-for="(p, i) in parts(flow.error)" :key="i"><code v-if="p.code" class="selectable font-mono text-xs">{{ p.text }}</code><template v-else>{{ p.text }}</template></template>
      </p>
      <div class="mt-4 flex items-center gap-2">
        <UiButton variant="primary" :disabled="!ready || flow.stage === 'checking'" data-testid="server-check" @click="checkTarget()">
          <LoaderCircle v-if="flow.stage === 'checking'" :size="14" class="animate-spin motion-reduce:animate-none" />
          {{ flow.stage === 'checking' ? `Checking ${shown(flow.target)}…` : ready ? `Check ${shown(flow.target)}` : 'Check' }}
        </UiButton>
        <span v-if="flow.stage === 'checking'" class="text-[13px] text-muted-foreground">Over SSH: system, Docker, disk, address.</span>
      </div>
    </template>

    <!-- 2. What it found, and what installing will do -->
    <template v-else-if="flow.stage === 'checked' && c">
      <dl :class="LIST" class="text-[13px]" data-testid="server-found">
        <div :class="ROW" class="min-h-[40px]"><dt class="w-28 shrink-0 text-muted-foreground">System</dt><dd class="min-w-0 truncate">{{ system }}</dd></div>
        <div v-if="c.os !== 'Darwin'" :class="ROW" class="min-h-[40px]"><dt class="w-28 shrink-0 text-muted-foreground">Docker</dt><dd class="min-w-0 truncate">{{ DOCKER[c.docker] ?? c.docker }}</dd></div>
        <div :class="ROW" class="min-h-[40px]"><dt class="w-28 shrink-0 text-muted-foreground">Disk</dt><dd class="min-w-0 truncate">{{ disk }}</dd></div>
        <div :class="ROW" class="min-h-[40px]"><dt class="w-28 shrink-0 text-muted-foreground">Reached at</dt><dd class="selectable min-w-0 truncate" data-testid="server-address">{{ reach }}</dd></div>
        <div v-if="c.running" :class="ROW" class="min-h-[40px]"><dt class="w-28 shrink-0 text-muted-foreground">Already there</dt><dd class="min-w-0 truncate">{{ RUNNING[c.running] }}{{ c.installed_version ? ` ${c.installed_version}` : '' }}</dd></div>
      </dl>
      <template v-if="c.blockers.length">
        <div v-for="b in c.blockers" :key="b" class="mt-3 text-[13px] leading-[18px]" data-testid="server-blocker">
          <p class="text-destructive">
            <template v-for="(p, i) in parts(b)" :key="i"><code v-if="p.code" class="selectable font-mono text-xs text-foreground">{{ p.text }}</code><template v-else>{{ p.text }}</template></template>
          </p>
          <template v-for="(p, i) in parts(b)" :key="`c${i}`">
            <UiButton v-if="p.code" class="mt-1.5" size="xs" variant="ghost" data-testid="server-copy" @click="copy(p.text)"><Copy :size="12" />{{ copied === p.text ? 'Copied' : 'Copy command' }}</UiButton>
          </template>
        </div>
      </template>
      <template v-else>
        <h4 class="mt-4 pb-2 text-[13px] text-muted-foreground">Installing will</h4>
        <ol class="flex flex-col gap-1.5 text-[13px]" data-testid="server-plan">
          <li v-for="s in c.steps" :key="s" class="flex gap-2"><Minus :size="13" class="mt-0.5 shrink-0 text-faint-foreground" />{{ s }}</li>
        </ol>
        <p class="mt-3 text-[13px] leading-[18px] text-faint-foreground">Only under ~ on {{ shown(c.target) }}, no sudo. This Mac's tokens, keys and vault stay here.</p>
      </template>
      <p v-for="w in c.warnings" :key="w" class="mt-3 text-[13px] leading-[18px] text-warning" data-testid="server-warning">{{ w }}</p>
      <p v-if="flow.error" class="mt-3 text-[13px] text-destructive" data-testid="server-error">{{ flow.error }}</p>
      <div class="mt-4 flex items-center gap-2">
        <UiButton v-if="!c.blockers.length" variant="primary" data-testid="server-install" @click="install">{{ c.plan === 'pair' ? 'Pair it' : 'Install' }}</UiButton>
        <UiButton :variant="c.blockers.length ? 'primary' : 'secondary'" data-testid="server-recheck" @click="checkTarget()">Check again</UiButton>
        <UiButton variant="ghost" data-testid="server-back" @click="flow.stage = 'pick'">Back</UiButton>
      </div>
    </template>

    <!-- 3. Installing, live -->
    <template v-else-if="flow.stage === 'installing' && job">
      <ol class="flex flex-col gap-2 text-[13px]" data-testid="server-steps">
        <li v-for="s in job.steps" :key="s.key" class="flex items-center gap-2.5" data-testid="server-step" :data-step="s.key" :data-state="s.state">
          <span class="grid size-4 shrink-0 place-items-center">
            <LoaderCircle v-if="s.state === 'running'" :size="14" class="animate-spin motion-reduce:animate-none" />
            <Check v-else-if="s.state === 'done'" :size="14" class="text-success" />
            <X v-else-if="s.state === 'failed'" :size="14" class="text-destructive" />
            <Minus v-else-if="s.state === 'skipped'" :size="14" class="text-faint-foreground" />
            <CircleDashed v-else :size="13" class="text-faint-foreground" />
          </span>
          <span :class="s.state === 'waiting' ? 'text-muted-foreground' : ''">{{ s.label }}{{ s.state === 'skipped' ? ' (already there)' : '' }}</span>
        </li>
      </ol>
      <pre v-if="log.length" class="selectable scroll mt-3 max-h-40 overflow-auto rounded-lg bg-muted px-3 py-2 font-mono text-xs leading-[18px] text-muted-foreground" data-testid="server-log">{{ log.join('\n') }}</pre>
      <p v-if="failed || flow.error" class="mt-3 text-[13px] leading-[18px] text-destructive" data-testid="server-error">
        <template v-for="(p, i) in parts(flow.error || job.error)" :key="i"><code v-if="p.code" class="selectable font-mono text-xs text-foreground">{{ p.text }}</code><template v-else>{{ p.text }}</template></template>
      </p>
      <div v-if="failed || flow.error" class="mt-4 flex items-center gap-2">
        <UiButton variant="primary" data-testid="server-retry" @click="checkTarget()">Check again</UiButton>
        <UiButton variant="ghost" @click="closeFlow">Close</UiButton>
      </div>
      <div v-else-if="running" class="mt-4 flex items-center gap-2">
        <UiButton variant="secondary" :disabled="cancelling" data-testid="server-cancel" @click="cancel">Cancel install</UiButton>
        <UiButton variant="ghost" data-testid="server-hide" @click="closeFlow">Hide</UiButton>
        <span class="text-[13px] text-muted-foreground">Hidden, it goes on and pairs by itself.</span>
      </div>
    </template>

    <!-- 4. Done: what the new host needs, and a bot on it -->
    <template v-else-if="flow.stage === 'done'">
      <p class="pb-3 text-[13px] leading-[18px] text-muted-foreground" data-testid="server-done">
        It runs on {{ shown(flow.target) }} and starts again by itself. It is in the sidebar under its name. Its agents:
      </p>
      <AgentsSettings v-if="host" :host-key="host.key" compact />
      <div class="mt-4 flex items-center gap-2">
        <UiButton variant="primary" :disabled="!host" data-testid="server-create-bot" @click="createBot">Create a bot on {{ hostName }}</UiButton>
        <UiButton variant="ghost" data-testid="server-finish" @click="closeFlow">Done</UiButton>
      </div>
    </template>
  </section>
</template>
