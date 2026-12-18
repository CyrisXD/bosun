<script setup lang="ts">
// Usage and budget of one bot or one project: what it spent today and this month, and the limits.
import type { BudgetState } from '@bosun/client'
import { onBeforeUnmount, ref, watch } from 'vue'
import { FIELD, LIST } from '../../lib/botEdit'
import { budgetBars, budgetWarning, usd } from '../../lib/usage'
import { type HostConn, app, onChanged } from '../../store'
import SettingsRow from '../SettingsRow.vue'
import Disclosure from './Disclosure.vue'

const props = defineProps<{ host: HostConn; scope: 'bot' | 'project'; scopeId: string; name: string }>()
const state = ref<BudgetState | null>(null)
const daily = ref('')
const monthly = ref('')
const error = ref('')
const shown = (n: number | null): string => (n ? String(n) : '')

async function load(fill = true): Promise<void> {
  const want = props.scopeId
  const s = await props.host.client.call('budget.get', { scope: props.scope, scope_id: want }).catch(() => null)
  if (!s || want !== props.scopeId) return
  state.value = s
  if (fill) [daily.value, monthly.value] = [shown(s.budget.daily_usd), shown(s.budget.monthly_usd)]
}
watch(() => [props.host.key, props.scope, props.scopeId], () => void load(), { immediate: true })
onBeforeUnmount(onChanged((hostKey, topic) => {
  if (topic === 'usage' && hostKey === props.host.key) void load(document.activeElement?.tagName !== 'INPUT')
}))

function amount(text: string): number | null {
  const n = Number(text.trim().replace(/^\$/, ''))
  return text.trim() && Number.isFinite(n) && n > 0 ? n : null
}
async function save(): Promise<void> {
  error.value = ''
  try {
    state.value = await props.host.client.call('budget.set', { scope: props.scope, scope_id: props.scopeId, daily_usd: amount(daily.value), monthly_usd: amount(monthly.value) })
    ;[daily.value, monthly.value] = [shown(state.value.budget.daily_usd), shown(state.value.budget.monthly_usd)]
  } catch (e) {
    error.value = (e as Error).message
  }
}
</script>

<template>
  <div data-testid="budget-section" :data-scope="scope" :data-state="state?.state">
    <div :class="LIST">
      <SettingsRow v-for="b in state ? budgetBars(state) : []" :key="b.label" :label="b.label" :hint="b.included ? `Plus ${usd(b.included)} covered by a subscription.` : undefined">
        <span class="tabular-nums" data-testid="budget-spent" :data-period="b.label">{{ usd(b.spent) }}<span v-if="b.limit" class="text-muted-foreground"> of {{ usd(b.limit) }}</span></span>
      </SettingsRow>
      <SettingsRow label="Daily budget" hint="US dollars. Empty: no limit.">
        <input v-model="daily" inputmode="decimal" placeholder="No limit" :class="FIELD" class="!w-28 text-right tabular-nums" aria-label="Daily budget in US dollars" data-testid="budget-daily" @change="save" />
      </SettingsRow>
      <SettingsRow label="Monthly budget" hint="US dollars a calendar month.">
        <input v-model="monthly" inputmode="decimal" placeholder="No limit" :class="FIELD" class="!w-28 text-right tabular-nums" aria-label="Monthly budget in US dollars" data-testid="budget-monthly" @change="save" />
      </SettingsRow>
    </div>
    <p v-if="budgetWarning(state, name)" class="mt-2 text-[13px]" :class="state?.state === 'over' ? 'text-destructive' : 'text-warning'" data-testid="budget-warning">{{ budgetWarning(state, name) }}</p>
    <div class="mt-2 flex flex-wrap items-start gap-x-4">
      <Disclosure class="min-w-0 flex-1" label="What happens at the limit">
        At 80% you get a warning. At 100% the next run waits for you to allow it, raise the budget or stop it. Only charged money counts, not what a subscription covers.
      </Disclosure>
      <button type="button" class="h-7 shrink-0 text-[13px] text-muted-foreground underline decoration-border underline-offset-2 hover:text-foreground" data-testid="budget-open-usage" @click="app.usageOpen = true">All usage</button>
    </div>
    <p v-if="error" class="mt-2 text-[13px] text-destructive">{{ error }}</p>
  </div>
</template>
