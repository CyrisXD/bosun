<script setup lang="ts">
// Two pages of Settings → Machines. Hosts (`part="hosts"`): the machines this app talks to. This
// Mac is always there; others are added over SSH ("Add a server", which installs Bosun there) or
// from a pairing link copied on that machine. Each other host has a red X: its dialog removes the
// connection, or for a server added over SSH also stops Bosun there or removes it completely. Devices
// (`part="devices"`): the devices paired with this computer, each with its own access that can be taken
// away, and pairing another one by picking how it reaches this computer (Tailscale, or this network).
// Nothing is typed.
import type { Device, NetworkOption, NetworkStatus } from '@bosun/client'
import { UiButton } from '@bosun/ui'
import type { Server } from '@bosun/client'
import { Check, ClipboardPaste, LoaderCircle, Plus, Smartphone, X } from 'lucide-vue-next'
import { computed, onBeforeUnmount, ref, watch } from 'vue'
import { qr } from '../lib/qr'
import { shortTime } from '@bosun/ui/lib/time'
import { EMPTY, LIST, ROW } from '../lib/botEdit'
import { connect, flow, loadServers, openFlow } from '../lib/addServer'
import { compareVersions } from '../../../main/version'
import { app, linkErrors, managedHere, onChanged, pairHost, setDeviceShells } from '../store'
import AddServer from './AddServer.vue'
import RemoveHostDialog from './RemoveHostDialog.vue'
import SettingsGroup from './settings/SettingsGroup.vue'
import SettingsRow from './SettingsRow.vue'

const props = defineProps<{ part: 'hosts' | 'devices' }>()
const error = ref('')
const busy = ref(false)
const local = computed(() => app.hosts.find((h) => h.local) ?? null)
const STATE: Record<string, string> = { open: 'Online', connecting: 'Connecting', closed: 'Offline', unauthorized: 'Access was revoked there' }

/** Add the host whose pairing link is on the clipboard (copied on that machine). */
async function add(): Promise<void> {
  error.value = ''
  busy.value = true
  try {
    const link = await window.bosunShell.copiedPairLink()
    if (!link) throw new Error('No pairing link is copied. On the other machine: Settings, Devices, pick how to reach it, then Copy link.')
    await pairHost(link)
  } catch (e) {
    error.value = (e as Error).message
  } finally {
    busy.value = false
  }
}

// ---- servers this computer installed over SSH: stop and remove them there ----
watch(() => local.value?.state, (s) => void (props.part === 'hosts' && s === 'open' && loadServers()), { immediate: true })
const serverOf = (id?: string): Server | null => (id ? flow.servers.find((s) => s.host_id === id) ?? null : null)
/** Bosun there is older than on this computer: a server added from here is updated from here. */
const older = (h: (typeof app.hosts)[number]): boolean => !h.local && !!h.info?.version && !!local.value?.info?.version && compareVersions(h.info.version, local.value.info.version) < 0
function update(server: Server): void {
  openFlow()
  if (flow.stage === 'machine') void connect(server.target)
}
/** The host whose Remove dialog is open. */
const removing = ref('')
const removingHost = computed(() => app.hosts.find((h) => h.key === removing.value) ?? null)

// ---- how other devices reach this computer ----
const net = ref<NetworkStatus | null>(null)
const choice = ref('')
const chosen = computed(() => net.value?.options.find((o) => o.ip === choice.value) ?? null)
async function loadNet(): Promise<void> {
  if (!local.value) return
  net.value = await local.value.client.call('host.network').catch(() => null)
  const opts = net.value?.options ?? []
  // Keep the pick; else where it listens now; else the first way a phone can use.
  if (!opts.some((o) => o.ip === choice.value)) choice.value = (opts.find((o) => o.ip === net.value?.listening) ?? opts.find((o) => o.phone) ?? opts[0])?.ip ?? ''
}
watch(() => local.value?.key, () => void (props.part === 'devices' && loadNet()), { immediate: true })
const stopWatch = onChanged((key, topic) => {
  if (props.part === 'devices' && key === local.value?.key && (topic === 'network' || topic === '*')) void loadNet()
})
onBeforeUnmount(stopWatch)
const describe = (o: NetworkOption): string =>
  o.kind === 'tailscale' ? 'Phone or computer, from anywhere on your tailnet.' : 'Another computer on the same Wi-Fi. The phone app needs Tailscale.'
