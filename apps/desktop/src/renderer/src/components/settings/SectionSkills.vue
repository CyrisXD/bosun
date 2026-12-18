<script setup lang="ts">
// What the bot can do beyond its agent: the library's skills, MCP servers and tools, a switch for
// each this bot has. Items are made and set up in the Library (App settings); here they are only
// given or taken.
import type { Bot, BotLibrary, LibraryItem } from '@bosun/client'
import { UiButton } from '@bosun/ui'
import { ExternalLink, Plus, Search, X } from 'lucide-vue-next'
import { computed, ref, watch } from 'vue'
import { FIELD, ICON, LIST, ROW, useBotEdit } from '../../lib/botEdit'
import { KIND_LABEL, type LibraryKind, costText, healthOf, locked, tokenCount } from '../../lib/library'
import { type HostConn, app } from '../../store'
import EmptyState from './EmptyState.vue'
import SettingsGroup from './SettingsGroup.vue'

const props = defineProps<{ host: HostConn; bot: Bot }>()
const call = props.host.client.call.bind(props.host.client)
const lib = ref<BotLibrary | null>(null)
const error = ref('')
/** Items switched off while this page is open stay in the list, so a slip is one click back. */
const kept = ref(new Set<string>())
const picking = ref(false)
const query = ref('')

async function load(): Promise<void> {
  lib.value = await call('bot.library', { bot_id: props.bot.id }).catch((e: Error) => ((error.value = e.message), lib.value))
}
watch(() => props.bot.id, () => ((kept.value = new Set()), (picking.value = false), load()), { immediate: true })
watch(() => app.libraryTick, load)

const KINDS: LibraryKind[] = ['skill', 'mcp', 'tool']
const TAB: Record<LibraryKind, string> = { skill: 'skills', mcp: 'mcp', tool: 'tools' }
const shown = computed(() => (lib.value?.items ?? []).filter((i) => i.on || kept.value.has(i.item.id)))
const groups = computed(() =>
  KINDS.map((k) => ({ kind: k, rows: shown.value.filter((i) => i.item.kind === k && i.item.source !== 'builtin') })).filter((g) => g.rows.length),
)
/** Bosun's own tools: every one listed, each with its switch (off = fewer tools a turn). */
const builtins = computed(() => (lib.value?.items ?? []).filter((i) => i.item.source === 'builtin'))
const offered = computed(() => {
  const q = query.value.trim().toLowerCase()
  return (lib.value?.items ?? []).filter((i) => !i.on && i.item.source !== 'builtin' && (!q || i.item.name.toLowerCase().includes(q) || i.item.description.toLowerCase().includes(q)))
})

async function toggle(item: LibraryItem, on: boolean): Promise<void> {
  error.value = ''
  kept.value.add(item.id)
  try {
    await call('library.toggle', { id: item.id, bot_id: props.bot.id, on })
    await load()
  } catch (e) {
    error.value = (e as Error).message
  }
}
async function give(item: LibraryItem): Promise<void> {
  await toggle(item, true)
  if (!offered.value.length) picking.value = false
}
/** The bot's own MCP servers the Library refused: they still work; move them in or remove them. */
const { set, error: saveError } = useBotEdit(props)
async function moveKept(): Promise<void> {
  error.value = ''
  try {
    lib.value = await call('library.take_mcp', { bot_id: props.bot.id })
  } catch (e) {
    error.value = (e as Error).message
  }
}
async function removeKept(name: string): Promise<void> {
  error.value = ''
  await set({ mcp_servers: props.bot.settings.mcp_servers.filter((m) => m.name !== name) })
  if (saveError.value) error.value = saveError.value
  else await load()
}
function openInLibrary(item?: LibraryItem): void {
  app.libraryItem = item?.id ?? ''
  app.settingsTab = TAB[(item?.kind as LibraryKind) ?? 'skill']
  app.settingsOpen = true
}
</script>

