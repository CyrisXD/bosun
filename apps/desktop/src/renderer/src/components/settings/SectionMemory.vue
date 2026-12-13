<script setup lang="ts">
// What the bot remembers, in a few words: how much, the nightly tidy-up, and Open, which shows the
// files, their history and Tidy now in a sheet over the chat.
import type { Bot, MemoryFile } from '@bosun/client'
import { UiButton } from '@bosun/ui'
import { shortTime } from '@bosun/ui/lib/time'
import { computed, ref, watch } from 'vue'
import { LIST, useBotEdit } from '../../lib/botEdit'
import { openMemory } from '../../lib/sheet'
import { memorySummary } from '../../lib/summaries'
import { type HostConn, app } from '../../store'
import SettingsRow from '../SettingsRow.vue'

const props = defineProps<{ host: HostConn; bot: Bot }>()
const { error, set } = useBotEdit(props)
const call = props.host.client.call.bind(props.host.client)
const files = ref<MemoryFile[]>([])
const main = ref('')

async function load(): Promise<void> {
  const id = props.bot.id
  const list = await call('memory.files', { bot_id: id }).catch(() => [])
  const top = list.find((f) => f.main)
  const text = top ? await call('memory.read', { bot_id: id, name: top.name }).catch(() => '') : ''
  if (id !== props.bot.id) return
  files.value = list
  main.value = text
}
watch(() => [props.bot.id, app.memoryTick], load, { immediate: true })
const changed = computed(() => files.value.find((f) => f.main)?.updated_at)
const hint = computed(() =>
  [memorySummary(main.value), files.value.length > 1 && `${files.value.length} files`, changed.value && `changed ${shortTime(changed.value)}`].filter(Boolean).join(' · '),
)
</script>

<template>
  <div data-testid="memory-section">
    <div :class="LIST">
      <SettingsRow label="Main memory" :hint="hint">
        <UiButton size="sm" data-testid="memory-open" @click="openMemory(host, bot.id)">Open</UiButton>
      </SettingsRow>
      <SettingsRow label="Tidy every night" hint="Merges repeats and retires stale lines.">
        <input type="checkbox" class="switch" :checked="bot.settings.nightly_tidy" aria-label="Tidy every night" data-testid="memory-nightly" @change="set({ nightly_tidy: ($event.target as HTMLInputElement).checked })" />
      </SettingsRow>
    </div>
    <p v-if="error" class="mt-2 text-[13px] text-destructive">{{ error }}</p>
  </div>
</template>
