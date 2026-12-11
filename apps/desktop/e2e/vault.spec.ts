import { expect, test } from '@playwright/test'
import { launch, shot } from './helpers'

test('the owner adds a key in Settings and a bot asks before using it', async () => {
  const t = await launch()
  const { page, rpc } = t
  try {
    rpc('bot.create', { name: 'Courier', colour: '#44e3ff', kind: 'automation' })
    await page.locator('[data-testid="bot-row"][data-bot="Courier"]').click()

    // Add an API key. A made-up test value: it goes in and is never shown again.
    const key = 'sk-test-e2e-not-a-real-key'
    await page.getByTestId('open-settings').click()
    await page.locator('[data-settings-tab="vault"]').click()
    await page.getByTestId('vault-add-key').click()
    await page.getByTestId('vault-name').fill('Status API')
    await page.getByTestId('vault-origin').fill('api.status.test')
    await page.getByTestId('vault-secret').fill(key)
    await page.getByTestId('vault-save').click()
    const entry = page.getByTestId('vault-entry')
    await expect(entry).toHaveCount(1)
    await expect(entry).toContainText('Status API')
    await expect(entry).toContainText('API key · api.status.test')
    await expect(page.getByTestId('settings')).not.toContainText(key)
    await shot(page, 'm7-vault.png')
    await page.keyboard.press('Escape')

    // The bot asks to use it: a card, with the site it is for. The owner allows it.
    const box = page.getByRole('textbox', { name: 'Message Courier' })
    await box.fill('[[say:I need the status key.]] [[show:vault_request {"entry":"Status API","reason":"read the incident list"}]]')
    await box.press('Enter')
    const card = page.locator('[data-block="approval"]')
    await expect(card).toContainText('Use Status API on https://api.status.test')
    await shot(page, 'm7-vault-card.png')
    await card.getByRole('button', { name: 'Allow once' }).click()
    await expect(card).toContainText('Allowed once')
    const reply = page.locator('[data-role="bot"][data-status="done"]').last()
    await expect(reply).toContainText('Approved.')
    await expect(page.getByTestId('messages')).not.toContainText(key)
  } finally {
    await t.close()
  }
})
