<script setup lang="ts">
// The coding agent behind the bot: which one, its model (which says where it runs) and how hard it
// thinks. A bot runs on the sign-in in use for its agent (Settings → Harnesses) unless it is pinned
// to one of its own: a quiet row, off by default, for client work on a client's sign-in.
import type { Bot } from '@bosun/client'
import { computed } from 'vue'
import { LIST, useBotEdit } from '../../lib/botEdit'
import type { HostConn } from '../../store'
import RunPicker from '../RunPicker.vue'
import SettingsRow from '../SettingsRow.vue'

const props = defineProps<{ host: HostConn; bot: Bot }>()
const { error, update } = useBotEdit(props)

function saveRun(p: { harness: string; source: string; model: string; effort: string }): void {
  const same = p.harness === props.bot.harness && p.source === (props.bot.source ?? '') && p.model === (props.bot.model ?? '') && p.effort === props.bot.settings.effort
  const pin = p.harness === props.bot.harness ? {} : { account: '' }
  if (!same) void update({ harness: p.harness, source: p.source, model: p.model, ...pin, settings: { ...props.bot.settings, effort: p.effort } })
}

const agent = computed(() => props.host.agents.find((a) => a.harness === props.bot.harness))
/** The agent's sign-ins Bosun added: the ones a bot can be pinned to. */
const signins = computed(() => (agent.value?.signins ?? []).filter((s) => s.id))
const inUse = computed(() => agent.value?.signins.find((s) => s.in_use))
const pinned = computed(() => props.bot.account ?? '')
/** A model from an API key or this computer does not use a sign-in at all. */
const onSource = computed(() => !!props.bot.source)

function setPin(on: boolean): void {
  void update({ account: on ? (signins.value.find((s) => !s.in_use)?.id ?? signins.value[0]?.id ?? '') : '' })
}
const label = (s: { name: string; email: string }): string => (s.email && !s.name.startsWith(s.email) ? `${s.name} · ${s.email}` : s.name)
</script>

<template>
  <div>
    <div :class="LIST">
      <SettingsRow label="Runs on" hint="The harness, the model (and where it runs) and how hard it thinks." stacked>
        <div class="@container -ml-2 w-full"><RunPicker :host="host" :bot="bot" side="bottom" testid="bot-run" @save="saveRun" /></div>
      </SettingsRow>
      <SettingsRow
        v-if="signins.length && !onSource" label="Use a specific sign-in"
        :hint="pinned ? 'This agent always runs on this sign-in.' : `Off: it uses the sign-in in use for ${agent?.name ?? 'its harness'}${inUse ? ` (${inUse.name})` : ''}.`">
        <div class="flex items-center gap-2">
          <select
            v-if="pinned" :value="pinned" aria-label="Sign-in" data-testid="bot-signin-pin-select"
            class="h-8 max-w-56 min-w-0 rounded-lg border border-input bg-transparent px-2 text-[13px] outline-none focus:border-ring"
            @change="update({ account: ($event.target as HTMLSelectElement).value })">
            <option v-for="s in signins" :key="s.id" :value="s.id">{{ label(s) }}</option>
          </select>
          <input type="checkbox" class="switch" :checked="!!pinned" aria-label="Use a specific sign-in" data-testid="bot-signin-pin" @change="setPin(($event.target as HTMLInputElement).checked)" />
        </div>
      </SettingsRow>
    </div>
    <p v-if="error" class="mt-2 text-[13px] text-destructive">{{ error }}</p>
  </div>
</template>
