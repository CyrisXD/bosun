<script setup lang="ts">
import { avatarById } from '../lib/avatars'
import type { Attachment, Bot, BotSkill } from '@bosun/client'
import {
  BotFace, type SlashCommand, type SlashOption, commandIn, filterMentions, filterSlash, literalSlash, mentionAt, mentionOptions, mentionsIn, openPicture, slashAt, slashOptions, spendLine,
} from '@bosun/ui'
import { ArrowUp, Paperclip, Square, UsersRound, X } from 'lucide-vue-next'
import { projectIcon } from '../lib/icons'
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { drafts } from '../lib/drafts'
import { app, chatKey, openMemory, requestClear, selectedBot, selectedChatId, selectedGroup, selectedHost, send, stopTurn } from '../store'
import ComposerControls from './ComposerControls.vue'
import SlashMenu from './SlashMenu.vue'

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
  let body = text.value.trim()
  const asked = skill.value
  if ((!body && !files.value.length && !asked) || adding.value) return
  if (!asked && !files.value.length) {
    // Bosun's own command, typed whole: run here, never sent to the bot.
    const cmd = commandIn(body)
    if (cmd && commands.value.includes(cmd.name)) return command(cmd.name, cmd.arg)
  }
  // `//` at the start is a literal slash.
  if (!asked) body = literalSlash(body)
  const sending = files.value
  const tags = mentionsIn(body, all.value)
  text.value = ''
  skill.value = ''
  files.value = []
  const shown = previews.value
  previews.value = {}
  notice.value = ''
  note.value = ''
  at.value = null
  slash.value = null
  await nextTick()
  grow()
  try {
    await send(body, sending, tags, asked || undefined)
    for (const url of Object.values(shown)) URL.revokeObjectURL(url)
  } catch (e) {
    // Not sent (a skill the bot no longer has, say): the message comes back to fix.
    text.value = body
    skill.value = asked
    files.value = sending
    previews.value = shown
    notice.value = (e as Error).message
    await nextTick()
    grow()
  }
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
  const before = text.value.slice(0, el.selectionStart)
  slash.value = slashAt(before)
  at.value = slash.value ? null : mentionAt(before)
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

// ---- /: the bot's skills and Bosun's commands ----
/** The `/word` being typed at the start of a line. */
const slash = ref<{ start: number; query: string } | null>(null)
/** The skill picked for this message: a chip before the text, sent as `chat.send`'s `skill`. */
const skill = ref('')
/** A quiet line above the field: what a command did. */
const note = ref('')
/** Skills of the bot that answers; in a group, each member's. */
const skillLists = ref<{ bot?: SlashOption['bot']; skills: BotSkill[] }[]>([])
const commands = computed<SlashCommand[]>(() =>
  bot.value ? ['clear', 'compact', 'model', 'thinking', 'approvals', 'remember', 'forget', 'usage', 'stop'] : ['clear', 'compact', 'remember', 'forget', 'usage', 'stop'],
)
const slashAll = computed(() => slashOptions({ skills: skillLists.value, commands: commands.value }))
const slashShown = computed(() => (slash.value ? filterSlash(slashAll.value, slash.value.query) : []))
let asking = 0
async function loadSkills(): Promise<void> {
  const host = selectedHost.value
  const ask = ++asking
  const who = bot.value ? [bot.value] : (props.mentions ?? [])
  if (!host || !who.length) return void (skillLists.value = [])
  const lists = await Promise.all(
    who.map(async (b) => {
      const label = all.value.find((o) => o.kind === 'bot' && o.id === b.id)?.label ?? b.name
      const skills = await host.client.call('bot.skills', { bot_id: b.id }).catch(() => [] as BotSkill[])
      return { bot: bot.value ? undefined : { id: b.id, name: b.name, colour: b.colour, label }, skills }
    }),
  )
  if (ask === asking) skillLists.value = lists
}
watch(() => [selectedHost.value?.key, bot.value?.id, (props.mentions ?? []).map((b) => b.id).join(), app.libraryTick], loadSkills, { immediate: true })
// Another chat: a picked skill and a command's line were for this one. What was typed and attached
// stays with its chat (an attachment's path only means something on its own host).
const draftKey = computed(() => (selectedHost.value && selectedChatId.value ? chatKey(selectedHost.value.key, selectedChatId.value) : ''))
function keepDraft(key: string): void {
  if (!key) return
  if (text.value || files.value.length) drafts.set(key, { text: text.value, files: files.value, previews: previews.value })
  else drafts.delete(key)
}
function takeDraft(key: string): void {
  const d = drafts.get(key)
  drafts.delete(key)
  text.value = d?.text ?? ''
  files.value = d?.files ?? []
  previews.value = d?.previews ?? {}
}
watch(draftKey, (key, was) => {
  skill.value = ''
  note.value = ''
  keepDraft(was)
  takeDraft(key)
})

