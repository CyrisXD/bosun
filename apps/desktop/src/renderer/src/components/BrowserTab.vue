<script setup lang="ts">
// The right panel's Browser mode: the bot's browser pane. A project bot opens pages here to show
// what it built; the owner can go anywhere in it too. Its tools sit in the panel's top row; the
// page itself is drawn by PaneLayer, exactly over this mode's body, so it never loads again when
// the mode or the width changes.
import { UiButton } from '@bosun/ui'
import { ArrowLeft, ArrowRight, ExternalLink, Globe, Plus, RotateCw, X } from 'lucide-vue-next'
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { addCommand, ctl, loadCommands, startCommand } from '../lib/control'
import { closeTab, newTab, openInPane, paneDo, paneKey, panes, shown, slot, switchTab, syncPane, tabsOf, toLoad } from '../lib/pane'
import { panelWidth, selectedBot, selectedHost, selectedProject } from '../store'

const bot = selectedBot
const host = selectedHost
const key = computed(() => (host.value && bot.value ? paneKey(host.value, bot.value.id) : ''))
const entry = computed(() => panes[key.value] ?? null)
/** The bot's tabs; a strip of them shows once there are two. */
const tabList = computed(() => (host.value && bot.value ? tabsOf(host.value, bot.value.id) : []))
const tabLabel = (t: (typeof tabList.value)[number]): string => t.title || (host.value && t.url ? shown(host.value, t.url) : '') || 'New tab'
const addressField = ref<HTMLInputElement>()
function plusTab(): void {
  if (!host.value || !bot.value) return
  newTab(host.value, bot.value.id)
  void nextTick(() => addressField.value?.focus())
}

// ---- the address field ----
const address = ref('')
const editing = ref(false)
const wrong = ref('')
const here = computed(() => (entry.value && host.value ? shown(host.value, entry.value.url) : ''))
watch([here, editing], () => !editing.value && (address.value = here.value), { immediate: true })

async function open(url: string): Promise<void> {
  if (!host.value || !bot.value || !url.trim()) return
  wrong.value = await openInPane(host.value, bot.value.id, url.trim())
  if (!wrong.value) (document.activeElement as HTMLElement | null)?.blur()
}
function outside(): void {
  if (entry.value && host.value) void window.bosunShell.openExternal(toLoad(host.value, entry.value.url))
}
function close(): void {
  if (host.value && bot.value) void closeTab(host.value, bot.value.id, key.value)
}
const act = (what: 'back' | 'forward' | 'reload'): void => paneDo(key.value, what)

// ---- where the page is drawn ----
const holder = ref<HTMLElement>()
function measure(): void {
  const el = holder.value
  if (el) slot.tabW = el.getBoundingClientRect().width
  if (!el || !entry.value || entry.value.blank) {
    if (slot.key === key.value || !entry.value) slot.key = ''
    return
  }
  const r = el.getBoundingClientRect()
  Object.assign(slot, { key: key.value, x: r.left, y: r.top, w: r.width, h: r.height })
}
let sizes: ResizeObserver | undefined
onMounted(() => {
  sizes = new ResizeObserver(measure)
  if (holder.value) sizes.observe(holder.value)
  window.addEventListener('resize', measure)
})
onBeforeUnmount(() => {
  sizes?.disconnect()
  window.removeEventListener('resize', measure)
  slot.key = ''
})
watch([key, entry, panelWidth, () => entry.value?.failed, () => entry.value?.blank], () => void nextTick(measure), { immediate: true, flush: 'post' })
// The pane of the bot on screen, as its host has it.
watch(key, () => host.value && bot.value && void syncPane(host.value, bot.value.id), { immediate: true })

