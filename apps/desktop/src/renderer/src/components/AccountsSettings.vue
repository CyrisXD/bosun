<script setup lang="ts">
// Accounts on one host: the agents' own sign-ins under other config folders, and API keys
// (Anthropic, OpenAI, OpenRouter or any OpenAI-compatible API). A key lives in the vault; an
// account only points at it.
import { UiButton } from '@bosun/ui'
import { Plus, X } from 'lucide-vue-next'
import { computed, ref, watch } from 'vue'
import { EMPTY, ICON, LIST } from '../lib/botEdit'
import { app, selectedHost } from '../store'
import SettingsGroup from './settings/SettingsGroup.vue'

const host = computed(() => selectedHost.value ?? app.hosts[0] ?? null)
const PROVIDERS = [
  { id: 'anthropic', label: 'Anthropic', agents: ['claude'] },
  { id: 'openai', label: 'OpenAI', agents: ['codex'] },
  { id: 'openrouter', label: 'OpenRouter', agents: ['claude', 'codex'] },
  { id: 'compatible', label: 'OpenAI-compatible', agents: ['claude', 'codex'] },
]
const AGENT: Record<string, string> = { claude: 'Claude Code', codex: 'Codex' }
const adding = ref<'' | 'api' | 'login'>('')
const form = ref({ name: '', harness: 'claude', provider: 'openrouter', base_url: '', vault_key: '', model: '', config_dir: '' })
const error = ref('')
const removing = ref('')

const keys = computed(() => host.value?.vault.filter((v) => v.kind === 'api_key') ?? [])
const agents = computed(() => host.value?.harnesses ?? [])
// The fake agent stands in for Claude Code in tests.
const providers = computed(() => PROVIDERS.filter((p) => p.agents.includes(form.value.harness === 'fake' ? 'claude' : form.value.harness)))
watch(providers, (list) => {
  if (!list.some((p) => p.id === form.value.provider)) form.value.provider = list[0]?.id ?? ''
})

function open(kind: 'api' | 'login'): void {
  adding.value = adding.value === kind ? '' : kind
  error.value = ''
  form.value = { name: '', harness: host.value?.harnesses[0] ?? 'claude', provider: 'openrouter', base_url: '', vault_key: keys.value[0]?.id ?? '', model: '', config_dir: '' }
}
async function add(): Promise<void> {
  if (!host.value || !adding.value) return
  error.value = ''
  const f = form.value
  try {
    await host.value.client.call(
      'account.add',
      adding.value === 'api'
        ? { name: f.name, harness: f.harness, kind: 'api', provider: f.provider, base_url: f.base_url.trim(), vault_key: f.vault_key, model: f.model.trim() }
        : { name: f.name, harness: f.harness, config_dir: f.config_dir.trim() },
    )
    adding.value = ''
  } catch (e) {
    error.value = (e as Error).message
  }
}
async function remove(id: string): Promise<void> {
  if (removing.value !== id) {
    removing.value = id
    return
  }
  removing.value = ''
  await host.value?.client.call('account.remove', { id }).catch((e: Error) => (error.value = e.message))
}
function detail(a: NonNullable<typeof host.value>['accounts'][number]): string {
  const agent = AGENT[a.harness] ?? a.harness
  if (a.kind !== 'api') return [agent, 'its own sign-in', a.config_dir].filter(Boolean).join(' · ')
  const key = host.value?.vault.find((v) => v.id === a.vault_key)?.name ?? 'key missing from the vault'
  return [agent, PROVIDERS.find((p) => p.id === a.provider)?.label ?? a.provider, a.model, `key: ${key}`].filter(Boolean).join(' · ')
}
const field = 'selectable h-8 min-w-0 flex-1 rounded-lg border border-input bg-transparent px-2.5 outline-none placeholder:text-faint-foreground focus:border-ring'
</script>

