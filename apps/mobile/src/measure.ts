// Timing marks for the trial (docs/MOBILE-TRIAL.md). In a normal build `mark` only keeps the
// latest time per name in memory. A measurement build (VITE_MEASURE_URL set) also posts every
// mark, and the frame figures below, to a small collector on the Mac.
const url = import.meta.env.VITE_MEASURE_URL ?? ''
const marks: Record<string, number> = {}

export const measuring = url !== ''
/** The trial's script listens to a mark here (src/trial.ts). */
export const taps: Record<string, (() => void) | undefined> = {}

export function mark(name: string, data: Record<string, unknown> = {}): void {
  marks[name] = performance.now()
  taps[name]?.()
  if (measuring) post({ app: 'capacitor', mark: name, t: Math.round(performance.now()), wall: Date.now(), ...data })
}

export function since(name: string): number {
  return performance.now() - (marks[name] ?? performance.now())
}

function post(body: unknown): void {
  void fetch(url, { method: 'POST', body: JSON.stringify(body), keepalive: true }).catch(() => {})
}

/** Frame times while `run` is going on: how many frames, the worst, and how many ran long. */
export async function frames(name: string, run: () => Promise<void>): Promise<{ n: number; worst: number; median: number; over17: number; over33: number }> {
  const deltas: number[] = []
  let on = true
  let last = performance.now()
  const tick = (now: number): void => {
    deltas.push(now - last)
    last = now
    if (on) requestAnimationFrame(tick)
  }
  requestAnimationFrame(tick)
  await run()
  on = false
  const sorted = [...deltas.slice(1)].sort((a, b) => a - b)
  const result = {
    n: sorted.length,
    worst: Math.round((sorted[sorted.length - 1] ?? 0) * 10) / 10,
    median: Math.round((sorted[Math.floor(sorted.length / 2)] ?? 0) * 10) / 10,
    over17: sorted.filter((d) => d > 17.5).length,
    over33: sorted.filter((d) => d > 34).length,
  }
  mark(name, result)
  return result
}

/** Resolves after the next frame has been drawn. */
export function painted(): Promise<void> {
  return new Promise((resolve) => requestAnimationFrame(() => setTimeout(resolve, 0)))
}
