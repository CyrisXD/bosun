<script setup lang="ts">
// A field with choices: what Bosun already knows shows as a list to pick from, and typing narrows
// it. Anything typed still counts, for the value the list does not have. Same behaviour as the
// model picker: Enter takes the highlighted row, Escape closes only the list.
import { Check, ChevronDown } from 'lucide-vue-next'
import { PopoverAnchor, PopoverContent, PopoverPortal, PopoverRoot } from 'reka-ui'
import { computed, nextTick, ref, watch } from 'vue'

export interface PickOption {
  value: string
  /** Shown instead of the value. */
  label?: string
  /** A second line of grey text. */
  note?: string
}

const props = withDefaults(
  defineProps<{ options: PickOption[]; label: string; placeholder?: string; testid?: string; mono?: boolean; empty?: string }>(),
  { placeholder: '', testid: undefined, mono: false, empty: 'Nothing to pick from. Type one.' },
)
const model = defineModel<string>({ required: true })
const emit = defineEmits<{ change: [value: string] }>()

const open = ref(false)
const typed = ref<string | null>(null)
const at = ref(-1)
const anchor = ref<HTMLElement | null>(null)
const list = ref<HTMLElement | null>(null)

const rows = computed(() => {
  const words = (typed.value ?? '').toLowerCase().split(/\s+/).filter(Boolean)
  const match = (o: PickOption) => words.every((w) => [o.value, o.label ?? '', o.note ?? ''].some((s) => s.toLowerCase().includes(w)))
  return props.options.filter(match).slice(0, 80)
})
watch(rows, () => (at.value = Math.min(at.value, rows.value.length - 1)))

let saved = model.value
function commit(value = model.value): void {
  const now = value.trim()
  if (now === saved) return
  saved = now
  emit('change', now)
}
function show(): void {
  if (open.value) return
  typed.value = null
  at.value = rows.value.findIndex((r) => r.value === model.value)
  open.value = true
  void nextTick(reveal)
}
function hide(save = true): void {
  open.value = false
  if (save) commit()
}
function pick(value: string): void {
  model.value = value
  typed.value = null
  open.value = false
  commit(value)
}
function onInput(e: Event): void {
  const text = (e.target as HTMLInputElement).value
  model.value = text
  typed.value = text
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
  } else if (e.key === 'Enter' && open.value && at.value >= 0) {
    e.preventDefault()
    pick(rows.value[at.value]!.value)
  } else if (e.key === 'Enter') {
    open.value = false
    commit()
  } else if (e.key === 'Escape' && open.value) {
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
          :value="model" :placeholder="placeholder" :aria-label="label" :data-testid="testid" role="combobox" :aria-expanded="open" aria-autocomplete="list" autocomplete="off" spellcheck="false"
          class="selectable h-8 w-full rounded-lg border border-input bg-transparent pr-8 pl-2.5 outline-none placeholder:text-faint-foreground focus:border-ring" :class="mono && 'font-mono text-[13px]'"
          @input="onInput" @focus="((saved = model.trim()), show())" @click="show" @keydown="onKey" @blur="hide()" />
        <ChevronDown :size="14" class="pointer-events-none absolute top-1/2 right-[9px] -translate-y-1/2 text-[#8b8d93]" />
      </div>
    </PopoverAnchor>
    <PopoverPortal>
      <PopoverContent
        align="start" :side-offset="4" class="no-drag z-[60] w-(--reka-popover-trigger-width) min-w-56 rounded-xl border border-border bg-popover p-1 text-[13px] outline-none"
        :data-testid="testid ? `${testid}-list` : undefined" @open-auto-focus.prevent @close-auto-focus.prevent
        @interact-outside="(e) => (anchor?.contains(e.target as Node) ? e.preventDefault() : hide())">
        <div ref="list" class="scroll max-h-64 overflow-y-auto" role="listbox" :aria-label="label" @mousedown.prevent>
          <button
            v-for="(r, i) in rows" :key="r.value" type="button" role="option" :aria-selected="r.value === model" :data-at="i === at ? 1 : undefined" :data-value="r.value" tabindex="-1"
            class="flex min-h-8 w-full items-center gap-2 rounded-lg px-2.5 py-1 text-left" :class="i === at && 'bg-accent'" @mousedown.prevent @mousemove="at = i" @click="pick(r.value)">
            <span class="min-w-0 flex-1">
              <span class="block truncate" :class="mono && !r.label && 'font-mono'">{{ r.label ?? r.value }}</span>
              <span v-if="r.note" class="block truncate text-xs text-faint-foreground">{{ r.note }}</span>
            </span>
            <Check v-if="r.value === model" :size="14" class="shrink-0 text-muted-foreground" />
          </button>
          <p v-if="!rows.length" class="px-2.5 py-2 text-muted-foreground">{{ typed ? 'None match. Enter keeps what you typed.' : empty }}</p>
        </div>
      </PopoverContent>
    </PopoverPortal>
  </PopoverRoot>
</template>
