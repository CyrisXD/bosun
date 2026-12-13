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

test('the message box has quick controls for approvals, agent, model and thinking', async () => {
  const t = await launch()
  const { page, rpc, app } = t
  try {
    const made = rpc<BotRow>('bot.create', { name: 'Atlas', colour: '#44e3ff', kind: 'personal' })
    rpc('bot.create', { name: 'Juno', colour: '#ff9d5c', kind: 'personal' })
    const bot = () => rpc<BotRow[]>('bot.list').find((b) => b.id === made.id)!
    await page.locator('[data-testid="bot-row"][data-bot="Atlas"]').click()

    // The four controls sit inside the message box, under the text, and say what is set now.
    const box = page.getByTestId('composer-controls')
    const approval = page.getByTestId('quick-approval')
    const agent = page.getByTestId('quick-agent')
    const model = page.getByTestId('quick-model')
    const effort = page.getByTestId('quick-effort')
    await expect(approval).toHaveText('Ask')
    await expect(agent).toHaveText('fake')
    await expect(model).toHaveText('Model')
    await expect(effort).toHaveText('Thinking')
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
    await page.evaluate(() => document.documentElement.setAttribute('data-theme', 'light'))
    await shot(page, 'composer-controls-light.png')
    await page.evaluate(() => document.documentElement.setAttribute('data-theme', 'dark'))

    // By keyboard too: open, arrow to a choice, Enter.
    await approval.focus()
    await page.keyboard.press('Enter')
    await expect(modes).toBeVisible()
    await page.keyboard.press('ArrowDown')
    await page.keyboard.press('Enter')
    await expect.poll(() => bot().approval_mode).toBe('auto')
    await expect(approval).toHaveText('Auto')

    // Thinking.
    await effort.click()
    await page.getByTestId('quick-effort-menu').locator('[data-effort="high"]').click()
    await expect(effort).toHaveText('High')
    await expect.poll(() => bot().settings.effort).toBe('high')

    // Model: a list to search, and a name it does not have still works.
    await model.click()
    const models = page.getByTestId('quick-model-menu')
    await expect(models.locator('[data-model=""]')).toContainText('Default')
    // Arrow keys move the highlight, and the field says which row it is on.
    const input = page.getByTestId('quick-model-input')
    await input.fill('opus')
    await expect(models.locator('[role="option"]').nth(1)).toBeVisible()
    await page.keyboard.press('ArrowDown')
    const second = models.locator('[role="option"]').nth(1)
    await expect(second).toHaveAttribute('data-at', '1')
    await expect(second).toHaveAttribute('aria-selected', 'true')
    expect(await input.getAttribute('aria-activedescendant')).toBe(await second.getAttribute('id'))
    await page.getByTestId('quick-model-input').fill('fake-2')
    await expect(models.locator('[data-model="fake-2"]')).toContainText('Use this name')
    await shot(page, 'composer-model.png')
    await page.keyboard.press('Enter')
    await expect(models).toBeHidden()
    await expect(model).toHaveText('fake-2')
    await expect.poll(() => bot().model).toBe('fake-2')
    await expect(page.getByTestId('composer')).toBeFocused()
    // Escape closes the list and changes nothing.
    await model.click()
    await page.getByTestId('quick-model-input').fill('other')
    await page.keyboard.press('Escape')
    await expect(models).toBeHidden()
    expect(bot().model).toBe('fake-2')

    // The next turn runs with what was picked.
    await say(page, '[[args]]')
    const reply = page.locator('[data-role="bot"][data-status="done"]').last()
    await expect(reply).toContainText('--model fake-2')
    await expect(reply).toContainText('--effort high')

    // The settings page shows the same values, and a change there shows here.
    await page.getByTestId('open-bot-settings').click()
    await openSection(page, 'agent')
    await expect(page.getByTestId('bot-model')).toHaveValue('fake-2')
    await expect(page.locator('[data-effort="high"][role="radio"]')).toHaveAttribute('aria-checked', 'true')
    await page.locator('[data-effort="low"][role="radio"]').click()
    await expect(effort).toHaveText('Low')
    await openSection(page, 'approvals')
    await expect(page.locator('[data-mode="auto"][role="radio"]')).toHaveAttribute('aria-checked', 'true')

    // Agent: the agents this computer has. A new agent starts on its own default model.
    await agent.click()
    const agents = page.getByTestId('quick-agent-menu')
    await expect(agents.locator('[data-agent="fake"]')).toBeVisible()
    const other = await agents.locator('[data-agent]:not([data-agent="fake"])').first().getAttribute('data-agent')
    expect(other).toBeTruthy()
    await agents.locator(`[data-agent="${other}"]`).click()
    await expect(agent).toHaveText(other!)
    await expect(model).toHaveText('Model')
    await expect.poll(() => bot()).toMatchObject({ harness: other, model: null })
    // Settings does the same on an agent change.
    rpc('bot.update', { id: made.id, model: 'left-over' })
    await openSection(page, 'agent')
    await page.getByTestId('bot-harness').selectOption('fake')
    await expect.poll(() => bot()).toMatchObject({ harness: 'fake', model: null })
    await expect(agent).toHaveAttribute('data-value', 'fake')

    // Another bot has its own values.
    await page.locator('[data-testid="bot-row"][data-bot="Juno"]').click()
    await expect(approval).toHaveText('Ask')
    await expect(effort).toHaveText('Thinking')

    // In a narrow message box the agent and thinking controls keep their icons; nothing spills out.
    await app.evaluate(({ BrowserWindow }) => BrowserWindow.getAllWindows()[0]!.setSize(920, 640))
    await page.locator('[data-testid="bot-row"][data-bot="Atlas"]').click()
    if ((await page.getByTestId('toggle-panel').getAttribute('aria-pressed')) !== 'true') await page.getByTestId('toggle-panel').click()
    await expect.poll(async () => (await box.boundingBox())!.width).toBeLessThan(380)
    await expect(agent.locator('span')).toBeHidden()
    await expect(effort.locator('span')).toBeHidden()
    await expect(agent).toHaveAttribute('aria-label', 'Agent: fake')
    // A long model name is cut short; it does not push the others out.
    rpc('bot.update', { id: made.id, model: 'anthropic/claude-opus-4-5-20251101-with-a-very-long-name' })
    await expect(model).toHaveAttribute('data-value', /very-long-name/)
    await expect(approval).toHaveText('Auto')
    const send = await page.getByTestId('send').boundingBox()
    const last = await effort.boundingBox()
    expect(last!.x + last!.width).toBeLessThanOrEqual(send!.x)
    expect((await model.boundingBox())!.width).toBeGreaterThan(60)
    await shot(page, 'composer-narrow.png')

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

test('the model list offers the agent’s accounts, so a bot can move to one from the message box', async () => {
  const t = await launch()
  const { page, rpc } = t
  try {
    const made = rpc<BotRow & { account: string | null }>('bot.create', { name: 'Atlas', colour: '#44e3ff', kind: 'personal' })
    const work = rpc<{ id: string }>('account.add', { name: 'Work folder', harness: 'fake', kind: 'login', config_dir: '/tmp/bosun-e2e-work-folder' })
    const bot = () => rpc<(BotRow & { account: string | null })[]>('bot.list').find((b) => b.id === made.id)!
    await page.locator('[data-testid="bot-row"][data-bot="Atlas"]').click()

    const model = page.getByTestId('quick-model')
    const models = page.getByTestId('quick-model-menu')
    await model.click()
    const row = models.locator(`[data-model="account:${work.id}"]`)
    await expect(row).toContainText('Work folder')
    await expect(row).toContainText('Account')
    // No "own sign-in" row while the bot has no account.
    await expect(models.locator('[data-model="account:"]')).toHaveCount(0)
    await shot(page, 'composer-model-accounts.png')
    await row.click()
    await expect.poll(() => bot().account).toBe(work.id)

    // Picked: it is ticked, and the agent's own sign-in is one click back.
    await model.click()
    await expect(row.locator('svg')).toBeVisible()
    await models.locator('[data-model="account:"]').click()
    await expect.poll(() => bot().account).toBeNull()

    // On a model server on this Mac the list is what that server serves, not every model there
    // is; a model from elsewhere is found under the account that runs it, and picking it moves there.
    const ids = rpc<string[]>('model.list')
    const far = ids[0]!
    const mac = rpc<{ id: string }>('account.add', { name: 'Splash here', harness: 'fake', kind: 'api', provider: 'splash', base_url: 'http://127.0.0.1:9', model: 'qwen-small' })
    await model.click()
    await models.locator(`[data-model="account:${mac.id}"]`).click()
    await expect.poll(() => bot().account).toBe(mac.id)
    await model.click()
    await expect(models.locator(`[data-model="${far}"]`)).toHaveCount(0)
    await page.getByTestId('quick-model-input').fill(far)
    const there = models.locator(`[data-model="account::${far}"]`)
    await expect(there).toContainText('On fake’s own sign-in')
    await there.click()
    await expect.poll(() => [bot().account, bot().model]).toEqual([null, far])
  } finally {
    await t.close()
  }
})
