<script setup lang="ts">
// Whether the bot asks before it acts, and the tools it may always or never use.
import type { ApprovalMode, Bot } from '@bosun/client'
import { UiButton } from '@bosun/ui'
import { X } from 'lucide-vue-next'
import { computed, ref, watch } from 'vue'
import { ADD, ICON, LIST, useBotEdit } from '../../lib/botEdit'
import type { HostConn } from '../../store'
import PickField from '../PickField.vue'
import SettingsRow from '../SettingsRow.vue'
import Segmented from './Segmented.vue'
import EmptyState from './EmptyState.vue'
import SettingsGroup from './SettingsGroup.vue'

const props = defineProps<{ host: HostConn; bot: Bot }>()
const { error, update } = useBotEdit(props)
const call = props.host.client.call.bind(props.host.client)

const MODES: { value: ApprovalMode; label: string; hint: string }[] = [
  { value: 'ask', label: 'Ask', hint: 'You get a card for every action that changes something.' },
  { value: 'auto', label: 'Auto', hint: 'Claude Code’s auto mode, Codex’s auto review or Antigravity’s Auto mode decides. What it still asks about comes to you.' },
  { value: 'never', label: 'Never ask', hint: 'Everything runs, except tools on the block list.' },
]
const rules = ref<{ tool: string; rule: string }[]>([])
const tool = ref('')
const rule = ref<'allow' | 'block'>('allow')

/** The agent's tools and any the bot asked for before, less those that have a rule. */
const known = ref<{ tool: string; note: string }[]>([])
const toolOptions = computed(() => known.value.filter((t) => !rules.value.some((r) => r.tool === t.tool)).map((t) => ({ value: t.tool, note: t.note })))
async function load(): Promise<void> {
  rules.value = await call('approval.rules', { bot_id: props.bot.id }).catch(() => [])
  known.value = await call('suggest.tools', { bot_id: props.bot.id }).catch(() => [])
}
async function setRule(name: string, value: string): Promise<void> {
  error.value = ''
  await call('approval.rule.set', { bot_id: props.bot.id, tool: name, rule: value }).catch((e: Error) => (error.value = e.message))
  await load()
}
async function add(): Promise<void> {
  if (!tool.value.trim()) return
  await setRule(tool.value.trim(), rule.value)
  tool.value = ''
}
watch(() => props.bot.id, load, { immediate: true })
</script>

<template>
  <div>
    <SettingsGroup>
      <div :class="LIST">
        <SettingsRow label="Mode" :hint="MODES.find((m) => m.value === bot.approval_mode)?.hint">
          <Segmented
            :model-value="bot.approval_mode" label="Approvals" :options="MODES.map((m) => ({ ...m, attrs: { 'data-mode': m.value } }))"
            @update:model-value="(v) => update({ approval_mode: v })" />
        </SettingsRow>
      </div>
    </SettingsGroup>

    <SettingsGroup title="Allow and block list" hint="Allowed tools never ask. Blocked tools never run, in any mode.">
    <div v-if="rules.length" :class="LIST" data-testid="approval-rules">
      <div v-for="r in rules" :key="r.tool" class="flex min-h-[52px] items-center gap-2 py-2 pr-2.5 pl-4" data-testid="approval-rule" :data-tool="r.tool" :data-rule="r.rule">
        <span class="selectable min-w-0 flex-1 truncate font-mono text-[13px]">{{ r.tool }}</span>
        <select class="h-7 rounded-lg border border-input bg-transparent pl-2 text-[13px] outline-none" :value="r.rule" :aria-label="`Rule for ${r.tool}`" @change="setRule(r.tool, ($event.target as HTMLSelectElement).value)">
          <option value="allow">Always allow</option>
          <option value="block">Block</option>
        </select>
        <button type="button" :class="ICON" :aria-label="`Remove rule for ${r.tool}`" data-testid="rule-remove" @click="setRule(r.tool, '')"><X :size="14" /></button>
      </div>
    </div>
    <EmptyState v-else text="No rules. Every tool follows the mode above." />
    <form :class="ADD" class="flex-wrap" @submit.prevent="add">
      <PickField v-model="tool" :options="toolOptions" label="Tool name" testid="rule-tool" placeholder="Pick a tool" mono />
      <select v-model="rule" class="h-8 shrink-0 rounded-lg border border-input bg-transparent pl-2.5 outline-none" aria-label="Rule" data-testid="rule-kind">
        <option value="allow">Always allow</option>
        <option value="block">Block</option>
      </select>
      <UiButton size="md" type="submit" data-testid="rule-add" :disabled="!tool.trim()">Add</UiButton>
    </form>
    </SettingsGroup>
    <p v-if="error" class="mt-2 text-[13px] text-destructive">{{ error }}</p>
  </div>
</template>
