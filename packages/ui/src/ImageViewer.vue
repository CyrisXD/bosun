<script setup lang="ts">
// The picture viewer, mounted once by the app. A click anywhere closes it (the picture too) unless
// the picture is zoomed in, when a drag moves it instead. ← → step through the chat's pictures;
// pinch, ⌘-scroll or + − zoom toward the pointer; a double click flips between fit and 100%.
import { ChevronLeft, ChevronRight, Copy, Download, ExternalLink, Share, X } from 'lucide-vue-next'
import { computed, nextTick, onBeforeUnmount, reactive, ref, watch } from 'vue'
import { clampPan, closePicture, pictureAsPng, viewer, zoomStep } from './lib/imageViewer'

const frame = ref<HTMLElement>()
const img = ref<HTMLImageElement>()
const pic = computed(() => viewer.list[viewer.index])
const many = computed(() => viewer.list.length > 1)
const view = reactive({ scale: 1, x: 0, y: 0 })
const note = ref('')
let noteTimer = 0

function reset(): void {
  view.scale = 1
  view.x = 0
  view.y = 0
}
function say(text: string): void {
  note.value = text
  window.clearTimeout(noteTimer)
  noteTimer = window.setTimeout(() => (note.value = ''), 2000)
}
function step(by: number): void {
  window.clearTimeout(closing)
  if (!many.value) return
  viewer.index = (viewer.index + by + viewer.list.length) % viewer.list.length
  reset()
}

/** Zoom to `scale`, keeping the point under (cx, cy) where it is. */
function zoomTo(scale: number, cx?: number, cy?: number): void {
  const el = img.value
  if (!el) return
  const r = el.getBoundingClientRect()
  const px = (cx ?? r.left + r.width / 2) - (r.left + r.width / 2)
  const py = (cy ?? r.top + r.height / 2) - (r.top + r.height / 2)
  const k = scale / view.scale
  view.x = clamp(view.x - px * (k - 1), 'x', scale)
  view.y = clamp(view.y - py * (k - 1), 'y', scale)
  view.scale = scale
  if (scale === 1) reset()
}
function clamp(v: number, axis: 'x' | 'y', scale = view.scale): number {
  const el = img.value
  const f = frame.value
  if (!el || !f) return v
  return axis === 'x' ? clampPan(v, el.offsetWidth, f.clientWidth, scale) : clampPan(v, el.offsetHeight, f.clientHeight, scale)
}

function onWheel(e: WheelEvent): void {
  // A trackpad pinch arrives as a wheel with Ctrl held.
  if (e.ctrlKey || e.metaKey) {
    e.preventDefault()
    zoomTo(zoomStep(view.scale, e.deltaY), e.clientX, e.clientY)
  } else if (view.scale > 1) {
    e.preventDefault()
    view.x = clamp(view.x - e.deltaX, 'x')
    view.y = clamp(view.y - e.deltaY, 'y')
  }
}
function onDouble(e: MouseEvent): void {
  window.clearTimeout(closing)
  const el = img.value
  if (!el) return
  if (view.scale > 1) return reset()
  // 100%: the picture's own pixels; one already shown at full size doubles.
  const full = el.naturalWidth / el.offsetWidth
  zoomTo(full > 1.05 ? Math.min(8, full) : 2, e.clientX, e.clientY)
}

// ---- pointer: drag to move a zoomed picture, pinch with two fingers, swipe to step ----
const pointers = new Map<number, { x: number; y: number }>()
let start = { x: 0, y: 0, vx: 0, vy: 0, dist: 0, scale: 1 }
let moved = false
function onDown(e: PointerEvent): void {
  pointers.set(e.pointerId, { x: e.clientX, y: e.clientY })
  moved = false
  const [a, b] = [...pointers.values()]
  start = { x: e.clientX, y: e.clientY, vx: view.x, vy: view.y, dist: a && b ? Math.hypot(a.x - b.x, a.y - b.y) : 0, scale: view.scale }
  ;(e.currentTarget as HTMLElement).setPointerCapture(e.pointerId)
}
function onMove(e: PointerEvent): void {
  if (!pointers.has(e.pointerId)) return
  pointers.set(e.pointerId, { x: e.clientX, y: e.clientY })
  const pts = [...pointers.values()]
  if (pts.length === 2 && start.dist) {
    const d = Math.hypot(pts[0]!.x - pts[1]!.x, pts[0]!.y - pts[1]!.y)
    zoomTo(Math.min(8, Math.max(1, (start.scale * d) / start.dist)), (pts[0]!.x + pts[1]!.x) / 2, (pts[0]!.y + pts[1]!.y) / 2)
    moved = true
    return
  }
  const dx = e.clientX - start.x
  const dy = e.clientY - start.y
  if (Math.hypot(dx, dy) > 4) moved = true
  if (view.scale > 1) {
    view.x = clamp(start.vx + dx, 'x')
    view.y = clamp(start.vy + dy, 'y')
  }
}
function onUp(e: PointerEvent): void {
  const dx = e.clientX - start.x
  pointers.delete(e.pointerId)
  // A sideways swipe on a picture at fit steps to the next one.
  if (view.scale === 1 && e.pointerType !== 'mouse' && Math.abs(dx) > 60) step(dx < 0 ? 1 : -1)
}
// A click on the picture waits a moment in case it is the first of a double click (zoom).
let closing = 0
function onClick(e: MouseEvent): void {
  if (moved || view.scale > 1) return
  if (e.target !== img.value) return closePicture()
  window.clearTimeout(closing)
  closing = window.setTimeout(closePicture, 220)
}

