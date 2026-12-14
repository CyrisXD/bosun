// BotFace model: each state is a set of numbers (eye size, lids, mouth curve). Switching state
// eases between them. One shared animation loop drives every face on the page.
import { ref } from 'vue'

export const BOT_STATES = [
  'idle',
  'listening',
  'thinking',
  'working',
  'coding',
  'debugging',
  'testing',
  'success',
  'error',
  'confused',
  'sleeping',
  'celebrating',
] as const
export type BotFaceState = (typeof BOT_STATES)[number]

export const ORANGE = '#ffa13d'
export const GREEN = '#5cf2a6'
/** A bot that waits for its owner: amber, whatever its own colour. */
export const AMBER = '#ffc53d'

/** How every face's tile is drawn: 'classic' (slate tile) or 'glass' (the app icon's near-black tile under a sheen). */
export type FaceLook = 'classic' | 'glass'
const LOOK_KEY = 'bosun.faceLook'
const stored = typeof localStorage === 'undefined' ? null : localStorage.getItem(LOOK_KEY)
export const faceLook = ref<FaceLook>(stored === 'classic' ? 'classic' : 'glass')
export function setFaceLook(look: FaceLook): void {
  faceLook.value = look
  if (typeof localStorage !== 'undefined') localStorage.setItem(LOOK_KEY, look)
}

/** Faces hold still everywhere: no blinking, glancing or moving; a state still shows. */
const STILL_KEY = 'bosun.faceStill'
export const faceStill = ref(typeof localStorage !== 'undefined' && localStorage.getItem(STILL_KEY) === '1')
export function setFaceStill(still: boolean): void {
  faceStill.value = still
  if (typeof localStorage !== 'undefined') localStorage.setItem(STILL_KEY, still ? '1' : '0')
}

type Frame = (dt: number, t: number) => void

/** One requestAnimationFrame loop shared by every face. Stops when no face is mounted. */
export const ticker = (() => {
  const subs = new Set<Frame>()
  let raf = 0
  let last = 0
  const loop = (ts: number) => {
    const dt = Math.min(0.05, last ? (ts - last) / 1000 : 0)
    last = ts
    subs.forEach((f) => f(dt, ts / 1000))
    if (subs.size) raf = requestAnimationFrame(loop)
    else {
      raf = 0
      last = 0
    }
  }
  return {
    add(f: Frame) {
      subs.add(f)
      if (!raf) raf = requestAnimationFrame(loop)
    },
    del(f: Frame) {
      subs.delete(f)
    },
    get size() {
      return subs.size
    },
  }
})()

// l/r = left/right eye. w,h ellipse radii; sol solid-eye opacity; arc crescent opacity;
// b bend (+ happy, - closed); lid 0..1 from top; lA lid tilt; g gaze; m mouth.
export const BASE = {
  lx: 34, ly: 47, rx: 66, ry: 47, lw: 6.5, lh: 7.5, rw: 6.5, rh: 7.5, lsol: 1, rsol: 1, larc: 0, rarc: 0,
  lb: 3.5, rb: 3.5, llid: 0, rlid: 0, llA: 0, rlA: 0, lrot: 0, rrot: 0, gx: 0, gy: 0, mx: 50, my: 65,
  mw: 6, mc: 2.2, mo: 0, mt: 0,
}
export type Pose = typeof BASE

export const PRESET: Record<BotFaceState, Partial<Pose>> = {
  idle: {},
  listening: { lw: 7, lh: 8.2, rw: 7, rh: 8.2, mc: 2.8 },
  thinking: { lw: 5, lh: 5.6, ly: 45, gx: 3, gy: -3.5, mw: 5, mc: -1, mt: 1.4, mx: 52 },
  working: { lw: 7.2, lh: 6, rw: 7.2, rh: 6, llid: 0.45, rlid: 0.45, llA: 14, rlA: 14, mw: 4, mc: 0 },
  coding: { lw: 7, lh: 7.6, rw: 7, rh: 7.6, gy: 1.2, mw: 6, mc: 1.6, mo: 2.6 },
  debugging: { lw: 6.2, lh: 6.2, llid: 0.42, llA: 16, rw: 7.4, rh: 8.4, mw: 4, mc: -0.6, mt: -1.2, mx: 47 },
  testing: { lw: 7.2, lh: 6, rw: 7.2, rh: 6, llid: 0.4, rlid: 0.4, llA: 12, rlA: 12, mw: 5, mc: 0 },
  success: { lsol: 0, rsol: 0, larc: 1, rarc: 1, lb: 4, rb: 4, mw: 7, mc: 3.6 },
  error: { lw: 7.6, lh: 8.2, rw: 7.6, rh: 8.2, mw: 3.6, mc: -1.4, mo: 3.2, my: 66 },
  confused: { lw: 5.6, lh: 6.6, ly: 45, rw: 6.6, rh: 7, rlid: 0.36, rlA: -14, lrot: -8, mw: 5, mc: -1.6, mt: -1.6 },
  sleeping: { lsol: 0, rsol: 0, larc: 1, rarc: 1, lb: -3, rb: -3, ly: 49, ry: 49, mw: 3, mc: 1 },
  celebrating: { lsol: 0, rsol: 0, larc: 1, rarc: 1, lb: 4.6, rb: 4.6, mw: 8.5, mc: 2, mo: 6.5, my: 62 },
}

export const OVERLAY: Partial<Record<BotFaceState, string>> = {
  listening: 'waves', thinking: 'spin', working: 'brackets', coding: 'code', debugging: 'mag', testing: 'scan',
  success: 'tick', error: 'bang', confused: 'quest', sleeping: 'zz', celebrating: 'spark',
}
export const OVERLAY_KEYS = Object.values(OVERLAY) as string[]

export const target = (s: BotFaceState): Pose => ({ ...BASE, ...(PRESET[s] ?? {}) })
export const hex = (h: string): number[] => {
  const full = /^#[0-9a-f]{6}$/i.test(h) ? h : '#44e3ff'
  return [1, 3, 5].map((i) => parseInt(full.slice(i, i + 2), 16))
}
export const rgb = (c: number[]): string => `rgb(${c.map(Math.round).join(',')})`
export const mix = (a: number[], b: number[], t: number): number[] => a.map((v, i) => v + ((b[i] ?? v) - v) * t)
export const clipPts = (cx: number, cy: number, h: number, lid: number, a: number, side: number): string => {
  const y0 = cy - h - 3 + (2 * h + 3) * lid
  const k = Math.tan((a * Math.PI) / 180) * side
  const top = [cx - 14, cx + 14].map((x) => `${x},${(y0 + k * (x - cx)).toFixed(2)}`).join(' ')
  return `${top} ${cx + 14},${cy + 20} ${cx - 14},${cy + 20}`
}

/** Map what a bot is doing (daemon status) to a face. */
export function faceForStatus(status: string): BotFaceState {
  switch (status) {
    case 'thinking':
      return 'thinking'
    case 'working':
      return 'working'
    case 'coding':
      return 'coding'
    case 'waiting':
      return 'confused'
    case 'error':
      return 'error'
    default:
      return 'idle'
  }
}