// ---- nothing open yet: the ways in ----
/** The project's run commands (none for a bot without a project). */
const cmds = computed(() => (selectedProject.value ? ctl.commands : []))
watch(() => selectedProject.value?.id, (id) => id && void loadCommands(), { immediate: true })
const running = computed(() => cmds.value.filter((c) => c.status === 'running' && c.ports.length))
const idle = computed(() => cmds.value.filter((c) => c.status !== 'running'))
/** Running, but it has not said where it listens. */
const silent = computed(() => cmds.value.filter((c) => c.status === 'running' && !c.ports.length && c.name !== opening.value))
/** A command the owner started from here: its page opens as soon as it says where it listens. */
const opening = ref('')
const starting = ref('')
async function startAndOpen(name: string): Promise<void> {
  if (starting.value) return
  starting.value = name
  await startCommand(name)
  starting.value = ''
  // Set once it has started, so an older run's end is not taken for this one's.
  const c = ctl.commands.find((x) => x.name === name && x.status === 'running')
  if (c?.ports.length) void open(`localhost:${c.ports[0]}`)
  else if (c) opening.value = name
}
/** The pane's sign-ins and site data, forgotten on request. */
const cleared = ref(false)
async function clearData(): Promise<void> {
  await window.bosunShell.paneClear()
  cleared.value = true
}
watch(
  () => ctl.commands,
  (list) => {
    const c = list.find((x) => x.name === opening.value)
    if (!c) return
    if (c.status === 'running' && c.ports.length) {
      opening.value = ''
      void open(`localhost:${c.ports[0]}`)
    } else if (c.status !== 'running') opening.value = ''
  },
  { deep: true },
)
const ICON = 'grid size-7 shrink-0 place-items-center rounded-md text-muted-foreground hover:bg-accent hover:text-foreground disabled:pointer-events-none disabled:opacity-35'
</script>

