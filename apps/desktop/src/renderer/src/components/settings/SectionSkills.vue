<script setup lang="ts">
// What the bot can do beyond its agent: skill files it reads, and extra MCP servers.
import type { Bot, McpServer, McpTest, Skill } from '@bosun/client'
import { UiButton } from '@bosun/ui'
import { X } from 'lucide-vue-next'
import { ref, watch } from 'vue'
import { AREA, FIELD, LIST, WIDE, useBotEdit } from '../../lib/botEdit'
import { type HostConn, app } from '../../store'

const props = defineProps<{ host: HostConn; bot: Bot }>()
const { error, set } = useBotEdit(props)
const call = props.host.client.call.bind(props.host.client)

// ---- skills ----
const skills = ref<Skill[]>([])
const open = ref('')
const text = ref('')
const newSkill = ref('')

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
watch(() => props.bot.id, load, { immediate: true })
watch(() => app.memoryTick, load)

// ---- MCP servers ----
const name = ref('')
const target = ref('')
const results = ref<Record<string, McpTest | 'testing'>>({})
const isUrl = (s: string): boolean => /^https?:\/\//i.test(s.trim())

function saveServers(servers: McpServer[]): Promise<void> {
  return set({ mcp_servers: servers })
}
async function addServer(): Promise<void> {
  const t = target.value.trim()
  if (!name.value.trim() || !t) return
  await saveServers([...props.bot.settings.mcp_servers, { name: name.value.trim(), command: isUrl(t) ? '' : t, url: isUrl(t) ? t : '', enabled: true }])
  if (!error.value) {
    name.value = ''
    target.value = ''
  }
}
function patchServer(i: number, patch: Partial<McpServer>): void {
  void saveServers(props.bot.settings.mcp_servers.map((s, at) => (at === i ? { ...s, ...patch } : s)))
}
function removeServer(i: number): void {
  void saveServers(props.bot.settings.mcp_servers.filter((_, at) => at !== i))
}
async function test(s: McpServer): Promise<void> {
  results.value[s.name] = 'testing'
  results.value[s.name] = await call('mcp.test', { command: s.command, url: s.url }).catch(
    (e: Error): McpTest => ({ ok: false, server: '', tools: [], error: e.message }),
  )
}
function resultText(r: McpTest | 'testing'): string {
  if (r === 'testing') return 'Testing…'
  if (!r.ok) return r.error
  const n = r.tools.length
  return `Connected${r.server ? ` to ${r.server}` : ''}: ${n} ${n === 1 ? 'tool' : 'tools'}${n ? ` (${r.tools.slice(0, 6).join(', ')}${n > 6 ? ', …' : ''})` : ''}`
}
</script>

<template>
  <div>
    <h3 class="pb-1.5 text-[13px] text-muted-foreground">Skills</h3>
    <p class="pb-2 text-[13px] leading-[18px] text-muted-foreground">
      Markdown files that tell the bot how to do a kind of work. {{ bot.project_id ? 'They live in the project, in .bosun/skills.' : 'It reads the ones switched on.' }}
    </p>
    <div v-if="skills.length" :class="LIST" data-testid="skills">
      <div v-for="s in skills" :key="s.name" data-testid="skill" :data-name="s.name">
        <div class="flex min-h-[52px] items-center gap-3 px-4 py-2">
          <button type="button" class="min-w-0 flex-1 text-left" :aria-expanded="open === s.name" data-testid="skill-open" @click="show(s.name)">
            <div class="truncate" :class="!s.enabled && 'text-muted-foreground'">{{ s.name.replace(/\.md$/, '') }}</div>
            <div v-if="s.description" class="truncate text-[13px] leading-[18px] text-muted-foreground">{{ s.description }}</div>
          </button>
          <input type="checkbox" class="size-4 shrink-0 accent-[var(--foreground)]" :checked="s.enabled" :aria-label="`Use ${s.name}`" data-testid="skill-toggle" @change="toggle(s.name, ($event.target as HTMLInputElement).checked)" />
        </div>
        <div v-if="open === s.name" class="px-4 pb-3">
          <textarea v-model="text" rows="9" :aria-label="s.name" data-testid="skill-text" :class="AREA" class="font-mono text-[13px] leading-5" @change="saveSkill" />
        </div>
      </div>
    </div>
    <form class="flex items-center gap-2 pt-2" @submit.prevent="addSkill">
      <input v-model="newSkill" placeholder="New skill name" aria-label="New skill name" data-testid="skill-new-name" :class="FIELD" />
      <UiButton size="md" type="submit" data-testid="skill-add" :disabled="!newSkill.trim()">Add skill</UiButton>
    </form>

    <h3 class="pt-8 pb-1.5 text-[13px] text-muted-foreground">MCP servers</h3>
    <p class="pb-2 text-[13px] leading-[18px] text-muted-foreground">Extra tools for this bot, on top of Bosun's own. Give a command that starts a server, or the URL of one.</p>
    <div v-if="bot.settings.mcp_servers.length" :class="LIST" data-testid="mcp-servers">
      <div v-for="(s, i) in bot.settings.mcp_servers" :key="s.name" class="px-4 py-2.5" data-testid="mcp-server" :data-name="s.name">
        <div class="flex items-center gap-3">
          <div class="min-w-0 flex-1">
            <div :class="!s.enabled && 'text-muted-foreground'">{{ s.name }}</div>
            <div class="selectable truncate font-mono text-xs text-muted-foreground" :title="s.url || s.command">{{ s.url || s.command }}</div>
          </div>
          <UiButton size="sm" data-testid="mcp-test" :disabled="results[s.name] === 'testing'" @click="test(s)">Test</UiButton>
          <input type="checkbox" class="size-4 shrink-0 accent-[var(--foreground)]" :checked="s.enabled" :aria-label="`Use ${s.name}`" data-testid="mcp-toggle" @change="patchServer(i, { enabled: ($event.target as HTMLInputElement).checked })" />
          <button type="button" class="grid size-7 shrink-0 place-items-center rounded-lg text-muted-foreground hover:bg-accent hover:text-foreground" :aria-label="`Remove ${s.name}`" data-testid="mcp-remove" @click="removeServer(i)"><X :size="14" /></button>
        </div>
        <p v-if="results[s.name]" class="pt-1 text-[13px] leading-[18px]" :class="results[s.name] !== 'testing' && !(results[s.name] as McpTest).ok ? 'text-destructive' : 'text-muted-foreground'" data-testid="mcp-result">
          {{ resultText(results[s.name]) }}
        </p>
      </div>
    </div>
    <form class="flex items-center gap-2 pt-2" @submit.prevent="addServer">
      <input v-model="name" placeholder="Name" aria-label="Server name" data-testid="mcp-name" :class="FIELD" class="!w-[140px] shrink-0" />
      <input v-model="target" placeholder="Command or URL" aria-label="Command or URL" data-testid="mcp-target" :class="WIDE" class="min-w-0 flex-1 font-mono text-[13px]" />
      <UiButton size="md" type="submit" data-testid="mcp-add" :disabled="!name.trim() || !target.trim()">Add</UiButton>
    </form>
    <p v-if="error" class="mt-2 text-[13px] text-destructive" data-testid="skills-error">{{ error }}</p>
  </div>
</template>
