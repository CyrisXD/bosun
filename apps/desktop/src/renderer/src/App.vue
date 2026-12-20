<script setup lang="ts">
import { BotFace, ImageViewer, UiButton, setImageActions } from '@bosun/ui'
import { onBeforeUnmount, onMounted, ref } from 'vue'
import ChatView from './components/ChatView.vue'
import ClearChatDialog from './components/ClearChatDialog.vue'
import CommandPalette from './components/CommandPalette.vue'
import CreateBotDialog from './components/CreateBotDialog.vue'
import CreateGroupDialog from './components/CreateGroupDialog.vue'
import FirstRun from './components/FirstRun.vue'
import GroupPanel from './components/GroupPanel.vue'
import NewProjectDialog from './components/NewProjectDialog.vue'
import PaneLayer from './components/PaneLayer.vue'
import RightPanel from './components/RightPanel.vue'
import ComputersOverlay from './components/ComputersOverlay.vue'
import ReportDialog from './components/ReportDialog.vue'
import SettingsDialog from './components/SettingsDialog.vue'
import SettingsSheet from './components/settings/SettingsSheet.vue'
import Sidebar from './components/Sidebar.vue'
import UsageView from './components/UsageView.vue'
import { openShell } from './lib/shells'
import { MAIN_BOT, allBots, app, modes, restartAll, selectedBot, selectedGroup, setDemo, setTrial, setView, startMain, toggleExpanded, togglePanel, toggleRail } from './store'
import ChatStrip from './components/panel/ChatStrip.vue'
import { sheet } from './lib/sheet'

// The picture viewer's Save and Open: the bytes go to the main process, which writes them.
async function pictureBytes(url: string): Promise<ArrayBuffer> {
  return await (await fetch(url)).arrayBuffer()
}
setImageActions({
  save: async (p) => {
    const path = await window.bosunShell.saveImage(p.alt || 'picture', await pictureBytes(p.url))
    return path ? 'Saved to Downloads' : null
  },
  open: async (p) => window.bosunShell.openImage(p.alt || 'picture', await pictureBytes(p.url)),
})

/** `pnpm dev:fresh`: the whole run is a trial, so there is nothing to leave to. */
const fresh = !!window.bosunShell.fresh

// First run: the main bot is one way in. It is made when asked for.
const mainWrong = ref('')
const mainBusy = ref(false)
async function beginWithMain(): Promise<void> {
  const host = app.hosts.find((h) => h.state === 'open')
  if (!host || mainBusy.value) return
  mainBusy.value = true
  mainWrong.value = (await startMain(host.key)) ?? ''
  mainBusy.value = false
}

function onKey(e: KeyboardEvent): void {
  // Something on the page took the key already (the Files editor's own find, a field's own keys).
  if ((!e.metaKey && !e.ctrlKey) || e.defaultPrevented) return
  const key = e.key.toLowerCase()
  const at = e.target instanceof Element ? e.target : null
  // Settings, a sheet, a dialog, the palette or (while typing in it) the chat's find bar has the
  // keys: the panel's would act behind it.
  const covered =
    app.settingsOpen || app.paletteOpen || !!sheet.spec || app.createOpen || app.projectOpen || app.groupOpen || (app.findOpen && !!at?.closest('[data-testid="find-bar"]'))
  const panelKey = key === '>' || key === '.' || (/^[1-7]$/.test(e.key) && !e.altKey)
  if (covered && panelKey) return
  if (key === 'k') app.paletteOpen = !app.paletteOpen
  else if (key === 'f') {
    // In the Files editor ⌘F is CodeMirror's own find; in the Overview it filters the folds.
    if (covered || at?.closest('.cm-editor')) return
    if (at?.closest('[data-testid="panel-overview"], [data-testid="panel-filter"]')) app.panelFilter = app.panelFilter ?? ''
    else if (selectedBot.value || selectedGroup.value) app.findOpen = true
    else return
  } else if (key === 'n') app.createOpen = true
  else if (key === ',') app.settingsOpen = true
  // ⌘⇧S: the sections rail beside the bot list.
  else if (key === 's' && e.shiftKey && !e.altKey) toggleRail()
  // ⌘⇧. (the key reads ">" with Shift held): the panel takes the whole window, or gives it back.
  else if (key === '>' || (key === '.' && e.shiftKey)) toggleExpanded()
  else if (key === '.') togglePanel()
  // ⌘`: a shell in the folder the bot on screen works in. By code too: on some layouts the key
  // reads otherwise. The app menu's accelerator is the main way; this is the fallback.
  else if ((e.key === '`' || e.code === 'Backquote') && !covered) shellKey()
  // ⌘1 to ⌘6: the panel's modes, in the order their icons sit.
  else if (/^[1-7]$/.test(e.key) && !e.shiftKey && !e.altKey && modes.value[Number(e.key) - 1]) setView(modes.value[Number(e.key) - 1]!)
  else return
  e.preventDefault()
}
/** ⌘`, from the page or from the app menu: whichever comes first opens one shell. */
let shellAt = 0
function shellKey(): void {
  const covered = app.settingsOpen || app.paletteOpen || !!sheet.spec || app.createOpen || app.projectOpen || app.groupOpen
  if (covered || !selectedBot.value || Date.now() - shellAt < 400) return
  shellAt = Date.now()
  void openShell()
}
let stopMenuShell: (() => void) | undefined
onMounted(() => {
  window.addEventListener('keydown', onKey)
  stopMenuShell = window.bosunShell.onOpenShell?.(shellKey)
})
onBeforeUnmount(() => {
  window.removeEventListener('keydown', onKey)
  stopMenuShell?.()
})
</script>

