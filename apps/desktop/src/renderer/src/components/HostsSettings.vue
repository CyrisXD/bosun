<script setup lang="ts">
// Two pages of Settings → Machines. Hosts (`part="hosts"`): the machines this app talks to. This
// Mac is always there; others are added over SSH ("Add a server", which installs Bosun there) or
// from a pairing link copied on that machine. A server added over SSH can be stopped and removed
// from its machine again. Devices
// (`part="devices"`): the devices paired with this Mac, each with its own access that can be taken
// away, and pairing another one by picking how it reaches this Mac (Tailscale, or this network).
// Nothing is typed.
import type { Device, NetworkOption, NetworkStatus } from '@bosun/client'
import { UiButton } from '@bosun/ui'
import type { Server } from '@bosun/client'
import { Check, ClipboardPaste, LoaderCircle, Plus, Smartphone, X } from 'lucide-vue-next'
import { computed, onBeforeUnmount, ref, watch } from 'vue'
import { qr } from '../lib/qr'
import { shortTime } from '@bosun/ui/lib/time'
import { EMPTY, ICON, LIST, ROW } from '../lib/botEdit'
import { flow, forgetServer, loadServers, openFlow, removeServer } from '../lib/addServer'
import { app, dropServerHost, forgetHost, onChanged, pairHost, setDeviceShells } from '../store'
import AddServer from './AddServer.vue'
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

// ---- servers this Mac installed over SSH: stop and remove them there ----
watch(() => local.value?.state, (s) => void (props.part === 'hosts' && s === 'open' && loadServers()), { immediate: true })
const serverOf = (id?: string): Server | null => (id ? flow.servers.find((s) => s.host_id === id) ?? null : null)
/** The host whose "Stop and remove" question is open, its "delete data" box, and the answer. */
const removing = ref('')
const deleteData = ref(false)
const removeBusy = ref(false)
const removeError = ref('')
function askRemove(key: string): void {
  removing.value = removing.value === key ? '' : key
  deleteData.value = false
  removeError.value = ''
}
async function stopAndRemove(key: string, server: Server): Promise<void> {
  removeBusy.value = true
  removeError.value = ''
  try {
    await removeServer(server, deleteData.value)
    dropServerHost(key)
    removing.value = ''
  } catch (e) {
    removeError.value = (e as Error).message
  } finally {
    removeBusy.value = false
  }
}
/** The machine is gone: drop the record and the host here, without contacting it. */
async function forget(key: string, server: Server): Promise<void> {
  removeError.value = ''
  try {
    await forgetServer(server)
    dropServerHost(key)
    removing.value = ''
  } catch (e) {
    removeError.value = (e as Error).message
  }
}

// ---- how other devices reach this Mac ----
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

// ---- a link for this Mac: works once, for 15 minutes ----
const making = ref(false)
const note = ref('')
const made = ref<{ link: string; expires_at: number; loopback_only: boolean } | null>(null)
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

