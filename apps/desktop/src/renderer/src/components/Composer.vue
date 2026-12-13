<script setup lang="ts">
import type { Attachment, Bot } from '@bosun/client'
import { BotFace, filterMentions, mentionAt, mentionOptions, mentionsIn, openPicture } from '@bosun/ui'
import { ArrowUp, Paperclip, Square, UsersRound, X } from 'lucide-vue-next'
import { projectIcon } from '../lib/icons'
import { computed, nextTick, onBeforeUnmount, onMounted, ref } from 'vue'
import { selectedBot, selectedGroup, selectedHost, send, stopTurn } from '../store'
import ComposerControls from './ComposerControls.vue'

/** `mentions`: a group's members, offered first. */
const props = defineProps<{ busy: boolean; placeholder: string; mentions?: Bot[] }>()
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
  if ((!body && !files.value.length) || adding.value) return
  const sending = files.value
  const tags = mentionsIn(body, all.value)
  text.value = ''
  files.value = []
  for (const url of Object.values(previews.value)) URL.revokeObjectURL(url)
  previews.value = {}
  notice.value = ''
  at.value = null
  await nextTick()
  grow()
  await send(body, sending, tags)
}

// ---- @: tag a bot or project (in a group, members first: they pick who answers) ----
/** The `@word` being typed at the caret: where it starts and what is typed so far. */
const at = ref<{ start: number; query: string } | null>(null)
const picked = ref(0)
const all = computed(() =>
  selectedHost.value ? mentionOptions({ bots: selectedHost.value.bots, projects: selectedHost.value.projects, members: props.mentions, self: bot.value }) : [],
)
const options = computed(() => (at.value ? filterMentions(all.value, at.value.query) : []))
function track(): void {
  const el = area.value
  if (!el) return
  at.value = mentionAt(text.value.slice(0, el.selectionStart))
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
      void insert(options.value[picked.value]!.label)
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

// ---- pictures and files from the clipboard or dropped on the chat ----
/** A small picture of each image attached here, by its path. */
const previews = ref<Record<string, string>>({})
const adding = ref(0)
const notice = ref('')
const MAX = 8 * 1024 * 1024
function base64(f: File): Promise<string> {
  return new Promise((resolve, reject) => {
    const r = new FileReader()
    r.onload = () => resolve(String(r.result).split(',', 2)[1] ?? '')
    r.onerror = () => reject(r.error ?? new Error('could not read it'))
    r.readAsDataURL(f)
  })
}
/** A pasted picture has no name of its own ("image.png"): give it one that says when. */
function nameOf(f: File, onDisk: boolean): string {
  if (onDisk || !f.type.startsWith('image/')) return f.name || 'file'
  const ext = f.name.includes('.') ? f.name.split('.').pop() : f.type.split('/')[1] || 'png'
  const t = new Date()
  const two = (n: number): string => String(n).padStart(2, '0')
  return `Pasted ${t.getFullYear()}-${two(t.getMonth() + 1)}-${two(t.getDate())} ${two(t.getHours())}.${two(t.getMinutes())}.${two(t.getSeconds())}.${ext}`
}
async function addFiles(list: File[]): Promise<void> {
  const host = selectedHost.value
  if (!host || !list.length) return
  notice.value = ''
  for (const f of list) {
    // A file on this Mac is attached where it is; anything else is sent to the host.
    const onDisk = host.local ? window.bosunShell.pathOf(f) : ''
    const name = nameOf(f, !!onDisk)
    let path = onDisk
    if (!path) {
      if (f.size > MAX) {
        notice.value = `${name} is too large to send: 8 MB at most.`
        continue
      }
      adding.value++
      try {
        path = (await host.client.call('file.upload', { name, data: await base64(f) })).path
      } catch (e) {
        notice.value = `Could not attach ${name}: ${(e as Error).message}`
        continue
      } finally {
        adding.value--
      }
    }
    if (files.value.some((a) => a.path === path)) continue
    files.value.push({ name, path })
    if (f.type.startsWith('image/')) previews.value[path] = URL.createObjectURL(f)
  }
}
function remove(i: number): void {
  const [gone] = files.value.splice(i, 1)
  const url = gone && previews.value[gone.path]
  if (url) {
    URL.revokeObjectURL(url)
    delete previews.value[gone.path]
  }
}
function onPaste(e: ClipboardEvent): void {
  const list = [...(e.clipboardData?.files ?? [])]
  if (!list.length) return
  // A picture copied with words (from a web page) still pastes the words.
  if (!e.clipboardData?.types.includes('text/plain')) e.preventDefault()
  void addFiles(list)
}
const dragging = ref(false)
const carriesFiles = (e: DragEvent): boolean => !!e.dataTransfer?.types.includes('Files')
function onDragOver(e: DragEvent): void {
  if (!carriesFiles(e)) return
  // Dropped anywhere on the window, files come here (and never replace the page).
  e.preventDefault()
  if (e.dataTransfer) e.dataTransfer.dropEffect = 'copy'
  dragging.value = true
}
function onDragLeave(e: DragEvent): void {
  if (!e.relatedTarget) dragging.value = false
}
function onDrop(e: DragEvent): void {
  dragging.value = false
  if (!carriesFiles(e)) return
  e.preventDefault()
  void addFiles([...(e.dataTransfer?.files ?? [])])
  area.value?.focus()
}
onMounted(() => {
  window.addEventListener('dragover', onDragOver)
  window.addEventListener('dragleave', onDragLeave)
  window.addEventListener('drop', onDrop)
})
onBeforeUnmount(() => {
  window.removeEventListener('dragover', onDragOver)
  window.removeEventListener('dragleave', onDragLeave)
  window.removeEventListener('drop', onDrop)
  for (const url of Object.values(previews.value)) URL.revokeObjectURL(url)
})

defineExpose({ focus: () => area.value?.focus() })
</script>

<template>
  <div class="relative mx-auto w-full max-w-3xl px-6 pb-5">
    <ul v-if="options.length" class="absolute bottom-full left-6 z-10 mb-1 w-[280px] overflow-hidden rounded-xl border border-border bg-popover p-1 shadow-lg" role="listbox" aria-label="Tag a bot or project" data-testid="mention-list">
      <li
        v-for="(o, i) in options" :key="o.kind + o.id" role="option" :aria-selected="i === picked" data-testid="mention-option" :data-label="o.label" :data-kind="o.kind"
        class="flex h-9 cursor-default items-center gap-2.5 rounded-lg px-2" :class="i === picked && 'bg-accent'" @mousedown.prevent="insert(o.label)" @mousemove="picked = i">
        <BotFace v-if="o.kind === 'bot'" :color="o.colour" :size="20" still class="shrink-0" />
        <span v-else-if="o.kind === 'project'" class="grid size-5 shrink-0 place-items-center rounded-md" :style="{ background: `color-mix(in srgb, ${o.colour} 22%, transparent)`, color: o.colour }">
          <component :is="projectIcon(o.icon)" :size="12" :stroke-width="2" />
        </span>
        <span v-else class="grid size-5 shrink-0 place-items-center rounded-md bg-secondary text-muted-foreground"><UsersRound :size="12" :stroke-width="2" /></span>
        <span class="min-w-0 flex-1 truncate" data-testid="mention-name">{{ o.name }}</span>
        <span class="shrink-0 text-xs text-faint-foreground" data-testid="mention-detail">{{ o.detail }}</span>
      </li>
    </ul>
    <div
      class="relative rounded-composer border border-border bg-card px-2 py-1.5 focus-within:border-input" :class="dragging && 'border-ring'" data-testid="composer-box" :data-dragging="dragging || undefined">
      <div v-if="dragging" class="pointer-events-none absolute inset-1 z-10 grid place-items-center rounded-[inherit] border border-dashed border-ring bg-card/90 text-[13px] text-muted-foreground" data-testid="drop-hint">
        Drop to attach
      </div>
      <div v-if="files.length || adding" class="flex flex-wrap items-center gap-1.5 px-2 pt-1.5" data-testid="attachments">
        <span v-for="(f, i) in files" :key="f.path" class="inline-flex h-6 max-w-64 items-center gap-1 rounded-md bg-secondary pr-1 pl-1 text-xs" :class="!previews[f.path] && 'pl-2'" data-testid="attachment" :data-name="f.name">
          <button v-if="previews[f.path]" type="button" class="shrink-0 cursor-zoom-in rounded-sm" :aria-label="`Open ${f.name}`" @click="openPicture(($event.currentTarget as HTMLElement).querySelector('img')!, $event.currentTarget as HTMLElement)">
            <img :src="previews[f.path]" :alt="f.name" class="size-5 rounded-sm object-cover" data-testid="attachment-preview" />
          </button>
          <span class="min-w-0 truncate">{{ f.name }}</span>
          <button type="button" class="shrink-0 rounded hover:bg-accent" :aria-label="`Remove ${f.name}`" @click="remove(i)"><X :size="12" /></button>
        </span>
        <span v-if="adding" class="text-xs text-faint-foreground" data-testid="attaching">Attaching…</span>
      </div>
      <p v-if="notice" class="px-2 pt-1 text-xs text-destructive" role="alert" data-testid="attach-error">{{ notice }}</p>
      <textarea
        ref="area" v-model="text" rows="1" data-testid="composer" :placeholder="placeholder"
        class="selectable block max-h-[200px] min-h-8 w-full resize-none bg-transparent px-2 py-1.5 leading-5 outline-none placeholder:text-faint-foreground"
        @input="(grow(), track())" @keydown="onKey" @paste="onPaste" @click="track" @keyup.left="track" @keyup.right="track" @blur="at = null" />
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
          v-else type="button" data-testid="send" :disabled="(!text.trim() && !files.length) || adding > 0"
          class="grid size-8 shrink-0 place-items-center rounded-full bg-primary text-primary-foreground transition-opacity disabled:opacity-25" aria-label="Send" @click="submit">
          <ArrowUp :size="16" :stroke-width="2" />
        </button>
      </div>
    </div>
  </div>
</template>
