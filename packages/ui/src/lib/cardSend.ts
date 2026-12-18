// What a card's buttons do the moment one is pressed: they stop taking presses and say the answer
// is on its way, so a slow computer never looks like a dead button. If the answer could not be
// given, the card says why and takes presses again.
import type { PendingCard } from '@bosun/client'
import { onBeforeUnmount, reactive, ref, watch } from 'vue'

const failed = reactive<Record<string, string>>({})

/** The app could not give a card's answer to its host. The card shows the reason. */
export function cardFailed(cardId: string, message: string): void {
  failed[cardId] = message || 'The answer did not get through.'
}

/** After this long with no word back, the buttons work again. */
const GIVE_UP_MS = 10_000

export function useCardSend(cardId: () => string, answered: () => boolean, emit: (answer: string) => void) {
  /** The answer that was pressed and is on its way, or null. */
  const sent = ref<string | null>(null)
  const error = ref('')
  let timer = 0
  function send(answer: string): void {
    if (sent.value !== null) return
    error.value = ''
    delete failed[cardId()]
    sent.value = answer
    emit(answer)
    timer = window.setTimeout(() => {
      sent.value = null
      error.value = 'No word back yet. Try again.'
    }, GIVE_UP_MS)
  }
  watch(
    () => failed[cardId()],
    (message) => {
      if (!message) return
      window.clearTimeout(timer)
      sent.value = null
      error.value = message
    },
  )
  watch(answered, (done) => done && window.clearTimeout(timer))
  onBeforeUnmount(() => window.clearTimeout(timer))
  return { sent, error, send }
}

/** One line for what a waiting card asks. */
export function cardText(card: PendingCard): string {
  // The words come from a bot. Nothing in them may change how the line reads (text that runs
  // backwards, control characters).
  return rawCardText(card).replace(/[\u0000-\u001f\u007f-\u009f\u200e\u200f\u202a-\u202e\u2066-\u2069]/g, ' ').trim() || 'Asks for you'
}

function rawCardText(card: PendingCard): string {
  const b = card.block
  if (!b) return 'Asks for you'
  // A worker's question carries what each option means on more lines: the first is the question.
  if (b.type === 'decision') return b.question.split('\n')[0] ?? b.question
  if (b.type === 'approval') return b.intent
  if (b.type === 'vault') return `Use ${b.entry} on ${b.origin}`
  if (b.type === 'code') return `Sign-in code for ${b.origin.replace(/^https:\/\//, '')}`
  if (b.type === 'budget') return `Over budget: ${b.name} has spent $${b.spent_usd.toFixed(2)} of $${b.limit_usd.toFixed(2)}`
  if (b.type === 'limit') return `${b.signin || 'The harness'} hit its usage limit`
  if (b.type === 'sign_in') return `Sign in again: ${b.name || 'the harness'} is signed out`
  return 'Asks for you'
}
