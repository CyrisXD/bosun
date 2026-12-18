<script setup lang="ts">
// Add a connector: a service from the catalogue (sign in with one click, or paste a key), a remote
// server found in the MCP Registry, or one set up by hand. Signing in happens in the browser; the
// daemon adds the server when the service sends the browser back, and the list shows it.
import type { ConnectorEntry, LibraryItem } from '@bosun/client'
import { UiButton } from '@bosun/ui'
import { ArrowLeft, Check, Search } from 'lucide-vue-next'
import { computed, onBeforeUnmount, ref, watch } from 'vue'
import { FIELD, WIDE } from '../../lib/botEdit'
import type { HostConn } from '../../store'
import McpForm from './McpForm.vue'

const props = defineProps<{ host: HostConn; items: LibraryItem[] }>()
const emit = defineEmits<{ added: [item: LibraryItem | null]; open: [id: string]; cancel: [] }>()
const call = props.host.client.call.bind(props.host.client)

const catalog = ref<ConnectorEntry[]>([])
const query = ref('')
const found = ref<ConnectorEntry[]>([])
const searching = ref(false)
const searched = ref('')
const error = ref('')
/** The entry a key is asked for, when its service takes no sign-in. */
const keyFor = ref<ConnectorEntry | null>(null)
const busy = ref('')
const byHand = ref<{ name: string; url: string; header: string; prefix: string; help: string } | null>(null)
/** A sign-in open in the browser: the items as they were, to see the new one come in. */
const waiting = ref<{ entry: ConnectorEntry; authUrl: string; before: Map<string, number> } | null>(null)
const pasted = ref('')

async function loadCatalog(): Promise<void> {
  try {
    catalog.value = await call('connector.catalog', {})
  } catch (e) {
    error.value = (e as Error).message
  }
}
void loadCatalog()
watch(() => props.items.length, loadCatalog)

let timer: ReturnType<typeof setTimeout> | undefined
/** A server's address typed into the search: connect to it directly. */
const typed = computed<ConnectorEntry | null>(() => {
  const q = query.value.trim()
  if (!/^https?:\/\/\S+$/i.test(q)) return null
  const item = props.items.find((i) => i.mcp && same(i.mcp.url, q))
  let name = q
  try {
    name = new URL(q).hostname
  } catch {
    return null
  }
  return { id: q, name, description: 'Sign in if it asks, or add it as it is.', url: q, auth: '', help: '', header: '', prefix: '', site: '', item_id: item?.id ?? null }
})
watch(query, (q) => {
  clearTimeout(timer)
  if (q.trim().length < 2 || typed.value) {
    found.value = []
    searched.value = ''
    return
  }
  timer = setTimeout(search, 400)
})
onBeforeUnmount(() => clearTimeout(timer))
async function search(): Promise<void> {
  const q = query.value.trim()
  searching.value = true
  try {
    found.value = await call('connector.search', { query: q })
    searched.value = q
    error.value = ''
  } catch (e) {
    error.value = (e as Error).message
  } finally {
    searching.value = false
  }
}

const shown = computed(() => {
  const q = query.value.trim().toLowerCase()
  if (typed.value) return [typed.value]
  return catalog.value.filter((c) => !q || c.name.toLowerCase().includes(q) || c.description.toLowerCase().includes(q))
})
const same = (a: string, b: string): boolean => a.replace(/\/$/, '') === b.replace(/\/$/, '')
const slug = (s: string): string => s.toLowerCase().replace(/[^a-z0-9]+/g, '-').replace(/^-|-$/g, '').slice(0, 40) || 'connector'
const siteOf = (u: string): string => {
  try {
    return new URL(u).host
  } catch {
    return u
  }
}

function withKey(e: ConnectorEntry): void {
  byHand.value = { name: slug(e.id.includes('/') ? e.name : e.id), url: e.url, header: e.header || 'Authorization', prefix: e.prefix, help: e.help }
}
async function connect(e: ConnectorEntry): Promise<void> {
  if (e.item_id) return emit('open', e.item_id)
  if (e.auth === 'token') return withKey(e)
  busy.value = e.url
  error.value = ''
  keyFor.value = null
  try {
    const r = await call('connector.connect', { url: e.url, name: e.name })
    if (r.item) return emit('added', r.item)
    waiting.value = { entry: e, authUrl: r.auth_url, before: new Map(props.items.map((i) => [i.id, i.updated_at])) }
    pasted.value = ''
    void window.bosunShell.openExternal(r.auth_url)
  } catch (err) {
    error.value = (err as Error).message
    if (/sign up by themselves|would not let Bosun sign up/.test(error.value)) keyFor.value = e
  } finally {
    busy.value = ''
  }
}
// Signed in: the daemon added (or signed in again) the server, and the list reloaded.
watch(
  () => props.items,
  (items) => {
    const w = waiting.value
    if (!w) return
    const hit = items.find((i) => i.mcp?.oauth && same(i.mcp.url, w.entry.url) && w.before.get(i.id) !== i.updated_at)
    if (hit) {
      waiting.value = null
      emit('added', hit)
    }
  },
)
function reopen(): void {
  if (waiting.value) void window.bosunShell.openExternal(waiting.value.authUrl)
}
async function finish(): Promise<void> {
  error.value = ''
  try {
    const item = await call('connector.finish', { address: pasted.value })
    waiting.value = null
    emit('added', item)
  } catch (e) {
    error.value = (e as Error).message
  }
}
function label(e: ConnectorEntry): string {
  if (e.item_id) return 'Added'
  if (busy.value === e.url) return 'Connecting…'
  return e.auth === 'token' ? 'Add key' : 'Connect'
}
const TILE = 'flex min-w-0 items-center gap-3 rounded-xl border border-border px-3 py-2.5'
</script>

