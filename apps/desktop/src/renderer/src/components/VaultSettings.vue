<script setup lang="ts">
// The vault: logins, API keys and imported cookies on one host. Values go in and never come back.
import type { BrowserProfiles } from '@bosun/client'
import { UiButton } from '@bosun/ui'
import { Download, Plus } from 'lucide-vue-next'
import { computed, ref, watch } from 'vue'
import { LIST, ROW } from '../lib/botEdit'
import { app, selectedHost } from '../store'
import ConfirmDelete from './settings/ConfirmDelete.vue'
import EmptyState from './settings/EmptyState.vue'
import SettingsGroup from './settings/SettingsGroup.vue'

const host = computed(() => selectedHost.value ?? app.hosts[0] ?? null)
const KIND: Record<string, string> = { api_key: 'API key', login: 'Login', cookies: 'Cookies' }
/** Who asks before a browser's cookie password is read: the Keychain, or the desktop's keyring. */
const onMac = window.bosunShell.platform === 'darwin'
const error = ref('')
/** The entry whose delete is being asked. */
const asking = ref('')

// ---- add a key or login ----
const adding = ref<'' | 'api_key' | 'login'>('')
const form = ref({ name: '', origin: '', username: '', secret: '', totp: '' })
function open(kind: 'api_key' | 'login'): void {
  adding.value = adding.value === kind ? '' : kind
  importing.value = false
  form.value = { name: '', origin: '', username: '', secret: '', totp: '' }
  codesFor.value = ''
  error.value = ''
}
async function add(): Promise<void> {
  if (!host.value || !adding.value) return
  try {
    const { name, origin, username, secret, totp } = form.value
    await host.value.client.call('vault.add', { kind: adding.value, name, origin, secret, ...(adding.value === 'login' ? { username, totp_seed: totp.trim() || null } : {}) })
    adding.value = ''
    form.value.secret = ''
    form.value.totp = ''
  } catch (e) {
    error.value = (e as Error).message
  }
}

// ---- one-time codes (2FA) for a login that is already saved ----
const codesFor = ref('')
const seed = ref('')
function openCodes(id: string): void {
  codesFor.value = codesFor.value === id ? '' : id
  seed.value = ''
  adding.value = ''
  importing.value = false
  error.value = ''
}
async function setCodes(totp: string | null): Promise<void> {
  if (!host.value || !codesFor.value) return
  try {
    await host.value.client.call('vault.set_totp', { id: codesFor.value, totp_seed: totp })
    codesFor.value = ''
    seed.value = ''
    error.value = ''
  } catch (e) {
    error.value = (e as Error).message
  }
}

// ---- import cookies ----
const importing = ref(false)
const browsers = ref<BrowserProfiles[]>([])
const pick = ref({ browser: '', profile: '', sites: '' })
const profiles = computed(() => browsers.value.find((b) => b.browser === pick.value.browser)?.profiles ?? [])
async function openImport(): Promise<void> {
  importing.value = !importing.value
  adding.value = ''
  codesFor.value = ''
  error.value = ''
  if (!importing.value || !host.value) return
  browsers.value = await host.value.client.call('cookies.browsers').catch(() => [])
  pick.value = { browser: browsers.value[0]?.browser ?? '', profile: browsers.value[0]?.profiles[0] ?? '', sites: '' }
}
watch(
  () => pick.value.browser,
  () => (pick.value.profile = profiles.value[0] ?? ''),
)
async function importCookies(): Promise<void> {
  if (!host.value) return
  try {
    const domains = pick.value.sites.split(/[\s,]+/).filter(Boolean)
    const made = await host.value.client.call('cookies.import', { browser: pick.value.browser, profile: pick.value.profile, domains })
    if (made.length) importing.value = false
    else error.value = 'No cookies for those sites in that profile.'
  } catch (e) {
    error.value = (e as Error).message
  }
}

function remove(id: string): void {
  void host.value?.client.call('vault.delete', { id })
}
const field = 'selectable h-8 min-w-0 flex-1 basis-[160px] rounded-lg border border-input bg-transparent px-2.5 outline-none placeholder:text-faint-foreground focus:border-ring'
</script>

