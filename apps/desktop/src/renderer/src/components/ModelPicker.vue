<script setup lang="ts">
// A model field: type to search the models the host knows, pick one, or keep what was typed
// (any name works; the list only helps). Empty means the agent's default.
import { Check, ChevronDown } from 'lucide-vue-next'
import { PopoverAnchor, PopoverContent, PopoverPortal, PopoverRoot } from 'reka-ui'
import { computed, nextTick, ref, watch } from 'vue'
import { filterModels, loadAgentModels, loadModels, modelsOf } from '../lib/models'
import type { HostConn } from '../store'

const props = defineProps<{ host: HostConn | null | undefined; harness: string; provider?: string; placeholder?: string; label: string; testid?: string }>()
const model = defineModel<string>({ required: true })
const emit = defineEmits<{ change: [value: string] }>()

const open = ref(false)
/** What was typed since the list opened. Until something is typed, the whole list shows. */
const typed = ref<string | null>(null)
/** The highlighted row, or -1 for none. Enter takes the highlighted row; with none it keeps the field's text. */
const at = ref(-1)
const anchor = ref<HTMLElement | null>(null)
const list = ref<HTMLElement | null>(null)

watch(() => props.host?.key, () => loadModels(props.host), { immediate: true })
watch(() => [props.host?.key, props.harness], () => loadAgentModels(props.host, props.harness), { immediate: true })
const all = computed(() => modelsOf(props.host, props.harness, props.provider ?? ''))
const rows = computed(() => {
  const shown = filterModels(all.value, typed.value ?? '')
  const text = (typed.value ?? '').trim()
  return [
    ...(text ? [] : [{ id: '', note: 'The agent’s default', label: 'Default' }]),
    ...shown.map((m) => ({ ...m, label: m.id })),
    // A name the list does not have is still a name.
    ...(text && !all.value.some((m) => m.id === text) ? [{ id: text, note: 'Use this name', label: text }] : []),
  ]
})
watch(rows, () => (at.value = Math.min(at.value, rows.value.length - 1)))

/** The value when the field was entered or last saved: `change` is only said when it differs. */
let saved = model.value
function commit(value = model.value): void {
  const now = value.trim()
  if (now === saved) return
  saved = now
  emit('change', now)
}
function show(): void {
  if (open.value) return
  loadAgentModels(props.host, props.harness)
  if (document.activeElement !== anchor.value?.querySelector('input')) saved = model.value.trim()
  typed.value = null
  // A name the list does not have highlights nothing, so Enter leaves it as it is.
  at.value = rows.value.findIndex((r) => r.id === model.value)
  open.value = true
  void nextTick(reveal)
}
function hide(save = true): void {
  open.value = false
  if (!save) return
  const text = model.value.trim()
  if (text !== model.value) model.value = text
  commit(text)
}
function pick(id: string): void {
  // The model's own value follows a moment later, so what was picked is passed on as it is.
  model.value = id
  typed.value = null
  open.value = false
  commit(id)
}
function onInput(e: Event): void {
  const text = (e.target as HTMLInputElement).value
  model.value = text
  typed.value = text
  // Typing highlights nothing: what was typed stays the answer until a row is chosen.
  at.value = -1
  open.value = true
}
function reveal(): void {
  list.value?.querySelector('[data-at="1"]')?.scrollIntoView({ block: 'nearest' })
}
function onKey(e: KeyboardEvent): void {
  if (e.isComposing) return
  if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
    e.preventDefault()
    if (!open.value) return show()
    const n = rows.value.length
    if (!n) return
    at.value = e.key === 'ArrowDown' ? (at.value + 1) % n : (Math.max(at.value, 0) + n - 1) % n
    void nextTick(reveal)
  } else if (e.key === 'Enter' && open.value) {
    e.preventDefault()
    // The highlighted row if there is one; otherwise the text as it stands.
    const r = rows.value[at.value]
    pick(r ? r.id : (typed.value ?? model.value).trim())
  } else if (e.key === 'Enter') {
    // The list is closed: Enter saves the field, and a form around it still gets the key.
    commit()
  } else if (e.key === 'Escape' && open.value) {
    // Only the list closes; the dialog around it stays.
    e.preventDefault()
    e.stopPropagation()
    hide(false)
  } else if (e.key === 'Tab') hide()
}
</script>

<template>
  <PopoverRoot :open="open">
    <PopoverAnchor as-child>
      <div ref="anchor" class="relative min-w-0 flex-1">
        <input
          :value="model" :placeholder="placeholder ?? 'Default'" :aria-label="label" :data-testid="testid" role="combobox" :aria-expanded="open" aria-autocomplete="list" autocomplete="off" spellcheck="false"
          class="selectable h-8 w-full rounded-lg border border-input bg-transparent pr-8 pl-2.5 outline-none placeholder:text-faint-foreground"
          @input="onInput" @focus="((saved = model.trim()), show())" @click="show" @keydown="onKey" @blur="hide()" />
        <ChevronDown :size="14" class="pointer-events-none absolute top-1/2 right-[9px] -translate-y-1/2 text-[#8b8d93]" />
      </div>
    </PopoverAnchor>
    <PopoverPortal>
      <PopoverContent
        align="start" :side-offset="4" class="no-drag z-[60] w-(--reka-popover-trigger-width) min-w-56 rounded-xl border border-border bg-popover p-1 text-[13px] outline-none"
        data-testid="model-list" @open-auto-focus.prevent @close-auto-focus.prevent @interact-outside="(e) => (anchor?.contains(e.target as Node) ? e.preventDefault() : hide())">
        <div ref="list" class="scroll max-h-64 overflow-y-auto" role="listbox" :aria-label="label" @mousedown.prevent>
          <!-- mousedown is held back so the field keeps the focus and the click lands. -->
          <button
            v-for="(r, i) in rows" :key="`${r.id}:${r.note}`" type="button" role="option" :aria-selected="r.id === model" :data-at="i === at ? 1 : undefined" :data-model="r.id" tabindex="-1"
            class="flex min-h-8 w-full items-center gap-2 rounded-lg px-2.5 py-1 text-left" :class="i === at && 'bg-accent'" @mousedown.prevent @mousemove="at = i" @click="pick(r.id)">
            <span class="min-w-0 flex-1 truncate" :class="!r.id && 'text-muted-foreground'">{{ r.label }}</span>
            <span v-if="r.note" class="shrink-0 text-xs text-faint-foreground">{{ r.note }}</span>
            <Check v-if="r.id === model" :size="14" class="shrink-0 text-muted-foreground" />
          </button>
          <p v-if="!rows.length" class="px-2.5 py-2 text-muted-foreground">No models.</p>
        </div>
      </PopoverContent>
    </PopoverPortal>
  </PopoverRoot>
</template>
