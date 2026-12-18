<script setup lang="ts">
// A bot's own picture: pick an image, then place it in the tile. Drag to move it, zoom with the
// slider or the wheel, turn it a quarter, flip it, and fill what a see-through picture leaves
// with the bot's colour if wanted. Saved as a 512 px square WebP; the tile's rounded corners are
// drawn by the face, so the picture itself stays square.
import type { Bot } from '@bosun/client'
import { BotFace, UiButton } from '@bosun/ui'
import { FlipHorizontal2, ImageUp, LoaderCircle, RotateCw } from 'lucide-vue-next'
import { computed, ref, watch } from 'vue'
import { rememberAvatar } from '../lib/avatars'
import type { HostConn } from '../store'
import ModalShell from './ModalShell.vue'
import Segmented from './settings/Segmented.vue'

const props = defineProps<{ bot: Bot | null; host: HostConn | null; file: File | null }>()
const emit = defineEmits<{ close: [] }>()

/** The crop square on screen, and the saved picture's side. */
const VIEW = 240
const OUT = 512

const img = ref<HTMLImageElement | null>(null)
const src = ref('')
const zoom = ref(1)
const turn = ref(0) // quarter turns
const flip = ref(false)
const fill = ref<'none' | 'colour'>('none')
const ox = ref(0)
const oy = ref(0)
const busy = ref(false)
const error = ref('')

watch(
  () => props.file,
  (f) => {
    error.value = ''
    if (src.value) URL.revokeObjectURL(src.value)
    src.value = ''
    img.value = null
    if (!f) return
    const url = URL.createObjectURL(f)
    const el = new Image()
    el.onload = () => {
      img.value = el
      src.value = url
      reset()
    }
    el.onerror = () => {
      error.value = "That file isn't a picture this app can open."
      URL.revokeObjectURL(url)
    }
    el.src = url
  },
  { immediate: true },
)

function reset(): void {
  zoom.value = 1
  turn.value = 0
  flip.value = false
  ox.value = 0
  oy.value = 0
}

/** The picture's width and height as turned. */
const dims = computed(() => {
  const i = img.value
  if (!i) return [1, 1] as const
  return turn.value % 2 ? ([i.naturalHeight, i.naturalWidth] as const) : ([i.naturalWidth, i.naturalHeight] as const)
})
/** Scale from the picture's pixels to the crop square: at zoom 1 it just covers the square. */
const scale = computed(() => Math.max(VIEW / dims.value[0], VIEW / dims.value[1]) * zoom.value)

/** Keeps the picture covering the square. */
function clamp(): void {
  const mx = Math.max(0, (dims.value[0] * scale.value - VIEW) / 2)
  const my = Math.max(0, (dims.value[1] * scale.value - VIEW) / 2)
  ox.value = Math.min(mx, Math.max(-mx, ox.value))
  oy.value = Math.min(my, Math.max(-my, oy.value))
}
watch([zoom, turn], clamp)

const imgStyle = computed(() => {
  const i = img.value
  if (!i) return {}
  return {
    left: `${VIEW / 2 - i.naturalWidth / 2}px`,
    top: `${VIEW / 2 - i.naturalHeight / 2}px`,
    width: `${i.naturalWidth}px`,
    height: `${i.naturalHeight}px`,
    transform: `translate(${ox.value}px, ${oy.value}px) rotate(${turn.value * 90}deg) scale(${scale.value * (flip.value ? -1 : 1)}, ${scale.value})`,
  }
})

let drag: { x: number; y: number; ox: number; oy: number } | null = null
function down(e: PointerEvent): void {
  ;(e.currentTarget as HTMLElement).setPointerCapture(e.pointerId)
  drag = { x: e.clientX, y: e.clientY, ox: ox.value, oy: oy.value }
}
function move(e: PointerEvent): void {
  if (!drag) return
  ox.value = drag.ox + e.clientX - drag.x
  oy.value = drag.oy + e.clientY - drag.y
  clamp()
}
function wheel(e: WheelEvent): void {
  zoom.value = Math.min(4, Math.max(1, zoom.value * Math.exp(-e.deltaY / 400)))
}
function key(e: KeyboardEvent): void {
  const step = e.shiftKey ? 20 : 4
  const d: Record<string, [number, number]> = { ArrowLeft: [-step, 0], ArrowRight: [step, 0], ArrowUp: [0, -step], ArrowDown: [0, step] }
  const m = d[e.key]
  if (!m) return
  e.preventDefault()
  ox.value += m[0]
  oy.value += m[1]
  clamp()
}

