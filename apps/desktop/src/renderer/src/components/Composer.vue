<script setup lang="ts">
import type { Attachment } from '@bosun/client'
import { ArrowUp, Paperclip, Square, X } from 'lucide-vue-next'
import { nextTick, ref } from 'vue'
import { selectedHost, send, stopTurn } from '../store'

defineProps<{ busy: boolean; placeholder: string }>()
// Typing only touches this component: the message list never re-renders for a keystroke.
const text = ref('')
const files = ref<Attachment[]>([])
const area = ref<HTMLTextAreaElement>()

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

function onKey(e: KeyboardEvent): void {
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
  <div class="mx-auto w-full max-w-3xl px-6 pb-5">
    <div class="rounded-composer border border-border bg-card px-2 py-1.5 focus-within:border-input">
      <div v-if="files.length" class="flex flex-wrap gap-1.5 px-2 pt-1.5">
        <span v-for="(f, i) in files" :key="f.path" class="inline-flex h-6 items-center gap-1 rounded-md bg-secondary pr-1 pl-2 text-xs">
          {{ f.name }}
          <button type="button" class="rounded hover:bg-accent" :aria-label="`Remove ${f.name}`" @click="files.splice(i, 1)"><X :size="12" /></button>
        </span>
      </div>
      <div class="flex items-end gap-1">
        <button v-if="selectedHost?.local" type="button" class="grid size-8 shrink-0 place-items-center rounded-full text-muted-foreground hover:bg-accent hover:text-foreground" aria-label="Attach files" @click="attach">
          <Paperclip :size="16" :stroke-width="1.75" />
        </button>
        <textarea
          ref="area" v-model="text" rows="1" data-testid="composer" :placeholder="placeholder"
          class="selectable max-h-[200px] min-h-8 flex-1 resize-none bg-transparent py-1.5 leading-5 outline-none placeholder:text-faint-foreground"
          @input="grow" @keydown="onKey" />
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
