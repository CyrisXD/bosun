import { expect, test } from '@playwright/test'
import { launch } from './helpers'

test('the window stays on the app, and a draft stays with its chat', async () => {
  const t = await launch()
  const { app, page, rpc } = t
  try {
    rpc('bot.create', { name: 'Atlas', colour: '#44e3ff', kind: 'personal' })
    rpc('bot.create', { name: 'Nova', colour: '#ff6b6b', kind: 'personal' })
    const atlas = page.locator('[data-testid="bot-row"][data-bot="Atlas"]')
    const nova = page.locator('[data-testid="bot-row"][data-bot="Nova"]')
    await atlas.click()

    // What was typed stays with its chat.
    await page.getByTestId('composer').fill('for Atlas')
    await nova.click()
    await expect(page.getByTestId('composer')).toHaveValue('')
    await page.getByTestId('composer').fill('for Nova')
    await atlas.click()
    await expect(page.getByTestId('composer')).toHaveValue('for Atlas')
    await nova.click()
    await expect(page.getByTestId('composer')).toHaveValue('for Nova')

    // A page (or a dropped link) cannot take the window away from the app. Asked last: Playwright
    // keeps waiting for the navigation that was stopped.
    const url = () => app.evaluate(({ BrowserWindow }) => BrowserWindow.getAllWindows()[0]!.webContents.getURL())
    const before = await url()
    expect(await page.evaluate(() => window.bosunShell.started())).toBeTruthy()
    await app.evaluate(({ BrowserWindow }) => BrowserWindow.getAllWindows()[0]!.webContents.executeJavaScript("location.href = 'https://example.com/'"))
    await new Promise((r) => setTimeout(r, 1000))
    expect(await url()).toBe(before)
  } finally {
    await t.close()
  }
})
