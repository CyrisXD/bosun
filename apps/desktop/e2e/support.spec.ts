import { expect, test } from '@playwright/test'
import { FEEDBACK_URL, SUPPORT_LINKS } from '../src/renderer/src/lib/support'
import { launch, settle, shot } from './helpers'

test('the heart in the sidebar opens Support Bosun; each way to give opens in the browser; Escape closes it', async () => {
  const t = await launch()
  const { page, app, rpc } = t
  try {
    // The sidebar shows once there is an agent.
    rpc('bot.create', { name: 'Atlas', colour: '#44e3ff', kind: 'personal' })
    await expect(page.locator('[data-testid="bot-row"][data-bot="Atlas"]')).toBeVisible()
    const heart = page.getByTestId('open-support')
    await expect(heart).toHaveAttribute('title', 'Support Bosun')
    await heart.click()
    const dialog = page.getByTestId('support-dialog')
    await expect(dialog).toContainText('built and maintained by one person')

    const links = dialog.getByTestId('support-link')
    await expect(links).toHaveCount(SUPPORT_LINKS.length)
    expect(SUPPORT_LINKS.length).toBeGreaterThan(0)
    for (const l of SUPPORT_LINKS) await expect(dialog.locator(`[data-link="${l.id}"]`)).toContainText(l.label)
    await settle(page, 300)
    await shot(page, 'support-dialog.png')

    await links.first().click()
    const opened = await app.evaluate(() => (globalThis as { bosunOpened?: string[] }).bosunOpened ?? [])
    expect(opened.at(-1)).toBe(SUPPORT_LINKS[0].url)

    await page.keyboard.press('Escape')
    await expect(dialog).toHaveCount(0)

    // Feedback opens a new GitHub issue in the browser.
    await expect(page.getByTestId('open-feedback')).toHaveAttribute('title', 'Send feedback')
    await page.getByTestId('open-feedback').click()
    const after = await app.evaluate(() => (globalThis as { bosunOpened?: string[] }).bosunOpened ?? [])
    expect(after.at(-1)).toBe(FEEDBACK_URL)
  } finally {
    await t.close()
  }
})