const listeningHere = computed(() => !!net.value && (net.value.listening === 'all' || net.value.listening === choice.value))
const listeningOn = computed(() => net.value?.options.find((o) => o.ip === net.value?.listening) ?? null)
const openTailscale = (): void => void window.bosunShell.openExternal('https://tailscale.com/download')
async function stopListening(): Promise<void> {
  made.value = null
  net.value = (await local.value?.client.call('host.listen', { ip: null }).catch((e: Error) => ((note.value = e.message), null))) ?? net.value
}

// ---- a link for this computer: works once, for 15 minutes ----
const making = ref(false)
const note = ref('')
const made = ref<{ link: string; expires_at: number; loopback_only: boolean; warning: string | null } | null>(null)
const code = computed(() => (made.value ? qr(made.value.link) : null))
const now = ref(Date.now())
const clock = window.setInterval(() => {
  now.value = Date.now()
  if (made.value && made.value.expires_at <= now.value) made.value = null
}, 1000)
onBeforeUnmount(() => window.clearInterval(clock))
const minutesLeft = computed(() => (made.value ? Math.max(1, Math.ceil((made.value.expires_at - now.value) / 60_000)) : 0))
/** Listen on the picked address (if it does not already), then make a link to it. */
async function makeLink(): Promise<void> {
  note.value = ''
  const o = chosen.value
  if (!local.value || !o) return
  making.value = true
  try {
    if (!listeningHere.value) net.value = await local.value.client.call('host.listen', { ip: o.ip })
    made.value = await local.value.client.call('host.pair_link', { address: o.address })
  } catch (e) {
    made.value = null
    note.value = (e as Error).message
  } finally {
    making.value = false
  }
}
// A link is for one address: picking another one needs a new link.
watch(choice, () => (made.value = null))
async function copyLink(): Promise<void> {
  if (!made.value) return
  await navigator.clipboard.writeText(made.value.link)
  note.value = 'Copied.'
}

// ---- devices paired with this computer ----
const devices = computed(() => local.value?.devices ?? [])
/** The device whose "Revoke" waits for a second click. */
const revoking = ref('')
/** A device's name by id; a device that added others and is gone shows as "a removed device". */
function adderName(id: string): string {
  return devices.value.find((x) => x.id === id)?.name ?? 'a removed device'
}
async function setFull(d: Device, on: boolean): Promise<void> {
  await local.value?.client.call('device.set_full_control', { id: d.id, on }).catch((e: unknown) => (note.value = (e as Error).message))
}
async function revoke(d: Device): Promise<void> {
  if (revoking.value !== d.id) {
    revoking.value = d.id
    return
  }
  revoking.value = ''
  await local.value?.client.call('device.revoke', { id: d.id }).catch((e: unknown) => (note.value = (e as Error).message))
}
</script>

