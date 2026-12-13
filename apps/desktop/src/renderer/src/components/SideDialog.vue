<script lang="ts">
import type { SideFolder, SideSection } from '@bosun/client'

/** What the dialog is asked to do with the bot list: make, rename or delete a section or folder. */
export type SideAsk =
  | { mode: 'new-section'; host: string; after?: string; firstRow?: string }
  | { mode: 'new-folder'; host: string; section: string; firstRow?: string }
  | { mode: 'rename-section'; host: string; section: SideSection }
  | { mode: 'rename-folder'; host: string; folder: SideFolder }
  | { mode: 'delete-section'; host: string; section: SideSection; folders: number; rows: number; groups: number }
  | { mode: 'delete-folder'; host: string; folder: SideFolder; rows: number }
</script>

<script setup lang="ts">
// New, rename and delete for sections and folders of the bot list. They are kept on the host, so
// every app and phone on it shows the same list.
import { UiButton } from '@bosun/ui'
import { computed, nextTick, ref, watch } from 'vue'
import { NAME_MAX, newId, addFolder, addSection, folderNameError, moveRow, removeFolder, removeSection, renameFolder, renameSection, sectionNameError } from '../lib/side'
import { app, editSide } from '../store'
import ModalShell from './ModalShell.vue'

const ask = defineModel<SideAsk | null>('ask', { required: true })
const name = ref('')
const tried = ref(false)
const into = ref('')
const input = ref<HTMLInputElement | null>(null)

const layout = computed(() => app.hosts.find((h) => h.key === ask.value?.host)?.side ?? null)
const what = computed(() => (ask.value?.mode.endsWith('section') ? 'section' : 'folder'))
/** Where a deleted section's contents can go: every other section, the one above first. */
const targets = computed(() => {
  const a = ask.value
  if (a?.mode !== 'delete-section' || !layout.value) return []
  const all = layout.value.sections
  const at = all.findIndex((s) => s.id === a.section.id)
  const above = all[at - 1] ?? all[at + 1]
  return [...(above ? [above] : []), ...all.filter((s) => s.id !== a.section.id && s !== above)]
})

watch(ask, async (a) => {
  if (!a) return
  name.value = a.mode === 'rename-section' ? a.section.name : a.mode === 'rename-folder' ? a.folder.name : ''
  tried.value = false
  into.value = targets.value[0]?.id ?? ''
  await nextTick()
  input.value?.select()
})

const error = computed(() => {
  const a = ask.value
  const l = layout.value
  if (!a || !l) return ''
  if (a.mode === 'new-section' || a.mode === 'rename-section') return sectionNameError(l, name.value, a.mode === 'rename-section' ? a.section.id : undefined)
  if (a.mode === 'new-folder') return folderNameError(l, a.section, name.value)
  if (a.mode === 'rename-folder') return folderNameError(l, a.folder.section, name.value, a.folder.id)
  return ''
})
const title = computed(() => {
  const m = ask.value?.mode ?? 'new-folder'
  const verb = m.startsWith('new') ? 'New' : m.startsWith('rename') ? 'Rename' : 'Delete'
  return `${verb} ${what.value}`
})
const KIND_NAMES: Record<string, string> = { project: 'projects', bot: 'bots', automation: 'automations', group: 'groups' }
const count = (n: number, one: string): string => (n ? `${n} ${one}${n === 1 ? '' : 's'}` : '')
/** "1 folder, 3 bots and 1 group" (projects count as bots). */
function contents(folders: number, rows: number, groups: number): string {
  const parts = [count(folders, 'folder'), count(rows - groups, 'bot'), count(groups, 'group')].filter(Boolean)
  return parts.length > 1 ? `${parts.slice(0, -1).join(', ')} and ${parts.at(-1)}` : (parts[0] ?? '')
}

