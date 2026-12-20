<script setup lang="ts">
// Add a host: scan the QR code in Settings, Hosts on the Mac, or paste the link.
import { UiButton } from '@bosun/ui'
import { ClipboardPaste, ScanLine } from 'lucide-vue-next'
import { ref } from 'vue'
import TopBar from '../components/TopBar.vue'
import { canScan, scanQr } from '../storage'
import { app, pairHost, pop, top } from '../store'

const link = ref('')
const error = ref('')
const busy = ref(false)

async function add(text = link.value): Promise<void> {
  error.value = ''
  busy.value = true
  try {
    await pairHost(text)
    link.value = ''
    if (top.value?.name === 'pair') pop()
    app.tab = 'home'
  } catch (e) {
    error.value = (e as Error).message
  }
  busy.value = false
}
async function scan(): Promise<void> {
  error.value = ''
  const text = await scanQr()
  if (text) await add(text)
}
async function paste(): Promise<void> {
  try {
    link.value = (await navigator.clipboard.readText()).trim()
  } catch {
    error.value = 'Could not read the clipboard. Paste the link into the field.'
  }
}
</script>

<template>
  <div class="flex h-full flex-col bg-background" data-testid="pair">
    <TopBar title="Add a host" :back="app.hosts.length > 0" />
    <div class="scroll flex-1 overflow-y-auto px-5 pt-6 pb-10">
      <h1 v-if="!app.hosts.length" class="text-[28px] leading-[34px] font-medium">Bosun</h1>
      <p class="mt-2 text-[15px] leading-[21px] text-muted-foreground">
        On your computer, open Bosun, then Settings, Hosts, and make a pairing link. Scan its code or paste the link here. This phone gets its own access, which you can revoke there.
      </p>
      <UiButton v-if="canScan" variant="primary" block class="mt-6 !h-12 !text-[16px]" data-testid="pair-scan" :disabled="busy" @click="scan">
        <ScanLine :size="18" :stroke-width="1.75" class="mr-2" />Scan the code
      </UiButton>
      <label class="mt-6 block text-[13px] text-muted-foreground" for="pair-link">Pairing link</label>
      <div class="mt-1.5 flex gap-2">
        <input
          id="pair-link" v-model="link" type="text" inputmode="url" autocapitalize="off" autocorrect="off" spellcheck="false" placeholder="bosun://pair/…"
          class="selectable h-12 min-w-0 flex-1 rounded-xl border border-input bg-transparent px-3 outline-none placeholder:text-faint-foreground focus:border-ring" data-testid="pair-link" @keydown.enter="add()" />
        <button type="button" class="press grid size-12 shrink-0 place-items-center rounded-xl border border-input" aria-label="Paste" data-testid="pair-paste" @click="paste">
          <ClipboardPaste :size="18" :stroke-width="1.75" />
        </button>
      </div>
      <UiButton :variant="canScan ? 'secondary' : 'primary'" block class="mt-3 !h-12 !text-[16px]" data-testid="pair-add" :disabled="busy || !link.trim()" @click="add()">
        {{ busy ? 'Connecting…' : 'Add host' }}
      </UiButton>
      <p v-if="error" class="mt-3 text-[15px] leading-[21px] text-destructive" data-testid="pair-error">{{ error }}</p>
      <p class="mt-8 text-[13px] leading-[18px] text-faint-foreground">Hosts are reached over your Tailscale network. Nothing goes through another server.</p>
    </div>
  </div>
</template>
