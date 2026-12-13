import { expect, test } from '@playwright/test'
import { launch, openSection, say, shot } from './helpers'

interface BotRow {
  id: string
  name: string
  harness: string
  model: string | null
  approval_mode: string
  settings: { effort: string }
}

test('the message box has quick controls for approvals, and one menu for agent, account, model and thinking', async () => {
  const t = await launch()
  const { page, rpc, app } = t
  try {
    const made = rpc<BotRow>('bot.create', { name: 'Atlas', colour: '#44e3ff', kind: 'personal' })
    rpc('bot.create', { name: 'Juno', colour: '#ff9d5c', kind: 'personal' })
    const bot = () => rpc<BotRow[]>('bot.list').find((b) => b.id === made.id)!
    await page.locator('[data-testid="bot-row"][data-bot="Atlas"]').click()

    // The controls sit inside the message box, under the text, and say what is set now.
    const box = page.getByTestId('composer-controls')
    const approval = page.getByTestId('quick-approval')
    const run = page.getByTestId('quick-run')
    await expect(approval).toHaveText('Ask')
    await expect(run).toHaveText(/fake.*Fake Deep.*Medium/)
    const field = await page.getByTestId('composer').boundingBox()
    const row = await box.boundingBox()
    expect(row!.y).toBeGreaterThanOrEqual(field!.y + field!.height - 1)
    await shot(page, 'composer-controls.png')

    // Approvals: each choice says what it does. Picking one saves it and gives the keyboard back.
    await approval.click()
    const modes = page.getByTestId('quick-approval-menu')
    await expect(modes.locator('[data-mode]')).toHaveCount(3)
    await expect(modes.locator('[data-mode="auto"]')).toContainText('What it still asks about comes to you.')
    await shot(page, 'composer-approvals.png')
    await modes.locator('[data-mode="never"]').click()
    await expect(approval).toHaveText('Never ask')
    await expect(approval).toHaveAttribute('data-value', 'never')
    await expect.poll(() => bot().approval_mode).toBe('never')
    await expect(page.getByTestId('composer')).toBeFocused()

    // By keyboard too: open, arrow to a choice, Enter.
    await approval.focus()
    await page.keyboard.press('Enter')
    await expect(modes).toBeVisible()
    await page.keyboard.press('ArrowDown')
    await page.keyboard.press('Enter')
    await expect.poll(() => bot().approval_mode).toBe('auto')
    await expect(approval).toHaveText('Auto')

    // What runs it, exactly: a new bot shows the model and level its agent runs, never "Default".
    await expect(run).toHaveText(/fake.*Fake Deep.*Medium/)
    await expect(run).toHaveAttribute('data-model', 'fake-deep')
    await expect(run).toHaveAttribute('data-thinking', 'medium')
    // One menu that opens upward, agent, then account, then model, then thinking.
    await run.click()
    const menu = page.getByTestId('quick-run-menu')
    const at = (await menu.boundingBox())!
    expect(at.y + at.height).toBeLessThanOrEqual((await run.boundingBox())!.y + 1)
    await expect(menu.locator('[data-col="agent"] [data-agent="fake"]')).toHaveAttribute('aria-pressed', 'true')
    await expect(menu.locator('[data-col="account"] [data-account=""]')).toContainText('Own sign-in')
    // The models are the agent's own list, and each one's thinking levels are its own.
    await expect(menu.locator('[data-model="fake-deep"]')).toContainText('Fake Deep')
    await expect(menu.locator('[data-model="fake-deep"]')).toHaveAttribute('aria-current', 'true')
    await expect(menu.locator('[data-model=""]')).toHaveCount(0)
    await menu.locator('[data-model="fake-quick"]').click()
    await expect(menu.getByTestId('quick-run-no-thinking')).toBeVisible()
    await expect.poll(() => bot().model).toBe('fake-quick')
    await menu.locator('[data-model="fake-deep"]').click()
    // Picking a model saves its level too: the one it runs at.
    await expect.poll(() => [bot().model, bot().settings.effort]).toEqual(['fake-deep', 'medium'])
    await expect(menu.locator('[data-col="effort"] [data-effort]')).toHaveText(['Low', 'Medium', 'High', 'Max'])
    await shot(page, 'composer-run.png')
    await page.evaluate(() => document.documentElement.setAttribute('data-theme', 'light'))
    await shot(page, 'composer-run-light.png')
    await page.evaluate(() => document.documentElement.setAttribute('data-theme', 'dark'))
    await menu.locator('[data-effort="high"]').click()
    await expect(menu).toBeHidden()
    await expect.poll(() => [bot().model, bot().settings.effort]).toEqual(['fake-deep', 'high'])
    await expect(run).toHaveText(/Fake Deep.*High/)
    await expect(page.getByTestId('composer')).toBeFocused()

    // A model that does not think: no level.
    await run.click()
    await menu.locator('[data-model="fake-quick"]').click()
    await expect.poll(() => [bot().model, bot().settings.effort]).toEqual(['fake-quick', ''])
    await page.keyboard.press('Escape')

    // The model list searches; arrow keys move the highlight; a name it does not have still works.
    await run.click()
    const input = page.getByTestId('quick-model-input')
    await input.fill('fake')
    await page.keyboard.press('ArrowDown')
    const second = menu.locator('[role="option"]').nth(1)
    await expect(second).toHaveAttribute('data-at', '1')
    await expect(second).toHaveAttribute('aria-selected', 'true')
    expect(await input.getAttribute('aria-activedescendant')).toBe(await second.getAttribute('id'))
    await input.fill('fake-2')
    await expect(menu.locator('[data-model="fake-2"]')).toContainText('Use this name')
    await page.keyboard.press('Enter')
    await expect.poll(() => bot().model).toBe('fake-2')
    // A name with no list of its own is offered every level there is.
    await menu.locator('[data-effort="high"]').click()
    await expect(menu).toBeHidden()
    await expect.poll(() => bot().settings.effort).toBe('high')
    // Escape closes the menu and changes nothing.
    await run.click()
    await input.fill('other')
    await page.keyboard.press('Escape')
    await expect(menu).toBeHidden()
    expect(bot().model).toBe('fake-2')

    // The next turn runs with what was picked.
    await say(page, '[[args]]')
    const reply = page.locator('[data-role="bot"][data-status="done"]').last()
    await expect(reply).toContainText('--model fake-2')
    await expect(reply).toContainText('--effort high')

    // The settings page has the same menu, and a change there shows here.
    await page.getByTestId('open-bot-settings').click()
    await openSection(page, 'agent')
    const runs = page.getByTestId('bot-run')
    await expect(runs).toHaveAttribute('data-model', 'fake-2')
    await expect(runs).toHaveAttribute('data-thinking', 'high')
    await runs.click()
    await page.getByTestId('bot-run-menu').locator('[data-effort="low"]').click()
    await expect(run).toHaveText(/Low/)
    await openSection(page, 'approvals')
    await expect(page.locator('[data-mode="auto"][role="radio"]')).toHaveAttribute('aria-checked', 'true')

    // Another agent: tried in the menu, with the model it runs picked, saved only when a model is picked.
    await run.click()
    await menu.locator('[data-agent="codex"]').click()
    await expect(menu.locator('[data-model="fake-codex-big"]')).toContainText('Fake Big')
    await expect(menu.locator('[data-model="fake-codex-big"]')).toHaveAttribute('aria-current', 'true')
    expect(bot().harness).toBe('fake')
    await menu.locator('[data-model="fake-codex-big"]').click()
    await expect.poll(() => [bot().harness, bot().model, bot().settings.effort]).toEqual(['codex', 'fake-codex-big', 'low'])
    await page.keyboard.press('Escape')
    await expect(run).toHaveAttribute('data-agent', 'codex')

    // Another bot has its own values.
    await page.locator('[data-testid="bot-row"][data-bot="Juno"]').click()
    await expect(approval).toHaveText('Ask')
    await expect(run).toHaveText(/fake.*Fake Deep.*Medium/)

    // In a narrow message box the menu chip keeps the model; nothing spills out.
    await app.evaluate(({ BrowserWindow }) => BrowserWindow.getAllWindows()[0]!.setSize(920, 640))
    await page.locator('[data-testid="bot-row"][data-bot="Atlas"]').click()
    if ((await page.getByTestId('toggle-panel').getAttribute('aria-pressed')) !== 'true') await page.getByTestId('toggle-panel').click()
    await expect.poll(async () => (await box.boundingBox())!.width).toBeLessThan(380)
    // A long model name is cut short; it does not push the others out.
    rpc('bot.update', { id: made.id, model: 'anthropic/claude-opus-4-5-20251101-with-a-very-long-name' })
    await expect(run).toHaveAttribute('data-model', /very-long-name/)
    await expect(approval).toHaveText('Auto')
    const send = await page.getByTestId('send').boundingBox()
    const last = await run.boundingBox()
    expect(last!.x + last!.width).toBeLessThanOrEqual(send!.x)
    await shot(page, 'composer-narrow.png')
    // The menu still fits the window.
    await run.click()
    const small = (await menu.boundingBox())!
    expect(small.x).toBeGreaterThanOrEqual(0)
    expect(small.x + small.width).toBeLessThanOrEqual(920)
    await page.keyboard.press('Escape')

    // A group has several bots, so its message box has no controls.
    const ids = rpc<BotRow[]>('bot.list').map((b) => b.id)
    rpc('group.create', { name: 'Crew', bot_ids: ids })
    await page.getByTestId('group-row').click()
    await expect(page.getByTestId('composer')).toBeVisible()
    await expect(box).toHaveCount(0)
  } finally {
    await t.close()
  }
})

