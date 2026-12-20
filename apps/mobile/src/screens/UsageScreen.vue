<script setup lang="ts">
// Usage: what this month and today cost on every host, per bot, with budgets and key balances.
import type { BotUsage, KeyBalance, UsageSummary } from '@bosun/client'
import { budgetBars, mergeSummaries, rangeBounds, tokens, usd } from '@bosun/ui/lib/cost'
import { computed, reactive, watch } from 'vue'
import { app } from '../store'

const state = reactive({
  loaded: false,
  summaries: {} as Record<string, UsageSummary>,
  /** By `host:bot`. */
  budgets: {} as Record<string, BotUsage>,
  balances: [] as { name: string; host: string; balance: KeyBalance }[],
})

async function load(): Promise<void> {
  const range = rangeBounds('month', '', '')
  const balances: typeof state.balances = []
  await Promise.all(
    app.hosts
      .filter((h) => h.state === 'open')
      .map(async (h) => {
        try {
          state.summaries[h.key] = await h.client.call('usage.summary', range)
          await Promise.all(h.bots.map(async (b) => (state.budgets[`${h.key}:${b.id}`] = await h.client.call('usage.bot', { id: b.id }))))
          for (const a of (await h.client.call('account.list')).filter((a) => a.kind === 'api' && a.provider === 'openrouter')) {
            balances.push({ name: a.name, host: h.info?.name ?? '', balance: await h.client.call('account.balance', { id: a.id }) })
          }
        } catch {
          // A host that drops mid-read keeps what it showed before.
        }
      }),
  )
  state.balances = balances
  state.loaded = true
}
watch(() => [app.usageTick, app.hosts.map((h) => h.state).join()], () => void load(), { immediate: true })

const sum = computed(() => mergeSummaries(app.hosts.flatMap((h) => state.summaries[h.key] ?? [])))
const today = computed(() => {
  const d = new Date()
  const key = `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, '0')}-${String(d.getDate()).padStart(2, '0')}`
  return sum.value?.days.find((b) => b.key === key) ?? null
})
const peak = computed(() => Math.max(0.0001, ...(sum.value?.days ?? []).map((d) => d.cost_usd + d.included_usd)))
/** Bots with a budget set, each with its bars. */
const budgets = computed(() =>
  app.hosts.flatMap((h) =>
    h.bots.flatMap((b) => {
      const u = state.budgets[`${h.key}:${b.id}`]
      const bars = u ? budgetBars(u.bot).filter((x) => x.limit) : []
      return bars.length ? [{ key: `${h.key}:${b.id}`, bot: b, bars }] : []
    }),
  ),
)
</script>

