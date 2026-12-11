<script setup lang="ts">
// What the bot remembers: its memory files. Read, edit, delete, or forget one line.
import type { Bot, MemoryFile } from '@bosun/client'
import { UiButton } from '@bosun/ui'
import { X } from 'lucide-vue-next'
import { computed, ref, watch } from 'vue'
import { AREA, FIELD } from '../../lib/botEdit'
import { shortTime } from '@bosun/ui/lib/time'
import { type HostConn, app } from '../../store'

const props = defineProps<{ host: HostConn; bot: Bot }>()
const files = ref<MemoryFile[]>([])
const open = ref('')
const text = ref('')
const newName = ref('')
const error = ref('')
const confirmDelete = ref(false)
const call = props.host.client.call.bind(props.host.client)
const current = computed(() => files.value.find((f) => f.name === open.value) ?? null)
const lines = computed(() => text.value.split('\n').map((line, i) => ({ line, i })).filter((l) => l.line.trim()))

async function load(keep = true): Promise<void> {
  error.value = ''
  files.value = await call('memory.files', { bot_id: props.bot.id }).catch(() => [])
  if (!keep || !current.value) open.value = files.value[0]?.name ?? ''
  await read()
}
async function read(): Promise<void> {
  confirmDelete.value = false
  text.value = open.value ? await call('memory.read', { bot_id: props.bot.id, name: open.value }).catch(() => '') : ''
}
async function save(): Promise<void> {
  if (!open.value) return
  try {
    await call('memory.write', { bot_id: props.bot.id, name: open.value, text: text.value })
    files.value = await call('memory.files', { bot_id: props.bot.id })
  } catch (e) {
    error.value = (e as Error).message
  }
}
function forget(i: number): void {
  const all = text.value.split('\n')
  all.splice(i, 1)
  text.value = all.join('\n')
  void save()
}
async function add(): Promise<void> {
  const name = newName.value.trim().replace(/\.md$/, '')
  if (!name) return
  try {
    await call('memory.write', { bot_id: props.bot.id, name: `${name}.md`, text: '' })
    newName.value = ''
    open.value = `${name}.md`
    await load()
  } catch (e) {
    error.value = (e as Error).message
  }
}
async function remove(): Promise<void> {
  if (!confirmDelete.value) {
    confirmDelete.value = true
    return
  }
  await call('memory.delete', { bot_id: props.bot.id, name: open.value }).catch((e: Error) => (error.value = e.message))
  await load(false)
}
watch(() => props.bot.id, () => load(false), { immediate: true })
// The bot rewrites its memory while it works. Leave a file alone while it is being edited here.
watch(
  () => app.memoryTick,
  () => document.activeElement?.getAttribute('data-testid') !== 'memory-text' && load(),
)
</script>

<template>
  <div>
    <p class="pb-2 text-[13px] leading-[18px] text-muted-foreground">The bot writes these files itself and reads them at the start of every turn.</p>
    <div class="flex flex-wrap gap-1.5 pb-3" role="tablist" aria-label="Memory files">
      <button
        v-for="f in files" :key="f.name" type="button" role="tab" :aria-selected="open === f.name" data-testid="memory-file" :data-name="f.name"
        class="h-7 rounded-lg px-2.5 text-[13px]" :class="open === f.name ? 'bg-secondary text-foreground' : 'text-muted-foreground hover:text-foreground'"
        @click="((open = f.name), read())">
        {{ f.main ? 'Main memory' : f.name }}
      </button>
      <form class="ml-auto flex items-center gap-1.5" @submit.prevent="add">
        <input v-model="newName" placeholder="New file" aria-label="New memory file" data-testid="memory-new-name" :class="FIELD" class="!h-7 !w-[130px] text-[13px]" />
        <UiButton size="sm" type="submit" data-testid="memory-add" :disabled="!newName.trim()">Add</UiButton>
      </form>
    </div>
    <template v-if="current">
      <textarea v-model="text" rows="10" aria-label="Memory" data-testid="memory-text" placeholder="Nothing remembered yet." :class="AREA" class="font-mono text-[13px] leading-5" @change="save" />
      <div class="flex items-center gap-3 pt-1.5 text-xs text-faint-foreground">
        <span>{{ current.name }}<template v-if="current.updated_at"> · changed {{ shortTime(current.updated_at) }}</template></span>
        <UiButton v-if="!current.main" class="ml-auto" size="xs" variant="ghost" data-testid="memory-delete" @click="remove">{{ confirmDelete ? 'Delete this file' : 'Delete file' }}</UiButton>
      </div>
      <template v-if="lines.length">
        <h3 class="pt-5 pb-1.5 text-[13px] text-muted-foreground">Forget a line</h3>
        <ul class="divide-y divide-border rounded-xl border border-border" data-testid="memory-lines">
          <li v-for="l in lines" :key="l.i" class="flex min-h-9 items-center gap-2 py-1 pr-1.5 pl-3.5 text-[13px]" data-testid="memory-line">
            <span class="selectable min-w-0 flex-1 truncate">{{ l.line }}</span>
            <button type="button" class="grid size-7 shrink-0 place-items-center rounded-lg text-muted-foreground hover:bg-accent hover:text-foreground" aria-label="Forget this line" data-testid="memory-forget" @click="forget(l.i)"><X :size="14" /></button>
          </li>
        </ul>
      </template>
    </template>
    <p v-if="error" class="mt-2 text-[13px] text-destructive">{{ error }}</p>
  </div>
</template>
