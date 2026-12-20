<script setup lang="ts">
// The Simulator mode: the iOS simulator or Android emulator this agent uses, live, beside its
// chat. The device is the one the agent last used (its sim_* tools say so), else the owner's
// pick here, which becomes the agent's too. A click taps, a drag swipes, the field types; the
// top row picks the device and starts or shuts it down. What a platform still needs is one
// click here, as in Settings, Tools.
import type { SimDevice, SimPlatform, SimStatus, SimView } from '@bosun/client'
import { UiButton } from '@bosun/ui'
import { ChevronLeft, House, LoaderCircle, Lock, Power, Smartphone } from 'lucide-vue-next'
import { computed, onBeforeUnmount, ref, watch } from 'vue'
import { readUsed, usedDevice } from '../../lib/sims'
import { onChanged, selectedBot, selectedHost } from '../../store'
import SimSetup from '../SimSetup.vue'

const host = selectedHost
const bot = selectedBot
const chat = computed(() => (host.value && bot.value ? `${host.value.key}:${bot.value.id}` : ''))
const status = ref<SimStatus | null>(null)
const view = ref<SimView | null>(null)
const shot = ref('')
const busy = ref('')
const error = ref('')
const text = ref('')

const platforms = computed<SimPlatform[]>(() => (status.value ? [status.value.ios, status.value.android].filter((p) => p.state !== 'absent') : []))
const devices = computed<SimDevice[]>(() => platforms.value.flatMap((p) => p.devices))
/** The agent's device, else a booted one, else the first. */
const pick = computed(() => {
  const used = usedDevice[chat.value]
  if (used && devices.value.some((d) => d.id === used)) return used
  return (devices.value.find((d) => d.state === 'booted') ?? devices.value[0])?.id ?? ''
})
const device = computed(() => devices.value.find((d) => d.id === pick.value) ?? null)
const booted = computed(() => device.value?.state === 'booted')
const needsSetup = computed(() => {
  const p = platforms.value.find((x) => x.platform === device.value?.platform)
  return p && p.state !== 'ready' ? p : null
})
/** Nothing to show at all: no Xcode and no Android tools, or nothing set up yet. */
const missing = computed(() => (status.value && !devices.value.length ? platforms.value : []))
// The stream is on the host's own 127.0.0.1: only this computer's app can open it.
const stream = computed(() => (host.value?.local && view.value?.id === pick.value ? view.value.stream_url : ''))
const input = computed(() => !!view.value?.input && view.value.id === pick.value)

async function load(): Promise<void> {
  const h = host.value
  if (!h || !bot.value) return
  try {
    const [s] = await Promise.all([h.client.call('sim.status'), readUsed(h, bot.value.id)])
    status.value = s
  } catch (e) {
    error.value = (e as Error).message
  }
}
watch(chat, () => void load(), { immediate: true })
const stop = onChanged((key, topic) => {
  if (key === host.value?.key && (topic === 'sims' || topic === '*')) void load()
})
onBeforeUnmount(stop)

/** The owner picks a device: it is the agent's from now on. */
async function choose(id: string): Promise<void> {
  if (!host.value || !bot.value || id === pick.value) return
  usedDevice[chat.value] = id
  await host.value.client.call('sim.use', { bot_id: bot.value.id, id }).catch((e: Error) => (error.value = e.message))
}

// ---- the screen: the stream when there is one, else a screenshot every ~0.7 s ----
let timer: ReturnType<typeof setTimeout> | null = null
let polling = 0
async function poll(run: number): Promise<void> {
  if (run !== polling || !booted.value || stream.value || !host.value) return
  try {
    shot.value = `data:image/png;base64,${await host.value.client.call('sim.screenshot', { id: pick.value })}`
  } catch {
    // A device still booting has no screen yet; the next round tries again.
  }
  if (run === polling) timer = setTimeout(() => void poll(run), 700)
}
watch(
  [pick, booted],
  async () => {
    if (timer) clearTimeout(timer)
    const run = ++polling
    shot.value = ''
    error.value = ''
    if (!booted.value || !host.value) return
    try {
      view.value = await host.value.client.call('sim.view', { id: pick.value })
    } catch (e) {
      view.value = { id: pick.value, stream_url: '', input: false }
      error.value = (e as Error).message
    }
    void poll(run)
  },
  { immediate: true },
)
onBeforeUnmount(() => {
  polling++
  if (timer) clearTimeout(timer)
})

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
/** Where on the device a pointer is, 0..1. A narrow panel letterboxes the picture inside its
 * frame, so this measures the picture as drawn, not the frame. */
