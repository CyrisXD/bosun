// A colour that follows the picker at once on screen but is saved only once it rests.
// The system picker sends a value on every move; saving each one would flood the daemon.
import { onBeforeUnmount, ref, watch } from 'vue'

const REST_MS = 300

/** What is being coloured: its id, its stored colour, and how to save a colour for it (bound to its host). */
export interface Colourable {
  id: string
  colour: string
  save: (colour: string) => void
}

export function useColourDraft(source: () => Colourable | null | undefined) {
  const draft = ref('')
  let timer: ReturnType<typeof setTimeout> | undefined
  let pending: (() => void) | undefined

  function flush(): void {
    clearTimeout(timer)
    const run = pending
    pending = undefined
    run?.()
  }
  // Another thing opened: save what was picked for the last one, then show the new one.
  watch(() => source()?.id, () => {
    flush()
    draft.value = source()?.colour ?? ''
  }, { flush: 'sync' })
  // A stored colour that changes while a pick waits must not pull the picker back.
  watch(() => source()?.colour, (c) => {
    if (!pending) draft.value = c ?? ''
  }, { immediate: true })
  onBeforeUnmount(flush)

  function set(colour: string): void {
    const s = source()
    if (!s) return
    draft.value = colour
    clearTimeout(timer)
    pending = colour === s.colour.toLowerCase() ? undefined : () => s.save(colour)
    timer = setTimeout(flush, REST_MS)
  }
  return { draft, set }
}
