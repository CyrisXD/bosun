<script setup lang="ts">
// Who the bot is: its name, its face colour and what kind of bot it is.
import type { Bot } from '@bosun/client'
import { BotFace, ColourSwatches } from '@bosun/ui'
import { ref, watch } from 'vue'
import { FIELD, LIST, useBotEdit } from '../../lib/botEdit'
import { useColourDraft } from '../../lib/colourDraft'
import type { HostConn } from '../../store'
import SettingsRow from '../SettingsRow.vue'

const props = defineProps<{ host: HostConn; bot: Bot }>()
const { error, update } = useBotEdit(props)
const name = ref('')
watch(() => props.bot.id, () => (name.value = props.bot.name), { immediate: true })
const colour = useColourDraft(() => {
  const { id, colour } = props.bot
  const host = props.host
  return { id, colour, save: (c: string) => update({ colour: c }, id, host) }
})
const KIND = { project: 'Project manager', personal: 'Personal', automation: 'Automation', main: 'Main bot: manages your projects, bots and groups' }
</script>

<template>
  <div>
    <div class="flex items-center gap-4 pb-5">
      <BotFace state="idle" :color="colour.draft.value || bot.colour" :size="56" data-testid="profile-face" />
      <div class="min-w-0">
        <div class="truncate font-medium">{{ bot.name }}</div>
        <div class="text-[13px] text-muted-foreground" data-testid="bot-kind">{{ KIND[bot.kind] }}</div>
      </div>
    </div>
    <div :class="LIST">
      <SettingsRow label="Name">
        <input v-model="name" :class="FIELD" aria-label="Bot name" data-testid="bot-settings-name" @change="name.trim() && update({ name })" />
      </SettingsRow>
      <SettingsRow v-if="!bot.project_id" label="Colour">
        <ColourSwatches :model-value="colour.draft.value" @update:model-value="colour.set" />
      </SettingsRow>
      <SettingsRow v-else label="Colour" hint="A manager wears its project's colour. Change it under Project.">
        <i class="size-4 rounded-full" :style="{ background: bot.colour }" />
      </SettingsRow>
    </div>
    <p v-if="error" class="mt-2 text-[13px] text-destructive">{{ error }}</p>
  </div>
</template>
