<script setup lang="ts">
// What the bot can do beyond its agent: skill files it reads, and extra MCP servers.
import type { Bot, McpServer, McpTest, McpVar, Skill } from '@bosun/client'
import { UiButton } from '@bosun/ui'
import { Lock, LockOpen, Plus, Trash2, X } from 'lucide-vue-next'
import { computed, ref, watch } from 'vue'
import { ADD, AREA, EMPTY, FIELD, ICON, LIST, ROW, WIDE, useBotEdit } from '../../lib/botEdit'
import { parseMcpSetup } from '../../lib/mcpPaste'
import { type HostConn, app } from '../../store'
import SettingsGroup from './SettingsGroup.vue'

const props = defineProps<{ host: HostConn; bot: Bot }>()
const { error, set } = useBotEdit(props)
const call = props.host.client.call.bind(props.host.client)

// ---- skills ----
const skills = ref<Skill[]>([])
const open = ref('')
const text = ref('')
const newSkill = ref('')
/** The skill whose delete was pressed once; the second press deletes it. */
const deleting = ref('')

async function load(): Promise<void> {
  skills.value = await call('skill.list', { bot_id: props.bot.id }).catch(() => [])
  if (!skills.value.some((s) => s.name === open.value)) open.value = ''
}
async function show(name: string): Promise<void> {
  if (open.value === name) {
    open.value = ''
    return
  }
  text.value = await call('skill.read', { bot_id: props.bot.id, name }).catch(() => '')
  open.value = name
}
async function saveSkill(): Promise<void> {
  await call('skill.write', { bot_id: props.bot.id, name: open.value, text: text.value }).catch((e: Error) => (error.value = e.message))
  await load()
}
async function toggle(name: string, enabled: boolean): Promise<void> {
  skills.value = await call('skill.set', { bot_id: props.bot.id, name, enabled })
}
async function removeSkill(name: string): Promise<void> {
  if (deleting.value !== name) {
    deleting.value = name
    return
  }
  deleting.value = ''
  error.value = ''
  try {
    skills.value = await call('skill.delete', { bot_id: props.bot.id, name })
    if (open.value === name) open.value = ''
  } catch (e) {
    error.value = (e as Error).message
  }
}
const label = (name: string): string => name.replace(/\.md$/, '')
async function addSkill(): Promise<void> {
  const title = newSkill.value.trim().replace(/\.md$/, '')
  if (!title) return
  const name = `${title.toLowerCase().replace(/[^a-z0-9]+/g, '-').replace(/^-|-$/g, '')}.md`
  try {
    await call('skill.write', { bot_id: props.bot.id, name, text: `# ${title}\n\n` })
    newSkill.value = ''
    await load()
    open.value = ''
    await show(name)
  } catch (e) {
    error.value = (e as Error).message
  }
}
watch(() => props.bot.id, () => ((deleting.value = ''), load()), { immediate: true })
watch(() => app.memoryTick, load)

// ---- MCP servers ----
/** A header or variable in the form. A secret is saved to the vault; `vault` is its entry. */
interface Row {
  name: string
  value: string
  secret: boolean
  vault: string
}
const name = ref('')
const target = ref('')
const rows = ref<Row[]>([])
/** The server being changed, by its place in the list; null when adding one. */
const editing = ref<number | null>(null)
const paste = ref('')
const pasteNote = ref('')
const saving = ref(false)
const results = ref<Record<string, McpTest | 'testing'>>({})
const isUrl = (s: string): boolean => /^https?:\/\//i.test(s.trim())
const urlTarget = computed(() => isUrl(target.value))