const controls = ref<InstanceType<typeof ComposerControls> | null>(null)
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
    // In a group the member who has it is tagged, so they answer.
    const tag = o.bot && !mentionsIn(text.value, all.value).some((m) => m.id === o.bot!.id) ? `@${o.bot.label} ` : ''
    return setText(tag + head + tail, tag.length + head.length)
  }
  if (o.arg) return setText(`${head}/${o.name} ${tail}`, head.length + o.name.length + 2)
  await setText(head + tail, head.length)
  await command(o.name as SlashCommand, '', false)
}
/** Run one of Bosun's commands. None of them is a model call. `typed`: the message was the
 * command, so it goes once it ran (a command picked from the list was never in the text). */
async function command(name: SlashCommand, arg: string, typed = true): Promise<void> {
  const host = selectedHost.value
  const chatId = selectedChatId.value
  if (!host || !chatId) return
  const done = (): void => {
    if (!typed) return
    text.value = ''
    slash.value = null
    void nextTick(grow)
  }
  note.value = ''
  notice.value = ''
  try {
    switch (name) {
      case 'clear':
        done()
        return requestClear()
      case 'stop':
        done()
        if (!props.busy) note.value = 'Nothing is running.'
        return stopTurn()
      case 'model':
      case 'thinking':
        done()
        return controls.value?.open('run')
      case 'approvals':
        done()
        return controls.value?.open('approvals')
      case 'forget':
        done()
        return openMemory()
      case 'remember': {
        if (!arg) {
          note.value = 'Write the fact after /remember.'
          return
        }
        await host.client.call('memory.add', bot.value ? { bot_id: bot.value.id, fact: arg } : { chat_id: chatId, fact: arg })
        done()
        note.value = `Remembered: ${arg}`
        return
      }
      case 'compact': {
        done()
        note.value = 'Compacting…'
        const n = await host.client.call('chat.compact', { chat_id: chatId })
        note.value = n ? 'Compacted.' : 'Nothing to compact yet.'
        return
      }
      case 'usage': {
        done()
        if (!bot.value) {
          app.usageOpen = true
          return
        }
        const u = await host.client.call('usage.bot', { id: bot.value.id })
        note.value = spendLine(bot.value.name, u.bot)
        return
      }
    }
  } catch (e) {
    note.value = ''
    notice.value = (e as Error).message
  }
}

function onKey(e: KeyboardEvent): void {
  if (slashShown.value.length) {
    if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
      e.preventDefault()
      const n = slashShown.value.length
      picked.value = (picked.value + (e.key === 'ArrowDown' ? 1 : n - 1)) % n
      return
    }
    if ((e.key === 'Enter' || e.key === 'Tab') && !e.isComposing) {
      e.preventDefault()
      void pickSlash(slashShown.value[picked.value]!)
      return
    }
    if (e.key === 'Escape') {
      e.preventDefault()
      slash.value = null
      return
    }
  }
  // Backspace at the very start takes the skill chip away.
  const el = area.value
  if (e.key === 'Backspace' && skill.value && el && el.selectionStart === 0 && el.selectionEnd === 0) {
    e.preventDefault()
    skill.value = ''
    return
  }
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
  const key = draftKey.value
  notice.value = ''
  for (const f of list) {
    // A file on this computer is attached where it is; anything else is sent to the host.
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
    // The owner may have gone to another chat while it was sent: it belongs to the one it was added in.
    const into = key === draftKey.value ? { files: files.value, previews: previews.value } : drafts.get(key) ?? (key ? drafts.set(key, { text: '', files: [], previews: {} }).get(key)! : null)
    if (!into || into.files.some((a) => a.path === path)) continue
    into.files.push({ name, path })
    if (f.type.startsWith('image/')) into.previews[path] = URL.createObjectURL(f)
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
  if (drafts.has(draftKey.value)) takeDraft(draftKey.value)
  window.addEventListener('dragover', onDragOver)
  window.addEventListener('dragleave', onDragLeave)
  window.addEventListener('drop', onDrop)
})
onBeforeUnmount(() => {
  window.removeEventListener('dragover', onDragOver)
  window.removeEventListener('dragleave', onDragLeave)
  window.removeEventListener('drop', onDrop)
  keepDraft(draftKey.value)
})

