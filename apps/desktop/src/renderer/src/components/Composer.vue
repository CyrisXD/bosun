<script setup lang="ts">
import type { Attachment } from '@bosun/client'
import { ArrowUp, Paperclip, Square, X } from 'lucide-vue-next'
import { computed, nextTick, ref } from 'vue'
import { selectedBot, selectedGroup, selectedHost, send, stopTurn } from '../store'
import ComposerControls from './ComposerControls.vue'

const props = defineProps<{ busy: boolean; placeholder: string; mentions?: { name: string; colour: string }[] }>()
// Typing only touches this component: the message list never re-renders for a keystroke.
const text = ref('')
const files = ref<Attachment[]>([])
const area = ref<HTMLTextAreaElement>()
/** The bot whose quick controls show. A group has several bots, so it shows none. */
const bot = computed(() => (selectedGroup.value ? null : selectedBot.value))

function grow(): void {
  const el = area.value
  if (!el) return
  el.style.height = 'auto'
  el.style.height = `${Math.min(el.scrollHeight, 200)}px`
}

async function submit(): Promise<void> {
  const body = text.value.trim()
  if (!body && !files.value.length) return
  const sending = files.value
  text.value = ''
  files.value = []
  await nextTick()
  grow()
  await send(body, sending)
}

// ---- @ autocomplete (groups) ----
/** The `@word` being typed at the caret: where it starts and what is typed so far. */
const at = ref<{ start: number; query: string } | null>(null)
const picked = ref(0)
/** What to write for a member: the first name, or the whole name without spaces when two share it. */
function handle(name: string): string {
  const first = name.split(' ')[0]
  const shared = (props.mentions ?? []).filter((m) => m.name.split(' ')[0].toLowerCase() === first.toLowerCase()).length > 1
  return shared ? name.replaceAll(' ', '') : first
}
const options = computed(() => {
  if (!at.value || !props.mentions?.length) return []
  const q = at.value.query.toLowerCase()
  const all = [...props.mentions.map((m) => ({ ...m, handle: handle(m.name) })), { name: 'Everyone', colour: '', handle: 'everyone' }]
  return all.filter((m) => m.handle.toLowerCase().startsWith(q) || m.name.toLowerCase().startsWith(q))
})
function track(): void {
  const el = area.value
  if (!el || !props.mentions?.length) return
  const before = text.value.slice(0, el.selectionStart)
  const m = /(^|\s)@([\p{L}\p{N}_-]*)$/u.exec(before)
  at.value = m ? { start: before.length - m[2].length - 1, query: m[2] } : null
  picked.value = 0
}
async function insert(h: string): Promise<void> {
  const el = area.value
  if (!el || !at.value) return
  const end = el.selectionStart
  const head = `${text.value.slice(0, at.value.start)}@${h} `
  text.value = head + text.value.slice(end)
  at.value = null
  await nextTick()
  el.focus()
  el.setSelectionRange(head.length, head.length)
  grow()
}

function onKey(e: KeyboardEvent): void {
  if (options.value.length) {
    if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
      e.preventDefault()
      const n = options.value.length
      picked.value = (picked.value + (e.key === 'ArrowDown' ? 1 : n - 1)) % n
      return
    }
    if ((e.key === 'Enter' || e.key === 'Tab') && !e.isComposing) {
      e.preventDefault()
      void insert(options.value[picked.value].handle)
      return
    }
    if (e.key === 'Escape') {
      e.preventDefault()
      at.value = null
      return
    }
  }
  if (e.key === 'Enter' && !e.shiftKey && !e.isComposing) {
    e.preventDefault()
    void submit()
  }
}

async function attach(): Promise<void> {
  files.value.push(...(await window.bosunShell.pickFiles()))
}

defineExpose({ focus: () => area.value?.focus() })
</script>

<template>
  <div class="relative mx-auto w-full max-w-3xl px-6 pb-5">
    <ul v-if="options.length" class="absolute bottom-full left-6 z-10 mb-1 w-[240px] overflow-hidden rounded-xl border border-border bg-popover p-1" role="listbox" aria-label="Mention" data-testid="mention-list">
      <li
        v-for="(o, i) in options" :key="o.handle" role="option" :aria-selected="i === picked" data-testid="mention-option" :data-handle="o.handle"
        class="flex h-8 cursor-default items-center gap-2 rounded-lg px-2" :class="i === picked && 'bg-accent'" @mousedown.prevent="insert(o.handle)" @mousemove="picked = i">
        <i class="size-2.5 shrink-0 rounded-full" :class="!o.colour && 'border border-muted-foreground'" :style="o.colour ? { background: o.colour } : undefined" />
        <span class="min-w-0 flex-1 truncate">{{ o.name }}</span>
        <span class="text-xs text-faint-foreground">@{{ o.handle }}</span>
      </li>
    </ul>
    <div class="rounded-composer border border-border bg-card px-2 py-1.5 focus-within:border-input">
      <div v-if="files.length" class="flex flex-wrap gap-1.5 px-2 pt-1.5">
        <span v-for="(f, i) in files" :key="f.path" class="inline-flex h-6 items-center gap-1 rounded-md bg-secondary pr-1 pl-2 text-xs">
          {{ f.name }}
          <button type="button" class="rounded hover:bg-accent" :aria-label="`Remove ${f.name}`" @click="files.splice(i, 1)"><X :size="12" /></button>
        </span>
      </div>
      <textarea
        ref="area" v-model="text" rows="1" data-testid="composer" :placeholder="placeholder"
        class="selectable block max-h-[200px] min-h-8 w-full resize-none bg-transparent px-2 py-1.5 leading-5 outline-none placeholder:text-faint-foreground"
        @input="(grow(), track())" @keydown="onKey" @click="track" @keyup.left="track" @keyup.right="track" @blur="at = null" />
      <div class="flex items-start gap-1">
        <button v-if="selectedHost?.local" type="button" class="grid size-8 shrink-0 place-items-center rounded-full text-muted-foreground hover:bg-accent hover:text-foreground" aria-label="Attach files" @click="attach">
          <Paperclip :size="16" :stroke-width="1.75" />
        </button>
        <ComposerControls v-if="bot && selectedHost" :host="selectedHost" :bot="bot" @done="area?.focus()" />
        <span v-else class="flex-1" />
        <button
          v-if="busy && !text.trim()" type="button" data-testid="stop"
          class="grid size-8 shrink-0 place-items-center rounded-full bg-secondary hover:bg-accent" aria-label="Stop" @click="stopTurn">
          <Square :size="12" fill="currentColor" />
        </button>
        <button
          v-else type="button" data-testid="send" :disabled="!text.trim() && !files.length"
          class="grid size-8 shrink-0 place-items-center rounded-full bg-primary text-primary-foreground transition-opacity disabled:opacity-25" aria-label="Send" @click="submit">
          <ArrowUp :size="16" :stroke-width="2" />
        </button>
      </div>
    </div>
  </div>
</template>