/** The square as it is framed, drawn at 512 px. */
function render(): string {
  const i = img.value!
  const c = document.createElement('canvas')
  c.width = c.height = OUT
  const g = c.getContext('2d')!
  if (fill.value === 'colour' && props.bot) {
    g.fillStyle = props.bot.colour
    g.fillRect(0, 0, OUT, OUT)
  }
  const k = OUT / VIEW
  g.imageSmoothingQuality = 'high'
  g.translate(OUT / 2 + ox.value * k, OUT / 2 + oy.value * k)
  g.rotate((turn.value * Math.PI) / 2)
  g.scale(scale.value * k * (flip.value ? -1 : 1), scale.value * k)
  g.drawImage(i, -i.naturalWidth / 2, -i.naturalHeight / 2)
  return c.toDataURL('image/webp', 0.9)
}

const preview = ref('')
let timer = 0
watch([ox, oy, zoom, turn, flip, fill, img], () => {
  clearTimeout(timer)
  timer = window.setTimeout(() => (preview.value = img.value ? render() : ''), 60)
})

async function save(): Promise<void> {
  if (!props.bot || !props.host || !img.value) return
  busy.value = true
  error.value = ''
  try {
    const data = render()
    const bot = await props.host.client.call('bot.set_avatar', { bot_id: props.bot.id, data_url: data })
    rememberAvatar(bot.avatar, data)
    emit('close')
  } catch (e) {
    error.value = (e as Error).message
  } finally {
    busy.value = false
  }
}
</script>

<template>
  <ModalShell :open="!!bot && !!file" title="Picture" width="440px" top="12%" @update:open="(o) => !o && !busy && emit('close')">
    <form class="flex flex-col gap-4 p-6" data-testid="avatar-dialog" @submit.prevent="save">
      <div>
        <h2 class="text-[17px] leading-6 font-medium">{{ bot?.name }}'s picture</h2>
        <p class="text-[13px] leading-[18px] text-muted-foreground">Drag to place it. Scroll or use the slider to zoom.</p>
      </div>
      <div class="flex items-center gap-5">
        <div
          class="relative shrink-0 cursor-grab touch-none overflow-hidden rounded-[30%] bg-secondary outline-none select-none focus-visible:ring-2 focus-visible:ring-ring active:cursor-grabbing"
          :style="{ width: `${VIEW}px`, height: `${VIEW}px`, background: fill === 'colour' ? bot?.colour : undefined }"
          tabindex="0" role="application" aria-label="Picture framing. Arrow keys move it." data-testid="avatar-crop"
          @pointerdown="down" @pointermove="move" @pointerup="drag = null" @pointercancel="drag = null" @wheel.prevent="wheel" @keydown="key">
          <img v-if="src" :src="src" alt="" draggable="false" class="pointer-events-none absolute max-w-none origin-center" :style="imgStyle" />
          <LoaderCircle v-else-if="!error" :size="20" class="absolute inset-0 m-auto animate-spin text-muted-foreground motion-reduce:animate-none" />
        </div>
        <div class="flex flex-col items-center gap-2 text-xs text-muted-foreground">
          <BotFace :image="preview || undefined" :color="bot?.colour" :size="56" still data-testid="avatar-preview" />
          <BotFace :image="preview || undefined" :color="bot?.colour" :size="28" still />
          <span>Preview</span>
        </div>
      </div>
      <div class="flex flex-wrap items-center gap-3">
        <input v-model.number="zoom" type="range" min="1" max="4" step="0.01" aria-label="Zoom" data-testid="avatar-zoom" class="min-w-0 flex-1 accent-foreground" />
        <UiButton size="sm" variant="ghost" aria-label="Turn a quarter" title="Turn a quarter" data-testid="avatar-turn" @click="turn = (turn + 1) % 4"><RotateCw :size="15" /></UiButton>
        <UiButton size="sm" variant="ghost" aria-label="Flip" title="Flip" data-testid="avatar-flip" @click="flip = !flip"><FlipHorizontal2 :size="15" /></UiButton>
        <UiButton size="sm" variant="ghost" data-testid="avatar-reset" @click="reset">Reset</UiButton>
      </div>
      <div class="flex items-center justify-between gap-3 text-[13px]">
        <span class="text-muted-foreground">Behind see-through parts</span>
        <Segmented
          v-model="fill" label="Behind see-through parts"
          :options="[{ value: 'none', label: 'Dark', attrs: { 'data-fill': 'none' } }, { value: 'colour', label: 'Agent colour', attrs: { 'data-fill': 'colour' } }]" />
      </div>
      <p v-if="error" class="text-[13px] leading-[18px] text-destructive" data-testid="avatar-error">{{ error }}</p>
      <div class="flex items-center justify-end gap-2 pt-1">
        <UiButton variant="ghost" :disabled="busy" @click="emit('close')">Cancel</UiButton>
        <UiButton type="submit" variant="primary" :disabled="busy || !src" data-testid="avatar-save">
          <LoaderCircle v-if="busy" :size="14" class="animate-spin motion-reduce:animate-none" /><ImageUp v-else :size="14" />Use picture
        </UiButton>
      </div>
    </form>
  </ModalShell>
</template>
