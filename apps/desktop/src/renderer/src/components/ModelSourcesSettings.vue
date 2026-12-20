<script setup lang="ts">
// Where models run besides an agent's own sign-in: model servers on this computer (found by themselves),
// OpenRouter and API keys. Any agent that fits can use any of them; a bot picks one with its model.
// `part`: "local" is the Local engines page (servers on this computer); "remote" is OpenRouter and API
// keys, under the harnesses.
import type { ModelSource, SignIn } from '@bosun/client'
import { UiButton } from '@bosun/ui'
import { ExternalLink, LoaderCircle, Play, Plus, RotateCw, X } from 'lucide-vue-next'
import { computed, onUnmounted, ref, watch } from 'vue'
import { ICON, LIST } from '../lib/botEdit'
import type { HostConn } from '../store'
import SettingsGroup from './settings/SettingsGroup.vue'

const props = defineProps<{ host: HostConn; part: 'local' | 'remote' }>()
const SITE: Record<string, string> = {
  ollama: 'https://ollama.com/download',
  splash: 'https://github.com/incoai/splash',
  lmstudio: 'https://lmstudio.ai',
}
const PROVIDERS = [
  { id: 'anthropic', label: 'Anthropic' },
  { id: 'openai', label: 'OpenAI' },
  { id: 'compatible', label: 'OpenAI-compatible' },
] as const

const all = ref<ModelSource[]>([])
const sources = computed(() => all.value.filter((s) => (s.kind === 'local') === (props.part === 'local')))
const loading = ref(false)
const starting = ref<Record<string, boolean>>({})
const error = ref('')
const removing = ref('')
async function load(): Promise<void> {
  loading.value = true
  all.value = await props.host.client.call('source.list').catch(() => [])
  loading.value = false
  for (const s of all.value) if (s.ready) starting.value[s.id] = false
}
watch(() => [props.host.key, props.host.accounts] as const, load, { immediate: true })
// The daemon says `local_models` once a server it started answers.
const off = props.host.client.on('changed', (topic) => void (topic === 'local_models' && load()))
onUnmounted(off)

async function start(kind: string): Promise<void> {
  error.value = ''
  starting.value[kind] = true
  await props.host.client.call('localmodel.start', { kind }).catch((e: Error) => {
    error.value = e.message
    starting.value[kind] = false
  })
}
const openSite = (kind: string): void => void window.bosunShell.openExternal(SITE[kind])
function detail(s: ModelSource): string {
  const parts = [s.kind === 'local' && starting.value[s.id] && !s.ready ? 'Starting…' : s.detail]
  if (s.bots.length) parts.push(`used by ${s.bots.join(', ')}`)
  return parts.join(' · ')
}
async function remove(s: ModelSource): Promise<void> {
  if (removing.value !== s.id) {
    removing.value = s.id
    return
  }
  removing.value = ''
  error.value = ''
  await props.host.client.call('source.remove', { id: s.id }).catch((e: Error) => (error.value = e.message))
}

// ---- OpenRouter: its page hands Bosun a key for the vault ----
const hasOpenRouter = computed(() => all.value.some((s) => s.kind === 'openrouter'))
const signin = ref<SignIn | null>(null)
const code = ref('')
const paste = computed(() => !!signin.value?.url && !/[?&]callback_url=/.test(signin.value.url))
async function openRouter(): Promise<void> {
  error.value = ''
  code.value = ''
  try {
    signin.value = await props.host.client.call('source.openrouter.signin', { paste: !props.host.local })
    if (props.host.local && signin.value.url) void window.bosunShell.openExternal(signin.value.url)
  } catch (e) {
    error.value = (e as Error).message
  }
}
watch(
  () => props.host.accounts,
  async () => {
    const s = signin.value
    if (!s || s.state !== 'waiting') return
    signin.value = await props.host.client.call('account.signin.get', { id: s.id }).catch(() => s)
  },
)
async function sendCode(): Promise<void> {
  const s = signin.value
  if (!s || !code.value.trim()) return
  signin.value = await props.host.client.call('account.signin.code', { id: s.id, code: code.value.trim() }).catch((e: Error) => {
    error.value = e.message
    return s
  })
}
async function cancel(): Promise<void> {
  const s = signin.value
  if (s?.state === 'waiting') await props.host.client.call('account.signin.cancel', { id: s.id }).catch(() => null)
  signin.value = null
}

// ---- an API key from the vault ----
const adding = ref(false)
const form = ref({ provider: 'anthropic' as (typeof PROVIDERS)[number]['id'], vault_key: '', base_url: '', name: '' })
const keys = computed(() => props.host.vault.filter((v) => v.kind === 'api_key'))
async function addKey(): Promise<void> {
  error.value = ''
  try {
    await props.host.client.call('source.add_key', { ...form.value })
    adding.value = false
    form.value = { provider: 'anthropic', vault_key: '', base_url: '', name: '' }
    await load()
  } catch (e) {
    error.value = (e as Error).message
  }
}
const field = 'h-8 min-w-0 rounded-lg border border-input bg-transparent px-2 text-[13px] outline-none focus:border-ring'
</script>