<template>
  <div class="scroll h-full overflow-y-auto" data-testid="usage">
    <header class="safe-top px-4"><h1 class="pt-3 pb-1 text-[28px] leading-[34px] font-medium">Usage</h1></header>
    <p v-if="!sum" class="px-4 pt-10 text-center text-muted-foreground">{{ state.loaded ? 'No host is connected.' : 'Reading usage…' }}</p>
    <template v-else>
      <section class="flex gap-8 px-4 pt-3">
        <div>
          <div class="text-[32px] leading-9 font-medium tabular-nums" data-testid="usage-month">{{ usd(sum.total.cost_usd) }}</div>
          <div class="text-[13px] text-muted-foreground">charged this month</div>
        </div>
        <div>
          <div class="text-[32px] leading-9 font-medium tabular-nums" data-testid="usage-today">{{ usd(today?.cost_usd ?? 0) }}</div>
          <div class="text-[13px] text-muted-foreground">today</div>
        </div>
      </section>
      <p class="px-4 pt-2 text-[14px] text-muted-foreground" data-testid="usage-included">
        Plus {{ usd(sum.total.included_usd) }} covered by subscriptions · {{ sum.total.calls.toLocaleString('en-US') }} calls · {{ tokens(sum.total.input_tokens + sum.total.output_tokens) }} tokens
      </p>

      <div class="mx-4 mt-4 flex h-20 items-end gap-[2px]" data-testid="usage-chart" aria-label="Cost per day this month">
        <div v-for="d in sum.days" :key="d.key" class="flex h-full min-w-0 flex-1 flex-col justify-end" data-testid="usage-bar" :data-day="d.key">
          <div class="rounded-t-[2px] bg-muted-foreground/35" :style="{ height: `${(d.included_usd / peak) * 100}%` }" />
          <div class="bg-foreground" :style="{ height: `${(d.cost_usd / peak) * 100}%` }" />
        </div>
      </div>

      <section v-if="budgets.length" class="pt-6" data-testid="usage-budgets">
        <h2 class="px-4 pb-1 text-[13px] text-muted-foreground">Budgets</h2>
        <div v-for="b in budgets" :key="b.key" class="px-4 py-2" data-testid="usage-budget" :data-bot="b.bot.name">
          <div v-for="bar in b.bars" :key="bar.label" :data-state="bar.state" data-testid="usage-budget-bar">
            <div class="flex items-baseline gap-2">
              <span class="min-w-0 flex-1 truncate">{{ b.bot.name }} <span class="text-[14px] text-muted-foreground">{{ bar.label.toLowerCase() }}</span></span>
              <span class="shrink-0 text-[14px] tabular-nums" :class="bar.state === 'over' ? 'text-destructive' : bar.state === 'warn' ? 'text-warning' : ''">{{ usd(bar.spent) }} of {{ usd(bar.limit) }}</span>
            </div>
            <div class="mt-1.5 mb-1 h-1.5 overflow-hidden rounded-full bg-secondary" role="progressbar" :aria-valuenow="Math.round(bar.share * 100)" aria-valuemin="0" aria-valuemax="100">
              <div class="h-full rounded-full" :class="bar.state === 'over' ? 'bg-destructive' : bar.state === 'warn' ? 'bg-warning' : 'bg-foreground'" :style="{ width: `${Math.min(100, bar.share * 100)}%` }" />
            </div>
          </div>
        </div>
      </section>

      <section class="pt-6" data-testid="usage-bots">
        <h2 class="px-4 pb-1 text-[13px] text-muted-foreground">By bot this month</h2>
        <p v-if="!sum.bots.length" class="px-4 py-2 text-[15px] text-muted-foreground">Nothing used yet this month.</p>
        <div v-for="r in sum.bots" :key="r.key" class="flex min-h-11 items-center gap-3 px-4 py-1" data-testid="usage-bot" :data-name="r.name">
          <span class="min-w-0 flex-1 truncate">{{ r.name }}</span>
          <span v-if="r.included_usd" class="shrink-0 text-[13px] text-muted-foreground tabular-nums">{{ usd(r.included_usd) }} in plan</span>
          <span class="w-20 shrink-0 text-right tabular-nums">{{ usd(r.cost_usd) }}</span>
        </div>
      </section>

      <section v-if="state.balances.length" class="pt-6" data-testid="usage-balances">
        <h2 class="px-4 pb-1 text-[13px] text-muted-foreground">OpenRouter</h2>
        <div v-for="b in state.balances" :key="`${b.host}:${b.name}`" class="px-4 py-2" data-testid="usage-balance">
          <div>{{ b.name }}</div>
          <div class="text-[14px] text-muted-foreground">
            <template v-if="b.balance.error">{{ b.balance.error }}</template>
            <template v-else>{{ usd(b.balance.usage_usd) }} used<template v-if="b.balance.limit_usd !== null"> of {{ usd(b.balance.limit_usd) }}, {{ usd(b.balance.remaining_usd) }} left</template><template v-else>, no limit on this key</template></template>
          </div>
        </div>
      </section>
      <p class="px-4 pt-6 pb-8 text-[13px] leading-[18px] text-faint-foreground">Charged: what a provider or an agent reported, or tokens at list price. Budgets do not count what a subscription covers. Set budgets in Bosun on your computer.</p>
    </template>
  </div>
</template>
