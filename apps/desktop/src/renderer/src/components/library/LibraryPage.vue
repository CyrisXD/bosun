<script setup lang="ts">
// A Library page (Skills, MCP servers or Tools): every item of that kind, who has it and what it
// costs. Pick one to see it beside the list, or over it when the window is narrow.
import type { LibraryItem } from '@bosun/client'
import { UiButton } from '@bosun/ui'
import { Plus, Search } from 'lucide-vue-next'
import { computed, ref, watch } from 'vue'
import { EMPTY, FIELD } from '../../lib/botEdit'
import { type LibraryKind, has } from '../../lib/library'
import { app, selectedHost } from '../../store'
import LocalToolsSettings from '../LocalToolsSettings.vue'
import AddSkill from './AddSkill.vue'
import LibraryDetail from './LibraryDetail.vue'
import LibraryRow from './LibraryRow.vue'
import McpForm from './McpForm.vue'

const props = defineProps<{ kind: LibraryKind }>()
const host = computed(() => selectedHost.value ?? app.hosts.find((h) => h.local) ?? app.hosts[0] ?? null)
const bots = computed(() => host.value?.bots ?? [])
const items = ref<LibraryItem[]>([])
const loaded = ref(false)
const error = ref('')
const query = ref('')
const botFilter = ref('')
const openId = ref('')
const adding = ref(false)

async function load(): Promise<void> {
  if (!host.value) return
  try {
    items.value = await host.value.client.call('library.list', { kind: props.kind })
    error.value = ''
  } catch (e) {
    error.value = (e as Error).message
  }
  loaded.value = true
  if (app.libraryItem && items.value.some((i) => i.id === app.libraryItem)) {
    openId.value = app.libraryItem
    app.libraryItem = ''
  }
  if (openId.value && !items.value.some((i) => i.id === openId.value)) openId.value = ''
}
watch(() => props.kind, () => ((openId.value = ''), (adding.value = false), (query.value = ''), load()), { immediate: true })
watch(() => [app.libraryTick, host.value?.key, bots.value.length, app.libraryItem], load)

const shown = computed(() => {
  const q = query.value.trim().toLowerCase()
  return items.value.filter(
    (i) => (!q || i.name.toLowerCase().includes(q) || i.description.toLowerCase().includes(q)) && (!botFilter.value || has(i, botFilter.value)),
  )
})
const open = computed(() => items.value.find((i) => i.id === openId.value) ?? null)
function changed(item: LibraryItem): void {
  items.value = items.value.map((i) => (i.id === item.id ? item : i))
  if (!items.value.some((i) => i.id === item.id)) items.value.push(item)
}
function added(item: LibraryItem | null): void {
  if (item) {
    changed(item)
    openId.value = item.id
  }
  adding.value = false
  void load()
}
const EMPTY_TEXT: Record<LibraryKind, string> = {
  skill: 'No skills yet. A skill is a SKILL.md that tells a bot how to do a kind of work. Write one, or import a folder, a .zip or a GitHub link.',
  mcp: 'No MCP servers yet. Add one to give bots its tools. Paste the setup text the server gives you.',
  tool: 'No tools on this machine.',
}
const HINT: Record<LibraryKind, string> = {
  skill: 'Bots read a skill only when the work calls for it, so each one costs little until used.',
  mcp: 'Every bot that has a server pays for its tool list on every turn. Tokens go in the vault; the agent never sees them.',
  tool: 'Free programs that run on this machine. Bosun installs them and gives them to the bots you pick.',
}
</script>

<template>
  <div class="@container" data-testid="library-page" :data-kind="kind">
    <p class="-mt-3 pb-4 text-[13px] leading-[18px] text-muted-foreground">{{ HINT[kind] }}</p>
    <div class="grid gap-8 @[1000px]:grid-cols-[minmax(0,1fr)_minmax(0,1fr)]">
      <div class="min-w-0" :class="open && 'hidden @[1000px]:block'">
        <div class="flex items-center gap-2 pb-3">
          <label class="relative min-w-0 flex-1">
            <Search :size="14" :stroke-width="1.75" class="pointer-events-none absolute top-1/2 left-2.5 -translate-y-1/2 text-muted-foreground" />
            <input v-model="query" type="search" placeholder="Search" aria-label="Search" data-testid="library-search" :class="FIELD" class="!w-full pl-8" />
          </label>
          <select v-model="botFilter" aria-label="Bot" data-testid="library-bot-filter" :class="FIELD" class="!w-[150px] shrink-0">
            <option value="">All bots</option>
            <option v-for="b in bots" :key="b.id" :value="b.id">{{ b.name }}</option>
          </select>
          <UiButton v-if="kind !== 'tool'" size="md" data-testid="library-add" @click="adding = !adding"><Plus :size="14" />Add</UiButton>
        </div>
        <template v-if="adding && host">
          <AddSkill v-if="kind === 'skill'" class="mb-3" :host="host" @added="added" @imported="load" @cancel="adding = false" />
          <div v-else class="mb-3 rounded-xl border border-border p-4">
            <McpForm :host="host" @saved="added" @cancel="adding = false" />
          </div>
        </template>
        <div v-if="shown.length" class="divide-y divide-border overflow-hidden rounded-xl border border-border" data-testid="library-list">
          <LibraryRow v-for="i in shown" :key="i.id" :item="i" :bots="bots" :selected="i.id === openId" @open="((openId = i.id), (adding = false))" />
        </div>
        <p v-else-if="loaded && items.length" :class="EMPTY" data-testid="library-none">Nothing matches.</p>
        <p v-else-if="loaded" :class="EMPTY" data-testid="library-empty">{{ EMPTY_TEXT[kind] }}</p>
        <p v-if="error" class="pt-2 text-[13px] text-destructive">{{ error }}</p>
        <div v-if="kind === 'tool'" class="pt-6">
          <h3 class="pb-3 text-[13px] font-medium">Installed tools</h3>
          <LocalToolsSettings />
        </div>
      </div>
      <LibraryDetail v-if="open && host" :host="host" :item="open" :bots="bots" @close="openId = ''" @changed="changed" @deleted="((openId = ''), load())" />
      <p v-else class="hidden pt-10 text-center text-[13px] text-faint-foreground @[1000px]:block">Pick one to see who has it and how it is set up.</p>
    </div>
  </div>
</template>
