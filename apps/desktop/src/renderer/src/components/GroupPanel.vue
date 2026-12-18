<script setup lang="ts">
// A group's panel: the same Overview of folds as a bot's, with what a group has: its members,
// the memory they share, what they track, and what they spent. Deleting it is last.
import { avatarOf } from '../lib/avatars'
import { BotFace, UiButton, faceForStatus } from '@bosun/ui'
import { Database, ListChecks, Pencil, TriangleAlert, Users, X } from 'lucide-vue-next'
import { computed, nextTick, ref, watch } from 'vue'
import { app, selectBot, selectedGroup, selectedHost } from '../store'
import PanelItems from './panel/PanelItems.vue'
import PanelGroup from './panel/PanelGroup.vue'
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
const editing = ref(false)
const nameEl = ref<HTMLInputElement>()
function startEdit(): void {
  name.value = group.value?.name ?? ''
  editing.value = true
  void nextTick(() => nameEl.value?.select())
}
const memoryLines = computed(() => memory.value.split('\n').filter((l) => l.trim()).length)
const openItems = computed(() => (host.value?.items ?? []).filter((i) => group.value?.bot_ids.includes(i.bot_id) && i.status !== 'done').length)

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
    editing.value = false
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
  <PanelShell v-if="group && host" label="Group panel">
    <div class="scroll flex min-h-0 flex-1 flex-col gap-5 px-4 pt-3 pb-10" data-testid="group-panel">
      <!-- Who is in it and how it stands; the faces are the way into renaming it. -->
      <section class="px-1.5 pt-2" data-testid="panel-hero" :data-group="group.name">
        <div class="flex items-center gap-4">
          <button
            type="button" class="group/face relative grid size-14 shrink-0 place-items-center rounded-[30%] bg-secondary outline-none focus-visible:ring-2 focus-visible:ring-ring disabled:cursor-default"
            :aria-label="editing ? undefined : `Rename ${group.name}`" :title="editing ? undefined : 'Rename'" :disabled="editing" data-testid="hero-edit" @click="startEdit">
            <span class="flex -space-x-2.5">
              <BotFace v-for="b in members.slice(0, 3)" :key="b.id" :state="faceForStatus(b.status)" :color="b.colour" :image="avatarOf(b)" :size="22" class="rounded-[30%] ring-2 ring-secondary" />
            </span>
            <span v-if="!editing" aria-hidden="true" class="absolute inset-0 grid place-items-center rounded-[30%] bg-black/45 text-white opacity-0 transition-opacity duration-150 group-hover/face:opacity-100 group-focus-visible/face:opacity-100">
              <Pencil :size="15" :stroke-width="2" />
            </span>
          </button>
          <div class="min-w-0 flex-1">
            <input
              v-if="editing" ref="nameEl" v-model="name" aria-label="Group name" data-testid="group-rename" maxlength="60"
              class="selectable -ml-2 h-8 w-[calc(100%+8px)] rounded-lg border border-input bg-background px-2 text-[17px] leading-6 font-semibold outline-none focus:border-ring"
              @change="rename" @keydown.enter.prevent="($event.target as HTMLInputElement).blur(), (editing = false)" @keydown.esc.prevent="(name = group.name), (editing = false)" @blur="editing = false" />
            <h2 v-else class="truncate text-[17px] leading-6 font-semibold tracking-[-0.01em]" data-testid="hero-name" @dblclick="startEdit">{{ group.name }}</h2>
            <div class="mt-1 truncate text-[13px] leading-[18px]" data-testid="panel-status">{{ members.length }} agents<span class="text-muted-foreground"> · {{ openItems ? `${openItems} open ${openItems === 1 ? 'item' : 'items'}` : 'Nothing tracked' }}</span></div>
            <div class="mt-1 truncate text-xs leading-4 text-muted-foreground">Say @Name in the chat to pick who answers<template v-if="app.hosts.length > 1"> · {{ host.info?.name ?? host.key }}</template></div>
          </div>
        </div>
      </section>
      <PanelGroup id="work">
      <PanelSection id="overview" title="Tracking" :icon="ListChecks" :summary="openItems ? `${openItems} open ${openItems === 1 ? 'item' : 'items'}` : 'Nothing tracked'">
        <PanelItems :host="host" :bots="members" />
      </PanelSection>
      </PanelGroup>
      <PanelGroup id="setup" title="Setup">
      <PanelSection id="members" title="Members" :icon="Users" :summary="members.map((b) => b.name).join(', ')">
        <div v-for="b in members" :key="b.id" class="group/member flex h-10 items-center rounded-lg hover:bg-secondary" data-testid="group-panel-member" :data-bot="b.name">
          <button type="button" class="flex h-full min-w-0 flex-1 items-center gap-2.5 px-2 text-left" @click="selectBot(host.key, b.id)">
            <BotFace :state="faceForStatus(b.status)" :color="b.colour" :image="avatarOf(b)" :size="24" />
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
      <PanelSection id="memory" title="Group memory" :icon="Database" :summary="memoryLines ? `${memoryLines} ${memoryLines === 1 ? 'line' : 'lines'}` : 'Empty'">
        <textarea
          v-model="memory" rows="8" placeholder="Nothing yet. Members keep shared facts here." data-testid="group-memory" aria-label="Group memory"
          class="selectable scroll mx-2 w-[calc(100%-16px)] resize-y rounded-lg border border-input bg-transparent px-2.5 py-1.5 text-[13px] leading-[18px] outline-none placeholder:text-faint-foreground focus:border-ring"
          @change="save" />
      </PanelSection>
      </PanelGroup>
      <PanelGroup id="danger">
      <PanelSection id="danger" title="Danger" :icon="TriangleAlert">
        <div class="px-2">
          <UiButton variant="destructive" size="sm" data-testid="group-delete" @click="remove" @blur="confirmDelete = false">{{ confirmDelete ? 'Delete this group and its chat' : 'Delete group' }}</UiButton>
        </div>
      </PanelSection>
      </PanelGroup>
    </div>
  </PanelShell>
</template>
