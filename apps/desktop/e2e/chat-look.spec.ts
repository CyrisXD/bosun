import { expect, test } from '@playwright/test'
import { launch, say, settle, shot } from './helpers'

test('the chat reads the way the owner sets it: text size, width and roomy lines, kept after a reload', async () => {
  const t = await launch()
  const { app, page, rpc } = t
  try {
    await app.evaluate(({ BrowserWindow }) => BrowserWindow.getAllWindows()[0]!.setSize(1500, 900))
    rpc('bot.create', { name: 'Atlas', colour: '#44e3ff', kind: 'personal' })
    await page.locator('[data-testid="bot-row"][data-bot="Atlas"]').click()
    const column = page.getByTestId('chat-column')
    const look = () =>
      column.evaluate((el) => {
        const s = getComputedStyle(el)
        return { zoom: s.zoom, max: s.maxWidth }
      })
    expect(await look()).toEqual({ zoom: '1', max: '768px' })

    await page.getByTestId('open-settings').click()
    await page.locator('[data-settings-tab="appearance"]').click()
    const chat = page.getByTestId('chat-look')
    await chat.locator('[data-chat-text="xl"]').click()
    await chat.locator('[data-chat-width="wide"]').click()
    await chat.getByTestId('chat-lines').check()
    await settle(page, 200)
    await shot(page, 'settings-chat-look.png')
    await page.keyboard.press('Escape')

    expect(await look()).toEqual({ zoom: '1.3', max: '1024px' })
    await say(page, 'A longer line to see how the bigger text and roomy lines read in a wide chat column, and that it wraps well.')
    await expect(page.locator('[data-role="bot"][data-status="done"]').last()).toBeVisible()
    await shot(page, 'chat-large-text.png')
    expect(await page.locator('html').getAttribute('data-chat-lines')).toBe('relaxed')
    // The composer grows with the text.
    expect(await page.locator('.chat-text').nth(1).evaluate((el) => getComputedStyle(el).zoom)).toBe('1.3')

    // Kept on this computer.
    await page.reload()
    await page.locator('[data-testid="bot-row"][data-bot="Atlas"]').click()
    expect(await look()).toEqual({ zoom: '1.3', max: '1024px' })

    // Full width has no limit; Default brings it all back.
    await page.getByTestId('open-settings').click()
    await page.locator('[data-settings-tab="appearance"]').click()
    await chat.locator('[data-chat-width="full"]').click()
    await page.keyboard.press('Escape')
    expect((await look()).max).toBe('100%')
    await page.getByTestId('open-settings').click()
    await page.locator('[data-settings-tab="appearance"]').click()
    await chat.locator('[data-chat-text="md"]').click()
    await chat.locator('[data-chat-width="normal"]').click()
    await chat.getByTestId('chat-lines').uncheck()
    await page.keyboard.press('Escape')
    expect(await look()).toEqual({ zoom: '1', max: '768px' })

    // The whole app zooms with ⌘+ / ⌘-, as the hint says.
    const roles = await app.evaluate(({ Menu }) =>
      (Menu.getApplicationMenu()?.items ?? []).flatMap((i) => (i.submenu?.items ?? []).map((s) => String(s.role).toLowerCase())),
    )
    expect(roles).toEqual(expect.arrayContaining(['zoomin', 'zoomout', 'resetzoom']))
  } finally {
    await t.close()
  }
})
