<script setup lang="ts">
// The app's own settings, as a page over the whole window: a nav on the left with small group
// headings and a search that finds any setting by name, and the open page right beside it (720 px
// for forms, up to 1100 px for the Library). Below 900 px the nav folds into a menu button.
// A bot's or a project's settings are not here; they are in the right panel.
import { MOD } from '../lib/keys'
import { UiButton, faceLook, faceStill, setFaceLook, setFaceStill } from '@bosun/ui'
import { TEXT_LABELS, TEXT_SIZES, WIDTH_LABELS, WIDTHS, chatLook, setChatLines, setChatText, setChatWidth, type ChatWidth, type TextSize } from '../lib/chatLook'
import { ArrowLeft, ArrowUpRight, Menu, Search, X } from 'lucide-vue-next'
import { DialogContent, DialogPortal, DialogRoot, DialogTitle } from 'reka-ui'
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { FIELD, LIST } from '../lib/botEdit'
import { SOUNDS, finishSound, finishSoundOn, playSound, setFinishSound, setFinishSoundOn } from '../lib/sounds'
import { PAGES, type SettingEntry, type SettingsPage, searchSettings, settingKey } from '../lib/settingsIndex'
import { app, restartAll, restartDemo, selectedHost, setConfirmClear, setDemo, setShowTools, setSideMode, setTheme, setTrial } from '../store'
import AgentsSettings from './AgentsSettings.vue'
import HostsSettings from './HostsSettings.vue'
import ModelSourcesSettings from './ModelSourcesSettings.vue'
import LibraryPage from './library/LibraryPage.vue'
import SettingsRow from './SettingsRow.vue'
import Segmented from './settings/Segmented.vue'
import SettingsGroup from './settings/SettingsGroup.vue'
import VaultSettings from './VaultSettings.vue'

/** The daemon keeps it: the open chat's host, or this computer's. */
/** The host whose local engines show: the open chat's, or the first. */
const engineHost = computed(() => selectedHost.value ?? app.hosts[0] ?? null)
const confirmClear = computed(() => (selectedHost.value ?? app.hosts.find((h) => h.local))?.settings?.confirm_clear_chat !== false)
const NAV = PAGES.filter((p) => !p.link)
const USAGE = PAGES.find((p) => p.link)!
/** The nav's groups, in order, each with its pages. */
const GROUPS = [...new Set(NAV.map((p) => p.group))].map((g) => ({ label: g, pages: NAV.filter((p) => p.group === g) }))
/** The Library pages: a list with the open item beside it. */
const LIBRARY: Record<string, 'skill' | 'mcp' | 'tool'> = { skills: 'skill', mcp: 'mcp', tools: 'tool' }
const open = computed(() => NAV.find((t) => t.id === app.settingsTab) ?? NAV[0]!)
const service = ref('')
const restartAsked = ref(false)

// ---- this app's version and what is newer ----
/** How Claude Code's stand-in starts out in a trial of the first run. */
const trialAgent = ref(app.trial || 'ready')
const version = window.bosunShell.version
const versionHint = computed(() => {
  const u = app.update
  if (!u || u.status === 'idle') return ''
  if (u.status === 'off') return 'A development build does not look for updates.'
  if (u.status === 'checking') return 'Looking for a newer version…'
  if (u.status === 'none') return 'This is the newest version.'
  if (u.status === 'downloading') return `Getting version ${u.version}… ${u.percent ?? 0}%`
  if (u.status === 'ready') return `Version ${u.version} is ready to install.`
  if (u.status === 'available') return u.self ? `Version ${u.version} is out, but it could not be fetched here. Download it instead.` : `Version ${u.version} is out.`
  return 'Could not look for updates just now.'
})
const checkUpdate = async (): Promise<void> => void (app.update = await window.bosunShell.checkUpdate())
const installUpdate = (): void => void window.bosunShell.installUpdate()
const openExternal = (url: string): void => void window.bosunShell.openExternal(url)
const openRelease = (): void => void (app.update?.url && window.bosunShell.openExternal(app.update.url))

