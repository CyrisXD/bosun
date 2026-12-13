<script setup lang="ts">
// iOS simulators and Android emulators on this Mac, live. Pick one, boot it, and use it with the
// mouse: a click taps, a drag swipes, the field types. Bots drive the same devices with their
// sim_* tools. Setting up what is missing is one click here or in Settings, Local tools.
import type { SimDevice, SimPlatform, SimStatus, SimView } from '@bosun/client'
import { UiButton } from '@bosun/ui'
import { ChevronLeft, Circle, House, LoaderCircle, Lock, Power, Smartphone } from 'lucide-vue-next'
import { computed, onBeforeUnmount, ref, watch } from 'vue'
import { app, onChanged } from '../store'
import ModalShell from './ModalShell.vue'
import SimSetup from './SimSetup.vue'

const open = computed({ get: () => app.devicesOpen, set: (o) => (app.devicesOpen = o) })
// Devices live on the Mac that runs them; the stream is on its 127.0.0.1.
const host = computed(() => app.hosts.find((h) => h.local && h.state === 'open') ?? app.hosts.find((h) => h.state === 'open') ?? null)
const status = ref<SimStatus | null>(null)
const pick = ref('')
const view = ref<SimView | null>(null)
const shot = ref('')
const busy = ref('')
const error = ref('')
const text = ref('')

const platforms = computed<SimPlatform[]>(() => (status.value ? [status.value.ios, status.value.android] : []))
const devices = computed<SimDevice[]>(() => platforms.value.flatMap((p) => p.devices))
const device = computed(() => devices.value.find((d) => d.id === pick.value) ?? null)
const booted = computed(() => device.value?.state === 'booted')
/** The platform of the picked device, when it still needs setting up before it can be used. */
const needsSetup = computed(() => {
  const p = platforms.value.find((x) => x.platform === device.value?.platform)
  return p && p.state !== 'ready' ? p : null
})
const stream = computed(() => (host.value?.local && view.value?.id === pick.value ? view.value.stream_url : ''))
const input = computed(() => !!view.value?.input && view.value.id === pick.value)

async function load(): Promise<void> {
  if (!host.value) return
  try {
    status.value = await host.value.client.call('sim.status')
  } catch (e) {
    error.value = (e as Error).message
  }
  // Keep the pick; else the booted device, else the first.
  if (!devices.value.some((d) => d.id === pick.value)) pick.value = (devices.value.find((d) => d.state === 'booted') ?? devices.value[0])?.id ?? ''
}
const stop = onChanged((key, topic) => {
  if (open.value && key === host.value?.key && (topic === 'sims' || topic === '*')) void load()
})
onBeforeUnmount(stop)
watch(open, (o) => {
  if (o) void load()
  else {
    view.value = null
    shot.value = ''
  }
})

// ---- the screen: the stream when there is one, else a screenshot every ~0.7 s ----
let timer: ReturnType<typeof setTimeout> | null = null
let polling = 0
async function poll(run: number): Promise<void> {
  if (run !== polling || !open.value || !booted.value || stream.value || !host.value) return
  try {
    shot.value = `data:image/png;base64,${await host.value.client.call('sim.screenshot', { id: pick.value })}`
  } catch {
    // A device still booting has no screen yet; the next round tries again.
  }
  if (run === polling) timer = setTimeout(() => void poll(run), 700)
}
watch(
  [open, pick, booted],
  async () => {
    if (timer) clearTimeout(timer)
    const run = ++polling
    shot.value = ''
    error.value = ''
    if (!open.value || !booted.value || !host.value) return
    try {
      view.value = await host.value.client.call('sim.view', { id: pick.value })
    } catch (e) {
      view.value = { id: pick.value, stream_url: '', input: false }
      error.value = (e as Error).message
    }
    void poll(run)
  },
)
onBeforeUnmount(() => timer && clearTimeout(timer))

async function act(what: string, fn: () => Promise<unknown>): Promise<void> {
  error.value = ''
  busy.value = what
  try {
    await fn()
  } catch (e) {
    error.value = (e as Error).message
  } finally {
    busy.value = ''
  }
}
type SimCall = 'sim.boot' | 'sim.shutdown' | 'sim.tap' | 'sim.swipe' | 'sim.type' | 'sim.button'
// One shape for every input call: the device's id and the call's own fields.
const call = (method: SimCall, params: Record<string, unknown>): Promise<unknown> =>
  (host.value!.client as unknown as { call: (m: string, p: unknown) => Promise<unknown> }).call(method, { id: pick.value, ...params })

// ---- mouse: a click taps, a drag swipes ----
const screen = ref<HTMLElement | null>(null)
let down: { x: number; y: number } | null = null
function at(e: PointerEvent): { x: number; y: number } {
  const r = screen.value!.getBoundingClientRect()
  return { x: Math.min(1, Math.max(0, (e.clientX - r.left) / r.width)), y: Math.min(1, Math.max(0, (e.clientY - r.top) / r.height)) }
}
function onDown(e: PointerEvent): void {
  if (!input.value) return
  down = at(e)
}
function onUp(e: PointerEvent): void {
  if (!down || !input.value) return
  const from = down
  const to = at(e)
  down = null
  const moved = Math.hypot(to.x - from.x, to.y - from.y) > 0.02
  void act('touch', () => (moved ? call('sim.swipe', { x: from.x, y: from.y, x2: to.x, y2: to.y }) : call('sim.tap', to)))
}
function send(): void {
  const t = text.value
  if (!t) return
  text.value = ''
  void act('type', () => call('sim.type', { text: t }))
}
const press = (name: string) => act(name, () => call('sim.button', { name }))
const label = (p: SimPlatform) => (p.platform === 'ios' ? 'iOS simulators' : 'Android emulators')
</script>

