<script lang="ts">
import type { SideFolder } from '../lib/side'

/** What the dialog is asked to do: make a folder (with a first row in it), rename one, or delete one. */
export interface FolderAsk {
  mode: 'new' | 'rename' | 'delete'
  host: string
  folder?: SideFolder
  firstRow?: string
  /** For delete: how many rows it holds. */
  rows?: number
}
</script>

<script setup lang="ts">
// New folder, rename folder, delete folder. A folder only groups rows in this desktop's sidebar.
import { UiButton } from '@bosun/ui'
import { computed, nextTick, ref, watch } from 'vue'
import { NAME_MAX, folderNameError } from '../lib/side'
import { app, deleteSideFolder, newSideFolder, renameSideFolder } from '../store'
import ModalShell from './ModalShell.vue'

const ask = defineModel<FolderAsk | null>('ask', { required: true })
const name = ref('')
const tried = ref(false)
const input = ref<HTMLInputElement | null>(null)
watch(ask, async (a) => {
  if (!a) return
  name.value = a.mode === 'rename' ? (a.folder?.name ?? '') : ''
  tried.value = false
  await nextTick()
  input.value?.select()
})
const error = computed(() => (ask.value && ask.value.mode !== 'delete' ? folderNameError(app.side, ask.value.host, name.value, ask.value.folder?.id) : ''))
const title = computed(() => ({ new: 'New folder', rename: 'Rename folder', delete: 'Delete folder' })[ask.value?.mode ?? 'new'])

function submit(): void {
  const a = ask.value
  if (!a) return
  if (a.mode === 'delete') {
    if (a.folder) deleteSideFolder(a.folder.id)
  } else {
    tried.value = true
    if (error.value) return
    if (a.mode === 'new') newSideFolder(a.host, name.value, a.firstRow)
    else if (a.folder) renameSideFolder(a.folder.id, name.value)
  }
  ask.value = null
}
</script>

<template>
  <ModalShell :open="!!ask" :title="title" width="380px" top="22%" @update:open="(o) => !o && (ask = null)">
    <form v-if="ask" class="p-5" data-testid="folder-dialog" @submit.prevent="submit">
      <h2 class="text-[15px] font-medium">{{ title }}</h2>
      <template v-if="ask.mode === 'delete'">
        <p class="mt-2 text-[13px] leading-[18px] text-muted-foreground">
          Delete “{{ ask.folder?.name }}”?
          {{ ask.rows ? `What is in it (${ask.rows}) stays in the list, outside any folder. Nothing else is deleted.` : 'It is empty.' }}
        </p>
      </template>
      <template v-else>
        <input
          ref="input" v-model="name" :maxlength="NAME_MAX" placeholder="Name" aria-label="Folder name" data-testid="folder-name"
          class="selectable mt-3 h-9 w-full rounded-lg border border-input bg-transparent px-2.5 outline-none placeholder:text-faint-foreground" />
        <p v-if="tried && error" class="mt-1.5 text-[13px] text-destructive" data-testid="folder-error">{{ error }}</p>
        <p v-else class="mt-1.5 text-[13px] text-faint-foreground">Folders only change how this list looks on this computer.</p>
      </template>
      <div class="mt-4 flex justify-end gap-2">
        <UiButton type="button" variant="ghost" @click="ask = null">Cancel</UiButton>
        <UiButton type="submit" :variant="ask.mode === 'delete' ? 'destructive' : 'primary'" data-testid="folder-submit">{{ ask.mode === 'new' ? 'Create' : ask.mode === 'rename' ? 'Rename' : 'Delete' }}</UiButton>
      </div>
    </form>
  </ModalShell>
</template>