function onKey(e: KeyboardEvent): void {
  if (!viewer.open) return
  const keys: Record<string, () => void> = {
    Escape: () => (view.scale > 1 ? reset() : closePicture()),
    ArrowLeft: () => step(-1),
    ArrowRight: () => step(1),
    '+': () => zoomTo(Math.min(8, view.scale * 1.5)),
    '=': () => zoomTo(Math.min(8, view.scale * 1.5)),
    '-': () => zoomTo(Math.max(1, view.scale / 1.5)),
    '0': reset,
  }
  const run = keys[e.key]
  if (!run || e.metaKey || e.ctrlKey || e.altKey) return
  // The viewer's keys stop here: Escape closes the picture only, not a dialog behind it.
  e.stopPropagation()
  e.preventDefault()
  run()
}

async function copy(): Promise<void> {
  if (!pic.value) return
  try {
    await navigator.clipboard.write([new ClipboardItem({ 'image/png': pictureAsPng(pic.value.url) })])
    say('Copied')
  } catch {
    say('Could not copy the picture')
  }
}
async function save(): Promise<void> {
  if (!pic.value || !viewer.actions.save) return
  const line = await viewer.actions.save(pic.value).catch(() => 'Could not save the picture')
  if (line) say(line)
}

watch(
  () => viewer.open,
  async (on) => {
    reset()
    document.body.style.overflow = on ? 'hidden' : ''
    if (on) {
      window.addEventListener('keydown', onKey, true)
      await nextTick()
      frame.value?.focus({ preventScroll: true })
    } else {
      window.removeEventListener('keydown', onKey, true)
    }
  },
)
onBeforeUnmount(() => {
  window.removeEventListener('keydown', onKey, true)
  document.body.style.overflow = ''
})

const BTN = 'grid size-9 place-items-center rounded-full bg-white/10 text-white hover:bg-white/20 focus-visible:bg-white/25 focus-visible:outline-none'
</script>

<template>
  <Teleport to="body">
    <Transition enter-active-class="transition-opacity duration-[120ms] ease-out" leave-active-class="transition-opacity duration-[120ms] ease-in" enter-from-class="opacity-0" leave-to-class="opacity-0">
      <div
        v-if="viewer.open && pic" ref="frame" tabindex="-1" data-testid="image-viewer" role="dialog" aria-modal="true" :aria-label="pic.alt || 'Picture'"
        class="fixed inset-0 z-[100] flex flex-col bg-black/85 outline-none [-webkit-app-region:no-drag]" @click="onClick" @wheel="onWheel">
        <div class="flex h-14 shrink-0 items-center gap-2 px-4" @click.stop>
          <span v-if="many" class="text-[13px] text-white/70 tabular-nums" data-testid="image-count">{{ viewer.index + 1 }} of {{ viewer.list.length }}</span>
          <span class="min-w-0 flex-1 truncate text-center text-[13px] text-white/80" role="status" aria-live="polite" data-testid="image-note">{{ note }}</span>
          <button type="button" :class="BTN" aria-label="Copy picture" title="Copy" data-testid="image-copy" @click="copy"><Copy :size="16" :stroke-width="1.75" /></button>
          <button v-if="viewer.actions.save" type="button" :class="BTN" aria-label="Save picture" title="Save to Downloads" data-testid="image-save" @click="save"><Download :size="16" :stroke-width="1.75" /></button>
          <button v-if="viewer.actions.open" type="button" :class="BTN" aria-label="Open in Preview" title="Open in Preview" data-testid="image-external" @click="viewer.actions.open(pic)"><ExternalLink :size="16" :stroke-width="1.75" /></button>
          <button v-if="viewer.actions.share" type="button" :class="BTN" aria-label="Share picture" title="Share" data-testid="image-share" @click="viewer.actions.share(pic)"><Share :size="16" :stroke-width="1.75" /></button>
          <button type="button" :class="BTN" aria-label="Close" title="Close" data-testid="image-close" @click="closePicture"><X :size="18" :stroke-width="1.75" /></button>
        </div>
        <div class="relative flex min-h-0 flex-1 items-center justify-center overflow-hidden px-16 pb-4">
          <img
            ref="img" :key="pic.url" :src="pic.url" :alt="pic.alt" draggable="false" data-testid="image-big"
            class="max-h-full max-w-full touch-none object-contain select-none" :class="view.scale > 1 ? 'cursor-grab active:cursor-grabbing' : 'cursor-zoom-out'"
            :style="{ transform: `translate(${view.x}px, ${view.y}px) scale(${view.scale})` }"
            @pointerdown="onDown" @pointermove="onMove" @pointerup="onUp" @pointercancel="onUp" @dblclick.stop="onDouble" />
          <button v-if="many" type="button" :class="BTN" class="absolute top-1/2 left-4 -translate-y-1/2" aria-label="Previous picture" data-testid="image-prev" @click.stop="step(-1)">
            <ChevronLeft :size="18" :stroke-width="1.75" />
          </button>
          <button v-if="many" type="button" :class="BTN" class="absolute top-1/2 right-4 -translate-y-1/2" aria-label="Next picture" data-testid="image-next" @click.stop="step(1)">
            <ChevronRight :size="18" :stroke-width="1.75" />
          </button>
        </div>
        <p v-if="pic.alt" class="mx-auto max-w-[60ch] shrink-0 px-6 pb-5 text-center text-[13px] leading-[18px] text-white/80">{{ pic.alt }}</p>
      </div>
    </Transition>
  </Teleport>
</template>
