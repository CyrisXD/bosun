<script setup lang="ts">
// Model servers on the host's machine (Ollama, Splash, LM Studio). One click makes an account
// that runs a bot's agent on one of their models: no key, no cost.
import type { LocalServer } from '@bosun/client'
import { UiButton } from '@bosun/ui'
import { ExternalLink, Play, RotateCw } from 'lucide-vue-next'
import { computed, onUnmounted, ref, watch } from 'vue'
import { LIST } from '../lib/botEdit'
import type { HostConn } from '../store'
import SettingsGroup from './settings/SettingsGroup.vue'

const props = defineProps<{ host: HostConn }>()
const AGENT: Record<string, string> = { claude: 'Claude Code', codex: 'Codex', pi: 'Pi', fake: 'Fake agent' }
const SITE: Record<string, string> = {
  ollama: 'https://ollama.com/download',
  splash: 'https://github.com/incoai/splash',
  lmstudio: 'https://lmstudio.ai',
}

const servers = ref<LocalServer[]>([])
const loading = ref(false)
const starting = ref<Record<string, boolean>>({})
/** Per server: the model and agent picked for a new account. */
const pick = ref<Record<string, { model: string; harness: string }>>({})
const added = ref('')
const error = ref('')
const agents = computed(() => props.host.harnesses.filter((h) => h === 'claude' || h === 'codex' || h === 'pi' || h === 'fake'))

async function load(): Promise<void> {
  loading.value = true
  servers.value = await props.host.client.call('localmodel.servers').catch(() => [])
  loading.value = false
  for (const s of servers.value) {
    const now = pick.value[s.kind]
    if (s.running && !(now?.model && s.models.some((m) => m.id === now.model))) {
      pick.value[s.kind] = { model: s.models[0]?.id ?? '', harness: now?.harness ?? agents.value[0] ?? 'claude' }
    }
    if (s.running) starting.value[s.kind] = false
  }
}
watch(() => props.host.key, load, { immediate: true })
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
function status(s: LocalServer): string {
  if (s.running) return s.models.length ? `Running · ${s.models.length} ${s.models.length === 1 ? 'model' : 'models'}` : 'Running, but no model is downloaded yet'
  if (starting.value[s.kind]) return 'Starting…'
  return s.installed ? 'Installed, not running' : 'Not installed'
}
function context(s: LocalServer, id: string): string {
  const n = s.models.find((m) => m.id === id)?.context
  return n ? ` · ${Math.round(n / 1024)}k context` : ''
}
async function use(s: LocalServer): Promise<void> {
  const p = pick.value[s.kind]
  if (!p?.model) return
  error.value = ''
  added.value = ''
  const name = `${s.name}: ${p.model}${agents.value.length > 1 ? ` (${AGENT[p.harness] ?? p.harness})` : ''}`
  try {
    await props.host.client.call('account.add', { name, harness: p.harness, kind: 'api', provider: s.kind, base_url: s.base_url, model: p.model })
    added.value = `Added ${name}. Pick it for a bot in the bot's Agent settings.`
  } catch (e) {
    error.value = (e as Error).message
  }
}
const openSite = (kind: string): void => void window.bosunShell.openExternal(SITE[kind])
const field = 'h-8 min-w-0 rounded-lg border border-input bg-transparent px-2 text-[13px] outline-none focus:border-ring'
</script>

<template>
  <SettingsGroup title="Models on this Mac" :hint="`Run a bot's agent on a model served on ${host.info?.name ?? 'this Mac'}. No key and no cost. Pick a model with a long context that can call tools.`" data-testid="local-models">
    <template #action>
      <button type="button" class="grid size-7 place-items-center rounded-lg text-muted-foreground hover:bg-accent hover:text-foreground" aria-label="Check again" data-testid="local-models-refresh" @click="load">
        <RotateCw :size="14" :class="loading && 'animate-spin motion-reduce:animate-none'" />
      </button>
    </template>
    <div :class="LIST">
      <div v-for="s in servers" :key="s.kind" class="px-4 py-2.5" data-testid="local-server" :data-kind="s.kind" :data-running="s.running">
        <div class="flex min-h-8 items-center gap-3">
          <span class="min-w-0 flex-1">
            <span class="block">{{ s.name }}</span>
            <span class="block text-[13px] leading-[18px] text-muted-foreground" data-testid="local-server-status">{{ status(s) }}</span>
          </span>
          <UiButton v-if="s.installed && !s.running" size="sm" variant="secondary" :disabled="starting[s.kind]" data-testid="local-server-start" @click="start(s.kind)"><Play :size="13" />Start</UiButton>
          <UiButton v-else-if="!s.installed" size="sm" variant="ghost" data-testid="local-server-get" @click="openSite(s.kind)"><ExternalLink :size="13" />Get {{ s.name }}</UiButton>
        </div>
        <template v-if="s.running && s.models.length && pick[s.kind]">
          <div class="flex items-center gap-2 pt-2">
            <select v-model="pick[s.kind].model" :class="field" class="flex-1 font-mono" :aria-label="`${s.name} model`" data-testid="local-model">
              <option v-for="m in s.models" :key="m.id" :value="m.id">{{ m.id }}{{ context(s, m.id) }}</option>
            </select>
            <select v-if="agents.length > 1" v-model="pick[s.kind].harness" :class="field" :aria-label="`Agent for ${s.name}`" data-testid="local-agent">
              <option v-for="h in agents" :key="h" :value="h">{{ AGENT[h] ?? h }}</option>
            </select>
            <UiButton size="sm" data-testid="local-use" @click="use(s)">Add account</UiButton>
          </div>
          <p v-if="s.note" class="pt-1.5 text-[13px] leading-[18px] text-muted-foreground">{{ s.note }}</p>
        </template>
      </div>
    </div>
    <p v-if="added" class="mt-2 text-[13px] text-muted-foreground" data-testid="local-added">{{ added }}</p>
    <p v-if="error" class="mt-2 text-[13px] text-destructive" data-testid="local-error">{{ error }}</p>
  </SettingsGroup>
</template>
