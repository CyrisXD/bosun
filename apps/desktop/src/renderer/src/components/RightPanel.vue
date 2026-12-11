<script setup lang="ts">
// The bot panel: its face, what it tracks, its routines and its settings.
import type { ApprovalMode, Item, ItemStatus } from '@bosun/client'
import { BotFace, UiButton, faceForStatus } from '@bosun/ui'
import { Check, ChevronRight } from 'lucide-vue-next'
import { computed, ref, watch } from 'vue'
import { app, selectedBot, selectedHost } from '../store'
import ComputerView from './ComputerView.vue'
import RoutineList from './RoutineList.vue'

const bot = selectedBot
const host = selectedHost

const GROUPS: { status: ItemStatus; label: string }[] = [
  { status: 'needs_you', label: 'Needs you' },
  { status: 'in_progress', label: 'In progress' },
  { status: 'waiting', label: 'Waiting' },
]
const items = computed(() => (host.value?.items ?? []).filter((i) => i.bot_id === bot.value?.id))
const groups = computed(() =>
  GROUPS.map((g) => ({ ...g, items: items.value.filter((i) => i.status === g.status) })).filter((g) => g.items.length),
)
const doneCount = computed(() => items.value.filter((i) => i.status === 'done').length)
const openItem = ref('')

function finish(item: Item): void {
  void host.value?.client.call('item.set', { id: item.id, status: 'done' })
}

// ---- settings ----
const settingsOpen = ref(false)
const instructions = ref('')
const model = ref('')
const confirmDelete = ref(false)
watch(
  () => bot.value?.id,
  () => {
    instructions.value = bot.value?.instructions ?? ''
    model.value = bot.value?.model ?? ''
    confirmDelete.value = false
    openItem.value = ''
  },
  { immediate: true },
)

const MODES: { value: ApprovalMode; label: string }[] = [
  { value: 'ask', label: 'Ask' },
  { value: 'auto', label: 'Auto' },
  { value: 'never', label: 'Never ask' },
]
const accounts = computed(() => (host.value?.accounts ?? []).filter((a) => a.harness === bot.value?.harness))

function update(patch: Record<string, string>): void {
  if (!bot.value) return
  void host.value?.client.call('bot.update', { id: bot.value.id, ...patch })
}

const remotePath = ref('')
async function addProject(): Promise<void> {
  // A folder on another machine can't be picked with this Mac's dialog: the owner types its path.
  const path = host.value?.local ? await window.bosunShell.pickFolder() : remotePath.value.trim()
  if (!path || !host.value) return
  remotePath.value = ''
  const project = await host.value.client.call('project.add', { path })
  update({ project_id: project.id })
}

async function remove(): Promise<void> {
  if (!bot.value || !host.value) return
  if (!confirmDelete.value) {
    confirmDelete.value = true
    return
  }
  await host.value.client.call('bot.delete', { id: bot.value.id })
  app.sel = null
}
</script>

