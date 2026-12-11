<script setup lang="ts">
// A bot's own settings, as a list of rows. Used on the bot settings page and on a project's
// settings page for its manager.
import type { ApprovalMode, Bot } from '@bosun/client'
import { BOT_COLORS, UiButton } from '@bosun/ui'
import { computed, ref, watch } from 'vue'
import { type HostConn, app } from '../store'
import SettingsRow from './SettingsRow.vue'

const props = defineProps<{ host: HostConn; bot: Bot }>()

const name = ref('')
const instructions = ref('')
const model = ref('')
const confirmDelete = ref(false)
const error = ref('')
watch(
  () => props.bot.id,
  () => {
    name.value = props.bot.name
    instructions.value = props.bot.instructions
    model.value = props.bot.model ?? ''
    confirmDelete.value = false
    error.value = ''
  },
  { immediate: true },
)

const MODES: { value: ApprovalMode; label: string }[] = [
  { value: 'ask', label: 'Ask' },
  { value: 'auto', label: 'Auto' },
  { value: 'never', label: 'Never ask' },
]
const accounts = computed(() => props.host.accounts.filter((a) => a.harness === props.bot.harness))

function update(patch: Record<string, string>): void {
  error.value = ''
  props.host.client.call('bot.update', { id: props.bot.id, ...patch }).catch((e: Error) => (error.value = e.message))
}

async function remove(): Promise<void> {
  if (!confirmDelete.value) {
    confirmDelete.value = true
    return
  }
  await props.host.client.call('bot.delete', { id: props.bot.id })
  app.sel = null
}

const FIELD = 'selectable h-8 w-full max-w-[280px] rounded-lg border border-input bg-transparent px-2.5 outline-none placeholder:text-faint-foreground focus:border-ring'
</script>

<template>
  <div data-testid="bot-settings">
    <div class="divide-y divide-border rounded-xl border border-border">
      <SettingsRow label="Name">
        <input v-model="name" :class="FIELD" aria-label="Bot name" data-testid="bot-settings-name" @change="name.trim() && update({ name })" />
      </SettingsRow>
      <SettingsRow v-if="!bot.project_id" label="Colour">
        <div class="flex gap-1.5" role="radiogroup" aria-label="Colour">
          <button
            v-for="c in BOT_COLORS" :key="c.hex" type="button" role="radio" :aria-checked="bot.colour === c.hex" :aria-label="c.name"
            class="grid size-7 place-items-center rounded-full border" :class="bot.colour === c.hex ? 'border-foreground' : 'border-transparent'" @click="update({ colour: c.hex })">
            <i class="size-4 rounded-full" :style="{ background: c.hex }" />
          </button>
        </div>
      </SettingsRow>
      <SettingsRow label="Instructions" hint="The bot's standing job. It reads this at the start of every turn." stacked>
        <textarea
          v-model="instructions" rows="6" data-testid="bot-instructions" aria-label="Instructions"
          class="selectable scroll w-full resize-y rounded-lg border border-input bg-transparent px-2.5 py-1.5 outline-none focus:border-ring"
          @change="update({ instructions })" />
      </SettingsRow>
      <SettingsRow label="Agent">
        <select :class="FIELD" :value="bot.harness" aria-label="Agent" data-testid="bot-harness" @change="update({ harness: ($event.target as HTMLSelectElement).value })">
          <option v-for="h in host.harnesses" :key="h" :value="h">{{ h }}</option>
        </select>
      </SettingsRow>
      <SettingsRow label="Model">
        <input v-model="model" placeholder="Default" :class="FIELD" aria-label="Model" data-testid="bot-model" @change="update({ model })" />
      </SettingsRow>
      <SettingsRow v-if="accounts.length" label="Account">
        <select :class="FIELD" :value="bot.account ?? ''" aria-label="Account" @change="update({ account: ($event.target as HTMLSelectElement).value })">
          <option value="">Default</option>
          <option v-for="a in accounts" :key="a.id" :value="a.id">{{ a.name }}</option>
        </select>
      </SettingsRow>
      <SettingsRow label="Approvals" hint="Whether the bot asks before it acts.">
        <div class="flex rounded-lg bg-secondary p-0.5" role="radiogroup" aria-label="Approvals">
          <button
            v-for="m in MODES" :key="m.value" type="button" role="radio" :aria-checked="bot.approval_mode === m.value" :data-mode="m.value"
            class="h-7 rounded-md px-3 text-[13px]" :class="bot.approval_mode === m.value ? 'bg-popover text-foreground' : 'text-muted-foreground'" @click="update({ approval_mode: m.value })">
            {{ m.label }}
          </button>
        </div>
      </SettingsRow>
    </div>
    <p v-if="error" class="mt-2 text-[13px] text-destructive">{{ error }}</p>
    <UiButton v-if="!bot.project_id" variant="destructive" size="sm" class="mt-4" data-testid="bot-delete" @click="remove">{{ confirmDelete ? 'Delete this bot and its chat' : 'Delete bot' }}</UiButton>
  </div>
</template>