<template>
  <ModalShell v-model:open="open" title="Devices" width="min(1000px, 94vw)" top="5%" max-height="90vh">
    <div class="flex h-[min(84vh,820px)] min-h-0" data-testid="devices">
      <aside class="scroll flex w-72 shrink-0 flex-col gap-4 overflow-y-auto border-r border-border p-4">
        <h2 class="text-[17px] leading-6 font-medium">Devices</h2>
        <p v-if="!status" class="text-[13px] text-muted-foreground">{{ error || 'Looking…' }}</p>
        <section v-for="p in platforms" :key="p.platform" :data-testid="`devices-${p.platform}`" :data-state="p.state">
          <h3 class="pb-1 text-[13px] text-muted-foreground">{{ label(p) }}</h3>
          <!-- First, before the devices: what has to happen before they can be used. -->
          <SimSetup v-if="p.state !== 'ready'" :host="host!" :platform="p" compact class="mb-2" />
          <button
            v-for="d in p.devices" :key="d.id" type="button" data-testid="device-row" :data-device="d.id" :data-state="d.state"
            class="flex h-11 w-full items-center gap-2.5 rounded-lg px-2 text-left hover:bg-accent" :class="d.id === pick && 'bg-accent'" @click="pick = d.id">
            <Smartphone :size="16" :stroke-width="1.75" class="shrink-0 text-muted-foreground" />
            <span class="min-w-0 flex-1">
              <span class="block truncate">{{ d.name }}</span>
              <span class="block truncate text-xs text-muted-foreground">{{ d.os }}</span>
            </span>
            <Circle v-if="d.state === 'booted'" :size="8" class="shrink-0 fill-success text-success" aria-label="Booted" />
          </button>
        </section>
      </aside>

      <div class="flex min-w-0 flex-1 flex-col items-center gap-3 p-4">
        <template v-if="device">
          <div class="flex w-full items-center gap-2">
            <span class="min-w-0 flex-1 truncate font-medium">{{ device.name }} <span class="font-normal text-muted-foreground">· {{ device.os }}</span></span>
            <UiButton v-if="!booted" size="sm" variant="primary" :disabled="!!busy" data-testid="device-boot" @click="act('boot', () => call('sim.boot', {}))">
              <LoaderCircle v-if="busy === 'boot'" :size="14" class="animate-spin motion-reduce:animate-none" />{{ busy === 'boot' ? 'Starting…' : 'Start' }}
            </UiButton>
            <UiButton v-else size="sm" variant="ghost" :disabled="!!busy" data-testid="device-shutdown" @click="act('shutdown', () => call('sim.shutdown', {}))"><Power :size="14" />Shut down</UiButton>
          </div>
          <div v-if="needsSetup" class="w-full rounded-xl border border-border bg-muted/40 p-3" data-testid="device-needs-setup">
            <p class="pb-1 text-[13px] font-medium">Set up to tap and type</p>
            <SimSetup :host="host!" :platform="needsSetup" />
          </div>
          <div v-if="booted" class="flex min-h-0 w-full flex-1 items-center justify-center">
            <div
              ref="screen" data-testid="device-screen" :data-mode="stream ? 'stream' : 'shots'"
              class="relative h-full max-h-full overflow-hidden rounded-[28px] border border-border bg-black select-none" :class="input ? 'cursor-pointer' : 'cursor-default'"
              @pointerdown="onDown" @pointerup="onUp" @dragstart.prevent>
              <img v-if="stream" :src="stream" alt="Device screen" class="block h-full w-auto" draggable="false" />
              <img v-else-if="shot" :src="shot" alt="Device screen" class="block h-full w-auto" draggable="false" />
              <div v-else class="grid aspect-[9/19.5] h-full place-items-center text-[13px] text-white/60">Waiting for the screen…</div>
            </div>
          </div>
          <p v-else class="my-auto text-center text-[13px] text-muted-foreground">Start it to see its screen here. It runs without a window; bots can use it too.</p>
          <div v-if="booted" class="flex w-full items-center gap-1.5">
            <UiButton v-if="device.platform === 'android'" size="sm" variant="ghost" :disabled="!input" aria-label="Back" data-testid="device-back" @click="press('back')"><ChevronLeft :size="15" /></UiButton>
            <UiButton size="sm" variant="ghost" :disabled="!input" aria-label="Home" data-testid="device-home" @click="press('home')"><House :size="15" /></UiButton>
            <UiButton size="sm" variant="ghost" :disabled="!input" aria-label="Lock" @click="press('lock')"><Lock :size="15" /></UiButton>
            <form class="flex min-w-0 flex-1 gap-1.5" @submit.prevent="send">
              <input
                v-model="text" :disabled="!input" data-testid="device-type" placeholder="Type into the device, then Enter" aria-label="Type into the device"
                class="h-8 min-w-0 flex-1 rounded-lg border border-input bg-transparent px-2.5 text-[13px] outline-none placeholder:text-faint-foreground focus:border-ring disabled:opacity-50" />
            </form>
          </div>
          <p v-if="booted && !input && view && !needsSetup" class="w-full text-[13px] text-muted-foreground" data-testid="device-view-only">View only: this device does not take taps or typing yet.</p>
        </template>
        <p v-else-if="status" class="my-auto text-center text-[13px] text-muted-foreground">No devices yet. Set one up on the left.</p>
        <p v-if="error" class="w-full text-[13px] text-destructive" data-testid="device-error">{{ error }}</p>
      </div>
    </div>
  </ModalShell>
</template>
