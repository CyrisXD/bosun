<script setup lang="ts">
// An MCP server's setup: paste the text another app gives, or a name and a command or URL, with
// headers or variables. A secret typed in goes to the vault; only its entry is kept. Used to add
// a server to the library and to change one.
import type { LibraryItem, McpServer, McpTest, McpVar } from '@bosun/client'
import { UiButton } from '@bosun/ui'
import { Lock, LockOpen, Plus, X } from 'lucide-vue-next'
import { computed, ref, watch } from 'vue'
import { AREA, FIELD, ICON, WIDE } from '../../lib/botEdit'
import { parseMcpSetup } from '../../lib/mcpPaste'
import type { HostConn } from '../../store'

/** `start`: a new server's address, and the header its key goes in (`prefix` comes before the key). */
const props = defineProps<{ host: HostConn; item?: LibraryItem | null; start?: { name: string; url: string; header: string; prefix: string } | null }>()
const emit = defineEmits<{ saved: [item: LibraryItem]; cancel: [] }>()
const call = props.host.client.call.bind(props.host.client)

interface Row {
  name: string
  value: string
  secret: boolean
  vault: string
}
const name = ref('')
const target = ref('')
const rows = ref<Row[]>([])
const paste = ref('')
const pasteNote = ref('')
const saving = ref(false)
const error = ref('')
const result = ref<McpTest | 'testing' | null>(null)
const isUrl = (s: string): boolean => /^https?:\/\//i.test(s.trim())
const urlTarget = computed(() => isUrl(target.value))

function load(): void {
  const s = props.item?.mcp
  name.value = s?.name ?? ''
  target.value = s ? s.url || s.command : ''
  rows.value = s ? (s.url ? s.headers : s.env).map((x) => ({ name: x.name, value: x.value, secret: !!x.vault, vault: x.vault })) : []
  if (!s && props.start) {
    name.value = props.start.name
    target.value = props.start.url
    rows.value = props.start.header ? [{ name: props.start.header, value: props.start.prefix, secret: true, vault: '' }] : []
  }
  paste.value = ''
  pasteNote.value = ''
  result.value = null
  error.value = ''
}
watch(() => `${props.item?.id ?? ''}|${props.start?.url ?? ''}`, load, { immediate: true })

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
async function server(): Promise<{ server: McpServer; replaced: string[] }> {
  const t = target.value.trim()
  const n = name.value.trim()
  const replaced: string[] = []
  // A header's key is kept for the server's site; a variable's under an origin of this server's
  // own that names no real site (the daemon checks both).
  const vars = await storedVars(n, isUrl(t) ? t : `https://${n.toLowerCase()}.mcp-env.invalid`, replaced)
  return { server: { name: n, command: isUrl(t) ? '' : t, url: isUrl(t) ? t : '', enabled: true, headers: isUrl(t) ? vars : [], env: isUrl(t) ? [] : vars, oauth: props.item?.mcp?.oauth ?? '' }, replaced }
}
async function save(): Promise<void> {
  if (!name.value.trim() || !target.value.trim()) return
  saving.value = true
  error.value = ''
  try {
    const { server: s, replaced } = await server()
    const saved = props.item ? await call('library.mcp.update', { id: props.item.id, server: s }) : await call('library.mcp.add', { server: s })
    // A secret typed again replaces the old entry.
    for (const id of replaced) await call('vault.delete', { id }).catch(() => undefined)
    emit('saved', saved)
    if (!props.item) load()
  } catch (e) {
    error.value = (e as Error).message
  } finally {
    saving.value = false
  }
}
async function test(): Promise<void> {
  result.value = 'testing'
  try {
    if (props.item) result.value = await call('mcp.test', { id: props.item.id })
    else {
      const { server: s } = await server()
      result.value = await call('mcp.test', { name: s.name, command: s.command, url: s.url, headers: s.headers, env: s.env })
    }
  } catch (e) {
    result.value = { ok: false, server: '', tools: [], error: (e as Error).message, tokens: 0 }
  }
}
function resultText(r: McpTest | 'testing'): string {
  if (r === 'testing') return 'Testing…'
  if (!r.ok) return r.error
  const n = r.tools.length
  return `Connected${r.server ? ` to ${r.server}` : ''}: ${n} ${n === 1 ? 'tool' : 'tools'}${n ? ` (${r.tools.slice(0, 6).join(', ')}${n > 6 ? ', …' : ''})` : ''}, about ${r.tokens} tokens a turn`
}
</script>

