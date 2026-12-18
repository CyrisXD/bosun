<script lang="ts">
let nextId = 0
const REDUCED = typeof matchMedia === 'function' && matchMedia('(prefers-reduced-motion: reduce)').matches
</script>

<script setup lang="ts">
// The bot avatar: a dark squircle with glowing solid eyes, drawn in SVG. Twelve states ease into
// each other; idle faces blink and glance on their own. One glow colour per bot. The 'glass' look
// draws the app icon's tile instead: near-black, a curved sheen over the top, a lit rim.
import { computed, onBeforeUnmount, onMounted, shallowRef, watch } from 'vue'
import {
  AMBER, type BotFaceState, type FaceLook, GREEN, ORANGE, OVERLAY, OVERLAY_KEYS, clipPts, faceLook, faceStill, hex, mix, rgb, target, ticker,
} from './botface'

const props = withDefaults(defineProps<{ state?: BotFaceState; color?: string; size?: number; still?: boolean; look?: FaceLook; image?: string }>(), {
  state: 'idle',
  color: '#44e3ff',
  size: 64,
  still: false,
})

const id = `bf${++nextId}`
const still = computed(() => props.still || faceStill.value)
const glass = computed(() => (props.look ?? faceLook.value) === 'glass')
// The rim stays about a device pixel wide at any size.
const rim = computed(() => Math.max(0.7, 60 / props.size))
const cur = target(props.state)
let col = hex(props.color)
let tintUntil = 0
let enteredAt = 0
let now = 0
const ov: Record<string, number> = Object.fromEntries(OVERLAY_KEYS.map((k) => [k, OVERLAY[props.state] === k ? 1 : 0]))
let blinkAt = 1 + Math.random() * 4
let blinkT = -1
let glanceAt = Math.random() * 3
let glance = [0, 0]
let gaze = [0, 0]
let skip = false

interface View {
  cc: string; core: string; scale: number; L: number[]; R: number[]; lw: number; rw: number; lh: number; rh: number
  lsol: number; rsol: number; larc: number; rarc: number; la: string; ra: string; lrot: number; rrot: number
  cl: string; cr: string; mouth: string; mfill: number; ov: Record<string, number>; wave: number; spin: number
  scan: number; typ: number[]; mag: number[]; tick: number; q: number; zz: number; tw: number[]
}
const v = shallowRef<View>(null as unknown as View)

watch(
  () => props.state,
  (s) => {
    enteredAt = now
    if (s === 'success') tintUntil = now + 1.6
  },
)

const CALM = ['idle', 'listening', 'coding']

