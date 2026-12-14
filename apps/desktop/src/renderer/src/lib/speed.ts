// How fast a reply was written: output tokens per second, measured while this app watched the
// turn stream. Claude Code's usage counts thinking tokens too, so the line from a turn's first
// words to its last is the closest thing to generation speed the app can see.
import { reactive } from 'vue'

export interface TurnSpeed {
  /** Output tokens a second. */
  rate: number
  /** What the turn wrote, in output tokens. */
  tokens: number
}

/** By message id. Lost when the app restarts: a speed is only known of turns it watched. */
export const speeds = reactive<Record<string, TurnSpeed>>({})

const firstWord = new Map<string, number>()

/** A turn's first words arrived. */
export function sawText(messageId: string): void {
  if (!firstWord.has(messageId)) firstWord.set(messageId, performance.now())
}

/** A turn finished: work out how fast it wrote, if it wrote anything and took long enough to say. */
export function turnDone(messageId: string, outputTokens: number): void {
  const start = firstWord.get(messageId)
  firstWord.delete(messageId)
  if (start === undefined || outputTokens <= 0) return
  const ms = performance.now() - start
  // A reply that arrives whole (or in one frame) has no speed worth showing.
  if (ms < 400) return
  speeds[messageId] = { rate: Math.round(outputTokens / (ms / 1000)), tokens: outputTokens }
}

/** A turn that failed or was stopped never writes a speed. */
export function turnFailed(messageId: string): void {
  firstWord.delete(messageId)
}
