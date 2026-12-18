<script setup lang="ts">
// One library item: what it is, who has it, its setup, and Delete (asked in place).
import type { Bot, LibraryDetail, LibraryItem } from '@bosun/client'
import { UiButton } from '@bosun/ui'
import { computed, ref, watch } from 'vue'
import { costText, healthOf, sourceText } from '../../lib/library'
import type { HostConn } from '../../store'
import ToolSetup from '../ToolSetup.vue'
import ConfirmDelete from '../settings/ConfirmDelete.vue'
import LibraryBack from './LibraryBack.vue'
import McpForm from './McpForm.vue'
import MessageAllowEditor from './MessageAllowEditor.vue'
import SkillEditor from './SkillEditor.vue'
import UsedByEditor from './UsedByEditor.vue'

const props = defineProps<{ host: HostConn; item: LibraryItem; bots: Bot[]; wide?: boolean }>()
const emit = defineEmits<{ close: []; changed: [item: LibraryItem]; deleted: [] }>()
const call = props.host.client.call.bind(props.host.client)
const detail = ref<LibraryDetail | null>(null)
const error = ref('')
const health = computed(() => healthOf(props.item))

async function load(): Promise<void> {
  error.value = ''
  detail.value = props.item.kind === 'skill' || props.item.source === 'builtin' ? await call('library.get', { id: props.item.id }).catch((e: Error) => ((error.value = e.message), null)) : null
}
watch(() => [props.item.id, props.item.updated_at], load, { immediate: true })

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
const siteOf = (u: string): string => {
  try {
    return new URL(u).host
  } catch {
    return u
  }
}
const signingIn = ref(false)
/** A new sign-in in the browser; the daemon keeps the new key when the service sends it back. */
async function signInAgain(): Promise<void> {
  signingIn.value = true
  error.value = ''
  try {
    const r = await call('connector.connect', { item_id: props.item.id })
    if (r.auth_url) void window.bosunShell.openExternal(r.auth_url)
  } catch (e) {
    error.value = (e as Error).message
  } finally {
    signingIn.value = false
  }
}
const H = 'pb-2 text-[13px] font-medium'
</script>

<template>
  <div class="min-w-0" data-testid="library-detail" :data-name="item.name">
    <LibraryBack v-if="!wide" :label="item.kind === 'skill' ? 'All skills' : item.kind === 'mcp' ? 'All connectors' : 'All tools'" @back="emit('close')" />
    <header class="pb-6">
      <h3 class="text-[17px] leading-6 font-medium break-words" data-testid="library-detail-name">{{ item.name }}</h3>
      <p v-if="item.description" class="pt-1 text-[13px] leading-[18px] text-muted-foreground">{{ item.description }}</p>
      <p class="flex flex-wrap items-center gap-x-3 gap-y-1 pt-2 text-xs text-muted-foreground">
        <span v-if="health" class="flex items-center gap-1.5" data-testid="library-health"><i class="size-1.5 rounded-full" :class="health.dot" />{{ health.label }}</span>
        <span data-testid="library-cost">{{ costText(item) }}</span>
        <span v-if="sourceText(item)">{{ sourceText(item) }}</span>
      </p>
    </header>

    <section class="pb-7">
      <h4 :class="H">Used by</h4>
      <UsedByEditor :item="item" :bots="bots" @assign="assign" @toggle="toggle" />
    </section>

    <section v-if="item.id === 'builtin:messaging'" class="pb-7">
      <h4 :class="H">Who each can message</h4>
      <MessageAllowEditor :host="host" :item="item" :bots="bots" />
    </section>

    <section class="pb-7">
      <h4 :class="H">Setup</h4>
      <template v-if="item.kind === 'skill'">
        <SkillEditor v-if="detail" :detail="detail" @save="saveSkill" />
        <p v-if="item.source === 'project'" class="pt-2 text-xs text-muted-foreground">Lives in the project's .bosun/skills, so it travels with the repo.</p>
      </template>
      <div v-if="item.mcp?.oauth" class="flex flex-wrap items-center gap-2 pb-3" data-testid="connector-signed-in">
        <span class="text-[13px] text-muted-foreground">Signed in to {{ siteOf(item.mcp.url) }}. Its key stays in Bosun.</span>
        <UiButton size="sm" variant="ghost" :disabled="signingIn" data-testid="connector-sign-in-again" @click="signInAgain">Sign in again</UiButton>
      </div>
      <McpForm v-else-if="item.kind === 'mcp'" :host="host" :item="item" @saved="(i) => emit('changed', i)" />
      <div v-else-if="item.source === 'builtin'" data-testid="builtin-setup">
        <p class="text-[13px] leading-[18px] text-muted-foreground">Part of Bosun. Switch it off for agents that don't need it: their next turn carries fewer tools and fewer tokens.</p>
        <ul v-if="detail?.files.length" class="pt-3 text-[13px]" data-testid="builtin-tools">
          <li v-for="t in detail.files" :key="t" class="flex h-7 items-center font-mono text-muted-foreground">{{ t }}</li>
        </ul>
      </div>
      <ToolSetup v-else :tool="item.id.replace(/^tool:/, '')" />
    </section>

    <p v-if="error" class="pb-3 text-[13px] text-destructive" data-testid="library-error">{{ error }}</p>

    <section v-if="item.kind !== 'tool'" class="border-t border-border pt-4">
      <ConfirmDelete
        :key="item.id" testid="library-delete" :label="`Delete ${item.kind === 'skill' ? 'skill' : 'connector'}`"
        :question="`Delete ${item.name}? ${item.kind === 'skill' ? (item.source === 'project' ? 'Its folder is removed from the project.' : 'Its folder is removed.') : item.mcp?.oauth ? 'Agents lose its tools and Bosun forgets its sign-in.' : 'Agents lose its tools.'}`"
        @confirm="remove" />
    </section>
  </div>
</template>