<template>
  <SettingsGroup
    :title="part === 'local' ? undefined : 'Model providers'"
    :hint="part === 'local' ? `Model servers on ${host.local ? 'this computer' : host.info?.name ?? 'this host'}, found by themselves. An agent picks one with its model.` : 'OpenRouter and API keys: other places a model can run. An agent picks one with its model.'"
    data-testid="model-sources" :data-part="part"
    v-bind="part === 'local' ? { 'data-setting': 'local-engines' } : {}">
    <template #action>
      <button type="button" :class="ICON" aria-label="Check again" data-testid="model-sources-refresh" @click="load">
        <RotateCw :size="14" :class="loading && 'animate-spin motion-reduce:animate-none'" />
      </button>
    </template>
    <div v-if="sources.length" :class="LIST">
      <div v-for="s in sources" :key="s.id" class="flex min-h-11 items-center gap-3 px-4 py-1.5" data-testid="model-source" :data-kind="s.kind" :data-id="s.id" :data-ready="s.ready">
        <span class="min-w-0 flex-1">
          <span class="block truncate">{{ s.kind === 'local' ? `${s.name} on this computer` : s.name }}</span>
          <span class="block truncate text-[13px] leading-[18px] text-muted-foreground" data-testid="model-source-detail">{{ detail(s) }}</span>
        </span>
        <template v-if="s.kind === 'local'">
          <UiButton v-if="s.detail.startsWith('Installed') && !s.ready" size="xs" variant="ghost" :disabled="starting[s.id]" data-testid="model-source-start" @click="start(s.id)"><Play :size="13" />Start</UiButton>
          <UiButton v-else-if="s.detail === 'Not installed'" size="xs" variant="ghost" data-testid="model-source-get" @click="openSite(s.id)"><ExternalLink :size="13" />Get</UiButton>
        </template>
        <template v-else>
          <UiButton v-if="removing === s.id" size="xs" variant="destructive" data-testid="model-source-remove-confirm" @click="remove(s)">Remove</UiButton>
          <button v-else type="button" :class="ICON" :aria-label="`Remove ${s.name}`" data-testid="model-source-remove" @click="remove(s)"><X :size="14" /></button>
        </template>
      </div>
    </div>
    <p v-if="!sources.length && !loading" class="px-1 py-2 text-[13px] text-muted-foreground" data-testid="model-sources-empty">{{ part === 'local' ? 'No model servers found.' : 'None yet.' }}</p>
    <div v-if="part === 'remote'" class="mt-1 flex gap-4">
      <button v-if="!hasOpenRouter" type="button" class="flex h-8 items-center gap-1.5 text-[13px] text-muted-foreground hover:text-foreground" data-testid="model-source-openrouter" @click="openRouter"><Plus :size="14" />Sign in with OpenRouter</button>
      <button type="button" class="flex h-8 items-center gap-1.5 text-[13px] text-muted-foreground hover:text-foreground" data-testid="model-source-add-key" @click="adding = !adding"><Plus :size="14" />Add an API key</button>
    </div>
    <div v-if="signin" class="mt-2 flex min-h-[44px] flex-wrap items-center gap-2 rounded-lg border border-border px-3 py-2 text-[13px] leading-[18px]" data-testid="openrouter-signin" :data-state="signin.state">
      <template v-if="signin.state === 'waiting'">
        <LoaderCircle :size="14" class="flex-none animate-spin text-muted-foreground motion-reduce:animate-none" />
        <span class="min-w-0 flex-1">Finish signing in to OpenRouter in your browser.</span>
        <template v-if="paste">
          <input v-model="code" :class="field" class="w-40" placeholder="Code from the page" aria-label="OpenRouter code" data-testid="openrouter-code" @keydown.enter="sendCode" />
          <UiButton size="xs" variant="secondary" :disabled="!code.trim()" data-testid="openrouter-code-send" @click="sendCode">Done</UiButton>
        </template>
        <UiButton size="xs" variant="ghost" data-testid="openrouter-cancel" @click="cancel">Cancel</UiButton>
      </template>
      <template v-else>
        <span class="min-w-0 flex-1" :class="signin.state === 'failed' ? 'text-destructive' : ''">
          {{ signin.state === 'done' ? 'OpenRouter added.' : signin.state === 'failed' ? `Sign-in failed: ${signin.error}` : 'Sign-in cancelled.' }}
        </span>
        <button type="button" :class="ICON" aria-label="Dismiss" @click="signin = null"><X :size="14" /></button>
      </template>
    </div>
    <form v-if="adding" class="mt-2 flex flex-col gap-2 rounded-lg border border-border p-3" data-testid="model-source-key-form" @submit.prevent="addKey">
      <div class="flex gap-2">
        <select v-model="form.provider" :class="field" aria-label="Provider" data-testid="key-provider">
          <option v-for="p in PROVIDERS" :key="p.id" :value="p.id">{{ p.label }}</option>
        </select>
        <select v-model="form.vault_key" :class="field" class="flex-1" aria-label="Key from the vault" data-testid="key-vault">
          <option value="" disabled>Key from the vault…</option>
          <option v-for="k in keys" :key="k.id" :value="k.id">{{ k.name }}</option>
        </select>
      </div>
      <input v-if="form.provider === 'compatible'" v-model="form.base_url" :class="field" placeholder="https://api.example.com/v1" aria-label="Base URL" data-testid="key-base-url" />
      <p v-if="!keys.length" class="text-[13px] text-muted-foreground">Add the key to the vault first (Settings → Vault).</p>
      <div class="flex justify-end gap-2">
        <UiButton size="sm" variant="ghost" type="button" @click="adding = false">Cancel</UiButton>
        <UiButton size="sm" variant="secondary" type="submit" :disabled="!form.vault_key || (form.provider === 'compatible' && !form.base_url.trim())" data-testid="key-add">Add</UiButton>
      </div>
    </form>
    <p v-if="error" class="mt-2 text-[13px] text-destructive" data-testid="model-sources-error">{{ error }}</p>
  </SettingsGroup>
</template>