<template>
  <SettingsGroup v-if="host" :hint="`Who pays for a bot's agent on ${host.info?.name ?? host.key}. Without one, the agent uses its own sign-in. Pick a bot's account in its Agent settings.`" data-testid="accounts">
    <div v-if="host.accounts.length" :class="LIST">
      <div v-for="a in host.accounts" :key="a.id" class="flex min-h-[52px] items-center gap-3 px-4 py-2" data-testid="account-row" :data-kind="a.kind">
        <span class="min-w-0 flex-1">
          <span class="block truncate">{{ a.name }}</span>
          <span class="block truncate text-[13px] leading-[18px] text-muted-foreground">{{ detail(a) }}</span>
        </span>
        <UiButton v-if="removing === a.id" size="xs" variant="destructive" data-testid="account-remove-confirm" @click="remove(a.id)">Remove account</UiButton>
        <button v-else type="button" :class="ICON" :aria-label="`Remove ${a.name}`" data-testid="account-remove" @click="remove(a.id)"><X :size="14" /></button>
      </div>
    </div>
    <p v-else :class="EMPTY">No accounts. Every agent uses its own sign-in.</p>
    <div class="flex flex-wrap gap-1.5 pt-3">
      <UiButton size="sm" :variant="adding === 'api' ? 'outline' : 'secondary'" data-testid="account-add-api" @click="open('api')"><Plus :size="14" />API key account</UiButton>
      <UiButton size="sm" :variant="adding === 'login' ? 'outline' : 'secondary'" data-testid="account-add-login" @click="open('login')"><Plus :size="14" />Sign-in</UiButton>
    </div>
    <form v-if="adding" class="mt-3 flex flex-col gap-2" data-testid="account-form" @submit.prevent="add">
      <div class="flex gap-2">
        <input v-model="form.name" :class="field" placeholder="Name" aria-label="Account name" data-testid="account-name" />
        <select v-model="form.harness" :class="field" aria-label="Agent" data-testid="account-harness">
          <option v-for="h in agents" :key="h" :value="h">{{ AGENT[h] ?? h }}</option>
        </select>
      </div>
      <template v-if="adding === 'api'">
        <div class="flex gap-2">
          <select v-model="form.provider" :class="field" aria-label="Provider" data-testid="account-provider">
            <option v-for="p in providers" :key="p.id" :value="p.id">{{ p.label }}</option>
          </select>
          <select v-model="form.vault_key" :class="field" aria-label="Key from the vault" data-testid="account-key">
            <option v-if="!keys.length" value="">No API keys in the vault</option>
            <option v-for="k in keys" :key="k.id" :value="k.id">{{ k.name }}</option>
          </select>
        </div>
        <div class="flex gap-2">
          <input v-model="form.base_url" :class="field" :placeholder="form.provider === 'compatible' ? 'Base URL, like https://api.example.com' : 'Base URL (the provider\'s own if empty)'" aria-label="Base URL" data-testid="account-base-url" />
          <input v-model="form.model" :class="field" placeholder="Default model" aria-label="Default model" data-testid="account-model" />
        </div>
        <p class="text-[13px] leading-[18px] text-muted-foreground">
          Add the key under Vault first. The agent never gets it: its model calls go through Bosun, which adds the key and reads the cost from each answer.
        </p>
      </template>
      <input v-else v-model="form.config_dir" :class="field" class="flex-none" placeholder="Config folder of the signed-in agent, like ~/.claude-work" aria-label="Config folder" data-testid="account-config-dir" />
      <div class="flex justify-end">
        <UiButton variant="primary" type="submit" data-testid="account-save" :disabled="!form.name.trim() || (adding === 'api' && !form.vault_key) || (adding === 'api' && form.provider === 'compatible' && !form.base_url.trim())">Add account</UiButton>
      </div>
    </form>
    <p v-if="error" class="mt-2 text-[13px] text-destructive" data-testid="account-error">{{ error }}</p>
  </SettingsGroup>
</template>
