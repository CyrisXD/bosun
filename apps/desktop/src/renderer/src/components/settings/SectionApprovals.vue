<script setup lang="ts">
// Whether the bot asks before it acts, and the tools it may always or never use.
import type { ApprovalMode, Bot } from '@bosun/client'
import { UiButton } from '@bosun/ui'
import { X } from 'lucide-vue-next'
import { ref, watch } from 'vue'
import { FIELD, LIST, useBotEdit } from '../../lib/botEdit'
import type { HostConn } from '../../store'
import SettingsRow from '../SettingsRow.vue'

const props = defineProps<{ host: HostConn; bot: Bot }>()
const { error, update } = useBotEdit(props)
const call = props.host.client.call.bind(props.host.client)

const MODES: { value: ApprovalMode; label: string; hint: string }[] = [
  { value: 'ask', label: 'Ask', hint: 'You get a card for every action that changes something.' },
  { value: 'auto', label: 'Auto', hint: 'A small model allows what is plainly part of your request. The rest comes to you.' },
  { value: 'never', label: 'Never ask', hint: 'Everything runs, except tools on the block list.' },
]
const rules = ref<{ tool: string; rule: string }[]>([])
const tool = ref('')
const rule = ref<'allow' | 'block'>('allow')

async function load(): Promise<void> {
  rules.value = await call('approval.rules', { bot_id: props.bot.id }).catch(() => [])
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
    <div :class="LIST">
      <SettingsRow label="Mode" :hint="MODES.find((m) => m.value === bot.approval_mode)?.hint">
        <div class="flex rounded-lg bg-secondary p-0.5" role="radiogroup" aria-label="Approvals">
          <button
            v-for="m in MODES" :key="m.value" type="button" role="radio" :aria-checked="bot.approval_mode === m.value" :data-mode="m.value"
            class="h-7 rounded-md px-3 text-[13px] whitespace-nowrap" :class="bot.approval_mode === m.value ? 'bg-popover text-foreground' : 'text-muted-foreground'" @click="update({ approval_mode: m.value })">
            {{ m.label }}
          </button>
        </div>
      </SettingsRow>
    </div>

    <h3 class="pt-8 pb-1.5 text-[13px] text-muted-foreground">Allow and block list</h3>
    <p class="pb-2 text-[13px] leading-[18px] text-muted-foreground">A tool on the allow list never asks. A tool on the block list never runs, in any mode.</p>
    <div v-if="rules.length" :class="LIST" data-testid="approval-rules">
      <div v-for="r in rules" :key="r.tool" class="flex min-h-11 items-center gap-3 py-1 pr-2 pl-4" data-testid="approval-rule" :data-tool="r.tool" :data-rule="r.rule">
        <span class="selectable min-w-0 flex-1 truncate font-mono text-[13px]">{{ r.tool }}</span>
        <select class="h-7 rounded-lg border border-input bg-transparent px-1.5 text-[13px] outline-none" :value="r.rule" :aria-label="`Rule for ${r.tool}`" @change="setRule(r.tool, ($event.target as HTMLSelectElement).value)">
          <option value="allow">Always allow</option>
          <option value="block">Block</option>
        </select>
        <button type="button" class="grid size-7 shrink-0 place-items-center rounded-lg text-muted-foreground hover:bg-accent hover:text-foreground" :aria-label="`Remove rule for ${r.tool}`" data-testid="rule-remove" @click="setRule(r.tool, '')"><X :size="14" /></button>
      </div>
    </div>
    <form class="flex items-center gap-2 pt-2" @submit.prevent="add">
      <input v-model="tool" placeholder="Tool name, like Bash or http_request" aria-label="Tool name" data-testid="rule-tool" :class="FIELD" class="font-mono text-[13px]" />
      <select v-model="rule" class="h-8 rounded-lg border border-input bg-transparent px-2 outline-none" aria-label="Rule" data-testid="rule-kind">
        <option value="allow">Always allow</option>
        <option value="block">Block</option>
      </select>
      <UiButton size="md" type="submit" data-testid="rule-add" :disabled="!tool.trim()">Add</UiButton>
    </form>
    <p v-if="error" class="mt-2 text-[13px] text-destructive">{{ error }}</p>
  </div>
</template>