<template>
  <div data-testid="connector-add">
    <!-- Signing in, in the browser. -->
    <div v-if="waiting" class="rounded-xl border border-border p-4" data-testid="connector-waiting">
      <p class="font-medium">Sign in to {{ waiting.entry.name }} in your browser</p>
      <p class="pt-1 text-[13px] leading-[18px] text-muted-foreground">Bosun adds it as soon as you allow it there. Its key stays in Bosun; agents never see it.</p>
      <div class="flex flex-wrap gap-2 pt-3">
        <UiButton size="sm" data-testid="connector-reopen" @click="reopen">Open the page again</UiButton>
        <UiButton size="sm" variant="ghost" data-testid="connector-stop" @click="waiting = null">Cancel</UiButton>
      </div>
      <p class="pt-4 text-[13px] leading-[18px] text-muted-foreground">Browser on another computer? When it shows a page that won't load, paste its address here:</p>
      <form class="flex gap-2 pt-2" @submit.prevent="finish">
        <input v-model="pasted" placeholder="http://…/oauth/callback?code=…" aria-label="Address the browser ended on" data-testid="connector-paste" :class="WIDE" class="min-w-0 flex-1 font-mono text-[12px]" />
        <UiButton size="sm" type="submit" :disabled="!pasted.trim()" data-testid="connector-finish">Finish</UiButton>
      </form>
    </div>

    <!-- A key, or a server set up by hand. -->
    <div v-else-if="byHand" data-testid="connector-by-hand">
      <button type="button" class="flex h-7 items-center gap-1.5 text-[13px] text-muted-foreground hover:text-foreground" data-testid="connector-back" @click="byHand = null">
        <ArrowLeft :size="14" />All connectors
      </button>
      <p v-if="byHand.help" class="pt-2 text-[13px] leading-[18px] text-muted-foreground" data-testid="connector-help">{{ byHand.help }}</p>
      <McpForm :host="host" :start="byHand.url ? byHand : null" class="pt-2" @saved="(i) => emit('added', i)" @cancel="byHand = null" />
    </div>

    <template v-else>
      <label class="relative block">
        <Search :size="14" :stroke-width="1.75" class="pointer-events-none absolute top-1/2 left-2.5 -translate-y-1/2 text-muted-foreground" />
        <input v-model="query" type="search" placeholder="Search apps or the MCP Registry, or paste a server's URL" aria-label="Search connectors" data-testid="connector-search" :class="FIELD" class="!max-w-none pl-8" />
      </label>

      <div class="@container pt-3">
        <div class="grid gap-2 @[520px]:grid-cols-2" data-testid="connector-catalog">
          <div v-for="e in shown" :key="e.id" :class="TILE" data-testid="connector-tile" :data-id="e.id">
            <span class="grid size-8 shrink-0 place-items-center rounded-lg bg-muted text-[13px] font-medium" aria-hidden="true">{{ e.name.slice(0, 1) }}</span>
            <div class="min-w-0 flex-1">
              <div class="truncate text-[13px] font-medium">{{ e.name }}</div>
              <div class="truncate text-xs text-muted-foreground" :title="e.description">{{ e.description }}</div>
            </div>
            <UiButton size="sm" :variant="e.item_id ? 'ghost' : 'secondary'" :disabled="busy === e.url" data-testid="connector-connect" @click="connect(e)">
              <Check v-if="e.item_id" :size="14" />{{ label(e) }}
            </UiButton>
          </div>
        </div>
      </div>

      <section v-if="query.trim().length >= 2 && !typed" class="pt-5" data-testid="connector-registry">
        <h4 class="pb-2 text-xs text-muted-foreground">From the MCP Registry</h4>
        <p v-if="searching && !found.length" class="text-[13px] text-muted-foreground">Searching…</p>
        <p v-else-if="searched && !found.length" class="text-[13px] text-muted-foreground" data-testid="connector-none">No remote servers match.</p>
        <div v-else class="divide-y divide-border overflow-hidden rounded-xl border border-border">
          <div v-for="e in found" :key="e.id" class="flex min-h-[52px] items-center gap-3 px-3 py-2" data-testid="connector-found" :data-id="e.id">
            <div class="min-w-0 flex-1">
              <div class="truncate text-[13px] font-medium">{{ e.name }}</div>
              <div class="truncate text-xs text-muted-foreground" :title="e.description">{{ siteOf(e.url) }}<template v-if="e.description"> · {{ e.description }}</template></div>
            </div>
            <UiButton size="sm" :variant="e.item_id ? 'ghost' : 'secondary'" :disabled="busy === e.url" data-testid="connector-connect" @click="connect(e)">
              <Check v-if="e.item_id" :size="14" />{{ label(e) }}
            </UiButton>
          </div>
        </div>
      </section>

      <p v-if="error" class="pt-3 text-[13px] leading-[18px] text-destructive" data-testid="connector-error">{{ error }}</p>
      <UiButton v-if="keyFor" size="sm" class="mt-2" data-testid="connector-use-key" @click="withKey(keyFor)">Add it with a key</UiButton>

      <div class="flex items-center gap-2 pt-5">
        <UiButton size="sm" variant="ghost" data-testid="connector-manual" @click="byHand = { name: '', url: '', header: '', prefix: '', help: '' }">Set one up by hand</UiButton>
        <div class="flex-1" />
        <UiButton size="md" variant="ghost" data-testid="connector-cancel" @click="emit('cancel')">Cancel</UiButton>
      </div>
    </template>
  </div>
</template>
