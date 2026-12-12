<script setup lang="ts">
// The vault: logins, API keys and imported cookies on one host. Values go in and never come back.
import type { BrowserProfiles } from '@bosun/client'
import { UiButton } from '@bosun/ui'
import { Download, Plus, X } from 'lucide-vue-next'
import { computed, ref, watch } from 'vue'
import { EMPTY, ICON, LIST, ROW } from '../lib/botEdit'
import { app, selectedHost } from '../store'
import SettingsGroup from './settings/SettingsGroup.vue'

const host = computed(() => selectedHost.value ?? app.hosts[0] ?? null)
const KIND: Record<string, string> = { api_key: 'API key', login: 'Login', cookies: 'Cookies' }
const error = ref('')

// ---- add a key or login ----
const adding = ref<'' | 'api_key' | 'login'>('')
const form = ref({ name: '', origin: '', username: '', secret: '' })
function open(kind: 'api_key' | 'login'): void {
  adding.value = adding.value === kind ? '' : kind
  importing.value = false
  form.value = { name: '', origin: '', username: '', secret: '' }
  error.value = ''
}
async function add(): Promise<void> {
  if (!host.value || !adding.value) return
  try {
    const { name, origin, username, secret } = form.value
    await host.value.client.call('vault.add', { kind: adding.value, name, origin, secret, ...(adding.value === 'login' ? { username } : {}) })
    adding.value = ''
    form.value.secret = ''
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
const field = 'selectable h-8 min-w-0 flex-1 rounded-lg border border-input bg-transparent px-2.5 outline-none placeholder:text-faint-foreground focus:border-ring'
</script>

<template>
  <SettingsGroup v-if="host" :hint="`Secrets on ${host.info?.name ?? host.key}. Bots ask before using one and never see its value.`" data-testid="vault">
    <div v-if="host.vault.length" :class="LIST">
      <div v-for="e in host.vault" :key="e.id" :class="ROW" data-testid="vault-entry">
        <span class="min-w-0 flex-1 truncate">{{ e.name }}</span>
        <span class="shrink-0 truncate text-[13px] text-muted-foreground">{{ [KIND[e.kind] ?? e.kind, e.detail, e.origin.replace(/^https:\/\//, '')].filter(Boolean).join(' · ') }}</span>
        <button type="button" :class="ICON" :aria-label="`Delete ${e.name}`" @click="remove(e.id)"><X :size="14" /></button>
      </div>
    </div>
    <p v-else :class="EMPTY">Nothing in the vault yet.</p>
    <div class="flex flex-wrap gap-1.5 pt-3">
      <UiButton size="sm" :variant="adding === 'api_key' ? 'outline' : 'secondary'" data-testid="vault-add-key" @click="open('api_key')"><Plus :size="14" />API key</UiButton>
      <UiButton size="sm" :variant="adding === 'login' ? 'outline' : 'secondary'" data-testid="vault-add-login" @click="open('login')"><Plus :size="14" />Login</UiButton>
      <UiButton size="sm" :variant="importing ? 'outline' : 'secondary'" data-testid="vault-import" @click="openImport"><Download :size="14" />Import cookies</UiButton>
    </div>
    <form v-if="adding" class="mt-3 flex flex-col gap-2" data-testid="vault-form" @submit.prevent="add">
      <div class="flex gap-2">
        <input v-model="form.name" :class="field" placeholder="Name" aria-label="Name" data-testid="vault-name" />
        <input v-model="form.origin" :class="field" placeholder="Site, like api.example.com" aria-label="Site" data-testid="vault-origin" />
      </div>
      <div class="flex gap-2">
        <input v-if="adding === 'login'" v-model="form.username" :class="field" placeholder="Username" aria-label="Username" autocomplete="off" />
        <input v-model="form.secret" type="password" :class="field" :placeholder="adding === 'login' ? 'Password' : 'Key'" :aria-label="adding === 'login' ? 'Password' : 'Key'" autocomplete="off" data-testid="vault-secret" />
        <UiButton variant="primary" type="submit" data-testid="vault-save" :disabled="!form.name.trim() || !form.origin.trim() || !form.secret">Save</UiButton>
      </div>
    </form>
    <form v-if="importing" class="mt-3 flex flex-col gap-2" data-testid="vault-import-form" @submit.prevent="importCookies">
      <p v-if="!browsers.length" class="text-[13px] text-muted-foreground">No supported browser found on this host (Chrome, Brave, Arc, Edge, Chromium).</p>
      <template v-else>
        <div class="flex gap-2">
          <select v-model="pick.browser" :class="field" aria-label="Browser"><option v-for="b in browsers" :key="b.browser">{{ b.browser }}</option></select>
          <select v-model="pick.profile" :class="field" aria-label="Profile"><option v-for="p in profiles" :key="p">{{ p }}</option></select>
        </div>
        <div class="flex gap-2">
          <input v-model="pick.sites" :class="field" placeholder="Sites, like github.com linear.app" aria-label="Sites" />
          <UiButton variant="primary" type="submit" :disabled="!pick.sites.trim() || !pick.profile">Import</UiButton>
        </div>
        <p class="text-[13px] leading-[18px] text-muted-foreground">macOS will ask for your password to let Bosun read {{ pick.browser }}'s cookie key. Only the sites you name are copied.</p>
      </template>
    </form>
    <p v-if="error" class="mt-2 text-[13px] text-destructive" data-testid="vault-error">{{ error }}</p>
  </SettingsGroup>
</template>
