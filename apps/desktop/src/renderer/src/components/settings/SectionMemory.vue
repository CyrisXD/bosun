<script setup lang="ts">
// What the bot remembers: its memory files. Read, edit, delete, or forget one line; its history
// (restore an earlier version) and the tidy-up.
import type { Bot, MemoryFile, MemoryVersion } from '@bosun/client'
import { UiButton } from '@bosun/ui'
import { X } from 'lucide-vue-next'
import { computed, ref, watch } from 'vue'
import { AREA, FIELD, ICON, LIST } from '../../lib/botEdit'
import { shortTime } from '@bosun/ui/lib/time'
import { type HostConn, app } from '../../store'
import SettingsGroup from './SettingsGroup.vue'
import SettingsRow from '../SettingsRow.vue'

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

const history = ref<MemoryVersion[]>([])
const tidying = ref(false)
const tidied = ref('')
const SOURCE: Record<string, string> = { bot: 'by the bot', owner: 'by you', tidy: 'tidy-up', clear: 'chat cleared', restore: 'restored', start: 'before history' }
/** What a version changed from the one before it, in a few words. */
function change(i: number): string {
  const now = history.value[i]!.text.split('\n').filter((l) => l.trim())
  const before = history.value[i + 1]?.text.split('\n').filter((l) => l.trim())
  if (!before) return `${now.length} ${now.length === 1 ? 'line' : 'lines'}`
  const added = now.filter((l) => !before.includes(l)).length
  const removed = before.filter((l) => !now.includes(l)).length
  return [added && `+${added}`, removed && `−${removed}`].filter(Boolean).join(' ') || 'no line changed'
}
async function loadHistory(): Promise<void> {
  history.value = await call('memory.history', { bot_id: props.bot.id }).catch(() => [])
}
async function restore(v: MemoryVersion): Promise<void> {
  try {
    await call('memory.restore', { bot_id: props.bot.id, id: v.id })
    await load()
  } catch (e) {
    error.value = (e as Error).message
  }
}
async function tidy(): Promise<void> {
  tidying.value = true
  tidied.value = ''
  try {
    tidied.value = (await call('memory.tidy', { bot_id: props.bot.id })).note
    await load()
  } catch (e) {
    tidied.value = (e as Error).message
  } finally {
    tidying.value = false
  }
}
async function setNightly(on: boolean): Promise<void> {
  await call('bot.update', { id: props.bot.id, settings: { ...props.bot.settings, nightly_tidy: on } }).catch((e: Error) => (error.value = e.message))
}

async function load(keep = true): Promise<void> {
  error.value = ''
  void loadHistory()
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
    <SettingsGroup hint="The bot writes these files itself and reads them at the start of every turn.">
    <div class="flex flex-wrap items-center gap-1 pb-3" role="tablist" aria-label="Memory files">
      <button
        v-for="f in files" :key="f.name" type="button" role="tab" :aria-selected="open === f.name" data-testid="memory-file" :data-name="f.name"
        class="h-7 rounded-lg px-2.5 text-[13px]" :class="open === f.name ? 'bg-accent text-foreground' : 'text-muted-foreground hover:bg-secondary hover:text-foreground'"
        @click="((open = f.name), read())">
        {{ f.main ? 'Main memory' : f.name }}
      </button>
      <form class="ml-auto flex items-center gap-1.5" @submit.prevent="add">
        <input v-model="newName" placeholder="New file" aria-label="New memory file" data-testid="memory-new-name" :class="FIELD" class="!h-7 !w-[130px] text-[13px]" />
        <UiButton size="sm" type="submit" class="!h-7" data-testid="memory-add" :disabled="!newName.trim()">Add</UiButton>
      </form>
    </div>
    <template v-if="current">
      <textarea v-model="text" rows="10" aria-label="Memory" data-testid="memory-text" placeholder="Nothing remembered yet." :class="AREA" class="font-mono text-[13px] leading-5" @change="save" />
      <div class="flex items-center gap-3 pt-1.5 text-xs text-faint-foreground">
        <span>{{ current.name }}<template v-if="current.updated_at"> · changed {{ shortTime(current.updated_at) }}</template></span>
        <UiButton v-if="!current.main" class="ml-auto" size="xs" variant="ghost" data-testid="memory-delete" @click="remove">{{ confirmDelete ? 'Delete this file' : 'Delete file' }}</UiButton>
      </div>
    </template>
    </SettingsGroup>
    <SettingsGroup v-if="current && lines.length" title="Forget a line" hint="Take one thing out without editing the file.">
        <ul :class="LIST" data-testid="memory-lines">
          <li v-for="l in lines" :key="l.i" class="flex min-h-10 items-center gap-2 py-1 pr-1.5 pl-4 text-[13px]" data-testid="memory-line">
            <span class="selectable min-w-0 flex-1 truncate">{{ l.line }}</span>
            <button type="button" :class="ICON" aria-label="Forget this line" data-testid="memory-forget" @click="forget(l.i)"><X :size="14" /></button>
          </li>
        </ul>
    </SettingsGroup>
    <SettingsGroup title="Tidy-up" hint="Merges lines that say the same thing and retires stale ones. Taken-out lines go to archive.md; History can undo it.">
      <div :class="LIST">
        <SettingsRow label="Tidy every night" hint="Between 3 and 6 AM, only when memory changed. Uses the agent's cheapest model.">
          <input type="checkbox" class="switch" :checked="bot.settings.nightly_tidy" aria-label="Tidy every night" data-testid="memory-nightly" @change="setNightly(($event.target as HTMLInputElement).checked)" />
        </SettingsRow>
        <SettingsRow label="Tidy now" :hint="tidied || undefined">
          <UiButton size="sm" :disabled="tidying" data-testid="memory-tidy" @click="tidy">{{ tidying ? 'Tidying…' : 'Tidy now' }}</UiButton>
        </SettingsRow>
      </div>
    </SettingsGroup>
    <SettingsGroup v-if="history.length" title="History" hint="Every change to the main memory. Restore puts a version back, and can be undone the same way.">
      <ul :class="LIST" data-testid="memory-history">
        <li v-for="(v, i) in history.slice(0, 20)" :key="v.id" class="flex min-h-10 items-center gap-3 py-1 pr-1.5 pl-4 text-[13px]" data-testid="memory-version">
          <span class="shrink-0 tabular-nums text-muted-foreground">{{ shortTime(v.at) }}</span>
          <span class="min-w-0 flex-1 truncate">{{ SOURCE[v.source] ?? v.source }} <span class="text-faint-foreground">· {{ change(i) }}</span></span>
          <span v-if="i === 0" class="shrink-0 pr-2 text-faint-foreground">Now</span>
          <UiButton v-else size="xs" variant="ghost" data-testid="memory-restore" @click="restore(v)">Restore</UiButton>
        </li>
      </ul>
    </SettingsGroup>
    <p v-if="error" class="mt-2 text-[13px] text-destructive">{{ error }}</p>
  </div>
</template>
