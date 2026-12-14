import { expect, test } from '@playwright/test'
import { readFileSync } from 'node:fs'
import { join } from 'node:path'
import { launch } from './helpers'

// Settings › General › Restart Bosun: asked in place, then the daemon stops and a fresh one starts;
// the bots are all still there.
test('Restart Bosun restarts the daemon and the app', async () => {
  const t = await launch()
  const { page, rpc, home } = t
  const pid = () => JSON.parse(readFileSync(join(home, 'home', 'daemon.json'), 'utf8')).pid as number
  try {
    rpc('bot.create', { name: 'Ada', colour: '#44e3ff', kind: 'personal' })
    await expect(page.locator('[data-testid="bot-row"][data-bot="Ada"]')).toBeVisible()
    const before = pid()

    await page.getByTestId('open-settings').click()
    await page.locator('[data-settings-tab="general"]').click()
    await page.getByTestId('restart-all').click()
    await page.getByTestId('restart-cancel').click()
    await expect(page.getByTestId('restart-confirm')).toHaveCount(0)
    expect(pid()).toBe(before)

    await page.getByTestId('restart-all').click()
    await page.getByTestId('restart-confirm').click()
    await expect.poll(() => { try { return pid() } catch { return before } }, { timeout: 20_000 }).not.toBe(before)
    await expect(page.locator('[data-testid="bot-row"][data-bot="Ada"]')).toBeVisible({ timeout: 20_000 })
    expect(() => process.kill(before, 0)).toThrow()
  } finally {
    await t.close()
  }
})
