<script setup lang="ts">
// A Library page (Skills, MCP servers or Tools): every item of that kind, who has it and what it
// costs. When the page has 880 px (a window of about 1200 px) the open item (or the Add form)
// sits beside the list; narrower, it is pushed over the list with Back.
import type { LibraryItem } from '@bosun/client'
import { UiButton } from '@bosun/ui'
import { Plus, Search } from 'lucide-vue-next'
import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { FIELD } from '../../lib/botEdit'
import { type LibraryKind, has } from '../../lib/library'
import { app, selectedHost } from '../../store'
import ToolSetup from '../ToolSetup.vue'
import EmptyState from '../settings/EmptyState.vue'
import AddSkill from './AddSkill.vue'
import ConnectorAdd from './ConnectorAdd.vue'
import LibraryBack from './LibraryBack.vue'
import LibraryDetail from './LibraryDetail.vue'
import LibraryRow from './LibraryRow.vue'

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

// ---- two columns from 880 px ----
const root = ref<HTMLElement | null>(null)
const wide = ref(true)
let seen: ResizeObserver | null = null
onMounted(() => {
  seen = new ResizeObserver(([e]) => (wide.value = (e?.contentRect.width ?? 0) >= 880))
  if (root.value) seen.observe(root.value)
})
onBeforeUnmount(() => seen?.disconnect())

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
// Beside the list there is room for an item: show the first rather than an empty column.
watch([wide, shown, adding], () => {
  if (wide.value && !openId.value && !adding.value && shown.value.length) openId.value = shown.value[0]!.id
})
const open = computed(() => items.value.find((i) => i.id === openId.value) ?? null)
/** Narrower, the open item or the Add form covers the list. */
const covered = computed(() => !wide.value && (!!open.value || adding.value))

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
function startAdd(): void {
  adding.value = true
  if (!wide.value) openId.value = ''
}
async function importClaude(): Promise<void> {
  if (!host.value) return
  error.value = ''
  try {
    const r = await host.value.client.call('library.skill.import', { source: 'claude' })
    if (!r.added.length) error.value = r.skipped.length ? `Nothing new. Skipped ${r.skipped.join('; ')}.` : 'No skills found in ~/.claude/skills.'
    await load()
  } catch (e) {
    error.value = (e as Error).message
  }
}
const HINT: Record<LibraryKind, string> = {
  skill: 'Know-how an agent reads only when the work calls for it, so each costs little until used.',
  mcp: 'Apps your agents work in: sign in once, then pick which agents use each. Every agent that has one pays for its tool list each turn.',
  tool: 'Free programs that run on this machine, given to the agents you pick.',
}
const EMPTY_TEXT: Record<LibraryKind, string> = {
  skill: 'No skills yet. A skill is a SKILL.md that tells an agent how to do one kind of work.',
  mcp: 'No connectors yet. Add one to let agents work in Linear, Notion, GitHub and more.',
  tool: 'No tools on this machine.',
}
const ADD_TITLE: Record<LibraryKind, string> = { skill: 'Add a skill', mcp: 'Add a connector', tool: '' }
</script>

<template>
  <div ref="root" class="@container" data-testid="library-page" :data-kind="kind" :data-wide="wide || undefined">
    <p class="-mt-3 pb-5 text-[13px] leading-[18px] text-muted-foreground">{{ HINT[kind] }}</p>
    <div class="grid items-start gap-8 @[880px]:grid-cols-[minmax(0,1fr)_minmax(0,1fr)]">
      <div class="min-w-0" :class="covered && 'hidden'">
        <div class="flex flex-wrap items-center gap-2 pb-3">
          <label class="relative min-w-[160px] flex-1">
            <Search :size="14" :stroke-width="1.75" class="pointer-events-none absolute top-1/2 left-2.5 -translate-y-1/2 text-muted-foreground" />
            <input v-model="query" type="search" :placeholder="`Search ${kind === 'mcp' ? 'connectors' : kind === 'skill' ? 'skills' : 'tools'}`" aria-label="Search" data-testid="library-search" :class="FIELD" class="!max-w-none pl-8" />
          </label>
          <label class="flex h-8 shrink-0 items-center rounded-lg border border-input pl-2.5 text-[13px] text-muted-foreground focus-within:border-ring">
            Used by
            <select v-model="botFilter" aria-label="Used by" data-testid="library-bot-filter" class="h-full max-w-[140px] bg-transparent pr-7 pl-1.5 text-foreground outline-none">
              <option value="">All agents</option>
              <option v-for="b in bots" :key="b.id" :value="b.id">{{ b.name }}</option>
            </select>
          </label>
          <UiButton v-if="kind !== 'tool'" size="md" variant="primary" :aria-pressed="adding" data-testid="library-add" @click="startAdd"><Plus :size="14" />Add</UiButton>
        </div>
        <div v-if="shown.length" class="@container/list divide-y divide-border overflow-hidden rounded-xl border border-border" data-testid="library-list">
          <LibraryRow v-for="i in shown" :key="i.id" :item="i" :bots="bots" :selected="i.id === openId && !adding" @open="((openId = i.id), (adding = false))" />
        </div>
        <EmptyState v-else-if="loaded && items.length" text="Nothing matches." data-testid="library-none" />
        <EmptyState v-else-if="loaded" :text="EMPTY_TEXT[kind]" data-testid="library-empty">
          <UiButton v-if="kind !== 'tool'" size="sm" data-testid="library-empty-add" @click="startAdd"><Plus :size="14" />Add</UiButton>
          <UiButton v-if="kind === 'skill'" size="sm" variant="ghost" data-testid="library-empty-import" @click="importClaude">Import from ~/.claude/skills</UiButton>
        </EmptyState>
        <p v-if="error" class="pt-2 text-[13px] text-destructive" data-testid="library-page-error">{{ error }}</p>
        <section v-if="kind === 'tool'" class="pt-8" data-testid="library-sims">
          <h3 class="font-medium">Simulator devices</h3>
          <p class="pb-3 text-[13px] leading-[18px] text-muted-foreground">For app projects: agents run and test phone apps in them.</p>
          <ToolSetup sims />
        </section>
      </div>

      <div v-if="adding && host" class="min-w-0" data-testid="library-adding">
        <LibraryBack v-if="!wide" :label="kind === 'skill' ? 'All skills' : 'All connectors'" @back="((adding = false), (openId = ''))" />
        <h3 class="pb-4 text-[17px] leading-6 font-medium">{{ ADD_TITLE[kind] }}</h3>
        <AddSkill v-if="kind === 'skill'" :host="host" @added="added" @imported="load" @cancel="adding = false" />
        <ConnectorAdd v-else :host="host" :items="items" @added="added" @open="(id) => ((openId = id), (adding = false))" @cancel="adding = false" />
      </div>
      <LibraryDetail v-else-if="open && host" :host="host" :item="open" :bots="bots" :wide="wide" @close="openId = ''" @changed="changed" @deleted="((openId = ''), load())" />
    </div>
  </div>
</template>
