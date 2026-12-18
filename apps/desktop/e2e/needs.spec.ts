import { expect, test } from '@playwright/test'
import { launch, say, shot, settle } from './helpers'

test('an agent that needs you says what for and takes you to it', async () => {
  const t = await launch()
  const { page, rpc } = t
  try {
    rpc('bot.create', { name: 'Atlas', colour: '#44e3ff', kind: 'personal' })
    const row = page.locator('[data-testid="bot-row"][data-bot="Atlas"]')
    const line = row.getByTestId('row-line')
    await row.click()
    const bar = page.getByTestId('needs-bar')
    const status = page.getByTestId('bot-status')

    // Some history first, so there is room to scroll away from what comes next.
    const long = Array.from({ length: 30 }, (_, i) => `line ${i + 1}`).join('\n')
    for (const n of [1, 2]) {
      await say(page, `${long}\nround ${n}`)
      await expect(page.locator('[data-role="bot"][data-status="done"]').last()).toContainText(`round ${n}`)
    }
    // Scroll to the top of the chat. (Writing below a question would close it.)
    const scrollUp = () => page.getByTestId('messages').evaluate((el) => (el.scrollTop = 0))

    // A question in view: every "Needs you" names it, and nothing has to point at it.
    await say(page, '[[do:card_ask {"question":"Ship it today?","options":["Yes","Later"]}]]')
    const question = page.locator('[data-block="decision"]')
    await expect(question).toBeVisible()
    await expect(line).toHaveText('Ship it today?')
    await expect(status).toHaveText('Needs you')
    await expect(status).toHaveAttribute('title', 'Ship it today?')
    await expect(page.getByTestId('panel-status')).toHaveText('Ship it today?')
    await expect(bar).toHaveCount(0)

    // The question scrolls away: a bar above the message box says what waits.
    await scrollUp()
    await expect(question).not.toBeInViewport()
    await expect(bar).toBeVisible()
    await expect(bar).toContainText('Needs you')
    await expect(bar).toContainText('Ship it today?')
    const box = await bar.boundingBox()
    const field = await page.getByTestId('composer').boundingBox()
    expect(box!.y + box!.height).toBeLessThanOrEqual(field!.y)
    await shot(page, 'needs-bar.png')

    // "Show" brings the card into view with the keyboard on its first button; the bar steps aside.
    await page.getByTestId('needs-show').click()
    await expect(question).toBeInViewport()
    await expect(bar).toHaveCount(0)
    // The keyboard is on the card, not on a button: Enter alone answers nothing.
    await expect(question).toBeFocused()
    await shot(page, 'needs-shown.png')
    // Scrolled away again, the header's "Needs you" goes there too.
    await scrollUp()
    await expect(bar).toBeVisible()
    await status.click()
    await expect(question).toBeInViewport()

    // Answered: nothing says "Needs you" any more.
    await question.getByRole('button', { name: 'Later' }).click()
    await expect(question).toHaveAttribute('data-answered', 'true')
    await expect(line).not.toHaveText('Ship it today?')
    await expect(page.locator('[data-testid="side-row"][data-needs="true"]')).toHaveCount(0)
    await expect(bar).toHaveCount(0)

    // An approval: the line says which tool, and a press is taken at once.
    await page.getByTestId('composer').fill('[[permission:Bash {"command":"ls"}]]')
    await page.getByTestId('composer').press('Enter')
    const approval = page.locator('[data-block="approval"][data-decided="false"]')
    await expect(approval).toBeVisible()
    await expect(line).toHaveText('Wants to use Bash')
    await approval.getByRole('button', { name: 'Allow once' }).click()
    await expect(page.locator('[data-block="approval"]').last()).toContainText('Allowed once')
    await expect(page.locator('[data-role="bot"][data-status="done"]').last()).toContainText('Bash allowed')

    // Two things wait: the oldest is named, with how many more.
    await say(page, '[[do:card_ask {"question":"Tea or coffee?","options":["Tea","Coffee"]}]] [[do:card_ask {"question":"Red or blue?","options":["Red","Blue"]}]]')
    await expect(line).toHaveText('Tea or coffee? (+1 more)')
    await scrollUp()
    await expect(bar).toContainText('Tea or coffee?')
    await expect(page.getByTestId('needs-more')).toHaveText('+1 more')
    await page.evaluate(() => document.documentElement.setAttribute('data-theme', 'light'))
    await settle(page, 250)
    await shot(page, 'needs-bar-light.png')
    await page.evaluate(() => document.documentElement.setAttribute('data-theme', 'dark'))
    // The two questions sit close together: showing the first brings the second into view as well.
    await page.getByTestId('needs-show').click()
    for (const answer of ['Tea', 'Blue']) {
      await page.locator('[data-block="decision"][data-answered="false"]').first().getByRole('button', { name: answer }).click()
      await expect(page.locator(`[data-block="decision"][data-answered="true"]`, { hasText: answer })).toHaveCount(1)
    }
    await expect(bar).toHaveCount(0)

    // The agent gives up on an approval nobody answered: the card closes and says so, and the bot
    // stops asking for you.
    await page.getByTestId('composer').fill('[[permission-quit:Bash {"command":"rm -rf build"}]]')
    await page.getByTestId('composer').press('Enter')
    await expect(page.locator('[data-block="approval"]').last()).toContainText('No longer waiting')
    await expect(page.locator('[data-block="approval"]').last().getByRole('button')).toHaveCount(0)
    await expect(page.locator('[data-testid="side-row"][data-needs="true"]')).toHaveCount(0)
    await expect(status).toHaveCount(0)

    // Asked in a group chat: the agent's own chat points at it, and Show goes to the group chat.
    const juno = rpc<{ id: string }>('bot.create', { name: 'Juno', colour: '#ffb347', kind: 'personal' })
    const atlas = rpc<{ id: string; name: string }[]>('bot.list').find((b) => b.name === 'Atlas')!
    rpc('group.create', { name: 'Crew', bot_ids: [atlas.id, juno.id] })
    await page.getByTestId('group-row').click()
    await expect(page.getByTestId('chat-title')).toHaveText('Crew')
    const crew = page.getByRole('textbox', { name: /Message Crew/ })
    await crew.fill('@Atlas [[do:card_ask {"question":"Lunch at noon?","options":["Yes","No"]}]]')
    await crew.press('Enter')
    const lunch = page.locator('[data-block="decision"]', { hasText: 'Lunch at noon?' })
    await expect(lunch).toBeVisible()
    await expect(bar).toHaveCount(0)
    await row.click()
    await expect(page.getByTestId('chat-title')).toHaveText('Atlas')
    await expect(line).toHaveText('Lunch at noon?')
    await expect(bar).toContainText('Lunch at noon?')
    await page.getByTestId('needs-show').click()
    await expect(page.getByTestId('chat-title')).toHaveText('Crew')
    await expect(lunch).toBeInViewport()
    await expect(lunch).toBeFocused()
    await lunch.getByRole('button', { name: 'Yes' }).click()
    await expect(page.locator('[data-block="decision"][data-answered="true"]', { hasText: 'Lunch at noon?' })).toHaveCount(1)
    await expect(bar).toHaveCount(0)
  } finally {
    await t.close()
  }
})

