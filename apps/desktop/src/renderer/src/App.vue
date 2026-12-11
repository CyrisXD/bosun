<script setup lang="ts">
import { BotFace, UiButton } from '@bosun/ui'
import { onBeforeUnmount, onMounted } from 'vue'
import ChatView from './components/ChatView.vue'
import CommandPalette from './components/CommandPalette.vue'
import CreateBotDialog from './components/CreateBotDialog.vue'
import CreateGroupDialog from './components/CreateGroupDialog.vue'
import GroupPanel from './components/GroupPanel.vue'
import NewProjectDialog from './components/NewProjectDialog.vue'
import ProjectOverview from './components/ProjectOverview.vue'
import SettingsPage from './components/SettingsPage.vue'
import SourceControlView from './components/SourceControlView.vue'
import RightPanel from './components/RightPanel.vue'
import ComputersOverlay from './components/ComputersOverlay.vue'
import SettingsDialog from './components/SettingsDialog.vue'
import Sidebar from './components/Sidebar.vue'
import UsageView from './components/UsageView.vue'
import { allBots, app, selectedBot, selectedGroup, selectedProject, togglePanel } from './store'

function onKey(e: KeyboardEvent): void {
  if (!e.metaKey && !e.ctrlKey) return
  const key = e.key.toLowerCase()
  if (key === 'k') app.paletteOpen = !app.paletteOpen
  else if (key === 'f' && (selectedBot.value || selectedGroup.value)) app.findOpen = true
  else if (key === 'n') app.createOpen = true
  else if (key === ',') app.settingsOpen = true
  else if (key === '.') togglePanel()
  else return
  e.preventDefault()
}
onMounted(() => window.addEventListener('keydown', onKey))
onBeforeUnmount(() => window.removeEventListener('keydown', onKey))
</script>

<template>
  <div class="flex h-full" :data-ready="app.ready ? '1' : undefined" data-testid="app">
    <template v-if="app.ready">
      <main v-if="app.error" class="grid flex-1 place-items-center px-10 text-center" data-testid="daemon-error">
        <div>
          <p class="font-medium">Bosun could not start its daemon.</p>
          <p class="selectable mt-1 text-[13px] text-muted-foreground">{{ app.error }}</p>
        </div>
      </main>
      <template v-else-if="allBots.length">
        <Sidebar />
        <main v-if="!selectedBot && !selectedGroup" class="flex-1" />
        <ChatView v-else-if="app.view === 'chat' || selectedGroup" />
        <ProjectOverview v-else-if="selectedProject && app.view === 'overview'" />
        <SourceControlView v-else-if="selectedProject && app.view === 'source'" />
        <SettingsPage v-else />
        <GroupPanel v-if="app.panelOpen && selectedGroup" />
        <RightPanel v-else-if="app.panelOpen && app.view !== 'settings'" />
      </template>
      <main v-else class="drag grid flex-1 place-items-center" data-testid="empty">
        <div class="no-drag flex flex-col items-center">
          <BotFace state="sleeping" :size="96" />
          <p class="mt-6 text-[17px] leading-6 font-medium">No bots yet</p>
          <p class="mt-1 text-muted-foreground">Add a project to get its project manager, or make a bot of your own.</p>
          <div class="mt-5 flex gap-2">
            <UiButton variant="primary" size="lg" data-testid="empty-new-project" @click="app.projectOpen = true">New project</UiButton>
            <UiButton size="lg" data-testid="empty-new-bot" @click="app.createOpen = true">New bot</UiButton>
          </div>
        </div>
      </main>
    </template>
    <CreateBotDialog />
    <NewProjectDialog />
    <CreateGroupDialog />
    <CommandPalette />
    <SettingsDialog />
    <ComputersOverlay />
    <UsageView />
  </div>
</template>