test('a reply being made shows it is working, for how long, and (tools hidden) the step it is on', async () => {
  const t = await launch()
  const { page, rpc } = t
  try {
    rpc('bot.create', { name: 'Atlas', colour: '#44e3ff', kind: 'personal' })
    await page.locator('[data-testid="bot-row"][data-bot="Atlas"]').click()
    await say(page, '[[do:usage_record {"provider":"speechco","what":"speech","cost_usd":0.1}]] [[sleep:4000]]')
    const line = page.locator('[data-role="bot"][data-status="streaming"]').getByTestId('working-line')
    await expect(line).toContainText('Working')
    await expect(line).toContainText('usage_record')
    await expect(page.locator('[data-block="tools"]')).toHaveCount(0)
    // The time counts up while it works, and the word moves.
    const first = await line.getByTestId('working-time').textContent()
    await expect(line.getByTestId('working-time')).not.toHaveText(first!, { timeout: 3000 })
    expect(await line.locator('.working-shimmer').evaluate((e) => getComputedStyle(e).animationName)).toBe('working-sweep')
    await shot(page, 'working-line.png')
    // When the turn ends the line goes.
    await expect(page.locator('[data-role="bot"][data-status="done"]')).toHaveCount(1, { timeout: 15_000 })
    await expect(page.getByTestId('working-line')).toHaveCount(0)
  } finally {
    await t.close()
  }
})