function frame(dt: number, t: number): void {
  now = t
  if (!enteredAt) enteredAt = t
  const frozen = REDUCED || still.value
  // Small faces draw every other frame: nobody sees 60fps at 28px.
  if (!frozen && props.size < 40 && v.value) {
    skip = !skip
    if (skip) return
    dt *= 2
  }
  const k = frozen ? 1 : 1 - Math.exp(-dt * 11)
  const tg = target(props.state)
  for (const p of Object.keys(tg) as (keyof typeof tg)[]) cur[p] += (tg[p] - cur[p]) * k
  for (const o of OVERLAY_KEYS) ov[o] = (ov[o] ?? 0) + ((OVERLAY[props.state] === o ? 1 : 0) - (ov[o] ?? 0)) * (frozen ? 1 : 1 - Math.exp(-dt * 9))
  const st = props.state
  const want = st === 'error' ? hex(ORANGE) : st === 'confused' ? hex(AMBER) : st === 'success' && (t < tintUntil || props.still) ? hex(GREEN) : hex(props.color)
  col = mix(col, want, frozen ? 1 : 1 - Math.exp(-dt * 6))
  const live = !frozen
  const since = t - enteredAt
  let bk = 1
  if (live) {
    if (t > blinkAt && blinkT < 0) blinkT = 0
    if (blinkT >= 0) {
      blinkT += dt
      bk = 1 - Math.sin(Math.min(1, blinkT / 0.16) * Math.PI) * 0.92
      if (blinkT > 0.16) {
        blinkT = -1
        blinkAt = t + (Math.random() < 0.2 ? 0.18 : 2.2 + Math.random() * 4)
      }
    }
  }
  if (live && CALM.includes(st) && t > glanceAt) {
    glance = Math.random() < 0.45 ? [0, 0] : [(Math.random() * 2 - 1) * 2.6, (Math.random() * 2 - 1) * 1.4]
    glanceAt = t + 1.2 + Math.random() * 2.8
  }
  if (!CALM.includes(st)) glance = [0, 0]
  const gk = live ? 1 - Math.exp(-dt * 7) : 1
  gaze = [gaze[0]! + (glance[0]! - gaze[0]!) * gk, gaze[1]! + (glance[1]! - gaze[1]!) * gk]
  let dx = gaze[0]!
  let dy = gaze[1]!
  let bob = 0
  let scale = 1
  if (live) {
    if (st === 'working') dx += Math.sin(t * 2.4) * 2
    if (st === 'thinking') {
      dx += Math.sin(t * 0.9) * 0.8
      dy += Math.cos(t * 0.7) * 0.6
    }
    if (st === 'error') dx += Math.sin(since * 42) * 2.2 * Math.exp(-since * 4)
    if (st === 'celebrating') bob = -Math.abs(Math.sin(t * 5.5)) * 2.4
    if (st === 'sleeping') scale = 1 + Math.sin(t * 1.6) * 0.018
    if (st === 'listening') bob = Math.sin(t * 2) * 0.5
  }
  const c = cur
  const L = [c.lx + c.gx + dx, c.ly + c.gy + dy + bob]
  const R = [c.rx + c.gx + dx, c.ry + c.gy + dy + bob]
  const arc = (p: number[], w: number, b: number) =>
    `M${(p[0]! - w).toFixed(2)} ${(p[1]! + 1).toFixed(2)}Q${p[0]!.toFixed(2)} ${(p[1]! + 1 - 2 * b).toFixed(2)} ${(p[0]! + w).toFixed(2)} ${(p[1]! + 1).toFixed(2)}`
  const mx = c.mx + dx * 0.35
  const my = c.my + bob + dy * 0.3
  const x1 = mx - c.mw
  const x2 = mx + c.mw
  const y1 = my - c.mt
  const y2 = my + c.mt
  const mouth = `M${x1.toFixed(2)} ${y1.toFixed(2)}Q${mx.toFixed(2)} ${(my + c.mc * 2).toFixed(2)} ${x2.toFixed(2)} ${y2.toFixed(2)}Q${mx.toFixed(2)} ${(my + (c.mc + c.mo) * 2).toFixed(2)} ${x1.toFixed(2)} ${y1.toFixed(2)}Z`
  const ph = live ? t : 0
  v.value = {
    cc: rgb(col), core: rgb(mix(col, [255, 255, 255], 0.42)), scale, L, R, lw: c.lw, rw: c.rw, lh: c.lh * bk, rh: c.rh * bk,
    lsol: c.lsol, rsol: c.rsol, larc: c.larc, rarc: c.rarc, la: arc(L, c.lw * 1.1, c.lb), ra: arc(R, c.rw * 1.1, c.rb),
    lrot: c.lrot, rrot: c.rrot, cl: clipPts(L[0]!, L[1]!, c.lh, c.llid, c.llA, 1), cr: clipPts(R[0]!, R[1]!, c.rh, c.rlid, c.rlA, -1),
    mouth, mfill: Math.min(1, c.mo / 1.2), ov: { ...ov }, wave: 0.55 + 0.45 * Math.sin(ph * 4), spin: (ph * 240) % 360,
    scan: 30 + ((ph * 26) % 42), typ: [(ph * 1.1) % 1, (ph * 1.1 + 0.45) % 1, (ph * 1.1 + 0.8) % 1],
    mag: [R[0]! + 3 + Math.sin(ph * 1.6) * 2.5, R[1]! + 2 + Math.cos(ph * 1.3) * 1.5],
    tick: Math.min(1, live ? (t - enteredAt) * 2.2 : 1), q: Math.sin(ph * 3) * 1.5, zz: (ph * 0.45) % 1,
    tw: [0, 1.3, 2.6, 3.9].map((o) => 0.55 + 0.45 * Math.sin(ph * 4 + o)),
  }
}