<template>
  <aside v-if="bot && host" class="scroll flex w-[300px] shrink-0 flex-col border-l border-border bg-sidebar" data-testid="panel" aria-label="Bot panel">
    <div class="drag h-11 shrink-0" />
    <div class="flex flex-col items-center px-5 pb-5">
      <BotFace :state="faceForStatus(bot.status)" :color="bot.colour" :size="72" />
      <div class="mt-3 font-medium">{{ bot.name }}</div>
      <div class="text-[13px] text-muted-foreground">{{ host.info?.name ?? host.key }}</div>
    </div>

    <section class="px-3 pb-4" data-testid="items">
      <h2 class="px-2 pb-1 text-xs text-faint-foreground">Items</h2>
      <p v-if="!groups.length" class="px-2 text-[13px] text-muted-foreground">Nothing tracked.</p>
      <div v-for="g in groups" :key="g.status" class="pb-2" :data-group="g.status">
        <div class="flex h-6 items-center gap-1.5 px-2 text-[13px] text-muted-foreground">
          <i v-if="g.status === 'needs_you'" class="size-1.5 rounded-full bg-warning" />
          {{ g.label }}
        </div>
        <div v-for="i in g.items" :key="i.id" class="group rounded-lg hover:bg-secondary" data-testid="item">
          <div class="flex min-h-8 items-center gap-1 px-2">
            <button type="button" class="min-w-0 flex-1 truncate py-1.5 text-left" @click="openItem = openItem === i.id ? '' : i.id">{{ i.title }}</button>
            <button type="button" class="grid size-6 shrink-0 place-items-center rounded-md text-muted-foreground opacity-0 group-hover:opacity-100 hover:bg-accent hover:text-foreground focus-visible:opacity-100" aria-label="Mark done" @click="finish(i)">
              <Check :size="14" />
            </button>
          </div>
          <div v-if="openItem === i.id && (i.body || i.comments.length)" class="selectable px-2 pb-2 text-[13px] leading-[18px] text-muted-foreground">
            <p v-if="i.body" class="whitespace-pre-wrap">{{ i.body }}</p>
            <p v-for="(c, n) in i.comments" :key="n" class="mt-1 whitespace-pre-wrap">{{ c.text }}</p>
          </div>
        </div>
      </div>
      <p v-if="doneCount" class="px-2 text-xs text-faint-foreground" data-testid="items-done">{{ doneCount }} done</p>
    </section>

    <RoutineList :host="host" :bot-id="bot.id" :class="bot.kind === 'automation' && 'order-first'" />

    <ComputerView v-if="bot.kind === 'automation'" :host="host" :bot-id="bot.id" />

    <slot />

    <section class="mt-auto px-3 pb-3">
      <button type="button" class="flex h-8 w-full items-center gap-1 rounded-lg px-2 text-[13px] text-muted-foreground hover:bg-secondary" :aria-expanded="settingsOpen" data-testid="bot-settings-toggle" @click="settingsOpen = !settingsOpen">
        <ChevronRight :size="14" class="transition-transform duration-150" :class="settingsOpen && 'rotate-90'" />
        Bot settings
      </button>
      <div v-if="settingsOpen" class="flex flex-col gap-3 px-2 pt-2" data-testid="bot-settings">
        <label class="flex flex-col gap-1 text-[13px] text-muted-foreground">
          Instructions
          <textarea
            v-model="instructions" rows="4" data-testid="bot-instructions"
            class="selectable scroll resize-none rounded-lg border border-input bg-transparent px-2.5 py-1.5 text-sm text-foreground outline-none focus:border-ring"
            @change="update({ instructions })" />
        </label>
        <label class="flex h-8 items-center text-[13px] text-muted-foreground">
          Agent
          <select class="ml-auto h-7 w-[150px] rounded-lg border border-input bg-transparent px-1.5 text-foreground outline-none" :value="bot.harness" data-testid="bot-harness" @change="update({ harness: ($event.target as HTMLSelectElement).value })">
            <option v-for="h in host.harnesses" :key="h" :value="h">{{ h }}</option>
          </select>
        </label>
        <label class="flex h-8 items-center text-[13px] text-muted-foreground">
          Model
          <input v-model="model" placeholder="Default" class="selectable ml-auto h-7 w-[150px] rounded-lg border border-input bg-transparent px-2 text-foreground outline-none placeholder:text-faint-foreground focus:border-ring" @change="update({ model })" />
        </label>
        <label v-if="accounts.length" class="flex h-8 items-center text-[13px] text-muted-foreground">
          Account
          <select class="ml-auto h-7 w-[150px] rounded-lg border border-input bg-transparent px-1.5 text-foreground outline-none" :value="bot.account ?? ''" @change="update({ account: ($event.target as HTMLSelectElement).value })">
            <option value="">Default</option>
            <option v-for="a in accounts" :key="a.id" :value="a.id">{{ a.name }}</option>
          </select>
        </label>
        <div class="flex h-8 items-center text-[13px] text-muted-foreground">
          Project
          <select v-if="host.projects.length" class="ml-auto h-7 w-[150px] rounded-lg border border-input bg-transparent px-1.5 text-foreground outline-none" :value="bot.project_id ?? ''" data-testid="bot-project" @change="update({ project_id: ($event.target as HTMLSelectElement).value })">
            <option value="">None</option>
            <option v-for="p in host.projects" :key="p.id" :value="p.id">{{ p.name }}</option>
          </select>
          <UiButton v-else-if="host.local" class="ml-auto" size="sm" @click="addProject">Choose folder</UiButton>
          <input v-else v-model="remotePath" class="selectable ml-auto h-7 w-[150px] rounded-lg border border-input bg-transparent px-1.5 text-foreground outline-none placeholder:text-faint-foreground" :placeholder="`Folder on ${host.info?.name ?? 'the host'}`" aria-label="Project folder on the host" data-testid="bot-project-path" @keydown.enter="addProject" />
        </div>
        <div class="flex h-8 items-center text-[13px] text-muted-foreground">
          Approvals
          <div class="ml-auto flex rounded-lg bg-secondary p-0.5" role="radiogroup" aria-label="Approvals">
            <button
              v-for="m in MODES" :key="m.value" type="button" role="radio" :aria-checked="bot.approval_mode === m.value" :data-mode="m.value"
              class="h-6 rounded-md px-2 text-xs" :class="bot.approval_mode === m.value ? 'bg-popover text-foreground' : 'text-muted-foreground'" @click="update({ approval_mode: m.value })">
              {{ m.label }}
            </button>
          </div>
        </div>
        <UiButton variant="destructive" size="sm" class="self-start" data-testid="bot-delete" @click="remove">{{ confirmDelete ? 'Delete this bot and its chat' : 'Delete bot' }}</UiButton>
      </div>
    </section>
  </aside>
</template>
