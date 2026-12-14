import { expect, test } from '@playwright/test'
import { launch, openSection, say, shot, openMode } from './helpers'

interface BotRow {
  id: string
  name: string
  harness: string
  model: string | null
  approval_mode: string
  settings: { effort: string }
}

test('the message box has quick controls for approvals, and one menu for agent, model and thinking', async () => {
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
    await expect(run).toHaveText(/Fake agent.*Fake Deep.*Medium/)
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
    await expect(run).toHaveText(/Fake agent.*Fake Deep.*Medium/)
    await expect(run).toHaveAttribute('data-model', 'fake-deep')
    await expect(run).toHaveAttribute('data-thinking', 'medium')
    // One menu that opens upward: agent, then model (by where it runs), then thinking.
    await run.click()
    const menu = page.getByTestId('quick-run-menu')
    const at = (await menu.boundingBox())!
    expect(at.y + at.height).toBeLessThanOrEqual((await run.boundingBox())!.y + 1)
    await expect(menu.locator('[data-col="agent"] [data-agent="fake"]')).toHaveAttribute('aria-pressed', 'true')
    await expect(menu.getByTestId('quick-model-group')).toHaveText(['Claude subscription'])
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
    await page.waitForTimeout(300)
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
    await expect(run).toHaveText(/Fake agent.*Fake Deep.*Medium/)

    // In a narrow message box the menu chip keeps the model; nothing spills out.
    await app.evaluate(({ BrowserWindow }) => BrowserWindow.getAllWindows()[0]!.setSize(980, 640))
    await page.locator('[data-testid="bot-row"][data-bot="Atlas"]').click()
    await openMode(page, 'overview')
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
    expect(small.x + small.width).toBeLessThanOrEqual(980)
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

test('a message sent while the bot is still replying waits in the tray and joins the chat when its turn starts', async () => {
  const t = await launch()
  const { page, rpc } = t
  try {
    rpc('bot.create', { name: 'Atlas', colour: '#44e3ff', kind: 'personal' })
    await page.locator('[data-testid="bot-row"][data-bot="Atlas"]').click()
    await say(page, 'first [[sleep:3000]]')
    await expect(page.locator('[data-role="bot"][data-status="streaming"]')).toHaveCount(1)
    await expect(page.getByTestId('queued-tray')).toHaveCount(0)
    await say(page, 'Is everything done?')
    // One place for it: the tray above the field, not a second copy in the chat.
    await expect(page.getByTestId('queued-row').filter({ hasText: 'Is everything done?' })).toBeVisible()
    await expect(page.locator('[data-role="user"]').filter({ hasText: 'Is everything done?' })).toHaveCount(0)
    await shot(page, 'queued.png')
    // Its turn starts once the first ends: it leaves the tray for the chat, and both get answers.
    await expect(page.locator('[data-role="bot"][data-status="done"]')).toHaveCount(2, { timeout: 15_000 })
    await expect(page.getByTestId('queued-tray')).toHaveCount(0)
    await expect(page.locator('[data-role="user"]').filter({ hasText: 'Is everything done?' })).toHaveCount(1)
  } finally {
    await t.close()
  }
})

test('a waiting message can be sent now, edited or removed, even behind a card', async () => {
  const t = await launch()
  const { page, rpc } = t
  try {
    rpc('bot.create', { name: 'Atlas', colour: '#44e3ff', kind: 'personal' })
    await page.locator('[data-testid="bot-row"][data-bot="Atlas"]').click()
    // The bot waits on an approval card: the chat is not dead.
    await say(page, '[[permission:Bash {"command":"ls"}]]')
    await expect(page.locator('[data-block="approval"]')).toBeVisible()
    await say(page, 'first thought')
    await say(page, 'never mind, check the logs instead')
    const tray = page.getByTestId('queued-tray')
    await expect(tray.getByTestId('queued-row')).toHaveCount(2)
    for (const theme of ['light', 'dark']) {
      await page.evaluate((th) => document.documentElement.setAttribute('data-theme', th), theme)
      await page.waitForTimeout(300)
      await shot(page, `queued-tray-${theme}.png`)
    }
    // Remove one; take the other back to edit, then send it now.
    await tray.getByTestId('queued-row').filter({ hasText: 'first thought' }).getByTestId('queued-remove').click()
    await expect(tray.getByTestId('queued-row')).toHaveCount(1)
    await expect(page.locator('[data-role="user"]').filter({ hasText: 'first thought' })).toHaveCount(0)
    await tray.getByTestId('queued-edit').click()
    await expect(page.getByTestId('queued-tray')).toHaveCount(0)
    await expect(page.getByTestId('composer')).toHaveValue('never mind, check the logs instead')
    await page.getByTestId('composer').fill('check the logs')
    await page.getByTestId('composer').press('Enter')
    await expect(page.getByTestId('queued-row')).toHaveCount(1)
    await page.getByTestId('queued-now').click()
    // The turn in the way stops, its card closes, and this one runs.
    await expect(page.locator('[data-role="bot"]').last()).toContainText('You said: check the logs', { timeout: 15_000 })
    await expect(page.locator('[data-block="approval"]')).toHaveAttribute('data-decided', 'true')
    await expect(page.getByTestId('queued-tray')).toHaveCount(0)
  } finally {
    await t.close()
  }
})

test('the menu groups models by where they run, and a model from an API key runs there', async () => {
  const t = await launch()
  const { page, rpc } = t
  try {
    const made = rpc<BotRow & { source: string | null }>('bot.create', { name: 'Atlas', colour: '#44e3ff', kind: 'personal' })
    const key = rpc<{ id: string }>('vault.add', { kind: 'api_key', name: 'Work key', origin: 'https://api.anthropic.com', secret: 'fake-secret' })
    const source = rpc<{ id: string }>('source.add_key', { provider: 'anthropic', vault_key: key.id })
    const bot = () => rpc<(BotRow & { source: string | null })[]>('bot.list').find((b) => b.id === made.id)!
    await page.locator('[data-testid="bot-row"][data-bot="Atlas"]').click()

    const run = page.getByTestId('quick-run')
    const menu = page.getByTestId('quick-run-menu')
    await run.click()
    await expect(menu.getByTestId('quick-model-group')).toHaveText(['Claude subscription', 'Anthropic API key'])
    await shot(page, 'run-picker-sources.png')

    // A model under the key: the bot runs on the key, not the sign-in.
    await menu.locator(`[data-source="${source.id}"][data-model="sonnet"]`).click()
    await expect.poll(() => [bot().source, bot().model]).toEqual([source.id, 'sonnet'])
    await expect(run).toHaveAttribute('data-source', source.id)
    await expect(run).toHaveAttribute('aria-label', /from Anthropic API key/)
    await page.keyboard.press('Escape')

    // Back on the agent's own sign-in.
    await run.click()
    await menu.locator('[data-source=""][data-model="fake-deep"]').click()
    await expect.poll(() => [bot().source ?? '', bot().model]).toEqual(['', 'fake-deep'])
    await expect(run).toHaveAttribute('data-source', '')
  } finally {
    await t.close()
  }
})
