<script setup lang="ts">
// One library item: what it is, who has it, its setup, and Delete (asked in place).
import type { Bot, LibraryDetail, LibraryItem } from '@bosun/client'
import { UiButton } from '@bosun/ui'
import { ArrowLeft } from 'lucide-vue-next'
import { computed, ref, watch } from 'vue'
import { costText, healthOf, sourceText } from '../../lib/library'
import type { HostConn } from '../../store'
import McpForm from './McpForm.vue'
import SkillEditor from './SkillEditor.vue'
import UsedByEditor from './UsedByEditor.vue'

const props = defineProps<{ host: HostConn; item: LibraryItem; bots: Bot[] }>()
const emit = defineEmits<{ close: []; changed: [item: LibraryItem]; deleted: [] }>()
const call = props.host.client.call.bind(props.host.client)
const detail = ref<LibraryDetail | null>(null)
const error = ref('')
const deleting = ref(false)
const health = computed(() => healthOf(props.item))

async function load(): Promise<void> {
  error.value = ''
  detail.value = props.item.kind === 'skill' ? await call('library.get', { id: props.item.id }).catch((e: Error) => ((error.value = e.message), null)) : null
}
watch(() => [props.item.id, props.item.updated_at], load, { immediate: true })
watch(() => props.item.id, () => (deleting.value = false))

async function run(p: Promise<LibraryItem>): Promise<void> {
  error.value = ''
  try {
    emit('changed', await p)
  } catch (e) {
    error.value = (e as Error).message
  }
}
const assign = (mode: 'all' | 'some' | 'none', bot_ids: string[]): Promise<void> => run(call('library.assign', { id: props.item.id, mode, bot_ids }))
const toggle = (bot_id: string, on: boolean): Promise<void> => run(call('library.toggle', { id: props.item.id, bot_id, on }))
const saveSkill = (text: string): Promise<void> => run(call('library.skill.write', { id: props.item.id, text }))
async function remove(): Promise<void> {
  error.value = ''
  try {
    await call('library.delete', { id: props.item.id })
    emit('deleted')
  } catch (e) {
    error.value = (e as Error).message
  }
}
</script>

<template>
  <div class="min-w-0" data-testid="library-detail" :data-name="item.name">
    <button type="button" class="-ml-2 mb-2 flex @[1000px]:hidden h-8 items-center gap-2 rounded-lg px-2 text-[13px] text-muted-foreground hover:bg-accent hover:text-foreground" data-testid="library-back" @click="emit('close')">
      <ArrowLeft :size="14" :stroke-width="1.75" />Back
    </button>
    <header class="pb-4">
      <h3 class="text-[17px] leading-6 font-medium break-words" data-testid="library-detail-name">{{ item.name }}</h3>
      <p v-if="item.description" class="pt-1 text-[13px] leading-[18px] text-muted-foreground">{{ item.description }}</p>
      <p class="flex flex-wrap items-center gap-x-3 gap-y-1 pt-2 text-xs text-muted-foreground">
        <span v-if="health" class="flex items-center gap-1.5" data-testid="library-health"><i class="size-1.5 rounded-full" :class="health.dot" />{{ health.label }}</span>
        <span data-testid="library-cost">{{ costText(item) }}</span>
        <span v-if="sourceText(item)">{{ sourceText(item) }}</span>
      </p>
    </header>

    <section class="pb-6">
      <h4 class="pb-2 text-[13px] font-medium">Used by</h4>
      <UsedByEditor :item="item" :bots="bots" @assign="assign" @toggle="toggle" />
    </section>

    <section class="pb-6">
      <h4 class="pb-2 text-[13px] font-medium">Setup</h4>
      <template v-if="item.kind === 'skill'">
        <SkillEditor v-if="detail" :detail="detail" @save="saveSkill" />
        <p v-if="item.source === 'project'" class="pt-2 text-xs text-muted-foreground">This skill lives in the project's .bosun/skills folder, so it travels with the repo.</p>
      </template>
      <McpForm v-else-if="item.kind === 'mcp'" :host="host" :item="item" @saved="(i) => emit('changed', i)" />
      <p v-else class="text-[13px] leading-[18px] text-muted-foreground">Install it, pick its model or remove it under Installed tools on this page.</p>
    </section>

    <p v-if="error" class="pb-3 text-[13px] text-destructive" data-testid="library-error">{{ error }}</p>

    <section v-if="item.kind !== 'tool'" class="border-t border-border pt-4">
      <div v-if="deleting" class="flex items-center gap-2" data-testid="library-delete-ask">
        <p class="min-w-0 flex-1 text-[13px] leading-[18px]">
          Delete {{ item.name }}? {{ item.kind === 'skill' ? (item.source === 'project' ? 'Its folder is removed from the project.' : 'Its folder is removed.') : 'Bots lose its tools.' }}
        </p>
        <UiButton size="sm" variant="ghost" data-testid="library-delete-cancel" @click="deleting = false">Cancel</UiButton>
        <UiButton size="sm" variant="destructive" data-testid="library-delete-confirm" @click="remove">Delete</UiButton>
      </div>
      <UiButton v-else size="sm" variant="ghost" class="text-destructive" data-testid="library-delete" @click="deleting = true">Delete</UiButton>
    </section>
  </div>
</template>
