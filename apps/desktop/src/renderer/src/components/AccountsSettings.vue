<script setup lang="ts">
// Accounts on one host: subscriptions signed in with one click (Bosun runs the agent's own login
// in a folder it keeps for the account), and API keys (Anthropic, OpenAI, OpenRouter or any
// OpenAI-compatible API). A key lives in the vault; an account only points at it.
import type { DefaultAccount, SignIn } from '@bosun/client'
import { UiButton } from '@bosun/ui'
import { Copy, ExternalLink, LoaderCircle, LogIn, Plus, X } from 'lucide-vue-next'
import { computed, ref, watch } from 'vue'
import { EMPTY, ICON, LIST } from '../lib/botEdit'
import { app, selectedHost } from '../store'
import LocalModelsSettings from './LocalModelsSettings.vue'
import ModelPicker from './ModelPicker.vue'
import PickField from './PickField.vue'
import SettingsGroup from './settings/SettingsGroup.vue'

const host = computed(() => selectedHost.value ?? app.hosts[0] ?? null)
const PROVIDERS = [
  { id: 'anthropic', label: 'Anthropic', agents: ['claude', 'pi'] },
  { id: 'openai', label: 'OpenAI', agents: ['codex', 'pi'] },
  { id: 'openrouter', label: 'OpenRouter', agents: ['claude', 'codex', 'pi'] },
  { id: 'compatible', label: 'OpenAI-compatible', agents: ['claude', 'codex', 'pi'] },
]
const AGENT: Record<string, string> = { claude: 'Claude Code', codex: 'Codex', pi: 'Pi' }
const LOCAL: Record<string, string> = { ollama: 'Ollama', splash: 'Splash', lmstudio: 'LM Studio' }
const adding = ref<'' | 'api' | 'login' | 'openrouter'>('')
const form = ref({ name: '', harness: 'claude', provider: 'openrouter', base_url: '', vault_key: '', model: '', config_dir: '' })
const error = ref('')
const removing = ref('')
const signin = ref<SignIn | null>(null)
const copied = ref(false)
const signinAgents = computed(() => agents.value.filter((h) => h === 'claude' || h === 'codex'))

// The owner's own sign-ins, which a bot without an account uses. Read from the CLIs, so on open and
// whenever the account list moves (a sign-in can change it).
const defaults = ref<DefaultAccount[]>([])
watch(
  () => [host.value, host.value?.accounts] as const,
  async ([h]) => {
    defaults.value = h ? (await h.client.call('account.defaults').catch(() => [])).filter((d) => d.email) : []
  },
  { immediate: true },
)

// The name fills itself in from what was picked, until the owner types one.
const named = ref(false)
watch(
  () => [adding.value, form.value.harness, form.value.provider, form.value.config_dir] as const,
  ([kind, harness, provider, dir]) => {
    if (named.value || !kind) return
    const agent = AGENT[harness] ?? harness
    const folder = dir.replace(/^.*\/\.(claude|codex)[-_.]?/, '')
    form.value.name = kind === 'api' ? (PROVIDERS.find((p) => p.id === provider)?.label ?? '') : folder ? `${agent} (${folder})` : ''
  },
)
watch(adding, () => (named.value = false))
// Sign-in folders found in the home folder, for "an agent you signed in yourself".
const dirs = ref<string[]>([])
watch(
  () => [adding.value, form.value.harness, host.value] as const,
  async ([kind, harness, h]) => {
    dirs.value = kind === 'login' && h ? await h.client.call('suggest.config_dirs', { harness }).catch(() => []) : []
  },
)

const keys = computed(() => host.value?.vault.filter((v) => v.kind === 'api_key') ?? [])
const agents = computed(() => host.value?.harnesses ?? [])
// Pi has no sign-in Bosun can start: it says what it can run, and how to sign in when nothing.
const piModels = ref<number | null>(null)
watch(
  () => [host.value?.key, agents.value.includes('pi')] as const,
  ([, hasPi]) => {
    piModels.value = null
    const h = host.value
    if (!hasPi || !h) return
    // Not installed (null): say nothing. A late answer for another host is dropped.
    void h.client
      .call('harness.models', { harness: 'pi' })
      .then((list) => {
        if (host.value?.key === h.key) piModels.value = list ? list.length : null
      })
      .catch(() => {})
  },
  { immediate: true },
)
// The fake agent stands in for Claude Code in tests.
const providers = computed(() => PROVIDERS.filter((p) => p.agents.includes(form.value.harness === 'fake' ? 'claude' : form.value.harness)))
watch(providers, (list) => {
  if (!list.some((p) => p.id === form.value.provider)) form.value.provider = list[0]?.id ?? ''
})

