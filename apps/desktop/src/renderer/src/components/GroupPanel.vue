<script setup lang="ts">
// The group panel: who is in it and the memory they share.
import { BotFace, UiButton, faceForStatus } from '@bosun/ui'
import { computed, ref, watch } from 'vue'
import { app, selectBot, selectedGroup, selectedHost } from '../store'

const group = selectedGroup
const host = selectedHost
const members = computed(() => (group.value?.bot_ids ?? []).flatMap((id) => host.value?.bots.find((b) => b.id === id) ?? []))
const memory = ref('')
const confirmDelete = ref(false)

async function load(): Promise<void> {
  const g = group.value
  if (!g || !host.value) return
  memory.value = await host.value.client.call('group.memory.get', { chat_id: g.id }).catch(() => '')
}
watch(
  () => group.value?.id,
  () => {
    confirmDelete.value = false
    void load()
  },
  { immediate: true },
)
// Bots rewrite the memory while they work.
watch(() => app.groupMemoryTick, load)

function save(): void {
  if (group.value) void host.value?.client.call('group.memory.set', { chat_id: group.value.id, text: memory.value })
}

async function remove(): Promise<void> {
  if (!group.value || !host.value) return
  if (!confirmDelete.value) {
    confirmDelete.value = true
    return
  }
  await host.value.client.call('group.delete', { chat_id: group.value.id })
  app.sel = null
}
</script>

<template>
  <aside v-if="group && host" class="scroll flex w-[300px] shrink-0 flex-col border-l border-border bg-sidebar" data-testid="group-panel" aria-label="Group panel">
    <div class="drag h-11 shrink-0" />
    <div class="px-5 pb-4">
      <div class="font-medium">{{ group.name }}</div>
      <div class="text-[13px] text-muted-foreground">{{ host.info?.name ?? host.key }}</div>
    </div>
    <section class="px-3 pb-4">
      <h2 class="px-2 pb-1 text-xs text-faint-foreground">Members</h2>
      <button
        v-for="b in members" :key="b.id" type="button" data-testid="group-panel-member"
        class="flex h-10 w-full items-center gap-2.5 rounded-lg px-2 text-left hover:bg-secondary" @click="selectBot(host.key, b.id)">
        <BotFace :state="faceForStatus(b.status)" :color="b.colour" :size="24" />
        <span class="min-w-0 flex-1 truncate">{{ b.name }}</span>
        <span class="text-xs text-faint-foreground">@{{ b.name.split(' ')[0] }}</span>
      </button>
    </section>
    <section class="px-3 pb-4">
      <h2 class="px-2 pb-1 text-xs text-faint-foreground">Group memory</h2>
      <textarea
        v-model="memory" rows="8" placeholder="Nothing yet. Members keep shared facts here." data-testid="group-memory" aria-label="Group memory"
        class="selectable scroll mx-2 w-[calc(100%-16px)] resize-none rounded-lg border border-input bg-transparent px-2.5 py-1.5 text-[13px] leading-[18px] outline-none placeholder:text-faint-foreground focus:border-ring"
        @change="save" />
    </section>
    <section class="mt-auto px-5 pb-4">
      <UiButton variant="destructive" size="sm" data-testid="group-delete" @click="remove">{{ confirmDelete ? 'Delete this group and its chat' : 'Delete group' }}</UiButton>
    </section>
  </aside>
</template>
