<script setup lang="ts">
// The Terminal mode: the owner's own shells as tabs ("Shell", "Shell 2", + for another), then
// the live terminals of this chat's workers and run commands behind a picker. One at a time.
// A shell starts in the bot's folder (the project's, or the bot's own); a middle click or its X
// closes it, and `exit` in it does too.
import { keys } from '../../lib/keys'
import { UiButton } from '@bosun/ui'
import { Check, ChevronDown, Plus, SquareTerminal, X } from 'lucide-vue-next'
import { DropdownMenuContent, DropdownMenuItem, DropdownMenuLabel, DropdownMenuPortal, DropdownMenuRoot, DropdownMenuTrigger } from 'reka-ui'
import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { ctl, loadCommands, startCommand, stopCommand } from '../../lib/control'
import { RUNNING, app, selectedBot, selectedHost, selectedProject } from '../../store'
import { closeShell, loadShells, openShell, shells } from '../../lib/shells'
import TermView from '../TermView.vue'

interface Term {
  key: string
  name: string
  kind: 'worker' | 'command' | 'shell'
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
const shellTabs = computed<Term[]>(() =>
  shells.list.map((sh, i) => ({ key: `sh:${sh.id}`, name: i ? `Shell ${i + 1}` : 'Shell', kind: 'shell', termId: sh.term_id, status: 'running', running: true })),
)
const others = computed(() => [...workers.value, ...commands.value])
const all = computed(() => [...shellTabs.value, ...others.value])
/** The one asked for, else a running worker, else a running command, else a shell, else the newest. */
const current = computed(
  () =>
    all.value.find((t) => t.key === app.terminal) ??
    workers.value.find((t) => t.running) ??
    commands.value.find((t) => t.running) ??
    shellTabs.value[0] ??
    workers.value[workers.value.length - 1] ??
    commands.value.find((t) => t.termId) ??
    null,
)
/** The picker's own label: the worker or command on screen, else what it holds. */
const pickLabel = computed(() => (current.value && current.value.kind !== 'shell' ? current.value.name : workers.value.length ? 'Workers' : 'Run'))
const shellOf = (key: string) => shells.list.find((s) => `sh:${s.id}` === key)
/** The folder a new shell opens in, as the owner would say it. */
const where = computed(() => selectedProject.value?.name ?? `${selectedBot.value?.name ?? 'the agent'}'s folder`)
function close(t: Term): void {
  const sh = shellOf(t.key)
  if (!sh) return
  if (app.terminal === t.key) {
    const i = shellTabs.value.findIndex((x) => x.key === t.key)
    app.terminal = shellTabs.value[i + 1]?.key ?? shellTabs.value[i - 1]?.key ?? ''
  }
  void closeShell(sh.id)
}
/** A middle click closes a tab, as in a browser. */
function aux(e: MouseEvent, t: Term): void {
  if (e.button !== 1) return
  e.preventDefault()
  close(t)
}

// Run commands are read while this mode is open, and every few seconds while one runs.
let timer = 0
onMounted(() => {
  void loadShells()
  if (selectedProject.value) void loadCommands()
  timer = window.setInterval(() => !document.hidden && selectedProject.value && ctl.commands.some((c) => c.status === 'running') && void loadCommands(), 3000)
})
onBeforeUnmount(() => window.clearInterval(timer))
watch(() => selectedProject.value?.id, () => selectedProject.value && void loadCommands())

/** The worker whose removal was asked for once: the worktree and what is in it go, so it takes a second click. */
const removing = ref('')
watch(() => current.value?.key, () => (removing.value = ''))
function stopIt(): void {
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
    <div class="no-drag -ml-1 flex h-full min-w-0 flex-1 items-center gap-1" data-testid="terminal-head">
      <div class="flex h-full min-w-0 flex-1 items-center gap-0.5 overflow-x-auto [scrollbar-width:none] [&::-webkit-scrollbar]:hidden" role="tablist" aria-label="Terminals" data-testid="terminal-tabs">
        <div
          v-for="t in shellTabs" :key="t.key" role="tab" :aria-selected="t.key === current?.key" :title="shellOf(t.key)?.cwd"
          class="group flex h-7 shrink-0 items-center rounded-lg text-[13px]" :class="t.key === current?.key ? 'bg-accent text-foreground' : 'text-muted-foreground hover:bg-secondary hover:text-foreground'"
          data-testid="shell-tab" :data-name="t.name" @mousedown="$event.button === 1 && $event.preventDefault()" @auxclick="aux($event, t)">
          <button type="button" class="flex h-full items-center gap-1.5 pl-2.5 group-hover:pr-0" :class="t.key === current?.key ? 'pr-0' : 'pr-2.5'" @click="app.terminal = t.key">
            <SquareTerminal :size="13" :stroke-width="1.75" class="shrink-0" />
            <span>{{ t.name }}</span>
          </button>
          <button type="button" class="size-6 shrink-0 place-items-center rounded-md text-muted-foreground hover:text-foreground group-hover:grid focus-visible:grid" :class="t.key === current?.key ? 'grid' : 'hidden'" :aria-label="`Close ${t.name}`" data-testid="shell-tab-close" @click="close(t)">
            <X :size="12" />
          </button>
        </div>
        <button
          type="button" class="grid size-7 shrink-0 place-items-center rounded-md text-muted-foreground hover:bg-secondary hover:text-foreground focus-visible:bg-accent focus-visible:outline-none"
          :aria-label="`Open a shell in ${where}`" :title="`New shell in ${where} (${keys('⌘')}\`)`" data-testid="shell-new" @click="openShell">
          <Plus :size="15" :stroke-width="1.75" />
        </button>
        <span v-if="others.length" class="mx-1 h-4 w-px shrink-0 bg-border" aria-hidden="true" />
        <DropdownMenuRoot v-if="others.length">
          <DropdownMenuTrigger
            class="flex h-7 min-w-0 shrink-0 items-center gap-1.5 rounded-lg px-2 text-[13px] outline-none hover:bg-secondary focus-visible:bg-accent data-[state=open]:bg-accent"
            :class="current && current.kind !== 'shell' ? 'bg-accent text-foreground' : 'text-muted-foreground'" aria-label="Pick a worker or run command" data-testid="terminal-pick">
            <i v-if="current && current.kind !== 'shell'" class="size-1.5 shrink-0 rounded-full" :class="DOT[current.status] ?? 'bg-faint-foreground'" />
            <span class="max-w-[140px] truncate">{{ pickLabel }}</span>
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
      </div>
      <template v-if="current && current.kind !== 'shell'">
        <UiButton v-if="current.running" size="xs" variant="ghost" data-testid="worker-stop" @click="stopIt">Stop</UiButton>
        <UiButton v-else-if="current.kind === 'command'" size="xs" variant="ghost" data-testid="terminal-start" @click="startCommand(current.name)">Start</UiButton>
        <UiButton v-else size="xs" :variant="removing === current.key ? 'destructive' : 'ghost'" data-testid="worker-remove" @click="remove" @blur="removing = ''">{{ removing === current.key ? 'Remove its worktree and branch?' : 'Remove worktree' }}</UiButton>
      </template>
    </div>
  </Teleport>

  <section class="flex min-h-0 flex-1 flex-col bg-card" data-testid="terminal-mode" :data-current="current?.name" :data-kind="current?.kind">
    <p v-if="shells.error" class="selectable shrink-0 border-b border-border px-3 py-2 text-[13px] text-destructive" data-testid="shell-error">{{ shells.error }}</p>
    <div v-if="current?.termId && host" class="min-h-0 flex-1 px-3 pt-2 pb-2">
      <TermView :key="current.termId" :host="host" :term-id="current.termId" :autofocus="current.kind === 'shell'" />
    </div>
    <div v-else class="grid flex-1 place-items-center px-8 text-center" data-testid="terminal-empty">
      <div class="flex max-w-[280px] flex-col items-center">
        <SquareTerminal :size="26" :stroke-width="1.25" class="text-faint-foreground" />
        <p class="mt-3 text-[13px] text-muted-foreground">
          <template v-if="current">{{ current.name }} has not started yet.</template>
          <template v-else>A shell opens in {{ where }}, for anything you want to run yourself.</template>
        </p>
        <UiButton v-if="!current" class="mt-4" size="sm" variant="outline" data-testid="shell-open" @click="openShell">Open a shell</UiButton>
        <p v-if="!current && selectedProject" class="mt-4 text-xs text-faint-foreground">Workers and run commands show their terminals here too.</p>
      </div>
    </div>
  </section>
</template>
