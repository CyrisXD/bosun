<script setup lang="ts">
// The right panel of a bot or project: one mode at a time, picked by the icons in the chat
// header. Overview is the bot and its settings as folds; Browser, Files, Source control,
// Terminal, Computer and Simulator each fill the panel. A mode that means nothing for this chat has no icon.
import { defineAsyncComponent, onBeforeUnmount, onMounted, watch } from 'vue'
import { mode, refreshGit, selectedBot, selectedHost, selectedProject } from '../store'
import BrowserTab from './BrowserTab.vue'
import ComputerView from './ComputerView.vue'
import SourceControlView from './SourceControlView.vue'
import OverviewMode from './panel/OverviewMode.vue'
import PanelShell from './panel/PanelShell.vue'
import DeviceMode from './panel/DeviceMode.vue'
import TerminalMode from './panel/TerminalMode.vue'
// Heard from the start, so a file a bot changes marks the Files icon before Files is first opened.
import '../lib/files'
// Heard from the start too, so an agent using a device brings its Simulator mode up.
import '../lib/sims'

// The editor is a chunk of its own, loaded the first time Files opens.
const FilesMode = defineAsyncComponent(() => import('./files/FilesMode.vue'))

const bot = selectedBot
const host = selectedHost
const project = selectedProject

// ---- the repo's state: read when a project comes on screen, then every few seconds ----
function readGit(): void {
  if (host.value && project.value && !document.hidden) void refreshGit(host.value, project.value.id)
}
let timer = 0
onMounted(() => {
  timer = window.setInterval(readGit, 5000)
  window.addEventListener('focus', readGit)
})
onBeforeUnmount(() => {
  window.clearInterval(timer)
  window.removeEventListener('focus', readGit)
})
watch([() => project.value?.id, () => host.value?.workers, mode], readGit, { immediate: true })
</script>

<template>
  <PanelShell v-if="bot && host" :label="project ? 'Project panel' : 'Agent panel'">
    <OverviewMode v-if="mode === 'overview'" />
    <BrowserTab v-else-if="mode === 'browser'" />
    <FilesMode v-else-if="mode === 'files'" />
    <SourceControlView v-else-if="mode === 'source'" />
    <TerminalMode v-else-if="mode === 'terminal'" />
    <ComputerView v-else-if="mode === 'computer'" :host="host" :bot-id="bot.id" />
    <DeviceMode v-else-if="mode === 'device'" />
  </PanelShell>
</template>