<template>
  <SettingsGroup v-if="host" :hint="`Secrets on ${host.info?.name ?? host.key}. Agents ask before using one and never see its value.`" data-testid="vault">
    <div v-if="host.vault.length" :class="LIST">
      <div v-for="e in host.vault" :key="e.id" :class="ROW" class="flex-wrap" data-testid="vault-entry">
        <template v-if="asking !== e.id">
          <span class="min-w-0 flex-1 basis-[140px]">
            <span class="block truncate">{{ e.name }}</span>
            <span class="block truncate text-[13px] leading-[18px] text-muted-foreground">{{ [KIND[e.kind] ?? e.kind, e.detail, e.origin.replace(/^https:\/\//, '')].filter(Boolean).join(' · ') }}</span>
          </span>
          <button v-if="e.kind === 'login'" type="button" class="h-7 shrink-0 rounded-lg px-2 text-[13px] text-muted-foreground hover:bg-accent hover:text-foreground" :aria-label="`One-time codes for ${e.name}`" :aria-expanded="codesFor === e.id" data-testid="vault-codes" @click="openCodes(e.id)">2FA</button>
        </template>
        <ConfirmDelete
          :asking="asking === e.id" icon :label="`Delete ${e.name}`" :question="`Delete ${e.name}? Agents can no longer use it.`" testid="vault-delete"
          @update:asking="(a) => (asking = a ? e.id : '')" @confirm="remove(e.id)" />
      </div>
    </div>
    <EmptyState v-else text="Nothing in the vault yet. Add a key or a login, or import a browser's cookies." />
    <div class="flex flex-wrap gap-1.5 pt-3">
      <UiButton size="sm" :variant="adding === 'api_key' ? 'outline' : 'secondary'" data-testid="vault-add-key" @click="open('api_key')"><Plus :size="14" />API key</UiButton>
      <UiButton size="sm" :variant="adding === 'login' ? 'outline' : 'secondary'" data-testid="vault-add-login" @click="open('login')"><Plus :size="14" />Login</UiButton>
      <UiButton size="sm" :variant="importing ? 'outline' : 'secondary'" data-testid="vault-import" @click="openImport"><Download :size="14" />Import cookies</UiButton>
    </div>
    <form v-if="adding" class="mt-3 flex flex-col gap-2 rounded-xl border border-border p-3" data-testid="vault-form" @submit.prevent="add">
      <div class="flex flex-wrap gap-2">
        <input v-model="form.name" :class="field" placeholder="Name" aria-label="Name" data-testid="vault-name" />
        <input v-model="form.origin" :class="field" placeholder="Site, like api.example.com" aria-label="Site" data-testid="vault-origin" />
      </div>
      <div class="flex flex-wrap gap-2">
        <input v-if="adding === 'login'" v-model="form.username" :class="field" placeholder="Username" aria-label="Username" autocomplete="off" />
        <input v-model="form.secret" type="password" :class="field" :placeholder="adding === 'login' ? 'Password' : 'Key'" :aria-label="adding === 'login' ? 'Password' : 'Key'" autocomplete="off" data-testid="vault-secret" />
      </div>
      <input v-if="adding === 'login'" v-model="form.totp" type="password" :class="field" placeholder="2FA secret or otpauth:// link (optional)" aria-label="2FA secret" autocomplete="off" data-testid="vault-totp" />
      <div class="flex items-center gap-2">
        <p class="min-w-0 flex-1 text-[13px] leading-[18px] text-muted-foreground">{{ adding === 'login' ? 'With a 2FA secret, Bosun makes the sign-in codes.' : 'Used only on this site.' }}</p>
        <UiButton size="sm" variant="ghost" type="button" @click="adding = ''">Cancel</UiButton>
        <UiButton size="sm" variant="primary" type="submit" data-testid="vault-save" :disabled="!form.name.trim() || !form.origin.trim() || !form.secret">Save</UiButton>
      </div>
    </form>
    <form v-if="codesFor" class="mt-3 flex flex-wrap gap-2" data-testid="vault-codes-form" @submit.prevent="setCodes(seed.trim())">
      <input v-model="seed" type="password" :class="field" placeholder="2FA secret or otpauth:// link" aria-label="2FA secret" autocomplete="off" data-testid="vault-codes-seed" />
      <UiButton variant="primary" type="submit" :disabled="!seed.trim()">Save</UiButton>
      <UiButton v-if="host.vault.find((x) => x.id === codesFor)?.detail" type="button" data-testid="vault-codes-remove" @click="setCodes(null)">Remove</UiButton>
    </form>
    <form v-if="importing" class="mt-3 flex flex-col gap-2 rounded-xl border border-border p-3" data-testid="vault-import-form" @submit.prevent="importCookies">
      <p v-if="!browsers.length" class="text-[13px] text-muted-foreground">No supported browser found on this host (Chrome, Brave, Arc, Edge, Chromium).</p>
      <template v-else>
        <div class="flex flex-wrap gap-2">
          <select v-model="pick.browser" :class="field" aria-label="Browser"><option v-for="b in browsers" :key="b.browser">{{ b.browser }}</option></select>
          <select v-model="pick.profile" :class="field" aria-label="Profile"><option v-for="p in profiles" :key="p">{{ p }}</option></select>
        </div>
        <div class="flex flex-wrap gap-2">
          <input v-model="pick.sites" :class="field" placeholder="Sites, like github.com linear.app" aria-label="Sites" />
          <UiButton variant="primary" type="submit" :disabled="!pick.sites.trim() || !pick.profile">Import</UiButton>
        </div>
        <p class="text-[13px] leading-[18px] text-muted-foreground">{{ onMac ? 'macOS asks for your password once.' : 'Your keyring may ask to be unlocked.' }} Only the sites you name are copied.</p>
      </template>
    </form>
    <p v-if="error" class="mt-2 text-[13px] text-destructive" data-testid="vault-error">{{ error }}</p>
  </SettingsGroup>
</template>