// ---- devices paired with this Mac ----
const devices = computed(() => local.value?.devices ?? [])
/** The device whose "Revoke" waits for a second click. */
const revoking = ref('')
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
  <SettingsGroup v-if="part === 'hosts'" hint="Machines that run your bots. Each keeps its own bots, chats and secrets.">
    <div :class="LIST">
      <template v-for="h in app.hosts" :key="h.key">
      <div :class="ROW" data-testid="host-row" :data-host="h.info?.name" :data-state="h.state">
        <i class="size-1.5 shrink-0 rounded-full" :class="h.state === 'open' ? 'bg-success' : h.state === 'unauthorized' ? 'bg-destructive' : 'bg-faint-foreground'" />
        <span class="min-w-0 flex-1 truncate">{{ h.info?.name ?? h.url.replace(/^wss?:\/\/|\/rpc$/g, '') }}</span>
        <span class="shrink-0 truncate text-[13px] text-muted-foreground">{{ [h.local ? 'This Mac' : h.url.replace(/^wss?:\/\/|\/rpc$/g, ''), STATE[h.state]].join(' · ') }}</span>
        <UiButton v-if="!h.local && serverOf(h.info?.id)" size="xs" variant="ghost" data-testid="host-server-remove" :aria-expanded="removing === h.key" @click="askRemove(h.key)">Stop and remove…</UiButton>
        <button v-if="!h.local" type="button" :class="ICON" :aria-label="`Remove ${h.info?.name ?? 'host'}`" @click="forgetHost(h.key)"><X :size="14" /></button>
      </div>
        <div v-if="removing === h.key && serverOf(h.info?.id)" class="flex flex-col gap-2.5 px-4 py-3 text-[13px] leading-[18px]" data-testid="host-server-confirm">
          <p>Stop Bosun on {{ serverOf(h.info?.id)!.target }} and remove {{ h.info?.name ?? 'it' }} from this app? Its bots and chats stay on that machine unless you delete them.</p>
          <label class="flex items-center gap-2 text-muted-foreground">
            <input v-model="deleteData" type="checkbox" data-testid="host-server-delete-data" />Also delete its bots, chats and settings there
          </label>
          <p v-if="removeError" class="text-destructive" data-testid="host-server-error">{{ removeError }}</p>
          <div class="flex items-center gap-2">
            <UiButton size="sm" variant="destructive" :disabled="removeBusy" data-testid="host-server-stop" @click="stopAndRemove(h.key, serverOf(h.info?.id)!)">
              <LoaderCircle v-if="removeBusy" :size="13" class="animate-spin motion-reduce:animate-none" />{{ deleteData ? 'Stop, remove and delete' : 'Stop and remove' }}
            </UiButton>
            <UiButton v-if="removeError || h.state !== 'open'" size="sm" variant="ghost" :disabled="removeBusy" data-testid="host-server-forget" @click="forget(h.key, serverOf(h.info?.id)!)">Forget without contacting</UiButton>
            <UiButton size="sm" variant="ghost" @click="removing = ''">Cancel</UiButton>
          </div>
        </div>
      </template>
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
  </SettingsGroup>

    <SettingsGroup v-if="part === 'devices' && local" title="Devices paired with this Mac" hint="Phones and computers that can use this Mac's bots. Each has its own access.">
      <p v-if="!devices.length" :class="EMPTY" data-testid="devices-empty">None yet. Pair one below.</p>
      <div v-else :class="LIST" data-testid="devices">
        <div v-for="d in devices" :key="d.id" :class="ROW" data-testid="device-row" :data-device="d.name" :data-online="d.online">
          <i class="size-1.5 shrink-0 rounded-full" :class="d.online ? 'bg-success' : 'bg-faint-foreground'" />
          <span class="min-w-0 flex-1 truncate">{{ d.name }}</span>
          <span class="shrink-0 text-[13px] text-muted-foreground" data-testid="device-seen">{{ d.online ? 'Online' : shortTime(d.last_seen) === 'now' ? 'Seen just now' : `Seen ${shortTime(d.last_seen)} ago` }}</span>
          <UiButton size="xs" :variant="revoking === d.id ? 'destructive' : 'ghost'" data-testid="device-revoke" @click="revoke(d)" @blur="revoking = ''">{{ revoking === d.id ? 'Take its access away?' : 'Revoke' }}</UiButton>
        </div>
      </div>
    </SettingsGroup>

    <SettingsGroup v-if="part === 'devices' && local" title="What paired devices may do">
      <div :class="LIST">
        <SettingsRow label="Allow shells from paired devices" hint="A paired phone or computer may open an interactive terminal on this Mac. Off: only this Mac opens one. Run commands from project settings are not affected.">
          <input
            type="checkbox" class="switch" :checked="local.settings?.device_shells === true" aria-label="Allow shells from paired devices" data-testid="device-shells"
            @change="setDeviceShells(($event.target as HTMLInputElement).checked)" />
        </SettingsRow>
      </div>
    </SettingsGroup>

    <SettingsGroup v-if="part === 'devices' && local" title="Pair a phone or another computer" hint="Pick how it will reach this Mac. Bosun listens there for paired devices only.">
      <div v-if="net" class="flex flex-col gap-2" role="radiogroup" aria-label="How it reaches this Mac" data-testid="pair-options">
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
        <p v-if="!net.options.length && net.tailscale === 'running'" :class="EMPTY">This Mac has no address other devices can reach right now.</p>
        <p v-if="net.error" class="text-[13px] text-destructive" data-testid="pair-net-error">{{ net.error }}</p>
        <div class="flex items-center gap-3 pt-1">
          <UiButton variant="primary" :disabled="!chosen || making" data-testid="pair-make" @click="makeLink">
            <LoaderCircle v-if="making" :size="14" class="animate-spin motion-reduce:animate-none" />{{ made ? 'Make a new code' : 'Show pairing code' }}
          </UiButton>
          <span v-if="listeningOn" class="min-w-0 flex-1 truncate text-[13px] text-muted-foreground" data-testid="pair-listening">Paired devices reach this Mac at {{ listeningOn.address }}.</span>
          <UiButton v-if="listeningOn" size="sm" variant="ghost" data-testid="pair-stop" @click="stopListening">Stop</UiButton>
        </div>
      </div>
      <p v-else :class="EMPTY">Looking for this Mac's addresses…</p>
      <div v-if="made && code" class="mt-3 flex items-start gap-4 rounded-xl border border-border p-4" data-testid="pair-card">
        <svg :viewBox="`0 0 ${code.size} ${code.size}`" class="size-40 shrink-0 rounded-md" shape-rendering="crispEdges" role="img" aria-label="QR code of the pairing link" data-testid="pair-qr">
          <rect :width="code.size" :height="code.size" fill="#fff" />
          <path :d="code.path" fill="#000" />
        </svg>
        <div class="min-w-0 text-[13px] leading-[18px] text-muted-foreground">
          <p class="text-foreground">{{ chosen?.phone ? 'Scan this with the Bosun phone app, or copy the link for Bosun on another computer.' : 'Copy the link, then on the other computer: Settings, Hosts, Add copied host.' }}</p>
          <p class="mt-1" data-testid="pair-expires">It works once, for the next {{ minutesLeft }} {{ minutesLeft === 1 ? 'minute' : 'minutes' }}. The device that uses it gets its own access, which you can revoke above.</p>
          <UiButton class="mt-2.5" size="sm" data-testid="pair-copy" @click="copyLink">Copy link</UiButton>
        </div>
      </div>
      <p v-if="note" class="mt-2 text-[13px] leading-[18px] text-muted-foreground" data-testid="host-note">{{ note }}</p>
    </SettingsGroup>
  </div>
</template>
