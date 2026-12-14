// The sound played when a bot finishes: a few short tones made with Web Audio, so there are no
// files to ship. The choice and the switch are this device's (local storage), like the face look.
import { ref } from 'vue'

export type SoundId = 'chime' | 'ding' | 'pop' | 'bubble' | 'marimba'
export const SOUNDS: { id: SoundId; label: string }[] = [
  { id: 'chime', label: 'Chime' },
  { id: 'ding', label: 'Ding' },
  { id: 'pop', label: 'Pop' },
  { id: 'bubble', label: 'Bubble' },
  { id: 'marimba', label: 'Marimba' },
]

const ON_KEY = 'bosun.finishSound.on'
const ID_KEY = 'bosun.finishSound.id'
const store = typeof localStorage === 'undefined' ? null : localStorage
export const finishSoundOn = ref(store?.getItem(ON_KEY) !== '0')
const saved = store?.getItem(ID_KEY)
export const finishSound = ref<SoundId>(SOUNDS.some((s) => s.id === saved) ? (saved as SoundId) : 'chime')

export function setFinishSoundOn(on: boolean): void {
  finishSoundOn.value = on
  store?.setItem(ON_KEY, on ? '1' : '0')
}
export function setFinishSound(id: SoundId): void {
  finishSound.value = id
  store?.setItem(ID_KEY, id)
  playSound(id)
}

let ctx: AudioContext | null = null
let played = 0

/** One note: a wave from `f0` gliding to `f1`, rising fast and fading over `len` seconds. */
function note(c: AudioContext, at: number, f0: number, f1: number, len: number, vol: number, type: OscillatorType = 'sine'): void {
  const o = c.createOscillator()
  const g = c.createGain()
  o.type = type
  o.frequency.setValueAtTime(f0, at)
  if (f1 !== f0) o.frequency.exponentialRampToValueAtTime(f1, at + Math.min(len, 0.15))
  g.gain.setValueAtTime(0.0001, at)
  g.gain.exponentialRampToValueAtTime(vol, at + 0.008)
  g.gain.exponentialRampToValueAtTime(0.0001, at + len)
  o.connect(g).connect(c.destination)
  o.start(at)
  o.stop(at + len + 0.02)
}

export function playSound(id: SoundId): void {
  // Tests read how many sounds played and which was last.
  document.documentElement.dataset.soundPlayed = String(++played)
  document.documentElement.dataset.soundLast = id
  try {
    ctx ??= new AudioContext()
    const c = ctx
    void c.resume()
    const t = c.currentTime + 0.01
    if (id === 'chime') {
      note(c, t, 1046.5, 1046.5, 0.5, 0.12)
      note(c, t + 0.11, 1568, 1568, 0.7, 0.1)
    } else if (id === 'ding') {
      note(c, t, 1318.5, 1318.5, 1.1, 0.12, 'triangle')
      note(c, t, 2637, 2637, 0.5, 0.03)
    } else if (id === 'pop') {
      note(c, t, 620, 180, 0.12, 0.25)
    } else if (id === 'bubble') {
      note(c, t, 280, 900, 0.16, 0.18)
    } else {
      note(c, t, 523.25, 523.25, 0.25, 0.14)
      note(c, t + 0.08, 659.25, 659.25, 0.25, 0.14)
      note(c, t + 0.16, 783.99, 783.99, 0.45, 0.14)
    }
  } catch {
    // No audio device: say nothing.
  }
}

const BUSY = new Set(['thinking', 'working', 'coding'])

/** Called with each bot's status before and after a refresh: a bot that was busy and is now idle has finished. */
export function soundIfFinished(before: Map<string, string>, after: { id: string; status: string }[]): void {
  if (!finishSoundOn.value) return
  if (after.some((b) => BUSY.has(before.get(b.id) ?? '') && b.status === 'idle')) playSound(finishSound.value)
}
