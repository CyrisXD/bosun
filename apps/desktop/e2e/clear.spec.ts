import { expect, test } from '@playwright/test'
import { launch, say, shot } from './helpers'

test('clear chat asks first, saves to memory, leaves a divider and keeps the old messages in the archive', async () => {
  const t = await launch()
  const { page, rpc } = t
  try {
    rpc('bot.create', { name: 'Atlas', colour: '#44e3ff', kind: 'personal' })
    await page.locator('[data-testid="bot-row"][data-bot="Atlas"]').click()
    await say(page, 'The launch is on Thursday')
    await expect(page.locator('[data-role="bot"][data-status="done"]')).toContainText('You said: The launch is on Thursday')

    // The chat's menu has Clear chat; the dialog says what happens. Cancel leaves the chat alone.
    await page.getByTestId('chat-menu').click()
    await page.locator('[data-menu="clear-chat"]').click()
    const dialog = page.getByTestId('clear-dialog')
    await expect(dialog).toContainText("Bosun will save what matters to Atlas's memory and start a fresh chat.")
    await shot(page, 'clear-dialog.png')
    await page.getByTestId('clear-cancel').click()
    await expect(dialog).toHaveCount(0)
    await expect(page.locator('[data-role="user"]')).toHaveCount(1)

    // Clear: the old messages leave the chat and a divider takes their place.
    await page.getByTestId('chat-menu').click()
    await page.locator('[data-menu="clear-chat"]').click()
    await page.getByTestId('clear-confirm').click()
    const divider = page.locator('[data-block="cleared"]')
    await expect(divider).toBeVisible()
    await expect(page.getByTestId('cleared-title')).toHaveText('Fake summary (turn 2)')
    await expect(page.locator('[data-role="user"]')).toHaveCount(0)
    await expect(page.locator('[data-role="bot"]')).toHaveCount(0)

    // The divider opens what was saved, and the earlier messages above it.
    await page.getByTestId('cleared-toggle').click()
    await expect(page.getByTestId('cleared-summary')).toContainText('Still open: nothing.')
    await page.getByTestId('show-earlier').click()
    await expect(page.getByTestId('archive').locator('[data-role="user"]')).toContainText('The launch is on Thursday')
    await shot(page, 'clear-divider.png')

    // The next message starts a fresh session.
    await say(page, 'hello again')
    const reply = page.locator('[data-role="bot"][data-status="done"]').last()
    await expect(reply).toContainText('You said: hello again')
    await expect(reply).not.toContainText('(turn')

    // "Don't show again" is kept by the daemon; the next clear does not ask.
    await page.getByTestId('chat-menu').click()
    await page.locator('[data-menu="clear-chat"]').click()
    await page.getByTestId('clear-never').check()
    await page.getByTestId('clear-confirm').click()
    await expect.poll(() => rpc<{ confirm_clear_chat: boolean }>('settings.get').confirm_clear_chat).toBe(false)
    await expect(page.locator('[data-role="user"]')).toHaveCount(0)
    await say(page, 'one more')
    await expect(page.locator('[data-role="bot"][data-status="done"]').last()).toContainText('You said: one more')
    await page.keyboard.press('Meta+k')
    await page.getByTestId('palette').getByPlaceholder('Jump to an agent or run a command').fill('clear chat')
    await page.keyboard.press('Enter')
    await expect(page.getByTestId('clear-dialog')).toHaveCount(0)
    await expect(page.locator('[data-role="user"]')).toHaveCount(0)
    await expect(page.locator('[data-block="cleared"]')).toHaveCount(1)

    // Settings, General brings the question back.
    await page.getByTestId('open-settings').click()
    const ask = page.getByTestId('confirm-clear')
    await expect(ask).not.toBeChecked()
    await ask.check()
    await expect.poll(() => rpc<{ confirm_clear_chat: boolean }>('settings.get').confirm_clear_chat).toBe(true)
  } finally {
    await t.close()
  }
})
