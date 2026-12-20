<script setup lang="ts">
// The Usage page: what every bot, project, model and provider used in a time range, what it cost
// where that is knowable, and where each cost comes from. Hosts are added up.
import type { UsageBucket } from '@bosun/client'
import { UiButton } from '@bosun/ui'
import { computed, ref, watch } from 'vue'
import { ALL_ACCOUNTS, RANGES, accountNames, exportCsv, loadUsage, mergeSummaries, pageHosts, tokens, usagePage, usd } from '../lib/usage'
import { fullTime } from '@bosun/ui/lib/time'
import { app } from '../store'
import ModalShell from './ModalShell.vue'

const open = computed({ get: () => app.usageOpen, set: (o) => (app.usageOpen = o) })
const sum = computed(() => mergeSummaries(Object.values(usagePage.summaries)))
const rangeLabel = computed(() => RANGES.find((r) => r.key === usagePage.range)?.label.toLowerCase() ?? '')

watch(open, (o) => o && void loadUsage())
watch([() => usagePage.range, () => usagePage.host, () => usagePage.account, () => usagePage.from, () => usagePage.to], () => open.value && void loadUsage())

// ---- the daily chart: one bar per day, charged money on subscription-covered use ----
const days = computed(() => sum.value?.days ?? [])
const peak = computed(() => Math.max(0.0001, ...days.value.map((d) => d.cost_usd + d.included_usd)))
const share = (n: number) => `${Math.max(n > 0 ? 2 : 0, (n / peak.value) * 100)}%`
function dayLabel(key: string): string {
  const [y, m, d] = key.split('-').map(Number)
  return new Date(y ?? 0, (m ?? 1) - 1, d ?? 1).toLocaleDateString(undefined, { day: 'numeric', month: 'short' })
}
const ticks = computed(() => {
  const n = days.value.length
  const picks = n <= 3 ? days.value.map((_, i) => i) : [0, Math.floor((n - 1) / 2), n - 1]
  return picks.map((i) => dayLabel(days.value[i]!.key))
})

const tables = computed<{ id: string; title: string; rows: UsageBucket[] }[]>(() => [
  { id: 'bots', title: 'By agent', rows: sum.value?.bots ?? [] },
  { id: 'projects', title: 'By project', rows: sum.value?.projects ?? [] },
  { id: 'models', title: 'By model', rows: sum.value?.models ?? [] },
  { id: 'providers', title: 'By provider', rows: sum.value?.providers ?? [] },
  { id: 'accounts', title: 'By account', rows: sum.value?.accounts ?? [] },
])
// One account picked: its own table would be a single row.
const shownTables = computed(() => tables.value.filter((t) => t.id !== 'accounts' || usagePage.account === ALL_ACCOUNTS))
const accounts = computed(() => accountNames())

// ---- accounts: OpenRouter balances and the limits the CLIs reported ----
const AGENT: Record<string, string> = { claude: 'Claude Code', codex: 'Codex', pi: 'Pi', antigravity: 'Antigravity' }
const balances = computed(() =>
  pageHosts().flatMap((h) =>
    h.accounts
      .filter((a) => a.kind === 'api' && a.provider === 'openrouter')
      .map((a) => ({ host: h, account: a, balance: usagePage.balances[`${h.key}:${a.id}`] ?? null })),
  ),
)
const limits = computed(() => pageHosts().flatMap((h) => (usagePage.limits[h.key] ?? []).map((l) => ({ host: h, limit: l }))))
function limitText(l: (typeof limits.value)[number]['limit']): string {
  const who = `${AGENT[l.harness] ?? l.harness}, ${l.account || 'default sign-in'}`
  const reset = l.resets_at ? `, resets ${fullTime(l.resets_at)}` : ''
  if (l.limited) return `${who}: usage limit reached${reset}`
  return l.used_percent !== null ? `${who}: ${Math.round(l.used_percent)}% of the limit used${reset}` : `${who}: not limited`
}

// ---- prices and export ----
const prices = computed(() => pageHosts().map((h) => ({ host: h, info: usagePage.prices[h.key] })).filter((p) => p.info))
const note = ref('')
async function refreshPrices(): Promise<void> {
  note.value = ''
  for (const h of pageHosts()) {
    try {
      usagePage.prices[h.key] = await h.client.call('prices.refresh')
    } catch (e) {
      note.value = (e as Error).message
    }
  }
}
async function save(): Promise<void> {
  note.value = ''
  try {
    const csv = await exportCsv()
    const day = new Date().toISOString().slice(0, 10)
    const path = await window.bosunShell.saveText(`bosun-usage-${day}.csv`, csv)
    if (path) note.value = `Saved to ${path}`
  } catch (e) {
    note.value = (e as Error).message
  }
}
const FIELD = 'h-8 rounded-lg border border-input bg-transparent px-2 text-[13px] outline-none focus:border-ring'
</script>

