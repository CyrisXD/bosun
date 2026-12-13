<script setup lang="ts">
// The message field: grows with the text, sends on the arrow, takes a photo from the library, and
// offers bots and projects to tag after an "@" (a group's members first), and the bot's skills
// and Bosun's commands after a "/" at the start of a line (as on the desktop).
import type { Attachment, Bot, BotSkill, MentionRef } from '@bosun/client'
import {
  BotFace, type SlashCommand, type SlashOption, commandIn, filterMentions, filterSlash, literalSlash, mentionAt, mentionOptions, mentionsIn, slashAt, slashOptions, spendLine,
} from '@bosun/ui'
import { ArrowUp, BookmarkPlus, Eraser, FolderGit2, ImagePlus, Shrink, Square, UsersRound, Wallet, Wrench, X } from 'lucide-vue-next'
import { computed, nextTick, ref, watch } from 'vue'
import { mark } from '../measure'
import type { Host } from '../store'

/** `mentions`: a group's members, offered first. `self`: the bot whose chat this is. */
const props = defineProps<{ host: Host; chatId: string; busy: boolean; placeholder: string; mentions?: Bot[]; self?: Bot | null }>()
const emit = defineEmits<{ send: [text: string, files: Attachment[], mentions: MentionRef[], skill?: string]; stop: []; clear: [] }>()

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
  let body = text.value.trim()
  const asked = skill.value
  if ((!body && !files.value.length && !asked) || uploading.value) return
  if (!asked && !files.value.length) {
    const cmd = commandIn(body)
    if (cmd && COMMANDS_HERE.includes(cmd.name)) return command(cmd.name, cmd.arg)
  }
  if (!asked) body = literalSlash(body)
  const sending = files.value
  const tags = mentionsIn(body, all.value)
  text.value = ''
  skill.value = ''
  note.value = ''
  files.value = []
  at.value = null
  slash.value = null
  await nextTick()
  grow()
  emit('send', body, sending, tags, asked || undefined)
}

// ---- /: the bot's skills and Bosun's commands ----
/** What the phone runs itself: the model, approvals and memory are changed on the desktop. */
const COMMANDS_HERE: SlashCommand[] = ['clear', 'compact', 'remember', 'usage', 'stop']
const ICON = { clear: Eraser, compact: Shrink, remember: BookmarkPlus, usage: Wallet, stop: Square } as Record<string, typeof Eraser>
const slash = ref<{ start: number; query: string } | null>(null)
const skill = ref('')
const note = ref('')
const skillLists = ref<{ bot?: SlashOption['bot']; skills: BotSkill[] }[]>([])
const slashShown = computed(() => (slash.value ? filterSlash(slashOptions({ skills: skillLists.value, commands: COMMANDS_HERE }), slash.value.query, 8) : []))
const slashRows = computed(() => slashShown.value.map((o, i) => ({ o, head: i === 0 || slashShown.value[i - 1]!.kind !== o.kind ? (o.kind === 'skill' ? 'Skills' : 'Commands') : '' })))
async function loadSkills(): Promise<void> {
  const who = props.self ? [props.self] : (props.mentions ?? [])
  skillLists.value = await Promise.all(
    who.map(async (b) => ({
      bot: props.self ? undefined : { id: b.id, name: b.name, colour: b.colour, label: all.value.find((o) => o.kind === 'bot' && o.id === b.id)?.label ?? b.name },
      skills: await props.host.client.call('bot.skills', { bot_id: b.id }).catch(() => [] as BotSkill[]),
    })),
  )
}
watch(() => [props.self?.id, (props.mentions ?? []).map((b) => b.id).join()], loadSkills, { immediate: true })
async function setText(value: string, caret: number): Promise<void> {
  text.value = value
  slash.value = null
  await nextTick()
  area.value?.focus()
  area.value?.setSelectionRange(caret, caret)
  grow()
}
async function pickSlash(o: SlashOption): Promise<void> {
  const el = area.value
  if (!el || !slash.value) return
  const head = text.value.slice(0, slash.value.start)
  const tail = text.value.slice(el.selectionStart).replace(/^ /, '')
  if (o.kind === 'skill') {
    skill.value = o.name
    const tag = o.bot && !mentionsIn(text.value, all.value).some((m) => m.id === o.bot!.id) ? `@${o.bot.label} ` : ''
    return setText(tag + head + tail, tag.length + head.length)
  }
  if (o.arg) return setText(`${head}/${o.name} ${tail}`, head.length + o.name.length + 2)
  await setText(head + tail, head.length)
  await command(o.name as SlashCommand, '', false)
}
async function command(name: SlashCommand, arg: string, typed = true): Promise<void> {
  const done = (): void => {
    if (typed) text.value = ''
    void nextTick(grow)
  }
  note.value = ''
  error.value = ''
  try {
    if (name === 'clear') return done(), emit('clear')
    if (name === 'stop') return done(), emit('stop')
    if (name === 'remember') {
      if (!arg) return void (note.value = 'Write the fact after /remember.')
      await props.host.client.call('memory.add', props.self ? { bot_id: props.self.id, fact: arg } : { chat_id: props.chatId, fact: arg })
      done()
      note.value = `Remembered: ${arg}`
    } else if (name === 'compact') {
      done()
      note.value = 'Compacting…'
      note.value = (await props.host.client.call('chat.compact', { chat_id: props.chatId })) ? 'Compacted.' : 'Nothing to compact yet.'
    } else if (name === 'usage') {
      done()
      const who = props.self ? [props.self] : (props.mentions ?? [])
      const lines = await Promise.all(who.map(async (b) => spendLine(b.name, (await props.host.client.call('usage.bot', { id: b.id })).bot)))
      note.value = lines.join(' ')
    }
  } catch (e) {
    note.value = ''
    error.value = (e as Error).message
  }
}
function onBack(e: KeyboardEvent): void {
  const el = area.value
  if (skill.value && el && el.selectionStart === 0 && el.selectionEnd === 0) {
    e.preventDefault()
    skill.value = ''
  }
}

