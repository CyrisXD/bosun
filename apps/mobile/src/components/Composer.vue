<script setup lang="ts">
// The message field: grows with the text, sends on the arrow, takes a photo from the library, and
// offers the members of a group after an "@".
import type { Attachment } from '@bosun/client'
import { ArrowUp, ImagePlus, Square, X } from 'lucide-vue-next'
import { computed, nextTick, ref } from 'vue'
import { mark } from '../measure'
import type { Host } from '../store'

const props = defineProps<{ host: Host; busy: boolean; placeholder: string; mentions?: { name: string; colour: string }[] }>()
const emit = defineEmits<{ send: [text: string, files: Attachment[]]; stop: [] }>()

const text = ref('')
const files = ref<Attachment[]>([])
const area = ref<HTMLTextAreaElement>()
const picker = ref<HTMLInputElement>()
const uploading = ref(false)
const error = ref('')

function grow(): void {
  const el = area.value
  if (!el) return
  el.style.height = 'auto'
  el.style.height = `${Math.min(el.scrollHeight, 132)}px`
}
async function submit(): Promise<void> {
  const body = text.value.trim()
  if ((!body && !files.value.length) || uploading.value) return
  const sending = files.value
  text.value = ''
  files.value = []
  at.value = null
  await nextTick()
  grow()
  emit('send', body, sending)
}

// ---- @ for groups ----
const at = ref<{ start: number; query: string } | null>(null)
function handle(name: string): string {
  const first = name.split(' ')[0] ?? name
  const shared = (props.mentions ?? []).filter((m) => (m.name.split(' ')[0] ?? '').toLowerCase() === first.toLowerCase()).length > 1
  return shared ? name.replaceAll(' ', '') : first
}
const options = computed(() => {
  if (!at.value || !props.mentions?.length) return []
  const q = at.value.query.toLowerCase()
  const all = [...props.mentions.map((m) => ({ ...m, handle: handle(m.name) })), { name: 'Everyone', colour: '', handle: 'everyone' }]
  return all.filter((m) => m.handle.toLowerCase().startsWith(q) || m.name.toLowerCase().startsWith(q))
})
function onInput(): void {
  mark('typed')
  grow()
  const el = area.value
  if (!el || !props.mentions?.length) return
  const before = text.value.slice(0, el.selectionStart)
  const m = /(^|\s)@([\p{L}\p{N}_-]*)$/u.exec(before)
  at.value = m ? { start: before.length - (m[2] ?? '').length - 1, query: m[2] ?? '' } : null
}
async function insert(h: string): Promise<void> {
  const el = area.value
  if (!el || !at.value) return
  const head = `${text.value.slice(0, at.value.start)}@${h} `
  text.value = head + text.value.slice(el.selectionStart)
  at.value = null
  await nextTick()
  el.focus()
  el.setSelectionRange(head.length, head.length)
  grow()
}

// ---- a photo from the library ----
/** Photos from a phone are large. Anything over about 3 MB is redrawn smaller as a JPEG. */
async function prepared(file: File): Promise<Blob> {
  if (file.size < 3_000_000 || !file.type.startsWith('image/')) return file
  const bitmap = await createImageBitmap(file)
  const scale = Math.min(1, 2000 / Math.max(bitmap.width, bitmap.height))
  const canvas = document.createElement('canvas')
  canvas.width = Math.round(bitmap.width * scale)
  canvas.height = Math.round(bitmap.height * scale)
  canvas.getContext('2d')?.drawImage(bitmap, 0, 0, canvas.width, canvas.height)
  return new Promise((resolve) => canvas.toBlob((b) => resolve(b ?? file), 'image/jpeg', 0.85))
}
function base64(blob: Blob): Promise<string> {
  return new Promise((resolve, reject) => {
    const reader = new FileReader()
    reader.onload = () => resolve(String(reader.result).split(',')[1] ?? '')
    reader.onerror = () => reject(new Error('could not read the photo'))
    reader.readAsDataURL(blob)
  })
}
async function picked(e: Event): Promise<void> {
  const input = e.target as HTMLInputElement
  const chosen = [...(input.files ?? [])]
  input.value = ''
  error.value = ''
  uploading.value = true
  try {
    for (const file of chosen) {
      const blob = await prepared(file)
      const name = blob === file ? file.name : file.name.replace(/\.[^.]+$/, '') + '.jpg'
      files.value.push(await props.host.client.call('file.upload', { name, data: await base64(blob) }))
    }
  } catch (err) {
    error.value = (err as Error).message
  }
  uploading.value = false
}
</script>

<template>
  <div class="safe-bottom shrink-0 border-t border-border bg-background px-3 pt-2" data-testid="composer-box">
    <div v-if="options.length" class="mb-2 overflow-hidden rounded-xl border border-border bg-popover" data-testid="mention-list">
      <button v-for="o in options" :key="o.handle" type="button" class="press flex h-11 w-full items-center gap-2.5 px-3 text-left" data-testid="mention" @click="insert(o.handle)">
        <i class="size-2 rounded-full" :style="{ background: o.colour || 'var(--faint-foreground)' }" />
        <span>{{ o.name }}</span><span class="text-muted-foreground">@{{ o.handle }}</span>
      </button>
    </div>
    <div v-if="files.length || uploading" class="mb-2 flex flex-wrap gap-1.5">
      <span v-for="(f, i) in files" :key="f.path" class="inline-flex h-8 items-center gap-1 rounded-lg border border-border pr-1 pl-2.5 text-[13px]" data-testid="attached">
        <span class="max-w-40 truncate">{{ f.name }}</span>
        <button type="button" class="grid size-6 place-items-center rounded-md text-muted-foreground" :aria-label="`Remove ${f.name}`" @click="files.splice(i, 1)"><X :size="14" /></button>
      </span>
      <span v-if="uploading" class="inline-flex h-8 items-center px-1 text-[13px] text-muted-foreground">Sending the photo…</span>
    </div>
    <p v-if="error" class="mb-2 text-[13px] text-destructive" data-testid="composer-error">{{ error }}</p>
    <div class="mb-2 flex items-end gap-1.5">
      <button type="button" class="press grid size-11 shrink-0 place-items-center rounded-full text-muted-foreground" aria-label="Attach a photo" data-testid="attach" @click="picker?.click()">
        <ImagePlus :size="22" :stroke-width="1.75" />
      </button>
      <input ref="picker" type="file" accept="image/*" multiple class="hidden" data-testid="attach-input" @change="picked" />
      <textarea
        ref="area" v-model="text" rows="1" :placeholder="placeholder" enterkeyhint="send"
        class="selectable min-h-11 min-w-0 flex-1 resize-none rounded-composer border border-input bg-transparent px-4 py-[10px] leading-[22px] outline-none placeholder:text-faint-foreground focus:border-ring"
        data-testid="composer" @input="onInput" @keydown.enter.exact.prevent="submit" />
      <button v-if="busy && !text.trim()" type="button" class="grid size-11 shrink-0 place-items-center rounded-full bg-secondary" aria-label="Stop" data-testid="stop" @click="emit('stop')">
        <Square :size="16" fill="currentColor" />
      </button>
      <button
        v-else type="button" class="grid size-11 shrink-0 place-items-center rounded-full bg-primary text-primary-foreground disabled:opacity-30" aria-label="Send" data-testid="send"
        :disabled="(!text.trim() && !files.length) || uploading" @click="submit">
        <ArrowUp :size="20" :stroke-width="2" />
      </button>
    </div>
  </div>
</template>