<template>
  <ModalShell v-model:open="open" title="Usage" width="min(1040px, 94vw)" top="5%" max-height="90vh">
    <div class="scroll flex max-h-[90vh] flex-col gap-5 overflow-y-auto p-6" data-testid="usage" :data-loading="usagePage.loading">
      <div class="flex flex-wrap items-center gap-2">
        <h2 class="mr-auto text-[17px] leading-6 font-medium">Usage</h2>
        <template v-if="usagePage.range === 'custom'">
          <input v-model="usagePage.from" type="date" :class="FIELD" aria-label="From" data-testid="usage-from" />
          <input v-model="usagePage.to" type="date" :class="FIELD" aria-label="To" data-testid="usage-to" />
        </template>
        <select v-model="usagePage.range" :class="FIELD" aria-label="Time range" data-testid="usage-range">
          <option v-for="r in RANGES" :key="r.key" :value="r.key">{{ r.label }}</option>
        </select>
        <select v-if="app.hosts.length > 1" v-model="usagePage.host" :class="FIELD" aria-label="Host" data-testid="usage-host">
          <option value="">All hosts</option>
          <option v-for="h in app.hosts" :key="h.key" :value="h.key">{{ h.info?.name ?? h.key }}</option>
        </select>
        <select v-model="usagePage.account" :class="FIELD" aria-label="Account" data-testid="usage-account">
          <option :value="ALL_ACCOUNTS">All accounts</option>
          <option value="">Default sign-in</option>
          <option v-for="a in accounts" :key="a" :value="a">{{ a }}</option>
        </select>
        <UiButton size="sm" data-testid="usage-export" @click="save">Export CSV</UiButton>
      </div>

      <template v-if="sum">
        <div class="flex flex-wrap items-end gap-x-8 gap-y-2">
          <div>
            <div class="text-[32px] leading-9 font-medium tabular-nums" data-testid="usage-total">{{ usd(sum.total.cost_usd) }}</div>
            <div class="text-[13px] text-muted-foreground">charged {{ rangeLabel }}</div>
          </div>
          <div>
            <div class="text-[17px] leading-6 tabular-nums" data-testid="usage-included">{{ usd(sum.total.included_usd) }}</div>
            <div class="text-[13px] text-muted-foreground">covered by subscriptions, at API prices</div>
          </div>
          <div>
            <div class="text-[17px] leading-6 tabular-nums" data-testid="usage-calls">{{ sum.total.calls.toLocaleString('en-US') }}</div>
            <div class="text-[13px] text-muted-foreground">
              calls · {{ tokens(sum.total.input_tokens) }} in, {{ tokens(sum.total.output_tokens) }} out, {{ tokens(sum.total.cache_tokens) }} cached
            </div>
          </div>
          <p v-if="sum.total.unknown_calls" class="basis-full text-[13px] text-muted-foreground" data-testid="usage-unknown">
            {{ sum.total.unknown_calls }} {{ sum.total.unknown_calls === 1 ? 'call has' : 'calls have' }} no known cost: the model is not in the price table.
          </p>
        </div>

        <figure class="rounded-xl border border-border px-4 pt-4 pb-3" data-testid="usage-chart" aria-label="Cost per day">
          <div class="flex h-32 items-end gap-[3px]">
            <div
              v-for="d in days" :key="d.key" class="flex h-full min-w-0 flex-1 flex-col justify-end" data-testid="usage-bar" :data-day="d.key" :data-cost="d.cost_usd.toFixed(4)"
              :title="`${dayLabel(d.key)}: ${usd(d.cost_usd)} charged, ${usd(d.included_usd)} covered by subscriptions, ${d.calls} calls`">
              <div class="rounded-t-[3px] bg-muted-foreground/35" :style="{ height: share(d.included_usd) }" />
              <div class="bg-foreground" :class="!d.included_usd && 'rounded-t-[3px]'" :style="{ height: share(d.cost_usd) }" />
            </div>
          </div>
          <figcaption class="mt-2 flex items-center text-xs text-faint-foreground">
            <span v-for="(t, i) in ticks" :key="i" class="flex-1" :class="i === ticks.length - 1 ? 'text-right' : i > 0 && 'text-center'">{{ t }}</span>
          </figcaption>
          <div class="mt-2 flex gap-4 text-xs text-muted-foreground">
            <span class="flex items-center gap-1.5"><i class="size-2 rounded-sm bg-foreground" />Charged</span>
            <span class="flex items-center gap-1.5"><i class="size-2 rounded-sm bg-muted-foreground/35" />Covered by a subscription</span>
          </div>
        </figure>

        <div class="grid grid-cols-2 gap-4 max-[860px]:grid-cols-1">
          <section v-for="t in shownTables" :key="t.id" class="min-w-0 rounded-xl border border-border" :data-testid="`usage-table-${t.id}`">
            <h3 class="px-4 pt-3 pb-2 font-medium">{{ t.title }}</h3>
            <p v-if="!t.rows.length" class="px-4 pb-3 text-[13px] text-muted-foreground">Nothing in this range.</p>
            <table v-else class="w-full table-fixed text-[13px]">
              <thead class="text-left text-xs text-faint-foreground">
                <tr>
                  <th class="px-4 pb-1.5 font-normal">Name</th>
                  <th class="w-14 pb-1.5 text-right font-normal">Calls</th>
                  <th class="w-20 pb-1.5 text-right font-normal">Tokens</th>
                  <th class="w-20 pb-1.5 text-right font-normal">Charged</th>
                  <th class="w-24 pr-4 pb-1.5 text-right font-normal">Subscription</th>
                </tr>
              </thead>
              <tbody class="tabular-nums">
                <tr v-for="r in t.rows.slice(0, 12)" :key="r.key" class="border-t border-border" data-testid="usage-row" :data-name="r.name">
                  <td class="selectable truncate px-4 py-1.5" :title="r.name">{{ r.name || 'Not named' }}</td>
                  <td class="py-1.5 text-right text-muted-foreground">{{ r.calls }}</td>
                  <td class="py-1.5 text-right text-muted-foreground">{{ tokens(r.input_tokens + r.output_tokens + r.cache_tokens) }}</td>
                  <td class="py-1.5 text-right" :title="r.unknown_calls ? `${r.unknown_calls} calls with no known cost` : undefined">{{ usd(r.cost_usd) }}</td>
                  <td class="py-1.5 pr-4 text-right text-muted-foreground">{{ usd(r.included_usd) }}</td>
                </tr>
              </tbody>
            </table>
          </section>
        </div>

        <section v-if="balances.length || limits.length" class="rounded-xl border border-border px-4 py-3" data-testid="usage-accounts">
          <h3 class="pb-1 font-medium">Accounts</h3>
          <p v-for="b in balances" :key="`${b.host.key}:${b.account.id}`" class="py-0.5 text-[13px]" data-testid="usage-balance" :data-account="b.account.name">
            <span>{{ b.account.name }}</span>
            <span class="text-muted-foreground">
              <template v-if="!b.balance"> · reading the balance…</template>
              <template v-else-if="b.balance.error"> · {{ b.balance.error }}</template>
              <template v-else>
                · {{ usd(b.balance.usage_usd) }} used<template v-if="b.balance.limit_usd !== null"> of {{ usd(b.balance.limit_usd) }}, {{ usd(b.balance.remaining_usd) }} left</template
                ><template v-else>, no limit on this key</template> · OpenRouter's own numbers, read {{ fullTime(b.balance.checked_at) }}
              </template>
            </span>
          </p>
          <p v-for="(l, i) in limits" :key="i" class="py-0.5 text-[13px] text-muted-foreground" data-testid="usage-limit" :data-limited="l.limit.limited">{{ limitText(l.limit) }}</p>
        </section>

        <footer class="text-[13px] leading-[18px] text-muted-foreground">
          <p>
            Every cost has a source. <b class="font-medium text-foreground">Reported</b>: the provider or the agent gave the amount.
            <b class="font-medium text-foreground">Estimated</b>: tokens times the list price. <b class="font-medium text-foreground">Subscription</b>: your plan covers it; the amount is what
            the API would have charged, and budgets do not count it.
          </p>
          <p class="mt-2 flex flex-wrap items-center gap-2" data-testid="usage-prices">
            <span v-for="p in prices" :key="p.host.key">
              Price table{{ app.hosts.length > 1 ? ` on ${p.host.info?.name ?? p.host.key}` : '' }}: {{ p.info!.models }} models, {{ p.info!.refreshed_at ? `refreshed ${fullTime(p.info!.refreshed_at)}` : `as of ${p.info!.date}` }}.
            </span>
            <UiButton size="xs" variant="ghost" data-testid="usage-refresh-prices" @click="refreshPrices">Refresh prices</UiButton>
          </p>
        </footer>
      </template>
      <p v-else class="py-10 text-center text-muted-foreground">{{ usagePage.loading ? 'Reading usage…' : usagePage.error || 'No host is connected.' }}</p>
      <p v-if="note" class="text-[13px] text-muted-foreground" data-testid="usage-note">{{ note }}</p>
    </div>
  </ModalShell>
</template>
