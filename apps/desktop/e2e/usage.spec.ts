import { expect, test } from '@playwright/test'
import { type ChildProcess, execFileSync, spawn } from 'node:child_process'
import { existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { launch, openSection, ROOT, say, shot, openMode } from './helpers'

const BIN = join(ROOT, 'target/debug')
const DAY = 86_400_000

/** A second daemon with its own home, as another machine would run. */
async function secondDaemon(name: string): Promise<{ home: string; rpc: <T>(m: string, p?: unknown) => T; link: () => string; stop: () => void }> {
  const dir = mkdtempSync(join(tmpdir(), 'bosun-e2e-host-'))
  const home = join(dir, 'home')
  const child: ChildProcess = spawn(join(BIN, 'bosund'), [], {
    stdio: 'ignore',
    env: {
      ...(process.env as Record<string, string>),
      BOSUN_HOME: home,
      BOSUN_PORT: '0',
      BOSUN_HOST_NAME: name,
      BOSUN_FAKE_HARNESS: join(BIN, 'bosun-fake-harness'),
      BOSUN_FAKE_STATE: join(dir, 'fake'),
      BOSUN_DEFAULT_HARNESS: 'fake',
      BOSUN_VAULT_KEY: 'file',
      BOSUN_PRICE_URL: 'off',
    },
  })
  for (let i = 0; i < 100 && !existsSync(join(home, 'daemon.json')); i++) await new Promise((r) => setTimeout(r, 100))
  const cli = (args: string[]) => execFileSync(join(BIN, 'bosun'), ['--home', home, ...args], { encoding: 'utf8', stdio: ['ignore', 'pipe', 'ignore'] })
  return {
    home,
    rpc: <T>(method: string, params: unknown = {}) => JSON.parse(cli(['rpc', method, JSON.stringify(params)])) as T,
    link: () => cli(['pair']).trim(),
    stop: () => {
      child.kill()
      rmSync(dir, { recursive: true, force: true })
    },
  }
}

interface Seed {
  daysAgo: number
  bot: string
  project?: string
  harness: string
  provider: string
  model: string
  input: number
  output: number
  cost: number
  source: string
  account?: string
}
/** Usage from earlier days, written straight into a host's database: a turn can only be made today. */
function seed(home: string, rows: Seed[]): void {
  const noon = new Date().setHours(12, 0, 0, 0)
  const values = rows.map(
    (r, i) =>
      `('seed_${i}', ${noon - r.daysAgo * DAY}, '${r.bot}', '${r.project ?? ''}', '${r.harness}', '${r.provider}', '${r.model}', ${r.input}, ${r.output}, ${r.cost}, '${r.source}', '${r.account ?? ''}')`,
  )
  execFileSync('sqlite3', [
    join(home, 'bosun.db'),
    `INSERT INTO usage (id, at, bot_id, project_id, harness, provider, model, input_tokens, output_tokens, cost_usd, source, account) VALUES ${values.join(', ')};`,
  ])
}

test('usage and cost: the Usage page, a budget bar and the over-budget card', async () => {
  const tmp = mkdtempSync(join(tmpdir(), 'bosun-e2e-usage-'))
  const repo = join(tmp, 'harbor')
  mkdirSync(repo)
  const git = (...args: string[]) =>
    execFileSync('git', ['-C', repo, '-c', 'user.name=Test', '-c', 'user.email=test@example.invalid', ...args], { encoding: 'utf8' })
  git('init', '-q', '-b', 'main')
  writeFileSync(join(repo, 'README.md'), '# harbor\n')
  git('add', '-A')
  git('commit', '-q', '-m', 'first')

  const t = await launch()
  const mini = await secondDaemon('Mini')
  const { page, rpc } = t
  try {
    const ada = rpc<{ id: string }>('bot.create', { name: 'Ada', colour: '#44e3ff', kind: 'personal' })
    const penny = rpc<{ id: string }>('bot.create', { name: 'Penny', colour: '#ff7ab6', kind: 'personal' })
    const harbor = rpc<{ project: { id: string }; bot: { id: string } }>('project.add', { path: repo, name: 'Harbor', colour: '#3d8bff', hello: false })
    const brook = mini.rpc<{ id: string }>('bot.create', { name: 'Brook', colour: '#ffb86b', kind: 'personal' })

    // Nine earlier days on this host, one on the other. Charged: 0.2 × (1..9) + 9 × 0.15 = 10.35.
    // Covered by a subscription: 0.5 × 9 + 0.1 × (1..9) = 9.00.
    const earlier: Seed[] = []
    for (let d = 1; d <= 9; d++) {
      earlier.push({ daysAgo: d, bot: ada.id, harness: 'claude', provider: 'anthropic', model: 'claude-test-1', input: 12_000, output: 3_000, cost: 0.5 + 0.1 * d, source: 'included' })
      earlier.push({ daysAgo: d, bot: penny.id, harness: 'claude', provider: 'openrouter', model: 'acme/fast-1', input: 8_000, output: 2_000, cost: 0.2 * d, source: 'reported', account: 'Router' })
      earlier.push({ daysAgo: d, bot: harbor.bot.id, project: harbor.project.id, harness: 'codex', provider: 'openai', model: 'gpt-test-1', input: 5_000, output: 1_000, cost: 0.15, source: 'estimated' })
    }
    seed(join(t.home, 'home'), earlier)
    seed(mini.home, [{ daysAgo: 1, bot: brook.id, harness: 'claude', provider: 'openrouter', model: 'acme/fast-1', input: 4_000, output: 900, cost: 2, source: 'reported' }])

    // ---- a turn's cost, and where it comes from, on the message ----
    await page.locator('[data-testid="bot-row"][data-bot="Ada"]').click()
    await say(page, 'hello [[usage:{"total_cost_usd":0.42,"usage":{"input_tokens":1200,"output_tokens":300}}]]')
    const reply = page.locator('[data-role="bot"][data-status="done"]').last()
    await expect(reply).toHaveAttribute('data-cost', '0.42')
    // No native title popup over messages; the cost stays as data on the row.
    await expect(page.locator('[data-role="bot"][title], [data-role="user"][title]')).toHaveCount(0)
    const panel = page.getByTestId('panel')
    // The Usage fold's row says what was charged; a subscription's turn costs nothing here.
    await expect(panel.locator('[data-testid="panel-section"][data-section="usage"]').getByTestId('fold-summary')).toHaveText('$0.00 this month')
    await openSection(page, 'usage')
    const today = panel.locator('[data-testid="budget-section"][data-scope="bot"] [data-testid="budget-spent"][data-period="Today"]')
    await expect(today).toHaveText('$0.00')

    // ---- a budget, set in the agent's settings ----
    await page.locator('[data-testid="bot-row"][data-bot="Penny"]').click()
    await openSection(page, 'usage')
    await expect(page.getByTestId('budget-section')).toHaveAttribute('data-state', 'ok')
    await page.getByTestId('budget-daily').fill('1')
    await page.getByTestId('budget-daily').blur()
    await expect.poll(() => rpc<{ budget: { daily_usd: number | null } }>('budget.get', { scope: 'bot', scope_id: penny.id }).budget.daily_usd).toBe(1)
    await expect(page.locator('[data-testid="budget-spent"][data-period="This month"]')).toHaveText('$9.00')
    await openMode(page, 'overview')

    // 85% of it: a quiet warning in the panel, and the turn still runs.
    await say(page, 'Read it aloud [[do:usage_record {"provider":"speechco","what":"speech","quantity":1200,"unit":"characters","cost_usd":0.85}]]')
    const budget = panel.locator('[data-testid="budget-section"][data-scope="bot"]')
    await expect(budget).toHaveAttribute('data-state', 'warn')
    await expect(today).toHaveText('$0.85 of $1.00')
    await expect(budget.getByTestId('budget-warning')).toHaveText("Penny has spent 85% of today's budget.")

    // Over it: the next turn waits behind a card.
    await say(page, 'And this [[do:usage_record {"provider":"speechco","what":"speech","cost_usd":0.3}]]')
    await expect(budget).toHaveAttribute('data-state', 'over')
    await expect(budget.getByTestId('budget-warning')).toContainText("over today's budget")
    await say(page, 'one more thing')
    const card = page.locator('[data-block="budget"]')
    await expect(card.getByTestId('budget-card-text')).toContainText('Penny has spent $1.15 of its $1.00 budget for today')
    await expect(card.getByTestId('budget-raise')).toHaveText('Raise budget to $2.00')
    await shot(page, 'm16-budget-card.png')
    await card.getByTestId('budget-once').click()
    await expect(card.getByTestId('budget-decision')).toHaveText('Allowed once')
    await expect(page.locator('[data-role="bot"]').last()).toContainText('You said: one more thing')

    // ---- API keys as model sources: the key comes from the vault, and no real provider is called ----
    const router = rpc<{ id: string }>('vault.add', { kind: 'api_key', name: 'Router key', origin: 'http://127.0.0.1:9', secret: 'fake-secret' })
    rpc('account.add', { name: 'Router', harness: '', kind: 'api', provider: 'openrouter', base_url: 'http://127.0.0.1:9', vault_key: router.id, model: 'acme/fast-1' })
    rpc('vault.add', { kind: 'api_key', name: 'Work key', origin: 'https://api.anthropic.com', secret: 'fake-secret-2' })
    await page.getByTestId('open-settings').click()
    await page.locator('[data-settings-tab="harnesses"]').click()
    await page.getByTestId('model-source-add-key').click()
    await page.getByTestId('key-provider').selectOption('anthropic')
    await page.getByTestId('key-vault').selectOption({ label: 'Work key' })
    await page.getByTestId('key-add').click()
    const sources = page.getByTestId('model-source')
    await expect(sources.filter({ hasText: 'Anthropic API key' })).toContainText('key: Work key')
    await expect(sources.filter({ hasText: 'Router' })).toContainText('key: Router key')
    await expect(page.getByTestId('settings')).not.toContainText('fake-secret')

    // ---- the other host joins ----
    await page.locator('[data-settings-tab="hosts"]').click()
    await t.app.evaluate(({ clipboard }, text) => clipboard.writeText(text), mini.link())
    await page.getByTestId('host-add').click()
    await expect(page.locator('[data-testid="host-row"][data-host="Mini"]')).toContainText('Online')
    await page.keyboard.press('Escape')

    // ---- the Usage page ----
    await page.getByTestId('open-usage').click()
    const usage = page.getByTestId('usage')
    await usage.getByTestId('usage-range').selectOption('30d')
    // Charged: 10.35 seeded here, 1.15 today, 2.00 on the other host.
    await expect(usage.getByTestId('usage-total')).toHaveText('$13.50')
    await expect(usage.getByTestId('usage-included')).toHaveText('$9.42')
    await expect(usage.getByTestId('usage-bar')).toHaveCount(30)
    const day = (ago: number): string => {
      const d = new Date(Date.now() - ago * DAY)
      return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, '0')}-${String(d.getDate()).padStart(2, '0')}`
    }
    await expect(usage.locator(`[data-testid="usage-bar"][data-day="${day(0)}"]`)).toHaveAttribute('data-cost', '1.1500')
    await expect(usage.locator(`[data-testid="usage-bar"][data-day="${day(1)}"]`)).toHaveAttribute('data-cost', '2.3500')
    await expect(usage.locator(`[data-testid="usage-bar"][data-day="${day(20)}"]`)).toHaveAttribute('data-cost', '0.0000')
    const names = (table: string): Promise<(string | null)[]> =>
      usage.getByTestId(`usage-table-${table}`).getByTestId('usage-row').evaluateAll((rows) => rows.map((r) => r.getAttribute('data-name')))
    await expect.poll(() => names('bots')).toEqual(['Penny', 'Ada', 'Brook', 'Harbor'])
    await expect.poll(() => names('projects')).toEqual(['No project', 'Harbor'])
    await expect.poll(() => names('providers')).toEqual(['openrouter', 'anthropic', 'openai', 'speechco'])
    const row = (table: string, name: string) => usage.getByTestId(`usage-table-${table}`).locator(`[data-testid="usage-row"][data-name="${name}"]`)
    await expect(row('bots', 'Penny')).toContainText('$10.15')
    await expect(row('models', 'acme/fast-1')).toContainText('$11.00')
    await expect(row('models', 'speech')).toContainText('$1.15')
    await expect(row('projects', 'Harbor')).toContainText('$1.35')
    await expect(usage.locator('[data-testid="usage-balance"][data-account="Router"]')).toBeVisible()
    await shot(page, 'm16-usage.png')

    // Filters: one host, then one day.
    const hostKey = async (name: string): Promise<string> =>
      (await usage.getByTestId('usage-host').locator('option', { hasText: name }).getAttribute('value')) ?? ''
    await usage.getByTestId('usage-host').selectOption(await hostKey('Mini'))
    await expect(usage.getByTestId('usage-total')).toHaveText('$2.00')
    await expect.poll(() => names('bots')).toEqual(['Brook'])
    await usage.getByTestId('usage-host').selectOption(await hostKey('Studio'))
    await expect(usage.getByTestId('usage-total')).toHaveText('$11.50')
    await usage.getByTestId('usage-range').selectOption('today')
    await expect(usage.getByTestId('usage-total')).toHaveText('$1.15')
    await expect(usage.getByTestId('usage-included')).toHaveText('$0.42')
    await expect(usage.getByTestId('usage-bar')).toHaveCount(1)
    await usage.getByTestId('usage-range').selectOption('custom')
    await usage.getByTestId('usage-from').fill(day(3))
    await usage.getByTestId('usage-to').fill(day(2))
    // Two days: Penny 0.6 + 0.4, Harbor 0.15 twice.
    await expect(usage.getByTestId('usage-total')).toHaveText('$1.30')
    await expect(usage.getByTestId('usage-bar')).toHaveCount(2)

    // By account, and one account at a time: Penny's OpenRouter use went through Router.
    await usage.getByTestId('usage-host').selectOption('')
    await usage.getByTestId('usage-range').selectOption('30d')
    await expect(usage.getByTestId('usage-total')).toHaveText('$13.50')
    await expect.poll(() => names('accounts')).toEqual(['Default sign-in', 'Router'])
    await usage.getByTestId('usage-account').selectOption('Router')
    await expect(usage.getByTestId('usage-total')).toHaveText('$9.00')
    await expect.poll(() => names('bots')).toEqual(['Penny'])
    await expect(usage.getByTestId('usage-table-accounts')).toHaveCount(0)
    await shot(page, 'usage-by-account.png')
    await usage.getByTestId('usage-account').selectOption({ label: 'Default sign-in' })
    await expect(usage.getByTestId('usage-total')).toHaveText('$4.50')
    await usage.getByTestId('usage-account').selectOption({ label: 'All accounts' })
    await expect(usage.getByTestId('usage-total')).toHaveText('$13.50')

    // CSV export: every row of the range on the hosts shown, with names instead of ids.
    await usage.getByTestId('usage-export').click()
    await expect(usage.getByTestId('usage-note')).toContainText('Saved to')
    const saved = join(t.home, 'saved')
    const file = readdirSync(saved).find((f) => /^bosun-usage-\d{4}-\d{2}-\d{2}\.csv$/.test(f))
    expect(file).toBeTruthy()
    const lines = readFileSync(join(saved, file!), 'utf8').trimEnd().split('\n')
    expect(lines[0]).toMatch(/^time,host,agent,project,harness,provider,account,model,/)
    const cells = lines.slice(1).map((l) => l.split(','))
    expect(cells.filter((c) => c[1] === 'Mini').map((c) => [c[2], c[12], c[13]])).toEqual([['Brook', '2', 'reported']])
    expect(cells.filter((c) => c[3] === 'Harbor')).toHaveLength(9)
    expect(cells.filter((c) => c[13] === 'reported_by_bot').map((c) => [c[2], c[5], c[12], c[15]])).toEqual([
      ['Penny', 'speechco', '0.85', 'speech'],
      ['Penny', 'speechco', '0.3', 'speech'],
    ])
    const charged = cells.filter((c) => c[13] !== 'included').reduce((n, c) => n + Number(c[12]), 0)
    expect(charged).toBeCloseTo(13.5, 6)
  } finally {
    await t.close()
    mini.stop()
    rmSync(tmp, { recursive: true, force: true })
  }
})
