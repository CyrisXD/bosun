<script setup lang="ts">
// Settings › Hosts › Add a server, a guided flow in place under the hosts list: Machine (SSH
// config and Tailscale, merged, or typed) → Connect (the check, with host-key trust and sign-in
// recovery in place, then what is there) → How it runs (one card per way, the network and port)
// → Review (the exact steps, where files go, how to remove it) → Install → Done. The work is in
// this computer's daemon (lib/addServer.ts); the pairing link never reaches the screen.
import { UiButton } from '@bosun/ui'
import type { ServerAgent, ServerMachine } from '@bosun/client'
import { Check, CircleDashed, Copy, KeyRound, LoaderCircle, Minus, Server as ServerIcon, X } from 'lucide-vue-next'
import { computed, ref, watch } from 'vue'
import { STEPS, ago, cancelInstall, closeFlow, connect, flow, goTo, install, pickTarget, review, trustKey, validTarget } from '../lib/addServer'
import { EMPTY, FIELD, LIST, ROW } from '../lib/botEdit'
import { app } from '../store'
import AgentsSettings from './AgentsSettings.vue'

const typed = ref('')
const host = computed(() => app.hosts.find((h) => h.key === flow.hostKey) ?? null)
const shown = (t: string) => t.replace(/^[^@]*@/, '')
const hostName = computed(() => host.value?.info?.name ?? flow.job?.server?.name ?? shown(flow.target))

// ---- the step header ----
const at = computed(() => STEPS.findIndex((s) => s.stage === (flow.stage === 'done' ? 'installing' : flow.stage)))
const finished = computed(() => flow.stage === 'done')

// ---- 1. Machine ----
const OS: Record<string, string> = { macOS: 'macOS', linux: 'Linux' }
const name = (m: ServerMachine) => m.alias || m.ts_name || m.target
function line(m: ServerMachine): string {
  const parts = [
    m.alias && m.hostname.toLowerCase() !== m.alias.toLowerCase() ? m.hostname.replace(/\.$/, '') : '',
    m.tailscale ? 'Tailscale' : m.alias ? 'SSH config' : '',
    OS[m.os] ?? '',
    m.user ? `${m.user}@` : '',
  ]
  return parts.filter(Boolean).join(' · ')
}
function pick(t: string): void {
  pickTarget(t)
  typed.value = ''
}
function useTyped(): void {
  if (typed.value.trim()) pickTarget(typed.value)
}
const ready = computed(() => validTarget(flow.target))