function fromVars(list: McpVar[]): Row[] {
  return list.map((x) => ({ name: x.name, value: x.value, secret: !!x.vault, vault: x.vault }))
}
function clearForm(): void {
  name.value = ''
  target.value = ''
  rows.value = []
  editing.value = null
  paste.value = ''
  pasteNote.value = ''
}
function readPaste(): void {
  const found = parseMcpSetup(paste.value)
  if (!paste.value.trim()) {
    pasteNote.value = ''
    return
  }
  if (!found) {
    pasteNote.value = 'Bosun could not read this. Fill in the fields below.'
    return
  }
  if (found.name) name.value = found.name
  target.value = found.url || found.command
  rows.value = (found.url ? found.headers : found.env).map((x) => ({ ...x, vault: '' }))
  const secrets = rows.value.filter((r) => r.secret).length
  const what = found.url ? 'header' : 'variable'
  pasteNote.value = `Read ${found.url ? 'a URL server' : 'a command'}${rows.value.length ? ` with ${rows.value.length} ${what}${rows.value.length === 1 ? '' : 's'}` : ''}${secrets ? `; ${secrets === 1 ? 'the secret goes' : 'secrets go'} in the vault` : ''}.${found.name ? '' : ' Give it a name.'}`
}
function addRow(): void {
  rows.value.push({ name: '', value: '', secret: false, vault: '' })
}
function edit(i: number): void {
  const s = props.bot.settings.mcp_servers[i]
  editing.value = i
  name.value = s.name
  target.value = s.url || s.command
  rows.value = fromVars(s.url ? s.headers : s.env)
  paste.value = ''
  pasteNote.value = ''
}

/** The rows as stored: a secret typed in is saved to the vault first, and only its entry is kept. */
async function storedVars(server: string, where: string, replaced: string[]): Promise<McpVar[]> {
  const out: McpVar[] = []
  for (const r of rows.value) {
    if (!r.name.trim()) continue
    if (r.secret && r.value) {
      if (r.vault) replaced.push(r.vault)
      const entry = await call('vault.add', { kind: 'api_key', name: `${server}: ${r.name.trim()}`, origin: where, secret: r.value, header: r.name.trim(), prefix: '' })
      r.vault = entry.id
      r.value = ''
    }
    out.push(r.secret && r.vault ? { name: r.name.trim(), value: '', vault: r.vault } : { name: r.name.trim(), value: r.value, vault: '' })
  }
  return out
}
function saveServers(servers: McpServer[]): Promise<void> {
  return set({ mcp_servers: servers })
}
async function addServer(): Promise<void> {
  const t = target.value.trim()
  const n = name.value.trim()
  if (!n || !t) return
  saving.value = true
  error.value = ''
  try {
    // A header's key is kept for the server's site; a variable's under an origin of this server's
    // own that names no real site (the daemon checks both).
    const replaced: string[] = []
    const vars = await storedVars(n, isUrl(t) ? t : `https://${n.toLowerCase()}.mcp-env.invalid`, replaced)
    const server: McpServer = { name: n, command: isUrl(t) ? '' : t, url: isUrl(t) ? t : '', enabled: true, headers: isUrl(t) ? vars : [], env: isUrl(t) ? [] : vars }
    const list = props.bot.settings.mcp_servers
    const at = editing.value
    await saveServers(at === null ? [...list, server] : list.map((s, i) => (i === at ? { ...server, enabled: s.enabled } : s)))
    if (!error.value) {
      clearForm()
      // A secret typed again replaces the old entry.
      for (const id of replaced) await call('vault.delete', { id }).catch(() => undefined)
    }
  } catch (e) {
    error.value = (e as Error).message
  } finally {
    saving.value = false
  }
}
function patchServer(i: number, patch: Partial<McpServer>): void {
  void saveServers(props.bot.settings.mcp_servers.map((s, at) => (at === i ? { ...s, ...patch } : s)))
}
function removeServer(i: number): void {
  if (editing.value === i) clearForm()
  void saveServers(props.bot.settings.mcp_servers.filter((_, at) => at !== i))
}
async function test(s: McpServer): Promise<void> {
  results.value[s.name] = 'testing'
  results.value[s.name] = await call('mcp.test', { name: s.name, command: s.command, url: s.url, headers: s.headers, env: s.env }).catch(
    (e: Error): McpTest => ({ ok: false, server: '', tools: [], error: e.message }),
  )
}
function resultText(r: McpTest | 'testing'): string {
  if (r === 'testing') return 'Testing…'
  if (!r.ok) return r.error
  const n = r.tools.length
  return `Connected${r.server ? ` to ${r.server}` : ''}: ${n} ${n === 1 ? 'tool' : 'tools'}${n ? ` (${r.tools.slice(0, 6).join(', ')}${n > 6 ? ', …' : ''})` : ''}`
}
/** The header or variable names under a server's address, and how many are in the vault. */
function varsText(s: McpServer): string {
  const list = s.url ? s.headers : s.env
  const kept = list.filter((x) => x.vault).length
  return list.length ? `${list.map((x) => x.name).join(', ')}${kept ? ` · ${kept} in the vault` : ''}` : ''
}
</script>

