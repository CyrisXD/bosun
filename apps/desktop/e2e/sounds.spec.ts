import { type Page, expect, test } from '@playwright/test'
import { launch } from './helpers'

// The finish sound: on by default, it plays once each time a bot finishes a reply, in any chat;
// the owner can pick another (which plays it) or turn it off.

type Bot = { id: string; chat_id: string }
const played = (page: Page) => page.evaluate(() => Number(document.documentElement.dataset.soundPlayed ?? 0))
const last = (page: Page) => page.evaluate(() => document.documentElement.dataset.soundLast)

async function general(page: Page): Promise<void> {
  await page.getByTestId('open-settings').click()
  await page.locator('[data-settings-tab="general"]').click()
}

test('a sound plays when an agent finishes, and can be changed or turned off', async () => {
  const t = await launch()
  const { page, rpc } = t
  try {
    const bot = rpc<Bot>('bot.create', { name: 'Mine', colour: '#44e3ff', kind: 'personal' })
    await expect(page.locator('[data-testid="bot-row"][data-bot="Mine"]')).toBeVisible()
    expect(await played(page)).toBe(0)

    rpc('chat.send', { chat_id: bot.chat_id, text: 'hello' })
    await expect.poll(() => played(page)).toBe(1)
    expect(await last(page)).toBe('chime')

    await general(page)
    await page.locator('[data-sound="pop"]').click()
    await expect.poll(() => played(page)).toBe(2)
    expect(await last(page)).toBe('pop')
    await page.getByTestId('finish-sound-on').uncheck()
    await expect(page.locator('[data-sound="pop"]')).toHaveCount(0)
    await page.getByTestId('settings-close').click()

    rpc('chat.send', { chat_id: bot.chat_id, text: 'again' })
    await expect.poll(() => rpc<{ messages?: unknown[] }[]>('chat.messages', { chat_id: bot.chat_id }).length).toBeGreaterThanOrEqual(4)
    await page.waitForTimeout(500)
    expect(await played(page)).toBe(2)
  } finally {
    await t.close()
  }
})