defineExpose({
  focus: () => area.value?.focus(),
  /** Put words back in the field to edit (a queued message taken back). */
  setText: (t: string) => {
    text.value = t
    void nextTick(() => area.value?.focus())
  },
})
</script>

<template>
  <div class="chat-text relative mx-auto w-full max-w-[var(--chat-width,48rem)] px-6 pb-5">
    <SlashMenu v-if="slashShown.length" :options="slashShown" :picked="picked" @pick="pickSlash" @hover="(i) => (picked = i)" />
    <ul v-else-if="options.length" class="absolute bottom-full left-6 z-10 mb-1 w-[280px] overflow-hidden rounded-xl border border-border bg-popover p-1 shadow-lg" role="listbox" aria-label="Tag an agent or project" data-testid="mention-list">
      <li
        v-for="(o, i) in options" :key="o.kind + o.id" role="option" :aria-selected="i === picked" data-testid="mention-option" :data-label="o.label" :data-kind="o.kind"
        class="flex h-9 cursor-default items-center gap-2.5 rounded-lg px-2" :class="i === picked && 'bg-accent'" @mousedown.prevent="insert(o.label)" @mousemove="picked = i">
        <BotFace v-if="o.kind === 'bot'" :color="o.colour" :image="avatarById(o.id)" :size="20" still class="shrink-0" />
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
      <p v-if="note" class="px-2 pt-1 text-xs text-muted-foreground" role="status" data-testid="composer-note">{{ note }}</p>
      <div class="flex items-start">
        <span
          v-if="skill" class="mt-[5px] ml-2 inline-flex h-[22px] shrink-0 items-center rounded-md bg-secondary px-1.5 text-[13px] font-medium" :title="`Skill ${skill}. Backspace at the start takes it away.`"
          data-testid="composer-skill" :data-name="skill">/{{ skill }}</span>
        <textarea
          ref="area" v-model="text" rows="1" data-testid="composer" :placeholder="skill ? 'Add what it is for, or send as it is' : placeholder"
          class="selectable block max-h-[200px] min-h-8 w-full min-w-0 resize-none bg-transparent px-2 py-1.5 leading-5 outline-none placeholder:text-faint-foreground"
          @input="(grow(), track(), (note = ''))" @keydown="onKey" @paste="onPaste" @click="track" @keyup.left="track" @keyup.right="track" @blur="((at = null), (slash = null))" />
      </div>
      <div class="flex items-start gap-1">
        <button v-if="selectedHost?.local" type="button" class="grid size-8 shrink-0 place-items-center rounded-full text-muted-foreground hover:bg-accent hover:text-foreground" aria-label="Attach files" @click="attach">
          <Paperclip :size="16" :stroke-width="1.75" />
        </button>
        <ComposerControls v-if="bot && selectedHost" ref="controls" :host="selectedHost" :bot="bot" @done="area?.focus()" />
        <span v-else class="flex-1" />
        <button
          v-if="busy && !text.trim() && !skill" type="button" data-testid="stop"
          class="grid size-8 shrink-0 place-items-center rounded-full bg-secondary hover:bg-accent" aria-label="Stop" @click="stopTurn">
          <Square :size="12" fill="currentColor" />
        </button>
        <button
          v-else type="button" data-testid="send" :disabled="(!text.trim() && !files.length && !skill) || adding > 0"
          class="grid size-8 shrink-0 place-items-center rounded-full bg-primary text-primary-foreground transition-opacity disabled:opacity-25" aria-label="Send" @click="submit">
          <ArrowUp :size="16" :stroke-width="2" />
        </button>
      </div>
    </div>
  </div>
</template>
