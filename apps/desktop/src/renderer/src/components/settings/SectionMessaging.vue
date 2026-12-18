<script setup lang="ts">
// Who this bot may message, for a bot that has the "Messaging other bots" tool: any bot (new ones
// too), or only the ones ticked. Kept in the bot's settings (`message_allow`); the daemon refuses
// the rest. The Library's page for the tool shows the same for every bot at once.
import type { Bot } from '@bosun/client'
import { BotFace } from '@bosun/ui'
import { computed, ref } from 'vue'
import { avatarOf } from '../../lib/avatars'
import type { HostConn } from '../../store'

const props = defineProps<{ host: HostConn; bot: Bot }>()
const error = ref('')

/** Every other bot but the main one, which takes work from the owner only. */
const targets = computed(() => props.host.bots.filter((x) => x.id !== props.bot.id && x.kind !== 'main'))
const allow = computed(() => props.bot.settings.message_allow ?? null)

async function save(next: string[] | null): Promise<void> {
  error.value = ''
  try {
    await props.host.client.call('bot.update', { id: props.bot.id, settings: { ...props.bot.settings, message_allow: next } })
  } catch (e) {
    error.value = (e as Error).message
  }
}
// Limiting starts from everyone it can reach now, so nothing is lost by the switch alone.
const setAny = (any: boolean): Promise<void> => save(any ? null : targets.value.map((x) => x.id))
function setOne(id: string, on: boolean): Promise<void> {
  const cur = allow.value ?? targets.value.map((x) => x.id)
  return save(on ? [...cur, id] : cur.filter((x) => x !== id))
}
</script>

<template>
  <div data-testid="panel-messaging">
    <label class="flex h-10 cursor-pointer items-center gap-2.5">
      <span class="min-w-0 flex-1 text-[13px]">Any agent, new ones too</span>
      <input type="checkbox" class="switch" :checked="allow == null" :aria-label="`${bot.name} may message any agent`" data-testid="panel-messaging-any" @change="setAny(($event.target as HTMLInputElement).checked)" />
    </label>
    <template v-if="allow != null">
      <label v-for="t in targets" :key="t.id" class="flex h-9 cursor-pointer items-center gap-2.5 pl-1" data-testid="panel-messaging-target" :data-bot="t.name">
        <input type="checkbox" class="size-3.5 accent-foreground" :checked="allow.includes(t.id)" :aria-label="`${bot.name} may message ${t.name}`" @change="setOne(t.id, ($event.target as HTMLInputElement).checked)" />
        <BotFace :color="t.colour" :image="avatarOf(t)" :size="18" still />
        <span class="min-w-0 flex-1 truncate text-[13px]">{{ t.name }}</span>
      </label>
      <p v-if="!targets.length" class="pb-1 text-xs text-muted-foreground">There are no other agents yet.</p>
    </template>
    <p v-if="error" class="pt-2 text-[13px] text-destructive">{{ error }}</p>
  </div>
</template>
