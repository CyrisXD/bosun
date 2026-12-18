<script setup lang="ts">
// The quick controls under the message field: how the bot asks, and what runs it (agent, model
// and how hard it thinks, in one menu; the model says where it runs). Each is the same value its settings page holds.
// Approvals count from the bot's next action, even in a turn that is running; agent, model and thinking from its next turn.
import type { ApprovalMode, Bot } from '@bosun/client'
import { Check, ChevronDown, ShieldAlert, ShieldCheck } from 'lucide-vue-next'
import { DropdownMenuContent, DropdownMenuItem, DropdownMenuPortal, DropdownMenuRoot, DropdownMenuTrigger } from 'reka-ui'
import { computed, ref, watch } from 'vue'
import { useBotEdit } from '../lib/botEdit'
import RunPicker from './RunPicker.vue'
import type { HostConn } from '../store'

const props = defineProps<{ host: HostConn; bot: Bot }>()
/** A menu closed: the message field takes the keyboard back. */
const emit = defineEmits<{ done: [] }>()
const { error, update } = useBotEdit(props)
// An error belongs to the bot it was about.
watch(() => props.bot.id, () => (error.value = ''))

const MODES: { value: ApprovalMode; label: string; hint: string }[] = [
  { value: 'ask', label: 'Ask', hint: 'A card for every action that changes something.' },
  { value: 'auto', label: 'Auto', hint: 'The harness’s own auto mode decides. What it still asks about comes to you.' },
  { value: 'never', label: 'Never ask', hint: 'Everything runs, except tools on the block list.' },
]
const mode = computed(() => MODES.find((m) => m.value === props.bot.approval_mode) ?? MODES[0]!)
const offline = computed(() => props.host.state !== 'open')

function saveRun(p: { harness: string; source: string; model: string; effort: string }): void {
  const same = p.harness === props.bot.harness && p.source === (props.bot.source ?? '') && p.model === (props.bot.model ?? '') && p.effort === props.bot.settings.effort
  if (same) return
  // Another agent's sign-ins are not this one's: a pin goes with the agent it was for.
  const pin = p.harness === props.bot.harness ? {} : { account: '' }
  void update({ harness: p.harness, source: p.source, model: p.model, ...pin, settings: { ...props.bot.settings, effort: p.effort } })
}

const CHIP =
  'flex h-7 min-w-0 cursor-default items-center gap-1.5 rounded-lg px-2 text-[13px] text-muted-foreground outline-none hover:bg-accent hover:text-foreground focus-visible:ring-1 focus-visible:ring-ring disabled:pointer-events-none disabled:opacity-50 data-[state=open]:bg-accent data-[state=open]:text-foreground'
const CARET = 'shrink-0 text-faint-foreground @max-[380px]:hidden'
const BOX = 'no-drag z-50 rounded-xl border border-border bg-popover p-1 text-[13px] outline-none'
const HEAD = 'px-2.5 pt-1.5 pb-1 text-xs text-faint-foreground'
const ITEM = 'flex min-h-8 cursor-default items-center gap-2 rounded-lg px-2.5 py-1 outline-none data-[highlighted]:bg-accent'
const root = ref<HTMLElement | null>(null)
// `/approvals`, `/model` and `/thinking` in the message field open these menus.
const approvalsOpen = ref(false)
const run = ref<InstanceType<typeof RunPicker> | null>(null)
defineExpose({
  open(which: 'approvals' | 'run'): void {
    if (offline.value) return
    if (which === 'approvals') approvalsOpen.value = true
    else run.value?.show()
  },
})
function closed(e: Event): void {
  e.preventDefault()
  // A click on another field closed the list: that field keeps the keyboard.
  const now = document.activeElement
  if (now && now !== document.body && !root.value?.contains(now) && !now.closest('[data-quick-menu]')) return
  emit('done')
}
</script>

<template>
  <div ref="root" class="@container min-w-0 flex-1" data-testid="composer-controls">
    <div class="flex h-8 min-w-0 items-center gap-0.5">
      <DropdownMenuRoot v-model:open="approvalsOpen">
        <DropdownMenuTrigger
          :class="[CHIP, 'shrink-0', mode.value === 'never' && 'text-warning hover:text-warning data-[state=open]:text-warning']" :disabled="offline" :aria-label="`Approvals: ${mode.label}`" title="Approvals"
          data-testid="quick-approval" :data-value="mode.value">
          <component :is="mode.value === 'never' ? ShieldAlert : ShieldCheck" :size="14" :stroke-width="1.75" class="shrink-0" />
          <span class="truncate">{{ mode.label }}</span>
          <ChevronDown :size="12" :class="CARET" />
        </DropdownMenuTrigger>
        <DropdownMenuPortal>
          <DropdownMenuContent side="top" align="start" :side-offset="6" :class="[BOX, 'w-72']" data-testid="quick-approval-menu" data-quick-menu @close-auto-focus="closed">
            <div :class="HEAD">Approvals</div>
            <DropdownMenuItem v-for="m in MODES" :key="m.value" :class="[ITEM, 'items-start']" :data-mode="m.value" @select="m.value !== bot.approval_mode && update({ approval_mode: m.value })">
              <span class="min-w-0 flex-1">
                <span class="block leading-5">{{ m.label }}</span>
                <span class="block text-xs leading-4 text-muted-foreground">{{ m.hint }}</span>
              </span>
              <Check v-if="m.value === bot.approval_mode" :size="14" class="mt-[3px] shrink-0 text-muted-foreground" />
            </DropdownMenuItem>
          </DropdownMenuContent>
        </DropdownMenuPortal>
      </DropdownMenuRoot>

      <RunPicker ref="run" :host="host" :bot="bot" :disabled="offline" @save="saveRun" @closed="closed" />
    </div>
    <p v-if="error" class="truncate px-2 pb-0.5 text-xs text-destructive" role="alert" :title="error" data-testid="quick-error">{{ error }}</p>
  </div>
</template>
