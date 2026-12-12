<script setup lang="ts">
// Who the bot is: its name, its face colour and what kind of bot it is.
import type { Bot } from '@bosun/client'
import { BOT_COLORS, BotFace } from '@bosun/ui'
import { ref, watch } from 'vue'
import { FIELD, LIST, useBotEdit } from '../../lib/botEdit'
import type { HostConn } from '../../store'
import SettingsRow from '../SettingsRow.vue'

const props = defineProps<{ host: HostConn; bot: Bot }>()
const { error, update } = useBotEdit(props)
const name = ref('')
watch(() => props.bot.id, () => (name.value = props.bot.name), { immediate: true })
const KIND = { project: 'Project manager', personal: 'Personal', automation: 'Automation', main: 'Main bot: manages your projects, bots and groups' }
</script>

<template>
  <div>
    <div class="flex items-center gap-4 pb-5">
      <BotFace state="idle" :color="bot.colour" :size="56" />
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
        <div class="flex flex-wrap gap-1.5" role="radiogroup" aria-label="Colour">
          <button
            v-for="c in BOT_COLORS" :key="c.hex" type="button" role="radio" :aria-checked="bot.colour === c.hex" :aria-label="c.name" :data-colour="c.name"
            class="grid size-7 place-items-center rounded-full border" :class="bot.colour === c.hex ? 'border-foreground' : 'border-transparent'" @click="update({ colour: c.hex })">
            <i class="size-4 rounded-full" :style="{ background: c.hex }" />
          </button>
        </div>
      </SettingsRow>
      <SettingsRow v-else label="Colour" hint="A manager wears its project's colour. Change it under Project.">
        <i class="size-4 rounded-full" :style="{ background: bot.colour }" />
      </SettingsRow>
    </div>
    <p v-if="error" class="mt-2 text-[13px] text-destructive">{{ error }}</p>
  </div>
</template>