<template>
  <div class="flex h-full flex-col" :data-ready="app.ready ? '1' : undefined" data-testid="app">
    <!-- A trial says so on every screen, with the way out. -->
    <div v-if="app.trial && app.ready" class="flex min-h-9 shrink-0 flex-wrap items-center justify-center gap-x-3 gap-y-1 border-b border-border bg-accent px-4 py-1 text-[13px]" data-testid="trial-bar" :data-agent="app.trial">
      <span class="text-muted-foreground">Trying the first run: a fresh Bosun with a stand-in for Claude Code. Nothing here touches your own setup.</span>
      <template v-if="!fresh">
        <UiButton size="xs" variant="ghost" :disabled="app.demoSwitching" data-testid="trial-again" @click="setTrial(app.trial)">Start over</UiButton>
        <UiButton size="xs" :disabled="app.demoSwitching" data-testid="trial-leave" @click="setTrial('')">Leave the trial</UiButton>
      </template>
    </div>
    <div class="flex min-h-0 flex-1">
    <template v-if="app.ready">
      <main v-if="app.error" class="grid flex-1 place-items-center px-10 text-center" data-testid="daemon-error">
        <div>
          <p class="font-medium">Bosun could not start its daemon.</p>
          <p class="selectable mt-1 text-[13px] text-muted-foreground">{{ app.error }}</p>
          <UiButton v-if="app.trial && !fresh" class="mt-4" size="sm" data-testid="trial-leave" @click="setTrial('')">Leave the trial</UiButton>
          <UiButton v-else-if="app.demo" class="mt-4" size="sm" data-testid="demo-leave" @click="setDemo(false)">Leave demo mode</UiButton>
          <UiButton v-else class="mt-4" size="sm" :disabled="app.restarting" data-testid="daemon-restart" @click="restartAll">Restart Bosun</UiButton>
          <p class="mt-3"><button type="button" class="no-drag text-[13px] text-muted-foreground hover:text-foreground" data-testid="daemon-report" @click="app.report = `Bosun could not start its daemon. ${app.error}`">Report this</button></p>
        </div>
      </main>
      <template v-else-if="allBots.length">
        <Sidebar />
        <!-- The chat is always the middle. Everything else about what is open is a tab of the right panel. -->
        <main v-if="!selectedBot && !selectedGroup" class="flex-1" />
        <ChatView v-else v-show="!app.panelExpanded || !app.panelOpen" />
        <ChatStrip v-if="app.panelExpanded && app.panelOpen && (selectedBot || selectedGroup)" />
        <GroupPanel v-if="app.panelOpen && selectedGroup" />
        <RightPanel v-else-if="app.panelOpen && selectedBot" />
      </template>
      <FirstRun v-else-if="!app.firstRunDone" />
      <main v-else class="drag grid flex-1 place-items-center" data-testid="empty">
        <div class="no-drag flex flex-col items-center">
          <BotFace state="sleeping" :size="96" />
          <p class="mt-6 text-[17px] leading-6 font-medium">No agents yet</p>
          <p class="mt-1 max-w-[440px] text-center text-muted-foreground">An agent is a chat with an assistant that does the work itself. Add a project (a folder with your code) to get its project manager, or make an agent of your own.</p>
          <div class="mt-5 flex gap-2">
            <UiButton variant="primary" size="lg" data-testid="empty-new-project" @click="app.projectOpen = true">New project</UiButton>
            <UiButton size="lg" data-testid="empty-new-bot" @click="app.createOpen = true">New agent</UiButton>
          </div>
          <p class="mt-6 text-[13px] text-muted-foreground">Or let the main agent set things up for you.</p>
          <UiButton class="mt-2" variant="outline" :disabled="mainBusy" data-testid="empty-main" @click="beginWithMain">Start with {{ MAIN_BOT.name }}</UiButton>
          <p v-if="mainWrong" class="mt-1 text-[13px] text-warning" data-testid="empty-main-error">{{ mainWrong }}</p>
          <button type="button" class="mt-6 text-[13px] text-muted-foreground hover:text-foreground" data-testid="empty-guide" @click="app.firstRunDone = false">Show the setup steps</button>
        </div>
      </main>
    </template>
    </div>
    <PaneLayer />
    <ImageViewer />
    <CreateBotDialog />
    <NewProjectDialog />
    <CreateGroupDialog />
    <CommandPalette />
    <ClearChatDialog />
    <SettingsDialog />
    <ReportDialog />
    <SettingsSheet />
    <ComputersOverlay />
    <UsageView />
  </div>
</template>
