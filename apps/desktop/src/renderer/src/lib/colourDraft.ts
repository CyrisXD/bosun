// A colour that follows the picker at once on screen but is saved only once it rests.
// The system picker sends a value on every move; saving each one would flood the daemon.
import { onBeforeUnmount, ref, watch } from 'vue'

const REST_MS = 300

/** `source` gives the thing's id and stored colour; `save(id, colour)` stores a new one. */
export function useColourDraft(source: () => { id: string; colour: string } | null | undefined, save: (id: string, colour: string) => void) {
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
  watch(() => source()?.id, flush, { flush: 'sync' })
  watch(() => [source()?.id, source()?.colour], () => (draft.value = source()?.colour ?? ''), { immediate: true })
  onBeforeUnmount(flush)

  function set(colour: string): void {
    const s = source()
    if (!s) return
    draft.value = colour
    clearTimeout(timer)
    const id = s.id
    pending = colour === s.colour ? undefined : () => save(id, colour)
    timer = setTimeout(flush, REST_MS)
  }
  return { draft, set }
}
