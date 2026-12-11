<script setup lang="ts">
// Hosts: the machines this app talks to. This Mac is always there; others are added with a pairing link.
import { UiButton } from '@bosun/ui'
import { X } from 'lucide-vue-next'
import { computed, ref } from 'vue'
import { app, forgetHost, pairHost } from '../store'

const link = ref('')
const error = ref('')
const busy = ref(false)
const local = computed(() => app.hosts.find((h) => h.local) ?? null)
const STATE: Record<string, string> = { open: 'Online', connecting: 'Connecting', closed: 'Offline', unauthorized: 'Link no longer works' }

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

// ---- a link for this Mac ----
const address = ref('')
const note = ref('')
async function copyLink(): Promise<void> {
  note.value = ''
  if (!local.value) return
  try {
    const r = await local.value.client.call('host.pair_link', address.value.trim() ? { address: address.value.trim() } : undefined)
    await navigator.clipboard.writeText(r.link)
    note.value = r.loopback_only
      ? 'Copied. This Mac only listens to itself right now: start bosund with BOSUN_BIND=0.0.0.0 before other machines can use the link.'
      : 'Copied. Paste it into Bosun on the other machine. Anyone with the link can use this host.'
  } catch (e) {
    note.value = (e as Error).message
  }
}
const field = 'selectable h-8 min-w-0 flex-1 rounded-lg border border-input bg-transparent px-2.5 outline-none placeholder:text-faint-foreground focus:border-ring'
</script>

<template>
  <section class="mt-6" data-testid="hosts">
    <h3 class="font-medium">Hosts</h3>
    <p class="mt-0.5 mb-3 text-[13px] leading-[18px] text-muted-foreground">Machines that run your bots. Each keeps its own bots, chats and secrets.</p>
    <div class="mb-3 divide-y divide-border rounded-xl border border-border">
      <div v-for="h in app.hosts" :key="h.key" class="flex h-11 items-center gap-3 px-4" data-testid="host-row" :data-host="h.info?.name">
        <i class="size-1.5 shrink-0 rounded-full" :class="h.state === 'open' ? 'bg-success' : 'bg-faint-foreground'" />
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
    <form v-if="local" class="mt-2 flex gap-2" @submit.prevent="copyLink">
      <input v-model="address" :class="field" placeholder="This Mac&#39;s address for others, like its Tailscale name" aria-label="This Mac&#39;s address" data-testid="host-address" />
      <UiButton type="submit" data-testid="host-copy-link">Copy link for this Mac</UiButton>
    </form>
    <p v-if="note" class="mt-2 text-[13px] leading-[18px] text-muted-foreground" data-testid="host-note">{{ note }}</p>
  </section>
</template>
