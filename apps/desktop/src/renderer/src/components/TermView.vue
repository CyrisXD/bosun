<script setup lang="ts">
// One live terminal. The daemon owns the screen state; this draws a snapshot, then the bytes
// that follow, and sends keys back. Only mounted while visible.
import { FitAddon, Terminal, init } from 'ghostty-web'
import { onBeforeUnmount, onMounted, ref } from 'vue'
import type { HostConn } from '../store'

const props = defineProps<{ host: HostConn; termId: string; autofocus?: boolean }>()
const el = ref<HTMLElement>()
const state = ref<'connecting' | 'live' | 'ended'>('connecting')
const bytes = ref(0)

let ready: Promise<void> | null = null
let term: Terminal | null = null
let ws: WebSocket | null = null
let observer: ResizeObserver | null = null
const encoder = new TextEncoder()

/** A design token as `#rrggbb`: the terminal's canvas cannot read CSS variables or alpha. */
function token(name: string, fallback: string): string {
  const probe = document.createElement('i')
  probe.style.color = `var(${name})`
  document.body.append(probe)
  const m = getComputedStyle(probe).color.match(/[\d.]+/g)
  probe.remove()
  if (!m || m.length < 3) return fallback
  return `#${m.slice(0, 3).map((n) => Math.round(Number(n)).toString(16).padStart(2, '0')).join('')}`
}

onMounted(async () => {
  await (ready ??= init())
  if (!el.value) return
  term = new Terminal({
    fontSize: 12,
    fontFamily: 'ui-monospace, "SF Mono", Menlo, monospace',
    cursorBlink: false,
    scrollback: 5000,
    theme: { background: token('--card', '#15161a'), foreground: token('--foreground', '#ececee'), cursor: token('--foreground', '#ececee') },
  })
  const fit = new FitAddon()
  term.loadAddon(fit)
  term.open(el.value)
  // Tests read the screen through this.
  Object.assign(el.value, { term })
  fit.fit()
  // A shell the owner just opened takes the keyboard.
  if (props.autofocus) term.focus()

  ws = new WebSocket(`${props.host.url.replace(/\/rpc$/, '')}/term/${props.termId}`)
  ws.binaryType = 'arraybuffer'
  ws.onopen = () => {
    ws?.send(JSON.stringify({ token: props.host.token, resize: [term!.cols, term!.rows] }))
  }
  ws.onmessage = (e) => {
    if (!(e.data instanceof ArrayBuffer) || !term) return
    const frame = new Uint8Array(e.data)
    const body = frame.subarray(9)
    if (frame[0] === 2) {
      state.value = 'ended'
      return
    }
    // A snapshot starts by clearing the screen and scrollback, so it can be written as it is.
    term.write(body)
    bytes.value += body.length
    if (state.value === 'connecting') state.value = 'live'
  }
  ws.onclose = () => (state.value = 'ended')
  term.onData((data) => ws?.readyState === WebSocket.OPEN && ws.send(encoder.encode(data)))
  term.onResize(({ cols, rows }) => ws?.readyState === WebSocket.OPEN && ws.send(JSON.stringify({ resize: [cols, rows] })))
  observer = new ResizeObserver(() => fit.fit())
  observer.observe(el.value)
})

onBeforeUnmount(() => {
  observer?.disconnect()
  ws?.close()
  term?.dispose()
})
</script>

<template>
  <div ref="el" class="size-full overflow-hidden" data-testid="terminal" :data-state="state" :data-bytes="bytes" />
</template>