// ---- the count of installs in use ----
const usage = ref<Awaited<ReturnType<typeof window.bosunShell.usage>> | null>(null)
watch(() => app.settingsOpen, (open) => open && void window.bosunShell.usage().then((u) => (usage.value = u)), { immediate: true })
const setUsage = async (on: boolean): Promise<void> => void (usage.value = await window.bosunShell.setUsage(on))
const usageHint = computed(() => {
  const u = usage.value
  if (!u) return ''
  const what = `a random id${u.sends.id ? ` (${u.sends.id.slice(0, 8)}…)` : ''}, the version (${u.sends.version}), the system (${u.sends.os}) and the chip (${u.sends.arch})`
  if (!u.on) return `Off: nothing is sent. On, it would send once a day ${what}. Nothing else.`
  return `Once a day Bosun tells its own site that one install is in use: ${what}. Nothing else, and no address is kept.${u.active ? '' : ' A development build sends nothing.'}`
})
const SOURCE = 'https://github.com/CyrisXD/bosun'

async function install(): Promise<void> {
  const r = await window.bosunShell.installService()
  service.value = 'error' in r ? r.error : 'Installed. Bosun now starts when you log in.'
}

// ---- narrow: the nav is a drawer behind a menu button ----
const narrowQuery = matchMedia('(max-width: 899px)')
const narrow = ref(narrowQuery.matches)
const navOpen = ref(false)
const onNarrow = (e: MediaQueryListEvent): void => {
  narrow.value = e.matches
  if (!e.matches) navOpen.value = false
}
onMounted(() => narrowQuery.addEventListener('change', onNarrow))
onBeforeUnmount(() => narrowQuery.removeEventListener('change', onNarrow))
watch(() => app.settingsOpen, (o) => !o && ((navOpen.value = false), (query.value = '')))

function go(page: SettingsPage): void {
  if (page.link) {
    app.settingsOpen = false
    app.usageOpen = true
    return
  }
  app.settingsTab = page.id
  navOpen.value = false
}

// ---- search ----
const query = ref('')
const results = computed(() => searchSettings(query.value))
const at = ref(0)
watch(query, () => (at.value = 0))
const scroller = ref<HTMLElement | null>(null)
/** Open the result's page and, for a setting, scroll to its row and ring it once. */
async function jump(r: { page: SettingsPage; entry: SettingEntry | null }): Promise<void> {
  go(r.page)
  query.value = ''
  const key = r.entry ? (r.entry.anchor ?? settingKey(r.entry.label)) : ''
  if (!key || r.page.link) return
  // Some pages read from the daemon first: wait a little for the row to be drawn.
  let el: HTMLElement | null = null
  for (let i = 0; i < 40 && !el; i++) {
    await nextTick()
    el = scroller.value?.querySelector<HTMLElement>(`[data-setting="${key}"]`) ?? null
    if (!el) await new Promise((done) => setTimeout(done, 25))
  }
  if (!el) return
  el.scrollIntoView({ block: 'center', behavior: matchMedia('(prefers-reduced-motion: reduce)').matches ? 'instant' : 'smooth' })
  el.classList.remove('setting-ring')
  void el.offsetWidth
  el.classList.add('setting-ring')
  el.dataset.ringed = '1'
  setTimeout(() => {
    el.classList.remove('setting-ring')
    delete el.dataset.ringed
  }, 1600)
}
function searchKey(e: KeyboardEvent): void {
  const n = results.value.length
  if ((e.key === 'ArrowDown' || e.key === 'ArrowUp') && n) {
    e.preventDefault()
    at.value = (at.value + (e.key === 'ArrowDown' ? 1 : n - 1)) % n
  } else if (e.key === 'Enter' && n) {
    e.preventDefault()
    void jump(results.value[at.value]!)
  }
}
/** Esc clears the search, then closes the drawer, then the page. */
function escape(e: KeyboardEvent): void {
  if (query.value) query.value = ''
  else if (navOpen.value) navOpen.value = false
  else return
  e.preventDefault()
}
const ITEM = 'flex h-8 w-full items-center gap-2.5 rounded-lg px-2 text-left'
</script>