// Sign in with OpenRouter: its page gives Bosun a key for the vault. On this Mac the browser comes
// back by itself; from another device the page shows a code to paste here.
const orHarness = ref('')
const orModel = ref('')
const orCode = ref('')
const orAgents = computed(() => agents.value.filter((h) => PROVIDERS.find((p) => p.id === 'openrouter')!.agents.includes(h) || h === 'fake'))
// Only OpenRouter's sign-in page carries a PKCE challenge; without a way back it shows a code.
const isOpenRouter = computed(() => !!signin.value?.url && /[?&]code_challenge=/.test(signin.value.url))
const orPaste = computed(() => isOpenRouter.value && !/[?&]callback_url=/.test(signin.value?.url ?? ''))
async function startOpenRouter(): Promise<void> {
  const h = host.value
  if (!h) return
  error.value = ''
  copied.value = false
  orCode.value = ''
  try {
    signin.value = await h.client.call('account.signin.start', { harness: orHarness.value, provider: 'openrouter', model: orModel.value.trim(), paste: !h.local })
    adding.value = ''
    if (h.local && signin.value.url) void window.bosunShell.openExternal(signin.value.url)
  } catch (e) {
    error.value = (e as Error).message
  }
}
async function sendCode(): Promise<void> {
  const s = signin.value
  if (!s || !host.value || !orCode.value.trim()) return
  signin.value = await host.value.client.call('account.signin.code', { id: s.id, code: orCode.value.trim() }).catch((e) => {
    error.value = (e as Error).message
    return s
  })
}

async function startSignin(harness: string): Promise<void> {
  if (!host.value) return
  error.value = ''
  adding.value = ''
  copied.value = false
  try {
    signin.value = await host.value.client.call('account.signin.start', { harness })
  } catch (e) {
    error.value = (e as Error).message
  }
}
// The daemon says `accounts` changed whenever a sign-in moves on; the store re-reads the list.
watch(
  () => host.value?.accounts,
  async () => {
    const s = signin.value
    if (!s || s.state !== 'waiting' || !host.value) return
    signin.value = await host.value.client.call('account.signin.get', { id: s.id }).catch(() => s)
  },
)
async function cancelSignin(): Promise<void> {
  const s = signin.value
  if (!s || !host.value) return
  if (s.state !== 'waiting') {
    signin.value = null
    return
  }
  signin.value = await host.value.client.call('account.signin.cancel', { id: s.id }).catch(() => null)
}
async function copyLink(): Promise<void> {
  if (!signin.value?.url) return
  await navigator.clipboard.writeText(signin.value.url).catch(() => undefined)
  copied.value = true
}
const openLink = (): void => {
  if (signin.value?.url) void window.bosunShell.openExternal(signin.value.url)
}
const PLAN: Record<string, string> = { max: 'Max', pro: 'Pro', plus: 'Plus', team: 'Team', enterprise: 'Enterprise', free: 'Free' }
const planLabel = (plan: string): string => PLAN[plan] ?? plan

function open(kind: 'api' | 'login' | 'openrouter'): void {
  adding.value = adding.value === kind ? '' : kind
  error.value = ''
  orHarness.value = orAgents.value.includes(orHarness.value) ? orHarness.value : (orAgents.value[0] ?? '')
  orModel.value = ''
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
  if (a.kind !== 'api') {
    // A subscription Bosun signed in: who and which plan. Otherwise the folder it was given.
    if (a.email) return [agent, a.plan && `${planLabel(a.plan)} plan`, a.email === a.name.split(' (')[0] ? '' : a.email].filter(Boolean).join(' · ')
    return [agent, 'its own sign-in', a.config_dir].filter(Boolean).join(' · ')
  }
  if (LOCAL[a.provider]) return [agent, `${LOCAL[a.provider]} on this Mac`, a.model, 'no cost'].join(' · ')
  const key = host.value?.vault.find((v) => v.id === a.vault_key)?.name ?? 'key missing from the vault'
  return [agent, PROVIDERS.find((p) => p.id === a.provider)?.label ?? a.provider, a.model, `key: ${key}`].filter(Boolean).join(' · ')
}
const field = 'selectable h-8 min-w-0 flex-1 rounded-lg border border-input bg-transparent px-2.5 outline-none placeholder:text-faint-foreground focus:border-ring'
</script>