<template>
  <div>
    <SettingsGroup data-testid="bot-library">
      <template #hint>
        From the Library. <span v-if="lib" class="text-foreground" data-testid="bot-library-tokens">About {{ tokenCount(lib.tokens) }} tokens in all.</span>
      </template>
      <template #action>
        <UiButton size="sm" variant="ghost" data-testid="open-library" @click="openInLibrary()"><ExternalLink :size="13" />Open in Library</UiButton>
      </template>
      <div v-for="g in groups" :key="g.kind" class="pb-4">
        <h4 class="pb-1.5 text-xs text-muted-foreground">{{ KIND_LABEL[g.kind] }}</h4>
        <div :class="LIST">
          <div v-for="r in g.rows" :key="r.item.id" :class="ROW" data-testid="bot-library-item" :data-name="r.item.name" :data-kind="r.item.kind">
            <div class="min-w-0 flex-1">
              <div class="flex items-center gap-2">
                <i v-if="healthOf(r.item)" class="size-1.5 shrink-0 rounded-full" :class="healthOf(r.item)!.dot" :title="healthOf(r.item)!.label" />
                <span class="truncate" :class="!r.on && 'text-muted-foreground'">{{ r.item.name }}</span>
              </div>
              <div class="truncate text-[13px] leading-[18px] text-muted-foreground">{{ r.item.description || costText(r.item) }}</div>
            </div>
            <span class="hidden shrink-0 text-xs text-faint-foreground @[420px]:inline">{{ costText(r.item) }}</span>
            <button type="button" :class="ICON" :aria-label="`Open ${r.item.name} in the Library`" data-testid="bot-library-open" @click="openInLibrary(r.item)"><ExternalLink :size="13" :stroke-width="1.75" /></button>
            <input
              type="checkbox" class="switch" :checked="r.on" :disabled="locked(r.item, bot)" :aria-label="`Use ${r.item.name}`" data-testid="bot-library-toggle"
              @change="toggle(r.item, ($event.target as HTMLInputElement).checked)" />
          </div>
        </div>
      </div>
      <div v-if="lib?.kept?.length" class="pb-4" data-testid="bot-kept-mcp">
        <h4 class="pb-1.5 text-xs text-muted-foreground">Its own MCP servers</h4>
        <div :class="LIST">
          <div v-for="k in lib.kept" :key="k.name" :class="ROW" data-testid="bot-kept-item" :data-name="k.name">
            <div class="min-w-0 flex-1">
              <div class="truncate">{{ k.name }}</div>
              <div class="text-[13px] leading-[18px] text-muted-foreground" data-testid="bot-kept-reason">{{ k.reason ? `Not in the Library: ${k.reason}` : 'Not in the Library yet. It can move there now.' }}</div>
            </div>
            <UiButton v-if="!k.reason" size="sm" variant="ghost" data-testid="bot-kept-move" @click="moveKept">Move to Library</UiButton>
            <button type="button" :class="ICON" :aria-label="`Remove ${k.name}`" title="Remove" data-testid="bot-kept-remove" @click="removeKept(k.name)"><X :size="14" /></button>
          </div>
        </div>
      </div>
      <div v-if="builtins.length" class="pb-4" data-testid="bot-builtins">
        <h4 class="pb-1.5 text-xs text-muted-foreground">Built into Bosun</h4>
        <div :class="LIST">
          <label v-for="r in builtins" :key="r.item.id" :class="ROW" class="cursor-pointer" data-testid="bot-builtin-item" :data-name="r.item.name">
            <div class="min-w-0 flex-1">
              <div class="truncate" :class="!r.on && 'text-muted-foreground'">{{ r.item.name }}</div>
              <div class="truncate text-[13px] leading-[18px] text-muted-foreground">{{ r.item.description }}</div>
            </div>
            <span class="hidden shrink-0 text-xs text-faint-foreground @[420px]:inline">{{ costText(r.item) }}</span>
            <input
              type="checkbox" class="switch" :checked="r.on" :disabled="locked(r.item, bot)" :title="locked(r.item, bot) ? `${bot.name} always keeps it` : undefined"
              :aria-label="`Use ${r.item.name}`" data-testid="bot-builtin-toggle" @change="toggle(r.item, ($event.target as HTMLInputElement).checked)" />
          </label>
        </div>
      </div>
      <EmptyState v-if="lib && !groups.length" text="Nothing from the Library yet." data-testid="bot-library-empty" />

      <div v-if="picking" class="mt-2 rounded-xl border border-border p-3" data-testid="library-picker">
        <label class="relative block">
          <Search :size="14" :stroke-width="1.75" class="pointer-events-none absolute top-1/2 left-2.5 -translate-y-1/2 text-muted-foreground" />
          <input v-model="query" type="search" placeholder="Search the Library" aria-label="Search the Library" data-testid="library-picker-search" :class="FIELD" class="!w-full !max-w-none pl-8" />
        </label>
        <div v-if="offered.length" class="scroll mt-2 max-h-[280px]">
          <button
            v-for="i in offered" :key="i.item.id" type="button" class="flex w-full items-center gap-3 rounded-lg px-2 py-1.5 text-left hover:bg-secondary"
            data-testid="library-picker-item" :data-name="i.item.name" @click="give(i.item)">
            <div class="min-w-0 flex-1">
              <div class="truncate">{{ i.item.name }} <span class="text-xs text-muted-foreground">· {{ KIND_LABEL[i.item.kind as LibraryKind] }}</span></div>
              <div class="truncate text-[13px] leading-[18px] text-muted-foreground">{{ i.item.description }}</div>
            </div>
            <span class="shrink-0 text-xs text-faint-foreground">{{ costText(i.item) }}</span>
          </button>
        </div>
        <p v-else class="px-2 pt-2 text-[13px] text-muted-foreground">{{ query ? 'Nothing matches.' : 'This agent has everything in the Library.' }}</p>
      </div>
      <div class="pt-2">
        <UiButton size="sm" variant="ghost" data-testid="library-picker-open" @click="((picking = !picking), (query = ''))"><Plus :size="14" />Add from Library…</UiButton>
      </div>
    </SettingsGroup>
    <p v-if="error" class="mt-2 text-[13px] text-destructive" data-testid="skills-error">{{ error }}</p>
  </div>
</template>