test('a message sent while the bot is still replying says it is queued until its turn starts', async () => {
  const t = await launch()
  const { page, rpc } = t
  try {
    rpc('bot.create', { name: 'Atlas', colour: '#44e3ff', kind: 'personal' })
    await page.locator('[data-testid="bot-row"][data-bot="Atlas"]').click()
    await say(page, 'first [[sleep:3000]]')
    await expect(page.locator('[data-role="bot"][data-status="streaming"]')).toHaveCount(1)
    await expect(page.getByTestId('queued')).toHaveCount(0)
    await say(page, 'Is everything done?')
    const second = page.locator('[data-role="user"]').filter({ hasText: 'Is everything done?' })
    await expect(second.getByTestId('queued')).toBeVisible()
    await shot(page, 'queued.png')
    // Its turn starts once the first ends: no longer queued, and both get answers.
    await expect(page.locator('[data-role="bot"][data-status="done"]')).toHaveCount(2, { timeout: 15_000 })
    await expect(page.getByTestId('queued')).toHaveCount(0)
  } finally {
    await t.close()
  }
})

test('the menu offers the agent’s accounts, and each account only what it runs', async () => {
  const t = await launch()
  const { page, rpc } = t
  try {
    const made = rpc<BotRow & { account: string | null }>('bot.create', { name: 'Atlas', colour: '#44e3ff', kind: 'personal' })
    const work = rpc<{ id: string }>('account.add', { name: 'Work folder', harness: 'fake', kind: 'login', config_dir: '/tmp/bosun-e2e-work-folder' })
    const mac = rpc<{ id: string }>('account.add', { name: 'Splash here', harness: 'fake', kind: 'api', provider: 'splash', base_url: 'http://127.0.0.1:9', model: 'qwen-small' })
    const bot = () => rpc<(BotRow & { account: string | null })[]>('bot.list').find((b) => b.id === made.id)!
    await page.locator('[data-testid="bot-row"][data-bot="Atlas"]').click()

    const run = page.getByTestId('quick-run')
    const menu = page.getByTestId('quick-run-menu')
    await run.click()
    const accounts = menu.locator('[data-col="account"]')
    await expect(accounts.locator(`[data-account="${work.id}"]`)).toContainText('Work folder')
    await expect(accounts.locator(`[data-account="${mac.id}"]`)).toContainText('This Mac')
    await shot(page, 'composer-model-accounts.png')

    // A server on this Mac runs only its own model: not the agent's list, not every model there is.
    await accounts.locator(`[data-account="${mac.id}"]`).click()
    await expect(menu.locator('[data-model="qwen-small"]')).toBeVisible()
    await expect(menu.locator('[data-model="fake-deep"]')).toHaveCount(0)
    expect(bot().account).toBeNull()
    await expect(menu.locator('[data-model="qwen-small"]')).toHaveAttribute('aria-current', 'true')
    await menu.locator('[data-model="qwen-small"]').click()
    await expect.poll(() => [bot().account, bot().model]).toEqual([mac.id, 'qwen-small'])
    await page.keyboard.press('Escape')

    // Back on the agent's own sign-in, its own list again; a model picked there moves the bot.
    await run.click()
    await expect(accounts.locator(`[data-account="${mac.id}"] svg`)).toBeVisible()
    await accounts.locator('[data-account=""]').click()
    await menu.locator('[data-model="fake-deep"]').click()
    await expect.poll(() => [bot().account, bot().model]).toEqual([null, 'fake-deep'])
    await page.keyboard.press('Escape')

    // A sign-in folder is the agent's own list too.
    await run.click()
    await accounts.locator(`[data-account="${work.id}"]`).click()
    await menu.locator('[data-model="fake-quick"]').click()
    await expect.poll(() => [bot().account, bot().model]).toEqual([work.id, 'fake-quick'])
  } finally {
    await t.close()
  }
})
