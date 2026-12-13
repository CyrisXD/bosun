<script setup lang="ts">
// Add skills to the library: write a new one, or bring them in from a folder, a .zip, a GitHub
// link or Claude Code's own skills folder.
import type { LibraryItem } from '@bosun/client'
import { UiButton } from '@bosun/ui'
import { ref } from 'vue'
import { WIDE } from '../../lib/botEdit'
import type { HostConn } from '../../store'

const props = defineProps<{ host: HostConn }>()
const emit = defineEmits<{ added: [item: LibraryItem | null]; imported: []; cancel: [] }>()
const call = props.host.client.call.bind(props.host.client)
const name = ref('')
const source = ref('')
const busy = ref(false)
const note = ref('')
const error = ref('')

async function create(): Promise<void> {
  // A skill's name is lower case letters, digits and -.
  const n = name.value.trim().toLowerCase().replace(/[^a-z0-9]+/g, '-').replace(/^-+|-+$/g, '')
  if (!n) return
  error.value = ''
  try {
    const item = await call('library.skill.write', { name: n, text: `---\nname: ${n}\ndescription: Say what this skill is for and when to use it.\n---\n\n# ${n}\n\n` })
    name.value = ''
    emit('added', item)
  } catch (e) {
    error.value = (e as Error).message
  }
}
async function bring(from: string): Promise<void> {
  if (!from.trim()) return
  busy.value = true
  error.value = ''
  note.value = ''
  try {
    const r = await call('library.skill.import', { source: from.trim() })
    const added = r.added.length
    note.value = `${added ? `Added ${r.added.map((i) => i.name).join(', ')}.` : 'Nothing new.'}${r.skipped.length ? ` Skipped ${r.skipped.join('; ')}.` : ''}`
    source.value = ''
    // The panel stays open to say what came in.
    if (added) emit('imported')
  } catch (e) {
    error.value = (e as Error).message
  } finally {
    busy.value = false
  }
}
</script>

<template>
  <div class="flex flex-col gap-6" data-testid="add-skill">
    <form @submit.prevent="create">
      <h4 class="pb-2 text-[13px] font-medium">Write a new one</h4>
      <div class="flex items-center gap-2">
        <input v-model="name" placeholder="Name, like release-notes" aria-label="New skill name" data-testid="skill-new-name" :class="WIDE" class="min-w-0 flex-1" />
        <UiButton size="md" variant="primary" type="submit" :disabled="!name.trim()" data-testid="skill-create">Write it</UiButton>
      </div>
    </form>
    <form @submit.prevent="bring(source)">
      <h4 class="pb-2 text-[13px] font-medium">Import</h4>
      <div class="flex items-center gap-2">
        <input v-model="source" placeholder="A folder, a .zip or a GitHub link" aria-label="Folder, .zip or GitHub link" data-testid="skill-import-source" :class="WIDE" class="min-w-0 flex-1 font-mono text-[13px]" />
        <UiButton size="md" type="submit" :disabled="!source.trim() || busy" data-testid="skill-import">Import</UiButton>
      </div>
      <div class="flex items-center gap-2 pt-2">
        <UiButton size="sm" variant="ghost" class="-ml-2.5" :disabled="busy" data-testid="skill-import-claude" @click="bring('claude')">Import from ~/.claude/skills</UiButton>
      </div>
      <p v-if="busy" class="pt-2 text-[13px] text-muted-foreground">Importing…</p>
      <p v-if="note" class="pt-2 text-[13px] leading-[18px] text-muted-foreground" data-testid="skill-import-note">{{ note }}</p>
    </form>
    <p v-if="error" class="text-[13px] text-destructive" data-testid="add-error">{{ error }}</p>
    <div class="border-t border-border pt-4">
      <UiButton size="sm" variant="ghost" data-testid="add-cancel" @click="emit('cancel')">Cancel</UiButton>
    </div>
  </div>
</template>
