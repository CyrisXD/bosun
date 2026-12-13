// Usage and cost as the app holds it: the Usage page's state, and the small totals other views
// show (a message's cost on hover, a bot's budget bar, a worker's or a run's total).
import type { AccountLimit, BotUsage, KeyBalance, PriceInfo, UsageRow, UsageSummary, UsageTotal } from '@bosun/client'
import { reactive, watch } from 'vue'
import { type HostConn, app, onChanged, selectedBot, selectedChatId, selectedHost } from '../store'
import { type RangeKey, rangeBounds, usageCsv } from '@bosun/ui/lib/cost'

export * from '@bosun/ui/lib/cost'

// ---- the Usage page ----

export const ALL_ACCOUNTS = '\u0000all'

/** The range, with the account filter when one is picked. */
function pageRange(): { from: number; to: number; account?: string } {
  const range = rangeBounds(usagePage.range, usagePage.from, usagePage.to)
  return usagePage.account === ALL_ACCOUNTS ? range : { ...range, account: usagePage.account }
}

/** Every account the hosts shown know, by name, for the filter. */
export function accountNames(): string[] {
  return [...new Set(pageHosts().flatMap((h) => h.accounts.map((a) => a.name)))].sort()
}

export const usagePage = reactive({
  range: 'month' as RangeKey,
  from: '',
  to: '',
  /** Host key, or empty for all hosts. */
  host: '',
  /** Account name; empty = the agents' default sign-in; ALL_ACCOUNTS = every account. */
  account: ALL_ACCOUNTS as string,
  loading: false,
  error: '',
  summaries: {} as Record<string, UsageSummary>,
  /** By `host:account`. */
  balances: {} as Record<string, KeyBalance>,
  limits: {} as Record<string, AccountLimit[]>,
  prices: {} as Record<string, PriceInfo>,
})

export function pageHosts(): HostConn[] {
  return app.hosts.filter((h) => h.state === 'open' && (!usagePage.host || h.key === usagePage.host))
}

let loads = 0

export async function loadUsage(): Promise<void> {
  // Changing the range while a load is on its way starts another; only the newest may land.
  const load = ++loads
  const range = pageRange()
  usagePage.loading = true
  usagePage.error = ''
  const summaries: Record<string, UsageSummary> = {}
  await Promise.all(
    pageHosts().map(async (h) => {
      try {
        summaries[h.key] = await h.client.call('usage.summary', range)
        usagePage.limits[h.key] = await h.client.call('usage.limits')
        usagePage.prices[h.key] = await h.client.call('prices.info')
        for (const a of h.accounts.filter((a) => a.kind === 'api' && a.provider === 'openrouter')) {
          usagePage.balances[`${h.key}:${a.id}`] = await h.client.call('account.balance', { id: a.id })
        }
      } catch (e) {
        usagePage.error = (e as Error).message
      }
    }),
  )
  if (load !== loads) return
  usagePage.summaries = summaries
  usagePage.loading = false
}

/** Every row of the range on the hosts shown, as CSV. */
export async function exportCsv(): Promise<string> {
  const range = pageRange()
  const rows: (UsageRow & { host: string })[] = []
  const names = new Map<string, string>()
  for (const h of pageHosts()) {
    for (const b of h.bots) names.set(b.id, b.name)
    for (const p of h.projects) names.set(p.id, p.name)
    const list = await h.client.call('usage.list', range)
    rows.push(...list.map((r) => ({ ...r, host: h.info?.name ?? h.key })))
  }
  return usageCsv(rows, names)
}

// ---- small totals for other views ----

export const live = reactive({
  /** Per message of the chat on screen. */
  messages: {} as Record<string, UsageTotal>,
  /** The selected bot's spending and budgets. */
  bot: null as BotUsage | null,
  /** Per worker and per routine run of the selected host. */
  workers: {} as Record<string, UsageTotal>,
  runs: {} as Record<string, UsageTotal>,
})

const byId = (list: UsageTotal[]): Record<string, UsageTotal> => Object.fromEntries(list.map((t) => [t.id, t]))

async function reloadLive(): Promise<void> {
  const host = selectedHost.value
  const bot = selectedBot.value
  const chat = selectedChatId.value
  if (!host || host.state !== 'open') return
  const c = host.client
  const [messages, usage, workers, runs] = await Promise.all([
    chat ? c.call('usage.by', { key: 'message', chat_id: chat }).catch(() => null) : null,
    bot ? c.call('usage.bot', { id: bot.id }).catch(() => null) : null,
    c.call('usage.by', { key: 'worker' }).catch(() => null),
    c.call('usage.by', { key: 'run' }).catch(() => null),
  ])
  if (selectedHost.value !== host || selectedChatId.value !== chat) return
  live.messages = messages ? byId(messages) : {}
  live.bot = bot && selectedBot.value?.id === bot.id ? usage : null
  if (workers) live.workers = byId(workers)
  if (runs) live.runs = byId(runs)
}

let timer = 0
function soon(): void {
  window.clearTimeout(timer)
  timer = window.setTimeout(() => void reloadLive(), 150)
}
watch([() => app.sel?.host, () => selectedBot.value?.id, selectedChatId, () => selectedHost.value?.state], soon, { immediate: true })
onChanged((hostKey, topic) => {
  if (topic !== 'usage' && topic !== '*') return
  if (hostKey === app.sel?.host) soon()
  if (app.usageOpen) void loadUsage()
})