// ---- 2. Connect ----
const c = computed(() => flow.check)
const system = computed(() => {
  const x = c.value
  if (!x) return ''
  const os = x.os === 'Darwin' ? `macOS ${x.os_version}`.trim() : x.os
  return [os, x.arch === 'arm64' ? 'Arm' : x.arch === 'amd64' ? 'Intel/AMD' : x.arch].join(' · ')
})
const DOCKER: Record<string, string> = { ok: 'Usable', denied: 'Installed, needs sudo for this user', missing: 'Not installed' }
// One radio look for the method cards and the network rows: a ring, a dot when on.
const RADIO = 'grid size-4 shrink-0 place-items-center rounded-full border border-input data-[on=true]:border-primary [&>i]:size-2 [&>i]:rounded-full [&>i]:bg-primary [&>i]:opacity-0 data-[on=true]:[&>i]:opacity-100'
const docker = computed(() => {
  const x = c.value
  if (!x) return ''
  if (x.os === 'Darwin') return x.docker === 'missing' ? 'Not used on macOS' : 'Installed · not used on macOS'
  return DOCKER[x.docker] ?? x.docker
})
// The Bosun already running there and paired with this app: its own word on sign-in (it runs in
// the login session, which can read the keychain an SSH session cannot).
const pairedHost = computed(() => {
  const x = c.value
  if (!x || x.running !== 'ours') return null
  const rec = flow.servers.find((s) => s.target === x.target)
  if (!rec?.host_id) return null
  return app.hosts.find((h) => h.info?.id === rec.host_id && h.state === 'open') ?? null
})
watch(pairedHost, (h) => {
  if (h) void h.client.call('agent.list').then((l) => (h.agents = l)).catch(() => {})
}, { immediate: true })
function signIn(a: ServerAgent): { state: 'in' | 'out' | 'unknown'; text: string } | null {
  const real = pairedHost.value?.agents.find((g) => g.harness === a.harness)
  if (real && real.state !== 'missing') {
    return real.state === 'signin' ? { state: 'out', text: 'not signed in' } : { state: 'in', text: 'signed in' }
  }
  if (a.signed_in === true) return { state: 'in', text: 'signed in' }
  if (a.signed_in === false) return { state: 'out', text: 'not signed in' }
  // macOS keeps sign-ins in the login keychain, which SSH cannot read.
  if (c.value?.os === 'Darwin') return { state: 'unknown', text: 'sign-in is checked once Bosun runs there' }
  return null
}
const disk = computed(() => {
  const mb = c.value?.disk_free_mb ?? 0
  return mb >= 1024 ? `${(mb / 1024).toFixed(mb >= 10240 ? 0 : 1)} GB free` : `${mb} MB free`
})
const reached = computed(() => {
  const x = c.value
  if (!x) return ''
  const lan = x.networks.find((n) => n.id === 'lan' && n.available)
  return [x.tailscale ? `Tailscale (${x.tailscale})` : '', lan ? `local network (${lan.address})` : ''].filter(Boolean).join(', ') || 'No Tailscale or private address'
})
const already = computed(() => {
  const x = c.value
  if (!x) return ''
  if (x.running === 'ours') return `Bosun ${x.installed_version ?? ''}, running`.replace('  ', ' ')
  if (x.running === 'other') return 'A Bosun daemon installed by hand'
  if (x.installed_method) return `Bosun ${x.installed_version ?? ''}, installed but stopped`.replace('  ', ' ')
  return 'Not installed'
})
const connected = computed(() => !!c.value && !flow.checking && !c.value.problems.length)
const otherUser = ref('')
function asUser(): void {
  const u = otherUser.value.trim()
  if (!u) return
  void connect(`${u}@${shown(flow.target)}`)
  otherUser.value = ''
}

// ---- 3. How it runs ----
const pairCard = computed(() => c.value?.methods.find((m) => m.id === 'pair') ?? null)
const reinstall = ref(false)
const cards = computed(() => (c.value?.methods ?? []).filter((m) => !pairCard.value || m.id === 'pair' || reinstall.value || flow.method !== 'pair'))
const picked = computed(() => c.value?.methods.find((m) => m.id === flow.method) ?? null)
const linger = computed(() => (flow.method === 'systemd' ? picked.value?.options.find((o) => o.id === 'keep_running_without_login') ?? null : null))
const canReview = computed(() => !!picked.value?.available && (flow.method === 'pair' || !!c.value?.networks.find((n) => n.id === flow.network && n.available)) && flow.port >= 1024 && flow.port <= 65535)
function choose(id: string, available: boolean): void {
  if (available) flow.method = id
}

// ---- 4. Review ----
const r = computed(() => flow.review)
const fileParts = (f: string) => {
  const i = f.indexOf(': ')
  return f.startsWith('~') && i > 0 ? { path: f.slice(0, i), what: f.slice(i + 2) } : { path: f.startsWith('~') ? f : '', what: f.startsWith('~') ? '' : f }
}

/** "Run `cmd` there" → text and code parts, so a command can be shown and copied. */
function parts(text: string): { code: boolean; text: string }[] {
  return text.split('`').map((t, i) => ({ code: i % 2 === 1, text: t })).filter((p) => p.text)
}
const commands = (text: string) => parts(text).filter((p) => p.code).map((p) => p.text)
const copied = ref('')
async function copy(cmd: string): Promise<void> {
  await navigator.clipboard.writeText(cmd)
  copied.value = cmd
  setTimeout(() => copied.value === cmd && (copied.value = ''), 1500)
}

// ---- 5. Install, Done ----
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
function makeBot(): void {
  if (!host.value) return
  app.createHost = host.value.key
  app.settingsOpen = false
  app.createOpen = true
  closeFlow()
}

const CODE = 'selectable rounded bg-muted px-1 py-px font-mono text-xs text-foreground'
const H = 'pb-2 text-[13px] font-medium'
</script>