<template>
  <div>
    <SettingsGroup title="Skills" :hint="bot.project_id ? 'Markdown files that tell the bot how to do a kind of work. They live in the project, in .bosun/skills, and every bot of the project shares them.' : 'Markdown files that tell the bot how to do a kind of work. It reads the ones switched on.'">
      <div v-if="skills.length" :class="LIST" data-testid="skills">
        <div v-for="s in skills" :key="s.name" data-testid="skill" :data-name="s.name">
          <div v-if="deleting === s.name" :class="ROW" data-testid="skill-confirm">
            <p class="min-w-0 flex-1 text-[13px] leading-[18px]">Delete {{ label(s.name) }}{{ bot.project_id ? ' for every bot of this project' : '' }}? The file is removed.</p>
            <UiButton size="sm" variant="ghost" data-testid="skill-delete-cancel" @click="deleting = ''">Cancel</UiButton>
            <UiButton size="sm" variant="destructive" data-testid="skill-delete-confirm" @click="removeSkill(s.name)">Delete</UiButton>
          </div>
          <div v-else :class="ROW">
            <button type="button" class="min-w-0 flex-1 text-left" :aria-expanded="open === s.name" data-testid="skill-open" @click="show(s.name)">
              <div class="truncate" :class="!s.enabled && 'text-muted-foreground'">{{ label(s.name) }}</div>
              <div v-if="s.description" class="truncate text-[13px] leading-[18px] text-muted-foreground">{{ s.description }}</div>
            </button>
            <button type="button" :class="ICON" :aria-label="`Delete ${label(s.name)}`" data-testid="skill-delete" @click="removeSkill(s.name)"><Trash2 :size="14" :stroke-width="1.75" /></button>
            <input type="checkbox" class="switch" :checked="s.enabled" :aria-label="`Use ${label(s.name)}`" data-testid="skill-toggle" @change="toggle(s.name, ($event.target as HTMLInputElement).checked)" />
          </div>
          <div v-if="open === s.name && deleting !== s.name" class="px-4 pb-3">
            <textarea v-model="text" rows="9" :aria-label="s.name" data-testid="skill-text" :class="AREA" class="font-mono text-[13px] leading-5" @change="saveSkill" />
          </div>
        </div>
      </div>
      <p v-else :class="EMPTY" data-testid="skills-empty">No skills yet. Name one below to write it.</p>
      <form :class="ADD" @submit.prevent="addSkill">
        <input v-model="newSkill" placeholder="New skill name" aria-label="New skill name" data-testid="skill-new-name" :class="FIELD" />
        <UiButton size="md" type="submit" data-testid="skill-add" :disabled="!newSkill.trim()">Add skill</UiButton>
      </form>
    </SettingsGroup>

    <SettingsGroup title="MCP servers" hint="Extra tools for this bot, on top of Bosun's own. Paste the setup text the server's app gives you, or give a command or URL. Tokens go in the vault: Bosun adds them on the way, so the agent never sees them.">
      <div v-if="bot.settings.mcp_servers.length" :class="LIST" data-testid="mcp-servers">
        <div v-for="(s, i) in bot.settings.mcp_servers" :key="s.name" class="px-4 py-2.5" :class="editing === i && 'bg-accent/40'" data-testid="mcp-server" :data-name="s.name">
          <div class="flex min-h-8 items-center gap-3">
            <div class="min-w-0 flex-1">
              <div :class="!s.enabled && 'text-muted-foreground'">{{ s.name }}</div>
              <div class="selectable truncate font-mono text-xs text-muted-foreground" :title="s.url || s.command">{{ s.url || s.command }}</div>
              <div v-if="varsText(s)" class="truncate text-xs text-muted-foreground" data-testid="mcp-vars">{{ varsText(s) }}</div>
            </div>
            <UiButton size="sm" variant="ghost" data-testid="mcp-test" :disabled="results[s.name] === 'testing'" @click="test(s)">Test</UiButton>
            <UiButton size="sm" variant="ghost" data-testid="mcp-edit" @click="edit(i)">Edit</UiButton>
            <button type="button" :class="ICON" :aria-label="`Remove ${s.name}`" data-testid="mcp-remove" @click="removeServer(i)"><X :size="14" /></button>
            <input type="checkbox" class="switch" :checked="s.enabled" :aria-label="`Use ${s.name}`" data-testid="mcp-toggle" @change="patchServer(i, { enabled: ($event.target as HTMLInputElement).checked })" />
          </div>
          <p v-if="results[s.name]" class="pt-1 text-[13px] leading-[18px]" :class="results[s.name] !== 'testing' && !(results[s.name] as McpTest).ok ? 'text-destructive' : 'text-muted-foreground'" data-testid="mcp-result">
            {{ resultText(results[s.name]) }}
          </p>
        </div>
      </div>
      <p v-else :class="EMPTY">No extra servers. The bot has Bosun's own tools.</p>
      <form class="pt-2" @submit.prevent="addServer">
        <p v-if="editing !== null" class="pb-1.5 text-[13px] text-muted-foreground">Changing {{ bot.settings.mcp_servers[editing]?.name }}</p>
        <textarea
          v-else
          v-model="paste"
          rows="2"
          placeholder="Paste setup text: claude mcp add …, Codex TOML, or JSON with url and headers"
          aria-label="Paste setup text"
          data-testid="mcp-paste"
          :class="AREA"
          class="font-mono text-[12px] leading-[18px]"
          @input="readPaste"
        />
        <p v-if="pasteNote" class="pt-1 text-[13px] leading-[18px] text-muted-foreground" data-testid="mcp-paste-note">{{ pasteNote }}</p>
        <div class="flex items-center gap-2 pt-2">
          <input v-model="name" placeholder="Name" aria-label="Server name" data-testid="mcp-name" :class="FIELD" class="!w-[120px] shrink-0" />
          <input v-model="target" placeholder="Command or URL" aria-label="Command or URL" data-testid="mcp-target" :class="WIDE" class="min-w-0 flex-1 font-mono text-[13px]" />
        </div>
        <div v-for="(r, at) in rows" :key="at" class="flex items-center gap-2 pt-2" data-testid="mcp-var">
          <input v-model="r.name" :placeholder="urlTarget ? 'Header' : 'Variable'" :aria-label="urlTarget ? 'Header name' : 'Variable name'" data-testid="mcp-var-name" :class="FIELD" class="!w-[120px] shrink-0 font-mono text-[13px]" />
          <input
            v-model="r.value"
            :type="r.secret ? 'password' : 'text'"
            :placeholder="r.vault ? 'Kept in the vault. Type to replace it.' : 'Value'"
            :aria-label="`${r.name || 'Header'} value`"
            data-testid="mcp-var-value"
            :class="WIDE"
            class="min-w-0 flex-1 font-mono text-[13px]"
            autocomplete="off"
          />
          <button
            type="button"
            :class="[ICON, r.secret && 'text-foreground']"
            :aria-label="r.secret ? 'Kept in the vault: press to keep as plain text' : 'Plain text: press to keep in the vault'"
            :aria-pressed="r.secret"
            :title="r.secret ? 'Kept in the vault' : 'Plain text'"
            data-testid="mcp-var-secret"
            @click="r.secret = !r.secret"
          >
            <Lock v-if="r.secret" :size="14" /><LockOpen v-else :size="14" />
          </button>
          <button type="button" :class="ICON" :aria-label="`Remove ${r.name || 'row'}`" data-testid="mcp-var-remove" @click="rows.splice(at, 1)"><X :size="14" /></button>
        </div>
        <div class="flex items-center gap-2 pt-2">
          <UiButton size="sm" variant="ghost" type="button" data-testid="mcp-var-add" @click="addRow"><Plus :size="14" />{{ urlTarget ? 'Header' : 'Variable' }}</UiButton>
          <div class="flex-1" />
          <UiButton v-if="editing !== null || paste || rows.length" size="md" variant="ghost" type="button" data-testid="mcp-cancel" @click="clearForm">Cancel</UiButton>
          <UiButton size="md" type="submit" data-testid="mcp-add" :disabled="!name.trim() || !target.trim() || saving">{{ editing !== null ? 'Save' : 'Add' }}</UiButton>
        </div>
      </form>
    </SettingsGroup>
    <p v-if="error" class="mt-2 text-[13px] text-destructive" data-testid="skills-error">{{ error }}</p>
  </div>
</template>
