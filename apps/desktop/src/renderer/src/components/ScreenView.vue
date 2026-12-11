<script setup lang="ts">
// A bot's live screen. Watching never sends input; with `control` the owner's mouse and keyboard
// go to the bot's desktop. The daemon hands out a one-time address for each connection.
import RFB from '@novnc/novnc'
import { onBeforeUnmount, ref, watch } from 'vue'
import type { HostConn } from '../store'

const props = defineProps<{ host: HostConn; botId: string; control?: boolean }>()
const emit = defineEmits<{ ended: []; refused: [message: string] }>()
const el = ref<HTMLElement>()
const state = ref<'connecting' | 'live' | 'closed'>('connecting')
let rfb: RFB | null = null
let retry: ReturnType<typeof setTimeout> | undefined
let run = 0

function drop(): void {
  clearTimeout(retry)
  run++
  const old = rfb
  rfb = null
  try {
    old?.disconnect()
  } catch {
    // already closed
  }
}

async function connect(): Promise<void> {
  drop()
  const mine = run
  const control = !!props.control
  state.value = 'connecting'
  let path: string
  try {
    path = (await props.host.client.call('computer.screen', { bot_id: props.botId, control })).path
  } catch (e) {
    if (mine !== run) return
    state.value = 'closed'
    if (control) emit('refused', (e as Error).message)
    // A screen that is not up yet (or went to sleep) is tried again while this view is open.
    else retry = setTimeout(() => void connect(), 3000)
    return
  }
  if (mine !== run || !el.value) return
  el.value.replaceChildren()
  const next = new RFB(el.value, props.host.url.replace(/\/rpc$/, '') + path, { wsProtocols: ['binary'] })
  next.viewOnly = !control
  next.scaleViewport = true
  next.background = 'transparent'
  next.focusOnClick = control
  next.addEventListener('connect', () => {
    if (mine !== run) return
    state.value = 'live'
    if (control) next.focus()
  })
  next.addEventListener('disconnect', () => {
    if (mine !== run) return
    state.value = 'closed'
    rfb = null
    if (control) emit('ended')
    else retry = setTimeout(() => void connect(), 2000)
  })
  rfb = next
}

watch([() => props.botId, () => props.host.key, () => !!props.control], () => void connect(), { immediate: true, flush: 'post' })
onBeforeUnmount(drop)
</script>

<template>
  <div class="relative aspect-[1280/800] w-full overflow-hidden rounded-lg border bg-black" :class="control ? 'border-ring' : 'border-border'" data-testid="screen" :data-state="state" :data-control="control ? '1' : '0'">
    <div ref="el" class="absolute inset-0" :class="control ? 'cursor-default' : 'pointer-events-none'" />
    <p v-if="state !== 'live'" class="absolute inset-0 grid place-items-center text-[13px] text-muted-foreground">{{ state === 'connecting' ? 'Connecting to the screen.' : 'Waiting for the screen.' }}</p>
  </div>
</template>
