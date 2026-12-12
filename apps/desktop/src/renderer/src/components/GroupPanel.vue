<script setup lang="ts">
// The group panel: its name, who is in it and the memory they share.
import { BotFace, UiButton, faceForStatus } from '@bosun/ui'
import { X } from 'lucide-vue-next'
import { computed, ref, watch } from 'vue'
import { app, selectBot, selectedGroup, selectedHost } from '../store'
import PanelItems from './panel/PanelItems.vue'
import PanelSection from './panel/PanelSection.vue'
import PanelShell from './panel/PanelShell.vue'

const group = selectedGroup
const host = selectedHost
const members = computed(() => (group.value?.bot_ids ?? []).flatMap((id) => host.value?.bots.find((b) => b.id === id) ?? []))
const others = computed(() => (host.value?.bots ?? []).filter((b) => b.kind !== 'main' && !group.value?.bot_ids.includes(b.id)))
const memory = ref('')
const name = ref('')
const error = ref('')
const confirmDelete = ref(false)

async function update(patch: { name?: string; bot_ids?: string[] }): Promise<void> {
  const g = group.value
  if (!g || !host.value) return
  error.value = ''
  try {
    await host.value.client.call('group.update', { chat_id: g.id, ...patch })
    host.value.groups = await host.value.client.call('group.list')
  } catch (e) {
    error.value = (e as Error).message
    name.value = g.name
  }
}
const rename = (): void => void (name.value.trim() && name.value.trim() !== group.value?.name && update({ name: name.value.trim() }))
const removeMember = (id: string): void => void update({ bot_ids: (group.value?.bot_ids ?? []).filter((x) => x !== id) })
function addMember(e: Event): void {
  const select = e.target as HTMLSelectElement
  if (select.value) void update({ bot_ids: [...(group.value?.bot_ids ?? []), select.value] })
  select.value = ''
}

async function load(): Promise<void> {
  const g = group.value
  if (!g || !host.value) return
  memory.value = await host.value.client.call('group.memory.get', { chat_id: g.id }).catch(() => '')
}
watch(
  () => group.value?.id,
  () => {
    confirmDelete.value = false
    error.value = ''
    name.value = group.value?.name ?? ''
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
  <PanelShell v-if="group && host" kind="group" label="Group panel">
    <div class="px-5 pb-4" data-testid="group-panel">
      <input
        v-model="name" aria-label="Group name" data-testid="group-rename"
        class="selectable -mx-1.5 h-7 w-[calc(100%+12px)] rounded-md border border-transparent bg-transparent px-1.5 font-medium outline-none hover:border-border focus:border-ring"
        @change="rename" @keydown.enter="($event.target as HTMLInputElement).blur()" />
      <div class="text-[13px] text-muted-foreground">{{ host.info?.name ?? host.key }}</div>
    </div>
    <PanelSection id="members" title="Members" :count="members.length">
      <div v-for="b in members" :key="b.id" class="group/member flex h-10 items-center rounded-lg hover:bg-secondary" data-testid="group-panel-member" :data-bot="b.name">
        <button type="button" class="flex h-full min-w-0 flex-1 items-center gap-2.5 px-2 text-left" @click="selectBot(host.key, b.id)">
          <BotFace :state="faceForStatus(b.status)" :color="b.colour" :size="24" />
          <span class="min-w-0 flex-1 truncate">{{ b.name }}</span>
          <span class="text-xs text-faint-foreground group-hover/member:hidden">@{{ b.name.split(' ')[0] }}</span>
        </button>
        <button
          v-if="members.length > 2" type="button" :aria-label="`Remove ${b.name} from the group`" data-testid="group-member-remove"
          class="mr-1.5 hidden size-7 shrink-0 place-items-center rounded-lg text-muted-foreground group-hover/member:grid hover:bg-accent hover:text-foreground focus-visible:grid" @click="removeMember(b.id)">
          <X :size="14" />
        </button>
      </div>
      <select
        v-if="others.length && members.length < 10" aria-label="Add a member" data-testid="group-member-add"
        class="mx-2 mt-1 h-8 w-[calc(100%-16px)] rounded-lg border border-input bg-transparent px-2 text-[13px] text-muted-foreground outline-none" @change="addMember">
        <option value="">Add a member…</option>
        <option v-for="b in others" :key="b.id" :value="b.id">{{ b.name }}</option>
      </select>
      <p v-if="error" class="px-2 pt-1 text-[13px] text-destructive" data-testid="group-error">{{ error }}</p>
    </PanelSection>
    <PanelSection id="memory" title="Group memory">
      <textarea
        v-model="memory" rows="8" placeholder="Nothing yet. Members keep shared facts here." data-testid="group-memory" aria-label="Group memory"
        class="selectable scroll mx-2 w-[calc(100%-16px)] resize-none rounded-lg border border-input bg-transparent px-2.5 py-1.5 text-[13px] leading-[18px] outline-none placeholder:text-faint-foreground focus:border-ring"
        @change="save" />
    </PanelSection>
    <PanelSection id="items" title="Items">
      <PanelItems :host="host" :bots="members" />
    </PanelSection>
    <section class="mt-auto px-5 pb-4">
      <UiButton variant="destructive" size="sm" data-testid="group-delete" @click="remove">{{ confirmDelete ? 'Delete this group and its chat' : 'Delete group' }}</UiButton>
    </section>
  </PanelShell>
</template>