function submit(): void {
  const a = ask.value
  if (!a) return
  if (a.mode !== 'delete-section' && a.mode !== 'delete-folder') {
    tried.value = true
    if (error.value) return
  }
  // Read now: the change may run later, behind others, and again if someone else saved first.
  const n = name.value
  const target = into.value
  const id = newId(a.mode === 'new-section' ? 's' : 'f')
  void editSide(a.host, (l) => {
    if (a.mode === 'new-section') {
      const s = addSection(l, n, a.after, id)
      if (a.firstRow) moveRow(l, a.firstRow, s.id, null)
    } else if (a.mode === 'new-folder') {
      const f = addFolder(l, a.section, n, id)
      if (a.firstRow) moveRow(l, a.firstRow, a.section, f.id)
    } else if (a.mode === 'rename-section') renameSection(l, a.section.id, n)
    else if (a.mode === 'rename-folder') renameFolder(l, a.folder.id, n)
    else if (a.mode === 'delete-section') removeSection(l, a.section.id, target)
    else removeFolder(l, a.folder.id)
  })
  ask.value = null
}
</script>

<template>
  <ModalShell :open="!!ask" :title="title" width="380px" top="22%" @update:open="(o) => !o && (ask = null)">
    <form v-if="ask" class="p-5" data-testid="side-dialog" :data-mode="ask.mode" @submit.prevent="submit">
      <h2 class="text-[15px] font-medium">{{ title }}</h2>
      <template v-if="ask.mode === 'delete-section'">
        <p class="mt-2 text-[13px] leading-[18px] text-muted-foreground">
          Delete “{{ ask.section.name }}”?
          <template v-if="ask.folders || ask.rows">Its {{ contents(ask.folders, ask.rows, ask.groups) }} {{ ask.folders + ask.rows === 1 ? 'moves' : 'move' }} to:</template>
          <template v-else>It is empty.</template>
          <template v-if="ask.section.kinds.length"> New {{ ask.section.kinds.map((k) => KIND_NAMES[k] ?? k).join(', ') }} will land in “{{ targets.find((s) => s.id === into)?.name }}”.</template>
        </p>
        <select
          v-if="ask.folders || ask.rows" v-model="into" aria-label="Move what is in it to" data-testid="side-into"
          class="mt-3 h-9 w-full rounded-lg border border-input bg-transparent px-2 outline-none focus-visible:border-ring">
          <option v-for="s in targets" :key="s.id" :value="s.id">{{ s.name }}</option>
        </select>
        <p class="mt-2 text-[13px] text-faint-foreground">No bot, project or group is deleted.</p>
      </template>
      <p v-else-if="ask.mode === 'delete-folder'" class="mt-2 text-[13px] leading-[18px] text-muted-foreground">
        Delete “{{ ask.folder.name }}”?
        {{ ask.rows ? `What is in it (${ask.rows}) stays in its section, outside any folder. Nothing else is deleted.` : 'It is empty.' }}
      </p>
      <template v-else>
        <input
          ref="input" v-model="name" :maxlength="NAME_MAX" placeholder="Name" :aria-label="`${what === 'section' ? 'Section' : 'Folder'} name`" data-testid="side-name"
          class="selectable mt-3 h-9 w-full rounded-lg border border-input bg-transparent px-2.5 outline-none placeholder:text-faint-foreground" />
        <p v-if="tried && error" class="mt-1.5 text-[13px] text-destructive" data-testid="side-error">{{ error }}</p>
        <p v-else class="mt-1.5 text-[13px] text-faint-foreground">
          {{ what === 'section' ? 'Sections hold folders and bots. Every app and phone on this host shows them.' : 'Folders sit in a section. Every app and phone on this host shows them.' }}
        </p>
      </template>
      <div class="mt-4 flex justify-end gap-2">
        <UiButton type="button" variant="ghost" @click="ask = null">Cancel</UiButton>
        <UiButton type="submit" :variant="ask.mode.startsWith('delete') ? 'destructive' : 'primary'" data-testid="side-submit">
          {{ ask.mode.startsWith('new') ? 'Create' : ask.mode.startsWith('rename') ? 'Rename' : 'Delete' }}
        </UiButton>
      </div>
    </form>
  </ModalShell>
</template>