<template>
  <form data-testid="mcp-form" @submit.prevent="save">
    <template v-if="!item && !start">
      <textarea
        v-model="paste" rows="3" placeholder="Paste setup text: claude mcp add …, Codex TOML, or JSON with url and headers" aria-label="Paste setup text"
        data-testid="mcp-paste" :class="AREA" class="font-mono text-[12px] leading-[18px]" @input="readPaste" />
      <p v-if="pasteNote" class="pt-1 text-[13px] leading-[18px] text-muted-foreground" data-testid="mcp-paste-note">{{ pasteNote }}</p>
    </template>
    <div class="flex items-center gap-2 pt-2">
      <input v-model="name" placeholder="Name" aria-label="Server name" data-testid="mcp-name" :class="FIELD" class="!w-[140px] shrink-0" />
      <input v-model="target" placeholder="Command or URL" aria-label="Command or URL" data-testid="mcp-target" :class="WIDE" class="min-w-0 flex-1 font-mono text-[13px]" />
    </div>
    <div v-for="(r, at) in rows" :key="at" class="flex items-center gap-2 pt-2" data-testid="mcp-var">
      <input v-model="r.name" :placeholder="urlTarget ? 'Header' : 'Variable'" :aria-label="urlTarget ? 'Header name' : 'Variable name'" data-testid="mcp-var-name" :class="FIELD" class="!w-[140px] shrink-0 font-mono text-[13px]" />
      <input
        v-model="r.value" :type="r.secret ? 'password' : 'text'" :placeholder="r.vault ? 'Kept in the vault. Type to replace it.' : 'Value'" :aria-label="`${r.name || 'Header'} value`"
        data-testid="mcp-var-value" :class="WIDE" class="min-w-0 flex-1 font-mono text-[13px]" autocomplete="off" />
      <button
        type="button" :class="[ICON, r.secret && 'text-foreground']" :aria-label="r.secret ? 'Kept in the vault: press to keep as plain text' : 'Plain text: press to keep in the vault'"
        :aria-pressed="r.secret" :title="r.secret ? 'Kept in the vault' : 'Plain text'" data-testid="mcp-var-secret" @click="r.secret = !r.secret">
        <Lock v-if="r.secret" :size="14" /><LockOpen v-else :size="14" />
      </button>
      <button type="button" :class="ICON" :aria-label="`Remove ${r.name || 'row'}`" data-testid="mcp-var-remove" @click="rows.splice(at, 1)"><X :size="14" /></button>
    </div>
    <div class="flex items-center gap-2 pt-2">
      <UiButton size="sm" variant="ghost" type="button" data-testid="mcp-var-add" @click="rows.push({ name: '', value: '', secret: false, vault: '' })"><Plus :size="14" />{{ urlTarget ? 'Header' : 'Variable' }}</UiButton>
      <UiButton size="sm" variant="ghost" type="button" data-testid="mcp-test" :disabled="result === 'testing' || !target.trim()" @click="test">Test connection</UiButton>
      <div class="flex-1" />
      <UiButton v-if="!item" size="md" variant="ghost" type="button" data-testid="mcp-cancel" @click="emit('cancel')">Cancel</UiButton>
      <UiButton size="md" type="submit" data-testid="mcp-save" :disabled="!name.trim() || !target.trim() || saving">{{ item ? 'Save' : 'Add' }}</UiButton>
    </div>
    <p v-if="result" class="pt-2 text-[13px] leading-[18px]" :class="result !== 'testing' && !result.ok ? 'text-destructive' : 'text-muted-foreground'" data-testid="mcp-result">{{ resultText(result) }}</p>
    <p v-if="error" class="pt-2 text-[13px] text-destructive" data-testid="mcp-error">{{ error }}</p>
  </form>
</template>