// ---- @: tag a bot or project ----
const at = ref<{ start: number; query: string } | null>(null)
const all = computed(() => mentionOptions({ bots: props.host.bots, projects: props.host.projects, members: props.mentions, self: props.self }))
const options = computed(() => (at.value ? filterMentions(all.value, at.value.query, 5) : []))
function onInput(): void {
  mark('typed')
  grow()
  note.value = ''
  const el = area.value
  if (!el) return
  const before = text.value.slice(0, el.selectionStart)
  slash.value = slashAt(before)
  at.value = slash.value ? null : mentionAt(before)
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
    <div v-if="slashShown.length" class="mb-2 max-h-[45vh] overflow-y-auto rounded-xl border border-border bg-popover" role="listbox" aria-label="Skills and commands" data-testid="slash-list">
      <template v-for="r in slashRows" :key="r.o.kind + r.o.name + (r.o.bot?.id ?? '')">
        <div v-if="r.head" role="presentation" class="px-3 pt-2 pb-1 text-[13px] text-faint-foreground">{{ r.head }}</div>
        <button type="button" role="option" class="press flex h-11 w-full items-center gap-2.5 px-3 text-left" data-testid="slash-option" :data-name="r.o.name" :data-kind="r.o.kind" @click="pickSlash(r.o)">
          <BotFace v-if="r.o.bot" :color="r.o.bot.colour" :size="24" still class="shrink-0" />
          <span v-else class="grid size-6 shrink-0 place-items-center rounded-md bg-secondary text-muted-foreground">
            <component :is="r.o.kind === 'skill' ? Wrench : ICON[r.o.name]" :size="14" :stroke-width="2" />
          </span>
          <span class="shrink-0">/{{ r.o.name }}<span v-if="r.o.arg" class="text-faint-foreground">{{ ` ${r.o.arg}` }}</span></span>
          <span class="min-w-0 flex-1 truncate text-[13px] text-muted-foreground">{{ r.o.bot ? `${r.o.bot.name} · ` : '' }}{{ r.o.description }}</span>
        </button>
      </template>
    </div>
    <div v-else-if="options.length" class="mb-2 overflow-hidden rounded-xl border border-border bg-popover" role="listbox" aria-label="Tag a bot or project" data-testid="mention-list">
      <button v-for="o in options" :key="o.kind + o.id" type="button" role="option" class="press flex h-11 w-full items-center gap-2.5 px-3 text-left" data-testid="mention" :data-label="o.label" :data-kind="o.kind" @click="insert(o.label)">
        <BotFace v-if="o.kind === 'bot'" :color="o.colour" :size="24" still class="shrink-0" />
        <span v-else class="grid size-6 shrink-0 place-items-center rounded-md" :style="o.kind === 'project' ? { background: `color-mix(in srgb, ${o.colour} 22%, transparent)`, color: o.colour } : undefined" :class="o.kind === 'everyone' && 'bg-secondary text-muted-foreground'">
          <FolderGit2 v-if="o.kind === 'project'" :size="14" :stroke-width="2" /><UsersRound v-else :size="14" :stroke-width="2" />
        </span>
        <span class="min-w-0 flex-1 truncate">{{ o.name }}</span><span class="shrink-0 text-[13px] text-muted-foreground">{{ o.detail }}</span>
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
    <p v-if="note" class="mb-2 text-[13px] text-muted-foreground" role="status" data-testid="composer-note">{{ note }}</p>
    <div v-if="skill" class="mb-2 flex">
      <span class="inline-flex h-8 items-center gap-1 rounded-lg bg-secondary pr-1 pl-2.5 text-[13px] font-medium" data-testid="composer-skill" :data-name="skill">
        /{{ skill }}
        <button type="button" class="grid size-6 place-items-center rounded-md text-muted-foreground" :aria-label="`Remove /${skill}`" @click="skill = ''"><X :size="14" /></button>
      </span>
    </div>
    <div class="mb-2 flex items-end gap-1.5">
      <button type="button" class="press grid size-11 shrink-0 place-items-center rounded-full text-muted-foreground" aria-label="Attach a photo" data-testid="attach" @click="picker?.click()">
        <ImagePlus :size="22" :stroke-width="1.75" />
      </button>
      <input ref="picker" type="file" accept="image/*" multiple class="hidden" data-testid="attach-input" @change="picked" />
      <textarea
        ref="area" v-model="text" rows="1" :placeholder="placeholder" enterkeyhint="send"
        class="selectable min-h-11 min-w-0 flex-1 resize-none rounded-composer border border-input bg-transparent px-4 py-[10px] leading-[22px] outline-none placeholder:text-faint-foreground focus:border-ring"
        data-testid="composer" @input="onInput" @keydown.enter.exact.prevent="slashShown.length ? pickSlash(slashShown[0]!) : submit()" @keydown.backspace="onBack" />
      <button v-if="busy && !text.trim() && !skill" type="button" class="grid size-11 shrink-0 place-items-center rounded-full bg-secondary" aria-label="Stop" data-testid="stop" @click="emit('stop')">
        <Square :size="16" fill="currentColor" />
      </button>
      <button
        v-else type="button" class="grid size-11 shrink-0 place-items-center rounded-full bg-primary text-primary-foreground disabled:opacity-30" aria-label="Send" data-testid="send"
        :disabled="(!text.trim() && !files.length && !skill) || uploading" @click="submit">
        <ArrowUp :size="20" :stroke-width="2" />
      </button>
    </div>
  </div>
</template>
