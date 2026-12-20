<script setup lang="ts">
import { keys } from '../lib/keys'
import { computed, nextTick, ref, watch } from 'vue'
import { allBots, app, canClear, modes, requestClear, selectBot, selectGroup, setTheme, setView, togglePanel } from '../store'
import ModalShell from './ModalShell.vue'

interface Command {
  label: string
  hint?: string
  run: () => void
}

const query = ref('')
const index = ref(0)
const input = ref<HTMLInputElement>()

const commands = computed<Command[]>(() => [
  ...allBots.value.map(({ host, bot }) => ({ label: bot.name, hint: host.info?.tag, run: () => void selectBot(host.key, bot.id) })),
  ...app.hosts.flatMap((host) => host.groups.map((g) => ({ label: g.name, hint: 'Group', run: () => void selectGroup(host.key, g.id) }))),
  { label: 'New project', run: () => (app.projectOpen = true) },
  { label: 'New agent', run: () => (app.createOpen = true) },
  ...(allBots.value.length > 1 ? [{ label: 'New group', run: () => (app.groupOpen = true) }] : []),
  { label: 'Find in chat', hint: keys('⌘F'), run: () => (app.findOpen = true) },
  ...(canClear.value ? [{ label: 'Clear chat', hint: 'Save what matters to memory', run: requestClear }] : []),
  { label: app.panelOpen ? 'Hide panel' : 'Show panel', run: togglePanel },
  { label: 'Terminals', run: () => setView('terminal') },
  { label: app.theme === 'dark' ? 'Use light theme' : 'Use dark theme', run: () => setTheme(app.theme === 'dark' ? 'light' : 'dark') },
  { label: 'Computers', hint: 'Live screens', run: () => (app.computers = {}) },
  { label: 'Usage', hint: 'Cost and budgets', run: () => (app.usageOpen = true) },
  ...(modes.value.includes('device') ? [{ label: 'Simulator', hint: 'iOS and Android, in the panel', run: () => setView('device') }] : []),
  { label: 'Settings', hint: keys('⌘,'), run: () => (app.settingsOpen = true) },
])
const shown = computed(() => {
  const q = query.value.trim().toLowerCase()
  return q ? commands.value.filter((c) => c.label.toLowerCase().includes(q)) : commands.value
})

watch(
  () => app.paletteOpen,
  async (open) => {
    if (!open) return
    query.value = ''
    index.value = 0
    await nextTick()
    setTimeout(() => input.value?.focus(), 30)
  },
)
watch(query, () => (index.value = 0))

function run(c: Command | undefined): void {
  if (!c) return
  app.paletteOpen = false
  c.run()
}

function onKey(e: KeyboardEvent): void {
  const n = shown.value.length
  if (e.key === 'ArrowDown') index.value = (index.value + 1) % Math.max(1, n)
  else if (e.key === 'ArrowUp') index.value = (index.value - 1 + n) % Math.max(1, n)
  else if (e.key === 'Enter') run(shown.value[index.value])
  else return
  e.preventDefault()
}
</script>

<template>
  <ModalShell v-model:open="app.paletteOpen" title="Command palette" width="520px" top="14%">
    <div data-testid="palette">
      <input
        ref="input" v-model="query" placeholder="Jump to an agent or run a command" aria-label="Command"
        class="selectable h-12 w-full border-b border-border bg-transparent px-4 text-[15px] outline-none placeholder:text-faint-foreground" @keydown="onKey" />
      <ul class="scroll max-h-[320px] p-1.5" role="listbox">
        <li
          v-for="(c, i) in shown" :key="c.label + i" role="option" :aria-selected="i === index"
          class="flex h-9 items-center rounded-lg px-3" :class="i === index && 'bg-accent'" @mousemove="index = i" @click="run(c)">
          <span class="truncate">{{ c.label }}</span>
          <span v-if="c.hint" class="ml-auto text-xs text-faint-foreground">{{ c.hint }}</span>
        </li>
        <li v-if="!shown.length" class="px-3 py-2 text-[13px] text-muted-foreground">Nothing matches.</li>
      </ul>
    </div>
  </ModalShell>
</template>
