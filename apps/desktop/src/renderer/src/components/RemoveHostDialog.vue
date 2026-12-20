<script setup lang="ts">
// Removing a host, from its red X in Settings → Hosts. Three ways, picked in one dialog:
// only the connection (nothing changes on that machine), stop Bosun there (its bots and chats
// stay), or remove Bosun there completely. The last two need a server this computer installed over
// SSH; removing it completely is confirmed by typing the machine's name.
import type { Server } from '@bosun/client'
import { UiButton } from '@bosun/ui'
import { Check, LoaderCircle } from 'lucide-vue-next'
import { computed, ref, watch } from 'vue'
import { forgetServer, removeServer } from '../lib/addServer'
import { type HostConn, dropServerHost, forgetHost } from '../store'
import ModalShell from './ModalShell.vue'

const props = defineProps<{ host: HostConn | null; server: Server | null }>()
const emit = defineEmits<{ close: [] }>()

type Way = 'connection' | 'stop' | 'wipe'
const way = ref<Way>('stop')
const typed = ref('')
const busy = ref(false)
const error = ref('')
const name = computed(() => props.host?.info?.name ?? props.host?.url.replace(/^wss?:\/\/|\/rpc$/g, '') ?? '')
const where = computed(() => props.server?.target.replace(/^[^@]*@/, '') ?? name.value)
// A fresh start each time it opens: the safe choice picked, nothing typed.
watch(
  () => props.host?.key,
  () => {
    way.value = props.server ? 'stop' : 'connection'
    typed.value = ''
    error.value = ''
  },
)

const WAYS = computed(() => [
  { value: 'connection' as const, label: 'Remove the connection only', hint: `Bosun keeps running on ${where.value}, with its agents and chats. Add it back any time.` },
  { value: 'stop' as const, label: 'Stop Bosun and remove the connection', hint: `Bosun stops on ${where.value}. Its agents, chats and settings stay there.` },
  { value: 'wipe' as const, label: 'Remove Bosun completely', hint: `Stops Bosun and deletes it from ${where.value}: every agent, chat, setting and file it keeps there. This can't be undone.` },
])
const ready = computed(() => !busy.value && (way.value !== 'wipe' || typed.value.trim() === name.value))
const LABEL: Record<Way, string> = { connection: 'Remove connection', stop: 'Stop and remove', wipe: 'Delete everything' }

async function confirm(): Promise<void> {
  const host = props.host
  if (!host || !ready.value) return
  busy.value = true
  error.value = ''
  try {
    if (way.value === 'connection') {
      if (props.server) await forgetServer(props.server)
      await forgetHost(host.key)
    } else if (props.server) {
      await removeServer(props.server, way.value === 'wipe')
      dropServerHost(host.key)
    }
    emit('close')
  } catch (e) {
    error.value = `${(e as Error).message} To remove it from this app anyway, pick "Remove the connection only".`
  } finally {
    busy.value = false
  }
}
</script>

<template>
  <ModalShell :open="!!host" :title="`Remove ${name}`" width="460px" @update:open="(o) => !o && !busy && emit('close')">
    <form class="flex flex-col gap-3 p-6" data-testid="remove-host-dialog" @submit.prevent="confirm">
      <div>
        <h2 class="text-[17px] leading-6 font-medium">Remove {{ name }}?</h2>
        <p class="text-[13px] leading-[18px] text-muted-foreground">
          {{ server ? 'Pick what happens on that machine.' : 'It goes from this app. Nothing on that machine changes.' }}
        </p>
      </div>
      <div v-if="server" class="flex flex-col gap-2" role="radiogroup" aria-label="How to remove it">
        <button
          v-for="w in WAYS" :key="w.value" type="button" role="radio" :aria-checked="way === w.value" :data-way="w.value" data-testid="remove-host-way"
          class="flex items-start gap-3 rounded-xl border px-3.5 py-3 text-left transition-colors"
          :class="way === w.value ? (w.value === 'wipe' ? 'border-destructive bg-destructive/10' : 'border-ring bg-accent') : 'border-border hover:bg-accent/50'"
          :disabled="busy" @click="way = w.value">
          <span
            class="mt-0.5 grid size-4 shrink-0 place-items-center rounded-full border"
            :class="way === w.value ? (w.value === 'wipe' ? 'border-destructive bg-destructive text-white' : 'border-primary bg-primary text-primary-foreground') : 'border-input'">
            <Check v-if="way === w.value" :size="11" :stroke-width="3" />
          </span>
          <span class="min-w-0 flex-1">
            <span class="block font-medium" :class="w.value === 'wipe' && 'text-destructive'">{{ w.label }}</span>
            <span class="block text-[13px] leading-[18px] text-muted-foreground">{{ w.hint }}</span>
          </span>
        </button>
      </div>
      <label v-if="way === 'wipe'" class="flex flex-col gap-1.5 text-[13px] text-muted-foreground">
        <span>Type <b class="font-medium text-foreground">{{ name }}</b> to confirm.</span>
        <input
          v-model="typed" :disabled="busy" autocomplete="off" spellcheck="false" :aria-label="`Type ${name} to confirm`" data-testid="remove-host-typed"
          class="h-8 w-full rounded-lg border border-input bg-transparent px-2 text-sm text-foreground outline-none focus:border-destructive" />
      </label>
      <p v-if="error" class="text-[13px] leading-[18px] text-destructive" data-testid="remove-host-error">{{ error }}</p>
      <div class="flex items-center justify-end gap-2 pt-1">
        <UiButton variant="ghost" :disabled="busy" data-testid="remove-host-cancel" @click="emit('close')">Cancel</UiButton>
        <UiButton type="submit" variant="danger" :disabled="!ready" data-testid="remove-host-confirm">
          <LoaderCircle v-if="busy" :size="14" class="animate-spin motion-reduce:animate-none" />{{ LABEL[way] }}
        </UiButton>
      </div>
    </form>
  </ModalShell>
</template>
