<script setup lang="ts">
// The Terminal mode: the live terminals of this chat's workers and run commands, one at a time,
// picked in the panel's top row. It takes the place of the old drawer under the chat.
import { UiButton } from '@bosun/ui'
import { Check, ChevronDown, SquareTerminal } from 'lucide-vue-next'
import { DropdownMenuContent, DropdownMenuItem, DropdownMenuLabel, DropdownMenuPortal, DropdownMenuRoot, DropdownMenuTrigger } from 'reka-ui'
import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { ctl, loadCommands, startCommand, stopCommand } from '../../lib/control'
import { RUNNING, app, selectedBot, selectedHost, selectedProject } from '../../store'
import TermView from '../TermView.vue'

interface Term {
  key: string
  name: string
  kind: 'worker' | 'command'
  termId: string | null
  status: string
  running: boolean
}
const host = selectedHost
const DOT: Record<string, string> = { working: 'bg-success', running: 'bg-success', waiting: 'bg-warning', failed: 'bg-destructive' }

const workers = computed<Term[]>(() =>
  (host.value?.workers ?? [])
    .filter((w) => w.bot_id === selectedBot.value?.id)
    .map((w) => ({ key: w.id, name: w.name, kind: 'worker', termId: w.term_id ?? w.id, status: w.status, running: RUNNING.includes(w.status) })),
)
const commands = computed<Term[]>(() =>
  selectedProject.value ? ctl.commands.map((c) => ({ key: `cmd:${c.name}`, name: c.name, kind: 'command', termId: c.term_id ?? null, status: c.status, running: c.status === 'running' })) : [],
)
const all = computed(() => [...workers.value, ...commands.value])
/** The one asked for, else a running worker, else a running command, else the newest. */
const current = computed(
  () => all.value.find((t) => t.key === app.terminal) ?? workers.value.find((t) => t.running) ?? commands.value.find((t) => t.running) ?? workers.value[workers.value.length - 1] ?? commands.value.find((t) => t.termId) ?? null,
)

// Run commands are read while this mode is open, and every few seconds while one runs.
let timer = 0
onMounted(() => {
  if (selectedProject.value) void loadCommands()
  timer = window.setInterval(() => !document.hidden && selectedProject.value && ctl.commands.some((c) => c.status === 'running') && void loadCommands(), 3000)
})
onBeforeUnmount(() => window.clearInterval(timer))
watch(() => selectedProject.value?.id, () => selectedProject.value && void loadCommands())

/** The worker whose removal was asked for once: the worktree and what is in it go, so it takes a second click. */
const removing = ref('')
watch(() => current.value?.key, () => (removing.value = ''))
function stop(): void {
  const t = current.value
  if (!t || !host.value) return
  if (t.kind === 'worker') void host.value.client.call('worker.stop', { id: t.key })
  else void stopCommand(t.name)
}
function remove(): void {
  const t = current.value
  if (!t || !host.value) return
  if (removing.value !== t.key) return void (removing.value = t.key)
  removing.value = ''
  void host.value.client.call('worker.remove', { id: t.key })
}
const ITEM = 'flex h-8 cursor-default items-center gap-2 rounded-lg px-2.5 outline-none data-[highlighted]:bg-accent'
</script>

<template>
  <Teleport defer to="#panel-head">
    <div class="no-drag flex min-w-0 flex-1 items-center gap-1" data-testid="terminal-head">
      <DropdownMenuRoot v-if="all.length">
        <DropdownMenuTrigger
          class="flex h-7 min-w-0 items-center gap-1.5 rounded-lg px-2 text-[13px] outline-none hover:bg-accent focus-visible:bg-accent data-[state=open]:bg-accent" aria-label="Pick a terminal" data-testid="terminal-pick">
          <i class="size-1.5 shrink-0 rounded-full" :class="DOT[current?.status ?? ''] ?? 'bg-faint-foreground'" />
          <span class="truncate">{{ current?.name ?? 'Terminals' }}</span>
          <ChevronDown :size="13" class="shrink-0 text-muted-foreground" />
        </DropdownMenuTrigger>
        <DropdownMenuPortal>
          <DropdownMenuContent align="start" :side-offset="4" class="no-drag z-50 max-h-80 w-60 overflow-y-auto rounded-xl border border-border bg-popover p-1 text-[13px] outline-none">
            <template v-for="group in [{ label: 'Workers', list: workers }, { label: 'Run', list: commands }]" :key="group.label">
              <template v-if="group.list.length">
                <DropdownMenuLabel class="px-2.5 pt-1.5 pb-1 text-xs text-muted-foreground">{{ group.label }}</DropdownMenuLabel>
                <DropdownMenuItem v-for="t in group.list" :key="t.key" :class="ITEM" :disabled="!t.termId" data-testid="terminal-option" :data-name="t.name" @select="app.terminal = t.key">
                  <i class="size-1.5 shrink-0 rounded-full" :class="DOT[t.status] ?? 'bg-faint-foreground'" />
                  <span class="min-w-0 flex-1 truncate" :class="!t.termId && 'text-faint-foreground'">{{ t.name }}</span>
                  <Check v-if="t.key === current?.key" :size="13" class="shrink-0" />
                </DropdownMenuItem>
              </template>
            </template>
          </DropdownMenuContent>
        </DropdownMenuPortal>
      </DropdownMenuRoot>
      <span class="ml-auto" />
      <template v-if="current">
        <UiButton v-if="current.running" size="xs" variant="ghost" data-testid="worker-stop" @click="stop">Stop</UiButton>
        <UiButton v-else-if="current.kind === 'command'" size="xs" variant="ghost" data-testid="terminal-start" @click="startCommand(current.name)">Start</UiButton>
        <UiButton v-else size="xs" :variant="removing === current.key ? 'destructive' : 'ghost'" data-testid="worker-remove" @click="remove" @blur="removing = ''">{{ removing === current.key ? 'Remove its worktree and branch?' : 'Remove worktree' }}</UiButton>
      </template>
    </div>
  </Teleport>

  <section class="flex min-h-0 flex-1 flex-col bg-card" data-testid="terminal-mode" :data-current="current?.name">
    <div v-if="current?.termId && host" class="min-h-0 flex-1 px-3 pt-2 pb-2">
      <TermView :key="current.termId" :host="host" :term-id="current.termId" />
    </div>
    <div v-else class="grid flex-1 place-items-center px-8 text-center" data-testid="terminal-empty">
      <div class="flex max-w-[280px] flex-col items-center">
        <SquareTerminal :size="26" :stroke-width="1.25" class="text-faint-foreground" />
        <p class="mt-3 text-[13px] text-muted-foreground">
          <template v-if="current">{{ current.name }} has not started yet.</template>
          <template v-else-if="selectedProject">No terminals yet. Workers and run commands show theirs here.</template>
          <template v-else>No terminals yet. Workers {{ selectedBot?.name }} starts show theirs here.</template>
        </p>
      </div>
    </div>
  </section>
</template>
