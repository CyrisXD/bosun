<script setup lang="ts">
// A group is a name and two to ten bots from one host.
import { avatarOf } from '../lib/avatars'
import { BotFace, UiButton } from '@bosun/ui'
import { Check } from 'lucide-vue-next'
import { computed, ref, watch } from 'vue'
import { app, createGroup } from '../store'
import ModalShell from './ModalShell.vue'

const name = ref('')
const hostKey = ref('local')
const picked = ref<string[]>([])
const error = ref('')
const input = ref<HTMLInputElement>()
const host = computed(() => app.hosts.find((h) => h.key === hostKey.value))
const ready = computed(() => name.value.trim() && picked.value.length >= 2 && picked.value.length <= 10)

watch(
  () => app.groupOpen,
  (open) => {
    if (!open) return
    name.value = ''
    error.value = ''
    picked.value = []
    hostKey.value = app.sel?.host ?? app.hosts[0]?.key ?? 'local'
    setTimeout(() => input.value?.focus(), 30)
  },
)

function toggle(id: string): void {
  picked.value = picked.value.includes(id) ? picked.value.filter((x) => x !== id) : [...picked.value, id]
}

async function create(): Promise<void> {
  if (!ready.value) return
  try {
    await createGroup(hostKey.value, name.value, picked.value)
    app.groupOpen = false
  } catch (e) {
    error.value = (e as Error).message
  }
}
</script>

<template>
  <ModalShell v-model:open="app.groupOpen" title="New group" width="380px">
    <form class="flex flex-col gap-4 p-6" data-testid="create-group" @submit.prevent="create">
      <input
        ref="input" v-model="name" placeholder="Group name" aria-label="Group name" data-testid="group-name"
        class="selectable h-9 w-full rounded-lg border border-input bg-transparent px-3 text-[15px] outline-none focus:border-ring" />
      <select v-if="app.hosts.length > 1" v-model="hostKey" aria-label="Host" class="h-8 w-full rounded-lg border border-input bg-transparent px-2 outline-none" @change="picked = []">
        <option v-for="h in app.hosts" :key="h.key" :value="h.key">On {{ h.info?.name ?? h.key }}</option>
      </select>
      <div class="scroll -mx-2 flex max-h-[264px] flex-col" role="group" aria-label="Members">
        <button
          v-for="b in (host?.bots ?? []).filter((x) => x.kind !== 'main')" :key="b.id" type="button" role="checkbox" :aria-checked="picked.includes(b.id)" data-testid="group-member" :data-bot="b.name"
          class="flex h-11 items-center gap-2.5 rounded-lg px-2 text-left hover:bg-secondary" @click="toggle(b.id)">
          <BotFace state="idle" still :color="b.colour" :image="avatarOf(b)" :size="28" />
          <span class="min-w-0 flex-1 truncate">{{ b.name }}</span>
          <Check v-if="picked.includes(b.id)" :size="16" class="text-foreground" />
        </button>
      </div>
      <p v-if="error" class="text-[13px] text-destructive">{{ error }}</p>
      <UiButton variant="primary" size="lg" block type="submit" data-testid="create-group-submit" :disabled="!ready">
        {{ picked.length < 2 ? 'Pick two or more agents' : 'Create group' }}
      </UiButton>
    </form>
  </ModalShell>
</template>