<template>
  <div data-testid="hosts" :data-part="part">
  <SettingsGroup v-if="part === 'hosts'" hint="Machines that run your agents. Each keeps its own agents, chats and secrets.">
    <div :class="LIST">
      <div v-for="h in app.hosts" :key="h.key" :class="ROW" data-testid="host-row" :data-host="h.info?.name" :data-state="h.state">
        <i class="size-1.5 shrink-0 rounded-full" :class="h.state === 'open' ? 'bg-success' : h.state === 'unauthorized' ? 'bg-destructive' : 'bg-faint-foreground'" />
        <span class="min-w-0 flex-1 truncate">{{ h.info?.name ?? h.url.replace(/^wss?:\/\/|\/rpc$/g, '') }}</span>
        <span class="shrink-0 truncate text-[13px] text-muted-foreground">{{ [h.local ? 'This computer' : h.url.replace(/^wss?:\/\/|\/rpc$/g, ''), STATE[h.state]].join(' · ') }}</span>
        <span v-if="managedHere(h)" class="shrink-0 text-[13px] text-success" data-testid="host-managed" title="Bosun on this computer can manage its agents">Managed here</span>
        <span v-else-if="linkErrors[h.key]" class="shrink-0 cursor-help text-[13px] text-warning" data-testid="host-link-error" :title="linkErrors[h.key]">Not managed here</span>
        <template v-if="older(h)">
          <UiButton v-if="serverOf(h.info?.id)" size="xs" data-testid="host-update" :title="`Bosun there is ${h.info?.version}. Install ${local?.info?.version} over it; its chats and settings stay.`" @click="update(serverOf(h.info?.id)!)">Update</UiButton>
          <span v-else class="shrink-0 cursor-help text-[13px] text-warning" data-testid="host-older" :title="`Bosun there is ${h.info?.version}; this computer has ${local?.info?.version}. Update it on that machine.`">Older version</span>
        </template>
        <button
          v-if="!h.local" type="button" data-testid="host-remove" :aria-label="`Remove ${h.info?.name ?? 'host'}`"
          class="grid size-7 shrink-0 place-items-center rounded-lg bg-destructive/12 text-destructive transition-colors hover:bg-destructive hover:text-white"
          @click="removing = h.key"><X :size="15" :stroke-width="2.25" /></button>
      </div>
    </div>
    <AddServer v-if="flow.stage !== 'closed' && !flow.hidden" />
    <div v-else class="flex flex-wrap items-center gap-2 pt-3">
      <button v-if="flow.hidden" type="button" class="flex basis-full items-center gap-2 pb-1 text-left text-[13px] text-muted-foreground hover:text-foreground" data-testid="server-shown" @click="openFlow">
        <LoaderCircle :size="13" class="animate-spin motion-reduce:animate-none" />Installing on {{ flow.target.replace(/^[^@]*@/, '') }}… Show
      </button>
      <UiButton variant="primary" data-testid="server-add" @click="openFlow"><Plus :size="14" />Add a server</UiButton>
      <UiButton :disabled="busy" data-testid="host-add" @click="add">
        <LoaderCircle v-if="busy" :size="14" class="animate-spin motion-reduce:animate-none" /><ClipboardPaste v-else :size="14" />Add copied host
      </UiButton>
      <span class="min-w-0 basis-full text-[13px] leading-[18px] text-muted-foreground">Add a server installs Bosun on a Mac or Linux machine over SSH. Add copied host takes a pairing link copied on a machine that already runs it.</span>
    </div>
    <p v-if="error" class="mt-2 text-[13px] text-destructive" data-testid="host-error">{{ error }}</p>
    <RemoveHostDialog :host="removingHost" :server="serverOf(removingHost?.info?.id)" @close="removing = ''" />
  </SettingsGroup>

    <SettingsGroup v-if="part === 'devices' && local" title="Devices paired with this computer" hint="Phones and computers that can use this computer's agents. Each has its own access.">
      <p v-if="!devices.length" :class="EMPTY" data-testid="devices-empty">None yet. Pair one below.</p>
      <div v-else :class="LIST" data-testid="devices">
        <div v-for="d in devices" :key="d.id" :class="ROW" data-testid="device-row" :data-device="d.name" :data-online="d.online">
          <i class="size-1.5 shrink-0 rounded-full" :class="d.online ? 'bg-success' : 'bg-faint-foreground'" />
          <span class="min-w-0 flex-1 truncate">
            {{ d.name }}<span v-if="d.added_by" class="text-[13px] text-muted-foreground" data-testid="device-added-by"> · added by {{ adderName(d.added_by) }}</span>
          </span>
          <label class="flex shrink-0 items-center gap-1.5 text-[13px] text-muted-foreground" title="Off: it can chat, answer cards and read, but not run commands or shells, change settings, or pair devices.">
            Full control
            <input type="checkbox" class="switch" :checked="d.full_control" :aria-label="`Full control for ${d.name}`" data-testid="device-full" @change="setFull(d, ($event.target as HTMLInputElement).checked)" />
          </label>
          <span class="shrink-0 text-[13px] text-muted-foreground" data-testid="device-seen">{{ d.online ? 'Online' : shortTime(d.last_seen) === 'now' ? 'Seen just now' : `Seen ${shortTime(d.last_seen)} ago` }}</span>
          <UiButton size="xs" :variant="revoking === d.id ? 'destructive' : 'ghost'" data-testid="device-revoke" @click="revoke(d)" @blur="revoking = ''">{{ revoking === d.id ? 'Take its access away?' : 'Revoke' }}</UiButton>
        </div>
      </div>
    </SettingsGroup>

    <SettingsGroup v-if="part === 'devices' && local" title="What paired devices may do">
      <div :class="LIST">
        <SettingsRow label="Allow shells from paired devices" hint="A paired phone or computer may open an interactive terminal on this computer. Off: only this computer opens one. Run commands from project settings are not affected.">
          <input
            type="checkbox" class="switch" :checked="local.settings?.device_shells === true" aria-label="Allow shells from paired devices" data-testid="device-shells"
            @change="setDeviceShells(($event.target as HTMLInputElement).checked)" />
        </SettingsRow>
      </div>
    </SettingsGroup>

    <SettingsGroup v-if="part === 'devices' && local" title="Pair a phone or another computer" hint="Pick how it will reach this computer. Bosun listens there for paired devices only.">
      <div v-if="net" class="flex flex-col gap-2" role="radiogroup" aria-label="How it reaches this computer" data-testid="pair-options">
        <button
          v-for="o in net.options" :key="o.ip" type="button" role="radio" :aria-checked="o.ip === choice" data-testid="pair-option" :data-kind="o.kind"
          class="flex items-start gap-3 rounded-xl border px-3.5 py-3 text-left transition-colors" :class="o.ip === choice ? 'border-ring bg-accent' : 'border-border hover:bg-accent/50'"
          @click="choice = o.ip">
          <span class="mt-0.5 grid size-4 shrink-0 place-items-center rounded-full border" :class="o.ip === choice ? 'border-primary bg-primary text-primary-foreground' : 'border-input'">
            <Check v-if="o.ip === choice" :size="11" :stroke-width="3" />
          </span>
          <span class="min-w-0 flex-1">
            <span class="flex items-center gap-2">
              <span class="font-medium">{{ o.label }}</span>
              <span v-if="o.phone" class="inline-flex items-center gap-1 rounded-full bg-muted px-1.5 text-xs text-muted-foreground"><Smartphone :size="11" />Phone app</span>
              <span v-if="net.listening === o.ip" class="text-xs text-success" data-testid="pair-option-listening">Listening</span>
            </span>
            <span class="block truncate text-[13px] text-muted-foreground">{{ o.address }}</span>
            <span class="block text-[13px] text-faint-foreground">{{ describe(o) }}</span>
          </span>
        </button>
        <!-- Tailscale is what the phone app needs: say how to get it when it is not there. -->
        <div v-if="net.tailscale !== 'running'" class="flex items-center gap-3 rounded-xl border border-dashed border-border px-3.5 py-3 text-[13px]" data-testid="pair-tailscale" :data-state="net.tailscale">
          <span class="min-w-0 flex-1 text-muted-foreground">
            {{ net.tailscale === 'missing' ? 'Tailscale is not installed. The phone app connects through it, from anywhere, privately.' : 'Tailscale is off. Turn it on, signed in, to pair the phone app.' }}
          </span>
          <UiButton v-if="net.tailscale === 'missing'" size="sm" @click="openTailscale">Get Tailscale</UiButton>
          <UiButton size="sm" variant="ghost" data-testid="pair-recheck" @click="loadNet">Check again</UiButton>
        </div>
        <p v-if="!net.options.length && net.tailscale === 'running'" :class="EMPTY">This computer has no address other devices can reach right now.</p>
        <p v-if="net.error" class="text-[13px] text-destructive" data-testid="pair-net-error">{{ net.error }}</p>
        <div class="flex items-center gap-3 pt-1">
          <UiButton variant="primary" :disabled="!chosen || making" data-testid="pair-make" @click="makeLink">
            <LoaderCircle v-if="making" :size="14" class="animate-spin motion-reduce:animate-none" />{{ made ? 'Make a new code' : 'Show pairing code' }}
          </UiButton>
          <span v-if="listeningOn" class="min-w-0 flex-1 truncate text-[13px] text-muted-foreground" data-testid="pair-listening">Paired devices reach this computer at {{ listeningOn.address }}.</span>
          <UiButton v-if="listeningOn" size="sm" variant="ghost" data-testid="pair-stop" @click="stopListening">Stop</UiButton>
        </div>
      </div>
      <p v-else :class="EMPTY">Looking for this computer's addresses…</p>
      <div v-if="made && code" class="mt-3 flex items-start gap-4 rounded-xl border border-border p-4" data-testid="pair-card">
        <svg :viewBox="`0 0 ${code.size} ${code.size}`" class="size-40 shrink-0 rounded-md" shape-rendering="crispEdges" role="img" aria-label="QR code of the pairing link" data-testid="pair-qr">
          <rect :width="code.size" :height="code.size" fill="#fff" />
          <path :d="code.path" fill="#000" />
        </svg>
        <div class="min-w-0 text-[13px] leading-[18px] text-muted-foreground">
          <p class="text-foreground">{{ chosen?.phone ? 'Scan this with the Bosun phone app, or copy the link for Bosun on another computer.' : 'Copy the link, then on the other computer: Settings, Hosts, Add copied host.' }}</p>
          <p class="mt-1" data-testid="pair-expires">It works once, for the next {{ minutesLeft }} {{ minutesLeft === 1 ? 'minute' : 'minutes' }}. The device that uses it gets its own access, which you can revoke above.</p>
          <p v-if="made.warning" class="mt-1 text-warning" data-testid="pair-warning">{{ made.warning }}</p>
          <UiButton class="mt-2.5" size="sm" data-testid="pair-copy" @click="copyLink">Copy link</UiButton>
        </div>
      </div>
      <p v-if="note" class="mt-2 text-[13px] leading-[18px] text-muted-foreground" data-testid="host-note">{{ note }}</p>
    </SettingsGroup>
  </div>
</template>
