import { type Page, expect, test } from '@playwright/test'
import { mkdirSync } from 'node:fs'
import { join } from 'node:path'
import { launch, openMode } from './helpers'

// Bot faces: Settings > Appearance > Bot faces flips every face between Classic and Glass (the app
// icon's tile) and the choice survives a restart of the window. With FACE_SHOTS set to a folder the
// run leaves demo screenshots there, each look in dark and light.

const DIR = process.env.FACE_SHOTS
async function picture(page: Page, name: string): Promise<void> {
  if (!DIR) return
  mkdirSync(DIR, { recursive: true })
  await page.waitForTimeout(400)
  await page.screenshot({ path: join(DIR, name) })
}

async function appearance(page: Page, pick: string): Promise<void> {
  await page.getByTestId('open-settings').click()
  await page.locator('[data-settings-tab="appearance"]').click()
  await page.locator(pick).click()
  await page.getByTestId('settings-close').click()
}

const tile = (page: Page, name: string) => page.locator(`[data-testid="section-tile"][data-section="${name}"]`)
const looks = (page: Page) => page.locator('svg[data-look]').evaluateAll((els) => [...new Set(els.map((e) => e.getAttribute('data-look')))])

test('agent faces switch between classic and glass, and stay switched', async () => {
  test.setTimeout(180_000)
  const t = await launch()
  const { page, rpc } = t
  try {
    rpc('bot.create', { name: 'Mine', colour: '#44e3ff', kind: 'personal' })
    await expect(page.locator('[data-testid="bot-row"][data-bot="Mine"]')).toBeVisible()
    await page.getByTestId('open-settings').click()
    await page.locator('[data-settings-tab="general"]').click()
    await Promise.all([page.waitForEvent('load'), page.getByTestId('demo-mode').click()])
    await page.waitForSelector('[data-ready="1"]', { timeout: 30_000 })
    expect(await looks(page)).toEqual(['glass'])

    for (const look of ['classic', 'glass'] as const) {
      await appearance(page, `[data-face-look="${look}"]`)
      expect(await looks(page)).toEqual([look])
      // The walk through screens and themes is only for the pictures.
      if (!DIR) continue
      for (const theme of ['dark', 'light'] as const) {
        await appearance(page, `[data-theme-choice="${theme}"]`)
        await tile(page, 'Personal').click()
        await page.locator('[data-testid="bot-row"][data-bot="Atlas"]').click()
        await openMode(page, 'overview')
        await picture(page, `${look}-${theme}-1-bot.png`)
        await tile(page, 'Personal').click()
        await page.locator('[data-testid="group-row"][data-group="Launch crew"]').click()
        await picture(page, `${look}-${theme}-2-group.png`)
        await tile(page, 'Work').click()
        await page.locator('[data-testid="project-row"][data-project="Lumen"]').click()
        await picture(page, `${look}-${theme}-3-project.png`)
      }
    }

    // The choice is kept: after a reload every face is still glass.
    await Promise.all([page.waitForEvent('load'), page.reload()])
    await page.waitForSelector('[data-ready="1"]', { timeout: 30_000 })
    expect(await looks(page)).toEqual(['glass'])
  } finally {
    await t.close()
  }
})

test('still faces stop moving, and stay still after a reload', async () => {
  test.setTimeout(120_000)
  const t = await launch()
  const { page, rpc } = t
  try {
    rpc('bot.create', { name: 'Mine', colour: '#44e3ff', kind: 'personal' })
    const face = page.locator('[data-testid="bot-row"][data-bot="Mine"] svg[data-look]').first()
    await expect(face).toBeVisible()
    await expect(face).not.toHaveAttribute('data-still', '1')
    await page.getByTestId('open-settings').click()
    await page.locator('[data-settings-tab="appearance"]').click()
    await page.getByTestId('face-still').check()
    await page.getByTestId('settings-close').click()
    await expect(face).toHaveAttribute('data-still', '1')
    const before = await face.innerHTML()
    await page.waitForTimeout(1500)
    expect(await face.innerHTML()).toBe(before)
    await Promise.all([page.waitForEvent('load'), page.reload()])
    await page.waitForSelector('[data-ready="1"]', { timeout: 30_000 })
    await expect(page.locator('[data-testid="bot-row"][data-bot="Mine"] svg[data-look]').first()).toHaveAttribute('data-still', '1')
  } finally {
    await t.close()
  }
})