<template>
  <DialogRoot v-model:open="app.settingsOpen">
    <DialogPortal>
      <DialogContent
        :aria-describedby="undefined" class="no-drag fixed inset-0 z-40 flex bg-background outline-none" data-testid="settings" :data-tab="open.id" :data-narrow="narrow || undefined"
        @escape-key-down="escape">
        <DialogTitle class="sr-only">Settings</DialogTitle>
        <div v-if="narrow && navOpen" class="fixed inset-0 z-10 bg-black/40" aria-hidden="true" @click="navOpen = false" />
        <aside
          v-if="!narrow || navOpen" class="flex w-[240px] shrink-0 flex-col border-r border-border bg-sidebar"
          :class="narrow && 'fixed inset-y-0 left-0 z-20 w-[min(280px,85vw)]'" data-testid="settings-aside">
          <div class="drag lights h-11 shrink-0" />
          <div class="px-3">
            <button type="button" class="flex h-8 items-center gap-2 rounded-lg px-2 text-[13px] text-muted-foreground hover:bg-accent hover:text-foreground" data-testid="settings-close" @click="app.settingsOpen = false">
              <ArrowLeft :size="14" :stroke-width="1.75" />Back
            </button>
            <h2 class="px-2 pt-3 pb-2 text-[17px] leading-6 font-medium">Settings</h2>
            <label class="relative block pb-2">
              <Search :size="14" :stroke-width="1.75" class="pointer-events-none absolute top-4 left-2.5 -translate-y-1/2 text-muted-foreground" />
              <input
                v-model="query" type="search" placeholder="Find a setting" aria-label="Find a setting" data-testid="settings-search" :class="FIELD" class="!max-w-none pl-8"
                role="combobox" :aria-expanded="!!query" aria-controls="settings-results" @keydown="searchKey" />
            </label>
          </div>
          <nav class="scroll min-h-0 flex-1 px-3 pb-4" aria-label="Settings" data-testid="app-settings-nav">
            <template v-if="query.trim()">
              <ul id="settings-results" role="listbox" aria-label="Settings found">
                <li v-for="(r, i) in results" :key="`${r.page.id}/${r.entry?.label ?? ''}`" role="option" :aria-selected="i === at">
                  <button
                    type="button" class="flex min-h-10 w-full flex-col justify-center rounded-lg px-2 py-1 text-left" :class="i === at ? 'bg-accent text-foreground' : 'hover:bg-secondary'"
                    data-testid="settings-search-result" :data-page="r.page.id" @mouseenter="at = i" @click="jump(r)">
                    <span class="truncate">{{ r.entry?.label ?? r.page.label }}</span>
                    <span class="truncate text-xs text-muted-foreground">{{ r.entry ? r.page.label : r.page.group || 'Page' }}</span>
                  </button>
                </li>
              </ul>
              <p v-if="!results.length" class="px-2 pt-1 text-[13px] text-muted-foreground" data-testid="settings-search-none">No setting by that name.</p>
            </template>
            <template v-else>
              <div v-for="g in GROUPS" :key="g.label" class="pb-3" data-testid="settings-nav-group" :data-group="g.label">
                <h3 class="px-2 pt-2 pb-1 text-xs text-muted-foreground">{{ g.label }}</h3>
                <button
                  v-for="t in g.pages" :key="t.id" type="button" :aria-current="open.id === t.id ? 'page' : undefined" :data-settings-tab="t.id"
                  :class="[ITEM, open.id === t.id ? 'bg-accent text-foreground' : 'text-muted-foreground hover:bg-secondary hover:text-foreground']" @click="go(t)">
                  <component :is="t.icon" :size="15" :stroke-width="1.75" class="shrink-0" />{{ t.label }}
                </button>
              </div>
              <div class="mt-1 border-t border-border pt-3">
                <button type="button" :class="[ITEM, 'text-muted-foreground hover:bg-secondary hover:text-foreground']" data-testid="settings-open-usage" @click="go(USAGE)">
                  <component :is="USAGE.icon" :size="15" :stroke-width="1.75" class="shrink-0" /><span class="flex-1">{{ USAGE.label }}</span><ArrowUpRight :size="13" :stroke-width="1.75" />
                </button>
              </div>
            </template>
          </nav>
          <button v-if="narrow" type="button" class="absolute top-2.5 right-2.5 grid size-8 place-items-center rounded-lg text-muted-foreground hover:bg-accent hover:text-foreground" aria-label="Close menu" @click="navOpen = false">
            <X :size="16" :stroke-width="1.75" />
          </button>
        </aside>
        <main class="flex min-w-0 flex-1 flex-col">
          <div class="drag lights h-11 shrink-0" />
          <div v-if="narrow" class="flex shrink-0 items-center gap-1 px-3 pb-1">
            <button
              type="button" class="flex h-8 items-center gap-2 rounded-lg px-2 text-[13px] text-muted-foreground hover:bg-accent hover:text-foreground" aria-label="Settings menu" :aria-expanded="navOpen"
              data-testid="settings-menu" @click="navOpen = true">
              <Menu :size="15" :stroke-width="1.75" />Settings
            </button>
          </div>
          <div ref="scroller" class="scroll min-h-0 flex-1">
            <div class="@container w-full pt-2 pb-16" :class="[narrow ? 'px-5' : 'px-10', open.wide ? 'max-w-[1180px]' : 'max-w-[800px]']" role="region" :aria-label="open.label" data-testid="settings-page">
              <h2 class="pb-5 text-[17px] leading-6 font-medium" data-testid="app-settings-title">{{ open.label }}</h2>
              <SettingsGroup v-if="open.id === 'general'">
                <div :class="LIST">
                  <SettingsRow label="Show tool steps in chat" hint="One folded line per reply, like 4 tools · 12s.">
                    <input type="checkbox" class="switch" :checked="app.showTools" aria-label="Show tool steps in chat" data-testid="show-tools" @change="setShowTools(($event.target as HTMLInputElement).checked)" />
                  </SettingsRow>
                  <SettingsRow label="Agent list" hint="With several machines: a set of sections each, or every machine's agents in one set you arrange (this computer keeps it).">
                    <Segmented
                      :model-value="app.sideMode" label="Agent list" data-testid="side-mode"
                      :options="[{ value: 'machine', label: 'By machine', attrs: { 'data-mode': 'machine' } }, { value: 'all', label: 'All together', attrs: { 'data-mode': 'all' } }]"
                      @update:model-value="(v) => setSideMode(v as 'all' | 'machine')" />
                  </SettingsRow>
                  <SettingsRow label="Sound when an agent finishes" hint="Plays when an agent is done with a reply.">
                    <input type="checkbox" class="switch" :checked="finishSoundOn" aria-label="Sound when an agent finishes" data-testid="finish-sound-on" @change="setFinishSoundOn(($event.target as HTMLInputElement).checked)" />
                  </SettingsRow>
                  <SettingsRow v-if="finishSoundOn" label="Sound" hint="Pick one to hear it.">
                    <div class="flex items-center gap-1.5">
                      <Segmented
                        :model-value="finishSound" label="Sound" :options="SOUNDS.map((s) => ({ value: s.id, label: s.label, attrs: { 'data-sound': s.id } }))"
                        @update:model-value="setFinishSound" />
                      <UiButton size="sm" variant="ghost" aria-label="Play the sound" data-testid="sound-play" @click="playSound(finishSound)">Play</UiButton>
                    </div>
                  </SettingsRow>
                  <SettingsRow label="Ask before clearing a chat" hint="Clearing saves what matters to memory first.">
                    <input
                      type="checkbox" class="switch" :checked="confirmClear" aria-label="Ask before clearing a chat" data-testid="confirm-clear"
                      @change="setConfirmClear(($event.target as HTMLInputElement).checked)" />
                  </SettingsRow>
                  <SettingsRow label="Start Bosun at login" :hint="service || 'Agents keep working while the window is closed.'">
                    <UiButton size="sm" @click="install">Install</UiButton>
                  </SettingsRow>
                  <SettingsRow v-if="!app.trial" label="Demo mode" hint="Sample projects and chats. Yours are not touched.">
                    <input type="checkbox" class="switch" :checked="app.demo" :disabled="app.demoSwitching" aria-label="Demo mode" data-testid="demo-mode" @change="setDemo(($event.target as HTMLInputElement).checked)" />
                  </SettingsRow>
                  <SettingsRow v-if="!app.demo" label="Try the first run" hint="A fresh Bosun with a stand-in for Claude Code, to see what a new person sees. Yours is not touched.">
                    <div class="flex items-center gap-2" data-setting="try-first-run">
                      <select v-model="trialAgent" class="h-8 rounded-lg border border-input bg-transparent px-2 text-[13px] outline-none focus:border-ring" aria-label="How Claude Code starts out in the trial" data-testid="trial-agent">
                        <option value="ready">Claude Code ready</option>
                        <option value="signin">Claude Code signed out</option>
                        <option value="missing">Claude Code not installed</option>
                      </select>
                      <UiButton size="sm" :disabled="app.demoSwitching" data-testid="trial-start" @click="setTrial(trialAgent)">{{ app.trial ? 'Start over' : 'Try it' }}</UiButton>
                    </div>
                  </SettingsRow>
                  <SettingsRow v-if="app.demo" label="Start the demo over">
                    <UiButton size="sm" :disabled="app.demoSwitching" data-testid="demo-restart" @click="restartDemo">Start over</UiButton>
                  </SettingsRow>
                  <SettingsRow label="Version" :hint="versionHint">
                    <div class="flex items-center gap-2">
                      <span class="text-[13px] text-muted-foreground tabular-nums" data-testid="app-version">{{ version }} beta</span>
                      <UiButton v-if="app.update?.status === 'ready' && app.update.self" size="sm" variant="primary" data-testid="update-install" @click="installUpdate">Restart to update</UiButton>
                      <UiButton v-else-if="app.update?.status === 'available' && app.update.url" size="sm" variant="primary" data-testid="update-download" @click="openRelease">Download</UiButton>
                      <UiButton v-else size="sm" :disabled="!app.update || ['off', 'checking', 'downloading'].includes(app.update.status)" data-testid="update-check" @click="checkUpdate">Check for updates</UiButton>
                    </div>
                  </SettingsRow>
                  <SettingsRow label="Count this install" :hint="usageHint">
                    <input type="checkbox" class="switch" :checked="usage?.on ?? true" :disabled="!usage" aria-label="Count this install" data-testid="usage-count" @change="setUsage(($event.target as HTMLInputElement).checked)" />
                  </SettingsRow>
                  <SettingsRow label="Report a problem" hint="Drafts a GitHub issue with the version and the end of the log, secrets taken out. You read and edit it before anything is posted.">
                    <UiButton size="sm" data-testid="report-problem" @click="app.report = ''">Report…</UiButton>
                  </SettingsRow>
                  <SettingsRow label="About" hint="Bosun is free software under the AGPL-3.0, and in beta: expect rough edges.">
                    <div class="flex items-center gap-1.5">
                      <UiButton size="sm" variant="ghost" data-testid="about-source" @click="openExternal(SOURCE)">Source</UiButton>
                      <UiButton size="sm" variant="ghost" data-testid="about-privacy" @click="openExternal(`${SOURCE}/blob/main/docs/PRIVACY.md`)">Privacy</UiButton>
                    </div>
                  </SettingsRow>
                  <SettingsRow label="Restart Bosun" :hint="restartAsked ? 'Replies that are running now stop. Their chats stay.' : 'Stops Bosun on this computer and starts it and the app again.'">
                    <UiButton v-if="app.restarting" size="sm" disabled data-testid="restart-all">Restarting…</UiButton>
                    <div v-else-if="restartAsked" class="flex items-center gap-1.5">
                      <UiButton size="sm" variant="ghost" data-testid="restart-cancel" @click="restartAsked = false">Cancel</UiButton>
                      <UiButton size="sm" variant="primary" data-testid="restart-confirm" @click="restartAll">Restart now</UiButton>
                    </div>
                    <UiButton v-else size="sm" data-testid="restart-all" @click="restartAsked = true">Restart</UiButton>
                  </SettingsRow>
                </div>
              </SettingsGroup>
              <SettingsGroup v-else-if="open.id === 'appearance'">
                <div :class="LIST">
                  <SettingsRow label="Theme">
                    <Segmented
                      :model-value="app.theme" label="Theme" :options="(['dark', 'light'] as const).map((t) => ({ value: t, label: t === 'dark' ? 'Dark' : 'Light', attrs: { 'data-theme-choice': t } }))"
                      @update:model-value="setTheme" />
                  </SettingsRow>
                  <SettingsRow label="Agent faces">
                    <Segmented
                      :model-value="faceLook" label="Agent faces" :options="(['classic', 'glass'] as const).map((l) => ({ value: l, label: l === 'classic' ? 'Classic' : 'Glass', attrs: { 'data-face-look': l } }))"
                      @update:model-value="setFaceLook" />
                  </SettingsRow>
                  <SettingsRow label="Still faces" hint="Faces don't blink or move. They still show what an agent is doing.">
                    <input type="checkbox" class="switch" :checked="faceStill" aria-label="Still faces" data-testid="face-still" @change="setFaceStill(($event.target as HTMLInputElement).checked)" />
                  </SettingsRow>
                </div>
                <h4 class="pt-6 pb-2 text-[13px] font-medium">Chat</h4>
                <div :class="LIST" data-testid="chat-look">
                  <SettingsRow label="Text size" :hint="`Messages and the box you type in. ${MOD} with + and ${MOD} with - zoom the whole app.`">
                    <Segmented
                      :model-value="chatLook.text" label="Text size" :options="(Object.keys(TEXT_SIZES) as TextSize[]).map((v) => ({ value: v, label: TEXT_LABELS[v], attrs: { 'data-chat-text': v } }))"
                      @update:model-value="setChatText" />
                  </SettingsRow>
                  <SettingsRow label="Chat width" hint="How wide messages run in a wide window.">
                    <Segmented
                      :model-value="chatLook.width" label="Chat width" :options="(Object.keys(WIDTHS) as ChatWidth[]).map((v) => ({ value: v, label: WIDTH_LABELS[v], attrs: { 'data-chat-width': v } }))"
                      @update:model-value="setChatWidth" />
                  </SettingsRow>
                  <SettingsRow label="Roomy lines" hint="More space between lines of a message.">
                    <input type="checkbox" class="switch" :checked="chatLook.lines === 'relaxed'" aria-label="Roomy lines" data-testid="chat-lines" @change="setChatLines(($event.target as HTMLInputElement).checked ? 'relaxed' : 'normal')" />
                  </SettingsRow>
                </div>
              </SettingsGroup>
              <HostsSettings v-else-if="open.id === 'hosts'" part="hosts" />
              <HostsSettings v-else-if="open.id === 'devices'" part="devices" />
              <VaultSettings v-else-if="open.id === 'vault'" />
              <LibraryPage v-else-if="LIBRARY[open.id]" :kind="LIBRARY[open.id]!" />
              <template v-else-if="open.id === 'engines'">
                <ModelSourcesSettings v-if="engineHost" :host="engineHost" part="local" />
              </template>
              <AgentsSettings v-else />
            </div>
          </div>
        </main>
      </DialogContent>
    </DialogPortal>
  </DialogRoot>
</template>