<template>
  <div v-if="host">
  <SettingsGroup :hint="`Who pays for a bot's agent on ${host.info?.name ?? host.key}. Without one, the agent uses its own sign-in. Pick a bot's account in its Agent settings.`" data-testid="accounts">
    <div v-if="host.accounts.length || defaults.length" :class="LIST">
      <div v-for="d in defaults" :key="`default-${d.harness}`" class="flex min-h-[52px] items-center gap-3 px-4 py-2" data-testid="account-default" :data-harness="d.harness">
        <span class="min-w-0 flex-1">
          <span class="block truncate">{{ d.email }}<template v-if="d.plan"> ({{ planLabel(d.plan) }})</template></span>
          <span class="block truncate text-[13px] leading-[18px] text-muted-foreground">{{ AGENT[d.harness] ?? d.harness }} · used by bots with no account</span>
        </span>
        <span class="rounded-full border border-border px-2 py-0.5 text-[12px] leading-4 text-muted-foreground">Default</span>
      </div>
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
    <div class="flex flex-wrap items-center gap-1.5 pt-3">
      <UiButton
        v-for="h in signinAgents"
        :key="h"
        size="sm"
        variant="secondary"
        :disabled="signin?.state === 'waiting'"
        :data-testid="`account-signin-${h}`"
        @click="startSignin(h)"
        ><LogIn :size="14" />Sign in to {{ h === 'claude' ? 'Claude' : 'ChatGPT' }}</UiButton
      >
      <UiButton v-if="orAgents.length" size="sm" :variant="adding === 'openrouter' ? 'outline' : 'secondary'" :disabled="signin?.state === 'waiting'" data-testid="account-signin-openrouter" @click="open('openrouter')"><LogIn :size="14" />Sign in to OpenRouter</UiButton>
      <UiButton size="sm" :variant="adding === 'api' ? 'outline' : 'secondary'" data-testid="account-add-api" @click="open('api')"><Plus :size="14" />API key account</UiButton>
      <button type="button" class="ml-auto text-[13px] text-muted-foreground hover:text-foreground" data-testid="account-add-login" @click="open('login')">Use a signed-in folder</button>
    </div>
    <p v-if="piModels !== null" class="pt-2 text-[13px] text-muted-foreground" data-testid="account-pi">
      <template v-if="piModels > 0">Pi uses its own sign-ins and keys: {{ piModels }} {{ piModels === 1 ? 'model' : 'models' }} ready.</template>
      <template v-else>Pi has no sign-in yet. Run <code>pi</code> in a terminal and type <code>/login</code>, or add an API key account for Pi.</template>
    </p>
    <div v-if="signin" class="mt-3 flex min-h-[44px] items-center gap-2 rounded-lg border border-border px-3 py-2 text-[13px] leading-[18px]" data-testid="account-signin" :data-state="signin.state">
      <template v-if="signin.state === 'waiting'">
        <LoaderCircle :size="14" class="flex-none animate-spin text-muted-foreground motion-reduce:animate-none" />
        <span class="min-w-0 flex-1">
          <template v-if="isOpenRouter">
            <span class="block">Finish signing in to OpenRouter in your browser.</span>
            <span v-if="orPaste" class="block text-muted-foreground">Open the link on any device, sign in, then paste the code it shows here.</span>
            <span v-else class="block text-muted-foreground">OpenRouter gives Bosun a key, which goes into the vault. No browser opened? Open or copy the link.</span>
            <form v-if="orPaste" class="mt-1.5 flex gap-1.5" @submit.prevent="sendCode">
              <input v-model="orCode" :class="field" placeholder="Code from OpenRouter" aria-label="Code from OpenRouter" data-testid="account-signin-code" autocomplete="off" spellcheck="false" />
              <UiButton size="xs" variant="secondary" type="submit" :disabled="!orCode.trim()" data-testid="account-signin-code-send">Add</UiButton>
            </form>
          </template>
          <template v-else>
            <span class="block">Finish signing in in your browser.</span>
            <span class="block text-muted-foreground">Pick the {{ signin.harness === 'claude' ? 'Anthropic' : 'OpenAI' }} account this subscription belongs to. No browser? Open or copy the link.</span>
          </template>
        </span>
        <template v-if="signin.url">
          <UiButton size="xs" variant="ghost" data-testid="account-signin-open" @click="openLink"><ExternalLink :size="13" />Open</UiButton>
          <UiButton size="xs" variant="ghost" data-testid="account-signin-copy" @click="copyLink"><Copy :size="13" />{{ copied ? 'Copied' : 'Copy link' }}</UiButton>
        </template>
        <UiButton size="xs" variant="ghost" data-testid="account-signin-cancel" @click="cancelSignin">Cancel</UiButton>
      </template>
      <template v-else>
        <span class="min-w-0 flex-1" :class="signin.state === 'failed' ? 'text-destructive' : ''" data-testid="account-signin-result">
          <template v-if="signin.state === 'done'">Added {{ signin.account?.name }}. Pick it for a bot from the model list in its message box, or in its Agent settings.</template>
          <template v-else-if="signin.state === 'failed'">Sign-in failed: {{ signin.error }}</template>
          <template v-else>Sign-in cancelled.</template>
        </span>
        <button type="button" :class="ICON" aria-label="Dismiss" data-testid="account-signin-dismiss" @click="signin = null"><X :size="14" /></button>
      </template>
    </div>
    <form v-if="adding === 'openrouter'" class="mt-3 flex flex-col gap-2" data-testid="account-openrouter-form" @submit.prevent="startOpenRouter">
      <div class="flex gap-2">
        <select v-model="orHarness" :class="field" aria-label="Agent" data-testid="account-openrouter-harness">
          <option v-for="h in orAgents" :key="h" :value="h">{{ AGENT[h] ?? h }}</option>
        </select>
        <ModelPicker v-model="orModel" :host="host" :harness="orHarness" provider="openrouter" label="Model" :placeholder="orHarness === 'codex' ? '~openai/gpt-sol-latest' : '~anthropic/claude-sonnet-latest'" testid="account-openrouter-model" />
      </div>
      <p class="text-[13px] leading-[18px] text-muted-foreground">
        OpenRouter asks you to sign in and gives Bosun a key, which goes into the vault. The agent never gets it: its calls go through Bosun, which reads the cost from each answer.
      </p>
      <div class="flex justify-end">
        <UiButton variant="primary" type="submit" :disabled="!orHarness" data-testid="account-openrouter-start"><ExternalLink :size="14" />Continue in browser</UiButton>
      </div>
    </form>
    <form v-if="adding === 'api' || adding === 'login'" class="mt-3 flex flex-col gap-2" data-testid="account-form" @submit.prevent="add">
      <div class="flex gap-2">
        <input v-model="form.name" :class="field" placeholder="Name" aria-label="Account name" data-testid="account-name" @input="named = true" />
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
          <ModelPicker v-model="form.model" :host="host" :harness="form.harness" :provider="form.provider" label="Default model" placeholder="Default model" testid="account-model" />
        </div>
        <p class="text-[13px] leading-[18px] text-muted-foreground">
          Add the key under Vault first. The agent never gets it: its model calls go through Bosun, which adds the key and reads the cost from each answer.
        </p>
      </template>
      <template v-else>
        <PickField
          v-model="form.config_dir" :options="dirs.map((d) => ({ value: d }))" label="Config folder" testid="account-config-dir" mono
          :placeholder="dirs.length ? 'Pick a sign-in folder' : 'Config folder of the signed-in agent, like ~/.claude-work'"
          :empty="`No other ${AGENT[form.harness] ?? form.harness} folders found in your home folder.`" />
        <p class="text-[13px] leading-[18px] text-muted-foreground">For a folder you signed in yourself with CLAUDE_CONFIG_DIR or CODEX_HOME. Sign in to Claude or ChatGPT above does this for you.</p>
      </template>
      <div class="flex justify-end">
        <UiButton variant="primary" type="submit" data-testid="account-save" :disabled="!form.name.trim() || (adding === 'api' && !form.vault_key) || (adding === 'api' && form.provider === 'compatible' && !form.base_url.trim())">Add account</UiButton>
      </div>
    </form>
    <p v-if="error" class="mt-2 text-[13px] text-destructive" data-testid="account-error">{{ error }}</p>
  </SettingsGroup>
  <LocalModelsSettings :host="host" />
  </div>
</template>