frame(0, 0)
// A still face is drawn once per prop change; a live one joins the shared loop.
watch(() => [props.state, props.color, still.value], () => still.value && frame(0, now))
// A picture doesn't move: only a drawn face joins the loop.
const animated = computed(() => !still.value && !REDUCED && !props.image)
watch(animated, (a) => (a ? ticker.add(frame) : ticker.del(frame)))
onMounted(() => {
  if (animated.value) ticker.add(frame)
})
/** The ring round a picture: the colour a drawn face would glow in for this state. */
const ring = computed(() => {
  const st = props.state
  if (st === 'error') return ORANGE
  if (st === 'confused') return AMBER
  return ['working', 'thinking', 'coding', 'listening'].includes(st) ? props.color : undefined
})
onBeforeUnmount(() => ticker.del(frame))

const SPARKS = [[20, 22, 1], [82, 20, 1.2], [14, 62, 0.8], [86, 64, 0.9]] as const
</script>

<template>
  <svg :width="size" :height="size" viewBox="0 0 100 100" role="img" :aria-label="`Agent avatar, ${state}`" :data-state="state" :data-look="glass ? 'glass' : 'classic'" :data-still="still ? '1' : undefined" class="shrink-0">
    <defs>
      <linearGradient :id="id + 't'" x1="0" y1="0" x2="0" y2="1"><stop offset="0" :stop-color="glass ? '#16191e' : '#1d2732'" /><stop offset="1" :stop-color="glass ? '#040506' : '#0c1117'" /></linearGradient>
      <template v-if="glass">
        <clipPath :id="id + 'k'"><rect x="4" y="4" width="92" height="92" rx="27" /></clipPath>
        <linearGradient :id="id + 's'" x1="0" y1="0" x2="0" y2="1"><stop offset=".45" stop-color="#fff" stop-opacity=".24" /><stop offset=".8" stop-color="#fff" stop-opacity=".07" /><stop offset="1" stop-color="#fff" stop-opacity=".04" /></linearGradient>
        <linearGradient :id="id + 'e'" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#fff" stop-opacity=".5" /><stop offset=".3" stop-color="#fff" stop-opacity=".08" /><stop offset=".8" stop-color="#fff" stop-opacity=".04" /><stop offset="1" stop-color="#fff" stop-opacity=".16" /></linearGradient>
        <linearGradient :id="id + 'f'" x1="0" y1="0" x2="0" y2="1"><stop offset=".6" stop-color="#fff" stop-opacity="0" /><stop offset="1" stop-color="#fff" stop-opacity=".06" /></linearGradient>
        <filter :id="id + 'd'" x="-10%" y="-10%" width="120%" height="120%"><feDropShadow dx="0" dy="1.2" stdDeviation="1.2" flood-color="#000" flood-opacity=".3" /></filter>
      </template>
      <radialGradient :id="id + 'r'" cx=".5" cy=".5" r=".55"><stop offset="0" :stop-color="v.cc" stop-opacity=".2" /><stop offset="1" :stop-color="v.cc" stop-opacity="0" /></radialGradient>
      <filter :id="id + 'g'" x="-40%" y="-40%" width="180%" height="180%" color-interpolation-filters="sRGB">
        <feGaussianBlur in="SourceAlpha" stdDeviation="2.4" result="b" /><feGaussianBlur in="SourceAlpha" stdDeviation="6" result="w" />
        <feFlood :flood-color="v.cc" /><feComposite in2="b" operator="in" result="g" /><feFlood :flood-color="v.cc" :flood-opacity="glass ? 0.32 : 0.55" /><feComposite in2="w" operator="in" result="h" />
        <feMerge><feMergeNode in="h" /><feMergeNode in="g" /><feMergeNode in="g" /><feMergeNode in="SourceGraphic" /></feMerge>
      </filter>
      <clipPath :id="id + 'cl'"><polygon :points="v.cl" /></clipPath>
      <clipPath :id="id + 'cr'"><polygon :points="v.cr" /></clipPath>
    </defs>
    <!-- The owner's picture in place of the face, on the same tile; a ring in the state's colour while it works or waits. -->
    <template v-if="image">
      <clipPath :id="id + 'p'"><rect x="4" y="4" width="92" height="92" rx="27" /></clipPath>
      <rect x="4" y="4" width="92" height="92" rx="27" :fill="`url(#${id}t)`" />
      <image :href="image" x="4" y="4" width="92" height="92" preserveAspectRatio="xMidYMid slice" :clip-path="`url(#${id}p)`" data-avatar />
      <rect v-if="ring" x="5.5" y="5.5" width="89" height="89" rx="25.5" fill="none" :stroke="ring" stroke-width="3" data-ring />
      <rect v-else x="4.5" y="4.5" width="91" height="91" rx="26.5" fill="none" stroke="#fff" stroke-opacity=".08" />
    </template>
    <template v-else>
      <rect x="4" y="4" width="92" height="92" rx="27" :fill="`url(#${id}t)`" :filter="glass ? `url(#${id}d)` : undefined" />
      <template v-if="!glass">
        <rect x="4" y="4" width="92" height="92" rx="27" :fill="`url(#${id}r)`" />
        <path d="M30 9.5H70" fill="none" stroke="#fff" stroke-opacity=".07" stroke-width="1" stroke-linecap="round" />
        <rect x="4.5" y="4.5" width="91" height="91" rx="26.5" fill="none" stroke="#fff" stroke-opacity=".06" />
      </template>
      <g :filter="`url(#${id}g)`" :transform="`translate(50 50) scale(${v.scale}) translate(-50 -50)`">
        <g :clip-path="`url(#${id}cl)`"><ellipse :cx="v.L[0]" :cy="v.L[1]" :rx="v.lw" :ry="Math.max(0.4, v.lh)" :opacity="v.lsol" :fill="v.core" :transform="`rotate(${v.lrot} ${v.L[0]} ${v.L[1]})`" /></g>
        <g :clip-path="`url(#${id}cr)`"><ellipse :cx="v.R[0]" :cy="v.R[1]" :rx="v.rw" :ry="Math.max(0.4, v.rh)" :opacity="v.rsol" :fill="v.core" :transform="`rotate(${v.rrot} ${v.R[0]} ${v.R[1]})`" /></g>
        <g fill="none" :stroke="v.core" stroke-width="3.6" stroke-linecap="round">
          <path :d="v.la" :opacity="v.larc" /><path :d="v.ra" :opacity="v.rarc" />
        </g>
        <path :d="v.mouth" :stroke="v.core" stroke-width="3" stroke-linejoin="round" stroke-linecap="round" :fill="v.core" :fill-opacity="v.mfill" />
        <g :stroke="v.core" fill="none" stroke-linecap="round" stroke-width="2.4">
          <g :opacity="v.ov.waves! * v.wave"><path d="M16 39q-5 8 0 16" /><path d="M84 39q5 8 0 16" /></g>
          <g :opacity="v.ov.waves! * (1.1 - v.wave)"><path d="M10 35q-7 12 0 24" /><path d="M90 35q7 12 0 24" /></g>
          <g :opacity="v.ov.spin" :transform="`rotate(${v.spin} 79 21)`" stroke="none" :fill="v.core"><circle v-for="i in 8" :key="i" :cx="79 + 6 * Math.cos(i * 0.785)" :cy="21 + 6 * Math.sin(i * 0.785)" :r="0.6 + i * 0.16" :opacity="i / 8" /></g>
          <g :opacity="v.ov.brackets" stroke-width="2"><path d="M22 38q-4 0-4 4v2q0 3-3 3q3 0 3 3v2q0 4 4 4" /><path d="M78 38q4 0 4 4v2q0 3 3 3q-3 0-3 3v2q0 4-4 4" /></g>
          <g :opacity="v.ov.code" stroke-width="2">
            <path d="M20 19l-4 4 4 4M28 19l4 4-4 4M25.5 18l-3 10" />
            <path :d="`M14 76h${10 * v.typ[0]!}`" /><path :d="`M14 81h${14 * v.typ[1]!}`" /><path :d="`M86 76h-${12 * v.typ[2]!}`" /><path :d="`M86 81h-${8 * v.typ[0]!}`" />
          </g>
          <g :opacity="v.ov.mag" stroke-width="2.2">
            <circle :cx="v.mag[0]" :cy="v.mag[1]" r="10" /><path :d="`M${v.mag[0]! + 7.2} ${v.mag[1]! + 7.2}l7 7`" stroke-width="3.4" />
            <path :d="`M${v.mag[0]! - 14} ${v.mag[1]}h5M${v.mag[0]! + 9} ${v.mag[1]}h3M${v.mag[0]} ${v.mag[1]! - 14}v5`" stroke-width="1.6" />
          </g>
          <g :opacity="v.ov.scan"><path :d="`M8 ${v.scan}H92`" stroke-width="1.6" /><path :d="`M8 ${v.scan}H92`" stroke-width="7" stroke-opacity=".12" /></g>
          <path :opacity="v.ov.tick" d="M73 20l5 5 10-11" stroke-width="3" pathLength="1" stroke-dasharray="1" :stroke-dashoffset="1 - v.tick" />
          <g :opacity="v.ov.bang" stroke="none" :fill="v.core"><rect x="79" y="12" width="4" height="12" rx="2" /><circle cx="81" cy="28.5" r="2.2" /></g>
          <text :opacity="v.ov.quest" x="76" :y="27 + v.q" font-size="17" font-weight="700" font-family="system-ui,sans-serif" stroke="none" :fill="v.core">?</text>
          <g :opacity="v.ov.zz" stroke="none" :fill="v.core" font-family="system-ui,sans-serif" font-weight="700">
            <text x="70" :y="32 - v.zz * 6" font-size="8" :opacity="1 - v.zz">z</text><text x="78" :y="24 - ((v.zz + 0.5) % 1) * 6" font-size="11" :opacity="1 - ((v.zz + 0.5) % 1)">Z</text>
          </g>
          <g :opacity="v.ov.spark" stroke="none" :fill="v.core">
            <path v-for="(s, i) in SPARKS" :key="i" :opacity="v.tw[i]" :transform="`translate(${s[0]} ${s[1]}) scale(${s[2] * v.tw[i]!})`" d="M0-5Q1-1 5 0Q1 1 0 5Q-1 1-5 0Q-1-1 0-5Z" />
          </g>
        </g>
      </g>
      <!-- Glass, over the face as on the app icon: a curved sheen on the top half, faint light at the foot, a lit rim. -->
      <g v-if="glass" :clip-path="`url(#${id}k)`" pointer-events="none">
        <ellipse data-sheen cx="50" cy="-34.6" rx="96.6" ry="82.8" :fill="`url(#${id}s)`" />
        <rect x="4" y="4" width="92" height="92" :fill="`url(#${id}f)`" />
        <rect :x="4 + rim / 2" :y="4 + rim / 2" :width="92 - rim" :height="92 - rim" :rx="27 - rim / 2" fill="none" :stroke="`url(#${id}e)`" :stroke-width="rim" />
      </g>
    </template>
  </svg>
</template>