test('an agent asked by another agent asks the owner in its own chat, where Show finds it', async () => {
  const t = await launch()
  const { page, rpc } = t
  try {
    const main = rpc<{ chat_id: string }>('bot.create', { name: 'Bosun', colour: '#44e3ff', kind: 'main' })
    rpc('bot.create', { name: 'Qwen', colour: '#ff7ab6', kind: 'personal' })
    rpc('chat.send', { chat_id: main.chat_id, text: '[[show:bot_message {"to":"Qwen","message":"[[permission:Bash {\\"command\\":\\"ls\\"}]]"}]]' })
    const row = page.locator('[data-testid="bot-row"][data-bot="Qwen"]')
    await expect(row.getByTestId('row-line')).toContainText('Bash')
    await row.click()
    const card = page.locator('[data-block="approval"]')
    await expect(card).toBeVisible()
    await expect(page.locator('[data-role="bot"]').filter({ has: card })).toContainText('Bosun asked me something')
    // The header's "Needs you" goes to it.
    await page.getByTestId('bot-status').click()
    await expect(card).toBeInViewport()
    await expect(card).toBeFocused()
    await shot(page, 'needs-asked-by-bot.png')
    await card.getByRole('button', { name: 'Allow once' }).click()
    // Qwen's answer goes back to the main bot, which was not left hanging.
    await page.getByTestId('main-row').click()
    await expect(page.locator('[data-role="bot"]').filter({ hasText: 'is waiting on the owner' })).toHaveCount(1)
    await expect(page.locator('[data-role="bot"]').last()).toContainText('[message from Qwen]', { timeout: 15_000 })
  } finally {
    await t.close()
  }
})