<template>
  <section class="mt-4 rounded-xl border border-border" data-testid="add-server" :data-stage="flow.stage">
    <header class="flex items-center gap-2 px-4 pt-3">
      <ServerIcon :size="15" class="text-muted-foreground" />
      <h3 class="min-w-0 flex-1 truncate font-medium">
        {{ flow.stage === 'done' ? `${hostName} is added` : flow.stage === 'machine' || !flow.target ? 'Add a server' : `Add ${shown(flow.target)}` }}
      </h3>
      <button type="button" class="grid size-7 place-items-center rounded-lg text-muted-foreground hover:bg-accent hover:text-foreground" :aria-label="running ? 'Hide; the install goes on' : 'Close'" data-testid="server-close" @click="closeFlow">
        <X :size="14" />
      </button>
    </header>

    <!-- Where you are: five steps, a track over their names. Earlier ones go back. -->
    <nav aria-label="Add a server steps" class="px-4 pb-4 pt-3">
      <ol class="grid grid-cols-5 gap-1.5" data-testid="server-stepper">
        <li v-for="(s, i) in STEPS" :key="s.stage" class="min-w-0">
          <button
            type="button" class="group flex w-full min-w-0 flex-col gap-1.5 text-left text-xs disabled:cursor-default"
            :disabled="i >= at || flow.stage === 'installing' || finished" :aria-current="i === at ? 'step' : undefined"
            data-testid="server-step-tab" :data-step="s.stage" :data-state="i < at || finished ? 'done' : i === at ? 'current' : 'next'" @click="goTo(s.stage)">
            <span class="h-0.5 w-full rounded-full transition-colors duration-200" :class="i < at || finished ? 'bg-foreground/45 group-enabled:group-hover:bg-foreground' : i === at ? 'bg-foreground' : 'bg-border'" />
            <span class="flex min-w-0 items-center gap-1 truncate" :class="i === at && !finished ? 'font-medium text-foreground' : i < at || finished ? 'text-muted-foreground group-enabled:group-hover:text-foreground' : 'text-faint-foreground'">
              <Check v-if="i < at || finished" :size="11" :stroke-width="2.5" class="shrink-0" />{{ s.label }}
            </span>
          </button>
        </li>
      </ol>
    </nav>

    <div class="border-t border-border px-4 py-4">
      <!-- 1. Machine -->
      <template v-if="flow.stage === 'machine'">
        <p class="pb-3 text-[13px] leading-[18px] text-muted-foreground">
          A Mac or Linux machine this computer reaches over SSH with its key. Nothing asks for a password.
        </p>
        <div v-if="!flow.machines" :class="EMPTY">Reading your SSH config and tailnet…</div>
        <div v-else-if="flow.machines.length" class="scroll max-h-[300px] overflow-y-auto" :class="LIST" role="radiogroup" aria-label="Machine" data-testid="server-choices">
          <button
            v-for="m in flow.machines" :key="m.target" type="button" role="radio" :aria-checked="flow.target === m.target"
            class="w-full text-left transition-colors" :class="[ROW, flow.target === m.target ? 'bg-accent' : 'hover:bg-accent/50']"
            data-testid="server-choice" :data-target="m.target" :data-online="m.online" @click="pick(m.target)" @dblclick="connect(m.target)">
            <span :class="RADIO" :data-on="flow.target === m.target"><i /></span>
            <span class="min-w-0 flex-1" :class="m.online === false ? 'opacity-55' : ''">
              <span class="block truncate">{{ name(m) }}</span>
              <span class="block truncate text-[13px] text-muted-foreground" data-testid="server-choice-line">{{ line(m) }}</span>
            </span>
            <span v-if="m.online !== null" class="flex shrink-0 items-center gap-1.5 text-[13px] text-muted-foreground" :class="m.online ? '' : 'opacity-70'">
              <i class="size-1.5 rounded-full" :class="m.online ? 'bg-success' : 'bg-faint-foreground'" />{{ m.online ? 'Online' : m.last_seen ? `Offline · last seen ${ago(m.last_seen)}` : 'Offline' }}
            </span>
          </button>
        </div>
        <p v-else :class="EMPTY">No hosts in ~/.ssh/config and no Tailscale machines. Type one below.</p>
        <input
          v-model="typed" :class="FIELD" class="mt-3 max-w-none" placeholder="Or type user@host" spellcheck="false" autocapitalize="off" aria-label="SSH host"
          data-testid="server-typed" @input="useTyped" @keydown.enter="ready && connect()" />
      </template>

      <!-- 2. Connect -->
      <template v-else-if="flow.stage === 'connect'">
        <div v-if="flow.checking" class="flex items-start gap-2.5 text-[13px] leading-[18px]" data-testid="server-connecting" aria-live="polite">
          <LoaderCircle :size="14" class="mt-0.5 shrink-0 animate-spin motion-reduce:animate-none" />
          <span>
            Connecting to {{ flow.target }} over SSH…
            <span class="block text-muted-foreground">Reading its system, disk, Docker, network and harnesses (with its login shell's PATH).</span>
          </span>
        </div>

        <!-- An unknown host key: compare and trust it here. -->
        <div v-else-if="flow.unknownKey" class="text-[13px] leading-[18px]" data-testid="server-hostkey">
          <p class="flex items-center gap-2"><KeyRound :size="13" class="shrink-0 text-muted-foreground" />This computer has not connected to {{ shown(flow.target) }} before.</p>
          <p class="mt-1.5 text-muted-foreground">Its {{ flow.unknownKey.key_type.replace(/^ssh-|-sha2-nistp256$/g, '').toUpperCase() }} key fingerprint:</p>
          <code class="selectable mt-1 block break-all font-mono text-xs" data-testid="server-fingerprint">{{ flow.unknownKey.fingerprint }}</code>
          <p class="mt-1.5 text-faint-foreground">On that machine, <code :class="CODE">ssh-keygen -lf /etc/ssh/ssh_host_{{ flow.unknownKey.key_type === 'ssh-ed25519' ? 'ed25519' : flow.unknownKey.key_type === 'ssh-rsa' ? 'rsa' : 'ecdsa' }}_key.pub</code> shows the same text if it is the right machine.</p>
          <div class="mt-3 flex items-center gap-2">
            <UiButton size="sm" variant="primary" :disabled="trusting" data-testid="server-trust" @click="trust">
              <LoaderCircle v-if="trusting" :size="13" class="animate-spin motion-reduce:animate-none" />Trust this key
            </UiButton>
            <UiButton size="sm" variant="ghost" @click="goTo('machine')">Pick another machine</UiButton>
          </div>
        </div>

        <!-- The key was refused: other ways in, then the command that adds the key. -->
        <div v-else-if="flow.refused" class="text-[13px] leading-[18px]" data-testid="server-refused">
          <p class="flex items-start gap-2">
            <KeyRound :size="13" class="mt-0.5 shrink-0 text-destructive" />
            <span>{{ shown(flow.target) }} did not accept this computer's SSH key for <b class="font-medium">{{ flow.refused.user || 'your user' }}</b>. Bosun never types a password.</span>
          </p>
          <template v-if="flow.refused.aliases.length">
            <h4 class="pb-2 pt-4 font-medium">Your SSH config reaches it another way</h4>
            <div :class="LIST">
              <div v-for="a in flow.refused.aliases" :key="a.alias" :class="ROW">
                <span class="min-w-0 flex-1">
                  <span class="block truncate">Use SSH alias {{ a.alias }}</span>
                  <span class="block truncate text-muted-foreground">{{ [a.user ? `${a.user}@${a.hostname}` : a.hostname, 'its own user and key'].join(' · ') }}</span>
                </span>
                <UiButton size="sm" variant="primary" data-testid="server-use-alias" :data-alias="a.alias" @click="connect(a.alias)">Use {{ a.alias }}</UiButton>
              </div>
            </div>
          </template>
          <h4 class="pb-2 pt-4 font-medium">Connect as another user</h4>
          <form class="flex items-center gap-2" @submit.prevent="asUser">
            <input v-model="otherUser" :class="FIELD" class="w-44" placeholder="user name" spellcheck="false" autocapitalize="off" aria-label="User name" data-testid="server-other-user" />
            <span class="text-muted-foreground">@{{ shown(flow.target) }}</span>
            <UiButton size="sm" :disabled="!/^[A-Za-z0-9._-]+$/.test(otherUser.trim())" data-testid="server-as-user" @click="asUser">Connect</UiButton>
          </form>
          <h4 class="pb-2 pt-4 font-medium">Or add this computer's key there</h4>
          <p class="text-muted-foreground">In Terminal, run this once (it asks for that machine's password), then check again.</p>
          <div class="mt-2 flex flex-wrap items-center gap-2">
            <code :class="CODE" data-testid="server-copy-id">{{ flow.refused.copy_id }}</code>
            <UiButton size="xs" variant="ghost" data-testid="server-copy" @click="copy(flow.refused.copy_id)"><Copy :size="12" />{{ copied === flow.refused.copy_id ? 'Copied' : 'Copy' }}</UiButton>
            <UiButton size="xs" data-testid="server-retry" @click="connect()">Check again</UiButton>
          </div>
        </div>

        <div v-else-if="flow.error" class="text-[13px] leading-[18px]">
          <p class="text-destructive" data-testid="server-error">
            <template v-for="(p, i) in parts(flow.error)" :key="i"><code v-if="p.code" :class="CODE">{{ p.text }}</code><template v-else>{{ p.text }}</template></template>
          </p>
          <UiButton class="mt-3" size="sm" data-testid="server-retry" @click="connect()">Try again</UiButton>
        </div>

        <!-- What is there. -->
        <template v-else-if="c">
          <p class="flex items-center gap-2 pb-3 text-[13px]" data-testid="server-connected"><Check :size="14" class="text-success" />Connected as {{ c.user }} to {{ c.hostname || shown(c.target) }}.</p>
          <dl :class="LIST" class="text-[13px]" data-testid="server-found">
            <div :class="ROW" class="min-h-[40px]"><dt class="w-28 shrink-0 text-muted-foreground">System</dt><dd class="min-w-0 truncate">{{ system }}</dd></div>
            <div :class="ROW" class="min-h-[40px]"><dt class="w-28 shrink-0 text-muted-foreground">Disk</dt><dd class="min-w-0 truncate">{{ disk }}</dd></div>
            <div :class="ROW" class="min-h-[40px]"><dt class="w-28 shrink-0 text-muted-foreground">Docker</dt><dd class="min-w-0 truncate" data-testid="server-docker">{{ docker }}</dd></div>
            <div :class="ROW" class="min-h-[40px]"><dt class="w-28 shrink-0 text-muted-foreground">Reached on</dt><dd class="selectable min-w-0 truncate" data-testid="server-address">{{ reached }}</dd></div>
            <div :class="ROW" class="min-h-[40px]"><dt class="w-28 shrink-0 text-muted-foreground">Bosun</dt><dd class="min-w-0 truncate" data-testid="server-already">{{ already }}</dd></div>
            <div :class="ROW" class="min-h-[40px] items-start py-2.5" data-testid="server-agents">
              <dt class="w-28 shrink-0 text-muted-foreground">Harnesses</dt>
              <dd v-if="c.agents.length" class="flex min-w-0 flex-col gap-1">
                <span v-for="a in c.agents" :key="a.harness" class="flex items-center gap-2" data-testid="server-agent" :data-harness="a.harness">
                  {{ a.name }}<span class="text-muted-foreground">{{ a.version }}</span>
                  <span v-if="signIn(a)" class="flex items-center gap-1.5 text-muted-foreground" data-testid="server-agent-signin" :data-state="signIn(a)!.state">
                    <i v-if="signIn(a)!.state !== 'unknown'" class="size-1.5 rounded-full" :class="signIn(a)!.state === 'in' ? 'bg-success' : 'bg-warning'" />{{ signIn(a)!.text }}
                  </span>
                </span>
              </dd>
              <dd v-else class="min-w-0 text-muted-foreground">None found. Agents there need one; after adding it, install one from Settings › Harnesses on that host.</dd>
            </div>
          </dl>
          <div v-for="p in c.problems" :key="p" class="mt-3 text-[13px] leading-[18px]" data-testid="server-problem">
            <p class="text-destructive"><template v-for="(x, i) in parts(p)" :key="i"><code v-if="x.code" :class="CODE">{{ x.text }}</code><template v-else>{{ x.text }}</template></template></p>
            <UiButton v-for="cmd in commands(p)" :key="cmd" class="mt-1.5" size="xs" variant="ghost" data-testid="server-copy" @click="copy(cmd)"><Copy :size="12" />{{ copied === cmd ? 'Copied' : 'Copy command' }}</UiButton>
          </div>
        </template>
      </template>

      <!-- 3. How it runs: the ways, then where it listens. -->
      <template v-else-if="flow.stage === 'method' && c">
        <div class="flex flex-col gap-2" role="radiogroup" aria-label="How it runs" data-testid="server-methods">
          <div
            v-for="m in cards" :key="m.id" role="radio" :aria-checked="flow.method === m.id" :aria-disabled="!m.available" :tabindex="m.available ? 0 : -1"
            class="rounded-xl border px-4 py-3 text-[13px] leading-[18px] outline-none transition-colors focus-visible:ring-2 focus-visible:ring-ring"
            :class="!m.available ? 'border-dashed border-border' : flow.method === m.id ? 'border-foreground/60 bg-accent' : 'cursor-pointer border-border hover:bg-accent/50'"
            data-testid="server-method" :data-method="m.id" :data-available="m.available"
            @click="choose(m.id, m.available)" @keydown.enter.prevent="choose(m.id, m.available)" @keydown.space.prevent="choose(m.id, m.available)">
            <div class="flex items-center gap-2.5" :class="m.available ? '' : 'opacity-55'">
              <span :class="RADIO" :data-on="flow.method === m.id"><i /></span>
              <span class="text-sm font-medium">{{ m.label }}</span>
              <span v-if="m.recommended" class="rounded-md border border-border px-1.5 text-xs leading-[18px] text-muted-foreground">Recommended</span>
            </div>
            <p class="mt-1 pl-[26px] text-muted-foreground" :class="m.available ? '' : 'opacity-55'">{{ m.detail }}</p>
            <div v-if="!m.available" class="mt-1.5 pl-[26px]" data-testid="server-method-reason">
              <p class="text-muted-foreground"><template v-for="(x, i) in parts(m.reason)" :key="i"><code v-if="x.code" :class="CODE" class="break-words">{{ x.text }}</code><template v-else>{{ x.text }}</template></template></p>
              <UiButton v-for="cmd in commands(m.reason)" :key="cmd" class="mt-1" size="xs" variant="ghost" @click.stop="copy(cmd)"><Copy :size="12" />{{ copied === cmd ? 'Copied' : 'Copy command' }}</UiButton>
            </div>
            <!-- systemd: keep running without a login. -->
            <div v-if="m.id === 'systemd' && flow.method === 'systemd' && linger" class="mt-3 border-t border-border pl-[26px] pt-3" data-testid="server-linger" :data-state="linger.state" @click.stop>
              <label class="flex items-start gap-2" :class="linger.state === 'sudo' ? 'text-muted-foreground' : ''">
                <input type="checkbox" class="mt-0.5" :checked="linger.state === 'on' || flow.linger" :disabled="linger.state !== 'allowed'" data-testid="server-linger-box" @change="flow.linger = ($event.target as HTMLInputElement).checked" />
                <span>{{ linger.label }}<span class="block text-muted-foreground">{{ linger.detail }}</span></span>
              </label>
              <div v-if="linger.state === 'sudo'" class="mt-2 flex flex-wrap items-center gap-2 pl-6">
                <code :class="CODE">{{ linger.command }}</code>
                <UiButton size="xs" variant="ghost" @click="copy(linger.command)"><Copy :size="12" />{{ copied === linger.command ? 'Copied' : 'Copy' }}</UiButton>
                <UiButton size="xs" @click="connect()">Check again</UiButton>
              </div>
            </div>
          </div>
          <button v-if="pairCard && flow.method === 'pair' && !reinstall" type="button" class="self-start text-[13px] text-muted-foreground underline-offset-2 hover:text-foreground hover:underline" data-testid="server-reinstall" @click="reinstall = true">Reinstall instead…</button>
        </div>

        <template v-if="flow.method !== 'pair'">
          <h4 class="pb-2 pt-5" :class="H">Network</h4>
          <div :class="LIST" role="radiogroup" aria-label="Network" data-testid="server-networks">
            <label
              v-for="n in c.networks" :key="n.id" :class="[ROW, n.available ? 'cursor-pointer hover:bg-accent/50' : '']" class="items-start py-2.5 text-[13px] leading-[18px] has-[:focus-visible]:ring-2 has-[:focus-visible]:ring-inset has-[:focus-visible]:ring-ring"
              data-testid="server-network" :data-network="n.id">
              <input v-model="flow.network" type="radio" name="server-network" class="sr-only" :value="n.id" :disabled="!n.available" />
              <span :class="[RADIO, n.available ? '' : 'opacity-55']" class="mt-px" :data-on="flow.network === n.id"><i /></span>
              <span class="min-w-0 flex-1">
                <span class="flex items-center gap-2 text-sm" :class="n.available ? '' : 'opacity-55'">{{ n.label }}<span v-if="n.recommended" class="rounded-md border border-border px-1.5 text-xs leading-[18px] text-muted-foreground">Recommended</span></span>
                <span class="block text-muted-foreground">{{ n.available ? n.detail : n.reason }}</span>
              </span>
              <span v-if="n.available && n.address && n.id !== 'all'" class="selectable shrink-0 font-mono text-xs text-muted-foreground">{{ n.address }}</span>
            </label>
          </div>
          <label class="mt-3 flex items-center gap-3 text-[13px]">
            <span class="text-muted-foreground">Port</span>
            <input v-model.number="flow.port" type="number" min="1024" max="65535" :class="FIELD" class="w-24" data-testid="server-port" />
            <span class="text-faint-foreground">Checked on Review: it must be free there.</span>
          </label>
        </template>
      </template>

      <!-- 4. Review -->
      <template v-else-if="flow.stage === 'review'">
        <div v-if="flow.reviewing" class="flex items-center gap-2.5 text-[13px]" aria-live="polite">
          <LoaderCircle :size="14" class="animate-spin motion-reduce:animate-none" />Checking {{ shown(flow.target) }} again with these choices…
        </div>
        <p v-else-if="flow.error && !r" class="text-[13px] text-destructive" data-testid="server-error">{{ flow.error }}</p>
        <template v-else-if="r">
          <div v-for="b in r.blockers" :key="b" class="mb-3 text-[13px] leading-[18px]" data-testid="server-blocker">
            <p class="text-destructive"><template v-for="(x, i) in parts(b)" :key="i"><code v-if="x.code" :class="CODE">{{ x.text }}</code><template v-else>{{ x.text }}</template></template></p>
            <UiButton v-for="cmd in commands(b)" :key="cmd" class="mt-1.5" size="xs" variant="ghost" data-testid="server-copy" @click="copy(cmd)"><Copy :size="12" />{{ copied === cmd ? 'Copied' : 'Copy command' }}</UiButton>
          </div>
          <h4 :class="H">{{ r.method === 'pair' ? 'What it will do' : `What it will do on ${shown(r.target)}` }}</h4>
          <ol class="flex flex-col gap-1.5 text-[13px] leading-[18px]" data-testid="server-plan">
            <li v-for="(s, i) in r.steps" :key="s" class="flex gap-2.5"><span class="w-3 shrink-0 text-right tabular-nums text-faint-foreground">{{ i + 1 }}</span>{{ s }}</li>
          </ol>
          <template v-if="r.files.length">
            <h4 class="pt-5" :class="H">Where its files go</h4>
            <ul class="flex flex-col gap-1.5 text-[13px] leading-[18px]" data-testid="server-files">
              <li v-for="f in r.files" :key="f" class="flex flex-wrap items-baseline gap-x-2">
                <code v-if="fileParts(f).path" :class="CODE">{{ fileParts(f).path }}</code><span class="text-muted-foreground">{{ fileParts(f).what }}</span>
              </li>
            </ul>
            <p class="mt-2 text-[13px] leading-[18px] text-faint-foreground">Only under the home folder of {{ r.user }}, no sudo. This computer's tokens, keys and vault stay here.</p>
          </template>
          <h4 class="pt-5" :class="H">To remove it later</h4>
          <p class="text-[13px] leading-[18px] text-muted-foreground" data-testid="server-remove-hint">
            Stop and remove… on its row under Hosts (its chats stay unless you delete them), or <code :class="CODE">bosun server remove {{ r.target }}</code>.
          </p>
          <p v-for="w in r.warnings" :key="w" class="mt-3 text-[13px] leading-[18px] text-warning" data-testid="server-warning">{{ w }}</p>
          <p v-if="flow.error" class="mt-3 text-[13px] text-destructive" data-testid="server-error">{{ flow.error }}</p>
        </template>
      </template>

      <!-- 5. Installing, live -->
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
        <pre v-if="log.length" class="selectable scroll mt-3 max-h-40 overflow-y-auto whitespace-pre-wrap break-words rounded-lg bg-muted px-3 py-2 font-mono text-xs leading-[18px] text-muted-foreground" data-testid="server-log">{{ log.join('\n') }}</pre>
        <p v-if="failed || flow.error" class="mt-3 text-[13px] leading-[18px] text-destructive" data-testid="server-error">
          <template v-for="(p, i) in parts(flow.error || job.error)" :key="i"><code v-if="p.code" :class="CODE">{{ p.text }}</code><template v-else>{{ p.text }}</template></template>
        </p>
      </template>

      <!-- 6. Done: its agents, and a bot on it -->
      <template v-else-if="flow.stage === 'done'">
        <p class="pb-3 text-[13px] leading-[18px] text-muted-foreground" data-testid="server-done">
          Paired. It runs on {{ shown(flow.target) }} and is in the sidebar under its name. Its harnesses:
        </p>
        <AgentsSettings v-if="host" :host-key="host.key" compact />
      </template>
    </div>

    <!-- One row of actions: the primary first, Cancel at the end. -->
    <footer class="flex flex-wrap items-center gap-2 border-t border-border px-4 py-3">
      <template v-if="flow.stage === 'machine'">
        <UiButton variant="primary" :disabled="!ready" data-testid="server-connect" @click="connect()">{{ ready ? `Connect to ${shown(flow.target)}` : 'Connect' }}</UiButton>
      </template>
      <template v-else-if="flow.stage === 'connect'">
        <UiButton v-if="!flow.refused && !flow.unknownKey && !flow.error" variant="primary" :disabled="!connected" data-testid="server-next" @click="flow.stage = 'method'">Next</UiButton>
        <UiButton data-testid="server-back" @click="goTo('machine')">Back</UiButton>
      </template>
      <template v-else-if="flow.stage === 'method'">
        <UiButton variant="primary" :disabled="!canReview" data-testid="server-next" @click="review()">Review</UiButton>
        <UiButton data-testid="server-back" @click="goTo('connect')">Back</UiButton>
      </template>
      <template v-else-if="flow.stage === 'review'">
        <UiButton variant="primary" :disabled="!r || r.blockers.length > 0 || flow.reviewing" data-testid="server-install" @click="install">{{ r?.method === 'pair' ? 'Pair it' : 'Install' }}</UiButton>
        <UiButton data-testid="server-back" @click="goTo('method')">Back</UiButton>
      </template>
      <template v-else-if="flow.stage === 'installing'">
        <template v-if="failed || flow.error">
          <UiButton variant="primary" data-testid="server-retry" @click="connect()">Check again</UiButton>
          <UiButton data-testid="server-back" @click="flow.stage = 'method'">Change how it runs</UiButton>
        </template>
        <template v-else-if="running">
          <UiButton :disabled="cancelling" data-testid="server-cancel" @click="cancel">Cancel install</UiButton>
          <UiButton variant="ghost" data-testid="server-hide" @click="closeFlow">Hide</UiButton>
          <span class="text-[13px] text-muted-foreground">Hidden, it goes on and pairs by itself.</span>
        </template>
      </template>
      <template v-else-if="flow.stage === 'done'">
        <UiButton variant="primary" :disabled="!host" data-testid="server-create-bot" @click="makeBot">Make an agent on {{ hostName }}</UiButton>
        <UiButton data-testid="server-finish" @click="closeFlow">Done</UiButton>
      </template>
      <UiButton v-if="!['done', 'installing'].includes(flow.stage) || failed" variant="ghost" class="ml-auto" data-testid="server-cancel-flow" @click="closeFlow">Cancel</UiButton>
    </footer>
  </section>
</template>
