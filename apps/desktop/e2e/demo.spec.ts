import { type Page, expect, test } from '@playwright/test'
import { mkdirSync } from 'node:fs'
import { join } from 'node:path'
import { launch, say, openMode } from './helpers'

// Demo mode: the switch in Settings moves the app to a demo daemon full of sample data, and back.
// With DEMO_SHOTS set to a folder, the run also leaves screenshots there (dark and light).

const DIR = process.env.DEMO_SHOTS
async function picture(page: Page, name: string): Promise<void> {
  if (!DIR) return
  mkdirSync(DIR, { recursive: true })
  await page.waitForTimeout(400)
  await page.screenshot({ path: join(DIR, name) })
}

const projectRow = (page: Page, name: string) => page.locator(`[data-testid="project-row"][data-project="${name}"]`)
const botRow = (page: Page, name: string) => page.locator(`[data-testid="bot-row"][data-bot="${name}"]`)
/** The demo's sections: the list shows one at a time, picked from the rail. */
const tile = (page: Page, name: string) => page.locator(`[data-testid="section-tile"][data-section="${name}"]`)

/** Flip the switch in Settings > General; the app starts again on the other daemon. */
async function setDemo(page: Page, on: boolean): Promise<void> {
  await page.getByTestId('open-settings').click()
  await page.locator('[data-settings-tab="general"]').click()
  const box = page.getByTestId('demo-mode')
  await expect(box).toBeChecked({ checked: !on })
  await Promise.all([page.waitForEvent('load'), box.click()])
  await page.waitForSelector('[data-ready="1"]', { timeout: 30_000 })
}

async function setTheme(page: Page, theme: 'dark' | 'light'): Promise<void> {
  await page.getByTestId('open-settings').click()
  await page.locator('[data-settings-tab="appearance"]').click()
  await page.locator(`[data-theme-choice="${theme}"]`).click()
  await page.getByTestId('settings-close').click()
}

test('demo mode shows a full sample setup and leaves the owner’s data alone', async () => {
  test.setTimeout(180_000)
  const t = await launch()
  const { page, rpc } = t
  try {
    // The owner's own host, with one bot of their own.
    rpc('bot.create', { name: 'Mine', colour: '#44e3ff', kind: 'personal' })
    await expect(botRow(page, 'Mine')).toBeVisible()

    await setDemo(page, true)
    await expect
      .poll(() => page.getByTestId('section-tile').evaluateAll((els) => els.map((e) => e.getAttribute('data-section'))))
      .toEqual(['Product', 'Work', 'Personal', 'Automations'])
    // Product: agents in folders, everything finished well.
    await tile(page, 'Product').click()
    for (const name of ['Forge', 'Pipeline', 'Pixel', 'Echo', 'Beacon', 'Compass']) await expect(botRow(page, name)).toBeVisible()
    for (const name of ['Engineering', 'Design & Support', 'Growth & Research']) await expect(page.getByText(name, { exact: true })).toBeVisible()
    await expect(page.locator('[data-testid="group-row"][data-group="Release room"]')).toBeVisible()
    await tile(page, 'Work').click()
    for (const name of ['Lumen', 'Harbor API', 'Tidewater', 'Field Notes']) await expect(projectRow(page, name)).toBeVisible()
    await expect(page.getByText('Client work', { exact: true })).toBeVisible()
    await tile(page, 'Personal').click()
    for (const name of ['Atlas', 'Ledger', 'Scout', 'Quill']) await expect(botRow(page, name)).toBeVisible()
    await expect(page.locator('[data-testid="group-row"][data-group="Launch crew"]')).toBeVisible()
    await tile(page, 'Automations').click()
    for (const name of ['Nightly QA', 'Price Watch', 'Release Notes']) await expect(botRow(page, name)).toBeVisible()
    await expect(botRow(page, 'Mine')).toHaveCount(0)

    // Both themes only for the pictures; one walk is enough to check the screens.
    for (const theme of DIR ? (['dark', 'light'] as const) : (['light'] as const)) {
      await setTheme(page, theme)

      // The calm Product section, one picture per agent.
      if (DIR) {
        for (const name of ['Forge', 'Pipeline', 'Pixel', 'Echo', 'Beacon', 'Compass']) {
          await tile(page, 'Product').click()
          await botRow(page, name).click()
          await picture(page, `${theme}-product-${name.toLowerCase()}.png`)
        }
        await tile(page, 'Product').click()
        await page.locator('[data-testid="group-row"][data-group="Release room"]').click()
        await picture(page, `${theme}-product-room.png`)
      }

      // A project: the chat with charts and a waiting decision, workers in the panel.
      await tile(page, 'Work').click()
      await projectRow(page, 'Lumen').click()
      await expect(page.locator('[data-block="decision"]').last()).toBeVisible()
      await expect(page.locator('[data-block="chart"]').first()).toBeVisible()
      await openMode(page, 'overview')
      await picture(page, `${theme}-1-project.png`)
      await openMode(page, 'overview')
      await expect(page.getByTestId('project-overview')).toBeVisible()
      await picture(page, `${theme}-2-overview.png`)
      await openMode(page, 'source')
      await expect(page.getByTestId('source-control')).toBeVisible()
      await picture(page, `${theme}-3-source.png`)
      await openMode(page, 'overview')

      // An approval, a research answer, a budget card, a group, an automation with a picture.
      await tile(page, 'Work').click()
      await projectRow(page, 'Harbor API').click()
      await expect(page.locator('[data-block="approval"]')).toBeVisible()
      await picture(page, `${theme}-4-approval.png`)
      await tile(page, 'Personal').click()
      await botRow(page, 'Atlas').click()
      await expect(page.locator('[data-block="table"]').first()).toBeVisible()
      await picture(page, `${theme}-5-research.png`)
      await tile(page, 'Personal').click()
      await botRow(page, 'Ledger').click()
      await expect(page.locator('[data-block="budget"]')).toBeVisible()
      await picture(page, `${theme}-6-budget.png`)
      await tile(page, 'Personal').click()
      await page.locator('[data-testid="group-row"][data-group="Launch crew"]').click()
      await picture(page, `${theme}-7-group.png`)
      await tile(page, 'Automations').click()
      await botRow(page, 'Nightly QA').click()
      await expect(page.locator('img[data-block="image"]')).toBeVisible()
      await picture(page, `${theme}-8-automation.png`)
      await tile(page, 'Work').click()
      await projectRow(page, 'Tidewater').click()
      await expect(page.locator('img[data-block="image"]')).toBeVisible()
      await picture(page, `${theme}-9-image.png`)
    }

    // Usage: a month of spend across models and accounts.
    await page.getByTestId('open-settings').click()
    await page.locator('[data-settings-tab="general"]').click()
    await page.getByTestId('settings-open-usage').click()
    await expect(page.getByTestId('usage')).toBeVisible()
    await picture(page, 'light-10-usage.png')
    await page.keyboard.press('Escape')

    // Chatting in the demo works with the fake agent and costs nothing.
    await tile(page, 'Personal').click()
    await botRow(page, 'Quill').click()
    await say(page, 'should we ship')
    await expect(page.locator('[data-block="decision"]').last()).toBeVisible()

    // Off again: the owner's own bot is back, the sample data is gone.
    await setDemo(page, false)
    await expect(botRow(page, 'Mine')).toBeVisible()
    await expect(projectRow(page, 'Lumen')).toHaveCount(0)
  } finally {
    await t.close()
  }
})
