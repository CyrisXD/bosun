import { expect, test } from '@playwright/test'
import { launch, shot } from './helpers'

test('the owner adds a key in Settings and an agent asks before using it', async () => {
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

test('a login keeps a 2FA secret, added with it or later', async () => {
  const t = await launch()
  const { page, rpc } = t
  try {
    rpc('bot.create', { name: 'Courier', colour: '#44e3ff', kind: 'automation' })
    await page.locator('[data-testid="bot-row"][data-bot="Courier"]').click()
    // Made-up test values.
    const password = 'e2e-fixture-password'
    const seed = 'JBSWY3DPEHPK3PXP'
    await page.getByTestId('open-settings').click()
    await page.locator('[data-settings-tab="vault"]').click()
    await page.getByTestId('vault-add-login').click()
    await page.getByTestId('vault-name').fill('Mail')
    await page.getByTestId('vault-origin').fill('mail.example.test')
    await page.getByRole('textbox', { name: 'Username' }).fill('kit')
    await page.getByTestId('vault-secret').fill(password)
    await page.getByTestId('vault-totp').fill(`otpauth://totp/Mail:kit?secret=${seed}&issuer=Mail`)
    await shot(page, 'vault-2fa-form.png')
    await page.getByTestId('vault-save').click()
    const entry = page.getByTestId('vault-entry')
    await expect(entry).toContainText('Login · with one-time codes · mail.example.test')

    // Removed and added again from the entry's 2FA button. A bad secret says why.
    await entry.getByTestId('vault-codes').click()
    await page.getByTestId('vault-codes-remove').click()
    await expect(entry).toContainText('Login · mail.example.test')
    await entry.getByTestId('vault-codes').click()
    await page.getByTestId('vault-codes-seed').fill('not base32!')
    await page.getByTestId('vault-codes-form').getByRole('button', { name: 'Save' }).click()
    await expect(page.getByTestId('vault-error')).toContainText('not base32')
    await page.getByTestId('vault-codes-seed').fill(seed)
    await page.getByTestId('vault-codes-form').getByRole('button', { name: 'Save' }).click()
    await expect(entry).toContainText('Login · with one-time codes · mail.example.test')
    await expect(page.getByTestId('vault-codes-form')).toHaveCount(0)
    await expect(page.getByTestId('settings')).not.toContainText(seed)
    await expect(page.getByTestId('settings')).not.toContainText(password)
    await shot(page, 'vault-2fa.png')
  } finally {
    await t.close()
  }
})