function at(e: PointerEvent): { x: number; y: number } {
  const img = screen.value!.querySelector('img')
  let r = screen.value!.getBoundingClientRect()
  if (img?.naturalWidth && img.naturalHeight) {
    const box = img.getBoundingClientRect()
    const k = Math.min(box.width / img.naturalWidth, box.height / img.naturalHeight)
    const w = img.naturalWidth * k
    const h = img.naturalHeight * k
    r = new DOMRect(box.left + (box.width - w) / 2, box.top + (box.height - h) / 2, w, h)
  }
  return { x: Math.min(1, Math.max(0, (e.clientX - r.left) / r.width)), y: Math.min(1, Math.max(0, (e.clientY - r.top) / r.height)) }
}
function onDown(e: PointerEvent): void {
  if (input.value) down = at(e)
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
const ICON = 'grid size-7 shrink-0 place-items-center rounded-md text-muted-foreground hover:bg-accent hover:text-foreground disabled:pointer-events-none disabled:opacity-35'
</script>

<template>
  <Teleport defer to="#panel-head">
    <div class="no-drag flex h-full min-w-0 flex-1 items-center gap-1.5" data-testid="device-tools">
      <select
        v-if="devices.length" :value="pick" aria-label="Device" data-testid="device-pick"
        class="h-7 min-w-0 flex-1 rounded-lg bg-secondary px-2 text-[13px] outline-none focus:bg-accent" @change="choose(($event.target as HTMLSelectElement).value)">
        <optgroup v-for="p in platforms.filter((x) => x.devices.length)" :key="p.platform" :label="p.platform === 'ios' ? 'iOS simulators' : 'Android emulators'">
          <option v-for="d in p.devices" :key="d.id" :value="d.id">{{ d.name }} · {{ d.os }}{{ d.state === 'booted' ? ' · on' : '' }}</option>
        </optgroup>
      </select>
      <template v-if="device">
        <UiButton v-if="!booted" size="xs" variant="primary" :disabled="!!busy" data-testid="device-boot" @click="act('boot', () => call('sim.boot', {}))">
          <LoaderCircle v-if="busy === 'boot'" :size="13" class="animate-spin motion-reduce:animate-none" />{{ busy === 'boot' ? 'Starting…' : 'Start' }}
        </UiButton>
        <button v-else type="button" :class="ICON" :disabled="!!busy" aria-label="Shut down" title="Shut down" data-testid="device-shutdown" @click="act('shutdown', () => call('sim.shutdown', {}))">
          <Power :size="14" :stroke-width="1.75" />
        </button>
      </template>
    </div>
  </Teleport>

  <div class="flex min-h-0 flex-1 flex-col items-center gap-3 px-3 pt-1 pb-3" data-testid="device-mode" :data-device="pick" :data-state="device?.state ?? 'none'">
    <p v-if="!status" class="my-auto text-[13px] text-muted-foreground">{{ error || 'Looking for devices…' }}</p>
    <!-- Nothing to run yet: what each platform needs, one click each. -->
    <div v-else-if="missing.length" class="my-auto flex w-full max-w-sm flex-col gap-4" data-testid="device-missing">
      <div class="flex flex-col items-center gap-2 text-center">
        <Smartphone :size="22" :stroke-width="1.5" class="text-muted-foreground" />
        <p class="text-[13px] leading-[18px] text-muted-foreground">Run and test iPhone and Android apps here. {{ bot?.name }} can boot a device, install its build and use it while you watch.</p>
      </div>
      <div v-for="p in missing" :key="p.platform" class="rounded-xl border border-border p-3">
        <p class="pb-1 text-[13px] font-medium">{{ p.platform === 'ios' ? 'iOS Simulator' : 'Android Emulator' }}</p>
        <SimSetup :host="host!" :platform="p" />
      </div>
    </div>
    <template v-else-if="device">
      <div v-if="needsSetup" class="w-full rounded-xl border border-border bg-muted/40 p-3" data-testid="device-needs-setup">
        <p class="pb-1 text-[13px] font-medium">Set up to tap and type</p>
        <SimSetup :host="host!" :platform="needsSetup" />
      </div>
      <div v-if="booted" class="flex min-h-0 w-full flex-1 items-center justify-center">
        <div
          ref="screen" data-testid="device-screen" :data-mode="stream ? 'stream' : 'shots'"
          class="relative h-full max-h-full max-w-full overflow-hidden rounded-[28px] border border-border bg-black select-none" :class="input ? 'cursor-pointer' : 'cursor-default'"
          @pointerdown="onDown" @pointerup="onUp" @dragstart.prevent>
          <img v-if="stream" :src="stream" alt="Device screen" class="block h-full w-auto object-contain" draggable="false" />
          <img v-else-if="shot" :src="shot" alt="Device screen" class="block h-full w-auto object-contain" draggable="false" />
          <div v-else class="grid aspect-[9/19.5] h-full place-items-center text-[13px] text-white/60">Waiting for the screen…</div>
        </div>
      </div>
      <p v-else class="my-auto max-w-xs text-center text-[13px] leading-[18px] text-muted-foreground">{{ device.name }} is off. Start it to see it here; {{ bot?.name }} can start it too.</p>
      <div v-if="booted" class="flex w-full items-center gap-1">
        <button v-if="device.platform === 'android'" type="button" :class="ICON" :disabled="!input" aria-label="Back" data-testid="device-back" @click="press('back')"><ChevronLeft :size="15" /></button>
        <button type="button" :class="ICON" :disabled="!input" aria-label="Home" data-testid="device-home" @click="press('home')"><House :size="15" :stroke-width="1.75" /></button>
        <button type="button" :class="ICON" :disabled="!input" aria-label="Lock" @click="press('lock')"><Lock :size="15" :stroke-width="1.75" /></button>
        <form class="flex min-w-0 flex-1" @submit.prevent="send">
          <input
            v-model="text" :disabled="!input" data-testid="device-type" placeholder="Type into the device, then Enter" aria-label="Type into the device"
            class="h-8 min-w-0 flex-1 rounded-lg border border-input bg-transparent px-2.5 text-[13px] outline-none placeholder:text-faint-foreground focus:border-ring disabled:opacity-50" />
        </form>
      </div>
      <p v-if="booted && !input && view && !needsSetup" class="w-full text-[13px] text-muted-foreground" data-testid="device-view-only">View only: this device does not take taps or typing yet.</p>
    </template>
    <p v-if="error" class="w-full text-[13px] text-destructive" data-testid="device-error">{{ error }}</p>
  </div>
</template>
