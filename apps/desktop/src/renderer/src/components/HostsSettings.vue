<script setup lang="ts">
// Hosts: the machines this app talks to. This Mac is always there; others are added with a pairing
// link. Below: a link (and QR code) that pairs another device with this Mac, and the devices that
// have paired, each with its own access that can be taken away.
import type { Device } from '@bosun/client'
import { UiButton } from '@bosun/ui'
import { X } from 'lucide-vue-next'
import { computed, onBeforeUnmount, ref } from 'vue'
import { qr } from '../lib/qr'
import { shortTime } from '@bosun/ui/lib/time'
import { app, forgetHost, pairHost } from '../store'

const link = ref('')
const error = ref('')
const busy = ref(false)
const local = computed(() => app.hosts.find((h) => h.local) ?? null)
const STATE: Record<string, string> = { open: 'Online', connecting: 'Connecting', closed: 'Offline', unauthorized: 'Access was revoked there' }

async function add(): Promise<void> {
  error.value = ''
  busy.value = true
  try {
    await pairHost(link.value)
    link.value = ''
  } catch (e) {
    error.value = (e as Error).message
  } finally {
    busy.value = false
  }
}

// ---- a link for this Mac: works once, for 15 minutes ----
const address = ref('')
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
async function makeLink(): Promise<void> {
  note.value = ''
  if (!local.value) return
  try {
    made.value = await local.value.client.call('host.pair_link', address.value.trim() ? { address: address.value.trim() } : undefined)
  } catch (e) {
    made.value = null
    note.value = (e as Error).message
  }
}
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
const field = 'selectable h-8 min-w-0 flex-1 rounded-lg border border-input bg-transparent px-2.5 outline-none placeholder:text-faint-foreground focus:border-ring'
</script>

<template>
  <section class="mt-6" data-testid="hosts">
    <h3 class="font-medium">Hosts</h3>
    <p class="mt-0.5 mb-3 text-[13px] leading-[18px] text-muted-foreground">Machines that run your bots. Each keeps its own bots, chats and secrets.</p>
    <div class="mb-3 divide-y divide-border rounded-xl border border-border">
      <div v-for="h in app.hosts" :key="h.key" class="flex h-11 items-center gap-3 px-4" data-testid="host-row" :data-host="h.info?.name" :data-state="h.state">
        <i class="size-1.5 shrink-0 rounded-full" :class="h.state === 'open' ? 'bg-success' : h.state === 'unauthorized' ? 'bg-destructive' : 'bg-faint-foreground'" />
        <span class="min-w-0 flex-1 truncate">{{ h.info?.name ?? h.url.replace(/^wss?:\/\/|\/rpc$/g, '') }}</span>
        <span class="shrink-0 truncate text-[13px] text-muted-foreground">{{ [h.local ? 'This Mac' : h.url.replace(/^wss?:\/\/|\/rpc$/g, ''), STATE[h.state]].join(' · ') }}</span>
        <button v-if="!h.local" type="button" class="grid size-6 shrink-0 place-items-center rounded-md text-muted-foreground hover:bg-accent hover:text-foreground" :aria-label="`Remove ${h.info?.name ?? 'host'}`" @click="forgetHost(h.key)"><X :size="14" /></button>
      </div>
    </div>
    <form class="flex gap-2" @submit.prevent="add">
      <input v-model="link" type="password" :class="field" placeholder="Paste a pairing link from another machine" aria-label="Pairing link" autocomplete="off" data-testid="host-link" />
      <UiButton variant="primary" type="submit" :disabled="!link.trim() || busy" data-testid="host-add">Add host</UiButton>
    </form>
    <p v-if="error" class="mt-2 text-[13px] text-destructive" data-testid="host-error">{{ error }}</p>

    <template v-if="local">
      <h3 class="mt-7 font-medium">Devices paired with this Mac</h3>
      <p class="mt-0.5 mb-3 text-[13px] leading-[18px] text-muted-foreground">Other machines and phones that can use this Mac's bots. Each has its own access; revoking one leaves the others alone.</p>
      <p v-if="!devices.length" class="mb-3 text-[13px] text-muted-foreground" data-testid="devices-empty">None yet.</p>
      <div v-else class="mb-3 divide-y divide-border rounded-xl border border-border" data-testid="devices">
        <div v-for="d in devices" :key="d.id" class="flex h-11 items-center gap-3 px-4" data-testid="device-row" :data-device="d.name" :data-online="d.online">
          <i class="size-1.5 shrink-0 rounded-full" :class="d.online ? 'bg-success' : 'bg-faint-foreground'" />
          <span class="min-w-0 flex-1 truncate">{{ d.name }}</span>
          <span class="shrink-0 text-[13px] text-muted-foreground" data-testid="device-seen">{{ d.online ? 'Online' : shortTime(d.last_seen) === 'now' ? 'Seen just now' : `Seen ${shortTime(d.last_seen)} ago` }}</span>
          <UiButton size="xs" :variant="revoking === d.id ? 'destructive' : 'ghost'" data-testid="device-revoke" @click="revoke(d)" @blur="revoking = ''">{{ revoking === d.id ? 'Take its access away?' : 'Revoke' }}</UiButton>
        </div>
      </div>
      <form class="flex gap-2" @submit.prevent="makeLink">
        <input v-model="address" :class="field" placeholder="This Mac&#39;s address for others, like its Tailscale name" aria-label="This Mac&#39;s address" data-testid="host-address" />
        <UiButton type="submit" data-testid="pair-make">{{ made ? 'Make another link' : 'Make a pairing link' }}</UiButton>
      </form>
      <div v-if="made && code" class="mt-3 flex items-start gap-4 rounded-xl border border-border p-4" data-testid="pair-card">
        <svg :viewBox="`0 0 ${code.size} ${code.size}`" class="size-40 shrink-0 rounded-md" shape-rendering="crispEdges" role="img" aria-label="QR code of the pairing link" data-testid="pair-qr">
          <rect :width="code.size" :height="code.size" fill="#fff" />
          <path :d="code.path" fill="#000" />
        </svg>
        <div class="min-w-0 text-[13px] leading-[18px] text-muted-foreground">
          <p class="text-foreground">Scan this with the phone app, or copy the link into Bosun on another machine.</p>
          <p class="mt-1" data-testid="pair-expires">It works once, for the next {{ minutesLeft }} {{ minutesLeft === 1 ? 'minute' : 'minutes' }}. The device that uses it gets its own access, which you can revoke above.</p>
          <p v-if="made.loopback_only" class="mt-1" data-testid="pair-loopback">This Mac only listens to itself right now: start bosund with BOSUN_BIND=0.0.0.0 before other devices can reach it.</p>
          <UiButton class="mt-2.5" size="sm" data-testid="pair-copy" @click="copyLink">Copy link</UiButton>
        </div>
      </div>
      <p v-if="note" class="mt-2 text-[13px] leading-[18px] text-muted-foreground" data-testid="host-note">{{ note }}</p>
    </template>
  </section>
</template>
