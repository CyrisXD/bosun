<script setup lang="ts">
// Messaging other bots, per bot: each bot that has the tool may reach any bot, or only the ones
// the owner ticks. Kept in the bot's settings (`message_allow`); the daemon refuses the rest.
import type { Bot, LibraryItem } from '@bosun/client'
import { BotFace } from '@bosun/ui'
import { ChevronDown } from 'lucide-vue-next'
import { computed, ref } from 'vue'
import { avatarOf } from '../../lib/avatars'
import { has } from '../../lib/library'
import type { HostConn } from '../../store'

const props = defineProps<{ host: HostConn; item: LibraryItem; bots: Bot[] }>()
const open = ref<string | null>(null)
const error = ref('')

/** Bots that have the tool, and so something to limit. */
const senders = computed(() => props.bots.filter((b) => has(props.item, b.id)))
/** Who a bot could reach: every other bot but the main one, which takes work from the owner only. */
const targets = (b: Bot): Bot[] => props.bots.filter((x) => x.id !== b.id && x.kind !== 'main')

function summary(b: Bot): string {
  const allow = b.settings.message_allow
  if (allow == null) return 'Any agent'
  const names = targets(b).filter((x) => allow.includes(x.id)).map((x) => x.name)
  return names.length ? names.join(', ') : 'No agents'
}

async function save(b: Bot, allow: string[] | null): Promise<void> {
  error.value = ''
  try {
    await props.host.client.call('bot.update', { id: b.id, settings: { ...b.settings, message_allow: allow } })
  } catch (e) {
    error.value = (e as Error).message
  }
}
function setAny(b: Bot, any: boolean): void {
  // Limiting starts from everyone it can reach now, so nothing is lost by the switch alone.
  void save(b, any ? null : targets(b).map((x) => x.id))
}
function setOne(b: Bot, id: string, on: boolean): void {
  const cur = b.settings.message_allow ?? targets(b).map((x) => x.id)
  void save(b, on ? [...cur, id] : cur.filter((x) => x !== id))
}
</script>

<template>
  <div data-testid="message-allow">
    <p v-if="!senders.length" class="text-[13px] leading-[18px] text-muted-foreground">No agent has this tool.</p>
    <div v-else class="divide-y divide-border rounded-xl border border-border">
      <div v-for="b in senders" :key="b.id" data-testid="message-allow-bot" :data-bot="b.name">
        <button
          type="button" class="flex h-11 w-full items-center gap-2.5 px-3 text-left" :aria-expanded="open === b.id"
          @click="open = open === b.id ? null : b.id">
          <BotFace :color="b.colour" :image="avatarOf(b)" :size="20" still />
          <span class="shrink-0">{{ b.name }}</span>
          <span class="min-w-0 flex-1 truncate text-right text-[13px] text-muted-foreground" data-testid="message-allow-summary">{{ summary(b) }}</span>
          <ChevronDown :size="14" class="shrink-0 text-muted-foreground transition-transform" :class="open === b.id && 'rotate-180'" />
        </button>
        <div v-if="open === b.id" class="border-t border-border bg-secondary/40 px-3 pt-1 pb-2">
          <label class="flex h-10 cursor-pointer items-center gap-2.5">
            <span class="min-w-0 flex-1 text-[13px]">Any agent, new ones too</span>
            <input type="checkbox" class="switch" :checked="b.settings.message_allow == null" :aria-label="`${b.name} may message any agent`" data-testid="message-allow-any" @change="setAny(b, ($event.target as HTMLInputElement).checked)" />
          </label>
          <template v-if="b.settings.message_allow != null">
            <label v-for="t in targets(b)" :key="t.id" class="flex h-9 cursor-pointer items-center gap-2.5 pl-1" data-testid="message-allow-target" :data-bot="t.name">
              <input type="checkbox" class="size-3.5 accent-foreground" :checked="b.settings.message_allow.includes(t.id)" :aria-label="`${b.name} may message ${t.name}`" @change="setOne(b, t.id, ($event.target as HTMLInputElement).checked)" />
              <BotFace :color="t.colour" :image="avatarOf(t)" :size="18" still />
              <span class="min-w-0 flex-1 truncate text-[13px]">{{ t.name }}</span>
            </label>
            <p v-if="!targets(b).length" class="pb-1 text-xs text-muted-foreground">There are no other agents yet.</p>
          </template>
        </div>
      </div>
    </div>
    <p v-if="error" class="pt-2 text-[13px] text-destructive">{{ error }}</p>
  </div>
</template>