<template>
  <Teleport defer to="#panel-head">
    <form class="no-drag -ml-1.5 flex h-full min-w-0 flex-1 items-center gap-0.5" data-testid="browser-tools" @submit.prevent="open(address)">
      <button type="button" :class="ICON" aria-label="Back" :disabled="!entry?.canBack" data-testid="browser-back" @click="act('back')"><ArrowLeft :size="15" :stroke-width="1.75" /></button>
      <button type="button" :class="ICON" aria-label="Forward" :disabled="!entry?.canForward" data-testid="browser-forward" @click="act('forward')"><ArrowRight :size="15" :stroke-width="1.75" /></button>
      <button type="button" :class="ICON" :aria-label="entry?.loading ? 'Stop loading' : 'Load again'" :disabled="!entry" data-testid="browser-reload" @click="act('reload')">
        <X v-if="entry?.loading" :size="15" :stroke-width="1.75" />
        <RotateCw v-else :size="14" :stroke-width="1.75" />
      </button>
      <input
        ref="addressField" v-model="address" class="selectable mx-1 h-7 min-w-0 flex-1 rounded-lg bg-secondary px-2.5 text-[13px] outline-none placeholder:text-faint-foreground focus:bg-accent" :placeholder="selectedProject ? 'Address, or a file in the project' : 'Address'"
        aria-label="Address" spellcheck="false" autocomplete="off" data-testid="browser-address" @focus="(editing = true), ($event.target as HTMLInputElement).select()" @blur="editing = false" />
      <button type="button" :class="ICON" aria-label="Open in my own browser" title="Open in my own browser" :disabled="!entry" data-testid="browser-outside" @click="outside"><ExternalLink :size="14" :stroke-width="1.75" /></button>
      <button type="button" :class="ICON" aria-label="New tab" title="New tab" :disabled="!entry" data-testid="browser-new-tab" @click="plusTab"><Plus :size="15" :stroke-width="1.75" /></button>
      <button type="button" :class="ICON" :aria-label="tabList.length > 1 ? 'Close the tab' : 'Close the page'" :title="tabList.length > 1 ? 'Close the tab' : 'Close the page'" :disabled="!entry" data-testid="browser-close" @click="close"><X :size="15" :stroke-width="1.75" /></button>
    </form>
  </Teleport>
  <div class="flex min-h-0 flex-1 flex-col border-t border-border" data-testid="browser-tab" :data-open="!!entry">
    <div v-if="tabList.length > 1" class="flex shrink-0 gap-0.5 overflow-x-auto border-b border-border px-2 py-1" role="tablist" aria-label="Tabs" data-testid="browser-tabs">
      <div
        v-for="t in tabList" :key="t.key" role="tab" :aria-selected="t.key === key" tabindex="0"
        class="flex h-7 max-w-[200px] min-w-[72px] flex-1 cursor-default items-center gap-1 rounded-md pr-0.5 pl-2.5 text-[12.5px] transition-colors duration-150"
        :class="t.key === key ? 'bg-accent text-foreground' : 'text-muted-foreground hover:bg-secondary hover:text-foreground'" :title="tabLabel(t)" data-testid="browser-tab-item"
        @click="host && bot && switchTab(host, bot.id, t.key)" @keydown.enter="host && bot && switchTab(host, bot.id, t.key)">
        <span class="min-w-0 flex-1 truncate">{{ tabLabel(t) }}</span>
        <button type="button" class="grid size-5 shrink-0 place-items-center rounded text-muted-foreground hover:bg-secondary hover:text-foreground" aria-label="Close tab" data-testid="browser-tab-close" @click.stop="host && bot && closeTab(host, bot.id, t.key)">
          <X :size="12" :stroke-width="2" />
        </button>
      </div>
    </div>
    <p v-if="wrong" class="selectable shrink-0 border-b border-border px-3 py-2 text-[13px] text-destructive" data-testid="browser-wrong">{{ wrong }}</p>
    <div v-if="entry?.failed" class="flex shrink-0 flex-wrap items-center gap-x-3 gap-y-1 border-b border-border px-3 py-2 text-[13px]" data-testid="browser-failed">
      <span class="min-w-0 flex-1"><span class="text-destructive">Could not load {{ here }}.</span> <span class="selectable text-muted-foreground">{{ entry.failed }}</span></span>
      <UiButton v-for="c in idle.slice(0, 1)" :key="c.name" size="sm" data-testid="browser-failed-start" @click="startAndOpen(c.name)">Start {{ c.name }}</UiButton>
      <UiButton size="sm" variant="ghost" @click="act('reload')">Try again</UiButton>
    </div>

    <!-- The page is drawn over this by PaneLayer. -->
    <div ref="holder" class="relative min-h-0 flex-1" data-testid="browser-holder">
      <div v-if="!entry || entry.blank" class="absolute inset-0 grid place-items-center overflow-y-auto px-6 py-8 text-center" data-testid="browser-empty">
        <div class="flex max-w-[300px] flex-col items-center">
          <Globe :size="28" :stroke-width="1.25" class="text-faint-foreground" />
          <p class="mt-4 font-medium">Nothing open</p>
          <p class="mt-1 text-[13px] text-muted-foreground">{{ selectedProject ? `${bot?.name} shows what it builds here. You can open a page too.` : 'Type an address above to open a page beside the chat.' }}</p>
          <div class="mt-5 flex w-full flex-col gap-1.5">
            <UiButton v-for="c in running" :key="c.name" variant="primary" block data-testid="browser-open-port" @click="open(`localhost:${c.ports[0]}`)">Open {{ c.name }} · localhost:{{ c.ports[0] }}</UiButton>
            <UiButton v-for="(c, i) in idle" :key="c.name" :variant="!running.length && i === 0 ? 'primary' : 'secondary'" block :disabled="!!starting || opening === c.name" data-testid="browser-start" @click="startAndOpen(c.name)">
              {{ starting === c.name || opening === c.name ? `Starting ${c.name}…` : `Start ${c.name}` }}
            </UiButton>
            <p v-for="c in silent" :key="c.name" class="text-[13px] text-muted-foreground" data-testid="browser-silent">{{ c.name }} is running but has not printed an address. Type it above.</p>
            <template v-if="selectedProject && !cmds.length">
              <UiButton v-for="(s, i) in ctl.suggested" :key="s.command" :variant="i === 0 ? 'primary' : 'secondary'" block data-testid="browser-suggested" @click="addCommand(s)">Add <span class="ml-1 font-mono text-xs">{{ s.command }}</span></UiButton>
            </template>
          </div>
          <p v-if="ctl.error" class="selectable mt-3 text-[13px] text-destructive">{{ ctl.error }}</p>
          <p v-if="selectedProject" class="mt-5 text-[13px] text-faint-foreground">Or type an address above, or a file like <span class="font-mono text-xs">index.html</span>.</p>
          <button type="button" class="mt-6 rounded text-xs text-faint-foreground underline-offset-2 hover:text-muted-foreground hover:underline disabled:no-underline" :disabled="cleared" title="Forget what sites in this browser stored: sign-ins, cookies and cache. It is shared by all projects." data-testid="browser-clear" @click="clearData">
            {{ cleared ? 'Sign-ins and site data cleared' : 'Clear sign-ins and site data' }}
          </button>
        </div>
      </div>
    </div>
  </div>
</template>
